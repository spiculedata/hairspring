use crate::backend::{Backend, Progress, ReplayOptions};
use crate::backend_info::{BackendInfo, TargetService};
use crate::config::{Budget, Config, TargetSpec, LOCAL_WALL_SECS_CAP, PROCESS_BACKENDS};
use crate::confirm::{
    CheckKind, CheckResult, CheckStatus, ConfirmLimits, ConfirmRequest, ENVIRONMENT_CHANGED_KEY,
    RAN_KEY,
};
use crate::erased::Registry;
use crate::fault_config::{FaultChoice, NO_FAULTS_TO_LEAVE_OUT};
use crate::probe::ProbeReport;
use crate::report::{DoctorReport, ReplayOutcome, RunOutcome};
use crate::sim_backend::SimBackend;
use crate::EngineError;
use hairspring_core::bundle::Bundle;
use hairspring_core::point::BackendKind;
use std::sync::Arc;

pub use crate::backend::{FindingSink, RunRequest};

#[derive(Clone)]
pub struct Engine {
    registry: Arc<Registry>,
    config: Arc<Config>,
    backends: Vec<Arc<dyn Backend>>,
    finding_sink: Option<FindingSink>,
    wall_cap_secs: u64,
}

impl Engine {
    pub fn new(registry: Arc<Registry>, config: Config) -> Engine {
        Engine {
            config: Arc::new(config),
            backends: vec![Arc::new(SimBackend::new(registry.clone()))],
            finding_sink: None,
            wall_cap_secs: crate::config::MAX_WALL_SECS_CAP,
            registry,
        }
    }

    pub fn with_backend(self, backend: Arc<dyn Backend>) -> Engine {
        let mut backends = self.backends;
        backends.push(backend);
        Engine {
            registry: self.registry,
            config: self.config,
            backends,
            finding_sink: self.finding_sink,
            wall_cap_secs: self.wall_cap_secs,
        }
    }

    /// Every run of this engine hands each finding to `sink` as the backend judges it (see [`FindingSink`]), unless the
    /// request names a sink of its own. Off by default.
    pub fn with_finding_sink(self, sink: FindingSink) -> Engine {
        Engine {
            finding_sink: Some(sink),
            ..self
        }
    }

    /// Longest wall clock, in seconds, a run of this engine may be given. 600 unless [`Engine::with_wall_cap_secs`] said
    /// otherwise.
    pub fn wall_cap_secs(&self) -> u64 {
        self.wall_cap_secs
    }

    /// Lets runs of this engine be given a wall clock of up to `secs` (at least one). Only at the request of whoever owns
    /// the machine, on a command line or when starting a server: otherwise the default of 600 stays, so that a caller
    /// that is not the owner cannot hold a worker for longer.
    pub fn with_wall_cap_secs(self, secs: u64) -> Engine {
        Engine {
            wall_cap_secs: secs.max(1),
            ..self
        }
    }

    /// The engine for a run that a server accepted with `budget`. The limit was applied then, by that server, so the run
    /// has the time it was given also here, up to [`crate::config::LOCAL_WALL_SECS_CAP`].
    pub fn for_accepted(&self, budget: Option<Budget>) -> Engine {
        let given = budget.map_or(0, |b| b.wall_secs.min(LOCAL_WALL_SECS_CAP));
        self.clone()
            .with_wall_cap_secs(given.max(self.wall_cap_secs))
    }

    pub(crate) fn registry(&self) -> &Registry {
        &self.registry
    }

    /// The same engine with the faults of `target` as `choice` says (see `TargetSpec::with_faults`).
    pub fn with_faults(self, target: &str, choice: &FaultChoice) -> Result<Engine, EngineError> {
        let spec = self.config.targets.get(target);
        let spec = spec.ok_or_else(|| EngineError::UnknownTarget(target.to_string()))?;
        let spec = spec
            .with_faults(choice)
            .map_err(|e| EngineError::InvalidRequest(e.to_string()))?;
        let mut config = Config::clone(&self.config);
        config.targets.insert(target.to_string(), spec);
        Ok(Engine {
            config: Arc::new(config),
            ..self
        })
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn target_names(&self) -> Vec<String> {
        self.config.targets.keys().cloned().collect()
    }

    /// What the registered backends say about themselves, in registration order.
    pub fn backend_infos(&self) -> Vec<BackendInfo> {
        self.backends.iter().map(|b| b.info()).collect()
    }

    /// The ids of the registered backends, in registration order.
    pub fn backend_ids(&self) -> Vec<&'static str> {
        self.backends.iter().map(|b| b.id()).collect()
    }

    /// The ids of the registered backends whose machine check finds nothing missing here, in registration order. The checks
    /// only read, and each returns in bounded time, but they may start programs: ask once, not on every request.
    pub fn ready_backend_ids(&self) -> Vec<&'static str> {
        self.backend_ids()
            .into_iter()
            .filter(|id| self.probe_backend(id).is_ok_and(|r| r.is_ready()))
            .collect()
    }

    /// Runs the machine probe of the backend registered as `id`. A probe that panics comes back as a report that is not
    /// ready, never as a panic here. An id nothing is registered as is an error that lists the ids there are.
    pub fn probe_backend(&self, id: &str) -> Result<ProbeReport, EngineError> {
        let mut named = self.backends.iter().filter(|b| b.id() == id);
        let Some(backend) = named.next() else {
            return Err(EngineError::InvalidRequest(format!(
                "unknown backend `{}`; available: {}",
                shown_name(id),
                self.backend_ids().join(", ")
            )));
        };
        if named.next().is_some() {
            return Err(EngineError::BackendChoice(
                "more than one backend is registered under that id".to_string(),
            ));
        }
        let probe = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| backend.probe()));
        Ok(probe.unwrap_or_else(|_| ProbeReport::failed(backend.display_name())))
    }

    /// What the backend that runs `spec` says about itself, with what it can do with a target of that kind. `None` when this engine has
    /// no backend registered for it.
    pub fn backend_info(&self, spec: &TargetSpec) -> Option<BackendInfo> {
        let backend = self.backend_for(spec).ok()?;
        Some(BackendInfo {
            capabilities: backend.capabilities_for(&spec.kind),
            ..backend.info()
        })
    }

    /// The services that a run of `spec` starts, when its backend is registered here and can tell.
    pub fn target_services(&self, spec: &TargetSpec) -> Option<Vec<TargetService>> {
        self.backend_for(spec).ok()?.services(spec)
    }

    /// The backend the target names, by id. A target never runs on another backend because the one it names is
    /// missing: that is an error, not a fallback.
    fn backend_for(&self, spec: &TargetSpec) -> Result<&Arc<dyn Backend>, EngineError> {
        let id = spec.kind.backend_id();
        // Only an id this build knows is repeated in a message: the id of a hand-built spec is not trusted text.
        let known = BackendKind::from_id(id).is_some() || PROCESS_BACKENDS.contains(&id);
        let shown = if known {
            format!("backend `{id}`")
        } else {
            "the named backend".to_string()
        };
        let registered_as = if known {
            format!("`{id}`")
        } else {
            "the named id".to_string()
        };
        let mut named = self.backends.iter().filter(|b| b.id() == id);
        let backend = named.next().ok_or_else(|| {
            EngineError::BackendChoice(format!("{shown} is not available in this build"))
        })?;
        if named.next().is_some() {
            return Err(EngineError::BackendChoice(format!(
                "more than one backend is registered as {registered_as}"
            )));
        }
        if !backend.supports(&spec.kind) {
            return Err(EngineError::BackendChoice(format!(
                "{shown} cannot run {} targets",
                spec.kind.name()
            )));
        }
        Ok(backend)
    }

    /// Whether a run of `target` that crashed is started again (see [`Backend::retries_after_crash`]). Yes for a target
    /// that is unknown or has no usable backend.
    pub fn retries_after_crash(&self, target: &str) -> bool {
        self.config
            .targets
            .get(target)
            .and_then(|spec| self.backend_for(spec).ok())
            .is_none_or(|b| b.retries_after_crash())
    }

    pub fn run(
        &self,
        req: &RunRequest,
        progress: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<RunOutcome, EngineError> {
        let spec = self
            .config
            .targets
            .get(&req.target)
            .ok_or_else(|| EngineError::UnknownTarget(req.target.clone()))?;
        if req.without_faults && spec.kind.faults().is_none() {
            return Err(EngineError::InvalidRequest(NO_FAULTS_TO_LEAVE_OUT.into()));
        }
        let backend = self.backend_for(spec)?;
        if req.branch.is_some() && !(backend.takes_branches() && spec.kind.branch_points()) {
            return Err(EngineError::InvalidRequest(format!(
                "target `{}` cannot be branched from: that needs the dhyve backend and `branch_points = true`",
                req.target
            )));
        }
        let budget = req
            .budget
            .unwrap_or(spec.budget)
            .clamp_to(self.wall_cap_secs);
        match (&req.finding_sink, &self.finding_sink) {
            (None, Some(sink)) => backend.run(
                spec,
                &req.clone().with_finding_sink(sink.clone()),
                budget,
                progress,
            ),
            _ => backend.run(spec, req, budget, progress),
        }
    }

    /// What the backend of `target` records about the inputs of a run of it (see [`Backend::run_inputs`]), or `None`
    /// for an unknown target or a backend that records none.
    pub fn run_inputs(&self, target: &str) -> Option<hairspring_core::point::IdentityDraft> {
        let spec = self.config.targets.get(target)?;
        self.backend_for(spec).ok()?.run_inputs(spec)
    }

    pub fn replay(&self, bundle: &Bundle) -> Result<ReplayOutcome, EngineError> {
        self.replay_with(bundle, ReplayOptions::default())
    }

    pub fn replay_with(
        &self,
        bundle: &Bundle,
        options: ReplayOptions,
    ) -> Result<ReplayOutcome, EngineError> {
        self.replay_watched(bundle, options, &mut |_| true)
    }

    /// [`Engine::replay_with`] for a caller that may ask it to stop (see [`Backend::replay_watched`]).
    pub fn replay_watched(
        &self,
        bundle: &Bundle,
        options: ReplayOptions,
        progress: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<ReplayOutcome, EngineError> {
        let spec = self
            .config
            .targets
            .get(&bundle.target)
            .ok_or_else(|| EngineError::UnknownTarget(bundle.target.clone()))?;
        let backend = self.backend_for(spec)?;
        if backend.id() != bundle.backend {
            return Ok(ReplayOutcome::not_run(other_backend_text(
                &bundle.backend,
                backend.id(),
            )));
        }
        backend.replay_watched(spec, bundle, options, progress)
    }

    /// Runs the confirmation pipeline on the failure `bundle` records. The request is checked and every target it
    /// names is resolved before anything runs. See [`Backend::confirm`] for `progress`.
    pub fn confirm(
        &self,
        bundle: &Bundle,
        req: &ConfirmRequest,
        progress: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<Vec<CheckResult>, EngineError> {
        let spec = self
            .config
            .targets
            .get(&bundle.target)
            .ok_or_else(|| EngineError::UnknownTarget(bundle.target.clone()))?;
        let backend = self.backend_for(spec)?;
        let req = req
            .clone()
            .validated(ConfirmLimits::of(&backend.limits()))?;
        let control = req
            .control
            .as_ref()
            .map(|name| {
                self.config
                    .targets
                    .get(name)
                    .ok_or_else(|| EngineError::UnknownTarget(name.clone()))
            })
            .transpose()?;
        if backend.id() != bundle.backend {
            return Ok(vec![not_run_check(&bundle.backend, backend.id())]);
        }
        if req.needed_faults.is_some() && spec.kind.faults().is_none() {
            return Err(EngineError::InvalidRequest(NO_FAULTS_TO_NEED.to_string()));
        }
        backend.confirm(spec, control, bundle, &req, progress)
    }

    /// Runs the determinism self-check for a target over `seeds` seeds.
    pub fn doctor(
        &self,
        target: &str,
        seeds: u32,
        steps: usize,
    ) -> Result<DoctorReport, EngineError> {
        let spec = self
            .config
            .targets
            .get(target)
            .ok_or_else(|| EngineError::UnknownTarget(target.to_string()))?;
        self.backend_for(spec)?
            .doctor(spec, seeds.min(1000), steps.min(100_000))
    }
}

/// Said when the needed faults are asked for and the target has none.
const NO_FAULTS_TO_NEED: &str =
    "this target has no `faults`, so there are none that a failure could need; nothing was run";

/// Longest part of a caller's backend name repeated in an error.
const SHOWN_NAME_CHARS: usize = 40;

/// A caller's text as one short, escaped line fit to repeat in an error.
fn shown_name(text: &str) -> String {
    let shown: String = text.chars().take(SHOWN_NAME_CHARS).collect();
    let escaped = shown.escape_debug().to_string();
    match text.chars().count() > SHOWN_NAME_CHARS {
        true => format!("{escaped}..."),
        false => escaped,
    }
}

/// Why a bundle is not run here. Only a backend name this build knows is repeated: the name in a bundle is not
/// trusted text.
fn other_backend_text(recorded: &str, current: &str) -> String {
    // A bundle with no `backend=` line reads as `sim`, so that name cannot tell the two apart.
    let recorded = match BackendKind::from_id(recorded) {
        Some(BackendKind::Sim) => {
            "backend `sim`, or an older bundle that records no backend".to_string()
        }
        Some(kind) => format!("backend `{}`", kind.as_str()),
        None => "another backend".to_string(),
    };
    format!(
        "the environment changed: the bundle was recorded on {recorded} and this target runs on backend `{current}`; nothing was run"
    )
}

/// The one check a confirmation of a bundle from another backend records: a bundle replay that did not run.
fn not_run_check(recorded: &str, current: &str) -> CheckResult {
    CheckResult::new(CheckKind::BundleReplay, CheckStatus::Inconclusive)
        .with_detail(RAN_KEY, "false")
        .with_detail(ENVIRONMENT_CHANGED_KEY, "true")
        .with_detail("reason", other_backend_text(recorded, current))
}
