//! The sweep section of the human-readable run report: how every trial ended, and which seeds failed.
//!
//! The rate itself, with its interval and the trials left out of it, is printed by `format_rate` from the same summary.
use crate::no_answer::{why_unusable, NoAnswer};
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
        .filter(|_| outcome.status == RunStatus::Failed && outcome.failure.is_some())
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
        .chain(
            NoAnswer::from_summary(summary)
                .into_iter()
                .flat_map(|n| n.lines()),
        )
        .chain(why_unusable(&outcome.trial_log))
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

    fn end_of(rows: Vec<TrialReport>) -> SweepEnd {
        SweepEnd {
            steps_executed: rows.len() as u64,
            rows,
            failure: None,
            elapsed_ms: 1,
        }
    }

    #[test]
    fn a_sweep_with_seeds_that_gave_no_answer_is_inconclusive_and_says_how_many_and_why() {
        let outcome = assemble(end_of(vec![
            row(0, 1, ReportedVerdict::Pass),
            row(1, 2, ReportedVerdict::Inconclusive),
            row(2, 3, ReportedVerdict::Unusable),
            row(3, 4, ReportedVerdict::Infra),
            row(4, 5, ReportedVerdict::Pass),
        ]));
        let text = crate::format::to_text("svc", &outcome);
        assert!(text.starts_with("INCONCLUSIVE  svc"), "{text}");
        assert!(!text.contains("PASSED"), "{text}");
        assert!(
            text.contains("3 of 5 seeds gave no answer, so this is not a pass"),
            "{text}"
        );
        for why in [
            "1 ran out of time at the trial's own limit",
            "1 finished with output that could not be used",
            "1 could not be run because the host failed",
        ] {
            assert!(text.contains(why), "{why}: {text}");
        }
        assert!(!text.contains("UNPROVEN"), "{text}");
    }

    const CUT: &str = "service web wrote more output than was kept; make it print less";

    fn unusable(ordinal: u64, seed: u64, why: &str) -> TrialReport {
        TrialReport::without_events(ordinal, seed, ReportedVerdict::Unusable, why, 1)
    }

    #[test]
    fn a_sweep_says_why_a_seed_gave_no_answer_and_names_the_seed() {
        let outcome = assemble(end_of(vec![
            row(0, 1, ReportedVerdict::Pass),
            unusable(1, 2, CUT),
            unusable(2, 3, CUT),
            unusable(3, 4, "the guest ran out of memory"),
        ]));
        let text = crate::format::to_text("svc", &outcome);
        for line in [
            format!("  no answer from 2 seeds, the first 2: {CUT}\n"),
            "  no answer from seed 4: the guest ran out of memory\n".to_string(),
        ] {
            assert!(text.contains(&line), "{line}: {text}");
        }
    }

    #[test]
    fn a_sweep_names_few_reasons_the_commonest_first_and_says_how_many_it_left_out() {
        let mut rows = vec![row(0, 1, ReportedVerdict::Pass)];
        rows.extend((1..=5).map(|n| unusable(n, 10 + n, &format!("reason {n}"))));
        rows.push(unusable(6, 20, "reason 5"));
        let text = section(&assemble(end_of(rows)));
        let said: Vec<&str> = text
            .lines()
            .filter(|l| l.contains("no answer from"))
            .collect();
        assert_eq!(said.len(), 4, "{text}");
        assert!(
            said[0].ends_with("no answer from 2 seeds, the first 15: reason 5"),
            "{text}"
        );
        assert!(said[3].ends_with("for 2 other reasons"), "{text}");
    }

    #[test]
    fn a_sweep_that_rated_nothing_says_why_in_its_error() {
        let outcome = assemble(end_of(vec![unusable(0, 8, CUT)]));
        let error = outcome.error.unwrap();
        assert!(error.contains(CUT) && error.contains("seed 8"), "{error}");
        assert!(error.starts_with(crate::sweep::NOTHING_RATED), "{error}");
    }

    #[test]
    fn a_seed_cut_by_the_run_is_not_one_that_gave_no_answer() {
        let outcome = assemble(end_of(vec![
            row(0, 1, ReportedVerdict::Pass),
            row(1, 2, ReportedVerdict::Cut),
        ]));
        let text = crate::format::to_text("svc", &outcome);
        assert!(text.starts_with("PASSED  svc"), "{text}");
        assert!(!text.contains("no answer"), "{text}");
    }

    #[test]
    fn a_marker_printed_before_the_time_ran_out_is_said_to_be_unproven() {
        let mut marked = row(1, 2, ReportedVerdict::Inconclusive);
        marked.reason =
            "timed out; it had printed a violation marker (x), which is UNPROVEN".into();
        let outcome = assemble(end_of(vec![row(0, 1, ReportedVerdict::Pass), marked]));
        let text = crate::format::to_text("svc", &outcome);
        assert!(
            text.contains(
                "UNPROVEN: 1 of the seeds that ran out of time had printed a violation marker"
            ),
            "{text}"
        );
        assert!(text.contains("longer trial_timeout_secs"), "{text}");
        assert!(text.contains("not counted as a violation"), "{text}");
        let junit = crate::format::to_junit(&[("svc".into(), outcome)]);
        assert!(
            junit.contains("skipped=\"1\"")
                && junit.contains(
                    "<skipped message=\"no failure was found, but 1 of 2 seeds gave no answer"
                ),
            "{junit}"
        );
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
