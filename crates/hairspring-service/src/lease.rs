//! How long a worker holds its run without a sign of life.
//!
//! When that time is over the run goes to another worker and begins again at its first seed, so what is lost grows with
//! the run. A worker on another machine therefore gets longer, the longer its run has gone on, and a server that is away
//! for a while does not cost hours of work. A worker of the server itself, or a foreground command, keeps the ordinary
//! lease: it ends with its process, and its run should not wait.
use crate::{Result, Service};
use hairspring_store::{now_ms, Job};
use std::collections::HashMap;

/// The part of the time a run has gone on that its worker may be silent for.
const PART: i64 = 10;
/// The longest such time, in seconds.
const MAX_SECS: u64 = 30 * 60;
const MAX_TRACKED_RUNS: usize = 10_000;

/// When the attempt at a run that was last asked for began: its number, and the time.
pub(crate) type AttemptStarts = HashMap<String, (u32, i64)>;

fn lease_after(gone_on_ms: i64, ordinary_secs: u64) -> u64 {
    let part = u64::try_from(gone_on_ms / 1000 / PART).unwrap_or(0);
    part.min(MAX_SECS).max(ordinary_secs)
}

impl Service {
    /// The length of the lease that a sign of life from `worker_id`, which holds `job`, is worth now.
    pub(crate) fn lease_secs_for(&self, job: &Job, worker_id: &str) -> Result<u64> {
        let ordinary = self.cfg.lease_secs;
        // Only a worker on another machine has a secret.
        if self.store.worker_secret_hash(worker_id)?.is_none() {
            return Ok(ordinary);
        }
        let began = self.attempt_start(job)?;
        Ok(began.map_or(ordinary, |at| {
            lease_after(now_ms().saturating_sub(at), ordinary)
        }))
    }

    /// [`Service::attempt_started_at`], read once for each attempt: for a later one it goes through the run's events.
    fn attempt_start(&self, job: &Job) -> Result<Option<i64>> {
        let starts = || {
            self.attempt_starts
                .lock()
                .unwrap_or_else(|e| e.into_inner())
        };
        if let Some((attempt, at)) = starts().get(&job.run_id) {
            if *attempt == job.attempts {
                return Ok(Some(*at));
            }
        }
        let began = self.attempt_started_at(&job.run_id, job.attempts)?;
        if let Some(at) = began {
            let mut starts = starts();
            if starts.len() >= MAX_TRACKED_RUNS {
                starts.clear();
            }
            starts.insert(job.run_id.clone(), (job.attempts, at));
        }
        Ok(began)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_a_tenth_of_the_time_gone_on_within_limits() {
        let after = |secs: i64| lease_after(secs * 1000, 120);
        assert_eq!(
            [after(0), after(600), after(1200), after(1210)],
            [120, 120, 120, 121]
        );
        assert_eq!(
            [after(3600), after(18_000), after(86_400)],
            [360, 1800, 1800]
        );
        assert_eq!(after(-5), 120, "a clock that was set back");
        assert_eq!(
            lease_after(0, 7200),
            7200,
            "a longer ordinary lease is never cut"
        );
    }
}
