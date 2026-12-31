//! The `dhyve` backend as the engine sees it: its identity, what it can do, its settings and a machine check. A run is in
//! `run`; replay and confirmation are refused.
use crate::host::{HostConfig, SettingError, Timings};
use crate::logs::Bounds;
use crate::session::Session;
use hairspring_core::bundle::Bundle;
use hairspring_engine::backend::{Backend, Progress, RunRequest};
use hairspring_engine::backend_info::{BackendLimits, BackendVersion, Capabilities};
use hairspring_engine::config::{Budget, TargetKind, TargetSpec};
use hairspring_engine::probe::ProbeReport;
use hairspring_engine::report::{ReplayOutcome, RunOutcome};
use hairspring_engine::EngineError;

/// The id the config, bundles and listings name this backend by.
pub const BACKEND_ID: &str = "dhyve";
/// What this backend says about its own determinism. Runs may happen; nothing about them is a claim.
pub const DETERMINISM_CLASS: &str = "unproven";
/// What a target may say in `parallelism`. Several seeds at once is a setting of the host (`HAIRSPRING_DHYVE_SEEDS_AT_ONCE`).
const MAX_PARALLELISM: u32 = 1;

/// The settings a backend runs with. `new()` reads them from the environment when a run starts.
#[derive(Debug, Clone)]
struct Settings {
    host: HostConfig,
    timings: Timings,
    bounds: Bounds,
}

#[derive(Debug, Default, Clone)]
pub struct DhyveBackend {
    settings: Option<Settings>,
    build: Option<String>,
    /// What this backend's runs said at their start, shared with every session it makes.
    notices: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

impl DhyveBackend {
    pub fn new() -> DhyveBackend {
        DhyveBackend::default()
    }

    /// The plain lines this backend's runs have said at their start (each also went to standard error): the line that names
    /// the run's input.
    pub fn notices(&self) -> Vec<String> {
        self.notices
            .lock()
            .map_or_else(|_| Vec::new(), |n| n.clone())
    }

    /// The same backend, naming the build of Hairspring it is part of (what `hairspring --version` prints), which goes into
    /// the input id of every run.
    pub fn with_build(self, build: &str) -> DhyveBackend {
        DhyveBackend {
            build: Some(build.to_string()),
            ..self
        }
    }

    /// A backend with its settings given, for a host session and for tests against the fake.
    pub fn with_settings(host: HostConfig, timings: Timings, bounds: Bounds) -> DhyveBackend {
        DhyveBackend {
            settings: Some(Settings {
                host,
                timings,
                bounds,
            }),
            build: None,
            notices: Default::default(),
        }
    }

    fn session(&self) -> Result<Session, EngineError> {
        let settings = match &self.settings {
            Some(s) => s.clone(),
            None => Settings {
                host: HostConfig::from_env().map_err(settings_error)?,
                timings: Timings::standard(),
                bounds: Bounds::interim(),
            },
        };
        let session = Session::new(settings.host, settings.timings, settings.bounds)
            .with_notices(self.notices.clone());
        Ok(match &self.build {
            Some(build) => session.with_build(build),
            None => session,
        })
    }
}

/// What a run says when the settings cannot be read: why, and for a setting that is not there, what to load.
fn settings_error(e: SettingError) -> EngineError {
    let what_to_do = match e {
        SettingError::Missing(_) => {
            ". Load the settings file that `dhyve-write-env.sh` wrote (`. FILE`; step 11 of packaging/dhyve/README.md)"
        }
        SettingError::Removed(..) => "",
    };
    EngineError::Backend(format!(
        "the {BACKEND_ID} backend cannot run: {e}{what_to_do}"
    ))
}

fn not_built_yet(what: &str) -> EngineError {
    EngineError::BackendUnavailable(format!(
        "`{what}` is not available on the {BACKEND_ID} backend yet"
    ))
}

impl Backend for DhyveBackend {
    fn id(&self) -> &'static str {
        BACKEND_ID
    }

    fn display_name(&self) -> &'static str {
        "dhyve (experimental)"
    }

    /// A prepare takes minutes, so a crash is not met by starting the run again.
    fn retries_after_crash(&self) -> bool {
        false
    }

    fn version(&self) -> BackendVersion {
        BackendVersion::new(env!("CARGO_PKG_VERSION"))
    }

    /// The guest is a whole Linux machine, so a program may start others, and every seed starts from one saved state. Every
    /// other flag stays `false` until the feature is there: no caller can ask for a branch.
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            multi_process: true,
            shared_start: true,
            ..Capabilities::default()
        }
    }

    fn limits(&self) -> BackendLimits {
        BackendLimits {
            max_parallelism: Some(MAX_PARALLELISM),
            max_trial_seconds: Some(crate::run::MAX_TRIAL_SECS),
        }
    }

    fn supports(&self, kind: &TargetKind) -> bool {
        matches!(kind, TargetKind::Process { .. }) && kind.backend_id() == BACKEND_ID
    }

    fn run(
        &self,
        spec: &TargetSpec,
        req: &RunRequest,
        budget: Budget,
        progress: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<RunOutcome, EngineError> {
        let session = self.session()?;
        crate::run::run_trials(&session, spec, req, budget, progress)
    }

    fn replay(&self, _spec: &TargetSpec, _bundle: &Bundle) -> Result<ReplayOutcome, EngineError> {
        Err(not_built_yet("replay"))
    }

    fn confirm(
        &self,
        _spec: &TargetSpec,
        _control: Option<&TargetSpec>,
        _bundle: &Bundle,
        _req: &hairspring_engine::confirm::ConfirmRequest,
        _progress: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<Vec<hairspring_engine::confirm::CheckResult>, EngineError> {
        Err(EngineError::BackendUnavailable(format!(
            "`confirm` is not available on the {BACKEND_ID} backend yet; to check a finding run its seed again (`--sweep --seeds N..N+1`), which starts from a fresh prepare unless HAIRSPRING_DHYVE_KEEP_SAVES is set"
        )))
    }

    fn probe(&self) -> ProbeReport {
        crate::assess(&crate::gather())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hairspring_engine::scheduler::SchedulerSpec;
    use std::collections::BTreeMap;

    fn process(backend: Option<&str>) -> TargetKind {
        TargetKind::Process {
            command: vec!["/bin/true".into()],
            env: BTreeMap::new(),
            cwd: None,
            hermit_args: vec![],
            trial_timeout_secs: None,
            scheduler: SchedulerSpec::default(),
            hang_is_violation: false,
            parallelism: 1,
            pass_env: false,
            rootfs: None,
            memory_mib: None,
            branch_limit: None,
            checkpoint_at: None,
            ready_timeout_secs: None,
            backend: backend.map(String::from),
        }
    }

    #[test]
    fn it_names_itself_and_says_what_it_can_do() {
        let b = DhyveBackend::new();
        let info = b.info();
        assert_eq!(info.id, "dhyve");
        assert_eq!(info.display_name, "dhyve (experimental)");
        let what_it_has = Capabilities {
            multi_process: true,
            shared_start: true,
            ..Capabilities::default()
        };
        assert_eq!(info.capabilities, what_it_has);
        assert_eq!(info.limits.max_parallelism, Some(1));
        assert_eq!(info.limits.max_trial_seconds, Some(100));
        assert_eq!(info.version.binary_sha256, None);
        assert_eq!(DETERMINISM_CLASS, "unproven");
    }

    #[test]
    fn it_supports_only_process_targets_that_name_it() {
        let b = DhyveBackend::new();
        assert!(b.supports(&process(Some("dhyve"))));
        assert!(!b.supports(&process(None)));
        assert!(!b.supports(&process(Some("hermit"))));
    }

    #[test]
    fn replay_says_it_is_not_available_yet() {
        let b = DhyveBackend::new();
        let err = b.replay(&spec(), &Bundle::new(1, "b", vec![])).unwrap_err();
        assert!(matches!(err, EngineError::BackendUnavailable(m) if m.contains("`replay`")));
    }

    #[test]
    fn a_run_with_no_settings_says_which_setting_is_missing() {
        if std::env::var_os(crate::host::ENV_BHYVE).is_some() {
            return;
        }
        let err = DhyveBackend::new()
            .run(
                &spec(),
                &RunRequest::new("t", 1),
                Budget::default(),
                &mut |_| true,
            )
            .unwrap_err();
        let EngineError::Backend(m) = err else {
            panic!("not a backend error: {err}");
        };
        assert!(m.contains(crate::host::ENV_BHYVE), "{m}");
        assert!(
            m.contains("dhyve-write-env.sh") && m.contains(". FILE"),
            "{m}"
        );
        assert!(!m.contains("--"), "{m}");
    }

    #[test]
    fn what_it_cannot_do_yet_is_false() {
        let c = DhyveBackend::new().capabilities();
        assert!(!c.replay && !c.confirm && !c.shrink && !c.strict_verify);
        assert!(!c.snapshot_branch && !c.fault_injection);
    }

    #[test]
    fn the_probe_answers_without_panicking_on_this_machine() {
        let report = DhyveBackend::new().probe();
        assert_eq!(report.subject, "dhyve backend (experimental)");
        if std::env::consts::OS != "freebsd" {
            assert!(!report.is_ready());
            assert_eq!(report.rows.len(), 1);
        }
    }

    fn spec() -> TargetSpec {
        TargetSpec {
            name: "t".into(),
            description: String::new(),
            kind: process(Some("dhyve")),
            budget: Budget::default(),
        }
    }
}
