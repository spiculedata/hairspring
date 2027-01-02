//! Sweep mode for WebAssembly targets: every seed of the budget runs, a violation does not end the run.
//!
//! A trial is one run of the module at one seed. Only the lowest failing seed is shrunk and reported: shrinking replays
//! the module thousands of times, far more than a trial costs, and the other failing seeds are named in the summary and
//! stored as rows. A trial that hits the wall-clock limit is recorded as cut (its seed did not run) and ends the sweep: the budget is spent.
use crate::backend::{describe, Failing, Loaded, WasmBackend, CANCELLED};
use crate::trials::{each, verdict_of, Ran};
use hairspring_engine::backend::Progress;
use hairspring_engine::config::Budget;
use hairspring_engine::kept_capture::Allowance;
use hairspring_engine::report::{FailureReport, RunOutcome};
use hairspring_engine::sweep::{assemble, assemble_error, SweepEnd};
use hairspring_engine::trial_log::{ReportedVerdict, TrialReport};
use std::time::Instant;

fn end(rows: Vec<TrialReport>, failure: Option<FailureReport>, started: Instant) -> SweepEnd {
    SweepEnd {
        steps_executed: rows.len() as u64,
        rows,
        failure,
        elapsed_ms: started.elapsed().as_millis() as u64,
    }
}

pub(crate) fn run(
    backend: &WasmBackend,
    loaded: &Loaded<'_>,
    budget: Budget,
    progress: &mut dyn FnMut(Progress) -> bool,
) -> RunOutcome {
    let started = Instant::now();
    let trials = budget.max_trials.max(1);
    let mut rows: Vec<TrialReport> = Vec::new();
    let mut failure: Option<FailureReport> = None;
    let mut allowance = Allowance::default();
    let mut error: Option<String> = None;
    each(backend, loaded, budget, |ran| {
        let ran = match ran {
            Ok(ran) => ran,
            Err(e) => {
                error = Some(e);
                return false;
            }
        };
        let (number, verdict) = (ran.number, verdict_of(&ran.result));
        let row = allowance.keep(row(&ran, verdict, loaded.fuel));
        loaded.req.judged_trial(&row);
        rows.push(row);
        if verdict == ReportedVerdict::Cut {
            return false;
        }
        if let (None, Some(failing)) = (&failure, Failing::of(loaded, ran)) {
            let first = backend.failure_report(failing);
            loaded.req.judged_finding(&first);
            failure = Some(first);
        }
        let keep_going = progress(Progress {
            steps: number + 1,
            trials: number + 1,
            message: format!("{} of {trials} seeds explored", number + 1),
            input_id: None,
        });
        if !keep_going {
            error = Some(CANCELLED.to_string());
        }
        keep_going
    });
    let end = end(rows, failure, started);
    match error {
        Some(e) => assemble_error(e, end),
        None => assemble(end),
    }
}

fn row(ran: &Ran, verdict: ReportedVerdict, fuel: u64) -> TrialReport {
    let reason = match verdict {
        ReportedVerdict::Pass => String::new(),
        _ => describe(&ran.result, fuel),
    };
    TrialReport {
        output: ran.output.clone(),
        ..TrialReport::without_events(ran.number, ran.seed, verdict, &reason, ran.elapsed_ms)
    }
}
