//! What the service knows about sweep runs: a run's mode, its trial budget as the bound on its rows, and the aggregate
//! of a stored sweep, read back from the rows the server holds and never from what a worker said.
use crate::scan::Flow;
use crate::types::JobPayload;
use crate::{Result, RunCompletion, Service};
use hairspring_engine::config::MAX_TRIALS_CAP;
use hairspring_engine::mode::RunMode;
use hairspring_engine::sweep::SweepSummary;
use hairspring_engine::trial_log::ReportedVerdict;
use hairspring_store::{RunRecord, TrialVerdict};

/// The mode a job or run was started in; a payload that predates modes, or cannot be read, is a search.
pub(crate) fn mode_of(payload_json: &str) -> RunMode {
    serde_json::from_str::<JobPayload>(payload_json).map_or(RunMode::Search, |p| p.mode)
}

/// Whether the run is a sweep whose caller named the seed range or trial count; false for an older payload.
pub(crate) fn range_named_of(payload_json: &str) -> bool {
    serde_json::from_str::<JobPayload>(payload_json).is_ok_and(|p| p.is_named_sweep())
}

/// What the rows of a job must look like, from the job itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RowRules {
    /// How many trial rows the job may hold: its budget's trial count (at least one trial always runs), and never more
    /// than the most any run may be asked for. A payload without a budget is held to the cap alone.
    pub limit: u64,
    /// For a sweep, the seed of trial 0. Every backend runs trial `n` at this seed plus `n` (wrapping), so a row that
    /// says otherwise did not come from this run, and a worker could use it to name an arbitrary failing seed. A search
    /// is not held to it (the rows of a search are optional extras, and older tests and tools send any seed).
    pub seed_base: Option<u64>,
    /// The run leaves its target's faults out: its rows count in no rate, whatever the worker says.
    pub in_no_rate: bool,
}

impl RowRules {
    /// The seed trial `seq` must carry, when the job fixes it.
    pub(crate) fn seed_of(&self, seq: u64) -> Option<u64> {
        self.seed_base.map(|base| base.wrapping_add(seq))
    }
}

pub(crate) fn row_rules(payload_json: &str) -> RowRules {
    let payload = serde_json::from_str::<JobPayload>(payload_json).ok();
    let limit = payload
        .as_ref()
        .and_then(|p| p.budget)
        .map_or(MAX_TRIALS_CAP, |b| b.max_trials.clamp(1, MAX_TRIALS_CAP));
    let in_no_rate = payload.as_ref().is_some_and(|p| p.without_faults);
    let seed_base = payload.filter(|p| p.mode.is_sweep()).map(|p| p.seed);
    RowRules {
        limit,
        seed_base,
        in_no_rate,
    }
}

/// Whether `held` rows are fewer than the run's budget asked for. `completion_for` labels any run with a stand-in digest
/// "digest allowance used up", even one that also stopped short, so an incomplete run is held back here as well when it
/// is short: only a full-budget run whose sole problem is capped digests keeps its summary. `held` is the number of
/// rows the server holds, never the trial count the worker put in its outcome (`run.trials`), which a worker can set
/// to the budget whatever it ran.
fn short_of_budget(run: &RunRecord, held: u64) -> bool {
    serde_json::from_str::<JobPayload>(&run.config_json)
        .ok()
        .and_then(|p| p.budget)
        .is_some_and(|b| held < b.max_trials.max(1))
}

fn reported(v: TrialVerdict) -> ReportedVerdict {
    match v {
        TrialVerdict::Pass => ReportedVerdict::Pass,
        TrialVerdict::Violation => ReportedVerdict::Violation,
        TrialVerdict::Inconclusive => ReportedVerdict::Inconclusive,
        TrialVerdict::Cut => ReportedVerdict::Cut,
        TrialVerdict::Unusable => ReportedVerdict::Unusable,
        TrialVerdict::Infra => ReportedVerdict::Infra,
    }
}

impl Service {
    /// The aggregate of a stored sweep, counted from its trial rows (their verdicts and seeds only: no digest or text is
    /// read). `None` for a run that was not a sweep, whose job stored no rows, or that ended early
    /// ([`RunCompletion::EndedEarly`]): it stopped short of its budget without reaching a limit (a worker that predates
    /// sweeps stops at the first failure), so what its rows hold depends on how it stopped and is not the figure of a
    /// sweep. A run that is incomplete only because digests were replaced by stand-ins
    /// ([`RunCompletion::DigestAllowanceUsedUp`]) keeps its summary: the summary reads verdicts and seeds, which the
    /// stand-ins leave alone, but only when the run also ran its whole trial budget (see [`short_of_budget`]). One with
    /// trials that were not stored as sent ([`RunCompletion::RowsRefused`]) has none: such a trial counts as a violation but
    /// never as a pass, so a rate over them would be wrong.
    pub(crate) fn sweep_summary(&self, run: &RunRecord) -> Result<Option<SweepSummary>> {
        let Some(counted) = self.sweep_counts(run)? else {
            return Ok(None);
        };
        let withheld = run.ingest_incomplete
            && (short_of_budget(run, counted.trials)
                || matches!(
                    self.completion_for(run)?,
                    RunCompletion::EndedEarly | RunCompletion::RowsRefused
                ));
        Ok((!withheld).then_some(counted))
    }

    /// The verdict counts of a sweep's stored rows, whatever became of the run: the figures a report may state as
    /// counts even when it may not state a rate. `None` for a run that was not a sweep or holds no rows. Nothing the
    /// worker said about its trial counts is read. A finished run's counts are read through [`Service::sweep_counts`],
    /// which keeps them.
    pub(crate) fn sweep_counts_from_rows(&self, run: &RunRecord) -> Result<Option<SweepSummary>> {
        if !mode_of(&run.config_json).is_sweep() {
            return Ok(None);
        }
        self.counts_from_rows(run)
    }

    /// What a run says when the rows it holds include a violation its worker did not report as a failure: the lowest
    /// violating seed and its trial (never the row's reason, which is the guest's text).
    pub(crate) fn violation_from_rows_text(&self, run: &RunRecord) -> Result<String> {
        let mut lowest: Option<(u64, u64)> = None;
        self.scan_strip_rows(&run.id, None, |row| {
            if row.verdict == TrialVerdict::Violation
                && lowest.is_none_or(|(seed, _)| row.seed < seed)
            {
                lowest = Some((row.seed, row.seq));
            }
            Ok(Flow::Continue)
        })?;
        // The row's reason is the guest's text and stays out of the run's own error; it is on the trial's page.
        Ok(match lowest {
            Some((seed, seq)) => format!(
                "a trial was a violation, but the worker sent no failure record: lowest violating seed {seed}: see trial {seq} of this run in the web UI or the API for its reason"
            ),
            None => "a trial was a violation, but the worker sent no failure record".to_string(),
        })
    }

    /// The verdict counts of whatever trial rows a run holds, whatever its mode (a search stores them too, when its
    /// worker sends them). `None` when it holds none.
    pub(crate) fn counts_from_rows(&self, run: &RunRecord) -> Result<Option<SweepSummary>> {
        let mut summary = SweepSummary::default();
        let mut timed_out = Vec::new();
        // A trial that was not stored as sent answers nothing: whatever its worker called it, only a violation counts.
        let refused = self.refused_rows(&run.id)?;
        self.scan_strip_rows(&run.id, None, |row| {
            let verdict = match row.verdict {
                TrialVerdict::Pass | TrialVerdict::Cut
                    if refused.binary_search(&row.seq).is_ok() =>
                {
                    ReportedVerdict::Unusable
                }
                other => reported(other),
            };
            summary = std::mem::take(&mut summary).with_trial(verdict, row.seed);
            if row.verdict == TrialVerdict::Inconclusive {
                timed_out.push(row.seq);
            }
            Ok(Flow::Continue)
        })?;
        // The reason of a trial that ran out of time says whether it had printed a violation marker first. Only the rows
        // that ran out of time are read.
        for seq in timed_out {
            if let Some(trial) = self.store.get_trial(&run.id, seq)? {
                summary = summary.with_reason(reported(trial.verdict), &trial.reason);
            }
        }
        Ok((summary.trials > 0).then_some(summary))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_payload_without_a_mode_is_a_search_and_one_that_cannot_be_read_is_too() {
        let old = r#"{"target":"t","seed":1,"budget":null}"#;
        assert_eq!(mode_of(old), RunMode::Search);
        assert_eq!(mode_of("not json"), RunMode::Search);
        let new = r#"{"target":"t","seed":1,"budget":null,"mode":"sweep"}"#;
        assert_eq!(mode_of(new), RunMode::Sweep);
    }

    #[test]
    fn the_row_limit_is_the_budget_clamped_to_at_least_one_and_at_most_the_cap() {
        let with = |trials: u64| {
            format!(
                r#"{{"target":"t","seed":1,"budget":{{"max_steps":1,"max_trials":{trials},"wall_secs":1}}}}"#
            )
        };
        assert_eq!(row_rules(&with(7)).limit, 7);
        assert_eq!(row_rules(&with(0)).limit, 1);
        assert_eq!(row_rules(&with(u64::MAX)).limit, MAX_TRIALS_CAP);
        assert_eq!(
            row_rules(r#"{"target":"t","seed":1,"budget":null}"#).limit,
            MAX_TRIALS_CAP
        );
        assert_eq!(row_rules("not json").limit, MAX_TRIALS_CAP);
    }

    #[test]
    fn only_a_sweep_fixes_the_seed_of_each_row_and_it_wraps() {
        let search = row_rules(r#"{"target":"t","seed":5,"budget":null}"#);
        assert_eq!(search.seed_of(3), None);
        let sweep = row_rules(&format!(
            r#"{{"target":"t","seed":{},"budget":null,"mode":"sweep"}}"#,
            u64::MAX
        ));
        assert_eq!(sweep.seed_of(0), Some(u64::MAX));
        assert_eq!(sweep.seed_of(2), Some(1));
    }
}
