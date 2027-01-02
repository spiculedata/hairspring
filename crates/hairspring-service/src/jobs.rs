//! Job lifecycle: leasing, progress, heartbeats, completion and local execution.
use crate::completion::hit_time_or_step_limit;
use crate::decide::{decide, Decision, Evidence, NamedRange};
use crate::keeping::without_stored;
use crate::points::is_dhyve;
use crate::sanitize;
use crate::types::{JobPayload, LeasedJob, RunDetail, StartRun};
use crate::{Result, Service, ServiceError};
use hairspring_engine::backend::Progress;
use hairspring_engine::config::{Budget, MAX_WALL_SECS_CAP};
use hairspring_engine::engine::{Engine, RunRequest};
use hairspring_engine::judged::{JudgedBuffer, JudgedSink};
use hairspring_engine::mode::RunMode;
use hairspring_engine::report::{FailureReport, RunOutcome, RunStatus};
use hairspring_engine::sweep::NOTHING_RATED;
use hairspring_store::{
    now_ms, FinishOutcome, JobResult, JobStatus, NewEvent, NewFailure, RunState, RunStats,
};
use std::cell::Cell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const HEARTBEAT_DIVISOR: u64 = 3;
const MIN_HEARTBEAT: Duration = Duration::from_millis(100);
const HEARTBEAT_TICK: Duration = Duration::from_millis(25);
const SYNC_POLL: Duration = Duration::from_millis(100);
const SYNC_MAX_WAIT: Duration = Duration::from_secs(3600);
const PROGRESS_FORGET_AFTER: Duration = Duration::from_secs(60);
const MAX_TRACKED_RUNS: usize = 10_000;

/// What was last stored of a run's progress.
pub(crate) struct ProgressSeen {
    at: Instant,
    /// Whether an input id was stored in this attempt: its first is stored at once, any later one waits its turn like
    /// other reports.
    input_id: bool,
}

/// What running the engine on a job came back with: a panic, an engine error, or an outcome.
type EngineResult =
    std::thread::Result<std::result::Result<RunOutcome, hairspring_engine::EngineError>>;

/// What a job does when its caller's stop flag is set.
#[derive(Clone, Copy, PartialEq, Eq)]
enum OnStop<'a> {
    /// Give the job up for another attempt (a server shutting down).
    Requeue,
    /// The same, but a run that was started is given up only when it was given more time than the ordinary limit: a stop
    /// cannot wait hours for it, and a service manager would kill it anyway.
    RequeueUnlessShort,
    /// Lease only the job of the run named, and cancel that run (a foreground command interrupted from the terminal).
    Cancel(&'a str),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Abort {
    None,
    Stop,
    Cancelled,
    /// The lease ran out and the run was given to another worker, or ended. Nothing of this attempt is recorded.
    Lost,
}

/// Said when a run crashed and its backend does not start it again.
const CRASH_NOT_RETRIED: &str = "the run crashed (a fault in Hairspring) and was not run again, because this backend takes minutes to set up; the trials and findings judged before the crash are kept";

/// Said when the last attempt of a run found nothing and the run holds a failure all the same.
const FAILED_EARLIER: &str = "an earlier attempt of this run found a failure and did not finish; the failure is kept. The trials and counts are those of the last attempt, in which nothing failed";

/// The same when that attempt ended after its failing trial was stored and before its failure was.
const TRIAL_FAILED_EARLIER: &str = "a trial of an earlier attempt of this run failed, and the attempt did not finish, so there is no failure record; the run's `failing_trial_dropped` event names the seed. The trials and counts are those of the last attempt, in which nothing failed";

fn finished_payload(state: RunState, outcome: Option<&RunOutcome>) -> String {
    let mut payload = serde_json::json!({
        "state": state.as_str(),
        "inconclusive": outcome.map_or(0, |o| o.inconclusive),
        "distinct_schedules": outcome.map_or(0, |o| o.distinct_schedules),
        "work": outcome.map_or(0, |o| o.work),
        // Notes that stand beside the result; read back by `Service::outcome`. Older runs have none.
        "warnings": outcome.map_or_else(Vec::new, |o| o.warnings.clone()),
    });
    // Only a target with `branch_points` has one, so the event of any other run is as it always was.
    if let Some(point) = outcome.and_then(|o| o.saved_point.as_ref()) {
        payload["saved_point"] = serde_json::to_value(point).unwrap_or_default();
    }
    payload.to_string()
}

/// What a finished job's verdict needs to know of the seeds its caller named, or `None` when the rule does not apply.
/// `reported` is how many trial rows the worker says it sent.
fn named_range(
    payload: Option<&JobPayload>,
    clean: &RunOutcome,
    reported: Option<u64>,
) -> Option<NamedRange> {
    let budget = payload.filter(|p| p.is_named_sweep())?.budget?;
    Some(NamedRange {
        seeds: budget.max_trials,
        sends_rows: reported.is_some(),
        claims_nothing_rated: clean
            .error
            .as_deref()
            .is_some_and(|e| e.starts_with(NOTHING_RATED)),
    })
}

impl Service {
    /// Leases the next runnable job and marks its run as started. Jobs that ran out of
    /// attempts through lease expiry are finalised here so their runs never hang.
    pub fn lease(&self, worker_id: &str) -> Result<Option<LeasedJob>> {
        self.lease_matching(worker_id, None)
    }

    /// Like [`Service::lease`], but only the job of the run `run_id` is taken. A foreground command uses this so it
    /// never starts, or marks as running, a run that belongs to a worker.
    fn lease_run(&self, worker_id: &str, run_id: &str) -> Result<Option<LeasedJob>> {
        self.lease_matching(worker_id, Some(run_id))
    }

    fn lease_matching(&self, worker_id: &str, only_run: Option<&str>) -> Result<Option<LeasedJob>> {
        for expired in self.store.fail_expired_jobs(now_ms())? {
            self.finalise_run_as_error(
                &expired.run_id,
                "the worker's lease expired too many times",
            )?;
        }
        loop {
            let now = now_ms();
            let leased = match only_run {
                Some(run_id) => {
                    self.store
                        .lease_run_job(run_id, worker_id, self.cfg.lease_secs, now)?
                }
                None => self.store.lease_job(worker_id, self.cfg.lease_secs, now)?,
            };
            let Some(job) = leased else {
                return Ok(None);
            };
            let payload: JobPayload = match serde_json::from_str(&job.payload_json) {
                Ok(p) => p,
                Err(e) => {
                    self.fail(&job.id, worker_id, &format!("unreadable job payload: {e}"))?;
                    continue;
                }
            };
            match self.store.get_run(&job.run_id)? {
                Some(run) if run.state.is_terminal() => {
                    self.store.complete_job(&job.id, worker_id)?;
                    continue;
                }
                None => {
                    self.fail(&job.id, worker_id, "run no longer exists")?;
                    continue;
                }
                Some(_) => {}
            }
            self.expect_input_id(&job.run_id);
            let now = now_ms();
            self.store.mark_running(&job.run_id, now)?;
            self.store.add_event(
                &job.run_id,
                "started",
                &serde_json::json!({ "worker": worker_id }).to_string(),
                now,
            )?;
            return Ok(Some(LeasedJob {
                job_id: job.id,
                run_id: job.run_id,
                target: payload.target,
                seed: payload.seed,
                budget: payload.budget,
                mode: payload.mode,
                without_faults: payload.without_faults,
                branch: payload.branch,
            }));
        }
    }

    /// A worker's sign of life for the job it holds. A worker that runs one job for hours is heard from only here, so it
    /// also counts as having been seen (a worker not seen for a day may be removed from the list).
    pub fn heartbeat(&self, job_id: &str, worker_id: &str) -> Result<bool> {
        let held = self.store.get_job(job_id)?.filter(|job| {
            job.status == JobStatus::Running && job.lease_owner.as_deref() == Some(worker_id)
        });
        let Some(job) = held else {
            return Ok(false);
        };
        let alive = self.renew_lease(job_id, worker_id, self.lease_secs_for(&job, worker_id)?)?;
        if alive {
            // A foreground command holds a job without being in the worker list, which is not an error.
            let _ = self.store.touch_worker(worker_id, now_ms());
        }
        Ok(alive)
    }

    fn renew_lease(&self, job_id: &str, worker_id: &str, lease_secs: u64) -> Result<bool> {
        Ok(self
            .store
            .heartbeat_job(job_id, worker_id, lease_secs, now_ms())?)
    }

    /// Lets the first input id of a new attempt be stored at once, as another worker may run another input. Nothing else of
    /// the limit is lifted, and a job has few attempts, so a worker that keeps giving a run up gains no more than that.
    fn expect_input_id(&self, run_id: &str) {
        let mut seen = self.progress_seen.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = seen.get_mut(run_id) {
            entry.input_id = false;
        }
    }

    fn should_store_progress_event(&self, run_id: &str, has_input_id: bool) -> bool {
        let mut seen = self.progress_seen.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if seen.len() > MAX_TRACKED_RUNS {
            seen.retain(|_, s| now.duration_since(s.at) < PROGRESS_FORGET_AFTER);
        }
        let had_input_id = seen.get(run_id).is_some_and(|s| s.input_id);
        let too_soon = seen
            .get(run_id)
            .is_some_and(|s| now.duration_since(s.at) < self.cfg.progress_event_interval);
        if too_soon && (had_input_id || !has_input_id) {
            return false;
        }
        let entry = ProgressSeen {
            at: now,
            input_id: had_input_id || has_input_id,
        };
        seen.insert(run_id.to_string(), entry);
        true
    }

    pub fn report_progress(&self, run_id: &str, p: &Progress) -> Result<()> {
        self.store.update_progress(run_id, p.steps, p.trials)?;
        let input_id = p.input_id.as_deref().and_then(sanitize::input_id);
        if self.should_store_progress_event(run_id, input_id.is_some()) {
            let message = sanitize::public_text(&p.message);
            let mut payload =
                serde_json::json!({ "steps": p.steps, "trials": p.trials, "message": message });
            if let Some(id) = input_id {
                payload["input_id"] = id.into();
            }
            self.store
                .add_event(run_id, "progress", &payload.to_string(), now_ms())?;
        }
        Ok(())
    }

    pub(crate) fn owned_running_job(
        &self,
        job_id: &str,
        worker_id: &str,
    ) -> Result<hairspring_store::Job> {
        let job = self
            .store
            .get_job(job_id)?
            .ok_or_else(|| ServiceError::NotFound(format!("job {job_id}")))?;
        if job.status != JobStatus::Running || job.lease_owner.as_deref() != Some(worker_id) {
            return Err(ServiceError::InvalidRequest(
                "job is not leased by this worker".to_string(),
            ));
        }
        Ok(job)
    }

    /// Progress from a (possibly remote) worker; only the current lease holder may report.
    /// Returns whether the worker should keep going (false once the run was cancelled).
    pub fn report_job_progress(&self, job_id: &str, worker_id: &str, p: &Progress) -> Result<bool> {
        let job = self.owned_running_job(job_id, worker_id)?;
        self.report_progress(&job.run_id, p)?;
        self.renew_lease(job_id, worker_id, self.lease_secs_for(&job, worker_id)?)?;
        let cancelled = self
            .store
            .get_run(&job.run_id)?
            .is_some_and(|r| r.state == RunState::Cancelled);
        Ok(!cancelled)
    }

    /// Records the outcome of a leased job (used by local and remote workers alike).
    /// The result is validated and sanitised, then written atomically.
    pub fn complete(&self, job_id: &str, worker_id: &str, outcome: &RunOutcome) -> Result<()> {
        let job = self.owned_running_job(job_id, worker_id)?;
        let run = self
            .store
            .get_run(&job.run_id)?
            .ok_or_else(|| ServiceError::NotFound(format!("run {}", job.run_id)))?;
        let clean = sanitize::outcome(outcome, &run.target)?;
        let payload = serde_json::from_str::<JobPayload>(&job.payload_json).ok();
        let budget = payload.as_ref().and_then(|p| p.budget);
        let mode = payload.as_ref().map_or(RunMode::Search, |p| p.mode);
        let clean = crate::points::gate(payload.as_ref().and_then(|p| p.branch.as_ref()), clean);
        sanitize::check_more_failures(&clean, mode.is_sweep())?;
        let handed_over = self.ingest_local_log(job_id, worker_id, outcome)?;
        // An outcome whose first rows were stored while the run went on says itself how many there are in all.
        let reported = clean.trials_reported.or(handed_over);
        // A worker's word that a run passed or gave no answer is not taken over the rows the server holds for this
        // attempt (rows an earlier attempt left are not these). The run is read again: storing this attempt's own rows
        // raised its ingest attempt.
        let run = self
            .store
            .get_run(&job.run_id)?
            .ok_or_else(|| ServiceError::NotFound(format!("run {}", job.run_id)))?;
        let stale = run.ingest_attempt != 0 && run.ingest_attempt < u64::from(job.attempts);
        let counts = self.counts_from_rows(&run)?;
        let left = counts.as_ref().filter(|_| stale);
        // A failing trial of an attempt that did not finish counts, whether its row is still held or was replaced already.
        let failed_unrecorded =
            left.is_some_and(|s| s.violations > 0) || self.dropped_a_failing_trial(&run.id)?;
        let held = counts.filter(|_| !stale);
        let holds_failure = !self.store.list_failures(&job.run_id)?.is_empty();
        let refused = match stale {
            true => Vec::new(),
            false => self.refused_rows(&run.id)?,
        };
        let decision = decide(&Evidence {
            claim: clean.status,
            rows: held.as_ref(),
            claimed_trials: clean.trials,
            claimed_inconclusive: clean.inconclusive,
            named: named_range(payload.as_ref(), &clean, reported),
            holds_failure: holds_failure || failed_unrecorded,
        });
        let state = decision.state();
        let clean = match (decision, clean.error.is_none()) {
            (Decision::NothingRated, true) => RunOutcome {
                error: Some(format!(
                    "{NOTHING_RATED} (the server holds no rated trial of it); nothing was tested"
                )),
                ..clean
            },
            (Decision::FailedEarlier, _) => RunOutcome {
                error: Some(
                    match holds_failure {
                        true => FAILED_EARLIER,
                        false => TRIAL_FAILED_EARLIER,
                    }
                    .to_string(),
                ),
                ..clean
            },
            (Decision::ViolationFromRows, _) => RunOutcome {
                error: Some(self.violation_from_rows_text(&run)?),
                ..clean
            },
            _ => clean,
        };
        let clean = match self.refused_rows_text(&run.id, &refused)? {
            // First, and in place of the last when the run has as many as it may.
            Some(text) => {
                let warnings = std::iter::once(text).chain(clean.warnings);
                RunOutcome {
                    warnings: warnings.take(sanitize::MAX_WARNINGS).collect(),
                    ..clean
                }
            }
            None => clean,
        };
        let failure = clean
            .failure
            .as_ref()
            .map(|f| self.new_failure(&job.run_id, f))
            .transpose()?;
        let more_failures = clean
            .more_failures
            .iter()
            .map(|f| self.new_failure(&job.run_id, f))
            .collect::<Result<Vec<_>>>()?;
        let stats = self.run_stats(
            &job.run_id,
            job.attempts,
            &clean,
            reported,
            (budget, mode),
            !refused.is_empty(),
        )?;
        let event_payload_json = finished_payload(state, Some(&clean));
        let result = JobResult {
            state,
            steps: clean.steps_executed,
            trials: clean.trials,
            error: clean.error,
            failure,
            more_failures,
            event_payload_json,
            stats,
        };
        match self
            .store
            .finish_job(job_id, worker_id, &result, now_ms())?
        {
            FinishOutcome::NotLeased => Err(ServiceError::InvalidRequest(
                "job is not leased by this worker".to_string(),
            )),
            outcome @ (FinishOutcome::Applied | FinishOutcome::RunAlreadyFinal) => {
                self.forget_progress(&job.run_id);
                if outcome == FinishOutcome::Applied {
                    self.tell_run_ended(&job.run_id, state);
                }
                Ok(())
            }
        }
    }

    /// What is recorded for a run that crashed and is not started again: an error, with the counts of what it had judged.
    fn crashed_outcome(&self, run_id: &str, stored: u64) -> Result<RunOutcome> {
        let crashed = RunOutcome::error(CRASH_NOT_RETRIED);
        let run = self.store.get_run(run_id)?.filter(|_| stored > 0);
        let Some(run) = run else {
            return Ok(crashed);
        };
        let rows = self.counts_from_rows(&run)?.unwrap_or_default();
        Ok(RunOutcome {
            trials_reported: Some(stored),
            ..crashed
                .with_trials_attempted(rows.trials)
                .with_inconclusive(rows.not_rated())
        })
    }

    /// Cancels the run of `job`, after storing the trials the engine judged before it stopped (a cancelled run accepts
    /// no more), and hands back the engine's result without them so that recording it does not store them twice.
    fn cancel_keeping_trials(
        &self,
        job: &LeasedJob,
        worker_id: &str,
        result: EngineResult,
    ) -> Result<EngineResult> {
        let result = match result {
            Ok(Ok(outcome)) => {
                self.ingest_local_log(&job.job_id, worker_id, &outcome)?;
                Ok(Ok(RunOutcome {
                    trial_log: Vec::new(),
                    ..outcome
                }))
            }
            other => other,
        };
        self.cancel_run(&job.run_id)?;
        Ok(result)
    }

    /// A worker's failure report as the row to store: its bundle goes into the blob store.
    pub(crate) fn new_failure(&self, run_id: &str, f: &FailureReport) -> Result<NewFailure> {
        let bundle_hash = self.store.put_blob(f.bundle.as_bytes())?;
        let steps_json =
            serde_json::to_string(&f.steps).map_err(|e| ServiceError::Internal(e.to_string()))?;
        Ok(NewFailure {
            run_id: run_id.to_owned(),
            target: f.target.clone(),
            message: f.message.clone(),
            original_len: f.original_len,
            shrunk_len: f.shrunk_len,
            bundle_hash,
            steps_json,
        })
    }

    /// Like [`Service::complete`], but a result the server refuses (over a size limit, seeds out of order and the like)
    /// ends the run as an error with the reason, and closes the job, instead of leaving the job leased until its lease
    /// runs out. For a worker that runs in this process; a remote worker is told of the refusal and decides itself.
    pub fn complete_or_error(
        &self,
        job_id: &str,
        worker_id: &str,
        outcome: &RunOutcome,
    ) -> Result<()> {
        match self.complete(job_id, worker_id, outcome) {
            Err(ServiceError::InvalidRequest(why)) => {
                let refused = format!("the result was refused: {}", sanitize::public_text(&why));
                self.complete(job_id, worker_id, &RunOutcome::error(refused))
            }
            other => other,
        }
    }

    /// Stores the trial records an in-process worker handed over inside its outcome, batch by batch, and returns how
    /// many it handed over. A remote worker sends its records through the ingest endpoint instead.
    fn ingest_local_log(
        &self,
        job_id: &str,
        worker_id: &str,
        outcome: &RunOutcome,
    ) -> Result<Option<u64>> {
        if outcome.trial_log.is_empty() {
            return Ok(None);
        }
        for batch in crate::ingest::batches(&outcome.trial_log) {
            self.ingest_trials(job_id, worker_id, batch)?;
        }
        Ok(Some(outcome.trial_log.len() as u64))
    }

    /// The figures to store with a finished run. The statistics are folded here from the stored digests; whatever the
    /// worker put in its outcome is not read. A run whose rows do not match what the worker says it ran, or that did
    /// not run to the end of its budget, makes no must-hit claim.
    fn run_stats(
        &self,
        run_id: &str,
        attempt: u32,
        clean: &RunOutcome,
        reported: Option<u64>,
        (budget, mode): (Option<Budget>, RunMode),
        has_refused: bool,
    ) -> Result<RunStats> {
        // Rows an earlier attempt left belong to a run that is over; they are removed when this job finishes.
        let stale = self
            .store
            .get_run(run_id)?
            .is_some_and(|r| r.ingest_attempt != 0 && r.ingest_attempt < u64::from(attempt));
        let held = if stale {
            0
        } else {
            self.store.count_trials(run_id)?
        };
        let counts_match = match reported {
            None => held == 0,
            Some(n) => n == held && (clean.status == RunStatus::Error || clean.trials == held),
        };
        // A run that passed without holding as many trials as it was asked for ended early. If it ended on its
        // wall-clock or step limit, the server's own clock and the step count say so, nothing is missing, and its
        // result stands for the trials it ran. Otherwise whoever called `complete` stopped it, and the trials it never
        // ran cannot back a claim. A sweep that failed is held to the same rule: it does not stop at a failure, so
        // fewer trials than its budget without a limit means its worker did (one that predates sweeps does).
        let uses_rows = held > 0 || reported.is_some();
        let finished_clean = matches!(clean.status, RunStatus::Passed | RunStatus::Inconclusive);
        let ran_to_the_end =
            finished_clean || (mode.is_sweep() && clean.status == RunStatus::Failed);
        let short = ran_to_the_end && uses_rows && budget.is_some_and(|b| held < b.max_trials);
        let limited = match budget {
            Some(b) if short => {
                let started = self.attempt_started_at(run_id, attempt)?;
                // A failed sweep's step count is the worker's own word, and a worker that stopped at the failure (one
                // that predates sweeps) could claim it spent every step. Only the server's clock is believed there.
                let steps = match finished_clean {
                    true => clean.steps_executed,
                    false => 0,
                };
                hit_time_or_step_limit(&b, started, now_ms(), steps)
            }
            _ => false,
        };
        // A trial whose digest was replaced saw things the folded statistics do not include, so the run cannot say
        // nothing is missing. The same holds for a trial that was not stored as sent.
        let capped = !stale && self.store.run_digest_use(run_id)?.capped_trials > 0;
        let mut incomplete = !counts_match || (short && !limited) || capped || has_refused;
        let (properties, property_summary_json) = if held == 0 {
            (Vec::new(), None)
        } else {
            match self.fold_run(run_id) {
                Ok(folded) => {
                    let withhold = incomplete || !finished_clean;
                    self.property_rows(&folded, withhold)
                }
                Err(e) => {
                    eprintln!("hairspring: cannot fold the trials of {run_id}: {e}");
                    incomplete = true;
                    (Vec::new(), None)
                }
            }
        };
        // The coverage series is worked out here, once, so no read of the finished run has to scan its trials. It is a
        // second pass over the digests next to the fold above, not part of it: the job's lease is still held, so no
        // trial can arrive between the two, and a series that is missing or fails is simply worked out on first read.
        let coverage_json = if held > 0 && self.run_is_open(run_id)? {
            self.coverage_to_store(run_id)
        } else {
            None
        };
        Ok(RunStats {
            inconclusive: clean.inconclusive,
            distinct_schedules: clean.distinct_schedules,
            work: clean.work,
            // From the run's own mode, not from anything in the outcome: a sweep does not stop at a failure.
            stopped_at_first_failure: clean.status == RunStatus::Failed && !mode.is_sweep(),
            ingest_incomplete: incomplete,
            property_summary_json,
            properties,
            coverage_json,
        })
    }

    /// Whether the run can still be finished (a cancelled or finished run keeps nothing a job writes).
    fn run_is_open(&self, run_id: &str) -> Result<bool> {
        Ok(self
            .store
            .get_run(run_id)?
            .is_some_and(|r| !r.state.is_terminal()))
    }

    fn forget_progress(&self, run_id: &str) {
        self.progress_seen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(run_id);
        self.attempt_starts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(run_id);
    }

    pub(crate) fn finalise_run_as_error(&self, run_id: &str, reason: &str) -> Result<()> {
        let now = now_ms();
        let payload = finished_payload(RunState::Error, None);
        let event = NewEvent {
            kind: "finished",
            payload_json: &payload,
        };
        let ended = self
            .store
            .finish_run_as_error(run_id, reason, &event, now)?;
        self.forget_progress(run_id);
        if ended {
            self.tell_run_ended(run_id, RunState::Error);
        }
        Ok(())
    }

    /// Records a transient worker failure; the job is retried until attempts run out,
    /// at which point its run is finalised as an error.
    pub fn fail(&self, job_id: &str, worker_id: &str, error: &str) -> Result<()> {
        // The reason comes from a worker and is shown as the run's error, so it is cleaned like a result's error.
        let error = &sanitize::public_text(error);
        let now = now_ms();
        if !self.store.fail_job(job_id, worker_id, error, now)? {
            return Ok(()); // not the lease holder (stale report): nothing to change
        }
        if let Some(job) = self.store.get_job(job_id)? {
            if job.status == JobStatus::Failed {
                self.finalise_run_as_error(&job.run_id, error)?;
            }
        }
        Ok(())
    }

    /// Leases and executes one job locally. Returns false when the queue is empty.
    pub fn execute_next(&self, engine: &Engine, worker_id: &str) -> Result<bool> {
        self.execute_next_until(engine, worker_id, &AtomicBool::new(false))
    }

    /// Like [`Service::execute_next`], for a worker of a server. When `stopping` becomes true, a run that still waits for an
    /// experiment is not started and goes back to the queue. One that was started is run to its end, unless it was given more
    /// than [`MAX_WALL_SECS_CAP`] seconds: that one goes back to the queue too, and the next attempt starts it over.
    pub fn execute_next_serving(
        &self,
        engine: &Engine,
        worker_id: &str,
        stopping: &AtomicBool,
    ) -> Result<bool> {
        self.execute_next_on_stop(engine, worker_id, stopping, OnStop::RequeueUnlessShort)
    }

    /// Like [`Service::execute_next`], but stops the job (and requeues it) when `stop` becomes true.
    /// A heartbeat keeps the lease alive while the run is silent; cancelling the run stops it too.
    pub fn execute_next_until(
        &self,
        engine: &Engine,
        worker_id: &str,
        stop: &AtomicBool,
    ) -> Result<bool> {
        self.execute_next_on_stop(engine, worker_id, stop, OnStop::Requeue)
    }

    /// Leases and executes the job of `own_run` only (jobs of other runs are left to workers), and cancels the run,
    /// instead of requeuing the job, when `stop` becomes true. The cancel is made before the engine's result is
    /// recorded, so the run ends `cancelled` however the engine ended.
    fn execute_next_cancelling(
        &self,
        engine: &Engine,
        worker_id: &str,
        stop: &AtomicBool,
        own_run: &str,
    ) -> Result<bool> {
        self.execute_next_on_stop(engine, worker_id, stop, OnStop::Cancel(own_run))
    }

    fn execute_next_on_stop(
        &self,
        engine: &Engine,
        worker_id: &str,
        stop: &AtomicBool,
        on_stop: OnStop,
    ) -> Result<bool> {
        // A foreground command leases only the job of its own run; a worker leases the oldest of any run.
        let leased = match on_stop {
            OnStop::Cancel(own_run) => self.lease_run(worker_id, own_run)?,
            OnStop::Requeue | OnStop::RequeueUnlessShort => self.lease(worker_id)?,
        };
        let Some(job) = leased else {
            return Ok(false);
        };
        self.record_engine_inputs(engine, &job.job_id, worker_id, &job.run_id, &job.target);
        let judged = Arc::new(JudgedBuffer::default());
        let req = RunRequest {
            target: job.target.clone(),
            seed: job.seed,
            budget: job.budget,
            mode: job.mode,
            finding_sink: None,
            judged_sink: Some(JudgedSink::new(&judged)),
            without_faults: job.without_faults,
            branch: job.branch.clone(),
        };
        let engine = &engine.for_accepted(job.budget);
        let abort = Cell::new(Abort::None);
        let started = Cell::new(false);
        let long = job.budget.is_some_and(|b| b.wall_secs > MAX_WALL_SECS_CAP);
        let done = AtomicBool::new(false);
        let heartbeat_every = Duration::from_millis(
            (self.cfg.lease_secs * 1000 / HEARTBEAT_DIVISOR).max(MIN_HEARTBEAT.as_millis() as u64),
        );

        let (result, stored) = std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut last = Instant::now();
                while !done.load(Ordering::SeqCst) {
                    std::thread::sleep(HEARTBEAT_TICK);
                    if last.elapsed() >= heartbeat_every {
                        // Best effort: a missed beat is retried on the next tick.
                        let _ = self.heartbeat(&job.job_id, worker_id);
                        last = Instant::now();
                    }
                }
            });
            let go_on = || {
                let may_stop = on_stop != OnStop::RequeueUnlessShort || long || !started.get();
                if may_stop && stop.load(Ordering::SeqCst) {
                    abort.set(match on_stop {
                        OnStop::Requeue | OnStop::RequeueUnlessShort => Abort::Stop,
                        OnStop::Cancel(_) => Abort::Cancelled,
                    });
                    return false;
                }
                if self
                    .store
                    .get_run(&job.run_id)
                    .ok()
                    .flatten()
                    .is_some_and(|r| r.state == RunState::Cancelled)
                {
                    abort.set(Abort::Cancelled);
                    return false;
                }
                true
            };
            let spec = engine.config().targets.get(&job.target);
            let turn = match spec.is_some_and(|s| is_dhyve(&s.kind)) {
                false => Ok(Some(None)),
                true => catch_unwind(AssertUnwindSafe(|| self.turns.run(&go_on).map(Some))),
            };
            let turn = match turn {
                Ok(Some(turn)) => turn,
                // Nothing was started, so there is nothing to store.
                not_started => {
                    done.store(true, Ordering::SeqCst);
                    let stopped = || Ok(RunOutcome::error("stopped before it was started"));
                    return (not_started.map(|_| stopped()), 0);
                }
            };
            started.set(true);
            let keeper = scope.spawn(|| self.keep_judged(&job, worker_id, &judged));
            let outcome = catch_unwind(AssertUnwindSafe(|| {
                engine.run(&req, &mut |p| {
                    // A store that does not answer says nothing about the lease, and the run goes on.
                    let lease_secs = self.cfg.lease_secs;
                    if matches!(
                        self.renew_lease(&job.job_id, worker_id, lease_secs),
                        Ok(false)
                    ) {
                        abort.set(Abort::Lost);
                        return false;
                    }
                    let _ = self.report_progress(&job.run_id, &p);
                    go_on()
                })
            }));
            drop(turn);
            // However the engine ended, what it had judged is stored first.
            judged.close();
            let stored = keeper.join().unwrap_or(0);
            done.store(true, Ordering::SeqCst);
            (outcome, stored)
        });
        // Asked once more, because a lease can also be lost after the engine's last report.
        let lost = || matches!(self.heartbeat(&job.job_id, worker_id), Ok(false));
        if abort.get() == Abort::Lost || lost() {
            eprintln!(
                "hairspring: stopped run {}: its lease ran out and it was given up or to another worker",
                job.run_id
            );
            return Ok(true);
        }
        let result = result.map(|r| r.map(|outcome| without_stored(outcome, stored)));

        // An interrupt that ended the engine early (it saw the flag between batches, or a trial it was running was
        // killed and came back as an error) cancels the run now, before the result is recorded: left to a later cancel,
        // the result could end the run as an error first. A run that finished on its own stands.
        let ended_early = abort.get() == Abort::Cancelled
            || !matches!(&result, Ok(Ok(o)) if o.status != RunStatus::Error);
        let result =
            if matches!(on_stop, OnStop::Cancel(_)) && stop.load(Ordering::SeqCst) && ended_early {
                self.cancel_keeping_trials(&job, worker_id, result)?
            } else {
                result
            };
        match (result, abort.get()) {
            (Ok(_), Abort::Stop) => self.fail(&job.job_id, worker_id, "interrupted by shutdown")?,
            (Ok(Ok(outcome)), _) => {
                self.complete_or_error(&job.job_id, worker_id, &outcome.with_texts_fitted())?
            }
            (Ok(Err(e)), _) => {
                self.complete(&job.job_id, worker_id, &RunOutcome::error(e.to_string()))?
            }
            // A backend whose runs are slow to set up is not started again: the run ends as an error now. The trials and
            // findings stored before the crash are kept, and its counts are those of the stored trials.
            (Err(_), _) if !engine.retries_after_crash(&job.target) => self.complete(
                &job.job_id,
                worker_id,
                &self.crashed_outcome(&job.run_id, stored)?,
            )?,
            (Err(_), _) => self.fail(
                &job.job_id,
                worker_id,
                "worker panicked while running the target",
            )?,
        }
        Ok(true)
    }

    /// Starts a run that stops at its first failure and drives the queue until it is finished (CLI / local mode).
    pub fn run_sync(&self, engine: &Engine, req: &StartRun) -> Result<RunDetail> {
        self.run_sync_with_mode(engine, req, RunMode::Search)
    }

    /// Starts a run in `mode` and drives the queue until it is finished.
    pub fn run_sync_with_mode(
        &self,
        engine: &Engine,
        req: &StartRun,
        mode: RunMode,
    ) -> Result<RunDetail> {
        self.run_sync_until(engine, req, mode, &AtomicBool::new(false))
    }

    /// Like [`Service::run_sync_with_mode`], but cancels the run once `stop` becomes true (an interrupt from the
    /// terminal). The engine hears it through its progress callback (or, for a trial it was running, as a failed
    /// trial), the run ends `cancelled` with the trials stored so far, and whatever the engine returns afterwards is
    /// not recorded. Whoever sets `stop` is also responsible for stopping any child process that is mid-trial.
    pub fn run_sync_until(
        &self,
        engine: &Engine,
        req: &StartRun,
        mode: RunMode,
        stop: &AtomicBool,
    ) -> Result<RunDetail> {
        self.run_sync_range_until(engine, req, mode, false, stop)
    }

    /// [`Service::run_sync_until`] for a run whose seed range or trial count the caller named (see
    /// [`Service::start_run_in`]).
    pub fn run_sync_range_until(
        &self,
        engine: &Engine,
        req: &StartRun,
        mode: RunMode,
        range_named: bool,
        stop: &AtomicBool,
    ) -> Result<RunDetail> {
        let run = self.start_run_in(engine, req, mode, range_named)?;
        self.drive_until_finished(engine, &run.id, stop)
    }

    /// [`Service::start_without_faults`], run here to its end (see [`Service::run_sync_until`] for `stop`).
    pub fn run_sync_without_faults(
        &self,
        engine: &Engine,
        target: &str,
        seed: u64,
        budget: Option<Budget>,
        stop: &AtomicBool,
    ) -> Result<RunDetail> {
        let run = self.start_without_faults(engine, target, seed, budget)?;
        self.drive_until_finished(engine, &run.id, stop)
    }

    /// Runs queued jobs here until the existing run `run_id` is over (see [`Service::run_sync_until`] for `stop`), or
    /// waits for another process that holds its job.
    pub fn finish_run_until(
        &self,
        engine: &Engine,
        run_id: &str,
        stop: &AtomicBool,
    ) -> Result<RunDetail> {
        self.drive_until_finished(engine, run_id, stop)
    }

    /// Runs queued jobs here until the run is over, waiting for another process that holds the job.
    fn drive_until_finished(
        &self,
        engine: &Engine,
        run_id: &str,
        stop: &AtomicBool,
    ) -> Result<RunDetail> {
        let worker = Service::local_worker_id();
        let deadline = Instant::now() + SYNC_MAX_WAIT;
        loop {
            let detail = self
                .get_run(run_id)?
                .ok_or_else(|| ServiceError::NotFound(run_id.to_string()))?;
            if detail.run.state.is_terminal() {
                return Ok(detail);
            }
            // Interrupted before leasing anything: cancel our run and be done.
            if stop.load(Ordering::SeqCst) {
                self.cancel_run(run_id)?;
                continue;
            }
            let ran = self.execute_next_cancelling(engine, &worker, stop, run_id)?;
            // Interrupted while a job ran, or with our run still open: it may be held by another process. Cancel it now
            // rather than wait for it.
            if stop.load(Ordering::SeqCst) {
                self.cancel_run(run_id)?;
                continue;
            }
            // If nothing is left to execute here, another process may hold our job; wait for it.
            if !ran {
                if Instant::now() >= deadline {
                    return Err(ServiceError::Internal(
                        "timed out waiting for the run to finish".to_string(),
                    ));
                }
                std::thread::sleep(SYNC_POLL);
            }
        }
    }
}
