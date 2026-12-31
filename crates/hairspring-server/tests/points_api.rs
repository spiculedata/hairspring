//! `/api/runs/ID/points`: who may list and start branches, and what is refused. The machine side has its own tests.
use hairspring_core::bundle::Bundle;
use hairspring_engine::backend::{Backend, Progress, RunRequest};
use hairspring_engine::branch::{BranchReceipt, ReachedStep, SavedPoint};
use hairspring_engine::config::{Budget, Config, TargetKind, TargetSpec};
use hairspring_engine::engine::Engine;
use hairspring_engine::report::{ReplayOutcome, RunOutcome};
use hairspring_engine::trial_log::{ReportedVerdict, TrialReport};
use hairspring_engine::EngineError;
use hairspring_server::{start, Auth, RunningServer, ServerConfig};
use hairspring_service::{Service, StartRun};
use hairspring_store::{SqliteStore, Store};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const READ: &str = "read-token-0123456789abcdef";
const RUN: &str = "run-token-0123456789abcdef0";
const ID: &str = "0123456789ab0123456789ab0123456789ab0123456789ab0123456789ab0123";

fn engine() -> Engine {
    let registry = Arc::new(hairspring_engine::demos::default_registry());
    let config = Config::parse("[target.p]\nkind = \"process\"\nbackend = \"dhyve\"\nrootfs = \"r\"\ncommand = [\"/p\"]\nbranch_points = true\n").unwrap();
    Engine::new(registry, config)
}

/// A server with one finished run of a target with `branch_points`, whose result a worker sent.
fn serve() -> (RunningServer, String) {
    let engine = engine();
    let store: Arc<dyn Store> = Arc::new(SqliteStore::open_in_memory().unwrap());
    let svc = Service::new(store);
    let request = StartRun {
        target: "p".into(),
        seed: Some(7),
        budget: None,
    };
    let run = svc.start_run(&engine, &request).unwrap();
    let worker = Service::local_worker_id();
    let job = svc.lease(&worker).unwrap().unwrap();
    let outcome = RunOutcome {
        trial_log: vec![TrialReport {
            behaviour_hash: Some("b7".into()),
            ..TrialReport::without_events(0, 7, ReportedVerdict::Pass, "", 1)
        }],
        saved_point: Some(SavedPoint {
            input_id: ID.into(),
            save_count: 9,
            branch: None,
            lines: vec![],
            answer: None,
        }),
        ..RunOutcome::passed(0, 1, 5)
    };
    svc.complete(&job.job_id, &worker, &outcome).unwrap();
    let auth = Auth::from_spec(&format!("{READ}:read,{RUN}:run")).unwrap();
    let mut cfg = ServerConfig::new("127.0.0.1:0".parse().unwrap(), auth);
    cfg.embedded_workers = 0;
    cfg.rate_limit_per_min = 0;
    (start(cfg, svc, engine).expect("server starts"), run.id)
}

fn call(server: &RunningServer, token: &str, path: &str, body: Option<Value>) -> (u16, Value) {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .build()
        .into();
    let url = format!("http://{}{path}", server.addr());
    let bearer = format!("Bearer {token}");
    let mut resp = match body {
        Some(b) => agent
            .post(url)
            .header("Authorization", bearer)
            .header("Content-Type", "application/json")
            .send(b.to_string()),
        None => agent.get(url).header("Authorization", bearer).call(),
    }
    .expect("transport ok");
    let status = resp.status().as_u16();
    let text = resp.body_mut().read_to_string().unwrap();
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

#[test]
fn a_reader_lists_points_and_only_the_run_role_starts_a_branch() {
    let (server, run) = serve();
    let path = format!("/api/runs/{run}/points");
    let (status, v) = call(&server, READ, &path, None);
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["available"], true);
    assert_eq!((&v["input_id"], &v["save_count"]), (&json!(ID), &json!(9)));
    assert_eq!(v["branches"], json!([]));
    let body = json!({"trial": 0, "at": {"branches": 500}, "seeds": 10, "first_seed": "100"});
    assert_eq!(call(&server, READ, &path, Some(body.clone())).0, 403);
    assert_eq!(call(&server, "nobody-0123456789abcdef", &path, None).0, 401);
    let (status, v) = call(&server, RUN, &path, Some(body));
    assert_eq!(status, 201, "{v}");
    let (_, listed) = call(&server, READ, &path, None);
    let b = &listed["branches"][0];
    assert_eq!(b["run_id"], v["run"]["id"]);
    assert_eq!(
        (&b["state"], &b["branches"]),
        (&json!("queued"), &json!(500))
    );
    assert_eq!(
        (&b["first_seed"], &b["checked"]),
        (&json!("100"), &Value::Null)
    );
}

/// Plays the backend of a worker: with a branch to run it gives the receipt of what it was asked.
struct Answers;

impl Backend for Answers {
    fn id(&self) -> &'static str {
        "dhyve"
    }
    fn supports(&self, kind: &TargetKind) -> bool {
        matches!(kind, TargetKind::Process { .. })
    }
    fn takes_branches(&self) -> bool {
        true
    }
    fn run(
        &self,
        _: &TargetSpec,
        req: &RunRequest,
        budget: Budget,
        _: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<RunOutcome, EngineError> {
        let receipt = req.branch.as_ref().map(|asked| BranchReceipt {
            run_id: asked.run_id.clone(),
            trial: asked.trial,
            checked: true,
            same_devices: true,
            steps: vec![ReachedStep {
                seed: asked.steps[0].seed,
                branches: 500,
                behaviour: asked.steps[0].behaviour.clone().unwrap_or_default(),
            }],
            line: None,
        });
        let trial = |i| TrialReport {
            behaviour_hash: Some(format!("b{i}")),
            ..TrialReport::without_events(i, req.seed + i, ReportedVerdict::Pass, "", 1)
        };
        Ok(RunOutcome {
            trial_log: (0..budget.max_trials).map(trial).collect(),
            saved_point: Some(SavedPoint {
                input_id: ID.into(),
                save_count: 9,
                branch: receipt,
                lines: vec![],
                answer: None,
            }),
            ..RunOutcome::passed(0, budget.max_trials, 5)
        })
    }
    fn replay(&self, _: &TargetSpec, _: &Bundle) -> Result<ReplayOutcome, EngineError> {
        Err(EngineError::Replay("unsupported".into()))
    }
}

#[test]
fn a_remote_worker_is_given_the_branch_and_its_receipt_is_kept() {
    let (server, run) = serve();
    let path = format!("/api/runs/{run}/points");
    let body = json!({"trial": 0, "at": {"branches": 500}, "seeds": 3, "first_seed": "100"});
    let (status, v) = call(&server, RUN, &path, Some(body));
    assert_eq!(status, 201, "{v}");
    let stop = Arc::new(AtomicBool::new(false));
    let (stop2, addr) = (stop.clone(), server.addr());
    let worker = std::thread::spawn(move || {
        let engine = engine().with_backend(Arc::new(Answers));
        let mut cfg = hairspring_worker::WorkerConfig::new(format!("http://{addr}"), "remote");
        cfg.token = Some(RUN.to_string());
        cfg.poll = Duration::from_millis(50);
        hairspring_worker::run_loop(&engine, &cfg, &stop2)
    });
    let deadline = Instant::now() + Duration::from_secs(60);
    let listed = loop {
        let (_, listed) = call(&server, READ, &path, None);
        let state = listed["branches"][0]["state"].clone();
        if state != "queued" && state != "running" {
            break listed;
        }
        assert!(Instant::now() < deadline, "never finished: {listed}");
        std::thread::sleep(Duration::from_millis(50));
    };
    stop.store(true, Ordering::SeqCst);
    worker.join().unwrap().unwrap();
    let b = &listed["branches"][0];
    assert_eq!(
        (&b["state"], &b["checked"]),
        (&json!("passed"), &json!(true)),
        "{b}"
    );
    assert_eq!((&b["trials"], &b["violations"]), (&json!(3), &json!(0)));
}

#[test]
fn what_is_wrong_with_a_request_is_said() {
    let (server, run) = serve();
    let path = format!("/api/runs/{run}/points");
    let at = json!({"branches": 5});
    for (body, status, part) in [
        (json!({"trial": 3, "at": at, "seeds": 1}), 404, ""),
        (json!({"trial": 0, "at": at, "seeds": 0}), 400, "1 to 1000"),
        (
            json!({"trial": 0, "at": at, "seeds": 1, "x": 1}),
            400,
            "unknown field",
        ),
        (
            json!({"trial": 0, "at": at, "seeds": 1, "first_seed": "7"}),
            400,
            "must not include 7",
        ),
    ] {
        let (got, v) = call(&server, RUN, &path, Some(body));
        assert_eq!(got, status, "{v}");
        assert!(v.to_string().contains(part), "{v}");
    }
    for id in ["run_0000000000000000", "x"] {
        let (got, _) = call(&server, READ, &format!("/api/runs/{id}/points"), None);
        assert_eq!(got, 404);
    }
}
