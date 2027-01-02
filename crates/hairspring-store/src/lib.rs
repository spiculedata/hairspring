//! Hairspring persistence layer.
//!
//! One [`Store`] trait, implemented for SQLite (default, zero config) and
//! Postgres (added in a later phase). All time values are milliseconds since the
//! Unix epoch and are passed in explicitly so behaviour is testable.
#[macro_use]
mod types;
mod checks;
mod digest_allowance;
mod downgrade;
mod experiments;
#[macro_use]
mod lineage;
mod lineage_fields;
mod listing;
#[cfg(feature = "postgres")]
mod pg;
#[cfg(feature = "postgres")]
mod pg_checks;
#[cfg(feature = "postgres")]
mod pg_downgrade;
#[cfg(feature = "postgres")]
mod pg_experiments;
#[cfg(feature = "postgres")]
mod pg_explorer;
#[cfg(feature = "postgres")]
mod pg_failures;
#[cfg(feature = "postgres")]
mod pg_lineage;
#[cfg(feature = "postgres")]
mod pg_listing;
#[cfg(feature = "postgres")]
mod pg_output_rows;
#[cfg(feature = "postgres")]
mod pg_problems;
#[cfg(feature = "postgres")]
mod pg_retention;
#[cfg(feature = "postgres")]
mod pg_run_end;
#[cfg(feature = "postgres")]
mod pg_run_inputs;
#[cfg(feature = "postgres")]
mod pg_run_ways;
#[cfg(feature = "postgres")]
mod pg_schema;
#[cfg(feature = "postgres")]
mod pg_search;
#[cfg(feature = "postgres")]
mod pg_tree_query;
#[cfg(feature = "postgres")]
mod pg_trials;
mod problems;
mod reporters;
mod retention;
mod run_inputs;
mod run_mode;
mod run_ways;
mod search;
mod sqlite;
mod sqlite_checks;
mod sqlite_downgrade;
mod sqlite_experiments;
mod sqlite_explorer;
mod sqlite_failures;
mod sqlite_index_check;
mod sqlite_jobs;
mod sqlite_lineage;
mod sqlite_listing;
mod sqlite_output_rows;
mod sqlite_problems;
mod sqlite_process;
mod sqlite_read_pool;
mod sqlite_retention;
mod sqlite_run_end;
mod sqlite_run_inputs;
mod sqlite_run_ways;
mod sqlite_schema;
mod sqlite_search;
mod sqlite_tree_query;
mod sqlite_trials;
mod sqlite_tx;
mod sqlite_wal_limit;
mod trials;

pub use checks::*;
pub use digest_allowance::*;
pub use downgrade::*;
pub use experiments::{ExperimentRecord, NewExperiment};
pub use lineage::*;
pub use lineage_fields::{is_bounded_json, is_sha256_hex, nesting_depth};
pub use listing::{FailureFilter, RunFilter, FAILURE_PROPERTY_RUNS};
#[cfg(feature = "postgres")]
pub use pg::PgStore;
#[cfg(feature = "postgres")]
pub use pg_downgrade::downgrade_postgres;
pub use problems::{ProblemCount, ProblemRow, ProblemRun, RunProblem};
pub use retention::{KeptReason, RetentionCandidate, RetentionLock, RetentionReport};
pub use run_inputs::{
    NewRunInputs, RunInputsOutcome, RunInputsRecord, RunInputsRejection, MAX_RUN_INPUTS_JSON_BYTES,
    MAX_RUN_INPUT_FIELDS, MAX_RUN_INPUT_NAME_BYTES,
};
pub use run_ways::{EarlierCount, EarlierRun, KeptRunWays, NewRunWays, RunPlace, MAX_TRIES};
pub use search::{
    FailureHit, PropertyHit, RunHit, ScheduleHit, SearchHits, SearchQuery, SeedHit,
    SEARCH_PROPERTY_RUNS, SEARCH_RECENT_RUNS,
};
pub use sqlite::{SqliteStore, BUSY_TIMEOUT, DEFAULT_READ_CONNECTIONS};
pub use sqlite_downgrade::downgrade_sqlite;
pub use sqlite_process::disable_sqlite_memory_statistics;
pub use sqlite_wal_limit::{
    WalCheckpoint, JOURNAL_SIZE_LIMIT, WAL_CHECKPOINT_RETRY, WAL_CHECKPOINT_THRESHOLD,
    WAL_DRAIN_WAIT,
};
pub use trials::*;
pub use types::*;

use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Jobs are retried until this many attempts have been made.
pub const MAX_JOB_ATTEMPTS: u32 = 3;

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Collision-resistant (not secret) identifier with a readable prefix.
pub fn new_id(prefix: &str) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut h = Sha256::new();
    h.update(nanos.to_le_bytes());
    h.update(COUNTER.fetch_add(1, Ordering::Relaxed).to_le_bytes());
    h.update(std::process::id().to_le_bytes());
    let digest = h.finalize();
    format!("{prefix}_{}", hex(&digest[..8]))
}

/// Seeds are limited to 53 bits so JSON consumers that parse numbers as doubles (browsers, LLM tool
/// clients) see exactly the value we stored.
const JS_SAFE_MASK: u64 = (1 << 53) - 1;

/// Unpredictable-enough seed for runs that do not specify one (not for secrets).
pub fn random_seed() -> u64 {
    let id = new_id("seed");
    let raw = u64::from_str_radix(id.trim_start_matches("seed_"), 16).unwrap_or(0x5eed);
    raw & JS_SAFE_MASK
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub trait Store: Send + Sync {
    // runs
    fn create_run(&self, new: &NewRun, now: i64) -> Result<RunRecord>;
    fn get_run(&self, id: &str) -> Result<Option<RunRecord>>;
    fn list_runs(&self, limit: u32) -> Result<Vec<RunRecord>>;
    /// Runs matching `filter`, newest first (stored time, then the order they were created), from row `offset`. Both
    /// backends give the same rows in the same order.
    fn list_runs_page(&self, filter: &RunFilter, offset: u64, limit: u32)
        -> Result<Vec<RunRecord>>;
    fn mark_running(&self, id: &str, now: i64) -> Result<()>;
    /// How far a queued or running run has got. A run that has ended keeps the counts it ended with: a late report, as
    /// from a worker whose run was given to another, changes nothing.
    fn update_progress(&self, id: &str, steps: u64, trials: u64) -> Result<()>;
    /// Moves a queued or running run to a final state. Returns false (changing nothing) if it was already final.
    fn finish_run(
        &self,
        id: &str,
        state: RunState,
        steps: u64,
        trials: u64,
        error: Option<&str>,
        now: i64,
    ) -> Result<bool>;
    /// Cancels a queued or running run. Returns false if it was already terminal. This writes no event: callers that
    /// report the cancellation to readers of the run's event log must use [`Store::cancel_run_with_event`], so the
    /// state and the `cancelled` event become visible together.
    fn cancel_run(&self, id: &str, now: i64) -> Result<bool>;
    /// [`Store::cancel_run`] and the run's `event`, committed together: a reader that sees the run cancelled also sees
    /// the event. The event is written only when the run was cancelled. Returns false for an unknown or final run.
    fn cancel_run_with_event(&self, id: &str, event: &NewEvent<'_>, now: i64) -> Result<bool>;
    /// Moves a queued or running run to the error state with `reason`, and appends `event`, in one transaction. The
    /// event is written only when the run was moved. Returns false (changing nothing) if it was already final, and
    /// `NotFound` for an unknown run.
    fn finish_run_as_error(
        &self,
        id: &str,
        reason: &str,
        event: &NewEvent<'_>,
        now: i64,
    ) -> Result<bool>;

    // failures and blobs
    fn add_failure(&self, new: &NewFailure, now: i64) -> Result<FailureRecord>;
    /// Stores a failure of a run that is still going on, for the worker that holds its job. The run it is stored under is the
    /// job's, whatever `new.run_id` says. Handing the same one over again changes nothing, and [`Store::finish_job`] does not
    /// store it a second time.
    fn keep_failure(
        &self,
        job_id: &str,
        worker_id: &str,
        new: &NewFailure,
        now: i64,
    ) -> Result<KeepOutcome>;
    fn get_failure(&self, id: &str) -> Result<Option<FailureRecord>>;
    fn list_failures(&self, run_id: &str) -> Result<Vec<FailureRecord>>;
    fn list_recent_failures(&self, limit: u32) -> Result<Vec<FailureRecord>>;
    /// Failures matching `filter`, newest first (stored time, then the order they were stored), from row `offset`.
    fn list_failures_page(
        &self,
        filter: &FailureFilter,
        offset: u64,
        limit: u32,
    ) -> Result<Vec<FailureRecord>>;
    /// Ids, seeds and schedule fingerprints that match `q`, by exact value or id prefix, newest first and at most
    /// `q.limit` per group. It reads the recent window of runs and a primary key, never a table end to end; see
    /// [`SearchQuery`]. Both backends give the same hits in the same order.
    fn search(&self, q: &SearchQuery) -> Result<SearchHits>;
    fn put_blob(&self, data: &[u8]) -> Result<String>;
    fn get_blob(&self, hash: &str) -> Result<Option<Vec<u8>>>;

    // the stored results of confirming a failure (schema version 5)
    /// Stores one confirmation's checks all together or not at all. The same confirmation again (same id, same
    /// content) is a `Duplicate` and changes nothing; one that differs under the same id is refused. An unknown failure
    /// is `NotFound`; more checks than [`MAX_CHECKS_PER_CONFIRMATION`], or than [`MAX_CHECKS_PER_FAILURE`] held for the
    /// failure, or a column over [`MAX_CHECK_TEXT_BYTES`], is `LimitExceeded`. The store keeps what it is given: the
    /// service checks what a runner reports before calling this.
    fn add_confirmation(&self, new: &NewConfirmation, now: i64) -> Result<ConfirmationOutcome> {
        self.add_confirmation_keeping(new, &[], now)
    }
    /// [`Store::add_confirmation`], where the confirmations named in `keep` are dropped only after every other one when
    /// room must be made: the ones that a finding rests on, which the store cannot tell.
    fn add_confirmation_keeping(
        &self,
        new: &NewConfirmation,
        keep: &[String],
        now: i64,
    ) -> Result<ConfirmationOutcome>;
    /// The checks held for a failure, oldest confirmation first and in each confirmation's order.
    fn list_failure_checks(&self, failure_id: &str) -> Result<Vec<CheckRecord>>;
    /// The checks of every failure in `failure_ids` at once, one query per [`CHECK_READ_BATCH`] ids. Each distinct id
    /// asked about has an entry (empty when it has no checks or is unknown), and an entry holds exactly the rows
    /// [`Store::list_failure_checks`] gives for that id, in the same order.
    fn list_checks_of_failures(
        &self,
        failure_ids: &[&str],
    ) -> Result<BTreeMap<String, Vec<CheckRecord>>>;

    /// What each of these runs was asked for (`config_json`), one query for each [`CHECK_READ_BATCH`] runs. A run that is not
    /// there has no entry.
    fn configs_of_runs(&self, run_ids: &[&str]) -> Result<BTreeMap<String, String>>;

    // job queue
    fn enqueue_job(&self, run_id: &str, kind: &str, payload_json: &str, now: i64) -> Result<Job>;
    fn get_job(&self, id: &str) -> Result<Option<Job>>;
    /// Leases the oldest runnable job (queued, or running with an expired lease).
    fn lease_job(&self, worker_id: &str, lease_secs: u64, now: i64) -> Result<Option<Job>>;
    /// Like [`Store::lease_job`], but only a job of the run `run_id` is considered: a foreground command uses it so it
    /// never takes the jobs of other runs, which are left to workers.
    fn lease_run_job(
        &self,
        run_id: &str,
        worker_id: &str,
        lease_secs: u64,
        now: i64,
    ) -> Result<Option<Job>>;
    fn heartbeat_job(&self, id: &str, worker_id: &str, lease_secs: u64, now: i64) -> Result<bool>;
    fn complete_job(&self, id: &str, worker_id: &str) -> Result<bool>;
    /// Fails running jobs whose lease expired after their last permitted attempt, and reports them
    /// (exactly once) so their runs can be finalised.
    fn fail_expired_jobs(&self, now: i64) -> Result<Vec<ExpiredJob>>;
    /// Atomically records a worker's result: failure row, run state and `finished` event, and closes the job.
    fn finish_job(
        &self,
        id: &str,
        worker_id: &str,
        result: &JobResult,
        now: i64,
    ) -> Result<FinishOutcome>;
    fn queued_job_count(&self) -> Result<u64>;
    /// Jobs a worker holds a live lease on at `now` (running, owner set, lease not yet ended), oldest job first,
    /// at most `limit`. A running job whose lease has ended is not listed: another worker may take it.
    fn leased_jobs(&self, now: i64, limit: u32) -> Result<Vec<LiveLease>>;
    /// How many jobs [`Store::leased_jobs`] would list without a limit.
    fn leased_job_count(&self, now: i64) -> Result<u64>;
    /// Records a failure; requeues the job until [`MAX_JOB_ATTEMPTS`] is reached.
    fn fail_job(&self, id: &str, worker_id: &str, error: &str, now: i64) -> Result<bool>;

    // events
    fn add_event(&self, run_id: &str, kind: &str, payload_json: &str, now: i64) -> Result<i64>;
    fn list_events(&self, run_id: &str, after_id: i64, limit: u32) -> Result<Vec<EventRecord>>;
    /// The payload of the run's last event of `kind`.
    fn last_event_payload(&self, run_id: &str, kind: &str) -> Result<Option<String>>;

    // trials, the run catalog and per-property statistics (schema version 2)
    /// Stores one batch of catalog changes and trial rows for the job's run, all or nothing. Idempotent on `seq`: a
    /// row already stored with identical content is counted as a duplicate; one that differs rejects the batch.
    /// `worker_trusted` is recorded on every row as a snapshot.
    ///
    /// The digest allowance (`batch.digest_bytes_cap`) is checked under the run's lock. A trial whose digest would pass
    /// it is stored as its `on_digest_cap` stand-in. The store **trusts that stand-in** (it checks only that it is the
    /// same sequence number and seed and passes the field limits, not what the digest means), so only code that has
    /// validated the original may build it. With none offered the answer is `NeedsStandIn` and nothing is written. A
    /// re-sent trial is compared with the row as it was stored: equal to the trial, or to its offered stand-in.
    fn ingest_trials(
        &self,
        job_id: &str,
        worker_id: &str,
        worker_trusted: bool,
        batch: &TrialBatch,
        now: i64,
    ) -> Result<IngestOutcome>;
    fn count_trials(&self, run_id: &str) -> Result<u64>;
    /// How many of the run's trials have this verdict.
    fn count_trials_with(&self, run_id: &str, verdict: TrialVerdict) -> Result<u64>;
    /// The numbers of the run's trials whose reason starts with exactly `start`, lowest first.
    fn trials_with_reason_start(&self, run_id: &str, start: &str) -> Result<Vec<u64>>;
    fn get_trial(&self, run_id: &str, seq: u64) -> Result<Option<TrialRecord>>;
    /// Trial rows in sequence order, after `after_seq` when given.
    fn list_trials(
        &self,
        run_id: &str,
        after_seq: Option<u64>,
        limit: u32,
    ) -> Result<Vec<TrialRecord>>;
    /// Only what the run fold needs, in sequence order, after `after_seq` when given.
    fn list_trial_digests(
        &self,
        run_id: &str,
        after_seq: Option<u64>,
        limit: u32,
    ) -> Result<Vec<TrialDigestRow>>;
    /// Only the verdict and flags of each trial, in sequence order, after `after_seq` when given. It never reads the
    /// digest, so its cost does not depend on how large the stored digests are.
    fn list_trial_strip_rows(
        &self,
        run_id: &str,
        after_seq: Option<u64>,
        limit: u32,
    ) -> Result<Vec<TrialStripRow>>;
    /// The verdict, flags and output reference of each trial, in sequence order, after `after_seq` when given. Like the
    /// strip rows it reads neither the digest nor the output itself.
    fn list_trial_output_rows(
        &self,
        run_id: &str,
        after_seq: Option<u64>,
        limit: u32,
    ) -> Result<Vec<TrialOutputRow>>;
    fn get_catalog(&self, run_id: &str) -> Result<Vec<CatalogRowRecord>>;
    fn list_run_properties(&self, run_id: &str) -> Result<Vec<RunPropertyRow>>;
    /// The workers that reported trials for the run, with whether all of their rows were from a trusted worker.
    fn run_contributors(&self, run_id: &str) -> Result<Vec<Contributor>>;

    // the explorer's storage needs (schema version 4)
    /// The worker that first reported each of the given seeds in the run (the lowest sequence number wins). A seed
    /// the run has no trial for is left out. Reads only the seed and worker columns, never a whole trial row. More
    /// than [`MAX_REPORTER_SEEDS`] seeds is `LimitExceeded`.
    fn reporters_of(&self, run_id: &str, seeds: &[u64]) -> Result<BTreeMap<u64, String>>;
    /// How much of the run's digest allowance its stored trials use. Zero for an unknown run or one with no digests.
    fn run_digest_use(&self, run_id: &str) -> Result<DigestUse>;
    /// The coverage series stored when the run's job finished, or `None` (an unfinished run, or one finished before
    /// the series was stored).
    fn run_coverage_json(&self, run_id: &str) -> Result<Option<String>>;

    // run identity and trial trees (schema version 3)
    /// Records the execution inputs of a run. The same identity again is a duplicate and a different one is refused,
    /// with one exception: an incomplete identity is replaced by a complete one (`Completed`) while no tree is rooted
    /// at, or branches from, the run. A complete identity never changes. Completion is accepted only from the
    /// reporter that wrote the incomplete identity (another reporter's offer is a conflict), and the stored trust
    /// flag is never raised: the completed row is trusted only if both the stored and the offered report were.
    fn put_run_identity(&self, identity: &RunIdentity) -> Result<IdentityOutcome>;
    fn get_run_identity(&self, run_id: &str) -> Result<Option<RunIdentity>>;
    /// Creates the tree rooted at a run. `identity_hash` must be the root run's identity hash, or `None` when the run
    /// has no complete identity (a tree without point identity: reads work, branches are refused).
    fn create_tree(&self, new: &NewTree, now: i64) -> Result<TreeOutcome>;
    fn get_tree(&self, id: &str) -> Result<Option<TreeRecord>>;
    /// The tree a run roots or branches from.
    fn tree_of_run(&self, run_id: &str) -> Result<Option<String>>;
    /// Attaches a stored trial to the tree. Number, depth, path and verdict are derived here, never taken from the
    /// caller; the depth, fan-out and node caps are enforced. An `edge_ref`, when given, is a SHA-256 digest in
    /// lower-case hexadecimal (64 characters); anything else is `Rejected(Invalid)`.
    fn add_tree_node(&self, tree_id: &str, new: &NewNode, now: i64) -> Result<NodeOutcome>;
    fn get_tree_node(&self, tree_id: &str, node: u64) -> Result<Option<NodeRecord>>;
    fn tree_node_of_trial(&self, run_id: &str, seq: u64) -> Result<Option<NodeRecord>>;
    /// The one mutable column of a node. Fails with `NotFound` for an unknown node.
    fn set_node_verified(&self, tree_id: &str, node: u64, verified: Verified) -> Result<()>;
    /// Chooses how subtree queries are answered (see [`TreeQueryRule`]). The answers do not depend on it; only the
    /// cost does. The default is each store's own rule. Process-wide tuning and tests only: **never wire this to a
    /// route, tool or any request-driven path** (a caller could force the expensive form).
    #[doc(hidden)]
    fn set_tree_query_rule(&self, rule: TreeQueryRule);
    #[doc(hidden)]
    fn tree_query_rule(&self) -> TreeQueryRule;
    /// The descendants of a node (not the node), in node order. Every tree list uses one cursor rule: the cursor is a
    /// decimal node number and lists are in node order. In the recursive form (and for children) the next cursor is
    /// the last node returned when more exist, else `None`. In the path form a request scans at most [`NODE_WINDOW`]
    /// numbers after the cursor, and the next cursor is the last node returned if the page filled, else the end of
    /// the window; `None` once no later node can exist. In the recursive form a node with more than
    /// [`MAX_CTE_DESCENDANTS`] descendants is answered with [`StoreError::LimitExceeded`]: page by children.
    fn subtree_descendants(
        &self,
        tree_id: &str,
        node: u64,
        after: Option<u64>,
        limit: u32,
    ) -> Result<NodePage>;
    /// Verdict counts of the node and all of its descendants.
    fn subtree_tally(&self, tree_id: &str, node: u64) -> Result<Vec<VerdictCount>>;
    /// The shallowest, then earliest, violating node at or below the node.
    fn subtree_first_failing(&self, tree_id: &str, node: u64) -> Result<Option<u64>>;
    /// The children of a node, in node order, by keyset paging on the parent index (no window: siblings can be far
    /// apart in node numbers).
    fn tree_children(
        &self,
        tree_id: &str,
        node: u64,
        after: Option<u64>,
        limit: u32,
    ) -> Result<NodePage>;
    /// The nodes above a node, root first (not the node itself).
    fn tree_ancestors(&self, tree_id: &str, node: u64) -> Result<Vec<NodeRecord>>;
    /// Registers a branch run of a tree. A command already stored for the tree answers `Existing`. `point_hash` and
    /// `command_hash` are SHA-256 digests in lower-case hexadecimal (64 characters); `command_json` is one
    /// well-formed JSON document of at most [`MAX_COMMAND_JSON_BYTES`] bytes and [`MAX_COMMAND_JSON_DEPTH`] levels of
    /// nesting. Anything else is `Rejected(Invalid)` and nothing is written.
    fn add_tree_branch(&self, new: &NewBranch, now: i64) -> Result<BranchOutcome>;
    fn get_tree_branch(&self, run_id: &str) -> Result<Option<BranchRecord>>;
    fn find_tree_branch(&self, tree_id: &str, command_hash: &str) -> Result<Option<BranchRecord>>;
    /// The branch runs of a tree, oldest first, at most `limit` of them.
    fn tree_branches(&self, tree_id: &str, limit: u32) -> Result<Vec<BranchRecord>>;
    /// Counts one verification re-run of a branch, and whether it matched.
    fn record_branch_verify(&self, run_id: &str, matched: bool) -> Result<()>;

    // run inputs (schema version 8)
    /// Records the hashes of the inputs a run executed with, once. The same record again is a `Duplicate` and changes
    /// nothing (the first reporter, trust flag and time stay); a different one for a run that has some is refused, and
    /// so is an unknown run or a record that breaks the limits (values must be SHA-256 digests, never plain text).
    fn put_run_inputs(&self, new: &NewRunInputs, now: i64) -> Result<RunInputsOutcome>;
    /// The inputs recorded for a run, or `None` (a run stored before schema version 8, or one whose worker recorded
    /// none).
    fn get_run_inputs(&self, run_id: &str) -> Result<Option<RunInputsRecord>>;

    // the ways a finished run failed, kept once they were worked out (experimental; see `run_ways.rs`)
    /// Whether anything can be kept here. Not when a PostgreSQL role may not write the tables, or nobody could make them.
    fn keeps_run_ways(&self) -> Result<bool>;
    /// Keeps the ways of a finished run, in the place of what was kept of it. False, changing nothing, for a run that is not there
    /// or has not ended. A look that ran out of time is counted, and does not take the place of one that got to its end.
    fn put_run_ways(&self, new: &NewRunWays) -> Result<bool>;
    /// The summary kept for a run by these rules.
    fn get_run_ways(&self, run_id: &str, rules: u32) -> Result<Option<KeptRunWays>>;
    fn run_way_signs(&self, run_id: &str, rules: u32) -> Result<BTreeSet<String>>;
    /// The finished runs of the same target that were created before this one, newest first.
    fn earlier_runs(&self, run_id: &str, offset: u64, limit: u32) -> Result<Vec<EarlierRun>>;
    /// Whether `other` is one of [`Store::earlier_runs`].
    fn is_earlier_run(&self, run_id: &str, other: &str) -> Result<bool>;
    fn count_earlier_runs(&self, run_id: &str, rules: u32) -> Result<EarlierCount>;
    /// The earlier runs with nothing kept by these rules, newest first, and after them those that time ran out for.
    fn earlier_runs_without_ways(
        &self,
        run_id: &str,
        rules: u32,
        limit: u32,
    ) -> Result<Vec<RunPlace>>;
    /// For each sign that an earlier run has, the first such run. One seek for each sign.
    fn first_runs_with_signs(
        &self,
        run_id: &str,
        rules: u32,
        signs: &[String],
    ) -> Result<BTreeMap<String, RunPlace>>;

    // the problems of a target over its runs (experimental; see `problems.rs`)
    /// A page of the problems of a target, or of all, those seen last first. Only of runs whose ways are kept by these rules.
    fn list_problems(
        &self,
        target: Option<&str>,
        rules: u32,
        offset: u64,
        limit: u32,
    ) -> Result<Vec<ProblemRow>>;
    /// The runs that have a problem, newest first.
    fn problem_runs(
        &self,
        target: &str,
        problem: &str,
        rules: u32,
        offset: u64,
        limit: u32,
    ) -> Result<Vec<ProblemRun>>;
    /// The stored failures of a problem that have checks, those of the newest runs first.
    fn checked_failures_of_problem(
        &self,
        target: &str,
        problem: &str,
        rules: u32,
        limit: u32,
    ) -> Result<Vec<String>>;
    /// The finished runs that did not pass and have nothing kept by these rules, newest first, and after them those that time
    /// ran out for.
    fn runs_without_problems(
        &self,
        target: Option<&str>,
        rules: u32,
        limit: u32,
    ) -> Result<Vec<RunPlace>>;
    /// What is kept of one run for the list of problems, and how many more it had.
    fn run_problems(&self, run_id: &str, rules: u32) -> Result<(Vec<RunProblem>, u64)>;
    fn count_problem_runs(&self, target: Option<&str>, rules: u32) -> Result<ProblemCount>;

    // experiments (experimental; see `experiments.rs`)
    /// Records that an experiment is about to start. It must not start when this fails.
    fn begin_experiment(&self, new: &NewExperiment, now: i64) -> Result<ExperimentRecord>;
    /// Records how it ended, once. Returns false (changing nothing) for one that has an end or is not there.
    fn end_experiment(&self, id: &str, end_json: &str, now: i64) -> Result<bool>;
    fn get_experiment(&self, id: &str) -> Result<Option<ExperimentRecord>>;
    /// The newest `limit` experiments made with a run, newest first.
    fn list_experiments(&self, run_id: &str, limit: u32) -> Result<Vec<ExperimentRecord>>;

    // retention
    /// Every run whose age is before `cutoff_ms`, in any state, oldest first (the run's finish time, or its creation
    /// time when it never finished). It only reads: the caller decides which of them to name to
    /// [`Store::retention_delete`].
    fn retention_scan(&self, cutoff_ms: i64) -> Result<Vec<RetentionCandidate>>;
    /// Deletes the named runs and the rows and blobs only they refer to, or, with `dry_run`, works out the same report
    /// and changes nothing. A run is deleted only if it is finished, has no queued or running job, and is older than
    /// `cutoff_ms`; each of those is re-checked inside the transaction that deletes. A trial tree is deleted whole,
    /// and only when all of its runs are named and pass; otherwise it is kept whole. A run is never deleted halfway:
    /// whole trees and runs go in batches, one transaction each. If one fails, the pass stops and the report holds
    /// `error` and what had already been committed. A dry run takes no lock a writer waits for: it reads one snapshot,
    /// so its report is an estimate that an apply checks again.
    fn retention_delete(
        &self,
        run_ids: &[String],
        cutoff_ms: i64,
        dry_run: bool,
    ) -> Result<RetentionReport>;
    /// Takes the store's retention lock, so that two `gc` commands never work on the same database at once. It is held
    /// until the returned value is dropped (or the process ends). `None` when another holder has it. On PostgreSQL it
    /// is a session advisory lock for the store's schema; on SQLite a lock on a file next to the database.
    fn retention_lock(&self) -> Result<Option<RetentionLock>>;

    // workers
    fn set_worker_trusted(&self, id: &str, trusted: bool) -> Result<()>;
    /// `None` for an unknown worker.
    fn worker_trusted(&self, id: &str) -> Result<Option<bool>>;
    /// Registers a worker together with the hash of its secret, in one statement.
    fn register_worker_with_secret(
        &self,
        name: &str,
        caps_json: &str,
        secret_hash: &str,
        now: i64,
    ) -> Result<WorkerRecord>;
    /// Stores the hash of the secret issued to a worker at registration. The secret itself is never stored.
    fn set_worker_secret_hash(&self, id: &str, hash: &str) -> Result<()>;
    /// `None` for an unknown worker or one registered without a secret.
    fn worker_secret_hash(&self, id: &str) -> Result<Option<String>>;
    fn register_worker(&self, name: &str, caps_json: &str, now: i64) -> Result<WorkerRecord>;
    fn touch_worker(&self, id: &str, now: i64) -> Result<()>;
    fn list_workers(&self) -> Result<Vec<WorkerRecord>>;
    fn worker_count(&self) -> Result<u64>;
    /// Deletes workers not seen since `before`; returns how many were removed.
    fn prune_workers(&self, before: i64) -> Result<u64>;
}
