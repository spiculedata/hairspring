//! Sweep mode on the simulation backend: every trial of the budget runs, whatever the earlier ones did.
use hairspring_core::bundle::Bundle;
use hairspring_core::demo::LockLease;
use hairspring_core::explore::{branching, Config as ExploreConfig};
use hairspring_engine::config::{Budget, Config};
use hairspring_engine::demos::default_registry;
use hairspring_engine::engine::{Engine, RunRequest};
use hairspring_engine::erased::Registry;
use hairspring_engine::mode::RunMode;
use hairspring_engine::report::{RunOutcome, RunStatus};
use hairspring_engine::trial_log::ReportedVerdict;
use std::sync::Arc;

const SEED: u64 = 7;
/// The simulation backend's own step allowance per trial.
const ROUND_STEPS: u64 = 100_000;

fn engine() -> Engine {
    let registry = Arc::new(default_registry());
    let config = Config::from_registry(&registry);
    Engine::new(registry, config)
}

fn budget(max_trials: u64) -> Budget {
    Budget {
        max_steps: 10_000_000,
        max_trials,
        wall_secs: 60,
    }
}

fn sweep(target: &str, trials: u64) -> RunOutcome {
    let req = RunRequest::new(target, SEED)
        .with_budget(budget(trials))
        .with_mode(RunMode::Sweep);
    hairspring_engine::judged::checked(|sink| {
        engine().run(&req.with_judged_sink(sink), &mut |_| true)
    })
}

/// Whether one trial of `lock-lease` at `seed` finds the bug, worked out without the engine.
fn violates(seed: u64) -> bool {
    branching(
        &LockLease::new(),
        &ExploreConfig {
            seed,
            max_steps: ROUND_STEPS,
            ..ExploreConfig::default()
        },
    )
    .is_some()
}

#[test]
fn a_sweep_runs_every_trial_and_stores_one_row_each_with_consecutive_seeds() {
    let out = sweep("lock-lease", 6);
    assert_eq!(out.trials, 6, "{out:?}");
    assert_eq!(out.trial_log.len(), 6);
    for (i, row) in out.trial_log.iter().enumerate() {
        assert_eq!((row.seq, row.seed), (i as u64, SEED + i as u64));
        let expected = if violates(row.seed) {
            ReportedVerdict::Violation
        } else {
            ReportedVerdict::Pass
        };
        assert_eq!(row.verdict, expected, "seed {}", row.seed);
    }
}

#[test]
fn a_sweep_counts_its_violations_and_reports_the_lowest_failing_seed() {
    let out = sweep("lock-lease", 6);
    let violating: Vec<u64> = (SEED..SEED + 6).filter(|s| violates(*s)).collect();
    assert!(!violating.is_empty(), "the fixture must fail at some seed");
    let summary = out.sweep.as_ref().expect("a sweep carries its summary");
    assert_eq!(summary.violations, violating.len() as u64);
    assert_eq!(summary.passes, 6 - violating.len() as u64);
    assert_eq!(summary.first_failing_seeds, violating);
    assert_eq!(out.status, RunStatus::Failed);
    assert!(!out.stopped_at_first_failure, "a sweep does not stop");
    let failure = out.failure.expect("the lowest failing seed has a report");
    assert_eq!(Bundle::decode(&failure.bundle).unwrap().seed, violating[0]);
}

#[test]
fn a_sweep_is_deterministic_for_a_seed() {
    // Everything but the clock: elapsed time is informational and differs between identical runs.
    let stable = |out: RunOutcome| {
        let rows: Vec<_> = out
            .trial_log
            .iter()
            .map(|r| (r.seq, r.seed, r.verdict, r.reason.clone()))
            .collect();
        (out.status, out.steps_executed, out.failure, out.sweep, rows)
    };
    assert_eq!(
        stable(sweep("lock-lease", 4)),
        stable(sweep("lock-lease", 4))
    );
}

#[test]
fn search_stays_the_default_and_stops_at_its_first_failure() {
    let out = engine()
        .run(&RunRequest::new("lock-lease", SEED), &mut |_| true)
        .unwrap();
    assert_eq!(out.status, RunStatus::Failed);
    assert!(out.stopped_at_first_failure);
    assert!(out.sweep.is_none() && out.trial_log.is_empty());
    assert_eq!(RunRequest::new("lock-lease", SEED).mode, RunMode::Search);
}

#[test]
fn a_sweep_ends_at_the_step_budget_and_says_how_many_trials_it_ran() {
    let req = RunRequest::new("pubsub-atomic", 1)
        .with_budget(Budget {
            max_steps: 150_000,
            max_trials: 10,
            wall_secs: 30,
        })
        .with_mode(RunMode::Sweep);
    let out = engine().run(&req, &mut |_| true).unwrap();
    assert_eq!(out.status, RunStatus::Passed, "{out:?}");
    assert!(out.trials >= 1 && out.trials < 10, "{}", out.trials);
    assert_eq!(out.trial_log.len() as u64, out.trials);
    // The last round had only what was left of the step budget (50,000 of its 100,000 steps): it is recorded as cut,
    // not as a pass, and the counts still add up.
    let last = out.trial_log.last().unwrap();
    assert_eq!(
        last.verdict,
        hairspring_engine::trial_log::ReportedVerdict::Cut
    );
    let s = out.sweep.unwrap();
    assert_eq!((s.passes, s.inconclusive), (out.trials - 1, 1));
}

#[test]
fn a_sweep_can_be_cancelled_between_trials() {
    let mut calls = 0;
    let out = engine()
        .run(
            &RunRequest::new("lock-lease", SEED)
                .with_budget(budget(50))
                .with_mode(RunMode::Sweep),
            &mut |_| {
                calls += 1;
                calls < 3
            },
        )
        .unwrap();
    assert_eq!(out.status, RunStatus::Error);
    assert_eq!(out.error.as_deref(), Some("cancelled"));
    assert_eq!(calls, 3);
    assert_eq!(out.trials, 3, "the trials judged before the stop are kept");
}

#[test]
fn a_budget_of_zero_trials_still_runs_one() {
    assert_eq!(sweep("lock-lease", 0).trials, 1);
}

// ---- several trials at once ----
/// Everything of an outcome but the clock.
fn all_but_time(mut out: RunOutcome) -> RunOutcome {
    out.elapsed_ms = 0;
    for row in &mut out.trial_log {
        row.elapsed_ms = 0;
    }
    out
}

/// What a run gives and what it says on its way, with `parallelism` trials at once.
fn with_width(
    sim: &str,
    parallelism: u32,
    budget: Budget,
    mode: RunMode,
) -> (RunOutcome, Vec<(u64, u64, String)>) {
    let config =
        format!("[target.t]\nkind = \"sim\"\nsim = \"{sim}\"\nparallelism = {parallelism}\n");
    let engine = Engine::new(
        Arc::new(default_registry()),
        Config::parse(&config).unwrap(),
    );
    let req = RunRequest::new("t", SEED)
        .with_budget(budget)
        .with_mode(mode);
    let mut said = Vec::new();
    let mut note = |p: hairspring_engine::backend::Progress| {
        said.push((p.steps, p.trials, p.message));
        true
    };
    let out = match mode {
        RunMode::Sweep => hairspring_engine::judged::checked(|sink| {
            engine.run(&req.with_judged_sink(sink), &mut note)
        }),
        // Only a sweep hands over what it has judged.
        RunMode::Search => engine.run(&req, &mut note).unwrap(),
    };
    (all_but_time(out), said)
}

#[test]
fn several_trials_at_once_give_what_one_at_a_time_gives_in_the_same_order() {
    let steps = |max_steps, max_trials| Budget {
        max_steps,
        max_trials,
        wall_secs: 600,
    };
    for (sim, budget) in [
        ("lock-lease", steps(10_000_000, 12)),
        ("pubsub-atomic", steps(10_000_000, 3)),
        // The step budget ends these: in the middle of a trial, at the end of one, among short ones, and at once.
        ("pubsub-atomic", steps(150_000, 40)),
        ("pubsub-atomic", steps(200_000, 40)),
        ("lock-lease", steps(3_000, 400)),
        ("lock-lease", steps(0, 5)),
    ] {
        for mode in [RunMode::Sweep, RunMode::Search] {
            let one = with_width(sim, 1, budget, mode);
            for width in [4, 16] {
                let got = with_width(sim, width, budget, mode);
                assert_eq!(got, one, "{sim} {budget:?} {mode:?} {width}");
            }
        }
    }
}

#[test]
fn trials_of_a_simulation_run_on_several_threads_when_asked() {
    use hairspring_core::{ActionId, Sim};
    use std::collections::HashSet;
    use std::sync::Mutex;
    static THREADS: Mutex<Option<HashSet<std::thread::ThreadId>>> = Mutex::new(None);

    /// A model with one action that changes nothing, and that notes where it runs.
    #[derive(Clone, Debug)]
    struct Here;
    impl Sim for Here {
        type Action = ActionId;
        fn enabled(&self) -> Vec<ActionId> {
            vec![1]
        }
        fn action_id(action: &ActionId) -> ActionId {
            *action
        }
        fn apply(&self, _: ActionId) -> Self {
            let mut threads = THREADS.lock().unwrap();
            threads
                .get_or_insert_default()
                .insert(std::thread::current().id());
            Here
        }
        fn signature(&self) -> u64 {
            0
        }
        fn violated(&self) -> bool {
            false
        }
    }
    let registry = Arc::new(Registry::new().with("here", "", || Here));
    let seen = |parallelism: u32| {
        *THREADS.lock().unwrap() = None;
        let config =
            format!("[target.t]\nkind = \"sim\"\nsim = \"here\"\nparallelism = {parallelism}\n");
        let engine = Engine::new(registry.clone(), Config::parse(&config).unwrap());
        let req = RunRequest::new("t", 1)
            .with_budget(budget(16))
            .with_mode(RunMode::Sweep);
        engine.run(&req, &mut |_| true).unwrap();
        THREADS.lock().unwrap().take().unwrap()
    };
    assert_eq!(seen(1), HashSet::from([std::thread::current().id()]));
    let several = seen(4);
    assert!(several.len() > 1 && !several.contains(&std::thread::current().id()));
}

// ---- the steps of a failing walk are kept as its output ----
#[test]
fn a_failing_trial_keeps_the_steps_of_its_own_walk_and_a_passing_one_keeps_nothing() {
    use hairspring_engine::output_record::{read, STREAMS};
    let out = sweep("lock-lease", 40);
    let mut failing = 0;
    for row in &out.trial_log {
        if row.verdict != ReportedVerdict::Violation {
            assert_eq!(row.output, None, "seed {}", row.seed);
            continue;
        }
        failing += 1;
        let record = read(row.output.as_ref().unwrap().as_bytes(), &STREAMS).unwrap();
        let lines = record.streams[0].lines();
        let found = branching(
            &LockLease::new(),
            &ExploreConfig {
                seed: row.seed,
                max_steps: ROUND_STEPS,
                ..ExploreConfig::default()
            },
        )
        .unwrap();
        assert_eq!(lines.len(), found.path.len(), "seed {}", row.seed);
        assert!(
            lines[0].starts_with("step 0: ") && lines[0].contains(" -> "),
            "{}",
            lines[0]
        );
        assert!(record.streams[1].lines().is_empty());
    }
    assert!(failing > 0);
}
