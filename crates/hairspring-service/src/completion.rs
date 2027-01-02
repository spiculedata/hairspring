//! How a run ended, as far as its trial budget goes.
//!
//! A passed run that holds fewer trials than its budget is one of two things. Either its caller ended it early, and
//! the trials it never ran cannot back a claim, or it ran out of time or steps, and the trials it did run are all
//! there is: nothing is missing, so a result that is true for those trials stays true and is stated as such.
use hairspring_engine::config::Budget;
use hairspring_engine::coverage::{EndedBecause, SeedCoverage};
use hairspring_store::{RunRecord, RunState};
use serde::Serialize;

/// Where a run stands against its budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RunCompletion {
    /// Not finished yet.
    Running,
    /// Ran its whole trial budget.
    Complete,
    /// Stopped at its first confirmed failure, so its trial count was decided by the outcome.
    StoppedAtFirstFailure,
    /// Ended on its wall-clock or step limit before reaching the trial budget.
    TimeOrStepLimited { trials_run: u64, trials_budget: u64 },
    /// Ended before its limits by whoever called `complete`, or the trial rows do not match what the worker said it ran.
    EndedEarly,
    /// The run's digest allowance was used up, so some trials hold an empty stand-in digest and their data is missing.
    /// Not something its caller did. Read from the store, so only [`Service::completion_for`] returns it.
    DigestAllowanceUsedUp,
    /// Some of the worker's trial records broke a rule and were not stored as sent, so their data is missing. Not something
    /// its caller did. Read from the store, so only [`Service::completion_for`] returns it.
    RowsRefused,
    /// Ended in an error or was cancelled.
    Aborted,
}

impl RunCompletion {
    /// The label a page shows. Fixed wording; the only variable parts are numbers the server computed.
    pub fn label(&self) -> String {
        match self {
            RunCompletion::Running => "running".to_owned(),
            RunCompletion::Complete => "complete".to_owned(),
            RunCompletion::StoppedAtFirstFailure => "stopped at first failure".to_owned(),
            RunCompletion::TimeOrStepLimited {
                trials_run,
                trials_budget,
            } => format!("time- or step-limited ({trials_run} of {trials_budget} trials)"),
            RunCompletion::EndedEarly => "ended early: trial data is incomplete".to_owned(),
            RunCompletion::DigestAllowanceUsedUp => {
                "digest allowance used up: trial data is incomplete".to_owned()
            }
            RunCompletion::RowsRefused => {
                "some trials were not stored as sent: trial data is incomplete".to_owned()
            }
            RunCompletion::Aborted => "aborted".to_owned(),
        }
    }

    /// Whether a must-hit result (UNMET) may be stated for this run.
    ///
    /// A time- or step-limited run is "nothing is missing" only on the strength of its step count and of how long it
    /// ran, and a worker can influence both, so that statement needs every contributing worker to be trusted.
    pub fn allows_unmet(&self, all_workers_trusted: bool) -> bool {
        match self {
            RunCompletion::Complete => true,
            RunCompletion::TimeOrStepLimited { .. } => all_workers_trusted,
            _ => false,
        }
    }
}

/// Who the trial data of a run came from, as far as a headline is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WorkerData {
    /// Every contributing worker is trusted.
    Trusted,
    /// At least one contributing worker is not trusted.
    Unverified,
    /// No worker contributed trial data (a run that never produced trial rows).
    NoTrialData,
}

/// The parenthesised qualifier a headline carries when the run did not simply finish with trusted data: the
/// completion label, and "unverified worker data" when any contributing worker is not trusted. `None` for a complete
/// run on trusted data, whose headline needs none.
pub(crate) fn headline_qualifier(completion: &RunCompletion, data: WorkerData) -> Option<String> {
    let mut parts = Vec::new();
    if *completion != RunCompletion::Complete {
        parts.push(completion.label());
    }
    match data {
        WorkerData::Trusted => {}
        WorkerData::Unverified => parts.push("unverified worker data".to_owned()),
        WorkerData::NoTrialData => parts.push("no worker trial data".to_owned()),
    }
    (!parts.is_empty()).then(|| format!("({})", parts.join("; ")))
}

/// The trial budget a run was started with, if it was recorded.
fn budget_of(run: &RunRecord) -> Option<Budget> {
    #[derive(serde::Deserialize)]
    struct Payload {
        budget: Option<Budget>,
    }
    serde_json::from_str::<Payload>(&run.config_json)
        .ok()
        .and_then(|p| p.budget)
}

/// Reads a stored run's completion from the flags written when it finished.
pub fn completion_of(run: &RunRecord) -> RunCompletion {
    match run.state {
        RunState::Queued | RunState::Running => return RunCompletion::Running,
        RunState::Error | RunState::Cancelled => return RunCompletion::Aborted,
        RunState::Passed | RunState::Inconclusive | RunState::Failed => {}
    }
    if run.stopped_at_first_failure {
        return RunCompletion::StoppedAtFirstFailure;
    }
    if run.ingest_incomplete {
        return RunCompletion::EndedEarly;
    }
    match budget_of(run) {
        Some(b) if run.trials < b.max_trials => RunCompletion::TimeOrStepLimited {
            trials_run: run.trials,
            trials_budget: b.max_trials,
        },
        _ => RunCompletion::Complete,
    }
}

/// What a finished sweep says about its seeds, from the trial rows the server holds (`trials` of them). `None` for a
/// run that is not a sweep, one that has not finished, or one whose budget was not recorded.
pub(crate) fn seed_coverage(
    run: &RunRecord,
    trials: u64,
    cuts: (u64, Option<u64>),
) -> Option<SeedCoverage> {
    if !crate::sweep::mode_of(&run.config_json).is_sweep() || !run.state.is_terminal() {
        return None;
    }
    let requested = budget_of(run)?.max_trials;
    let why = match completion_of(run) {
        RunCompletion::TimeOrStepLimited { .. } => EndedBecause::TimeOrStepLimit,
        RunCompletion::Aborted => EndedBecause::Aborted,
        _ => EndedBecause::EndedEarly,
    };
    Some(SeedCoverage::with_cuts(
        run.seed, requested, trials, cuts.0, cuts.1, why,
    ))
}

impl crate::Service {
    /// How many of a finished sweep's rows are seeds the run's own budget cut short, and the sequence number of the first.
    /// Read from the verdict the cutter recorded in each row. Nothing is read for a run with no inconclusive trial.
    pub(crate) fn cut_rows(
        &self,
        run: &RunRecord,
        not_rated: u64,
    ) -> crate::Result<(u64, Option<u64>)> {
        if not_rated == 0 || !run.state.is_terminal() {
            return Ok((0, None));
        }
        let (mut count, mut first) = (0u64, None);
        self.scan_strip_rows(&run.id, None, |row| {
            if row.verdict == hairspring_store::TrialVerdict::Cut {
                count += 1;
                first.get_or_insert(row.seq);
            }
            Ok(crate::scan::Flow::Continue)
        })?;
        Ok((count, first))
    }

    /// When attempt number `attempt` at the run was leased, as the server recorded it. The run's own start is that of its
    /// first attempt; a later one is found by its `started` event.
    pub(crate) fn attempt_started_at(
        &self,
        run_id: &str,
        attempt: u32,
    ) -> crate::Result<Option<i64>> {
        if attempt <= 1 {
            return Ok(self.store.get_run(run_id)?.and_then(|r| r.started_at));
        }
        let (mut after, mut started) = (0, None);
        loop {
            let events = self.store.list_events(run_id, after, crate::MAX_EVENTS)?;
            let Some(last) = events.last() else {
                return Ok(started);
            };
            after = last.id;
            let latest = events.iter().rev().find(|e| e.kind == "started");
            started = latest.map(|e| e.ts).or(started);
        }
    }

    /// [`completion_of`], except that a run that stored an empty stand-in for any digest says its digest allowance was
    /// used up instead of "ended early", which would blame its caller, and one with trials that were not stored as sent says
    /// that, also when both are so. Such a run still withholds every UNMET result.
    pub fn completion_for(&self, run: &RunRecord) -> crate::Result<RunCompletion> {
        let base = completion_of(run);
        if base == RunCompletion::EndedEarly && !self.refused_rows(&run.id)?.is_empty() {
            return Ok(RunCompletion::RowsRefused);
        }
        if base == RunCompletion::EndedEarly
            && self.store.run_digest_use(&run.id)?.capped_trials > 0
        {
            return Ok(RunCompletion::DigestAllowanceUsedUp);
        }
        Ok(base)
    }
}

/// Whether a run that ended short of its trial budget did so on its wall-clock or step limit.
///
/// Decided here, from the server's own clock, and not from anything the worker says about why it stopped: a worker
/// that simply ends early before either limit is reached has not run out of anything. `started_at` is when the attempt
/// that ended was leased: the time an earlier attempt took is not this one's.
pub(crate) fn hit_time_or_step_limit(
    budget: &Budget,
    started_at: Option<i64>,
    now: i64,
    steps: u64,
) -> bool {
    let wall_ms = i64::try_from(budget.wall_secs.saturating_mul(1000)).unwrap_or(i64::MAX);
    let timed_out = started_at.is_some_and(|s| now.saturating_sub(s) >= wall_ms);
    timed_out || steps >= budget.max_steps
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUDGET: Budget = Budget {
        max_steps: 100,
        max_trials: 10,
        wall_secs: 30,
    };

    #[test]
    fn a_complete_run_on_trusted_data_has_no_headline_qualifier() {
        assert_eq!(
            headline_qualifier(&RunCompletion::Complete, WorkerData::Trusted),
            None
        );
    }

    #[test]
    fn an_incomplete_run_is_qualified_by_its_completion_label() {
        for completion in [
            RunCompletion::EndedEarly,
            RunCompletion::Aborted,
            RunCompletion::StoppedAtFirstFailure,
            RunCompletion::Running,
            RunCompletion::TimeOrStepLimited {
                trials_run: 3,
                trials_budget: 10,
            },
        ] {
            assert_eq!(
                headline_qualifier(&completion, WorkerData::Trusted),
                Some(format!("({})", completion.label()))
            );
        }
    }

    #[test]
    fn untrusted_data_is_named_on_an_otherwise_complete_run() {
        assert_eq!(
            headline_qualifier(&RunCompletion::Complete, WorkerData::Unverified).as_deref(),
            Some("(unverified worker data)")
        );
    }

    #[test]
    fn a_run_with_no_worker_trial_data_is_not_called_unverified() {
        assert_eq!(
            headline_qualifier(&RunCompletion::Complete, WorkerData::NoTrialData).as_deref(),
            Some("(no worker trial data)")
        );
        assert_eq!(
            headline_qualifier(&RunCompletion::Aborted, WorkerData::NoTrialData).as_deref(),
            Some("(aborted; no worker trial data)")
        );
    }

    #[test]
    fn both_qualifiers_share_one_pair_of_parentheses() {
        assert_eq!(
            headline_qualifier(&RunCompletion::EndedEarly, WorkerData::Unverified).as_deref(),
            Some("(ended early: trial data is incomplete; unverified worker data)")
        );
    }

    #[test]
    fn the_wall_clock_limit_is_reached_at_exactly_wall_secs() {
        assert!(!hit_time_or_step_limit(&BUDGET, Some(0), 29_999, 1));
        assert!(hit_time_or_step_limit(&BUDGET, Some(0), 30_000, 1));
    }

    #[test]
    fn the_step_limit_is_reached_at_exactly_max_steps() {
        assert!(!hit_time_or_step_limit(&BUDGET, Some(0), 1, 99));
        assert!(hit_time_or_step_limit(&BUDGET, Some(0), 1, 100));
    }

    #[test]
    fn an_unknown_start_time_does_not_count_as_time_spent() {
        assert!(!hit_time_or_step_limit(&BUDGET, None, 90_000, 1));
    }

    #[test]
    fn a_clock_that_went_backwards_does_not_count_as_time_spent() {
        assert!(!hit_time_or_step_limit(&BUDGET, Some(90_000), 0, 1));
    }
}
