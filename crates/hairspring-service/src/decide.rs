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
    /// For a sweep whose caller named how many seeds to run; `None` for every other run.
    pub named: Option<NamedRange>,
    /// The run holds a failure, stored while it went on. When the claim names none, an earlier attempt found it.
    pub holds_failure: bool,
}

/// What tells whether a sweep ran every seed its caller named.
#[derive(Debug, Clone, Copy)]
pub(crate) struct NamedRange {
    /// The seeds asked for.
    pub seeds: u64,
    /// The worker says it sent trial rows, so when none are held they were lost and its own count is not read.
    pub sends_rows: bool,
    /// The worker's error is that no trial was rated, and not that something broke.
    pub claims_nothing_rated: bool,
}

impl NamedRange {
    /// Seeds that ran. A seed the run's own limit cut short has a row but did not run.
    fn seeds_run(&self, e: &Evidence<'_>) -> u64 {
        match e.rows {
            Some(s) => s.trials.saturating_sub(s.cut),
            None if self.sends_rows => 0,
            None => e.claimed_trials,
        }
    }

    /// Whether what the verdicts alone say (`by_verdicts`) must give way, because the seeds named did not all run.
    fn overrules(&self, by_verdicts: Decision, e: &Evidence<'_>) -> bool {
        let short = self.seeds_run(e) < self.seeds;
        let rows_lost = e.rows.is_some_and(|s| s.trials < e.claimed_trials);
        // Every seed was cut: none ran, which for a named range is a range not finished and not an error. Only rows that
        // are all held can say so: a lost one may be a seed the host failed on, which is an error.
        let all_cut = !rows_lost && e.rows.is_some_and(|s| s.cut > 0 && s.cut == s.trials);
        match by_verdicts {
            Decision::NothingRated => short && all_cut,
            Decision::Claimed(RunState::Error) => short && all_cut && self.claims_nothing_rated,
            other => other.state() == RunState::Passed && (short || rows_lost),
        }
    }
}

/// The decision: the state to store and why it differs from the claim, when it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Decision {
    /// The state is the claim's own.
    Claimed(RunState),
    /// The rows hold a violation the worker did not report as a failure.
    ViolationFromRows,
    /// This attempt found nothing, but an earlier one had found a failure before it crashed.
    FailedEarlier,
    /// The rows judged no trial a pass or a violation: nothing was tested.
    NothingRated,
    /// The rows (or the worker's own count) hold a trial that gave no answer.
    NoAnswer,
    /// Every row was answered, and the rows are all the worker's trials.
    AllAnswered,
    /// No failure, but the caller named how many seeds to run and they did not all run.
    NamedRangeShort,
}

impl Decision {
    pub(crate) fn state(self) -> RunState {
        match self {
            Decision::Claimed(s) => s,
            Decision::ViolationFromRows | Decision::FailedEarlier => RunState::Failed,
            Decision::NothingRated => RunState::Error,
            Decision::NoAnswer | Decision::NamedRangeShort => RunState::Inconclusive,
            Decision::AllAnswered => RunState::Passed,
        }
    }
}

pub(crate) fn decide(e: &Evidence<'_>) -> Decision {
    let decision = match (by_verdicts(e), e.named) {
        (by, Some(named)) if named.overrules(by, e) => Decision::NamedRangeShort,
        (by, _) => by,
    };
    let no_failure = matches!(decision.state(), RunState::Passed | RunState::Inconclusive);
    match e.holds_failure && no_failure {
        true => Decision::FailedEarlier,
        false => decision,
    }
}

/// The decision from the verdicts alone, whatever number of seeds was asked for.
fn by_verdicts(e: &Evidence<'_>) -> Decision {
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
            named: None,
            holds_failure: false,
        }
    }

    #[test]
    fn a_failure_that_the_run_holds_overrules_a_pass_and_no_answer_but_not_an_error() {
        use RunStatus::{Error, Failed, Inconclusive as NoAnswer, Passed};
        let ok = rows(&[Pass, Pass]);
        let hung = rows(&[Pass, Inconclusive]);
        for (claim, held, state) in [
            (Passed, &ok, RunState::Failed),
            (NoAnswer, &hung, RunState::Failed),
            (Failed, &ok, RunState::Failed),
            (Error, &ok, RunState::Error),
        ] {
            let e = Evidence {
                holds_failure: true,
                ..ev(claim, Some(held), 2, 0)
            };
            assert_eq!(decide(&e).state(), state, "{claim:?}");
        }
    }

    #[test]
    fn a_named_range_that_did_not_finish_overrules_a_pass_and_nothing_else() {
        use Decision::*;
        use RunStatus::{Error, Failed, Passed};
        let ok = rows(&[Pass, Pass]);
        let cut = rows(&[Pass, Cut]);
        let all_cut = rows(&[Cut, Cut]);
        let hung = rows(&[Inconclusive, Inconclusive]);
        let viol = rows(&[Pass, Violation]);
        let rows_of = |claim, rows, trials| ev(claim, Some(rows), trials, 0);
        // (what, evidence, seeds named, the worker sends rows, its error is that nothing was rated, decision)
        let cases: Vec<(&str, Evidence<'_>, u64, bool, bool, Decision)> = vec![
            (
                "all ran",
                rows_of(Passed, &ok, 2),
                2,
                true,
                false,
                AllAnswered,
            ),
            (
                "short",
                rows_of(Passed, &ok, 2),
                3,
                true,
                false,
                NamedRangeShort,
            ),
            (
                "one cut",
                rows_of(Passed, &cut, 2),
                2,
                true,
                false,
                NamedRangeShort,
            ),
            (
                "a row lost",
                rows_of(Passed, &ok, 3),
                2,
                true,
                false,
                NamedRangeShort,
            ),
            (
                "all cut",
                rows_of(Passed, &all_cut, 2),
                2,
                true,
                false,
                NamedRangeShort,
            ),
            (
                "all cut, said so",
                rows_of(Error, &all_cut, 2),
                2,
                true,
                true,
                NamedRangeShort,
            ),
            (
                "all held cut, some lost",
                rows_of(Error, &all_cut, 3),
                4,
                true,
                true,
                Claimed(RunState::Error),
            ),
            (
                "all cut, then broke",
                rows_of(Error, &all_cut, 2),
                2,
                true,
                false,
                Claimed(RunState::Error),
            ),
            (
                "all hung",
                rows_of(Passed, &hung, 2),
                3,
                true,
                false,
                NothingRated,
            ),
            (
                "failed",
                rows_of(Failed, &cut, 2),
                3,
                true,
                false,
                Claimed(RunState::Failed),
            ),
            (
                "violation row",
                rows_of(Passed, &viol, 2),
                3,
                true,
                false,
                ViolationFromRows,
            ),
            (
                "no rows, all ran",
                ev(Passed, None, 2, 0),
                2,
                false,
                false,
                Claimed(RunState::Passed),
            ),
            (
                "no rows, short",
                ev(Passed, None, 2, 0),
                3,
                false,
                false,
                NamedRangeShort,
            ),
            (
                "every row lost",
                ev(Passed, None, 2, 0),
                2,
                true,
                false,
                NamedRangeShort,
            ),
        ];
        for (name, e, seeds, sends_rows, claims_nothing_rated, want) in cases {
            let named = Some(NamedRange {
                seeds,
                sends_rows,
                claims_nothing_rated,
            });
            assert_eq!(decide(&Evidence { named, ..e }), want, "{name}");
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
