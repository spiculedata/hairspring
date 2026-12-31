//! One command, or one file read out, in a copy of a stored trial's machine (experimental): `POST /api/runs/{id}/experiments`, and the
//! records and answers of them.
//!
//! It is off unless the server was started with `allow_exec`, which needs tokens, and every route needs the `admin` role. The work is
//! done on this server's machine and never by a remote worker. One runs at a time; a request beyond it is refused and never queued.
//! Who asked for what is stored before anything starts (see `hairspring_service::experiments`), and an answer is kept in memory only,
//! for a while, for the callers with that role. What the guest wrote is always served as data: in JSON strings fit to show, or as
//! a download of bytes.
use crate::api::{blocking, ApiJson};
use crate::auth::Caller;
use crate::error::ApiError;
use crate::AppState;
use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use hairspring_engine::ask::{Answer, MAX_FILE_BYTES, MAX_OUTPUT_BYTES, MAX_TIME_MS};
use hairspring_mcp::{validate, ReplayPermit, ReplaySlots};
use hairspring_service::experiments::printable;
use hairspring_service::sanitize::public_text;
use hairspring_service::{BegunExperiment, ExperimentView, Role, StartExperiment};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How many run at once.
const MAX_RUNNING: usize = 1;
/// Answers kept, each of at most a file or a command's output, and for how long.
const MAX_KEPT: usize = 8;
const KEPT_FOR: Duration = Duration::from_secs(600);
/// A request is a few numbers and at most what the guest's field holds.
pub const MAX_BODY_BYTES: usize = 64 * 1024;
const RETRY_AFTER_SECS: u64 = 10;

const DISABLED_TEXT: &str = "commands in a trial's machine are not enabled on this server";
const DISABLED_CODE: &str = "exec_disabled";
const REMOTE_TEXT: &str = "this server has no workers of its own: it gives its runs to remote workers, and an experiment runs only on the machine of the server. Use `hairspring exec` or `hairspring copy` on the worker's machine";
const REMOTE_CODE: &str = "exec_remote";
const BUSY_TEXT: &str = "another experiment is running; try again shortly";
const NOT_RECORDED: &str =
    "the server could not record how it ended, so its answer is not given; the server's log says why";

/// What came of an experiment: its answer, or why there is none to give.
type Outcome = Result<Arc<Answer>, String>;

struct Kept {
    id: String,
    at: Instant,
    outcome: Outcome,
}

#[derive(Default)]
struct Held {
    running: Option<String>,
    kept: VecDeque<Kept>,
}

/// The experiments of this server: whether there are any, the one that runs and the answers kept.
#[derive(Clone)]
pub struct Experiments {
    on: bool,
    /// Whether this server runs its runs itself, at least some of them.
    local: bool,
    slots: ReplaySlots,
    held: Arc<Mutex<Held>>,
}

impl Experiments {
    pub fn new(on: bool, embedded_workers: usize) -> Experiments {
        Experiments {
            on,
            local: embedded_workers > 0,
            slots: ReplaySlots::new(MAX_RUNNING),
            held: Arc::default(),
        }
    }

    /// Whether one can be started here.
    pub fn enabled(&self) -> bool {
        self.on && self.local
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        // A panic while holding the lock leaves a list that is still valid.
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        held.kept.retain(|k| k.at.elapsed() < KEPT_FOR);
        held
    }

    fn is_running(&self, id: &str) -> bool {
        self.held().running.as_deref() == Some(id)
    }

    fn outcome(&self, id: &str) -> Option<Outcome> {
        let held = self.held();
        held.kept
            .iter()
            .find(|k| k.id == id)
            .map(|k| k.outcome.clone())
    }
}

/// The one experiment that runs. Dropping it, also in a panic, lets the next one in.
struct Running {
    owner: Experiments,
    outcome: Option<Outcome>,
    _permit: ReplayPermit,
}

impl Drop for Running {
    fn drop(&mut self) {
        let mut held = self.owner.held();
        let id = held.running.take();
        if let (Some(id), Some(outcome)) = (id, self.outcome.take()) {
            held.kept.push_back(Kept {
                id,
                at: Instant::now(),
                outcome,
            });
            while held.kept.len() > MAX_KEPT {
                held.kept.pop_front();
            }
        }
    }
}

/// What `GET /api/me` adds for a caller who may start one.
pub fn limits_for_me() -> Value {
    json!({
        "max_running": MAX_RUNNING,
        "max_time_ms": MAX_TIME_MS,
        "max_output_kib": MAX_OUTPUT_BYTES / 1024,
        "max_file_bytes": MAX_FILE_BYTES,
        "answer_kept_secs": KEPT_FOR.as_secs(),
    })
}

/// Records the request, starts it and answers `202` at once. The refusals come in the order of what a caller may learn: the role,
/// before anything in the body is looked at, then whether this server does it at all.
pub async fn start(
    State(s): State<AppState>,
    caller: Caller,
    Path(run): Path<String>,
    body: Result<ApiJson<StartExperiment>, ApiError>,
) -> Result<Response, ApiError> {
    caller.need(Role::Admin)?;
    if !s.experiments.on {
        return Err(ApiError::coded(
            StatusCode::FORBIDDEN,
            DISABLED_TEXT,
            DISABLED_CODE,
        ));
    }
    if !validate::run_id(&run) {
        return Err(ApiError::not_found());
    }
    if !s.experiments.local {
        return Err(ApiError::coded(
            StatusCode::CONFLICT,
            REMOTE_TEXT,
            REMOTE_CODE,
        ));
    }
    let ApiJson(body) = body?;
    let permit = s
        .experiments
        .slots
        .try_acquire()
        .ok_or_else(|| ApiError::too_many_requests(BUSY_TEXT, RETRY_AFTER_SECS))?;
    // One piece of work that nobody can drop half way: a client that leaves before it has its answer would otherwise leave a record of
    // something that never ran.
    let (tell, told) = tokio::sync::oneshot::channel();
    drop(tokio::task::spawn_blocking(move || {
        match begin(&s, &caller, &run, &body, permit) {
            Ok((begun, running)) => {
                let _ = tell.send(Ok(shown(&begun.record, "running")));
                run_it(&s, begun, running);
            }
            Err(e) => drop(tell.send(Err(e))),
        }
    }));
    let record = told
        .await
        .map_err(|_| ApiError::internal("an experiment ended before it was begun"))??;
    Ok((StatusCode::ACCEPTED, Json(json!({ "experiment": record }))).into_response())
}

fn begin(
    s: &AppState,
    caller: &Caller,
    run: &str,
    body: &StartExperiment,
    permit: ReplayPermit,
) -> Result<(BegunExperiment, Running), ApiError> {
    let begun = s
        .svc
        .begin_experiment(&s.engine, run, body, &caller.who())?;
    let (id, of) = (&begun.record.id, &begun.record.run_id);
    let owner = s.experiments.clone();
    owner.held().running = Some(id.clone());
    caller.log_action(&format!("experiment {id} of {of} started"));
    let running = Running {
        owner,
        outcome: None,
        _permit: permit,
    };
    Ok((begun, running))
}

fn run_it(s: &AppState, begun: BegunExperiment, mut running: Running) {
    let go_on = || !s.stopping.load(Ordering::SeqCst);
    let id = &begun.record.id;
    running.outcome = Some(match s.svc.run_experiment(&s.engine, &begun, &go_on) {
        Ok(Ok((_, answer))) => Ok(Arc::new(answer)),
        Ok(Err(why)) => Err(why),
        Err(e) => {
            eprintln!(
                "hairspring-server: experiment {id}: {}",
                public_text(&e.to_string())
            );
            Err(NOT_RECORDED.into())
        }
    });
    eprintln!("hairspring-server: experiment {id} has ended");
    // The turn on the machine ends before the permit does: the next one in finds both free.
    drop(begun);
}

/// A record with its state. `experiment` is there so that nobody takes the object for a result.
fn shown(view: &ExperimentView, state: &str) -> Value {
    let mut v = serde_json::to_value(view).unwrap_or_default();
    v["state"] = json!(state);
    v["experiment"] = json!(true);
    v
}

/// `was_running` is asked before the record is read: one that ends in between has its end in the record.
fn state_of(view: &ExperimentView, was_running: bool) -> &'static str {
    match (was_running, &view.end) {
        (true, _) => "running",
        (false, Some(_)) => "ended",
        // The server was stopped, or could not write the end.
        (false, None) => "interrupted",
    }
}

/// The records of the experiments made with a run, newest first. They are there after the switch is off again, and after the run
/// itself was removed.
pub async fn list(
    State(s): State<AppState>,
    caller: Caller,
    Path(run): Path<String>,
) -> Result<Json<Value>, ApiError> {
    caller.need(Role::Admin)?;
    if !validate::run_id(&run) {
        return Err(ApiError::not_found());
    }
    let running = s.experiments.held().running.clone();
    let svc = s.svc.clone();
    let all = blocking(move || svc.experiments_of(&run)).await?;
    let all: Vec<Value> = all
        .iter()
        .map(|v| shown(v, state_of(v, running.as_ref() == Some(&v.id))))
        .collect();
    Ok(Json(json!({
        "enabled": s.experiments.enabled(),
        "experiments": all,
    })))
}

async fn record(s: &AppState, id: &str) -> Result<Value, ApiError> {
    let was_running = s.experiments.is_running(id);
    let (svc, wanted) = (s.svc.clone(), id.to_owned());
    let view = blocking(move || svc.experiment(&wanted))
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(shown(&view, state_of(&view, was_running)))
}

/// One record and, while it is kept, the answer.
pub async fn get(
    State(s): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    caller.need(Role::Admin)?;
    let mut body = json!({ "experiment": record(&s, &id).await? });
    match s.experiments.outcome(&id) {
        None => {}
        Some(Err(why)) => body["error"] = json!(why),
        Some(Ok(answer)) => {
            let lines: Vec<Value> = answer
                .lines
                .iter()
                .map(|l| {
                    let stream = if l.stderr { "err" } else { "out" };
                    json!({ "stream": stream, "text": printable(&l.text) })
                })
                .collect();
            body["answer"] = json!({ "lines": lines, "file_bytes": answer.file.len() });
        }
    }
    Ok(Json(body))
}

/// The bytes of a file that was read out, as a download. Neither its name in the guest nor its kind is in the answer's head, and a
/// browser that shows it all the same runs nothing in it.
pub async fn file(
    State(s): State<AppState>,
    caller: Caller,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    caller.need(Role::Admin)?;
    let view = record(&s, &id).await?;
    let read_out = view["request"].get("copy").is_some() && view["end"].get("code").is_some();
    let Some(Ok(answer)) = s.experiments.outcome(&id).filter(|_| read_out) else {
        return Err(ApiError::not_found());
    };
    let id = view["id"].as_str().unwrap_or("experiment");
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{id}.bin\""),
            ),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
            (header::CONTENT_SECURITY_POLICY, "sandbox".to_owned()),
        ],
        answer.file.clone(),
    )
        .into_response())
}

/// Said when the server is started: without tokens every caller would be an administrator.
pub const NEEDS_TOKENS: &str =
    "commands in a trial's machine need API tokens: configure at least one with the admin role";

#[cfg(test)]
mod tests {
    use super::*;
    use hairspring_engine::ask::End;

    fn answer() -> Outcome {
        Ok(Arc::new(Answer {
            end: End::NotDone {
                step: "exec".into(),
                errno: 2,
            },
            lines: vec![],
            file: vec![],
        }))
    }

    fn run(all: &Experiments, id: &str, outcome: Option<Outcome>) {
        let permit = all.slots.try_acquire().expect("the place is free");
        all.held().running = Some(id.into());
        assert!(all.is_running(id) && all.slots.try_acquire().is_none());
        drop(Running {
            owner: all.clone(),
            outcome,
            _permit: permit,
        });
        assert!(!all.is_running(id));
    }

    #[test]
    fn one_runs_at_a_time_and_only_the_newest_answers_are_kept() {
        let all = Experiments::new(true, 1);
        for n in 0..=MAX_KEPT {
            run(&all, &format!("exp_{n}"), Some(answer()));
        }
        assert!(all.outcome("exp_0").is_none());
        assert!(all.outcome("exp_1").is_some());
        assert_eq!(all.held().kept.len(), MAX_KEPT);
        // One that panicked leaves no answer, and the place is free.
        run(&all, "exp_x", None);
        assert!(all.outcome("exp_x").is_none());
        all.held.lock().unwrap().kept[0].at = Instant::now() - KEPT_FOR;
        assert!(all.outcome("exp_1").is_none(), "too old");
    }
}
