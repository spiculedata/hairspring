//! Sending the message: a thread of its own and a queue of limited length, so that a receiver that is slow or away never
//! holds up a run, a worker or a request.
use super::settings::{PublicUrl, Webhook};
use super::sign::signature;
use hairspring_service::Service;
use hairspring_store::{now_ms, RunState};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Runs that may wait for their message. One more is not sent, and is counted.
const MAX_WAITING: usize = 256;
/// Failures kept for an admin to see.
const MAX_FAILURES: usize = 20;
/// How long a server that stops goes on sending what waits, in all.
const STOP_WITHIN: Duration = Duration::from_secs(5);
const TIMESTAMP_HEADER: &str = "Hairspring-Timestamp";
const SIGNATURE_HEADER: &str = "Hairspring-Signature";

struct Failure {
    run_id: String,
    at: i64,
    reason: String,
    attempts: usize,
}

#[derive(Default)]
struct State {
    waiting: VecDeque<String>,
    sent: u64,
    failed: u64,
    dropped: u64,
    last_sent_at: Option<i64>,
    failures: VecDeque<Failure>,
    /// Set when the server stops: when to have finished.
    stop_at: Option<Instant>,
}

/// Why an attempt did not deliver the message. The text is fixed: nothing of the receiver's answer but its status is kept.
struct NotDelivered {
    reason: String,
    try_again: bool,
}

/// Queues the runs that ended and sends their messages.
pub(crate) struct Sender {
    hook: Webhook,
    public_url: PublicUrl,
    agent: ureq::Agent,
    state: Mutex<State>,
    changed: Condvar,
}

impl Sender {
    pub(crate) fn new(hook: Webhook, listening_on: std::net::SocketAddr) -> io::Result<Sender> {
        let invalid = |m: String| io::Error::new(io::ErrorKind::InvalidInput, m);
        let public_url = match &hook.public_url {
            Some(url) => url.clone(),
            None if listening_on.ip().is_unspecified() => {
                return Err(invalid("the message sent when a run ends links to the run: give the address of this server as people open it with --public-url".to_string()))
            }
            None => PublicUrl::parse(&format!("http://{listening_on}")).map_err(invalid)?,
        };
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .user_agent(concat!("hairspring/", env!("CARGO_PKG_VERSION")));
        // What goes to this machine must not pass through a proxy on another.
        let config = match hook.url.on_this_machine() {
            true => config.proxy(None),
            false => config,
        };
        Ok(Sender {
            hook,
            public_url,
            agent: config.build().into(),
            state: Mutex::default(),
            changed: Condvar::new(),
        })
    }

    /// Starts the sending thread. It ends after [`Sender::stop`].
    pub(crate) fn start(self: &Arc<Self>, svc: Service) -> io::Result<JoinHandle<()>> {
        let sender = self.clone();
        std::thread::Builder::new()
            .name("hairspring-webhook".to_string())
            .spawn(move || {
                while let Some(run_id) = sender.next() {
                    sender.deliver(&svc, &run_id);
                }
            })
    }

    /// Notes that a run ended. It only queues the run's id, and never waits for anything that is being sent.
    pub(crate) fn run_ended(&self, run_id: &str, state: RunState) {
        if !self.hook.on.wants(state) {
            return;
        }
        let mut s = self.lock();
        if s.waiting.len() >= MAX_WAITING || s.stop_at.is_some() {
            s.dropped += 1;
            return;
        }
        s.waiting.push_back(run_id.to_string());
        self.changed.notify_all();
    }

    /// Lets the thread make one attempt for each message that waits, within [`STOP_WITHIN`] in all, and then end.
    pub(crate) fn stop(&self) {
        self.lock().stop_at = Some(Instant::now() + STOP_WITHIN);
        self.changed.notify_all();
    }

    pub(crate) fn status(&self) -> Value {
        let s = self.lock();
        let failures: Vec<Value> = s
            .failures
            .iter()
            .map(|f| json!({ "run_id": f.run_id, "at": f.at, "reason": f.reason, "attempts": f.attempts }))
            .collect();
        json!({
            "on": true,
            "to": self.hook.url.shown(),
            "runs": self.hook.on.as_str(),
            "waiting": s.waiting.len(),
            "sent": s.sent,
            "failed": s.failed,
            "dropped": s.dropped,
            "last_sent_at": s.last_sent_at,
            "failures": failures,
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The next run to send for; waits for one until the server stops.
    fn next(&self) -> Option<String> {
        let idle = |s: &mut State| s.waiting.is_empty() && s.stop_at.is_none();
        let mut s = self
            .changed
            .wait_while(self.lock(), idle)
            .unwrap_or_else(|e| e.into_inner());
        if s.stop_at.is_some_and(|at| Instant::now() >= at) && !s.waiting.is_empty() {
            let left = s.waiting.len();
            s.dropped += left as u64;
            s.waiting.clear();
            eprintln!(
                "hairspring-server: webhook: the server stopped before {left} messages were sent"
            );
        }
        s.waiting.pop_front()
    }

    fn deliver(&self, svc: &Service, run_id: &str) {
        let mut attempts = 0;
        let result = self.message(svc, run_id).and_then(|body| loop {
            let stop_at = self.lock().stop_at;
            let left = stop_at.map(|at| at.saturating_duration_since(Instant::now()));
            let timeout = left.map_or(self.hook.attempt_timeout, |l| {
                l.min(self.hook.attempt_timeout)
            });
            if timeout.is_zero() {
                break Err("the server stopped".to_string());
            }
            attempts += 1;
            match self.post(&body, timeout) {
                Ok(()) => break Ok(()),
                Err(e) => match self.hook.pauses.get(attempts - 1) {
                    Some(pause) if e.try_again && stop_at.is_none() => self.pause(*pause),
                    _ => break Err(e.reason),
                },
            }
        });
        let mut s = self.lock();
        match result {
            Ok(()) => {
                s.sent += 1;
                s.last_sent_at = Some(now_ms());
            }
            Err(reason) => {
                eprintln!("hairspring-server: webhook: the message for run {run_id} was not delivered (attempts: {attempts}): {reason}");
                s.failed += 1;
                s.failures.push_front(Failure {
                    run_id: run_id.to_string(),
                    at: now_ms(),
                    reason,
                    attempts,
                });
                s.failures.truncate(MAX_FAILURES);
            }
        }
    }

    /// Waits before another attempt, or until the server stops.
    fn pause(&self, how_long: Duration) {
        let _ = self
            .changed
            .wait_timeout_while(self.lock(), how_long, |s| s.stop_at.is_none());
    }

    /// The message. These fields are all that is ever sent; nothing of them is a program's output.
    fn message(&self, svc: &Service, run_id: &str) -> Result<String, String> {
        let unread = || "the run could not be read".to_string();
        let run = svc.store().get_run(run_id).map_err(|_| unread())?;
        let run = run.ok_or_else(unread)?;
        let failures = svc.store().list_failures(run_id).map_err(|_| unread())?;
        Ok(json!({
            "run_id": run.id,
            "target": run.target,
            "status": run.state.as_str(),
            "counts": {
                "trials": run.trials,
                "inconclusive": run.inconclusive,
                "steps": run.steps,
                "failures": failures.len(),
            },
            "link": self.public_url.of_run(&run.id),
        })
        .to_string())
    }

    fn post(&self, body: &str, timeout: Duration) -> Result<(), NotDelivered> {
        let timestamp = (now_ms() / 1000).to_string();
        let signed = signature(self.hook.secret.bytes(), &timestamp, body.as_bytes());
        let answer = self
            .agent
            .post(self.hook.url.full())
            .config()
            .timeout_global(Some(timeout))
            .build()
            .header("Content-Type", "application/json")
            .header(TIMESTAMP_HEADER, timestamp)
            .header(SIGNATURE_HEADER, signed)
            .send(body);
        // The body of the answer is not read.
        let code = match answer {
            Ok(answer) => answer.status().as_u16(),
            Err(e) => {
                return Err(NotDelivered {
                    reason: reason_of(&e).to_string(),
                    try_again: true,
                })
            }
        };
        match code {
            200..=299 => Ok(()),
            300..=399 => Err(NotDelivered {
                reason: format!("the receiver answered {code}, a redirect, which is not followed"),
                try_again: false,
            }),
            _ => Err(NotDelivered {
                reason: format!("the receiver answered {code}"),
                try_again: code == 408 || code == 429 || code >= 500,
            }),
        }
    }
}

/// An error in fixed words: the library's own may name the address.
fn reason_of(e: &ureq::Error) -> &'static str {
    match e {
        ureq::Error::Timeout(_) => "the receiver did not answer in time",
        ureq::Error::HostNotFound => "the receiver's host name was not found",
        ureq::Error::Tls(_) | ureq::Error::Rustls(_) => {
            "no secure connection to the receiver could be made"
        }
        _ => "no connection to the receiver could be made",
    }
}
