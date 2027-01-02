//! A target whose run goes on until it is told to stop, and what the tests of long runs need around it.
#![allow(dead_code)]
use hairspring_core::bundle::Bundle;
use hairspring_engine::backend::{Backend, Progress, RunRequest};
use hairspring_engine::config::{Budget, Config, TargetKind, TargetSpec};
use hairspring_engine::engine::Engine;
use hairspring_engine::report::{ReplayOutcome, RunOutcome};
use hairspring_engine::EngineError;
use hairspring_server::{start, Auth, RunningServer, ServerConfig};
use hairspring_service::Service;
use hairspring_store::{RunState, SqliteStore, Store};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const RUN: &str = "run-token-0123456789abcdef";
pub const READ: &str = "read-token-0123456789abcdef";
pub const ADMIN: &str = "admin-token-0123456789abcdef";

/// Notes the time it was given and then goes on until it is told to stop, or until `enough` is set.
#[derive(Clone, Default)]
pub struct Endless {
    pub given_secs: Arc<AtomicU64>,
    pub enough: Arc<AtomicBool>,
    pub ended: Arc<AtomicBool>,
}

impl Backend for Endless {
    fn id(&self) -> &'static str {
        "wasm"
    }
    fn supports(&self, kind: &TargetKind) -> bool {
        matches!(kind, TargetKind::Wasm { .. })
    }
    fn run(
        &self,
        _: &TargetSpec,
        _: &RunRequest,
        budget: Budget,
        progress: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<RunOutcome, EngineError> {
        self.ended.store(false, Ordering::SeqCst);
        self.given_secs.store(budget.wall_secs, Ordering::SeqCst);
        let mut go_on = true;
        while go_on && !self.enough.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(20));
            go_on = progress(Progress {
                steps: 1,
                trials: 1,
                message: "going".into(),
                input_id: None,
            });
        }
        self.ended.store(true, Ordering::SeqCst);
        Ok(match go_on {
            true => RunOutcome::passed(1, 1, 1),
            false => RunOutcome::error("cancelled"),
        })
    }
    fn replay(&self, _: &TargetSpec, _: &Bundle) -> Result<ReplayOutcome, EngineError> {
        Err(EngineError::Replay("unsupported".into()))
    }
}

/// An engine with the target `t`, whose own time limit is over a day.
pub fn engine(backend: &Endless) -> Engine {
    let text =
        "[target.t]\nkind = \"wasm\"\nmodule = \"x.wasm\"\n[target.t.budget]\nwall_secs = 90000\n";
    let registry = Arc::new(hairspring_engine::demos::default_registry());
    Engine::new(registry, Config::parse(text).unwrap()).with_backend(Arc::new(backend.clone()))
}

pub fn config(workers: usize) -> ServerConfig {
    let auth = Auth::from_spec(&format!("{RUN}:run,{READ}:read,{ADMIN}:admin")).unwrap();
    let mut cfg = ServerConfig::new("127.0.0.1:0".parse().unwrap(), auth);
    cfg.embedded_workers = workers;
    cfg.rate_limit_per_min = 0;
    cfg
}

pub fn memory() -> Arc<dyn Store> {
    Arc::new(SqliteStore::open_in_memory().unwrap())
}

pub fn serve(cfg: ServerConfig, store: &Arc<dyn Store>, backend: &Endless) -> RunningServer {
    start(cfg, Service::new(store.clone()), engine(backend)).expect("server starts")
}

/// The status and the body of an answer: a `POST` of `body` when there is one, else a `GET`.
pub fn asked(srv: &RunningServer, token: &str, path: &str, body: Option<&Value>) -> (u16, Value) {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into();
    let url = format!("http://{}{path}", srv.addr());
    let bearer = format!("Bearer {token}");
    let mut answer = match body {
        Some(body) => agent
            .post(url)
            .header("Authorization", bearer)
            .header("Content-Type", "application/json")
            .send(body.to_string()),
        None => agent.get(url).header("Authorization", bearer).call(),
    }
    .expect("transport ok");
    let text = answer.body_mut().read_to_string().unwrap();
    (
        answer.status().as_u16(),
        serde_json::from_str(&text).unwrap_or(Value::Null),
    )
}

pub fn ask(srv: &RunningServer, token: &str, path: &str, body: Option<&Value>) -> Value {
    asked(srv, token, path, body).1
}

pub fn start_run(srv: &RunningServer, wall_secs: u64) -> String {
    let body = json!({"target": "t", "seed": 1, "budget": {"wall_secs": wall_secs}});
    let made = ask(srv, RUN, "/api/runs", Some(&body));
    made["run"]["id"].as_str().expect("a run").to_string()
}

pub fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "never happened: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub fn state(store: &Arc<dyn Store>, run: &str) -> RunState {
    store.get_run(run).unwrap().unwrap().state
}

/// A remote worker of `srv`; it stops when the returned flag is set.
pub fn remote_worker(srv: &RunningServer, backend: &Endless) -> (Arc<AtomicBool>, JoinHandle<()>) {
    remote_worker_at(srv.addr(), backend, Duration::from_secs(30))
}

/// The same for a server reached at `addr`, with its time between two renewals of a silent run.
pub fn remote_worker_at(
    addr: SocketAddr,
    backend: &Endless,
    heartbeat: Duration,
) -> (Arc<AtomicBool>, JoinHandle<()>) {
    let stop = Arc::new(AtomicBool::new(false));
    let mut cfg = hairspring_worker::WorkerConfig::new(format!("http://{addr}"), "remote");
    cfg.heartbeat = heartbeat;
    cfg.token = Some(RUN.to_string());
    cfg.poll = Duration::from_millis(20);
    let (engine, flag) = (engine(backend), stop.clone());
    let worker = std::thread::spawn(move || {
        hairspring_worker::run_loop(&engine, &cfg, &flag).unwrap();
    });
    (stop, worker)
}
