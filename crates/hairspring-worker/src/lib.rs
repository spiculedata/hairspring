//! Remote worker: pulls jobs from an Hairspring server, runs them on the local engine
//! (which may have backends the server lacks, such as Hermit on a Linux box) and
//! reports progress and results back.
mod completion;
mod inputs;
mod keeping;
mod reregister;
mod trials;

use completion::completion_body;
use hairspring_engine::backend::Progress;
use hairspring_engine::engine::{Engine, RunRequest};
use hairspring_engine::judged::{JudgedBuffer, JudgedSink};
use hairspring_engine::report::{RunOutcome, RunStatus};
use hairspring_engine::EngineError;
use hairspring_service::LeasedJob;
use reregister::ReregisterBackoff;
use serde_json::{json, Value};
use std::cell::Cell;
use std::fmt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use trials::{request_batches, send_batch};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_BACKOFF: Duration = Duration::from_secs(10);
const RESULT_RETRY_WINDOW: Duration = Duration::from_secs(120);
/// The longest that the result of a long run is kept for a server that is away.
const LONG_RESULT_RETRY_WINDOW: Duration = Duration::from_secs(60 * 60);
const TICK: Duration = Duration::from_millis(25);
const STATUS_TOO_MANY_REQUESTS: u16 = 429;
/// How long a worker leaves run inputs alone after a server said it has no endpoint for them.
const INPUTS_REPROBE: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Debug)]
pub struct WorkerConfig {
    pub server: String,
    pub token: Option<String>,
    pub name: String,
    /// How long to wait before asking again when the queue is empty.
    pub poll: Duration,
    /// How often to renew the lease while a run is silent (must be well under the server's lease).
    pub heartbeat: Duration,
}

impl WorkerConfig {
    pub fn new(server: impl Into<String>, name: impl Into<String>) -> WorkerConfig {
        WorkerConfig {
            server: server.into(),
            token: None,
            name: name.into(),
            poll: Duration::from_secs(1),
            heartbeat: Duration::from_secs(30),
        }
    }
}

#[derive(Debug)]
pub enum WorkerError {
    /// Credentials were rejected; retrying cannot help.
    Unauthorized,
    Config(String),
}

impl fmt::Display for WorkerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WorkerError::Unauthorized => write!(f, "the server rejected this worker's token"),
            WorkerError::Config(m) => write!(f, "invalid worker configuration: {m}"),
        }
    }
}

impl std::error::Error for WorkerError {}

/// A reply that is not a success.
enum CallError {
    Transport(String),
    Status(u16, String),
    /// Nothing was sent, or what was sent was not taken, for a reason that sending it again does not change.
    Undeliverable(String),
}

impl fmt::Display for CallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CallError::Transport(m) => write!(f, "cannot reach the server: {m}"),
            CallError::Status(code, body) => write!(
                f,
                "server answered {code}: {}",
                body.chars().take(200).collect::<String>()
            ),
            CallError::Undeliverable(why) => f.write_str(why),
        }
    }
}

impl CallError {
    /// Worth retrying: the network failed, the server is busy or broken.
    fn transient(&self) -> bool {
        match self {
            CallError::Transport(_) => true,
            CallError::Status(code, _) => *code == STATUS_TOO_MANY_REQUESTS || *code >= 500,
            CallError::Undeliverable(_) => false,
        }
    }

    /// The server does not know this worker, or no longer accepts its credential (it was pruned, or the server's
    /// database was replaced). Registering again gets a new id and secret. Note that a new id starts untrusted.
    fn is_unknown_worker(&self) -> bool {
        matches!(self, CallError::Status(400, body)
            if body.contains("unknown worker") || body.contains("invalid worker credential"))
    }
}

/// Whether the server says that a job is no longer this worker's: its lease ran out while the two could not reach each
/// other, and the run was given to another worker or ended.
fn is_lost_job(e: &CallError) -> bool {
    matches!(e, CallError::Status(400, body) if body.contains("job is not leased by this worker"))
}

struct Api {
    agent: ureq::Agent,
    base: String,
    token: Option<String>,
    /// When the server last answered that it has no endpoint for run inputs (an older release, or a proxy that does not
    /// pass the path): the worker then stops sending them for `inputs_reprobe`, so the log says it once and the
    /// server is not asked for every job, and then asks again, so a server that was upgraded is noticed.
    inputs_paused_at: std::sync::Mutex<Option<Instant>>,
    inputs_reprobe: Duration,
}

impl Api {
    fn new(cfg: &WorkerConfig) -> Result<Api, WorkerError> {
        if !(cfg.server.starts_with("http://") || cfg.server.starts_with("https://")) {
            return Err(WorkerError::Config(
                "server must start with http:// or https://".to_string(),
            ));
        }
        let loopback = ["//127.0.0.1", "//localhost", "//[::1]"]
            .iter()
            .any(|h| cfg.server.contains(h));
        if cfg.server.starts_with("http://") && !loopback && cfg.token.is_some() {
            eprintln!("hairspring-worker: warning: the API token is sent over plain http to a non-local server; use https or a private network");
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(REQUEST_TIMEOUT))
            .build()
            .into();
        let token = cfg.token.clone().filter(|t| !t.trim().is_empty());
        Ok(Api {
            agent,
            base: cfg.server.trim_end_matches('/').to_string(),
            token,
            inputs_paused_at: std::sync::Mutex::new(None),
            inputs_reprobe: INPUTS_REPROBE,
        })
    }

    /// Whether run inputs are left alone for now (the server said it has no endpoint, and the pause is not over).
    fn inputs_paused(&self) -> bool {
        let paused_at = self
            .inputs_paused_at
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        paused_at.is_some_and(|at| at.elapsed() < self.inputs_reprobe)
    }

    fn pause_inputs(&self) {
        *self
            .inputs_paused_at
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    }

    fn post(&self, path: &str, body: &Value) -> Result<(u16, String), CallError> {
        let mut req = self
            .agent
            .post(format!("{}{}", self.base, path))
            .header("Content-Type", "application/json");
        if let Some(t) = &self.token {
            req = req.header("Authorization", format!("Bearer {t}"));
        }
        let mut resp = req
            .send(body.to_string())
            .map_err(|e| CallError::Transport(e.to_string()))?;
        let status = resp.status().as_u16();
        let text = resp.body_mut().read_to_string().unwrap_or_default();
        match status {
            200..=299 => Ok((status, text)),
            s => Err(CallError::Status(s, text)),
        }
    }

    /// Retries transient failures with backoff until `until`, and for `RESULT_RETRY_WINDOW` at least; a finished result is
    /// worth keeping.
    fn post_reliably(
        &self,
        path: &str,
        body: &Value,
        until: Instant,
        stop: &AtomicBool,
    ) -> Result<(u16, String), CallError> {
        let deadline = until.max(Instant::now() + RESULT_RETRY_WINDOW);
        let mut backoff = Duration::from_millis(200);
        loop {
            match self.post(path, body) {
                Ok(r) => return Ok(r),
                Err(e)
                    if e.transient()
                        && Instant::now() < deadline
                        && !stop.load(Ordering::SeqCst) =>
                {
                    eprintln!("hairspring-worker: {e}; retrying");
                    sleep_unless_stopped(stop, backoff);
                    backoff = (backoff * 2).min(MAX_BACKOFF);
                }
                Err(e) => return Err(e),
            }
        }
    }
}

/// How long the result of a run that took `took` is offered to a server that cannot be reached: as long as the run took,
/// within limits. Hours of work are worth more patience than a minute of it.
fn result_retry_window(took: Duration) -> Duration {
    took.clamp(RESULT_RETRY_WINDOW, LONG_RESULT_RETRY_WINDOW)
}

fn check_auth(e: &CallError) -> Result<(), WorkerError> {
    match e {
        CallError::Status(401, _) | CallError::Status(403, _) => Err(WorkerError::Unauthorized),
        _ => Ok(()),
    }
}

fn sleep_unless_stopped(stop: &AtomicBool, total: Duration) {
    let mut waited = Duration::ZERO;
    while waited < total && !stop.load(Ordering::SeqCst) {
        std::thread::sleep(TICK);
        waited += TICK;
    }
}

/// Registers, saying which `backends` can run on this machine, and returns the worker id with the secret the server issued for it. The secret proves later requests
/// that carry trial records come from this worker and not from someone who read its id. `None` when it was stopped first.
fn register(
    api: &Api,
    cfg: &WorkerConfig,
    backends: &[&str],
    stop: &AtomicBool,
) -> Result<Option<(String, String)>, WorkerError> {
    let mut backoff = Duration::from_millis(200);
    loop {
        match api.post(
            "/api/worker/register",
            &json!({ "name": cfg.name, "caps": { "backends": backends } }),
        ) {
            Ok((_, body)) => {
                let parsed = serde_json::from_str::<Value>(&body).ok();
                let text = |key: &str| {
                    parsed
                        .as_ref()
                        .and_then(|v| v[key].as_str().map(str::to_string))
                };
                if let Some(id) = text("worker_id") {
                    // A server that predates worker secrets issues none; its workers send no trial records.
                    return Ok(Some((id, text("worker_secret").unwrap_or_default())));
                }
            }
            Err(e) => {
                check_auth(&e)?;
                eprintln!("hairspring-worker: registration failed, retrying: {e}");
            }
        }
        if stop.load(Ordering::SeqCst) {
            return Ok(None);
        }
        sleep_unless_stopped(stop, backoff);
        backoff = (backoff * 2).min(MAX_BACKOFF);
    }
}

fn execute(
    api: &Api,
    engine: &Engine,
    worker_id: &str,
    secret: &str,
    job: &LeasedJob,
    heartbeat: Duration,
    stop: &AtomicBool,
) -> Result<(), WorkerError> {
    let job_path = |action: &str| format!("/api/worker/jobs/{}/{action}", job.job_id);
    let judged = Arc::new(JudgedBuffer::default());
    let req = RunRequest {
        target: job.target.clone(),
        seed: job.seed,
        budget: job.budget,
        mode: job.mode,
        finding_sink: None,
        judged_sink: Some(JudgedSink::new(&judged)),
        without_faults: job.without_faults,
        branch: job.branch.clone(),
    };
    let engine = &engine.for_accepted(job.budget);
    inputs::report(api, engine, worker_id, secret, job);
    let began = Instant::now();
    let interrupted = Cell::new(false);
    let lost = Cell::new(false);
    let done = AtomicBool::new(false);
    let trials_path = job_path("trials");
    std::thread::scope(|scope| {
        // Set however this ends, a panic included: the scope waits for the heartbeat.
        let _done = SetOnDrop(&done);
        let sender =
            scope.spawn(|| keeping::send_judged(api, &trials_path, (worker_id, secret), &judged));
        scope.spawn(|| {
            let mut last = Instant::now();
            while !done.load(Ordering::SeqCst) {
                std::thread::sleep(TICK);
                if last.elapsed() >= heartbeat {
                    let _ = api.post(
                        &job_path("heartbeat"),
                        &json!({ "worker_id": worker_id, "worker_secret": secret }),
                    );
                    last = Instant::now();
                }
            }
        });
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            // Leased while the stop arrived: nothing of it is started.
            if stop.load(Ordering::SeqCst) {
                interrupted.set(true);
                return Ok(RunOutcome::error(STOPPED));
            }
            engine.run(&req, &mut |p: Progress| {
                if stop.load(Ordering::SeqCst) {
                    interrupted.set(true);
                    return false;
                }
                let mut body = json!({ "worker_id": worker_id, "worker_secret": secret, "steps": p.steps, "trials": p.trials, "message": p.message });
                if let Some(id) = p.input_id {
                    body["input_id"] = id.into();
                }
                // Best effort; the reply tells us if the run was cancelled meanwhile.
                match api.post(&job_path("progress"), &body) {
                    Ok((_, text)) => serde_json::from_str::<Value>(&text).ok().and_then(|v| v["continue"].as_bool()).unwrap_or(true),
                    Err(e) => {
                        // Once lost it stays so, whatever a later report meets.
                        if is_lost_job(&e) {
                            lost.set(true);
                        }
                        !lost.get()
                    }
                }
            })
        }));
        judged.close();
        let sent = sender.join().unwrap_or(0);
        if lost.get() {
            eprintln!(
                "hairspring-worker: stopped job {}: its lease ran out and the server gave the run up or to another worker",
                job.job_id
            );
            return Ok(());
        }
        // An error that came with the stop may be its work (what the run needed was stopped too), so it ends no run.
        let errored = match &outcome {
            Ok(Ok(o)) => o.status == RunStatus::Error,
            Ok(Err(_)) => true,
            Err(_) => false,
        };
        let give_back = interrupted.get() || (errored && stop.load(Ordering::SeqCst));
        // A run that is given back is worth less patience than a result: the worker was asked to stop.
        let until = match give_back {
            true => Instant::now(),
            false => Instant::now() + result_retry_window(began.elapsed()),
        };
        // The heartbeat goes on meanwhile, so that a server that was away does not give the run to another worker between two tries.
        report_result(
            api,
            (worker_id, secret),
            job,
            outcome,
            give_back,
            sent,
            until,
        )
    })
}

struct SetOnDrop<'a>(&'a AtomicBool);

impl Drop for SetOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// What a run that is given back is reported with.
const STOPPED: &str = "interrupted by worker shutdown";

/// Sends what the engine came back with, and asks again until `until` while the server cannot be reached.
fn report_result(
    api: &Api,
    (worker_id, secret): (&str, &str),
    job: &LeasedJob,
    result: std::thread::Result<Result<RunOutcome, EngineError>>,
    give_back: bool,
    sent: usize,
    until: Instant,
) -> Result<(), WorkerError> {
    let job_path = |action: &str| format!("/api/worker/jobs/{}/{action}", job.job_id);
    let (path, body) = match result {
        Ok(_) if give_back => (
            job_path("fail"),
            json!({ "worker_id": worker_id, "worker_secret": secret, "error": STOPPED }),
        ),
        Ok(Ok(outcome)) => {
            let outcome = deliver_trials(api, (worker_id, secret), job, outcome, sent, until);
            (
                job_path("complete"),
                completion_body(worker_id, secret, outcome),
            )
        }
        Ok(Err(e)) => (
            job_path("complete"),
            completion_body(worker_id, secret, RunOutcome::error(e.to_string())),
        ),
        Err(_) => (
            job_path("fail"),
            json!({ "worker_id": worker_id, "worker_secret": secret, "error": "worker panicked while running the target" }),
        ),
    };
    if let Err(e) = api.post_reliably(&path, &body, until, &AtomicBool::new(false)) {
        check_auth(&e)?;
        // The lease may have expired and been reassigned; nothing more we can do for this job.
        eprintln!(
            "hairspring-worker: could not report the result of job {}: {e}",
            job.job_id
        );
    }
    Ok(())
}

/// Sends the run's per-trial records after the first `sent`, which the server has already, batch by batch, and says in the
/// outcome how many there were in all. A batch that cannot be delivered is reported and skipped: the count in the outcome
/// then disagrees with the rows the server holds, and the server marks the run incomplete rather than treating the missing
/// trials as passes.
fn deliver_trials(
    api: &Api,
    (worker_id, secret): (&str, &str),
    job: &LeasedJob,
    outcome: RunOutcome,
    sent: usize,
    until: Instant,
) -> RunOutcome {
    let total = outcome.trial_log.len();
    if total == 0 && sent == 0 {
        return outcome;
    }
    let rest = &outcome.trial_log[sent.min(total)..];
    let path = format!("/api/worker/jobs/{}/trials", job.job_id);
    for batch in request_batches(rest) {
        let post = |body: &Value| api.post_reliably(&path, body, until, &AtomicBool::new(false));
        if let Err(e) = send_batch(&post, (worker_id, secret), batch) {
            eprintln!(
                "hairspring-worker: could not deliver {} trial records of job {}: {e}",
                batch.len(),
                job.job_id
            );
        }
    }
    RunOutcome {
        trials_reported: Some(total.max(sent) as u64),
        ..outcome
    }
}

/// Registers with the server and processes jobs until `stop` is set.
/// Transient network errors are retried, a forgotten worker re-registers,
/// and rejected credentials end the loop.
pub fn run_loop(engine: &Engine, cfg: &WorkerConfig, stop: &AtomicBool) -> Result<(), WorkerError> {
    run_loop_notify(engine, cfg, stop, &mut |_| {})
}

/// [`run_loop`], calling `on_registered` with the worker id once the first registration has succeeded, so a caller can
/// say it is serving only when it is.
pub fn run_loop_notify(
    engine: &Engine,
    cfg: &WorkerConfig,
    stop: &AtomicBool,
    on_registered: &mut dyn FnMut(&str),
) -> Result<(), WorkerError> {
    let api = Api::new(cfg)?;
    // What this machine can run, asked once: the checks may start programs.
    let backends = engine.ready_backend_ids();
    let Some((mut worker_id, mut secret)) = register(&api, cfg, &backends, stop)? else {
        return Ok(());
    };
    on_registered(&worker_id);
    let mut backoff = Duration::from_millis(200);
    let mut reregister = ReregisterBackoff::default();
    while !stop.load(Ordering::SeqCst) {
        let leased = api.post(
            "/api/worker/lease",
            &json!({ "worker_id": worker_id, "worker_secret": secret }),
        );
        if leased.is_ok() {
            reregister = reregister.reset();
        }
        match leased {
            Ok((204, _)) => sleep_unless_stopped(stop, cfg.poll),
            Ok((_, body)) => match serde_json::from_str::<LeasedJob>(&body) {
                Ok(job) => {
                    backoff = Duration::from_millis(200);
                    execute(&api, engine, &worker_id, &secret, &job, cfg.heartbeat, stop)?;
                }
                Err(e) => {
                    eprintln!("hairspring-worker: ignoring an unreadable job from the server: {e}");
                    sleep_unless_stopped(stop, cfg.poll);
                }
            },
            Err(e) if e.is_unknown_worker() => {
                eprintln!(
                    "hairspring-worker: the server no longer knows this worker; registering again in {:?}",
                    reregister.delay()
                );
                sleep_unless_stopped(stop, reregister.delay());
                reregister = reregister.after_attempt();
                match register(&api, cfg, &backends, stop)? {
                    Some(new) => (worker_id, secret) = new,
                    None => return Ok(()),
                }
            }
            Err(e) => {
                check_auth(&e)?;
                eprintln!("hairspring-worker: lease request failed, retrying: {e}");
                sleep_unless_stopped(stop, backoff);
                backoff = (backoff * 2).min(MAX_BACKOFF);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_result_of_a_long_run_is_offered_for_longer() {
        let secs = Duration::from_secs;
        assert_eq!(result_retry_window(secs(5)), secs(120));
        assert_eq!(result_retry_window(secs(900)), secs(900));
        assert_eq!(result_retry_window(secs(80_000)), secs(3600));
    }

    #[test]
    fn a_rejected_credential_or_an_unknown_worker_means_register_again() {
        let status = |body: &str| CallError::Status(400, body.to_string());
        assert!(status("invalid request: unknown worker").is_unknown_worker());
        assert!(status("invalid request: invalid worker credential").is_unknown_worker());
        let lost = status("invalid request: job is not leased by this worker");
        assert!(!lost.is_unknown_worker() && is_lost_job(&lost));
        assert!(!is_lost_job(&status("unknown worker")));
        assert!(!CallError::Status(403, "invalid worker credential".into()).is_unknown_worker());
        assert!(!CallError::Transport("down".into()).is_unknown_worker());
    }
}
