//! The sweep section of the human-readable run report: how every trial ended, and which seeds failed.
//!
//! The rate itself, with its interval and the trials left out of it, is printed by `format_rate` from the same summary.
use crate::report::{RunOutcome, RunStatus};
use crate::sweep::SweepSummary;

/// Said under the counts of a sweep that ended in an error (cancelled, or the host kept failing): it stopped when
/// something happened, not when its budget ran out, so the figures are not those of a fixed number of trials.
const PARTIAL: &str = "partial: the sweep ended early; optional stopping can bias this figure";

fn counts_line(s: &SweepSummary) -> String {
    format!(
        "sweep: {} trials: {} pass, {} violation, {} inconclusive, {} unusable, {} infra",
        s.trials, s.passes, s.violations, s.inconclusive, s.unusable, s.infra
    )
}

fn seeds_line(s: &SweepSummary) -> Option<String> {
    if s.first_failing_seeds.is_empty() {
        return None;
    }
    let seeds: Vec<String> = s.first_failing_seeds.iter().map(u64::to_string).collect();
    let named = s.first_failing_seeds.len() as u64;
    let cut = match s.violations > named {
        true => format!(" (first {named} of {} violations)", s.violations),
        false => String::new(),
    };
    Some(format!("failing seeds: {}{cut}", seeds.join(", ")))
}

/// Why a run that found something still ended early, as a line: the headline of a run in error already says it.
fn ended_early(outcome: &RunOutcome) -> Option<String> {
    outcome
        .error
        .as_deref()
        .filter(|_| outcome.status == RunStatus::Failed)
        .map(|e| format!("ended early: {e}"))
}

/// The lines under a sweep's headline, indented; empty for a run that was not a sweep. A sweep that ended early has no
/// summary of its own where its rows are read back (it states counts, never a rate), but the reason it ended is still said.
pub fn section(outcome: &RunOutcome) -> String {
    let Some(summary) = &outcome.sweep else {
        return ended_early(outcome)
            .map(|line| format!("  {line}\n"))
            .unwrap_or_default();
    };
    // A sweep that ended in an error says why in its headline. One that had found something is still a failed run, and the
    // reason it ended early would otherwise be nowhere in the text.
    let reason = ended_early(outcome);
    let partial =
        (outcome.status == RunStatus::Error || reason.is_some()).then(|| PARTIAL.to_string());
    std::iter::once(counts_line(summary))
        .chain(seeds_line(summary))
        .chain(reason)
        .chain(partial)
        .map(|line| format!("  {line}\n"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::FailureReport;
    use crate::sweep::{assemble, assemble_error, SweepEnd};
    use crate::trial_log::{ReportedVerdict, TrialReport};

    fn row(ordinal: u64, seed: u64, verdict: ReportedVerdict) -> TrialReport {
        TrialReport::without_events(ordinal, seed, verdict, "r", 1)
    }

    fn failure() -> FailureReport {
        FailureReport {
            target: "t".into(),
            backend: "b".into(),
            message: "broken".into(),
            original_len: 0,
            shrunk_len: 0,
            steps: Vec::new(),
            bundle: "bundle".into(),
        }
    }

    const WHY: &str = "3 trials in a row failed in the host; the last: no exit report";

    #[test]
    fn a_sweep_that_found_something_and_then_ended_early_says_why() {
        let end = SweepEnd {
            rows: vec![
                row(0, 5, ReportedVerdict::Violation),
                row(1, 6, ReportedVerdict::Infra),
                row(2, 7, ReportedVerdict::Infra),
                row(3, 8, ReportedVerdict::Infra),
            ],
            failure: Some(failure()),
            steps_executed: 4,
            elapsed_ms: 1,
        };
        let outcome = RunOutcome {
            error: Some(WHY.to_string()),
            ..assemble(end)
        };
        let text = section(&outcome);
        assert!(text.contains(&format!("ended early: {WHY}")), "{text}");
        assert!(text.contains(PARTIAL), "{text}");
    }

    #[test]
    fn a_failed_run_with_no_summary_still_says_why_it_ended() {
        let outcome = RunOutcome {
            error: Some(WHY.to_string()),
            ..assemble(SweepEnd {
                rows: vec![row(0, 5, ReportedVerdict::Violation)],
                failure: Some(failure()),
                steps_executed: 1,
                elapsed_ms: 1,
            })
        };
        let outcome = RunOutcome {
            sweep: None,
            ..outcome
        };
        assert_eq!(section(&outcome), format!("  ended early: {WHY}\n"));
    }

    #[test]
    fn a_sweep_that_ran_to_its_end_has_no_early_line() {
        let end = SweepEnd {
            rows: vec![row(0, 5, ReportedVerdict::Violation)],
            failure: Some(failure()),
            steps_executed: 1,
            elapsed_ms: 1,
        };
        let text = section(&assemble(end));
        assert!(
            !text.contains("ended early") && !text.contains(PARTIAL),
            "{text}"
        );
    }

    #[test]
    fn a_sweep_with_no_finding_that_ended_early_names_the_reason_once_in_the_headline_only() {
        let end = SweepEnd {
            rows: vec![row(0, 5, ReportedVerdict::Infra)],
            failure: None,
            steps_executed: 1,
            elapsed_ms: 1,
        };
        let outcome = assemble_error(WHY.to_string(), end);
        let text = section(&outcome);
        assert!(!text.contains("ended early:"), "{text}");
        assert!(text.contains(PARTIAL), "{text}");
    }
}
