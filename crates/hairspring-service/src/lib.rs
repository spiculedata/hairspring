//! Service layer: the single place that turns "start a run / lease a job /
//! record an outcome / replay a bundle" into store and engine calls. The CLI,
//! the REST server, remote workers and the MCP server all go through it.
mod bugs;
mod claim_view;
pub mod claims;
mod command_keys;
mod completion;
mod confirm;
mod confirm_claims;
mod confirm_sanitize;
mod confirm_view;
mod coverage_cache;
mod coverage_series;
mod decide;
mod digest_cap;
mod error;
pub mod experiments;
mod history;
mod ingest;
mod jobs;
mod keeping;
mod lease;
mod list_pages;
pub mod ndjson;
mod output_reader;
mod output_search;
mod output_view;
mod points;
mod properties;
mod property_query;
mod query;
mod refused_row;
mod report_file;
mod result_cache;
mod run_facts;
mod run_inputs;
pub mod sanitize;
mod scan;
mod search;
mod strip_query;
mod sweep;
mod tree_input;
mod trial_class;
mod trial_query;
mod turns;
mod types;
pub mod view;
mod workers_view;

pub use bugs::{
    Again, Alike, BugGroup, BugLimits, BugLine, BugWatch, EarlierGuest, EarlierLimits,
    EarlierRunView, EarlierRuns, EarlierWays, ExampleFailure, FirstRun, GuestBug, NotSeen,
    NotSeenGuest, OutputsRead, Problem, ProblemExample, ProblemExamples, ProblemGuest, ProblemPage,
    ProblemQuery, ProblemRuns, RunBugs, SeenIn, WayMark, MAX_GROUP_SEEDS, MAX_GROUP_SIGNS,
    NOT_EARLIER,
};
pub use claim_view::ClaimView;
pub use completion::{completion_of, RunCompletion};
pub use confirm::ConfirmationReceipt;
pub use confirm_view::{CheckGuest, CheckView, FailureChecks, FindingSummary};
pub use digest_cap::DIGEST_CAPPED_REASON;
pub use error::ServiceError;
pub use experiments::{BegunExperiment, ExperimentView, StartExperiment};
pub use history::{HistoryCell, HistoryGuest, HistoryProperty, HistoryRun, TargetHistory};
pub use list_pages::{
    FailureListQuery, FailurePage, FailureScope, RunListQuery, RunPage, DEFAULT_LIST_PAGE,
    MAX_LIST_OFFSET, MAX_LIST_PAGE, STATUS_SCAN_CAP,
};
pub use output_search::{
    displayable, OutputContextLine, OutputHit, OutputHitText, OutputHitsPage, OutputLimits,
    OutputPlace, OutputPlaceText, OutputQuery, OutputRead, OutputRun, OutputSeedsPage, OutputTrial,
    DEFAULT_CONTEXT_LINES, DEFAULT_OUTPUT_HITS, DEFAULT_OUTPUT_TRIALS, MAX_CONTEXT_LINES,
    MAX_NEEDLE_CHARS, MAX_OUTPUT_HITS, MAX_OUTPUT_TRIALS,
};
pub use points::{
    BranchView, RunPoints, StartBranch, DEFAULT_BRANCHES_LISTED, MAX_BRANCHES_LISTED,
};
pub use query::{
    PropertyQuery, SeedQuery, StripQuery, TrialQuery, DEFAULT_PAGE, MAX_PAGE, MAX_PREFIX_BYTES,
    MAX_SEED_PAGE, MAX_STRIP_PAGE,
};
pub use refused_row::ROW_REFUSED_REASON;
pub use report_file::{ReportFormat, RunReport};
pub use run_inputs::{RunInputsReceipt, RunInputsSubmission, RunInputsView};
pub use search::{
    PropertyGuest, PropertyHit, SearchResults, SearchScope, TargetHit, MAX_SEARCH_CHARS,
    SEARCH_PER_GROUP,
};
pub use tree_input::{
    check_command_json, check_edge_ref, check_new_branch, check_new_node, TreeFieldError,
};
pub use types::*;
pub use view::{
    Coverage, PropertyDetail, PropertyPage, PropertyRow, TrialDetail, TrialPage, TrialRow,
};
pub use workers_view::{
    QueueSummary, WorkerJob, WorkerState, WorkerView, WorkersOverview, MAX_CURRENT_JOBS_SHOWN,
};

use hairspring_core::bundle::Bundle;
pub use hairspring_engine::backend::ReplayOptions;
use hairspring_engine::branch::BranchRequest;
use hairspring_engine::config::{Budget, TargetKind};
use hairspring_engine::engine::Engine;
use hairspring_engine::fault_config::NO_FAULTS_TO_LEAVE_OUT;
use hairspring_engine::mode::RunMode;
use hairspring_engine::report::{FailureReport, ReplayOutcome, RunOutcome, RunStatus, Step};
use hairspring_store::{
    now_ms, random_seed, EventRecord, FailureRecord, NewEvent, NewRun, RunRecord, RunState, Store,
    WorkerRecord, FAILING_TRIAL_DROPPED,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Largest bundle text accepted from a caller.
pub const MAX_BUNDLE_BYTES: usize = 1024 * 1024;
/// Most bytes of bundles one run's failures may total in a result. A result travels in one request, whose body is limited
/// to 2 MiB, so a sweep with several failure rows cannot be allowed one full-size bundle each.
pub const MAX_RUN_BUNDLE_BYTES: usize = MAX_BUNDLE_BYTES * 3 / 2;
/// Longest reproduction path a caller may ask the server to replay.
pub const MAX_REPLAY_STEPS: usize = 20_000;
const MAX_TARGET_LEN: usize = 64;
const MAX_LIST: u32 = 500;
const MAX_EVENTS: u32 = 1000;
const JOB_KIND_RUN: &str = "run";
const STALE_WORKER_AGE_MS: i64 = 24 * 60 * 60 * 1000;

pub type Result<T> = std::result::Result<T, ServiceError>;

/// Tunables with safe defaults.
#[derive(Debug, Clone)]
pub struct ServiceConfig {
    /// How long a worker may hold a job without a heartbeat.
    pub lease_secs: u64,
    /// Runs waiting for a worker; further submissions are refused.
    pub max_queued: u64,
    pub max_workers: u64,
    /// Minimum spacing of stored progress events per run.
    pub progress_event_interval: Duration,
    /// How many bytes of kept trial detail and output one run may hold.
    pub kept_bytes_per_run: u64,
    /// How many bytes of trial digests one run may hold. A trial whose digest would pass it is stored with a marked,
    /// empty stand-in and the run finishes marked incomplete; the worker's batch is not refused. The default is a
    /// proposal ([`hairspring_store::MAX_DIGEST_BYTES_PER_RUN`]), not a measured figure.
    pub digest_bytes_per_run: u64,
    /// How much one request that searches kept output may read, and for how long.
    pub output_search: OutputLimits,
}

impl Default for ServiceConfig {
    fn default() -> Self {
        ServiceConfig {
            lease_secs: 120,
            max_queued: 1000,
            max_workers: 1000,
            progress_event_interval: Duration::from_millis(500),
            kept_bytes_per_run: hairspring_store::MAX_KEPT_BYTES_PER_RUN,
            digest_bytes_per_run: hairspring_store::MAX_DIGEST_BYTES_PER_RUN,
            output_search: OutputLimits::default(),
        }
    }
}

/// What is told that a run ended, with the run's id and the state it ended in (see [`Service::with_run_ended`]).
pub type RunEnded = dyn Fn(&str, RunState) + Send + Sync;

#[derive(Clone)]
pub struct Service {
    store: Arc<dyn Store>,
    cfg: Arc<ServiceConfig>,
    progress_seen: Arc<Mutex<HashMap<String, jobs::ProgressSeen>>>,
    attempt_starts: Arc<Mutex<lease::AttemptStarts>>,
    coverage_cache: Arc<coverage_cache::CoverageCache>,
    run_facts: Arc<run_facts::RunFactsCache>,
    turns: Arc<turns::Turns>,
    run_ended: Option<Arc<RunEnded>>,
}

/// 256 random bits from the operating system, as hex.
fn new_secret() -> Result<String> {
    use std::io::Read;
    let mut bytes = [0u8; 32];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .map_err(|e| ServiceError::Internal(format!("cannot read random bytes: {e}")))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// The notes a run finished with, from its `finished` event. A run without any, or one stored before they were kept,
/// has none; text that is not as expected is left out, never trusted.
fn warnings_in(finished: &serde_json::Value) -> Vec<String> {
    let listed = finished.get("warnings").and_then(|w| w.as_array());
    listed
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
        .take(sanitize::MAX_WARNINGS)
        .map(sanitize::public_text)
        .collect()
}

fn summary(f: &FailureRecord) -> FailureSummary {
    FailureSummary {
        id: f.id.clone(),
        run_id: f.run_id.clone(),
        target: f.target.clone(),
        message: f.message.clone(),
        original_len: f.original_len,
        shrunk_len: f.shrunk_len,
        bundle_hash: f.bundle_hash.clone(),
        created_at: f.created_at,
        seed: None,
        finding: None,
        branch: None,
    }
}

/// The kinds of fault that a target's runs draw from.
fn fault_kinds(kind: &TargetKind) -> Vec<String> {
    let kinds = kind.faults().into_iter().flat_map(|f| &f.settings().kinds);
    kinds.map(|k| k.as_str().to_string()).collect()
}

/// What sets a new run apart from an ordinary one of its target.
enum Apart {
    No,
    WithoutFaults,
    /// Its seeds start from a point of an earlier run's trial.
    FromAPoint(BranchRequest),
}

impl Service {
    pub fn new(store: Arc<dyn Store>) -> Service {
        Service {
            store,
            cfg: Arc::new(ServiceConfig::default()),
            progress_seen: Arc::new(Mutex::new(HashMap::new())),
            attempt_starts: Arc::default(),
            coverage_cache: Arc::default(),
            run_facts: Arc::new(run_facts::new_cache()),
            turns: Arc::default(),
            run_ended: None,
        }
    }

    /// Calls `tell` once for each run that this service, or a clone of it, ends: after it is stored, and on the thread that
    /// ended it, so `tell` must not wait for anything. A run that another process ends on the same store is not told.
    pub fn with_run_ended(self, tell: Arc<RunEnded>) -> Service {
        Service {
            run_ended: Some(tell),
            ..self
        }
    }

    pub(crate) fn tell_run_ended(&self, run_id: &str, state: RunState) {
        if let Some(tell) = &self.run_ended {
            tell(run_id, state);
        }
    }

    pub fn with_config(self, cfg: ServiceConfig) -> Service {
        Service {
            cfg: Arc::new(cfg),
            ..self
        }
    }

    pub fn store(&self) -> &Arc<dyn Store> {
        &self.store
    }

    /// Lease-owner identity for in-process execution; unique per OS process.
    pub fn local_worker_id() -> String {
        format!("local-{}", std::process::id())
    }

    pub fn list_targets(&self, engine: &Engine) -> Vec<TargetInfo> {
        engine
            .config()
            .targets
            .values()
            .map(|t| (t, engine.backend_info(t)))
            .map(|(t, info)| TargetInfo {
                name: t.name.clone(),
                kind: t.kind.name().to_string(),
                description: t.description.clone(),
                // What its runs are held to here, which a longer limit in the file does not change.
                budget: t.budget.clamp_to(engine.wall_cap_secs()),
                backend: t.kind.backend_id().to_string(),
                confirm_wall_secs: info
                    .as_ref()
                    .and_then(|info| info.limits.default_confirm_seconds),
                capabilities: info.map(|info| info.capabilities),
                dhyve: DhyveSettings::of(&t.kind),
                branch_points: t.kind.branch_points(),
                // A command runs in a machine that is saved at such a moment.
                commands: t.kind.branch_points(),
                services: engine.target_services(t),
                faults: fault_kinds(&t.kind),
            })
            .collect()
    }

    /// Starts a run that stops at its first confirmed failure.
    pub fn start_run(&self, engine: &Engine, req: &StartRun) -> Result<RunRecord> {
        self.start_run_with_mode(engine, req, RunMode::Search)
    }

    /// Starts a run in `mode`: a sweep runs its whole trial budget past every failure and stores every trial.
    pub fn start_run_with_mode(
        &self,
        engine: &Engine,
        req: &StartRun,
        mode: RunMode,
    ) -> Result<RunRecord> {
        self.start_run_in(engine, req, mode, false)
    }

    /// [`Service::start_run_with_mode`], recording whether the caller named the seed range or trial count, as the
    /// command line, the HTTP API and MCP do: a sweep over a named range that ends before its last seed with no failure
    /// is then stored as inconclusive instead of passed. It changes nothing for a search.
    pub fn start_run_in(
        &self,
        engine: &Engine,
        req: &StartRun,
        mode: RunMode,
        range_named: bool,
    ) -> Result<RunRecord> {
        self.queue_run(engine, req, mode, range_named, Apart::No, |_| Ok(()))
    }

    /// Starts a run of one seed that leaves the target's faults out and has all else as a run with them, the saved machine too:
    /// to see whether what the seed showed needs a fault. It is a search of one trial, so it has no rate of its own, and the trial
    /// counts in none. Refused for a target without faults.
    pub fn start_without_faults(
        &self,
        engine: &Engine,
        target: &str,
        seed: u64,
        budget: Option<Budget>,
    ) -> Result<RunRecord> {
        let spec = engine.config().targets.get(target);
        if spec.is_some_and(|s| s.kind.faults().is_none()) {
            return Err(ServiceError::InvalidRequest(
                NO_FAULTS_TO_LEAVE_OUT.to_string(),
            ));
        }
        let budget = budget.or(spec.map(|s| s.budget)).unwrap_or_default();
        let req = StartRun {
            target: target.to_string(),
            seed: Some(seed),
            budget: Some(Budget {
                max_trials: 1,
                ..budget
            }),
        };
        self.queue_run(
            engine,
            &req,
            RunMode::Search,
            false,
            Apart::WithoutFaults,
            |_| Ok(()),
        )
    }

    /// Creates the run and queues its job. `link` is called between the two; when it fails the run ends as an error, and
    /// no worker ever sees it.
    fn queue_run(
        &self,
        engine: &Engine,
        req: &StartRun,
        mode: RunMode,
        range_named: bool,
        apart: Apart,
        link: impl FnOnce(&RunRecord) -> Result<()>,
    ) -> Result<RunRecord> {
        if req.target.is_empty() || req.target.len() > MAX_TARGET_LEN {
            return Err(ServiceError::InvalidRequest(
                "target must be 1-64 characters".to_string(),
            ));
        }
        let spec = engine.config().targets.get(&req.target).ok_or_else(|| {
            ServiceError::InvalidRequest(format!("unknown target `{}`", req.target))
        })?;
        let queued = self.store.queued_job_count()?;
        if queued >= self.cfg.max_queued {
            return Err(ServiceError::InvalidRequest(format!(
                "the queue is full ({queued} runs waiting); try again later"
            )));
        }
        let payload = JobPayload {
            target: req.target.clone(),
            seed: req.seed.unwrap_or_else(random_seed),
            // The budget the run is held to is recorded in full, so it does not depend on the target's default later.
            budget: Some(
                req.budget
                    .unwrap_or(spec.budget)
                    .clamp_to(engine.wall_cap_secs()),
            ),
            mode,
            range_named,
            faults: spec.kind.faults().cloned(),
            without_faults: matches!(apart, Apart::WithoutFaults),
            branch: match apart {
                Apart::FromAPoint(branch) => Some(branch),
                Apart::No | Apart::WithoutFaults => None,
            },
        };
        let json = serde_json::to_string(&payload)
            .map_err(|e| ServiceError::InvalidRequest(e.to_string()))?;
        let now = now_ms();
        let run = self.store.create_run(
            &NewRun {
                target: req.target.clone(),
                backend: spec.kind.backend_id().to_string(),
                seed: payload.seed,
                config_json: json.clone(),
            },
            now,
        )?;
        if let Err(e) = link(&run) {
            self.finalise_run_as_error(&run.id, &sanitize::public_text(&e.to_string()))?;
            return Err(e);
        }
        self.store.enqueue_job(&run.id, JOB_KIND_RUN, &json, now)?;
        Ok(run)
    }

    pub fn get_run(&self, id: &str) -> Result<Option<RunDetail>> {
        let Some(run) = self.stored_run(id)? else {
            return Ok(None);
        };
        let failures = self
            .store
            .list_failures(id)?
            .iter()
            .map(|f| {
                Ok(FailureSummary {
                    seed: self.seed_of_failure(f)?,
                    finding: Some(self.finding_summary(&f.id)?),
                    ..summary(f)
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let properties = self.property_summary(&run)?;
        // Counted when the run is over: a run still going has a changing count, and a read must not scan its rows each
        // time the page polls.
        let sweep = match run.state.is_terminal() {
            true => self.sweep_summary(&run)?,
            false => None,
        };
        let sweep_partial = sweep.is_some()
            && !matches!(
                run.state,
                RunState::Passed | RunState::Inconclusive | RunState::Failed
            );
        let warnings = warnings_in(&self.finished_event(id)?);
        Ok(Some(RunDetail {
            run,
            failures,
            properties,
            sweep,
            sweep_partial,
            warnings,
        }))
    }

    pub fn list_runs(&self, limit: u32) -> Result<Vec<RunRecord>> {
        Ok(self.store.list_runs(limit.clamp(1, MAX_LIST))?)
    }

    pub fn recent_failures(&self, limit: u32) -> Result<Vec<FailureSummary>> {
        Ok(self
            .store
            .list_recent_failures(limit.clamp(1, MAX_LIST))?
            .iter()
            .map(summary)
            .collect())
    }

    pub fn get_failure(&self, id: &str) -> Result<Option<FailureDetail>> {
        let Some(record) = self.store.get_failure(id)? else {
            return Ok(None);
        };
        let steps: Vec<Step> = serde_json::from_str(&record.steps_json)
            .map_err(|e| ServiceError::Internal(format!("corrupt steps: {e}")))?;
        let bundle = self.get_bundle(&record.bundle_hash)?.ok_or_else(|| {
            ServiceError::Internal(format!("bundle blob {} is missing", record.bundle_hash))
        })?;
        let seed = Bundle::decode(&bundle)
            .ok()
            .map(|b| confirm_claims::seed_of(&b).to_string());
        Ok(Some(FailureDetail {
            record: summary(&record),
            seed,
            steps,
            bundle,
        }))
    }

    pub fn get_bundle(&self, hash: &str) -> Result<Option<String>> {
        Ok(self
            .store
            .get_blob(hash)?
            .map(|b| String::from_utf8_lossy(&b).into_owned()))
    }

    /// A stored failure as the report a worker sent, or `None` when it cannot be read.
    fn failure_report(&self, failure_id: &str, backend: &str) -> Result<Option<FailureReport>> {
        Ok(self.get_failure(failure_id)?.map(|d| FailureReport {
            target: d.record.target,
            backend: backend.to_owned(),
            message: d.record.message,
            original_len: d.record.original_len,
            shrunk_len: d.record.shrunk_len,
            steps: d.steps,
            bundle: d.bundle,
        }))
    }

    /// Rebuilds a [`RunOutcome`] from stored data so stored runs can be rendered like fresh ones.
    pub fn outcome(&self, run_id: &str) -> Result<Option<RunOutcome>> {
        let Some(detail) = self.get_run(run_id)? else {
            return Ok(None);
        };
        let sweep = detail.sweep.clone();
        let run = detail.run;
        // A sweep with no summary because it was stopped short without a limit states counts only, never a rate.
        let rate_withheld =
            sweep.is_none() && run.ingest_incomplete && sweep::mode_of(&run.config_json).is_sweep();
        // A sweep's trial and inconclusive counts are those of the rows the server holds, not the worker's own figures.
        let counted = match run.state.is_terminal() {
            true => self.sweep_counts(&run)?,
            false => None,
        };
        let (trials, inconclusive) = counted
            .as_ref()
            .map_or((run.trials, run.inconclusive), |c| {
                (c.trials, c.not_rated())
            });
        let status = match run.state {
            RunState::Passed => RunStatus::Passed,
            RunState::Inconclusive => RunStatus::Inconclusive,
            RunState::Failed => RunStatus::Failed,
            _ => RunStatus::Error,
        };
        // The first failure row is the run's failure; a sweep's later first-failing seeds follow it.
        let mut reports = Vec::new();
        for f in &detail.failures {
            reports.extend(self.failure_report(&f.id, &run.backend)?);
        }
        let mut reports = reports.into_iter();
        let failure = reports.next();
        let more_failures: Vec<FailureReport> = reports.collect();
        let elapsed_ms = match (run.started_at, run.finished_at) {
            (Some(s), Some(f)) if f >= s => (f - s) as u64,
            _ => 0,
        };
        let error = run.error.clone().or_else(|| {
            (status == RunStatus::Error)
                .then(|| format!("run ended in state `{}`", run.state.as_str()))
        });
        let properties = self.property_stats(run_id)?;
        let property_run = run
            .property_summary_json
            .as_deref()
            .and_then(|j| serde_json::from_str(j).ok());
        // A search that gave no answer for some trial says how many, from the rows it stored (it has none when its worker
        // sent none, and its text then says so without counts).
        let no_answer = match (run.state, sweep::mode_of(&run.config_json).is_sweep()) {
            (RunState::Inconclusive, false) => self
                .counts_from_rows(&run)?
                .and_then(|s| hairspring_engine::no_answer::NoAnswer::from_summary(&s)),
            _ => None,
        };
        // Fewer rows held than the worker reported: say so, and do not read the shortfall as the budget running out. A
        // sweep's figures are those of the rows; a search's are the worker's own, so its rows are counted here.
        let is_sweep = sweep::mode_of(&run.config_json).is_sweep();
        let rows_held = match run.ingest_incomplete && run.state.is_terminal() {
            true => {
                let held = match (&counted, is_sweep) {
                    (Some(c), _) => c.trials,
                    (None, true) => 0,
                    (None, false) => self.counts_from_rows(&run)?.map_or(0, |c| c.trials),
                };
                (run.trials > held).then_some(hairspring_engine::report::RowsHeld {
                    held,
                    reported: run.trials,
                })
            }
            false => None,
        };
        let cuts = self.cut_rows(&run, inconclusive)?;
        let finished = self.finished_event(run_id)?;
        let coverage = match rows_held {
            Some(_) => None,
            None => completion::seed_coverage(&run, trials, cuts),
        };
        Ok(Some(
            RunOutcome {
                status,
                steps_executed: run.steps,
                trials,
                inconclusive,
                distinct_schedules: run.distinct_schedules,
                work: run.work,
                elapsed_ms,
                failure,
                more_failures,
                error,
                stopped_at_first_failure: run.stopped_at_first_failure,
                properties,
                property_run,
                trial_log: Vec::new(),
                trials_reported: None,
                sweep,
                rate_withheld,
                coverage,
                no_answer,
                rows_held,
                warnings: warnings_in(&finished),
                saved_point: points::saved_point_in(&finished),
            }
            // The state stored now says this itself. It is worked out again for runs stored as passed before it did.
            .named_if(sweep::range_named_of(&run.config_json)),
        ))
    }

    /// Whether a failing trial of an earlier attempt was removed when a later one started the run's trials over.
    pub(crate) fn dropped_a_failing_trial(&self, run_id: &str) -> Result<bool> {
        let mut after = 0;
        loop {
            let events = self.store.list_events(run_id, after, MAX_EVENTS)?;
            let Some(last) = events.last() else {
                return Ok(false);
            };
            after = last.id;
            if events.iter().any(|e| e.kind == FAILING_TRIAL_DROPPED) {
                return Ok(true);
            }
        }
    }

    pub fn events(&self, run_id: &str, after_id: i64, limit: u32) -> Result<Vec<EventRecord>> {
        Ok(self
            .store
            .list_events(run_id, after_id, limit.clamp(1, MAX_EVENTS))?)
    }

    pub fn cancel_run(&self, id: &str) -> Result<bool> {
        let now = now_ms();
        let event = NewEvent {
            kind: "cancelled",
            payload_json: "{}",
        };
        let cancelled = self.store.cancel_run_with_event(id, &event, now)?;
        if cancelled {
            self.tell_run_ended(id, RunState::Cancelled);
        }
        Ok(cancelled)
    }

    /// Checks the name and that there is room for another worker; returns the time to register at.
    fn admit_worker(&self, name: &str) -> Result<i64> {
        if name.is_empty() || name.len() > MAX_TARGET_LEN {
            return Err(ServiceError::InvalidRequest(
                "worker name must be 1-64 characters".to_string(),
            ));
        }
        if name
            .chars()
            .any(hairspring_core::environment::is_unsafe_display_char)
        {
            return Err(ServiceError::InvalidRequest(
                "worker name must not contain control or invisible formatting characters"
                    .to_string(),
            ));
        }
        let now = now_ms();
        if self.store.worker_count()? >= self.cfg.max_workers {
            self.store.prune_workers(now - STALE_WORKER_AGE_MS)?;
            if self.store.worker_count()? >= self.cfg.max_workers {
                return Err(ServiceError::InvalidRequest(
                    "worker limit reached".to_string(),
                ));
            }
        }
        Ok(now)
    }

    /// Registers a worker without a secret. It cannot reach the worker endpoints over HTTP; use
    /// [`Service::register_remote_worker`] for a worker that does.
    pub fn register_worker(&self, name: &str, caps_json: &str) -> Result<WorkerRecord> {
        let now = self.admit_worker(name)?;
        Ok(self.store.register_worker(name, caps_json, now)?)
    }

    /// Registers a remote worker and issues it a secret. The secret is returned once and only its hash is stored;
    /// the worker must present it to send trial records, so that trust attaches to the worker and not to a worker id
    /// that other callers can read.
    pub fn register_remote_worker(
        &self,
        name: &str,
        caps_json: &str,
    ) -> Result<(WorkerRecord, String)> {
        let secret = new_secret()?;
        let now = self.admit_worker(name)?;
        let hash = hairspring_store::sha256_hex(secret.as_bytes());
        let worker = self
            .store
            .register_worker_with_secret(name, caps_json, &hash, now)?;
        Ok((worker, secret))
    }

    /// Registers one of this process's own workers, which is trusted from the start. A remote worker never is: its
    /// trust is set by an administrator with [`Service::set_worker_trust`].
    pub fn register_local_worker(&self, name: &str, caps_json: &str) -> Result<WorkerRecord> {
        let worker = self.register_worker(name, caps_json)?;
        self.store.set_worker_trusted(&worker.id, true)?;
        Ok(WorkerRecord {
            trusted: true,
            ..worker
        })
    }

    /// Sets whether a worker's data may back a claim.
    pub fn set_worker_trust(&self, worker_id: &str, trusted: bool) -> Result<()> {
        match self.store.set_worker_trusted(worker_id, trusted) {
            Err(hairspring_store::StoreError::NotFound(_)) => {
                Err(ServiceError::NotFound(format!("worker {worker_id}")))
            }
            other => Ok(other?),
        }
    }

    pub fn list_workers(&self) -> Result<Vec<WorkerRecord>> {
        Ok(self.store.list_workers()?)
    }

    pub fn touch_worker(&self, id: &str) -> Result<()> {
        Ok(self.store.touch_worker(id, now_ms())?)
    }

    /// Replays with the strict defaults: a changed loader is refused as an `EnvironmentMismatch`.
    pub fn replay_bundle(&self, engine: &Engine, text: &str) -> Result<ReplayOutcome> {
        self.replay_bundle_with(engine, text, ReplayOptions::default())
    }

    pub fn replay_bundle_with(
        &self,
        engine: &Engine,
        text: &str,
        options: ReplayOptions,
    ) -> Result<ReplayOutcome> {
        if text.len() > MAX_BUNDLE_BYTES {
            return Err(ServiceError::InvalidRequest(format!(
                "bundle exceeds {MAX_BUNDLE_BYTES} bytes"
            )));
        }
        let bundle =
            Bundle::decode(text).map_err(|e| ServiceError::InvalidRequest(e.to_string()))?;
        if bundle.path.len() > MAX_REPLAY_STEPS {
            return Err(ServiceError::InvalidRequest(format!(
                "bundle has {} steps; the replay limit is {MAX_REPLAY_STEPS} steps",
                bundle.path.len()
            )));
        }
        Ok(sanitize::replay_steps(
            engine.replay_with(&bundle, options)?,
        ))
    }
}
