//! `GET /api/runs/ID` carries the notes a run finished with (for example that a program never picked up its seed), so that a
//! result read there is read with them. They are text from a worker, so they are bounded and kept to one line.
use hairspring_engine::config::{Budget, Config};
use hairspring_engine::engine::Engine;
use hairspring_engine::report::RunOutcome;
use hairspring_server::{start, Auth, ServerConfig};
use hairspring_service::{Service, StartRun};
use hairspring_store::{SqliteStore, Store};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

const READ: &str = "read-token-0123456789abcdef";
const NOTE: &str = "In 3 of 3 trials the program never picked up its seed <b>x</b>";

fn run_with(warnings: Vec<String>) -> Value {
    let registry = Arc::new(hairspring_engine::demos::default_registry());
    let engine = Engine::new(registry.clone(), Config::from_registry(&registry));
    let store: Arc<dyn Store> = Arc::new(SqliteStore::open_in_memory().unwrap());
    let svc = Service::new(store);
    let run = svc
        .start_run(
            &engine,
            &StartRun {
                target: "lock-lease".into(),
                seed: Some(1),
                budget: Some(Budget {
                    max_steps: 1000,
                    max_trials: 3,
                    wall_secs: 30,
                }),
            },
        )
        .unwrap();
    let worker = Service::local_worker_id();
    let job = svc.lease(&worker).unwrap().expect("a job");
    let outcome = RunOutcome::passed(3, 3, 5).with_warnings(warnings);
    svc.complete(&job.job_id, &worker, &outcome).unwrap();
    let auth = Auth::from_spec(&format!("{READ}:read")).unwrap();
    let mut cfg = ServerConfig::new("127.0.0.1:0".parse().unwrap(), auth);
    cfg.embedded_workers = 0;
    cfg.rate_limit_per_min = 0;
    let server = start(cfg, svc, engine).expect("server starts");
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into();
    let mut resp = agent
        .get(format!("http://{}/api/runs/{}", server.addr(), run.id))
        .header("Authorization", format!("Bearer {READ}"))
        .call()
        .expect("transport ok");
    serde_json::from_str(&resp.body_mut().read_to_string().unwrap()).unwrap()
}

#[test]
fn a_run_read_over_http_carries_its_warnings() {
    let v = run_with(vec![format!("{NOTE}\nsecond line")]);
    let w = v["warnings"]
        .as_array()
        .expect("warnings are in the answer");
    assert_eq!(w.len(), 1, "{v}");
    let text = w[0].as_str().unwrap();
    assert!(text.contains("never picked up its seed"), "{text}");
    assert!(!text.contains('\n'), "kept to one line: {text:?}");
}

#[test]
fn a_run_without_warnings_has_no_field() {
    let v = run_with(Vec::new());
    assert!(v.get("warnings").is_none(), "{v}");
}
