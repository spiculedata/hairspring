use crate::RunCompletion;
use hairspring_engine::branch::BranchRequest;
use hairspring_engine::config::{
    Budget, CheckpointAt, TargetKind, DHYVE_BACKEND_ID, DHYVE_DEFAULT_BRANCH_LIMIT,
    DHYVE_DEFAULT_MEMORY_MIB,
};
use hairspring_engine::fault_config::Faults;
use hairspring_engine::mode::RunMode;
use hairspring_engine::report::Step;
use hairspring_engine::sweep::SweepSummary;
use hairspring_store::{Contributor, RunRecord};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartRun {
    pub target: String,
    pub seed: Option<u64>,
    pub budget: Option<Budget>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct JobPayload {
    pub target: String,
    pub seed: u64,
    pub budget: Option<Budget>,
    /// Absent in jobs queued before sweeps existed, which are searches.
    #[serde(default)]
    pub mode: RunMode,
    /// The caller named the seed range or the trial count (`hairspring test --seeds` or `--trials`, or `max_trials` over
    /// HTTP or MCP), so a sweep that ends before its last seed with no failure is inconclusive. Absent in older jobs, and
    /// then not named. It stays on the server: a remote worker is not told and need not know.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub range_named: bool,
    /// The faults the run was started with, which a command line can choose; for the record, as is the budget.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faults: Option<Faults>,
    /// The run leaves the target's faults out, and all else stays as it is. It counts in no rate.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub without_faults: bool,
    /// Set for a run that starts from a point of an earlier run's trial (experimental).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<BranchRequest>,
}

impl JobPayload {
    /// Whether this is a sweep over a named range. A search ends at its first failure, so the number of trials its
    /// caller named is only a limit.
    pub(crate) fn is_named_sweep(&self) -> bool {
        self.mode.is_sweep() && self.range_named
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TargetInfo {
    /// The kinds of fault that its runs put between its services (experimental); absent when it has none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faults: Vec<String>,
    pub name: String,
    pub kind: String,
    pub description: String,
    pub budget: Budget,
    /// The id of the backend that runs the target.
    pub backend: String,
    /// What that backend can do, or `None` when this server's engine has no backend registered for the target (a worker
    /// that has one may still run it).
    pub capabilities: Option<hairspring_engine::backend_info::Capabilities>,
    /// Wall-clock budget of one confirmation started from the API, in seconds, when that backend states its own; the server's
    /// ordinary one otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm_wall_secs: Option<u64>,
    /// Whether other seeds can be started from a moment of one of its trials (experimental); absent when not. Asked of the target and not
    /// of its backend's name, as with `faults` and `services`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub branch_points: bool,
    /// Whether a command can be run, or a file read, at such a moment (experimental); absent when not. The server must allow it too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub commands: bool,
    /// The guest machine's settings, for a `dhyve` target only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dhyve: Option<DhyveSettings>,
    /// The services that its runs start, for a target of several (experimental). Absent when it has one program, and when this
    /// server cannot tell: its engine has no backend for the target, or the target's file cannot be read here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub services: Option<Vec<hairspring_engine::backend_info::TargetService>>,
}

/// What a `dhyve` target's guest is given, with the defaults filled in. No path on the host is part of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DhyveSettings {
    pub memory_mib: u32,
    pub branch_limit: u64,
    pub checkpoint_at: CheckpointAt,
    /// Only with `checkpoint_at` = `ready`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready_timeout_secs: Option<u64>,
    /// The faults between the services of a compose target (experimental), when it has any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub faults: Option<Faults>,
    /// Whether other seeds can be run from a point of a finished trial (experimental); absent when not.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub branch_points: bool,
}

impl DhyveSettings {
    pub(crate) fn of(kind: &TargetKind) -> Option<Self> {
        let (TargetKind::Process {
            memory_mib,
            branch_limit,
            ..
        }
        | TargetKind::Compose {
            memory_mib,
            branch_limit,
            ..
        }) = kind
        else {
            return None;
        };
        let checkpoint_at = kind.checkpoint_at();
        (kind.backend_id() == DHYVE_BACKEND_ID).then(|| DhyveSettings {
            memory_mib: memory_mib.unwrap_or(DHYVE_DEFAULT_MEMORY_MIB),
            branch_limit: branch_limit.unwrap_or(DHYVE_DEFAULT_BRANCH_LIMIT),
            checkpoint_at,
            ready_timeout_secs: (checkpoint_at == CheckpointAt::Ready)
                .then(|| kind.ready_timeout_secs()),
            faults: kind.faults().cloned(),
            branch_points: kind.branch_points(),
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FailureSummary {
    pub id: String,
    pub run_id: String,
    pub target: String,
    pub message: String,
    pub original_len: usize,
    pub shrunk_len: usize,
    pub bundle_hash: String,
    pub created_at: i64,
    /// The seed the failure's bundle runs, as a string. Present on a run's failures where the bundle can be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<String>,
    /// Where the failure's stored confirmation checks leave it. Present on a run's failures, left out of lists of
    /// failures across runs, and absent from a summary stored before checks existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finding: Option<crate::FindingSummary>,
    /// The trial that the failure's run was started from, for a run from a point of a trial. Only in lists of failures
    /// across runs; absent for an ordinary run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<BranchOrigin>,
}

/// The trial a run started from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchOrigin {
    pub run_id: String,
    pub trial: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct RunDetail {
    pub run: RunRecord,
    pub failures: Vec<FailureSummary>,
    /// Property figures, for runs whose trials were stored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub properties: Option<PropertySummary>,
    /// How every trial of a finished sweep ended, counted by the server from the rows it holds. Absent for a search,
    /// for a run still going, and for a sweep that ended short of its budget without reaching a limit: its counts are
    /// those of whatever ran before it was stopped, so they are not offered as the figures of a sweep.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sweep: Option<SweepSummary>,
    /// True when `sweep` is that of a sweep that ended in an error or was cancelled: it stopped when something
    /// happened, not when its budget ran out, so optional stopping can bias its counts. A client that states a rate from
    /// `sweep` must check this and the run's state.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub sweep_partial: bool,
    /// Notes the run finished with that stand beside its result (for example that a program never picked up its seed). A
    /// finding read here must be read with them. Absent when there are none, and for runs stored before they were kept.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// Text that comes from the program under test. Anything that renders it, or hands it to a model, must treat it as
/// untrusted.
#[derive(Debug, Clone, Serialize)]
pub struct GuestStrings {
    pub note: String,
    pub violation_ids: Vec<String>,
    pub unmet_ids: Vec<String>,
}

/// A run's properties in a few lines.
#[derive(Debug, Clone, Serialize)]
pub struct PropertySummary {
    pub catalog_size: u64,
    /// Number of properties by status: pass, violation, unmet, unrated.
    pub counts: BTreeMap<String, u64>,
    /// The lowest failing seed among judged trials, as a decimal string (a seed can exceed 2^53).
    pub first_failing_seed: Option<String>,
    /// The run stopped at its first confirmed failure, so its trial count is not a fixed budget.
    pub stopped_at_first_failure: bool,
    /// The trial rows held do not match what the worker said it ran: no must-hit claim is made.
    pub ingest_incomplete: bool,
    /// Some trial came from a worker that is not trusted.
    pub unverified_worker_data: bool,
    /// How the run ended against its trial budget.
    pub completion: RunCompletion,
    /// The wording for `completion`.
    pub completion_label: String,
    pub guest: GuestStrings,
}

/// What a batch of trial records did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct IngestReceipt {
    pub inserted: u32,
    pub duplicates: u32,
    /// How many of the batch's records were stored as a stand-in because they broke a rule ([`crate::ROW_REFUSED_REASON`]).
    #[serde(default)]
    pub refused: u32,
}

/// Who reported a run's trials.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunTrust {
    pub workers: Vec<Contributor>,
    /// Every trial came from a worker that was trusted when it reported.
    pub all_trusted: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct FailureDetail {
    pub record: FailureSummary,
    /// The seed the bundle runs, as a decimal string; absent when the bundle cannot be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed: Option<String>,
    pub steps: Vec<Step>,
    pub bundle: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeasedJob {
    pub job_id: String,
    pub run_id: String,
    pub target: String,
    pub seed: u64,
    pub budget: Option<Budget>,
    /// Whether the run stops at its first confirmed failure or runs its whole budget. A worker that predates sweeps
    /// does not read it and runs a search; the server notices that from the trial rows it receives.
    #[serde(default)]
    pub mode: RunMode,
    /// The run leaves the target's faults out. A worker too old to know it can't run a target with faults either.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub without_faults: bool,
    /// The point the run starts from, when it is a branch (experimental). A worker that does not know it runs plain seeds;
    /// the server sees that its result has no receipt and does not use it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<BranchRequest>,
}

/// Access level of a caller. Higher roles include every lower one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Read,
    Run,
    Admin,
}

impl Role {
    pub fn allows(self, needed: Role) -> bool {
        self >= needed
    }

    pub fn parse(s: &str) -> Option<Role> {
        match s.to_ascii_lowercase().as_str() {
            "read" => Some(Role::Read),
            "run" => Some(Role::Run),
            "admin" => Some(Role::Admin),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Role::Read => "read",
            Role::Run => "run",
            Role::Admin => "admin",
        }
    }
}
