//! `hairspring.toml` parsing and validation.
use crate::crash_checks::{CrashChecks, NOT_MADE};
use crate::erased::Registry;
use crate::fault_config::{FaultChoice, Faults, RawFaults, NOT_CARRIED_OUT};
use crate::hermit_args::{is_passable_name, pass_through_active, ENGINE_OWNED_VARS};
use crate::scheduler::{check_hermit_args, Heuristic, SchedulerSpec};
use hairspring_core::point::BackendKind;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

#[path = "compose_target.rs"]
mod compose_target;
pub use compose_target::COMPOSE_BACKENDS;

pub const MAX_STEPS_CAP: u64 = 50_000_000;
/// Most trials one run may be asked for. The server also bounds the trial rows it stores for a run by it.
pub const MAX_TRIALS_CAP: u64 = 10_000;
/// Longest wall clock a run is held to unless its caller built the engine to allow more (see
/// [`crate::engine::Engine::with_wall_cap_secs`]). What a server uses unless it was started with another limit, and what
/// the MCP server of the command line uses.
pub const MAX_WALL_SECS_CAP: u64 = 600;
/// Longest wall clock that `hairspring test` allows a run on the caller's own machine, and that whoever starts a server
/// can allow its callers: one day.
pub const LOCAL_WALL_SECS_CAP: u64 = 86_400;
const MAX_NAME_LEN: usize = 64;
/// Most trials a process target may run at the same time.
pub const MAX_PARALLELISM: u32 = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Budget {
    pub max_steps: u64,
    pub max_trials: u64,
    pub wall_secs: u64,
}

impl Default for Budget {
    fn default() -> Self {
        Budget {
            max_steps: 200_000,
            max_trials: 200,
            wall_secs: 60,
        }
    }
}

impl Budget {
    /// Cap runaway values (for example from an API caller) at sane maxima.
    pub fn clamp(self) -> Budget {
        self.clamp_to(MAX_WALL_SECS_CAP)
    }

    /// [`Budget::clamp`] with the wall clock held to `wall_cap_secs` instead of [`MAX_WALL_SECS_CAP`].
    pub fn clamp_to(self, wall_cap_secs: u64) -> Budget {
        Budget {
            max_steps: self.max_steps.min(MAX_STEPS_CAP),
            max_trials: self.max_trials.min(MAX_TRIALS_CAP),
            wall_secs: self.wall_secs.min(wall_cap_secs),
        }
    }
}

// A few targets are read from a file and held for a run, so the size gap between the process variant and the others costs nothing;
// boxing its fields would only burden every caller that names them.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum TargetKind {
    Sim {
        sim: String,
        /// As for a process target. The results do not depend on it.
        #[serde(skip_serializing_if = "is_one")]
        parallelism: u32,
    },
    Process {
        command: Vec<String>,
        env: BTreeMap<String, String>,
        cwd: Option<String>,
        hermit_args: Vec<String>,
        /// Longest a single trial may run before it counts as a hang (default set by the backend).
        trial_timeout_secs: Option<u64>,
        /// How threads are scheduled; part of the target so bundles replay under the same strategy.
        scheduler: SchedulerSpec,
        /// Treat a trial that times out as a violation (for programs where a hang is the bug). Off by default:
        /// a timeout is then inconclusive, which is never reported as a pass.
        hang_is_violation: bool,
        /// Trials run at the same time (consecutive seeds in a batch); 1 runs them one by one.
        parallelism: u32,
        /// Under `--base-env=minimal` or `empty`, name the variables Hairspring sets (and the target's `env`) with
        /// `--env=NAME` so Hermit passes them to the guest. `false` is the behaviour before that existed.
        pass_env: bool,
        /// The backend that runs the target, by id. `None` means the default for process targets, Hermit, so every
        /// config written before the key existed means what it always did.
        #[serde(skip_serializing_if = "Option::is_none")]
        backend: Option<String>,
        /// The directory holding the program's Linux root filesystem, for the `dhyve` backend only. `None` for every
        /// other backend.
        #[serde(skip_serializing_if = "Option::is_none")]
        rootfs: Option<String>,
        /// The guest's memory in MiB, for the `dhyve` backend only. `None` means the default, [`DHYVE_DEFAULT_MEMORY_MIB`].
        #[serde(skip_serializing_if = "Option::is_none")]
        memory_mib: Option<u32>,
        /// The branch count at which the guest's fence ends a trial, for the `dhyve` backend only. `None` means the default,
        /// [`DHYVE_DEFAULT_BRANCH_LIMIT`].
        #[serde(skip_serializing_if = "Option::is_none")]
        branch_limit: Option<u64>,
        /// Where the guest is saved, for the `dhyve` backend only. `None` means [`CheckpointAt::Start`], what every target
        /// did before the key existed.
        #[serde(skip_serializing_if = "Option::is_none")]
        checkpoint_at: Option<CheckpointAt>,
        /// How long the program may take to say `ready`, in seconds, for the `dhyve` backend with `checkpoint_at = "ready"`
        /// only. `None` means [`DHYVE_DEFAULT_READY_TIMEOUT_SECS`].
        #[serde(skip_serializing_if = "Option::is_none")]
        ready_timeout_secs: Option<std::num::NonZeroU16>,
        /// Whether trials can be stopped at a chosen moment and other seeds run from there, for the `dhyve` backend only
        /// (experimental). Off by default: the program's guest is then the same, byte for byte, as before the key existed.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        branch_points: bool,
    },
    Wasm {
        module: String,
        /// As for a simulation.
        #[serde(skip_serializing_if = "is_one")]
        parallelism: u32,
    },
    /// A Docker Compose project in one file. Every seed starts from its services once they are ready. The numbers mean what
    /// they mean for a process target of the same backend.
    Compose {
        backend: String,
        /// The file that `hairspring compose pack` wrote.
        pack: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        memory_mib: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        branch_limit: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        trial_timeout_secs: Option<u64>,
        /// How long all the services together may take to be ready, in seconds.
        #[serde(skip_serializing_if = "Option::is_none")]
        ready_timeout_secs: Option<std::num::NonZeroU16>,
        /// As for a process target (experimental).
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        branch_points: bool,
        /// The faults that are put between the services (experimental); none unless asked for.
        #[serde(skip_serializing_if = "Option::is_none")]
        faults: Option<Faults>,
        /// Which crashes of a service count as findings (experimental); all of them unless switched off.
        #[serde(skip_serializing_if = "CrashChecks::is_default")]
        checks: CrashChecks,
    },
}

/// Where a `dhyve` target's guest is saved: when it has started (the default), or once the program has said it is ready.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CheckpointAt {
    #[default]
    Start,
    Ready,
}

/// How long a program that is saved once it is ready may take to say so, when the target names no time, and the least and most
/// it may name, in seconds.
pub const DHYVE_DEFAULT_READY_TIMEOUT_SECS: u64 = 900;
pub const DHYVE_MIN_READY_TIMEOUT_SECS: u64 = 1;
pub const DHYVE_MAX_READY_TIMEOUT_SECS: u64 = 3600;

/// The id of the experimental backend that runs a program from a root filesystem inside a virtual machine. It is not a
/// [`BackendKind`]: it records no identity, so no identity scheme names it.
pub const DHYVE_BACKEND_ID: &str = "dhyve";
/// How long a trial of the `dhyve` backend may run when its target does not say, in seconds, and the most a target may ask for. More
/// than the former also needs the operator of the machine to allow it, which the backend checks when a run starts: the file is read
/// on machines that run nothing too.
pub const DHYVE_DEFAULT_TRIAL_SECS: u64 = 100;
pub const DHYVE_MAX_TRIAL_SECS: u64 = 600;
/// The guest memory of a `dhyve` target that names none, and the least and most it may name, in MiB. The step is the unit the
/// guest's memory map is built in. The most is what `bhyve` puts in one block below its device area (`VM_LOWMEM_LIMIT`, 3 GiB);
/// anything above would be a second block, which nothing here has been tried with.
pub const DHYVE_DEFAULT_MEMORY_MIB: u32 = 256;
pub const DHYVE_MIN_MEMORY_MIB: u32 = DHYVE_DEFAULT_MEMORY_MIB;
pub const DHYVE_MAX_MEMORY_MIB: u32 = 3072;
pub const DHYVE_MEMORY_STEP_MIB: u32 = 64;
/// The branch limit of a `dhyve` target that names none, and the least and most it may name. The most is 2^32: the kernel module counts down
/// branches in a 32-bit counter (see `docs/experimental-dhyve-backend.md`).
pub const DHYVE_DEFAULT_BRANCH_LIMIT: u64 = 4_000_000_000;
pub const DHYVE_MIN_BRANCH_LIMIT: u64 = 1_000_000_000;
pub const DHYVE_MAX_BRANCH_LIMIT: u64 = 4_294_967_296;

/// The backends that can run a `process` target, by id. A config may name one of these as `backend`.
pub const PROCESS_BACKENDS: [&str; 2] = [BackendKind::Hermit.as_str(), DHYVE_BACKEND_ID];

/// The backend a process target uses when its config names none.
pub const DEFAULT_PROCESS_BACKEND: BackendKind = BackendKind::Hermit;

impl TargetSpec {
    /// The same target with the faults that `choice` asks for in place of those in the config.
    pub fn with_faults(&self, choice: &FaultChoice) -> Result<TargetSpec, ConfigError> {
        let kind = compose_target::with_faults(&self.kind, choice)
            .map_err(|why| ConfigError::Invalid(format!("target `{}`: {why}", self.name)))?;
        Ok(TargetSpec {
            kind,
            ..self.clone()
        })
    }
}

impl TargetKind {
    /// The faults put between the services of the target, if any.
    pub fn faults(&self) -> Option<&Faults> {
        match self {
            TargetKind::Compose { faults, .. } => faults.as_ref(),
            _ => None,
        }
    }

    /// Which crashes of a service count as findings. Only a compose target has them.
    pub fn checks(&self) -> CrashChecks {
        match self {
            TargetKind::Compose { checks, .. } => *checks,
            _ => CrashChecks::default(),
        }
    }

    /// Where this target's guest is saved. Only a `dhyve` target can say `Ready`.
    pub fn checkpoint_at(&self) -> CheckpointAt {
        match self {
            TargetKind::Process { checkpoint_at, .. } => checkpoint_at.unwrap_or_default(),
            TargetKind::Compose { .. } => CheckpointAt::Ready,
            _ => CheckpointAt::Start,
        }
    }

    /// How many trials of a run go on at the same time.
    pub fn parallelism(&self) -> u32 {
        match self {
            TargetKind::Process { parallelism, .. }
            | TargetKind::Sim { parallelism, .. }
            | TargetKind::Wasm { parallelism, .. } => *parallelism,
            // Several seeds at once is a setting of the host there.
            TargetKind::Compose { .. } => 1,
        }
    }

    /// Whether a trial of this target can be branched from.
    pub fn branch_points(&self) -> bool {
        matches!(
            self,
            TargetKind::Process {
                branch_points: true,
                ..
            } | TargetKind::Compose {
                branch_points: true,
                ..
            }
        )
    }

    /// The seconds a program (or the services of a compose target) saved once it is ready has to say so.
    pub fn ready_timeout_secs(&self) -> u64 {
        match self {
            TargetKind::Process {
                ready_timeout_secs, ..
            }
            | TargetKind::Compose {
                ready_timeout_secs, ..
            } => {
                ready_timeout_secs.map_or(DHYVE_DEFAULT_READY_TIMEOUT_SECS, |s| u64::from(s.get()))
            }
            _ => DHYVE_DEFAULT_READY_TIMEOUT_SECS,
        }
    }

    /// The id of the backend that runs this kind of target: the one the config names, or the kind's default.
    pub fn backend_id(&self) -> &str {
        match self {
            TargetKind::Sim { .. } => BackendKind::Sim.as_str(),
            TargetKind::Wasm { .. } => BackendKind::Wasm.as_str(),
            TargetKind::Process { backend, .. } => backend
                .as_deref()
                .unwrap_or(DEFAULT_PROCESS_BACKEND.as_str()),
            TargetKind::Compose { backend, .. } => backend,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            TargetKind::Sim { .. } => "sim",
            TargetKind::Process { .. } => "process",
            TargetKind::Wasm { .. } => "wasm",
            TargetKind::Compose { .. } => "compose",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TargetSpec {
    pub name: String,
    pub description: String,
    #[serde(flatten)]
    pub kind: TargetKind,
    pub budget: Budget,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Config {
    pub targets: BTreeMap<String, TargetSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    Parse(String),
    Invalid(String),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::Parse(m) => write!(f, "config parse error: {m}"),
            ConfigError::Invalid(m) => write!(f, "invalid config: {m}"),
        }
    }
}

impl std::error::Error for ConfigError {}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum RawKind {
    Sim,
    Process,
    Wasm,
    Compose,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTarget {
    kind: RawKind,
    description: Option<String>,
    sim: Option<String>,
    command: Option<Vec<String>>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    cwd: Option<String>,
    #[serde(default)]
    hermit_args: Vec<String>,
    trial_timeout_secs: Option<u64>,
    heuristic: Option<Heuristic>,
    sticky_permille: Option<u16>,
    #[serde(default)]
    chaos: bool,
    max_timeslice_ns: Option<u64>,
    skid_margin: Option<u32>,
    hang_is_violation: Option<bool>,
    parallelism: Option<u32>,
    pass_env: Option<bool>,
    backend: Option<String>,
    rootfs: Option<String>,
    memory_mib: Option<u32>,
    branch_limit: Option<u64>,
    checkpoint_at: Option<String>,
    ready_timeout_secs: Option<u64>,
    faults: Option<RawFaults>,
    checks: Option<CrashChecks>,
    branch_points: Option<bool>,
    module: Option<String>,
    pack: Option<String>,
    #[serde(default)]
    budget: Budget,
}

impl RawTarget {
    fn scheduler(&self) -> SchedulerSpec {
        SchedulerSpec {
            heuristic: self.heuristic,
            sticky_permille: self.sticky_permille,
            chaos: self.chaos,
            max_timeslice_ns: self.max_timeslice_ns,
            skid_margin: self.skid_margin,
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    #[serde(default)]
    target: BTreeMap<String, RawTarget>,
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME_LEN
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// What the target's `env` may name. A variable the engine owns is refused whatever the base environment. A name
/// Hermit cannot pass is refused only when Hairspring would pass it: the message does not repeat the key.
fn check_env(
    target: &str,
    env: &BTreeMap<String, String>,
    hermit_args: &[String],
    pass_env: bool,
) -> Result<(), ConfigError> {
    if let Some(owned) = ENGINE_OWNED_VARS.iter().find(|v| env.contains_key(**v)) {
        return Err(ConfigError::Invalid(format!(
            "target `{target}`: `env` must not contain `{owned}`: Hairspring sets it for the guest"
        )));
    }
    let refused =
        pass_through_active(hermit_args, pass_env) && env.keys().any(|key| !is_passable_name(key));
    if refused {
        return Err(ConfigError::Invalid(format!(
            "target `{target}`: an `env` key cannot be passed to the guest by Hermit (names must be printable ASCII without '='); rename it or set pass_env = false"
        )));
    }
    Ok(())
}

/// The `backend` key of a process target. Only an id that can run process targets is accepted, and the message never
/// repeats the value, which is text from a file.
fn process_backend(target: &str, backend: Option<String>) -> Result<Option<String>, ConfigError> {
    let Some(id) = backend else {
        return Ok(None);
    };
    if PROCESS_BACKENDS.contains(&id.as_str()) {
        return Ok(Some(id));
    }
    Err(ConfigError::Invalid(format!(
        "target `{target}`: unknown `backend` for a process target; known: {}",
        PROCESS_BACKENDS.join(", ")
    )))
}

/// What a target of the `dhyve` backend needs and does not take. The keys that only Hermit reads are refused rather than
/// ignored, so a config never says something the run does not do. Messages never repeat a value from the file.
fn check_dhyve(name: &str, raw: &RawTarget, scheduler: &SchedulerSpec) -> Result<(), ConfigError> {
    let refuse = |why: &str| Err(ConfigError::Invalid(format!("target `{name}`: {why}")));
    if raw.rootfs.as_deref().is_none_or(str::is_empty) {
        return refuse("the `dhyve` backend needs `rootfs`, the directory that holds the program's root filesystem");
    }
    if raw
        .command
        .as_ref()
        .and_then(|c| c.first())
        .is_some_and(|program| !program.starts_with('/'))
    {
        return refuse("the `dhyve` backend needs the first item of `command` to be an absolute path in the guest");
    }
    if raw.parallelism.is_some_and(|n| n > 1) {
        return refuse("`parallelism` is not used by the `dhyve` backend, so it must be 1");
    }
    let hermit_only = !raw.hermit_args.is_empty()
        || !scheduler.is_default()
        || raw.pass_env.is_some()
        || raw.hang_is_violation.is_some();
    if hermit_only {
        return refuse("`hermit_args`, scheduler options, `pass_env` and `hang_is_violation` are not used by the `dhyve` backend");
    }
    check_memory(name, raw.memory_mib)?;
    check_branch_limit(name, raw.branch_limit)?;
    check_trial_timeout(name, raw.trial_timeout_secs)
}

fn check_memory(target: &str, mib: Option<u32>) -> Result<(), ConfigError> {
    let is_valid = |mib: u32| {
        (DHYVE_MIN_MEMORY_MIB..=DHYVE_MAX_MEMORY_MIB).contains(&mib)
            && mib.is_multiple_of(DHYVE_MEMORY_STEP_MIB)
    };
    if mib.is_none_or(is_valid) {
        return Ok(());
    }
    Err(ConfigError::Invalid(format!(
        "target `{target}`: `memory_mib` must be a multiple of {DHYVE_MEMORY_STEP_MIB} from {DHYVE_MIN_MEMORY_MIB} to {DHYVE_MAX_MEMORY_MIB}"
    )))
}

fn check_branch_limit(target: &str, limit: Option<u64>) -> Result<(), ConfigError> {
    if limit.is_none_or(|n| (DHYVE_MIN_BRANCH_LIMIT..=DHYVE_MAX_BRANCH_LIMIT).contains(&n)) {
        return Ok(());
    }
    Err(ConfigError::Invalid(format!(
        "target `{target}`: `branch_limit` must be from {DHYVE_MIN_BRANCH_LIMIT} to {DHYVE_MAX_BRANCH_LIMIT} (the default is {DHYVE_DEFAULT_BRANCH_LIMIT})"
    )))
}

fn check_trial_timeout(target: &str, secs: Option<u64>) -> Result<(), ConfigError> {
    if secs.is_none_or(|secs| secs <= DHYVE_MAX_TRIAL_SECS) {
        return Ok(());
    }
    Err(ConfigError::Invalid(format!(
        "target `{target}`: `trial_timeout_secs` for the `dhyve` backend may be at most {DHYVE_MAX_TRIAL_SECS}, and above {DHYVE_DEFAULT_TRIAL_SECS} the operator of the machine has to allow it"
    )))
}

/// The `checkpoint_at` key: `"start"` or `"ready"`. The message never repeats the value, which is text from a file.
fn checkpoint_at_of(target: &str, text: Option<&str>) -> Result<Option<CheckpointAt>, ConfigError> {
    match text {
        None => Ok(None),
        Some("start") => Ok(Some(CheckpointAt::Start)),
        Some("ready") => Ok(Some(CheckpointAt::Ready)),
        Some(_) => Err(ConfigError::Invalid(format!(
            "target `{target}`: `checkpoint_at` must be \"start\" (save the guest when it has started) or \"ready\" (save it once the program says it is ready)"
        ))),
    }
}

/// `ready_timeout_secs` is the time the program has to say `ready`, so it means nothing, and is refused, without that mode.
fn check_ready_timeout(
    target: &str,
    at: Option<CheckpointAt>,
    secs: Option<u64>,
) -> Result<(), ConfigError> {
    if secs.is_some() && at != Some(CheckpointAt::Ready) {
        return Err(ConfigError::Invalid(format!(
            "target `{target}`: `ready_timeout_secs` is the time the program has to say `ready`, so it is only valid with checkpoint_at = \"ready\""
        )));
    }
    check_ready_timeout_bounds(target, secs)
}

fn check_ready_timeout_bounds(target: &str, secs: Option<u64>) -> Result<(), ConfigError> {
    let bounds = DHYVE_MIN_READY_TIMEOUT_SECS..=DHYVE_MAX_READY_TIMEOUT_SECS;
    if secs.is_none_or(|secs| bounds.contains(&secs)) {
        return Ok(());
    }
    Err(ConfigError::Invalid(format!(
        "target `{target}`: `ready_timeout_secs` must be from {DHYVE_MIN_READY_TIMEOUT_SECS} to {DHYVE_MAX_READY_TIMEOUT_SECS} (the default is {DHYVE_DEFAULT_READY_TIMEOUT_SECS})"
    )))
}

/// The `faults` table of a target that nothing carries faults out for: a mistake in it is said first, and a right one is refused.
fn check_faults(target: &str, faults: Option<&RawFaults>) -> Result<(), ConfigError> {
    let Some(faults) = faults else {
        return Ok(());
    };
    let why = match faults.settings() {
        Err(mistake) => mistake,
        Ok(_) => NOT_CARRIED_OUT.to_string(),
    };
    Err(ConfigError::Invalid(format!("target `{target}`: {why}")))
}

/// `branch_points` needs the launcher that runs a program from its own root filesystem inside the virtual machine.
fn check_branch_points(target: &str, raw: &RawTarget) -> Result<(), ConfigError> {
    let refuse = |what: &str| {
        Err(ConfigError::Invalid(format!(
            "target `{target}`: `branch_points` {what}"
        )))
    };
    match raw.branch_points {
        None => Ok(()),
        Some(_) if raw.backend.as_deref() != Some(DHYVE_BACKEND_ID) => refuse(&format!(
            "is only valid with kind = \"process\" and backend = \"{DHYVE_BACKEND_ID}\""
        )),
        Some(true) if raw.rootfs.is_none() => refuse("needs `rootfs`"),
        Some(_) => Ok(()),
    }
}

fn is_one(n: &u32) -> bool {
    *n == 1
}

fn bad_parallelism(name: &str) -> ConfigError {
    ConfigError::Invalid(format!(
        "target `{name}`: `parallelism` must be 1-{MAX_PARALLELISM}"
    ))
}

fn convert(name: String, raw: RawTarget) -> Result<TargetSpec, ConfigError> {
    if !valid_name(&name) {
        return Err(ConfigError::Invalid(format!(
            "target name `{name}` must be 1-{MAX_NAME_LEN} chars of [A-Za-z0-9_.-]"
        )));
    }
    if matches!(raw.kind, RawKind::Compose) {
        return Ok(TargetSpec {
            description: raw.description.clone().unwrap_or_default(),
            budget: raw.budget,
            kind: compose_target::convert(&name, raw)?,
            name,
        });
    }
    if raw.pack.is_some() {
        return Err(ConfigError::Invalid(format!(
            "target `{name}`: `pack` is only valid for kind = \"compose\""
        )));
    }
    check_faults(&name, raw.faults.as_ref())?;
    if raw.checks.is_some() {
        return Err(ConfigError::Invalid(format!("target `{name}`: {NOT_MADE}")));
    }
    let missing = |what: &str| ConfigError::Invalid(format!("target `{name}` requires `{what}`"));
    let scheduler = raw.scheduler();
    if !matches!(raw.kind, RawKind::Process)
        && (!scheduler.is_default() || raw.hang_is_violation.is_some() || raw.pass_env.is_some())
    {
        return Err(ConfigError::Invalid(format!(
            "target `{name}`: scheduler options (heuristic, chaos, ...), hang_is_violation and pass_env are only valid for kind = \"process\""
        )));
    }
    if !matches!(raw.kind, RawKind::Process) && raw.backend.is_some() {
        return Err(ConfigError::Invalid(format!(
            "target `{name}`: `backend` is only valid for kind = \"process\""
        )));
    }
    if !matches!(raw.kind, RawKind::Process) && raw.rootfs.is_some() {
        return Err(ConfigError::Invalid(format!(
            "target `{name}`: `rootfs` is only valid for kind = \"process\""
        )));
    }
    if !matches!(raw.kind, RawKind::Process)
        && (raw.memory_mib.is_some() || raw.branch_limit.is_some())
    {
        return Err(ConfigError::Invalid(format!(
            "target `{name}`: `memory_mib` and `branch_limit` are only valid for kind = \"process\""
        )));
    }
    if !matches!(raw.kind, RawKind::Process)
        && (raw.checkpoint_at.is_some() || raw.ready_timeout_secs.is_some())
    {
        return Err(ConfigError::Invalid(format!(
            "target `{name}`: `checkpoint_at` and `ready_timeout_secs` are only valid for kind = \"process\""
        )));
    }
    check_branch_points(&name, &raw)?;
    let parallelism = raw.parallelism.unwrap_or(1);
    let in_range = (1..=MAX_PARALLELISM).contains(&parallelism);
    if matches!(raw.kind, RawKind::Sim | RawKind::Wasm) && !in_range {
        return Err(bad_parallelism(&name));
    }
    let kind = match raw.kind {
        RawKind::Sim => TargetKind::Sim {
            sim: raw
                .sim
                .filter(|s| !s.is_empty())
                .ok_or_else(|| missing("sim"))?,
            parallelism,
        },
        RawKind::Process => {
            let backend = process_backend(&name, raw.backend.clone())?;
            if backend.as_deref() == Some(DHYVE_BACKEND_ID) {
                check_dhyve(&name, &raw, &scheduler)?;
            } else if raw.rootfs.is_some() {
                return Err(ConfigError::Invalid(format!(
                    "target `{name}`: `rootfs` is only valid with backend = \"{DHYVE_BACKEND_ID}\""
                )));
            } else if raw.memory_mib.is_some() || raw.branch_limit.is_some() {
                return Err(ConfigError::Invalid(format!(
                    "target `{name}`: `memory_mib` and `branch_limit` are only valid with backend = \"{DHYVE_BACKEND_ID}\""
                )));
            } else if raw.checkpoint_at.is_some() || raw.ready_timeout_secs.is_some() {
                return Err(ConfigError::Invalid(format!(
                    "target `{name}`: `checkpoint_at` and `ready_timeout_secs` are only valid with backend = \"{DHYVE_BACKEND_ID}\""
                )));
            }
            let checkpoint_at = checkpoint_at_of(&name, raw.checkpoint_at.as_deref())?;
            check_ready_timeout(&name, checkpoint_at, raw.ready_timeout_secs)?;
            let command = raw
                .command
                .filter(|c| !c.is_empty() && !c[0].is_empty())
                .ok_or_else(|| missing("command"))?;
            scheduler
                .validate()
                .and_then(|()| check_hermit_args(&raw.hermit_args))
                .map_err(|m| ConfigError::Invalid(format!("target `{name}`: {m}")))?;
            let pass_env = raw.pass_env.unwrap_or(true);
            check_env(&name, &raw.env, &raw.hermit_args, pass_env)?;
            if !in_range {
                return Err(bad_parallelism(&name));
            }
            TargetKind::Process {
                command,
                env: raw.env,
                cwd: raw.cwd,
                hermit_args: raw.hermit_args,
                trial_timeout_secs: raw.trial_timeout_secs,
                scheduler,
                hang_is_violation: raw.hang_is_violation.unwrap_or(false),
                parallelism,
                pass_env,
                backend,
                rootfs: raw.rootfs,
                memory_mib: raw.memory_mib,
                branch_limit: raw.branch_limit,
                checkpoint_at,
                // Checked above to be from 1 to 3600, so it fits.
                ready_timeout_secs: raw
                    .ready_timeout_secs
                    .and_then(|s| u16::try_from(s).ok())
                    .and_then(std::num::NonZeroU16::new),
                branch_points: raw.branch_points.unwrap_or(false),
            }
        }
        RawKind::Wasm => TargetKind::Wasm {
            module: raw
                .module
                .filter(|s| !s.is_empty())
                .ok_or_else(|| missing("module"))?,
            parallelism,
        },
        // Turned into its target above.
        RawKind::Compose => return Err(missing("pack")),
    };
    Ok(TargetSpec {
        description: raw.description.unwrap_or_default(),
        name,
        kind,
        budget: raw.budget,
    })
}

impl Config {
    pub fn parse(text: &str) -> Result<Config, ConfigError> {
        let raw: RawConfig = toml::from_str(text).map_err(|e| ConfigError::Parse(e.to_string()))?;
        let targets = raw
            .target
            .into_iter()
            .map(|(name, t)| convert(name.clone(), t).map(|spec| (name, spec)))
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        Ok(Config { targets })
    }

    /// One sim target per registry entry, named after it.
    pub fn from_registry(registry: &Registry) -> Config {
        Config::default().with_registry_defaults(registry)
    }

    /// Adds sim targets for registry entries that this config does not already define.
    pub fn with_registry_defaults(self, registry: &Registry) -> Config {
        let mut targets = self.targets;
        for name in registry.names() {
            targets.entry(name.clone()).or_insert_with(|| TargetSpec {
                description: registry.description(&name).unwrap_or_default(),
                kind: TargetKind::Sim {
                    sim: name.clone(),
                    parallelism: 1,
                },
                budget: Budget::default(),
                name,
            });
        }
        Config { targets }
    }
}
