//! Trials that ran and gave no answer: the one rule for a run with no failure in which some of them did not decide.
//!
//! A trial that reached its own limit, one whose output could not be used and one the host failed on neither passed nor
//! failed. A run with no violation and at least one of them is not a pass, whether it was a sweep or a search. A trial
//! the run's own limit cut short did not run, and is not one of them.
use crate::sweep::{SweepSummary, UNPROVEN_MARKER};
use crate::trial_log::{one_line_marked, ReportedVerdict, TrialReport};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// How many of the trials that ran gave no answer, and why.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoAnswer {
    /// Trials that ran: every trial judged, less those the run's own limit cut short.
    pub ran: u64,
    /// Ran out of time at the trial's own limit.
    pub timed_out: u64,
    /// Finished, but the output could not be used.
    pub unusable: u64,
    /// The host failed.
    pub infra: u64,
    /// Of `timed_out`, those that had printed a violation marker first.
    pub unproven: u64,
}

impl NoAnswer {
    /// From the counts of a sweep; `None` when every trial that ran gave an answer.
    pub fn from_summary(s: &SweepSummary) -> Option<NoAnswer> {
        let n = NoAnswer {
            ran: s.trials.saturating_sub(s.cut),
            timed_out: s.inconclusive.saturating_sub(s.cut),
            unusable: s.unusable,
            infra: s.infra,
            unproven: s.unproven,
        };
        (n.total() > 0).then_some(n)
    }

    /// From the trial records of any run; `None` when every trial that ran gave an answer.
    pub fn from_rows(rows: &[TrialReport]) -> Option<NoAnswer> {
        let mut n = NoAnswer::default();
        for r in rows {
            if r.verdict != ReportedVerdict::Cut {
                n.ran += 1;
            }
            match r.verdict {
                ReportedVerdict::Inconclusive => {
                    n.timed_out += 1;
                    n.unproven += u64::from(r.reason.contains(UNPROVEN_MARKER));
                }
                ReportedVerdict::Unusable => n.unusable += 1,
                ReportedVerdict::Infra => n.infra += 1,
                _ => {}
            }
        }
        (n.total() > 0).then_some(n)
    }

    /// Trials that gave no answer.
    pub fn total(&self) -> u64 {
        self.timed_out
            .saturating_add(self.unusable)
            .saturating_add(self.infra)
    }

    /// Why the run is not a pass, for its headline.
    pub fn headline(&self) -> String {
        format!(
            "no failure was found, but {} of {} seeds gave no answer, so this is not a pass",
            self.total(),
            self.ran
        )
    }

    /// The lines under the headline: how many gave no answer and why, and what an unproven marker means.
    pub fn lines(&self) -> Vec<String> {
        let why: Vec<String> = [
            (self.timed_out, "ran out of time at the trial's own limit"),
            (self.unusable, "finished with output that could not be used"),
            (self.infra, "could not be run because the host failed"),
        ]
        .iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, text)| format!("{count} {text}"))
        .collect();
        let mut lines = vec![format!(
            "no answer: {} of {} seeds gave no answer ({}); such a seed shows neither a pass nor a failure",
            self.total(),
            self.ran,
            why.join(", ")
        )];
        if self.unproven > 0 {
            lines.push(format!(
                "UNPROVEN: {} of the seeds that ran out of time had printed a violation marker first; a trial that did not finish decides nothing, so it is not counted as a violation (try a longer trial_timeout_secs)",
                self.unproven
            ));
        }
        lines
    }
}

/// Most different reasons [`why_unusable`] gives.
const MAX_REASONS: usize = 3;

/// Why some seeds ended without an answer, or with output that could not be used: a line for each reason, the commonest first, with how many seeds have it and
/// the first of them. At most three, then a line that says how many reasons were left out.
pub fn why_unusable(rows: &[TrialReport]) -> Vec<String> {
    let mut reasons: Vec<(&str, u64, u64)> = Vec::new(); // the reason, its first seed, how many seeds
    let mut place: HashMap<&str, usize> = HashMap::new();
    for row in rows {
        if row.verdict != ReportedVerdict::Unusable || row.reason.is_empty() {
            continue;
        }
        let at = *place.entry(&row.reason).or_insert(reasons.len());
        match reasons.get_mut(at) {
            Some((_, _, seeds)) => *seeds += 1,
            None => reasons.push((&row.reason, row.seed, 1)),
        }
    }
    reasons.sort_by_key(|(_, _, seeds)| std::cmp::Reverse(*seeds)); // stable: as they were met when equal
    let left_out = reasons.len().saturating_sub(MAX_REASONS);
    let mut lines: Vec<String> = reasons
        .iter()
        .take(MAX_REASONS)
        .map(|(why, first, seeds)| {
            let who = match seeds {
                1 => format!("seed {first}"),
                n => format!("{n} seeds, the first {first}"),
            };
            format!("no answer from {who}: {}", one_line_marked(why))
        })
        .collect();
    if left_out > 0 {
        let s = if left_out == 1 { "" } else { "s" };
        lines.push(format!(
            "no answer from others for {left_out} other reason{s}"
        ));
    }
    lines
}

/// `text`, the error of a run that tested nothing, and the commonest of those reasons, if there is one.
pub fn with_first_reason(text: String, rows: &[TrialReport]) -> String {
    match why_unusable(rows).into_iter().next() {
        Some(why) => format!("{text}; {why}"),
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(seq: u64, v: ReportedVerdict, reason: &str) -> TrialReport {
        TrialReport::without_events(seq, seq + 1, v, reason, 1)
    }

    #[test]
    fn rows_that_all_answered_or_were_cut_give_no_such_count() {
        use ReportedVerdict::*;
        let rows = [row(0, Pass, ""), row(1, Violation, "v"), row(2, Cut, "c")];
        assert_eq!(NoAnswer::from_rows(&rows), None);
    }

    #[test]
    fn each_kind_is_counted_and_a_cut_trial_did_not_run() {
        use ReportedVerdict::*;
        let rows = [
            row(0, Pass, ""),
            row(1, Inconclusive, "t; UNPROVEN"),
            row(2, Unusable, "u"),
            row(3, Infra, "i"),
            row(4, Cut, "c"),
        ];
        let n = NoAnswer::from_rows(&rows).unwrap();
        assert_eq!(
            (n.ran, n.timed_out, n.unusable, n.infra, n.unproven),
            (4, 1, 1, 1, 1)
        );
        assert_eq!(n.total(), 3);
        assert!(n.headline().contains("3 of 4 seeds gave no answer"));
    }

    #[test]
    fn the_rows_and_the_summary_of_one_run_agree() {
        use ReportedVerdict::*;
        let rows = [
            row(0, Pass, ""),
            row(1, Inconclusive, "t"),
            row(
                2,
                Cut,
                "cut; it had printed a violation marker, which is UNPROVEN",
            ),
            row(3, Infra, "i"),
        ];
        let s = SweepSummary::from_trials(&rows);
        assert_eq!(NoAnswer::from_summary(&s), NoAnswer::from_rows(&rows));
    }
}
