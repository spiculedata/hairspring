//! A real remote worker against a real server: a trial whose catalog alone is over the limit of one request.
use hairspring_core::bundle::Bundle;
use hairspring_engine::backend::{Backend, Progress, RunRequest};
use hairspring_engine::config::{Budget, Config, TargetKind, TargetSpec};
use hairspring_engine::engine::Engine;
use hairspring_engine::report::{ReplayOutcome, RunOutcome};
use hairspring_engine::sweep::{assemble, SweepEnd};
use hairspring_engine::trial_log::{ReportedVerdict, TrialReport};
use hairspring_engine::EngineError;
use hairspring_props::limits::{MAX_IDS_PER_PROC, MAX_IDS_PER_RUN, MAX_MSG_BYTES};
use hairspring_props::{
    AssertKind, CatalogRow, CatalogUpdate, RunCatalog, TrialEvents, TrialProps,
};
use hairspring_server::{start, Auth, RunningServer, ServerConfig};
use hairspring_service::{Service, StartRun};
use hairspring_store::{RunState, SqliteStore, Store};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const RUN: &str = "run-token-0123456789abcdef";
const TRIALS: u64 = 3;
/// The server's request body limit.
const BODY_LIMIT: usize = 2 * 1024 * 1024;

/// A program that declares and reaches as many properties as one process may, each with the longest message.
fn props() -> TrialProps {
    let msg = "m".repeat(MAX_MSG_BYTES);
    let mut text = String::from(
        "HAIRSPRING_EVENT {\"v\":1,\"kind\":\"hello\",\"sdk\":\"c\",\"sdk_version\":\"0.1.0\",\"proc\":\"p1\",\"catalog_hash\":\"x\",\"signal_handlers\":false}\n",
    );
    for i in 0..MAX_IDS_PER_PROC {
        text.push_str(&format!("HAIRSPRING_EVENT {{\"v\":1,\"kind\":\"catalog\",\"proc\":\"p1\",\"id\":\"a.id{i}\",\"type\":\"always\",\"must_hit\":true,\"msg\":\"{msg}\"}}\n"));
        text.push_str(&format!("HAIRSPRING_EVENT {{\"v\":1,\"kind\":\"assert\",\"proc\":\"p1\",\"id\":\"a.id{i}\",\"hits\":1,\"trues\":1,\"falses\":0}}\n"));
    }
    text.push_str(&format!("HAIRSPRING_EVENT {{\"v\":1,\"kind\":\"end\",\"proc\":\"p1\",\"reason\":\"exit\",\"status\":0,\"sites\":{n},\"evals\":{n},\"dropped\":0,\"threads\":0}}\n", n = MAX_IDS_PER_PROC));
    TrialEvents::from_output(text.as_bytes()).fold()
}

/// Every trial passes and reaches every property. The first brings the whole catalog.
struct ManyProperties;

impl Backend for ManyProperties {
    fn id(&self) -> &'static str {
        "wasm"
    }
    fn supports(&self, kind: &TargetKind) -> bool {
        matches!(kind, TargetKind::Wasm { .. })
    }
    fn run(
        &self,
        _: &TargetSpec,
        req: &RunRequest,
        budget: Budget,
        _: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<RunOutcome, EngineError> {
        let props = props();
        let mut catalog = RunCatalog::new();
        let mut rows = Vec::new();
        for n in 0..budget.max_trials {
            let rec = std::mem::take(&mut catalog).record(&props, false, MAX_IDS_PER_RUN);
            catalog = rec.catalog;
            let row = TrialReport {
                catalog: rec.updates,
                digest: rec.digest.encode(),
                ..TrialReport::without_events(n, req.seed + n, ReportedVerdict::Pass, "", 1)
            };
            req.judged_trial(&row);
            rows.push(row);
        }
        let first = serde_json::to_vec(&rows[0].catalog).unwrap().len();
        assert!(first > BODY_LIMIT, "the fixture is too small: {first}");
        Ok(assemble(SweepEnd {
            steps_executed: rows.len() as u64,
            rows,
            failure: None,
            elapsed_ms: 1,
        }))
    }
    fn replay(&self, _: &TargetSpec, _: &Bundle) -> Result<ReplayOutcome, EngineError> {
        Err(EngineError::Replay("unsupported".into()))
    }
}

struct Rig {
    engine: Engine,
    store: Arc<dyn Store>,
    svc: Service,
    srv: RunningServer,
    run: String,
}

/// A server without workers of its own, and a queued run of [`TRIALS`] trials.
fn rig() -> Rig {
    let registry = Arc::new(hairspring_engine::demos::default_registry());
    let config = Config::parse("[target.t]\nkind = \"wasm\"\nmodule = \"x.wasm\"\n")
        .unwrap()
        .with_registry_defaults(&registry);
    let engine = Engine::new(registry, config).with_backend(Arc::new(ManyProperties));
    let store: Arc<dyn Store> = Arc::new(SqliteStore::open_in_memory().unwrap());
    let svc = Service::new(store.clone());
    let auth = Auth::from_spec(&format!("{RUN}:run")).unwrap();
    let mut cfg = ServerConfig::new("127.0.0.1:0".parse().unwrap(), auth);
    cfg.embedded_workers = 0;
    cfg.rate_limit_per_min = 0;
    let srv = start(cfg, svc.clone(), engine.clone()).expect("server starts");
    let start_run = StartRun {
        target: "t".into(),
        seed: Some(1),
        budget: Some(Budget {
            max_steps: 1000,
            max_trials: TRIALS,
            wall_secs: 60,
        }),
    };
    let run = svc.start_run(&engine, &start_run).unwrap().id;
    Rig {
        engine,
        store,
        svc,
        srv,
        run,
    }
}

#[test]
fn a_trial_whose_catalog_is_over_the_request_limit_is_stored_whole() {
    let Rig {
        engine,
        store,
        srv,
        run,
        ..
    } = rig();
    let mut worker = hairspring_worker::WorkerConfig::new(format!("http://{}", srv.addr()), "w");
    worker.token = Some(RUN.to_string());
    worker.poll = Duration::from_millis(50);
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        let looping = s.spawn(|| hairspring_worker::run_loop(&engine, &worker, &stop));
        let until = Instant::now() + Duration::from_secs(120);
        while !store.get_run(&run).unwrap().unwrap().state.is_terminal() {
            assert!(Instant::now() < until, "the run never ended");
            std::thread::sleep(Duration::from_millis(20));
        }
        stop.store(true, Ordering::SeqCst);
        looping.join().unwrap().unwrap();
    });
    let done = store.get_run(&run).unwrap().unwrap();
    assert_eq!(
        (
            store.count_trials(&run).unwrap(),
            done.catalog_size,
            done.ingest_incomplete,
            done.state
        ),
        (TRIALS, MAX_IDS_PER_PROC as u64, false, RunState::Passed),
        "{:?}",
        done.error
    );
}

/// Posts `body` to the trials endpoint of `job` and gives the status and the answer.
fn post(srv: &RunningServer, job: &str, body: &Value) -> (u16, String) {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let mut resp = agent
        .post(format!(
            "http://{}/api/worker/jobs/{job}/trials",
            srv.addr()
        ))
        .header("Content-Type", "application/json")
        .header("Authorization", format!("Bearer {RUN}"))
        .send(body.to_string())
        .expect("an answer");
    let text = resp.body_mut().read_to_string().unwrap_or_default();
    (resp.status().as_u16(), text)
}

fn rows(from: u32, n: u32) -> Vec<CatalogUpdate> {
    (from..from + n)
        .map(|idx| CatalogUpdate {
            idx,
            row: CatalogRow {
                id: format!("a.id{idx}"),
                kind: AssertKind::Always,
                msg: String::new(),
                loc: None,
                decided: true,
            },
        })
        .collect()
}

#[test]
fn catalog_rows_sent_ahead_keep_every_rule_of_a_trials_own() {
    let r = rig();
    let (worker, secret) = r.svc.register_remote_worker("w", "{}").unwrap();
    let job = r.svc.lease(&worker.id).unwrap().expect("a job").job_id;
    let send = |secret: &str, catalog: &[CatalogUpdate], trials: Value| {
        let body = json!({ "worker_id": worker.id, "worker_secret": secret, "trials": trials, "catalog": catalog });
        post(&r.srv, &job, &body)
    };
    let held = || r.store.get_catalog(&r.run).unwrap().len();
    let ok = |n: u32| (200, format!("{{\"catalog_rows\":{n},\"ok\":true}}"));

    assert_eq!(send("guess", &rows(0, 2), json!([])).0, 400);
    let trial = TrialReport::without_events(0, 1, ReportedVerdict::Pass, "", 1);
    let (status, why) = send(&secret, &rows(0, 2), json!([trial]));
    assert_eq!(status, 400);
    assert!(why.contains("not both"), "{why}");
    let (status, why) = send(&secret, &rows(1, 2), json!([]));
    assert_eq!(status, 400);
    assert!(why.contains("skips an index"), "{why}");
    assert_eq!(held(), 0, "nothing of a refused request is stored");

    assert_eq!(send(&secret, &rows(0, 2), json!([])), ok(2));
    assert_eq!(send(&secret, &rows(0, 2), json!([])), ok(2), "a repeat");
    assert_eq!(held(), 2);
    let mut changed = rows(1, 1);
    changed[0].row.msg = "other".into();
    let (status, why) = send(&secret, &changed, json!([]));
    assert_eq!(status, 400);
    assert!(why.contains("a decided row cannot change"), "{why}");
    let most = MAX_IDS_PER_RUN as u32;
    assert_eq!(send(&secret, &rows(2, most - 2), json!([])), ok(most - 2));
    assert_eq!(
        send(&secret, &rows(0, 2), json!([])),
        ok(2),
        "an early part again, after a later one"
    );
    let (status, why) = send(&secret, &rows(most, 1), json!([]));
    assert_eq!(status, 400);
    assert!(why.contains("at most 16384 ids"), "{why}");
    r.svc.cancel_run(&r.run).unwrap();
    assert_eq!(send(&secret, &rows(0, 1), json!([])).0, 400);
    assert_eq!(held(), MAX_IDS_PER_RUN);
}
