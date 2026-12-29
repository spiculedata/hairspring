//! The state a finished run is stored in, decided from what a worker claimed and the rows the server holds. A worker's
//! word that a run passed or gave no answer is never taken over the rows. This is the one place the rule lives.
use hairspring_engine::report::RunStatus;
use hairspring_engine::sweep::SweepSummary;
use hairspring_store::RunState;

/// What the server knows when a job finishes.
pub(crate) struct Evidence<'a> {
    /// The status the worker reported.
    pub claim: RunStatus,
    /// The verdict counts of the rows held for this attempt; `None` when it holds none (or only an earlier attempt's).
    pub rows: Option<&'a SweepSummary>,
    /// The trial count the worker reported, which the rows held must match for them to be all of its trials.
    pub claimed_trials: u64,
    /// The worker's own count of trials without a verdict.
    pub claimed_inconclusive: u64,
}

/// The decision: the state to store and why it differs from the claim, when it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Decision {
    /// The state is the claim's own.
    Claimed(RunState),
    /// The rows hold a violation the worker did not report as a failure.
    ViolationFromRows,
    /// The rows judged no trial a pass or a violation: nothing was tested.
    NothingRated,
    /// The rows (or the worker's own count) hold a trial that gave no answer.
    NoAnswer,
    /// Every row was answered, and the rows are all the worker's trials.
    AllAnswered,
}

impl Decision {
    pub(crate) fn state(self) -> RunState {
        match self {
            Decision::Claimed(s) => s,
            Decision::ViolationFromRows => RunState::Failed,
            Decision::NothingRated => RunState::Error,
            Decision::NoAnswer => RunState::Inconclusive,
            Decision::AllAnswered => RunState::Passed,
        }
    }
}

pub(crate) fn decide(e: &Evidence<'_>) -> Decision {
    match e.claim {
        RunStatus::Failed => return Decision::Claimed(RunState::Failed),
        RunStatus::Error => return Decision::Claimed(RunState::Error),
        RunStatus::Passed | RunStatus::Inconclusive => {}
    }
    let claimed_no_answer = e.claim == RunStatus::Inconclusive || e.claimed_inconclusive > 0;
    let Some(s) = e.rows else {
        return match (claimed_no_answer, e.claimed_trials) {
            (true, _) => Decision::NoAnswer,
            // A pass of no trial at all tested nothing.
            (false, 0) => Decision::NothingRated,
            (false, _) => Decision::Claimed(RunState::Passed),
        };
    };
    let all_held = s.trials == e.claimed_trials;
    if s.violations > 0 {
        Decision::ViolationFromRows
    } else if s.rated() == 0 && s.trials > 0 && all_held {
        Decision::NothingRated
    } else if s.undecided() > 0
        || (s.rated() == 0 && s.trials > 0)
        || (!all_held && claimed_no_answer)
    {
        Decision::NoAnswer
    } else {
        Decision::AllAnswered
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hairspring_engine::trial_log::ReportedVerdict::{Cut, Inconclusive, Pass, Violation};

    fn rows(v: &[hairspring_engine::trial_log::ReportedVerdict]) -> SweepSummary {
        v.iter()
            .enumerate()
            .fold(SweepSummary::default(), |s, (i, x)| {
                s.with_trial(*x, i as u64)
            })
    }

    fn ev<'a>(
        claim: RunStatus,
        rows: Option<&'a SweepSummary>,
        trials: u64,
        inc: u64,
    ) -> Evidence<'a> {
        Evidence {
            claim,
            rows,
            claimed_trials: trials,
            claimed_inconclusive: inc,
        }
    }

    #[test]
    fn the_decision_table() {
        use Decision::*;
        use RunStatus::{Error, Failed, Inconclusive as Inc, Passed};
        let ok = rows(&[Pass, Pass]);
        let viol = rows(&[Pass, Violation]);
        let none = rows(&[Inconclusive, Inconclusive]);
        let some = rows(&[Pass, Inconclusive]);
        let cut_only = rows(&[Cut, Cut]);
        let cases: Vec<(&str, Evidence<'_>, Decision)> = vec![
            (
                "failed claim stands",
                ev(Failed, Some(&ok), 2, 0),
                Claimed(RunState::Failed),
            ),
            (
                "error claim stands",
                ev(Error, Some(&ok), 2, 0),
                Claimed(RunState::Error),
            ),
            (
                "pass over a violation row",
                ev(Passed, Some(&viol), 2, 0),
                ViolationFromRows,
            ),
            (
                "inconclusive over a violation row",
                ev(Inc, Some(&viol), 2, 0),
                ViolationFromRows,
            ),
            (
                "violation row in a search",
                ev(Passed, Some(&viol), 2, 0),
                ViolationFromRows,
            ),
            (
                "nothing rated, sweep",
                ev(Passed, Some(&none), 2, 2),
                NothingRated,
            ),
            (
                "nothing rated, search",
                ev(Inc, Some(&none), 2, 2),
                NothingRated,
            ),
            (
                "nothing rated, rows lost, search",
                ev(Inc, Some(&none), 5, 5),
                NoAnswer,
            ),
            (
                "nothing rated, rows lost, sweep",
                ev(Passed, Some(&none), 5, 5),
                NoAnswer,
            ),
            (
                "only cut rows, rows lost, search",
                ev(Passed, Some(&cut_only), 5, 0),
                NoAnswer,
            ),
            (
                "no rows, no trials, a pass",
                ev(Passed, None, 0, 0),
                NothingRated,
            ),
            (
                "every row cut, search",
                ev(Passed, Some(&cut_only), 2, 2),
                NothingRated,
            ),
            (
                "a row with no answer",
                ev(Passed, Some(&some), 2, 0),
                NoAnswer,
            ),
            (
                "all answered, rows complete",
                ev(Passed, Some(&ok), 2, 0),
                AllAnswered,
            ),
            (
                "inconclusive claim, all answered, complete",
                ev(Inc, Some(&ok), 2, 1),
                AllAnswered,
            ),
            (
                "inconclusive claim, rows lost",
                ev(Inc, Some(&ok), 5, 0),
                NoAnswer,
            ),
            (
                "count of no answer, rows lost",
                ev(Passed, Some(&ok), 5, 1),
                NoAnswer,
            ),
            (
                "pass claim, rows lost, nothing claimed undecided",
                ev(Passed, Some(&ok), 5, 0),
                AllAnswered,
            ),
            (
                "no rows, plain pass",
                ev(Passed, None, 3, 0),
                Claimed(RunState::Passed),
            ),
            (
                "no rows, a trial without a verdict",
                ev(Passed, None, 3, 1),
                NoAnswer,
            ),
            ("no rows, inconclusive claim", ev(Inc, None, 3, 0), NoAnswer),
        ];
        for (name, e, want) in cases {
            assert_eq!(decide(&e), want, "{name}");
        }
    }
}
