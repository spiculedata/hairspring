//! What a run of hours meets: its server stops, it is started again by another worker, and its worker is heard from only
//! through the run.
mod common;

use common::*;
use hairspring_core::bundle::Bundle;
use hairspring_engine::backend::{Backend, Progress, RunRequest};
use hairspring_engine::config::{Budget, Config, TargetKind, TargetSpec, MAX_WALL_SECS_CAP};
use hairspring_engine::engine::Engine;
use hairspring_engine::mode::RunMode;
use hairspring_engine::report::{ReplayOutcome, RunOutcome};
use hairspring_engine::EngineError;
use hairspring_service::{completion_of, RunCompletion, Service, StartRun};
use hairspring_store::{now_ms, RunState};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const HOUR: u64 = 3600;
const WAIT: Duration = Duration::from_secs(30);

/// Goes on until it is told to stop, or until `enough` is set.
struct Endless {
    enough: Arc<AtomicBool>,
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
        _: Budget,
        progress: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<RunOutcome, EngineError> {
        while !self.enough.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(10));
            let go_on = progress(Progress {
                steps: 1,
                trials: 1,
                message: "going".into(),
                input_id: None,
            });
            if !go_on {
                return Ok(RunOutcome::error("cancelled"));
            }
        }
        Ok(RunOutcome::passed(1, 1, 1))
    }
    fn replay(&self, _: &TargetSpec, _: &Bundle) -> Result<ReplayOutcome, EngineError> {
        Err(EngineError::Replay("unsupported".into()))
    }
}

fn endless(enough: &Arc<AtomicBool>) -> Engine {
    let registry = Arc::new(hairspring_engine::demos::default_registry());
    let config = Config::parse("[target.t]\nkind = \"wasm\"\nmodule = \"x.wasm\"\n")
        .unwrap()
        .with_registry_defaults(&registry);
    Engine::new(registry, config)
        .with_backend(Arc::new(Endless {
            enough: enough.clone(),
        }))
        .with_wall_cap_secs(24 * HOUR)
}

fn asking(target: &str, trials: u64, wall_secs: u64) -> StartRun {
    StartRun {
        target: target.into(),
        seed: Some(1),
        budget: Some(Budget {
            max_steps: 1_000_000,
            max_trials: trials,
            wall_secs,
        }),
    }
}

fn state(svc: &Service, run: &str) -> RunState {
    svc.store().get_run(run).unwrap().unwrap().state
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < deadline, "never happened: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Starts a run of `wall_secs` on a server's worker, stops the server while it runs, and says how the run stood `after`
/// that, before the backend would have ended by itself.
fn stopped_while_running(wall_secs: u64) -> (Service, String, RunState) {
    let (svc, _, _) = setup();
    let enough = Arc::new(AtomicBool::new(false));
    let engine = endless(&enough);
    let run = svc.start_run(&engine, &asking("t", 5, wall_secs)).unwrap();
    let stopping = AtomicBool::new(false);
    let before = std::thread::scope(|scope| {
        let worker = scope.spawn(|| svc.execute_next_serving(&engine, &local(), &stopping));
        until("the run started", || {
            state(&svc, &run.id) == RunState::Running
        });
        stopping.store(true, Ordering::SeqCst);
        let deadline = Instant::now() + Duration::from_secs(2);
        while !worker.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        let given_back = worker.is_finished();
        enough.store(true, Ordering::SeqCst);
        assert!(worker.join().unwrap().unwrap());
        given_back
    });
    let after = state(&svc, &run.id);
    assert_eq!(before, !after.is_terminal(), "{after:?}");
    (svc, run.id, after)
}

#[test]
fn a_run_of_hours_is_given_back_when_its_server_stops_and_another_worker_takes_it() {
    let (svc, run, after) = stopped_while_running(8 * HOUR);
    assert!(!after.is_terminal(), "{after:?}");
    let again = svc
        .lease("next-server")
        .unwrap()
        .expect("back in the queue");
    assert_eq!(again.run_id, run);
    assert_eq!(again.budget.unwrap().wall_secs, 8 * HOUR);
}

#[test]
fn a_run_within_the_ordinary_limit_is_finished_before_the_server_stops() {
    let (_, _, after) = stopped_while_running(MAX_WALL_SECS_CAP);
    assert_eq!(after, RunState::Passed);
}

/// A sweep whose first attempt was given up, leased a second time and holding three of its ten trials.
fn second_attempt(wall_secs: u64, first_started_ms_ago: i64) -> (Service, String, String) {
    let (svc, store, engine) = setup();
    let run = svc
        .start_run_with_mode(
            &engine,
            &asking("lock-lease", 10, wall_secs),
            RunMode::Sweep,
        )
        .unwrap();
    store
        .mark_running(&run.id, now_ms() - first_started_ms_ago)
        .unwrap();
    let first = svc.lease(&local()).unwrap().unwrap();
    svc.fail(&first.job_id, &local(), "interrupted by shutdown")
        .unwrap();
    let job = svc.lease(&local()).unwrap().unwrap();
    let never = props("a.id", hairspring_props::AssertKind::Always, 4, 0);
    let mut rec = Recorder::new();
    let rows: Vec<_> = (1..=3).map(|seed| rec.pass(seed, &never)).collect();
    svc.ingest_trials(&job.job_id, &local(), &rows).unwrap();
    (svc, run.id, job.job_id)
}

fn completion(svc: &Service, run: &str) -> RunCompletion {
    completion_of(&svc.store().get_run(run).unwrap().unwrap())
}

#[test]
fn a_run_started_again_that_used_its_time_is_time_limited_and_not_incomplete() {
    let (svc, run, job) = second_attempt(1, 0);
    std::thread::sleep(Duration::from_millis(1100));
    svc.complete(&job, &local(), &passed(3, Some(3))).unwrap();
    assert_eq!(
        completion(&svc, &run),
        RunCompletion::TimeOrStepLimited {
            trials_run: 3,
            trials_budget: 10
        }
    );
}

#[test]
fn the_time_of_an_earlier_attempt_does_not_count_for_a_later_one() {
    let (svc, run, job) = second_attempt(30, 3_600_000);
    svc.complete(&job, &local(), &passed(3, Some(3))).unwrap();
    assert_eq!(completion(&svc, &run), RunCompletion::EndedEarly);
}

#[test]
fn a_worker_that_only_keeps_its_run_going_is_heard_from() {
    let (svc, store, engine) = setup();
    let (worker, _) = svc.register_remote_worker("remote", "{}").unwrap();
    let job = lease(&svc, &engine, &worker.id);
    store.touch_worker(&worker.id, 1).unwrap();
    assert!(svc.heartbeat(&job.job_id, &worker.id).unwrap());
    let seen = store.list_workers().unwrap()[0].last_seen;
    assert!(now_ms() - seen < 60_000, "last seen at {seen}");
}

#[test]
fn a_targets_budget_is_listed_as_its_runs_are_held_to_it() {
    let (svc, _, _) = setup();
    let registry = Arc::new(hairspring_engine::demos::default_registry());
    let text =
        "[target.t]\nkind = \"wasm\"\nmodule = \"x.wasm\"\n[target.t.budget]\nwall_secs = 7200\n";
    let engine = Engine::new(registry, Config::parse(text).unwrap());
    let listed = |engine: &Engine| svc.list_targets(engine)[0].budget.wall_secs;
    assert_eq!(listed(&engine), 600);
    assert_eq!(listed(&engine.clone().with_wall_cap_secs(3600)), 3600);
    assert_eq!(listed(&engine.with_wall_cap_secs(86_400)), 7200);
}
