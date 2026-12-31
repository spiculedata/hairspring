//! A real remote worker against a real server: the trials it has judged are on the server while its run goes on, and a
//! cancel keeps them.
use hairspring_core::bundle::Bundle;
use hairspring_engine::backend::{Backend, Progress, RunRequest};
use hairspring_engine::config::{Budget, Config, TargetKind, TargetSpec};
use hairspring_engine::engine::Engine;
use hairspring_engine::report::{ReplayOutcome, RunOutcome};
use hairspring_engine::sweep::{assemble, assemble_error, SweepEnd};
use hairspring_engine::trial_log::{ReportedVerdict, TrialReport};
use hairspring_engine::EngineError;
use hairspring_server::{start, Auth, ServerConfig};
use hairspring_service::{Service, StartRun};
use hairspring_store::{RunState, SqliteStore, Store};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const RUN: &str = "run-token-0123456789abcdef";
const TRIALS: u64 = 8;

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < until, "never happened: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Every trial passes but the fourth. Before the sixth it waits for the gate.
struct Gated(Arc<AtomicBool>);

impl Backend for Gated {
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
        progress: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<RunOutcome, EngineError> {
        let mut rows = Vec::new();
        let end = |rows: Vec<TrialReport>| SweepEnd {
            steps_executed: rows.len() as u64,
            rows,
            failure: None,
            elapsed_ms: 1,
        };
        for n in 0..budget.max_trials {
            if n == 5 {
                wait_until("the gate is opened", || self.0.load(Ordering::SeqCst));
            }
            let verdict = match n {
                3 => ReportedVerdict::Violation,
                _ => ReportedVerdict::Pass,
            };
            let row = TrialReport::without_events(n, req.seed + n, verdict, "", 1);
            req.judged_trial(&row);
            rows.push(row);
            let go_on = progress(Progress {
                steps: n,
                trials: n + 1,
                message: String::new(),
                input_id: None,
            });
            if !go_on {
                return Ok(assemble_error("cancelled", end(rows)));
            }
        }
        Ok(assemble(end(rows)))
    }
    fn replay(&self, _: &TargetSpec, _: &Bundle) -> Result<ReplayOutcome, EngineError> {
        Err(EngineError::Replay("unsupported".into()))
    }
}

/// Runs the gated target on a remote worker; `meanwhile` acts while the run waits at the gate, with five trials judged.
fn run_gated(meanwhile: impl FnOnce(&Service, &str)) -> (Arc<dyn Store>, String) {
    let registry = Arc::new(hairspring_engine::demos::default_registry());
    let config = Config::parse("[target.t]\nkind = \"wasm\"\nmodule = \"x.wasm\"\n")
        .unwrap()
        .with_registry_defaults(&registry);
    let gate = Arc::new(AtomicBool::new(false));
    let engine = Engine::new(registry, config).with_backend(Arc::new(Gated(gate.clone())));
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
    let mut worker = hairspring_worker::WorkerConfig::new(format!("http://{}", srv.addr()), "w");
    worker.token = Some(RUN.to_string());
    worker.poll = Duration::from_millis(50);
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        let looping = s.spawn(|| hairspring_worker::run_loop(&engine, &worker, &stop));
        wait_until("five trials on the server", || {
            store.count_trials(&run).unwrap() == 5
        });
        meanwhile(&svc, &run);
        gate.store(true, Ordering::SeqCst);
        wait_until("the job is over", || {
            store.leased_job_count(0).unwrap() == 0
        });
        stop.store(true, Ordering::SeqCst);
        looping.join().unwrap().unwrap();
    });
    (store, run)
}

#[test]
fn a_remote_run_shows_its_trials_while_it_goes_on_and_ends_whole() {
    let (store, run) = run_gated(|svc, run| {
        let now = svc.get_run(run).unwrap().unwrap().run;
        assert_eq!(now.state, RunState::Running);
    });
    let done = store.get_run(&run).unwrap().unwrap();
    assert_eq!((done.state, done.trials), (RunState::Failed, TRIALS));
    assert!(!done.ingest_incomplete);
    assert_eq!(store.count_trials(&run).unwrap(), TRIALS);
}

#[test]
fn cancelling_a_remote_run_keeps_the_trials_it_had_judged() {
    let (store, run) = run_gated(|svc, run| assert!(svc.cancel_run(run).unwrap()));
    assert_eq!(
        store.get_run(&run).unwrap().unwrap().state,
        RunState::Cancelled
    );
    assert_eq!(store.count_trials(&run).unwrap(), 5);
}
