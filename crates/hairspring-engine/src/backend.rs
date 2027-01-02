use crate::backend_info::{
    BackendInfo, BackendLimits, BackendVersion, Capabilities, TargetService,
};
use crate::branch::BranchRequest;
use crate::config::{Budget, TargetKind, TargetSpec};
use crate::confirm::{CheckResult, ConfirmRequest};
use crate::judged::JudgedSink;
use crate::mode::RunMode;
use crate::probe::ProbeReport;
use crate::report::{DoctorReport, FailureReport, ReplayOutcome, RunOutcome};
use crate::trial_log::TrialReport;
use crate::EngineError;
use hairspring_core::bundle::Bundle;
use hairspring_core::point::IdentityDraft;
use std::sync::Arc;

/// What a backend reports during a run. It is shown to people and is never read for a result. A backend that takes long to
/// set up reports before its first trial too, with `trials` at 0.
#[derive(Debug, Clone)]
pub struct Progress {
    pub steps: u64,
    pub trials: u64,
    /// One short line. Whoever stores it makes it one line of safe characters and cuts it.
    pub message: String,
    /// A short name for the input the run executes with, for a backend that has one, said once when it is known. At most
    /// 64 characters, each an ASCII letter or digit or one of `-_.:`; anything else is left out by whoever stores it.
    pub input_id: Option<String>,
}

/// Where a backend hands each finding the moment it is judged, before it starts the next trial, so that a caller can keep
/// it (write its bundle to disk, say) even if the run is cut short by an interrupt or a crash afterwards. An `Err` is the
/// reason the finding could not be kept; the backend ends the run with it at once.
#[derive(Clone)]
pub struct FindingSink(Arc<KeepFinding>);

type KeepFinding = dyn Fn(&FailureReport) -> Result<(), String> + Send + Sync;

impl FindingSink {
    pub fn new(
        keep: impl Fn(&FailureReport) -> Result<(), String> + Send + Sync + 'static,
    ) -> Self {
        FindingSink(Arc::new(keep))
    }

    /// Hands one finding over.
    pub fn keep(&self, finding: &FailureReport) -> Result<(), String> {
        (self.0)(finding)
    }
}

impl std::fmt::Debug for FindingSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FindingSink")
    }
}

#[derive(Debug, Clone)]
pub struct RunRequest {
    pub target: String,
    pub seed: u64,
    pub budget: Option<Budget>,
    /// Whether the run stops at its first confirmed violation (the default) or runs its whole trial budget.
    pub mode: RunMode,
    /// Off by default. A backend that can hand findings over as it judges them (dhyve does; the others return them only
    /// when the run ends) calls it for each one.
    pub finding_sink: Option<FindingSink>,
    /// Told of every trial and finding as it is judged, by every backend that stores trial rows (see [`crate::judged`]).
    pub judged_sink: Option<JudgedSink>,
    /// The target's faults are left out of this run, and all else stays as it is: to see whether a finding needs them. Such a
    /// run counts in no rate.
    pub without_faults: bool,
    /// Set for a run that starts its seeds at a chosen moment of an earlier trial (see [`crate::branch`]).
    pub branch: Option<BranchRequest>,
}

impl RunRequest {
    pub fn new(target: impl Into<String>, seed: u64) -> Self {
        RunRequest {
            target: target.into(),
            seed,
            budget: None,
            mode: RunMode::Search,
            finding_sink: None,
            judged_sink: None,
            without_faults: false,
            branch: None,
        }
    }
    pub fn with_branch(self, branch: BranchRequest) -> Self {
        RunRequest {
            branch: Some(branch),
            ..self
        }
    }
    pub fn with_budget(self, budget: Budget) -> Self {
        RunRequest {
            budget: Some(budget),
            ..self
        }
    }
    pub fn with_mode(self, mode: RunMode) -> Self {
        RunRequest { mode, ..self }
    }
    pub fn leaving_out_faults(self, without_faults: bool) -> Self {
        RunRequest {
            without_faults,
            ..self
        }
    }
    pub fn with_finding_sink(self, sink: FindingSink) -> Self {
        RunRequest {
            finding_sink: Some(sink),
            ..self
        }
    }
    pub fn with_judged_sink(self, sink: JudgedSink) -> Self {
        RunRequest {
            judged_sink: Some(sink),
            ..self
        }
    }
    /// Hands over a judged trial, whose row must be final, when somebody asked for it.
    pub fn judged_trial(&self, row: &TrialReport) {
        if let Some(sink) = &self.judged_sink {
            sink.trial(row);
        }
    }
    /// Hands over a finding that will be in the outcome, when somebody asked for it.
    pub fn judged_finding(&self, finding: &FailureReport) {
        if let Some(sink) = &self.judged_sink {
            sink.finding(finding);
        }
    }
}

/// Choices a caller makes about one replay.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReplayOptions {
    /// Replay even when the recorded environment differs in a way that makes the schedule unreliable (for the Hermit
    /// backend, a changed loader). Differences are still reported as warnings.
    pub allow_environment_change: bool,
}

/// An execution backend. `progress` is called periodically; returning `false` asks the backend to stop
/// (cancellation or shutdown) and it returns an error outcome with the message `cancelled`.
///
/// A backend: knows how to run and replay one or more target kinds.
pub trait Backend: Send + Sync {
    /// The id the config, the engine's routing, bundles and stored runs name this backend by. Fixed for the life of
    /// the backend, and unique among the backends one engine holds.
    fn id(&self) -> &'static str;
    /// A short name for people. The id when the backend does not say more.
    fn display_name(&self) -> &'static str {
        self.id()
    }
    /// Which build this is. The default is the engine crate's own version; a backend in its own crate says its own.
    fn version(&self) -> BackendVersion {
        BackendVersion::new(env!("CARGO_PKG_VERSION"))
    }
    /// What this backend can do. The default claims nothing.
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }
    /// What it can do with a target of this kind, for a backend that can do more with one kind than with another. Whether it is
    /// switched on for the target is not asked. The default is what it says for all.
    fn capabilities_for(&self, _kind: &TargetKind) -> Capabilities {
        self.capabilities()
    }
    /// The bounds this backend states. The default states none.
    fn limits(&self) -> BackendLimits {
        BackendLimits::default()
    }
    /// Everything above in one value, for listings.
    fn info(&self) -> BackendInfo {
        BackendInfo {
            id: self.id().to_string(),
            display_name: self.display_name().to_string(),
            version: self.version(),
            capabilities: self.capabilities(),
            limits: self.limits(),
        }
    }
    fn supports(&self, kind: &TargetKind) -> bool;
    /// The services that a run of `spec` starts, for a target of several, in the order of its file. `None` when the backend
    /// knows of none (the default), or cannot read them here. Asked for each listing, so it only reads, and not much.
    fn services(&self, _spec: &TargetSpec) -> Option<Vec<TargetService>> {
        None
    }
    /// Whether a run that crashed (panicked) is started again, as a failed job is. A backend whose runs are slow to set up
    /// says no: the run then ends as an error at once.
    fn retries_after_crash(&self) -> bool {
        true
    }
    /// Whether [`RunRequest::branch`] is understood. A backend that does not say so is never given such a request, so that
    /// its seeds cannot run from the usual start and be taken for a branch's.
    fn takes_branches(&self) -> bool {
        false
    }
    fn run(
        &self,
        spec: &TargetSpec,
        req: &RunRequest,
        budget: Budget,
        progress: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<RunOutcome, EngineError>;
    fn replay(&self, spec: &TargetSpec, bundle: &Bundle) -> Result<ReplayOutcome, EngineError>;
    /// Replay with the caller's options. Backends that have no environment to check ignore them.
    fn replay_with(
        &self,
        spec: &TargetSpec,
        bundle: &Bundle,
        _options: ReplayOptions,
    ) -> Result<ReplayOutcome, EngineError> {
        self.replay(spec, bundle)
    }
    /// [`Backend::replay_with`] for a caller that may ask it to stop. A backend whose replay takes minutes calls `progress`
    /// while it works, and when that returns `false` ends with an error that says `cancelled`. The default never calls it.
    fn replay_watched(
        &self,
        spec: &TargetSpec,
        bundle: &Bundle,
        options: ReplayOptions,
        _progress: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<ReplayOutcome, EngineError> {
        self.replay_with(spec, bundle, options)
    }
    /// Runs the confirmation checks of `req` on the failure `bundle` records, returning each one that was run or skipped,
    /// in order. `control` is the target that runs the fixed build, when the request names one. `progress` is called
    /// between checks and reruns; returning `false` stops the confirmation, and the checks not yet run are returned as
    /// skipped. Backends that have nothing to rerun say so.
    fn confirm(
        &self,
        _spec: &TargetSpec,
        _control: Option<&TargetSpec>,
        _bundle: &Bundle,
        _req: &ConfirmRequest,
        _progress: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<Vec<CheckResult>, EngineError> {
        Err(EngineError::BackendUnavailable(format!(
            "`confirm` is not supported by the {} backend",
            self.id()
        )))
    }
    /// What this backend knows about the inputs a run of `spec` executes with, before it starts, as a draft whose
    /// missing inputs stay missing. `None` when the backend records nothing for the target (the default): a run then
    /// has no recorded inputs, which is different from inputs that were recorded and differ.
    fn run_inputs(&self, _spec: &TargetSpec) -> Option<IdentityDraft> {
        None
    }
    /// Whether this machine can run the backend, with no target involved: which prerequisite is missing and how to fix
    /// it. Read-only. It must never panic and must return in bounded time. The default has nothing to check and says so.
    fn probe(&self) -> ProbeReport {
        ProbeReport::nothing_to_check(self.display_name())
    }
    /// Determinism self-check. Backends that cannot do this in-process say so.
    fn doctor(
        &self,
        _spec: &TargetSpec,
        _seeds: u32,
        _steps: usize,
    ) -> Result<DoctorReport, EngineError> {
        Err(EngineError::BackendUnavailable(format!(
            "`doctor` is not supported by the {} backend",
            self.id()
        )))
    }
}
