//! Sweep mode for registry `Sim` targets: every trial of the budget runs, a violation does not end the run.
//!
//! A trial is one exploration round at one seed (the same unit the search loop counts). The rounds share the step
//! budget, as in search, so a target that spends all its steps without a violation runs fewer trials than the trial
//! budget, and the outcome says how many it did run. Only the lowest failing seed is shrunk and reported: shrinking
//! costs far more than a trial, and the other failing seeds are named in the summary and stored as rows.
use crate::backend::{Progress, RunRequest};
use crate::config::Budget;
use crate::erased::Erased;
use crate::kept_capture::Allowance;
use crate::report::RunOutcome;
use crate::sim_backend::{failure_report, walk_output, CANCELLED, ROUND_STEPS};
use crate::sim_rounds::{rounds, Round};
use crate::sweep::{assemble, assemble_error, SweepEnd};
use crate::trial_log::{ReportedVerdict, TrialReport};
use crate::EngineError;
use std::time::Instant;

pub(crate) fn run(
    root: &Erased,
    req: &RunRequest,
    budget: Budget,
    width: u32,
    progress: &mut dyn FnMut(Progress) -> bool,
) -> Result<RunOutcome, EngineError> {
    let started = Instant::now();
    let max_trials = budget.max_trials.max(1);
    let mut rows: Vec<TrialReport> = Vec::new();
    let mut failure = None;
    let mut steps_total = 0u64;
    let mut allowance = Allowance::default();
    let mut broken = None;
    let mut cancelled = false;
    rounds(root, req.seed, budget, width, |round| {
        steps_total += round.steps();
        let first = match (&round.found, &failure) {
            (Some(f), None) => match failure_report(root, req, round.seed, f) {
                Ok(report) => Some(report),
                Err(e) => {
                    broken = Some(e);
                    return false;
                }
            },
            _ => None,
        };
        let row = allowance.keep(row(root, &round));
        req.judged_trial(&row);
        rows.push(row);
        if let Some(first) = first {
            req.judged_finding(&first);
            failure = Some(first);
        }
        cancelled = !progress(Progress {
            steps: steps_total,
            trials: round.number + 1,
            message: format!("{} of {max_trials} trials run", round.number + 1),
            input_id: None,
        });
        !cancelled
    });
    if let Some(e) = broken {
        return Err(e);
    }
    let end = end(rows, failure, steps_total, started);
    Ok(match cancelled {
        true => assemble_error(CANCELLED, end),
        false => assemble(end),
    })
}

fn row(root: &Erased, round: &Round) -> TrialReport {
    let (verdict, reason) = match &round.found {
        Some(f) => (
            ReportedVerdict::Violation,
            format!("invariant violated after {} steps", f.steps_executed),
        ),
        // A round that had fewer steps than a whole round, because the run's step budget was nearly spent, did not
        // run its seed: recorded as cut. A violation it found stays one.
        None if round.max_steps < ROUND_STEPS => (
            ReportedVerdict::Cut,
            format!(
                "cut after {} steps: the run's step budget was spent",
                round.max_steps
            ),
        ),
        None => (ReportedVerdict::Pass, String::new()),
    };
    let found = round.found.as_ref();
    TrialReport {
        output: found.map(|f| walk_output(root, &f.path).output_json()),
        ..TrialReport::without_events(round.number, round.seed, verdict, &reason, round.elapsed_ms)
    }
}

fn end(
    rows: Vec<TrialReport>,
    failure: Option<crate::report::FailureReport>,
    steps_executed: u64,
    started: Instant,
) -> SweepEnd {
    SweepEnd {
        rows,
        failure,
        steps_executed,
        elapsed_ms: started.elapsed().as_millis() as u64,
    }
}
