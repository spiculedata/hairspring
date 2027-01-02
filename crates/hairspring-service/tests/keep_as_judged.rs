//! What a run judges is stored while the run goes on, and stopping or crashing the run keeps it.
mod common;
use common::*;
use hairspring_core::bundle::Bundle;
use hairspring_engine::backend::{Backend, Progress, RunRequest};
use hairspring_engine::config::{Budget, Config, TargetKind, TargetSpec};
use hairspring_engine::engine::Engine;
use hairspring_engine::mode::RunMode;
use hairspring_engine::report::{FailureReport, ReplayOutcome, RunOutcome};
use hairspring_engine::sweep::{assemble, assemble_error, SweepEnd, MAX_FAILURE_ROWS};
use hairspring_engine::trial_log::{ReportedVerdict, TrialReport};
use hairspring_engine::EngineError;
use hairspring_service::{BugLimits, Service, StartRun};
use hairspring_store::{Job, RunState, Store};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

type BeforeTrial = dyn Fn(u64) + Send + Sync;

/// Seeds that divide by three fail, as long as `fails` says so. `before` is called ahead of each trial with its number, and once more
/// after the last, and may wait or panic.
struct Scripted {
    before: Box<BeforeTrial>,
    retries: bool,
    fails: Arc<AtomicBool>,
}

fn finding(seed: u64) -> FailureReport {
    FailureReport {
        target: "t".into(),
        backend: "wasm".into(),
        message: format!("seed {seed} failed"),
        original_len: 0,
        shrunk_len: 0,
        steps: Vec::new(),
        bundle: Bundle::new(seed, "test", Vec::new())
            .with_target("t")
            .with_backend("wasm")
            .encode(),
    }
}

impl Backend for Scripted {
    fn id(&self) -> &'static str {
        "wasm"
    }
    fn supports(&self, kind: &TargetKind) -> bool {
        matches!(kind, TargetKind::Wasm { .. })
    }
    fn retries_after_crash(&self) -> bool {
        self.retries
    }
    fn run(
        &self,
        _: &TargetSpec,
        req: &RunRequest,
        budget: Budget,
        progress: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<RunOutcome, EngineError> {
        let (mut rows, mut found) = (Vec::new(), Vec::new());
        let end = |rows: Vec<TrialReport>, found: &[FailureReport]| SweepEnd {
            steps_executed: rows.len() as u64,
            rows,
            failure: found.first().cloned(),
            elapsed_ms: 1,
        };
        for n in 0..budget.max_trials {
            (self.before)(n);
            let seed = req.seed + n;
            let verdict = match seed % 3 {
                0 if self.fails.load(Ordering::SeqCst) => ReportedVerdict::Violation,
                _ => ReportedVerdict::Pass,
            };
            let row = TrialReport::without_events(n, seed, verdict, "", 1);
            req.judged_trial(&row);
            rows.push(row);
            if verdict == ReportedVerdict::Violation {
                // As the real backends do: a run has a limit on failures, not on failing trials.
                if found.len() < MAX_FAILURE_ROWS {
                    req.judged_finding(&finding(seed));
                    found.push(finding(seed));
                }
            }
            let go_on = progress(Progress {
                steps: n,
                trials: n + 1,
                message: String::new(),
                input_id: None,
            });
            if !go_on {
                return Ok(assemble_error("cancelled", end(rows, &found)));
            }
        }
        (self.before)(budget.max_trials);
        let more = found.iter().skip(1).cloned().collect();
        Ok(assemble(end(rows, &found)).with_more_failures(more))
    }
    fn replay(&self, _: &TargetSpec, _: &Bundle) -> Result<ReplayOutcome, EngineError> {
        Err(EngineError::Replay("unsupported".into()))
    }
}

struct Rig {
    svc: Service,
    store: Arc<dyn Store>,
    engine: Engine,
    run: String,
    fails: Arc<AtomicBool>,
}

/// A queued sweep of `trials` seeds from 1.
fn rig(trials: u64, retries: bool, before: impl Fn(u64) + Send + Sync + 'static) -> Rig {
    rig_on(setup().1, trials, retries, before)
}

fn rig_on(
    store: Arc<dyn Store>,
    trials: u64,
    retries: bool,
    before: impl Fn(u64) + Send + Sync + 'static,
) -> Rig {
    let svc = Service::new(store.clone());
    let registry = Arc::new(hairspring_engine::demos::default_registry());
    let config = Config::parse("[target.t]\nkind = \"wasm\"\nmodule = \"x.wasm\"\n")
        .unwrap()
        .with_registry_defaults(&registry);
    let fails = Arc::new(AtomicBool::new(true));
    let engine = Engine::new(registry, config).with_backend(Arc::new(Scripted {
        before: Box::new(before),
        retries,
        fails: fails.clone(),
    }));
    let start = StartRun {
        target: "t".into(),
        seed: Some(1),
        budget: Some(Budget {
            max_steps: 1_000_000,
            max_trials: trials,
            wall_secs: 60,
        }),
    };
    let run = svc
        .start_run_with_mode(&engine, &start, RunMode::Sweep)
        .unwrap()
        .id;
    Rig {
        svc,
        store,
        engine,
        run,
        fails,
    }
}

impl Rig {
    fn execute(&self) {
        self.try_execute().unwrap();
    }
    fn try_execute(&self) -> hairspring_service::Result<bool> {
        let never = AtomicBool::new(false);
        self.svc.execute_next_until(&self.engine, &local(), &never)
    }
    fn execute_storing_at_the_end(&self) {
        let job = self.svc.lease("local-late").unwrap().unwrap();
        let req = RunRequest::new("t", 1)
            .with_mode(RunMode::Sweep)
            .with_budget(job.budget.unwrap());
        let report = |p: Progress| self.svc.report_job_progress(&job.job_id, "local-late", &p);
        let outcome = self.engine.run(&req, &mut |p| report(p).unwrap()).unwrap();
        self.svc
            .complete(&job.job_id, "local-late", &outcome)
            .unwrap();
    }
    fn rows(&self) -> Vec<u64> {
        let rows = self.store.list_trials(&self.run, None, 100).unwrap();
        rows.iter().map(|t| t.seq).collect()
    }
    fn findings(&self) -> Vec<String> {
        let all = self.store.list_failures(&self.run).unwrap();
        all.into_iter().map(|f| f.message).collect()
    }
    fn state(&self) -> RunState {
        self.store.get_run(&self.run).unwrap().unwrap().state
    }
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < until, "never happened: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A gate that holds the backend before trial `at` until it is opened.
#[derive(Clone, Default)]
struct Gate {
    reached: Arc<AtomicBool>,
    opened: Arc<AtomicBool>,
}

impl Gate {
    fn new() -> Gate {
        Gate::default()
    }
    fn open(&self) {
        self.opened.store(true, Ordering::SeqCst);
    }
    fn hold(&self) {
        self.reached.store(true, Ordering::SeqCst);
        wait_until("the gate is opened", || self.opened.load(Ordering::SeqCst));
    }
    fn is_reached(&self) -> bool {
        self.reached.load(Ordering::SeqCst)
    }
}

fn held_at(at: u64, gate: &Gate) -> impl Fn(u64) + Send + Sync + 'static {
    let gate = gate.clone();
    move |n| {
        if n == at {
            gate.hold();
        }
    }
}

#[test]
fn trials_and_findings_can_be_read_while_the_run_goes_on() {
    let gate = Gate::new();
    let r = rig(8, true, held_at(6, &gate));
    std::thread::scope(|s| {
        s.spawn(|| r.execute());
        wait_until("six rows and two findings", || {
            r.rows().len() == 6 && r.findings().len() == 2
        });
        let bugs = r
            .svc
            .run_bugs(&setup().2, &r.run, BugLimits::default())
            .unwrap()
            .unwrap();
        gate.open();
        assert!(!bugs.finished);
        assert_eq!((bugs.trials, bugs.failing.trials), (6, 2));
    });
    assert_eq!(r.rows(), (0..8).collect::<Vec<_>>());
    assert_eq!(r.findings(), ["seed 3 failed", "seed 6 failed"]);
    assert_eq!(r.state(), RunState::Failed);
}

#[test]
fn a_run_ends_as_it_does_when_everything_is_stored_at_the_end() {
    let live = rig(8, true, |_| {});
    live.execute();
    // The same outcome from a caller that hands nothing over early.
    let late = rig(8, true, |_| {});
    late.execute_storing_at_the_end();
    let seen = |r: &Rig| {
        let run = r.store.get_run(&r.run).unwrap().unwrap();
        let rows: Vec<_> = r
            .store
            .list_trials(&r.run, None, 100)
            .unwrap()
            .into_iter()
            .map(|t| (t.seq, t.seed, t.verdict, t.reason, t.digest))
            .collect();
        let outcome = r.svc.outcome(&r.run).unwrap().unwrap();
        (
            (
                run.state,
                run.trials,
                run.inconclusive,
                run.ingest_incomplete,
            ),
            (run.error, rows, r.findings()),
            (outcome.sweep.map(|s| format!("{s:?}")), outcome.warnings),
        )
    };
    assert_eq!(seen(&live), seen(&late));
    assert!(
        !live
            .store
            .get_run(&live.run)
            .unwrap()
            .unwrap()
            .ingest_incomplete
    );
}

#[test]
fn cancelling_from_elsewhere_keeps_what_was_judged_before() {
    let gate = Gate::new();
    let r = rig(100, true, held_at(6, &gate));
    std::thread::scope(|s| {
        s.spawn(|| r.execute());
        wait_until("two findings", || {
            r.findings().len() == 2 && r.rows().len() == 6
        });
        assert!(r.svc.cancel_run(&r.run).unwrap());
        gate.open();
    });
    assert_eq!(r.state(), RunState::Cancelled);
    assert_eq!(r.rows(), (0..6).collect::<Vec<_>>());
    assert_eq!(r.findings(), ["seed 3 failed", "seed 6 failed"]);
}

#[test]
fn a_crash_that_is_not_tried_again_keeps_every_judged_trial_and_counts_it() {
    let r = rig(100, false, |n| {
        assert!(n != 7, "a crash asked for by a test")
    });
    r.execute();
    let run = r.store.get_run(&r.run).unwrap().unwrap();
    assert_eq!((run.state, run.trials), (RunState::Error, 7));
    assert!(run
        .error
        .unwrap()
        .contains("judged before the crash are kept"));
    assert_eq!(r.rows(), (0..7).collect::<Vec<_>>());
    assert_eq!(r.findings(), ["seed 3 failed", "seed 6 failed"]);
}

#[test]
fn a_run_that_crashes_and_is_tried_again_holds_each_trial_and_finding_once() {
    let runs = Arc::new(AtomicU64::new(0));
    let seen = runs.clone();
    let r = rig(8, true, move |n| {
        if n == 0 {
            seen.fetch_add(1, Ordering::SeqCst);
        }
        let crash = n == 5 && seen.load(Ordering::SeqCst) == 1;
        assert!(!crash, "a crash asked for by a test");
    });
    r.execute();
    assert_eq!(r.rows(), (0..5).collect::<Vec<_>>(), "kept until the retry");
    assert_eq!(r.findings(), ["seed 3 failed"]);
    wait_until("the retry", || {
        r.execute();
        r.state() == RunState::Failed
    });
    assert_eq!(runs.load(Ordering::SeqCst), 2);
    assert_eq!(r.rows(), (0..8).collect::<Vec<_>>());
    assert_eq!(r.findings(), ["seed 3 failed", "seed 6 failed"]);
    let run = r.store.get_run(&r.run).unwrap().unwrap();
    assert!(!run.ingest_incomplete);
}

/// The second attempt fails no trial. Without the finding in its state the run would say that it passed.
#[test]
fn a_finding_of_a_crashed_attempt_is_not_hidden_by_a_later_attempt_that_passes() {
    let crashed = Arc::new(AtomicBool::new(false));
    let once = crashed.clone();
    let r = rig(8, true, move |n| {
        assert!(
            n != 5 || once.swap(true, Ordering::SeqCst),
            "a crash asked for by a test"
        );
    });
    r.execute();
    assert_eq!(r.findings(), ["seed 3 failed"]);
    r.fails.store(false, Ordering::SeqCst);
    wait_until("the retry", || {
        r.execute();
        r.state().is_terminal()
    });
    assert_eq!(r.state(), RunState::Failed);
    let outcome = r.svc.outcome(&r.run).unwrap().unwrap();
    assert!(outcome
        .error
        .unwrap()
        .contains("an earlier attempt of this run found a failure"));
    assert_eq!(outcome.failure.unwrap().message, "seed 3 failed");
    let bugs = r
        .svc
        .run_bugs(&setup().2, &r.run, BugLimits::default())
        .unwrap()
        .unwrap();
    assert_eq!(
        (bugs.trials, bugs.failing.trials, bugs.state, bugs.whole),
        (8, 0, "failed", false)
    );
}

/// The first attempt stores its failing trials, dies before the store takes a finding, and is tried again. The
/// later attempt passes. `first_fails` says whether the first one had failing trials at all.
fn after_an_attempt_that_kept_only_its_rows(first_fails: bool) -> Rig {
    let file = std::env::temp_dir().join(format!("{}.db", hairspring_store::new_id("rows")));
    let once = AtomicBool::new(false);
    let r = rig_on(
        Arc::new(hairspring_store::SqliteStore::open(&file).unwrap()),
        8,
        true,
        move |n| {
            assert!(
                n != 5 || once.swap(true, Ordering::SeqCst),
                "a crash asked for by a test"
            );
        },
    );
    r.fails.store(first_fails, Ordering::SeqCst);
    let by_hand = rusqlite::Connection::open(&file).unwrap();
    by_hand.busy_timeout(Duration::from_secs(30)).unwrap();
    by_hand
        .execute_batch("CREATE TRIGGER refuse BEFORE INSERT ON failures BEGIN SELECT RAISE(ABORT, 'refused by a test'); END")
        .unwrap();
    r.execute();
    assert_eq!(r.rows().len(), 5, "the first attempt's rows are held");
    assert!(r.findings().is_empty() && !r.state().is_terminal());
    by_hand.execute_batch("DROP TRIGGER refuse").unwrap();
    r.fails.store(false, Ordering::SeqCst);
    wait_until("the retry", || {
        r.execute();
        r.state().is_terminal()
    });
    r
}

#[test]
fn a_failing_trial_without_its_finding_is_not_forgotten_when_the_retry_passes() {
    let r = after_an_attempt_that_kept_only_its_rows(true);
    assert_eq!(r.state(), RunState::Failed);
    assert_eq!(r.rows().len(), 8, "the rows are the last attempt's");
    let outcome = r.svc.outcome(&r.run).unwrap().unwrap();
    assert!(outcome
        .error
        .unwrap()
        .contains("a trial of an earlier attempt of this run failed"));
    let events = r.svc.events(&r.run, 0, 1000).unwrap();
    let dropped: Vec<_> = events
        .iter()
        .filter(|e| e.kind == hairspring_store::FAILING_TRIAL_DROPPED)
        .collect();
    assert_eq!(dropped.len(), 1);
    let payload: serde_json::Value = serde_json::from_str(&dropped[0].payload_json).unwrap();
    assert_eq!(
        (&payload["seed"], &payload["trial"]),
        (&3.into(), &2.into())
    );
}

#[test]
fn a_crash_after_passing_trials_only_does_not_fail_the_run() {
    let r = after_an_attempt_that_kept_only_its_rows(false);
    assert_eq!(r.state(), RunState::Passed);
}

/// The store refuses findings for a while. They are handed to it again although no further trial comes, so a cancel later
/// finds them stored.
#[test]
fn a_finding_that_the_store_failed_to_take_is_tried_again_without_another_trial() {
    let file = std::env::temp_dir().join(format!("{}.db", hairspring_store::new_id("keep")));
    let gate = Gate::new();
    let r = rig_on(
        Arc::new(hairspring_store::SqliteStore::open(&file).unwrap()),
        100,
        true,
        held_at(3, &gate),
    );
    let by_hand = rusqlite::Connection::open(&file).unwrap();
    by_hand.busy_timeout(Duration::from_secs(30)).unwrap();
    by_hand
        .execute_batch("CREATE TRIGGER refuse BEFORE INSERT ON failures BEGIN SELECT RAISE(ABORT, 'refused by a test'); END")
        .unwrap();
    std::thread::scope(|s| {
        s.spawn(|| r.execute());
        wait_until("three rows", || r.rows().len() == 3);
        std::thread::sleep(Duration::from_millis(300));
        assert!(r.findings().is_empty());
        by_hand.execute_batch("DROP TRIGGER refuse").unwrap();
        let works_again = Instant::now();
        wait_until("the finding", || r.findings() == ["seed 3 failed"]);
        // The gate gives up after 60 seconds. The run then ends, and that stores the finding too.
        assert!(works_again.elapsed() < Duration::from_secs(40));
        assert!(r.svc.cancel_run(&r.run).unwrap());
        gate.open();
    });
    assert_eq!((r.state(), r.findings().len()), (RunState::Cancelled, 1));
    drop(by_hand);
    let _ = std::fs::remove_file(&file);
}

#[test]
fn a_worker_that_lost_its_claim_adds_nothing() {
    let gate = Gate::new();
    let r = rig(8, true, held_at(4, &gate));
    let me = local();
    std::thread::scope(|s| {
        s.spawn(|| {
            let never = AtomicBool::new(false);
            // Its result is refused, because the job is no longer its own.
            let _ = r.svc.execute_next_until(&r.engine, &me, &never);
        });
        // The finding is stored after its row.
        wait_until("four rows and the finding", || {
            r.rows().len() == 4 && r.findings().len() == 1
        });
        // Another worker takes the job over, as after a lease that ran out. A store may pass over a job whose row is locked at
        // that moment, by a heartbeat for example, so it asks until it has it.
        wait_until("the job is taken over", || {
            let taken = r.store.lease_job("other", 60, i64::MAX / 4).unwrap();
            taken.is_some_and(|job| job.run_id == r.run)
        });
        gate.open();
    });
    assert_eq!(r.rows(), (0..4).collect::<Vec<_>>());
    assert_eq!(r.findings(), ["seed 3 failed"]);
}

/// Run by hand: `cargo test -p hairspring-service --test keep_as_judged -- --ignored --nocapture`. SQLite is a file here;
/// with `HAIRSPRING_TEST_PG_URL` it is PostgreSQL. A third of the trials fail. "Trials" is the time from the first trial to
/// the last, which is what the search loses; "all" ends when everything is stored.
#[test]
#[ignore = "a measurement, not a check"]
fn what_storing_as_judged_costs() {
    let dir = std::env::temp_dir().join(format!("hs-keep-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    for (trials, each) in [(10_000, 0), (2_000, 2), (300, 20)] {
        let each = Duration::from_millis(each);
        for round in 0..5 {
            for (name, live) in [("as judged", true), ("at the end", false)] {
                let last = Arc::new(AtomicU64::new(0));
                let started = Instant::now();
                let store =
                    measured_store(&dir.join(format!("{}-{round}-{live}", each.as_millis())));
                let r = rig_on(store, trials, true, {
                    let last = last.clone();
                    move |_| {
                        std::thread::sleep(each);
                        last.store(started.elapsed().as_micros() as u64, Ordering::SeqCst);
                    }
                });
                let ready = started.elapsed();
                match live {
                    true => r.execute(),
                    false => r.execute_storing_at_the_end(),
                }
                let all = started.elapsed() - ready;
                let run = Duration::from_micros(last.load(Ordering::SeqCst)) - ready;
                assert_eq!(r.store.count_trials(&r.run).unwrap(), trials);
                println!("{trials} trials of {each:?}, {name}: trials {run:?}, all {all:?}");
            }
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

fn measured_store(file: &std::path::Path) -> Arc<dyn Store> {
    match std::env::var("HAIRSPRING_TEST_PG_URL") {
        Ok(_) => setup().1,
        Err(_) => Arc::new(hairspring_store::SqliteStore::open(file).unwrap()),
    }
}

const AN_HOUR_MS: i64 = 3_600_000;

/// What a finished run holds, as its readers see it.
fn stored(r: &Rig) -> (RunState, [u64; 3], Vec<u64>, Vec<String>, usize) {
    let run = r.store.get_run(&r.run).unwrap().unwrap();
    let events = r.store.list_events(&r.run, 0, 1000).unwrap();
    let finished = events.iter().filter(|e| e.kind == "finished").count();
    (
        run.state,
        [run.steps, run.trials, run.inconclusive],
        r.rows(),
        r.findings(),
        finished,
    )
}

/// Gives the run to a second worker, as after a lease that ran out, once the first is held at `gate` with its four rows and
/// its finding stored: it has made its last report then, so what the run holds changes no more. It may still be renewing
/// its lease. PostgreSQL passes over a job whose row is being written, so this asks until it has the job, as workers do.
fn take_over(r: &Rig, gate: &Gate) -> Job {
    wait_until("the first worker is held and has stored all", || {
        gate.is_reached() && r.rows().len() == 4 && r.findings().len() == 1
    });
    let mut taken = None;
    wait_until("the job is taken over", || {
        let later = hairspring_store::now_ms() + AN_HOUR_MS;
        taken = r
            .store
            .lease_run_job(&r.run, "second", 7200, later)
            .unwrap();
        taken.is_some()
    });
    taken.unwrap()
}

/// The first worker is out of touch for longer than its lease, a second one takes the run and finishes it, and then the
/// first goes on where it was.
#[test]
fn a_run_taken_over_by_a_second_worker_is_stored_once_and_the_first_stops() {
    let (gate, begun) = (Gate::new(), Arc::new(AtomicU64::new(0)));
    let (held, count) = (gate.clone(), begun.clone());
    let first = std::thread::current().id();
    let r = rig(40, true, move |n| {
        // Only the first worker, which has a thread of its own, is held.
        if std::thread::current().id() != first {
            count.fetch_add(1, Ordering::SeqCst);
            if n == 4 {
                held.hold();
            }
        }
    });
    std::thread::scope(|s| {
        let lost = s.spawn(|| r.try_execute());
        let job = take_over(&r, &gate);
        let req = RunRequest::new("t", 1)
            .with_mode(RunMode::Sweep)
            .with_budget(Budget {
                max_steps: 1_000_000,
                max_trials: 40,
                wall_secs: 60,
            });
        let outcome = r.engine.run(&req, &mut |_| true).unwrap();
        r.svc.complete(&job.id, "second", &outcome).unwrap();
        let finished = stored(&r);
        gate.open();
        let ended = lost.join().unwrap();
        assert_eq!(stored(&r), finished);
        ended.expect("losing a run is no error of the worker");
    });
    let (state, counts, rows, findings, ends) = stored(&r);
    assert_eq!((state, counts, ends), (RunState::Failed, [40, 40, 0], 1));
    assert_eq!(rows, (0..40).collect::<Vec<_>>());
    let seeds = (1..=40).filter(|s| s % 3 == 0).take(MAX_FAILURE_ROWS);
    let once: Vec<_> = seeds.map(|s| format!("seed {s} failed")).collect();
    assert_eq!(findings, once);
    assert!(
        begun.load(Ordering::SeqCst) < 10,
        "the first worker went on"
    );
}

#[test]
fn a_worker_that_lost_its_run_stores_nothing_more_while_the_second_still_runs_it() {
    let gate = Gate::new();
    let r = rig(8, true, held_at(4, &gate));
    std::thread::scope(|s| {
        let lost = s.spawn(|| r.try_execute());
        let job = take_over(&r, &gate);
        let before = stored(&r);
        gate.open();
        let ended = lost.join().unwrap();
        assert_eq!(stored(&r), before);
        ended.expect("losing a run is no error of the worker");
        let job = r.store.get_job(&job.id).unwrap().unwrap();
        assert_eq!(job.lease_owner.as_deref(), Some("second"));
        assert_eq!(job.attempts, 2);
    });
}

#[test]
fn a_run_lost_after_its_last_report_is_no_error_of_its_worker() {
    let gate = Gate::new();
    let r = rig(4, true, held_at(4, &gate));
    std::thread::scope(|s| {
        let lost = s.spawn(|| r.try_execute());
        take_over(&r, &gate);
        gate.open();
        lost.join().unwrap().expect("losing a run is no error");
    });
    assert_eq!(r.state(), RunState::Running);
}
