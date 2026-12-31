//! Storing what a run judges while it goes on, for a run this process executes. A remote worker does the same over HTTP.
//!
//! What is stored here is a prefix of the rows in the run's outcome, so finishing the job only has to add the rest. The
//! store refuses rows from whoever does not hold the job's lease, takes a row it already has as a repeat, and starts over
//! when a later attempt of the job sends its first row.
use crate::sanitize;
use crate::types::LeasedJob;
use crate::{Result, Service, ServiceError};
use hairspring_engine::judged::{Judged, JudgedBuffer};
use hairspring_engine::report::{FailureReport, RunOutcome};
use hairspring_engine::sweep::MAX_FAILURE_ROWS;
use hairspring_engine::trial_log::TrialReport;
use hairspring_store::{now_ms, KeepOutcome};
use std::time::{Duration, Instant};

/// Passing trials are stored this long after the last ones, together. A failing trial is stored at once.
const GAP: Duration = Duration::from_millis(100);

/// What the store failed to take is handed to it again after this long, also when no other trial comes.
const AGAIN: Duration = Duration::from_millis(250);

/// What was taken from the buffer and is not stored yet.
#[derive(Default)]
struct Waiting {
    trials: Vec<TrialReport>,
    findings: Vec<FailureReport>,
}

impl Waiting {
    fn is_empty(&self) -> bool {
        self.trials.is_empty() && self.findings.is_empty()
    }

    fn add(&mut self, items: Vec<Judged>) {
        for item in items {
            match item {
                Judged::Trial(t) => self.trials.push(*t),
                Judged::Finding(f) => self.findings.push(*f),
            }
        }
    }
}

impl Service {
    /// Stores what `buffer` gives until the run has ended, and says how many trials were stored. A store that fails (busy, or
    /// out of reach) is asked again until it takes them. A refusal ends it: finishing the job then sends the rest, and
    /// says why it was refused.
    pub(crate) fn keep_judged(
        &self,
        job: &LeasedJob,
        worker_id: &str,
        buffer: &JudgedBuffer,
    ) -> u64 {
        let (mut stored, mut findings) = (0, 0);
        let mut waiting = Waiting::default();
        let mut last = Instant::now();
        while let Some(items) = buffer.next(last, GAP, (!waiting.is_empty()).then_some(AGAIN)) {
            waiting.add(items);
            match self.store_waiting(job, worker_id, &mut waiting, &mut stored, &mut findings) {
                Ok(()) | Err(ServiceError::Store(_)) => {}
                Err(_) => {
                    buffer.give_up();
                    return stored;
                }
            }
            last = Instant::now();
        }
        // What the store failed to take the last time, once more. If it fails again the outcome still has it, but the outcome
        // of a cancelled run is not recorded: its last findings are lost if the store fails until then.
        let _ = self.store_waiting(job, worker_id, &mut waiting, &mut stored, &mut findings);
        stored
    }

    fn store_waiting(
        &self,
        job: &LeasedJob,
        worker_id: &str,
        waiting: &mut Waiting,
        stored: &mut u64,
        findings: &mut usize,
    ) -> Result<()> {
        while !waiting.trials.is_empty() {
            let size = crate::ingest::batches(&waiting.trials)[0].len();
            self.ingest_trials(&job.job_id, worker_id, &waiting.trials[..size])?;
            waiting.trials.drain(..size);
            *stored += size as u64;
        }
        while let Some(f) = waiting.findings.first() {
            if *findings < MAX_FAILURE_ROWS {
                self.keep_finding(job, worker_id, f)?;
                *findings += 1;
            }
            waiting.findings.remove(0);
        }
        Ok(())
    }

    /// Stores one finding, cleaned exactly as finishing the job would clean it, so that the two are seen to be the same.
    fn keep_finding(&self, job: &LeasedJob, worker_id: &str, f: &FailureReport) -> Result<()> {
        let clean = sanitize::failure(&f.clone().with_texts_fitted(), &job.target)?;
        let new = self.new_failure(&job.run_id, &clean)?;
        let kept = self
            .store
            .keep_failure(&job.job_id, worker_id, &new, now_ms())?;
        match kept {
            KeepOutcome::Kept | KeepOutcome::AlreadyKept => Ok(()),
            KeepOutcome::NotLeased | KeepOutcome::RunNotOpen => Err(ServiceError::InvalidRequest(
                "the run no longer takes findings from this worker".to_string(),
            )),
        }
    }
}

/// The outcome without the rows that are stored already. It still says how many trials there were in all.
pub(crate) fn without_stored(mut outcome: RunOutcome, stored: u64) -> RunOutcome {
    if stored == 0 {
        return outcome;
    }
    let total = outcome.trial_log.len();
    let first = usize::try_from(stored).unwrap_or(total).min(total);
    let rest = outcome.trial_log.split_off(first);
    RunOutcome {
        trial_log: rest,
        trials_reported: Some(stored.max(total as u64)),
        ..outcome
    }
}
