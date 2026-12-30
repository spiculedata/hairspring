//! A real remote worker against a real server: the worker reports the inputs of the job it runs, and the server keeps
//! them, and what the backend says before its first trial reaches the run's events. Removing either report fails a test.
use hairspring_core::bundle::Bundle;
use hairspring_engine::backend::{Backend, Progress, RunRequest};
use hairspring_engine::config::{Budget, Config, TargetKind, TargetSpec};
use hairspring_engine::engine::Engine;
use hairspring_engine::report::{ReplayOutcome, RunOutcome};
use hairspring_engine::EngineError;
use hairspring_server::{start, Auth, ServerConfig};
use hairspring_service::Service;
use hairspring_store::{SqliteStore, Store};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const RUN: &str = "run-token-0123456789abcdef";

fn get_json(agent: &ureq::Agent, url: &str) -> Value {
    let mut resp = agent
        .get(url)
        .header("Authorization", format!("Bearer {RUN}"))
        .call()
        .expect("transport ok");
    serde_json::from_str(&resp.body_mut().read_to_string().unwrap()).unwrap()
}

/// Runs `target` on a real remote worker and returns the store, the run's id and the text of its event stream.
fn run_remotely(engine: Engine, target: &str) -> (Arc<dyn Store>, String, String) {
    let engine = Arc::new(engine);
    let store: Arc<dyn Store> = Arc::new(SqliteStore::open_in_memory().unwrap());
    let auth = Auth::from_spec(&format!("{RUN}:run")).unwrap();
    let mut cfg = ServerConfig::new("127.0.0.1:0".parse().unwrap(), auth);
    cfg.embedded_workers = 0;
    cfg.rate_limit_per_min = 0;
    let srv = start(cfg, Service::new(store.clone()), (*engine).clone()).expect("server starts");
    let addr = srv.addr();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into();
    let mut created = agent
        .post(format!("http://{addr}/api/runs"))
        .header("Authorization", format!("Bearer {RUN}"))
        .header("Content-Type", "application/json")
        .send(
            json!({"target": target, "seed": 1,
                     "budget": {"max_steps": 1000, "max_trials": 3, "wall_secs": 30}})
            .to_string(),
        )
        .expect("transport ok");
    let body: Value = serde_json::from_str(&created.body_mut().read_to_string().unwrap()).unwrap();
    let run_id = body["run"]["id"].as_str().unwrap().to_string();

    let stop = Arc::new(AtomicBool::new(false));
    let (stop2, engine2) = (stop.clone(), engine.clone());
    let worker = std::thread::spawn(move || {
        let mut cfg =
            hairspring_worker::WorkerConfig::new(format!("http://{addr}"), "remote-inputs");
        cfg.token = Some(RUN.to_string());
        cfg.poll = Duration::from_millis(50);
        hairspring_worker::run_loop(&engine2, &cfg, &stop2)
    });
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let run = get_json(&agent, &format!("http://{addr}/api/runs/{run_id}"));
        if matches!(run["run"]["state"].as_str(), Some("passed" | "failed")) {
            break;
        }
        assert!(Instant::now() < deadline, "run never finished: {run}");
        std::thread::sleep(Duration::from_millis(50));
    }
    stop.store(true, Ordering::SeqCst);
    worker.join().unwrap().unwrap();
    let mut events = agent
        .get(format!("http://{addr}/api/runs/{run_id}/events"))
        .header("Authorization", format!("Bearer {RUN}"))
        .call()
        .expect("transport ok");
    let events = events.body_mut().read_to_string().unwrap();
    (store, run_id, events)
}

#[test]
fn a_remote_worker_reports_the_inputs_of_the_run_it_executes() {
    let registry = Arc::new(hairspring_engine::demos::default_registry());
    let engine = Engine::new(registry.clone(), Config::from_registry(&registry));
    let (store, run_id, events) = run_remotely(engine, "pubsub-atomic");
    assert!(
        !events.contains("input_id"),
        "this backend has none: {events}"
    );
    let stored = store
        .get_run_inputs(&run_id)
        .unwrap()
        .expect("the worker reported the inputs of its run");
    assert_eq!(stored.scheme, "sim/1");
    assert!(
        stored.reporter_id.starts_with("wrk_"),
        "{}",
        stored.reporter_id
    );
    assert!(
        !stored.reporter_trusted,
        "a remote worker is untrusted until an administrator says so"
    );
    assert_eq!(stored.attempt, 1);
    assert!(stored.missing.is_empty());
    let names: Vec<&str> = stored.fields.keys().map(String::as_str).collect();
    assert_eq!(names, ["backend", "hairspring_sha", "target"]);
}

/// Says what it runs, and what it is doing, before its only trial.
struct SaysItsInput;

impl Backend for SaysItsInput {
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
        _: Budget,
        progress: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<RunOutcome, EngineError> {
        progress(Progress {
            steps: 0,
            trials: 0,
            message: "getting ready".into(),
            input_id: Some("ab8ad84e25a2".into()),
        });
        Ok(RunOutcome::passed(1, 1, 1))
    }
    fn replay(&self, _: &TargetSpec, _: &Bundle) -> Result<ReplayOutcome, EngineError> {
        Err(EngineError::Replay("unsupported".into()))
    }
}

#[test]
fn a_remote_worker_passes_on_the_input_id_its_backend_gives() {
    let registry = Arc::new(hairspring_engine::demos::default_registry());
    let config = Config::parse("[target.t]\nkind = \"wasm\"\nmodule = \"x.wasm\"\n")
        .unwrap()
        .with_registry_defaults(&registry);
    let engine = Engine::new(registry, config).with_backend(Arc::new(SaysItsInput));
    let (_, _, events) = run_remotely(engine, "t");
    assert!(events.contains("getting ready"), "{events}");
    assert!(events.contains(r#""input_id":"ab8ad84e25a2""#), "{events}");
}
