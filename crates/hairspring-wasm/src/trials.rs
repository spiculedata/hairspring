//! The trials of a WebAssembly target, for both kinds of run: the module once at each seed, several at once when the target asks.
use crate::backend::{failure_key, Loaded, WasmBackend};
use crate::vm::{RunResult, WasmVm};
use hairspring_engine::config::Budget;
use hairspring_engine::in_order::in_order;
use hairspring_engine::kept_output::keeps_detail;
use hairspring_engine::trial_log::ReportedVerdict;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub(crate) struct Ran {
    pub number: u64,
    pub seed: u64,
    pub result: RunResult,
    /// The machine it ran on, for the lowest failing seed.
    pub vm: Option<WasmVm>,
    /// What was left of the run's wall clock when it started.
    pub wall_left: Duration,
    pub elapsed_ms: u64,
    /// The record of what it printed, when the trial keeps one.
    pub output: Option<String>,
}

pub(crate) fn verdict_of(result: &RunResult) -> ReportedVerdict {
    match result {
        // The module had only what was left of the run's wall clock, so the seed did not run.
        RunResult::TimedOut => ReportedVerdict::Cut,
        _ if failure_key(result).is_none() => ReportedVerdict::Pass,
        _ => ReportedVerdict::Violation,
    }
}

/// Runs the module at each seed and gives what came of it to `take` in the order of the seeds, until it says `false` or the run's wall
/// clock is spent. The first always runs. An error is that of a module that cannot be started.
pub(crate) fn each(
    backend: &WasmBackend,
    loaded: &Loaded<'_>,
    budget: Budget,
    mut take: impl FnMut(Result<Ran, String>) -> bool,
) {
    let started = Instant::now();
    let wall = Duration::from_secs(budget.wall_secs);
    // A machine can hold much memory, so only one that may be the first to fail is kept until its turn.
    let lowest_failing = AtomicU64::new(u64::MAX);
    let run = |number: u64| {
        if number > 0 && started.elapsed() >= wall {
            return None;
        }
        let wall_left = wall
            .saturating_sub(started.elapsed())
            .max(Duration::from_secs(1));
        let ran = one(backend, loaded, number, wall_left);
        Some(ran.map(|ran| {
            let fails = verdict_of(&ran.result) == ReportedVerdict::Violation;
            let is_first = fails && lowest_failing.fetch_min(number, Ordering::SeqCst) > number;
            Ran {
                vm: ran.vm.filter(|_| is_first),
                ..ran
            }
        }))
    };
    let width = loaded.spec.kind.parallelism();
    in_order(width, budget.max_trials.max(1), run, |_, ran| {
        ran.is_some_and(&mut take)
    });
}

fn one(
    backend: &WasmBackend,
    loaded: &Loaded<'_>,
    number: u64,
    wall_left: Duration,
) -> Result<Ran, String> {
    let seed = loaded.req.seed.wrapping_add(number);
    let config = backend.vm_config(loaded.fuel, false);
    let mut vm = loaded
        .module
        .instantiate(seed, Vec::new(), config)
        .map_err(|e| e.to_string())?;
    let started = Instant::now();
    let result = vm.run_with_wall(wall_left);
    let elapsed_ms = started.elapsed().as_millis() as u64;
    // Only a sweep has records of its trials.
    let keeps =
        loaded.req.mode.is_sweep() && keeps_detail(number, seed, verdict_of(&result), false);
    Ok(Ran {
        number,
        seed,
        output: keeps.then(|| vm.printed().output_json()),
        vm: Some(vm),
        result,
        wall_left,
        elapsed_ms,
    })
}
