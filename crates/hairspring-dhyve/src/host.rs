//! Where the pinned programs and the state directory are on this host, and the limits the run path works within.
use crate::session::TICK_EVERY;
use crate::shape::VmShape;
use crate::vmname::Stamp;
use hairspring_engine::config::{DHYVE_DEFAULT_TRIAL_SECS, DHYVE_MAX_TRIAL_SECS};
use std::path::PathBuf;
use std::time::Duration;

/// Environment variable names. The first two are shared with the machine check.
pub const ENV_BHYVE: &str = "HAIRSPRING_DHYVE_BHYVE";
pub const ENV_BHYVECTL: &str = "HAIRSPRING_DHYVE_BHYVECTL";
/// Only a build with the stand-in VM programs reads these two: the device and the directory are fixed on a real host.
pub const ENV_VMMCTL: &str = "HAIRSPRING_DHYVE_VMMCTL";
pub const ENV_RUN_DIR: &str = "HAIRSPRING_DHYVE_RUN_DIR";
pub const ENV_VMM_DIR: &str = "HAIRSPRING_DHYVE_VMM_DIR";
/// A setting that used to exist and is refused now, with what to do about it. The backend no longer uses `sudo`.
pub const REMOVED_SETTINGS: [(&str, &str); 1] = [(
    "HAIRSPRING_DHYVE_SUDO",
    concat!(
        "the dhyve backend no longer runs anything through sudo: remove HAIRSPRING_DHYVE_SUDO, and set the host up (",
        crate::access::doctor_pointer!(),
        ")"
    ),
)];
pub const ENV_LIB: &str = "HAIRSPRING_DHYVE_LIB";
pub const ENV_STATE: &str = "HAIRSPRING_DHYVE_STATE";
pub const ENV_KERNEL: &str = "HAIRSPRING_DHYVE_KERNEL";
pub const ENV_INITRD: &str = "HAIRSPRING_DHYVE_INITRD";
/// The guest image for Compose projects (experimental). Only a target of that kind needs it.
pub const ENV_COMPOSE_INITRD: &str = "HAIRSPRING_DHYVE_COMPOSE_INITRD";
pub const ENV_STAMP: &str = "HAIRSPRING_DHYVE_STAMP";
pub const ENV_CORE: &str = "HAIRSPRING_DHYVE_CORE";
/// How many saves to keep for later runs of the same input, 0 to [`MAX_KEEP_SAVES`]. Not set: none.
pub const ENV_KEEP_SAVES: &str = "HAIRSPRING_DHYVE_KEEP_SAVES";
/// A save is as big as the guest's memory, so a mistyped number must not fill the disk.
pub const MAX_KEEP_SAVES: u32 = 16;
/// How many seeds run at once, 1 to [`MAX_SEEDS_AT_ONCE`]. Not set: one.
pub const ENV_SEEDS_AT_ONCE: &str = "HAIRSPRING_DHYVE_SEEDS_AT_ONCE";
/// One VM for each core that a VM may be given: two guests never share a core, and core 0 is left to the host.
pub const MAX_SEEDS_AT_ONCE: u32 = ALLOWED_CORES.len() as u32;
/// The longest trial a target may ask for on this machine, in seconds: [`DHYVE_DEFAULT_TRIAL_SECS`] to [`DHYVE_MAX_TRIAL_SECS`].
/// Not set: the former. A hung program holds the machine for as long, so it is for the machine's operator to say, not for a target.
pub const ENV_MAX_TRIAL_SECS: &str = "HAIRSPRING_DHYVE_MAX_TRIAL_SECS";
pub const ENV_PIN_BHYVE: &str = "HAIRSPRING_DHYVE_PIN_BHYVE";
pub const ENV_PIN_BHYVECTL: &str = "HAIRSPRING_DHYVE_PIN_BHYVECTL";
pub const ENV_PIN_LIB: &str = "HAIRSPRING_DHYVE_PIN_LIB";

/// The pinned absolute path of `env`, which clears the environment of the VM programs.
pub const ENV_PROGRAM: &str = "/usr/bin/env";
/// The pinned absolute paths of the other programs the backend itself names.
pub const CPUSET_PROGRAM: &str = "/usr/bin/cpuset";
pub const KLDSTAT_PROGRAM: &str = "/sbin/kldstat";
/// The host cores a VM may be pinned to: the process by `cpuset -l`, the guest's processor by `-p`.
pub const ALLOWED_CORES: [u32; 3] = [1, 2, 3];
/// The core every VM is pinned to unless the settings say another.
pub const DEFAULT_CORE: u32 = 1;
/// The device that lets an account create VMs, and the directory each VM leaves its socket in.
pub const VMMCTL_DEVICE: &str = "/dev/vmmctl";
pub const BHYVE_RUN_DIR: &str = "/var/run/bhyve";
/// The directory with one entry for each VM that exists, running or not.
pub const VMM_DIR: &str = "/dev/vmm";

/// SHA-256 pins for the programs and the library directory. A pin that is set is checked before the first spawn.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pins {
    pub bhyve: Option<String>,
    pub bhyvectl: Option<String>,
    /// SHA-256 of the manifest of the library directory: one `<sha256>  <name>` line per file, sorted by name.
    pub lib_manifest: Option<String>,
}

/// Where everything this backend runs is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostConfig {
    /// Clears the environment of the VM programs, which run as the user that runs Hairspring.
    pub env: PathBuf,
    pub bhyve: PathBuf,
    pub bhyvectl: PathBuf,
    /// The directory the two VM programs load their libraries from.
    pub lib_dir: PathBuf,
    /// Lock, stamp counter, checkpoints and per-trial files.
    pub state_dir: PathBuf,
    pub kernel: PathBuf,
    pub initrd: PathBuf,
    /// The guest image that a Compose project's files are added to, when the settings name one.
    pub compose_initrd: Option<PathBuf>,
    /// `kldstat`, which says whether the `vmm` module is loaded.
    pub kldstat: PathBuf,
    pub cpuset: PathBuf,
    /// The device an account must be able to open to create VMs.
    pub vmmctl: PathBuf,
    /// Where each VM leaves a socket named for it. It must belong to this account and be private to it.
    pub run_dir: PathBuf,
    /// The directory with an entry named for each VM that exists: a VM is gone when its name is not there.
    pub vmm_dir: PathBuf,
    /// The host core every VM is pinned to, its process and the guest's processor; one of [`ALLOWED_CORES`].
    pub core: u32,
    /// The stamp of the session, when the settings give one. Run numbers then come from `r01` under it; with none, a
    /// stamp is taken from the counter for each prepare.
    pub session_stamp: Option<Stamp>,
    pub pins: Pins,
    /// Refuse a `bhyve` or `bhyvectl` that is a symbolic link.
    pub require_regular_files: bool,
    /// The memory and the branch limit of the VMs a session starts: what the target asked for, or the defaults.
    pub shape: VmShape,
    /// How many saves are kept for later runs of the same input; 0, the default, keeps none.
    pub keep_saves: u32,
    /// How many seeds run at once; 1, the default, is one after another.
    pub seeds_at_once: u32,
    /// The longest trial a target may ask for on this machine, in seconds.
    pub max_trial_secs: u64,
}

/// A required setting that is missing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingSetting(pub &'static str);

/// Why the settings cannot be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingError {
    Missing(MissingSetting),
    /// A setting that no longer exists is set: its name and what to do.
    Removed(&'static str, &'static str),
}

impl std::fmt::Display for SettingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SettingError::Missing(m) => m.fmt(f),
            SettingError::Removed(_, advice) => f.write_str(advice),
        }
    }
}

impl std::error::Error for SettingError {}

impl From<MissingSetting> for SettingError {
    fn from(m: MissingSetting) -> SettingError {
        SettingError::Missing(m)
    }
}

impl std::fmt::Display for MissingSetting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} is not set or is not usable", self.0)
    }
}

impl std::error::Error for MissingSetting {}

impl HostConfig {
    /// Settings with every optional part at its default: the pinned programs, core 1, no stamp, no pins, and symbolic
    /// links refused.
    pub fn new(
        bhyve: PathBuf,
        bhyvectl: PathBuf,
        lib_dir: PathBuf,
        state_dir: PathBuf,
        kernel: PathBuf,
        initrd: PathBuf,
    ) -> HostConfig {
        HostConfig {
            env: PathBuf::from(ENV_PROGRAM),
            bhyve,
            bhyvectl,
            lib_dir,
            state_dir,
            kernel,
            initrd,
            compose_initrd: None,
            kldstat: PathBuf::from(KLDSTAT_PROGRAM),
            cpuset: PathBuf::from(CPUSET_PROGRAM),
            vmmctl: PathBuf::from(VMMCTL_DEVICE),
            run_dir: PathBuf::from(BHYVE_RUN_DIR),
            vmm_dir: PathBuf::from(VMM_DIR),
            core: DEFAULT_CORE,
            session_stamp: None,
            pins: Pins::default(),
            require_regular_files: true,
            shape: VmShape::default(),
            keep_saves: 0,
            seeds_at_once: 1,
            max_trial_secs: DHYVE_DEFAULT_TRIAL_SECS,
        }
    }

    /// The cores of the VMs that run at once, in the order of their seeds: this host's own core first, so that a seed that runs
    /// alone has the core it has without the setting, then the others that a VM may be given.
    pub(crate) fn cores(&self) -> impl Iterator<Item = u32> + '_ {
        let others = ALLOWED_CORES.into_iter().filter(|c| *c != self.core);
        std::iter::once(self.core).chain(others)
    }

    /// The same settings for a VM of `shape`.
    pub fn with_shape(self, shape: VmShape) -> HostConfig {
        HostConfig { shape, ..self }
    }

    /// Refuses trials of `secs` seconds when this machine's operator has not allowed them. A longer limit is never cut short instead: a
    /// trial that ends sooner than was asked for would be taken for one that hangs. `whose` says who wants them.
    pub(crate) fn allows_trials_of(&self, secs: u64, whose: &str) -> Result<(), String> {
        if secs <= self.max_trial_secs {
            return Ok(());
        }
        Err(format!(
            "{whose} trials of up to {secs} seconds (`trial_timeout_secs`), and this machine allows at most {}; nothing was run. The machine's operator can allow up to {DHYVE_MAX_TRIAL_SECS} with {ENV_MAX_TRIAL_SECS}",
            self.max_trial_secs
        ))
    }

    /// Reads the settings from the environment. The six paths have no default.
    pub fn from_env() -> Result<HostConfig, SettingError> {
        Self::from_lookup(|name| std::env::var_os(name).filter(|v| !v.is_empty()))
    }

    pub fn from_lookup<F: Fn(&str) -> Option<std::ffi::OsString>>(
        lookup: F,
    ) -> Result<HostConfig, SettingError> {
        if let Some((name, advice)) = REMOVED_SETTINGS.iter().find(|(n, _)| lookup(n).is_some()) {
            return Err(SettingError::Removed(name, advice));
        }
        let need = |name: &'static str| lookup(name).map(PathBuf::from).ok_or(MissingSetting(name));
        let text = |name: &'static str| lookup(name).and_then(|v| v.into_string().ok());
        let mut host = HostConfig::new(
            need(ENV_BHYVE)?,
            need(ENV_BHYVECTL)?,
            need(ENV_LIB)?,
            need(ENV_STATE)?,
            need(ENV_KERNEL)?,
            need(ENV_INITRD)?,
        );
        host.compose_initrd = lookup(ENV_COMPOSE_INITRD).map(PathBuf::from);
        // The programs and paths are pinned. Only a build with the stand-in VM programs may be told others.
        if cfg!(feature = "fake-vmm") {
            if let Some(vmmctl) = lookup(ENV_VMMCTL) {
                host.vmmctl = PathBuf::from(vmmctl);
            }
            if let Some(run_dir) = lookup(ENV_RUN_DIR) {
                host.run_dir = PathBuf::from(run_dir);
            }
            if let Some(vmm_dir) = lookup(ENV_VMM_DIR) {
                host.vmm_dir = PathBuf::from(vmm_dir);
            }
            if let Some(env) = lookup("HAIRSPRING_DHYVE_ENV") {
                host.env = PathBuf::from(env);
            }
            if let Some(kldstat) = lookup("HAIRSPRING_DHYVE_KLDSTAT") {
                host.kldstat = PathBuf::from(kldstat);
            }
            if let Some(cpuset) = lookup("HAIRSPRING_DHYVE_CPUSET") {
                host.cpuset = PathBuf::from(cpuset);
            }
            host.require_regular_files = false;
        }
        host.session_stamp = text(ENV_STAMP)
            .map(|t| Stamp::parse(&t).map_err(|_| MissingSetting(ENV_STAMP)))
            .transpose()?;
        if let Some(core) = text(ENV_CORE) {
            host.core = core
                .parse()
                .ok()
                .filter(|c| ALLOWED_CORES.contains(c))
                .ok_or(MissingSetting(ENV_CORE))?;
        }
        if let Some(saves) = text(ENV_KEEP_SAVES) {
            host.keep_saves = saves
                .parse()
                .ok()
                .filter(|n| *n <= MAX_KEEP_SAVES)
                .ok_or(MissingSetting(ENV_KEEP_SAVES))?;
        }
        if let Some(seeds) = text(ENV_SEEDS_AT_ONCE) {
            host.seeds_at_once = seeds
                .parse()
                .ok()
                .filter(|n| (1..=MAX_SEEDS_AT_ONCE).contains(n))
                .ok_or(MissingSetting(ENV_SEEDS_AT_ONCE))?;
        }
        host.max_trial_secs = max_trial_secs_of(text(ENV_MAX_TRIAL_SECS))?;
        host.pins = Pins {
            bhyve: text(ENV_PIN_BHYVE),
            bhyvectl: text(ENV_PIN_BHYVECTL),
            lib_manifest: text(ENV_PIN_LIB),
        };
        Ok(host)
    }
}

/// The setting as it was written, or the default when there is none.
fn max_trial_secs_of(text: Option<String>) -> Result<u64, MissingSetting> {
    let Some(text) = text else {
        return Ok(DHYVE_DEFAULT_TRIAL_SECS);
    };
    text.parse()
        .ok()
        .filter(|secs| (DHYVE_DEFAULT_TRIAL_SECS..=DHYVE_MAX_TRIAL_SECS).contains(secs))
        .ok_or(MissingSetting(ENV_MAX_TRIAL_SECS))
}

/// What this machine allows, for a listing: read without the other settings, which a machine that runs nothing does not have. A
/// value that no run would accept allows nothing more than the default.
pub(crate) fn max_trial_secs_from_env() -> u64 {
    max_trial_secs_of(
        std::env::var(ENV_MAX_TRIAL_SECS)
            .ok()
            .filter(|v| !v.is_empty()),
    )
    .unwrap_or(DHYVE_DEFAULT_TRIAL_SECS)
}

/// The waits and bounds of the run path. Tests use shorter ones; [`Timings::standard`] is what a host session uses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Timings {
    /// How long bhyve has to connect to the control socket.
    pub connect_wait: Duration,
    /// The whole of a prepare, from the start of the first boot to the exit after the shutdown command.
    pub prepare_cap: Duration,
    /// How long the three checkpoint files may take to appear and settle.
    pub checkpoint_wait: Duration,
    pub checkpoint_read_every: Duration,
    pub checkpoint_stable_gap: Duration,
    /// How long after RESUME the first log line that shows it was taken may take.
    pub resume_limit: Duration,
    pub resume_poll: Duration,
    /// The wait between the shutdown command and closing the socket.
    pub shutdown_delay: Duration,
    /// How long a trial may run before it is cut off.
    pub trial_cap: Duration,
    /// How long a VM that was asked to go has to exit before its starter is killed.
    pub kill_grace: Duration,
    /// How often the log sizes and the VM are looked at.
    pub watch_every: Duration,
    /// How often whoever asked for the trial that is running is told that it still runs, and asked whether to go on.
    pub listen_every: Duration,
    /// How long a second run waits for the host.
    pub lock_wait: Duration,
    /// The longest a helper command (destroy, free space) may take.
    pub helper_cap: Duration,
}

impl Timings {
    pub fn standard() -> Timings {
        Timings {
            connect_wait: Duration::from_secs(30),
            prepare_cap: Duration::from_secs(420),
            checkpoint_wait: Duration::from_secs(120),
            checkpoint_read_every: Duration::from_secs(1),
            checkpoint_stable_gap: Duration::from_secs(2),
            resume_limit: Duration::from_secs(10),
            resume_poll: Duration::from_millis(100),
            shutdown_delay: Duration::from_secs(2),
            trial_cap: Duration::from_secs(DHYVE_DEFAULT_TRIAL_SECS),
            kill_grace: Duration::from_secs(5),
            watch_every: Duration::from_millis(500),
            listen_every: TICK_EVERY,
            lock_wait: Duration::from_secs(60),
            helper_cap: Duration::from_secs(60),
        }
    }

    /// The waits that depend on how much memory the guest has, taken from a guest of `from` times the default memory to one of
    /// `to` times it (`VmShape::wait_factor`): the connection, the prepare, the checkpoint files, the first line after a resume,
    /// the ending of a VM and the helper commands. Saving, loading and checking memory take time in proportion to its size;
    /// how long they take on a host is not measured yet, so these are upper bounds that cost only time when something is wrong.
    /// The trial cap and the other waits are the program's and the host's, not the memory's.
    pub fn scaled(self, from: u32, to: u32) -> Timings {
        let by = |d: Duration| d * to / from.max(1);
        Timings {
            connect_wait: by(self.connect_wait),
            prepare_cap: by(self.prepare_cap),
            checkpoint_wait: by(self.checkpoint_wait),
            resume_limit: by(self.resume_limit),
            kill_grace: by(self.kill_grace),
            helper_cap: by(self.helper_cap),
            ..self
        }
    }

    /// Short waits for tests that run against the fake.
    pub fn fast() -> Timings {
        Timings {
            connect_wait: Duration::from_secs(5),
            prepare_cap: Duration::from_secs(20),
            checkpoint_wait: Duration::from_secs(5),
            checkpoint_read_every: Duration::from_millis(20),
            checkpoint_stable_gap: Duration::from_millis(50),
            resume_limit: Duration::from_secs(2),
            resume_poll: Duration::from_millis(10),
            shutdown_delay: Duration::from_millis(50),
            trial_cap: Duration::from_secs(10),
            kill_grace: Duration::from_millis(500),
            watch_every: Duration::from_millis(20),
            listen_every: TICK_EVERY,
            lock_wait: Duration::from_millis(300),
            helper_cap: Duration::from_secs(10),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn lookup_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<std::ffi::OsString> {
        let map: BTreeMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |name| map.get(name).map(std::ffi::OsString::from)
    }

    const ALL: [(&str, &str); 6] = [
        (ENV_BHYVE, "/w/bin/bhyve"),
        (ENV_BHYVECTL, "/w/bin/bhyvectl"),
        (ENV_LIB, "/w/lib"),
        (ENV_STATE, "/w/state"),
        (ENV_KERNEL, "/w/img/kernel"),
        (ENV_INITRD, "/w/img/initrd"),
    ];

    #[test]
    fn every_path_setting_is_required() {
        let host = HostConfig::from_lookup(lookup_of(&ALL)).unwrap();
        assert_eq!(host.vmmctl, PathBuf::from("/dev/vmmctl"));
        assert_eq!(host.run_dir, PathBuf::from("/var/run/bhyve"));
        assert_eq!(host.vmm_dir, PathBuf::from("/dev/vmm"));
        assert_eq!(host.env, PathBuf::from("/usr/bin/env"));
        assert_eq!(host.lib_dir, PathBuf::from("/w/lib"));
        for (i, (name, _)) in ALL.iter().enumerate() {
            let rest: Vec<_> = ALL
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .map(|(_, p)| *p)
                .collect();
            let err = HostConfig::from_lookup(lookup_of(&rest)).unwrap_err();
            assert_eq!(err, SettingError::Missing(MissingSetting(name)));
            assert!(err.to_string().contains(name));
        }
    }

    #[test]
    fn the_operator_may_allow_trials_of_100_to_600_seconds_and_nothing_else() {
        let with = |value: &str| {
            let mut pairs = ALL.to_vec();
            pairs.push((ENV_MAX_TRIAL_SECS, value));
            HostConfig::from_lookup(lookup_of(&pairs)).map(|h| h.max_trial_secs)
        };
        let unset = HostConfig::from_lookup(lookup_of(&ALL)).unwrap();
        assert_eq!(unset.max_trial_secs, 100);
        for secs in [100, 101, 600] {
            assert_eq!(with(&secs.to_string()), Ok(secs));
        }
        for bad in ["99", "0", "601", "-1", "5m", "100.5"] {
            let refused = SettingError::Missing(MissingSetting(ENV_MAX_TRIAL_SECS));
            assert_eq!(with(bad), Err(refused), "{bad}");
        }
    }

    #[test]
    fn the_optional_settings_are_read_and_checked() {
        let mut pairs = ALL.to_vec();
        pairs.extend([
            (ENV_STAMP, "20261201T0540Z"),
            (ENV_CORE, "2"),
            (ENV_PIN_BHYVE, "aa"),
            (ENV_PIN_LIB, "cc"),
        ]);
        let host = HostConfig::from_lookup(lookup_of(&pairs)).unwrap();
        assert_eq!(host.session_stamp.unwrap().as_str(), "20261201T0540Z");
        assert_eq!(host.core, 2);
        assert_eq!(host.pins.bhyve.as_deref(), Some("aa"));
        assert_eq!(host.pins.bhyvectl, None);
        for (name, bad) in [(ENV_STAMP, "nope"), (ENV_CORE, "0"), (ENV_CORE, "x")] {
            let mut pairs = ALL.to_vec();
            pairs.push((name, bad));
            assert_eq!(
                HostConfig::from_lookup(lookup_of(&pairs)).unwrap_err(),
                SettingError::Missing(MissingSetting(name)),
                "{name}={bad}"
            );
        }
        let defaults = HostConfig::from_lookup(lookup_of(&ALL)).unwrap();
        assert_eq!((defaults.core, defaults.session_stamp), (1, None));
        assert_eq!(defaults.cpuset, PathBuf::from("/usr/bin/cpuset"));
    }

    #[test]
    fn an_old_sudo_setting_is_refused_with_what_to_do_in_every_build() {
        let mut pairs = ALL.to_vec();
        pairs.push(("HAIRSPRING_DHYVE_SUDO", "/usr/local/bin/sudo"));
        let err = HostConfig::from_lookup(lookup_of(&pairs)).unwrap_err();
        assert!(matches!(
            err,
            SettingError::Removed("HAIRSPRING_DHYVE_SUDO", _)
        ));
        let text = err.to_string();
        assert!(text.contains("remove HAIRSPRING_DHYVE_SUDO"), "{text}");
        assert!(text.contains("hairspring doctor"), "{text}");
        assert!(text.chars().count() < 300, "{text}");
    }

    #[cfg(feature = "fake-vmm")]
    #[test]
    fn the_device_and_the_socket_directory_can_be_set_only_in_a_build_with_the_stand_in_programs() {
        let mut pairs = ALL.to_vec();
        pairs.push((ENV_VMMCTL, "/opt/vmmctl"));
        pairs.push((ENV_RUN_DIR, "/opt/run"));
        pairs.push((ENV_VMM_DIR, "/opt/vmm"));
        let host = HostConfig::from_lookup(lookup_of(&pairs)).unwrap();
        assert_eq!(host.vmmctl, PathBuf::from("/opt/vmmctl"));
        assert_eq!(host.run_dir, PathBuf::from("/opt/run"));
        assert_eq!(host.vmm_dir, PathBuf::from("/opt/vmm"));
    }

    #[test]
    fn the_waits_that_depend_on_the_memory_grow_with_it_and_the_others_do_not() {
        let std = Timings::standard();
        let big = std.scaled(1, 8);
        assert_eq!(big.prepare_cap, Duration::from_secs(420 * 8));
        assert_eq!(big.connect_wait, Duration::from_secs(240));
        assert_eq!(big.checkpoint_wait, Duration::from_secs(960));
        assert_eq!(big.resume_limit, Duration::from_secs(80));
        assert_eq!(
            (big.trial_cap, big.lock_wait),
            (std.trial_cap, std.lock_wait)
        );
        assert_eq!(std.scaled(1, 1), std);
        assert_eq!(big.scaled(8, 1), std, "scaling back gives the first waits");
        assert_eq!(std.scaled(1, 2).scaled(2, 4), std.scaled(1, 4));
    }

    #[test]
    fn the_fast_timings_are_shorter_than_the_standard_ones() {
        let (fast, std) = (Timings::fast(), Timings::standard());
        assert!(fast.connect_wait < std.connect_wait);
        assert!(fast.trial_cap < std.trial_cap);
        assert_eq!(std.connect_wait, Duration::from_secs(30));
    }

    #[test]
    fn seeds_run_one_at_a_time_unless_two_or_three_are_asked_for() {
        let with = |value: Option<&str>| {
            let mut all = ALL.to_vec();
            all.extend(value.map(|v| (ENV_SEEDS_AT_ONCE, v)));
            HostConfig::from_lookup(lookup_of(&all)).map(|h| h.seeds_at_once)
        };
        assert_eq!(with(None), Ok(1));
        for (text, n) in [("1", 1), ("2", 2), ("3", 3)] {
            assert_eq!(with(Some(text)), Ok(n));
        }
        for bad in ["0", "4", "-1", "all"] {
            assert_eq!(
                with(Some(bad)),
                Err(MissingSetting(ENV_SEEDS_AT_ONCE).into()),
                "{bad}"
            );
        }
    }

    #[test]
    fn the_cores_of_a_group_start_with_the_hosts_own_and_never_hold_core_0_or_one_twice() {
        let mut host = HostConfig::from_lookup(lookup_of(&ALL)).unwrap();
        for (own, cores) in [(1, [1, 2, 3]), (2, [2, 1, 3]), (3, [3, 1, 2])] {
            host.core = own;
            assert_eq!(host.cores().collect::<Vec<_>>(), cores);
        }
    }

    #[test]
    fn saves_are_kept_only_when_a_sensible_number_is_asked_for() {
        let with = |value: Option<&str>| {
            let mut all = ALL.to_vec();
            all.extend(value.map(|v| (ENV_KEEP_SAVES, v)));
            HostConfig::from_lookup(lookup_of(&all)).map(|h| h.keep_saves)
        };
        assert_eq!(with(None), Ok(0));
        assert_eq!(with(Some("0")), Ok(0));
        assert_eq!(with(Some("3")), Ok(3));
        for bad in ["17", "-1", "yes"] {
            assert_eq!(
                with(Some(bad)),
                Err(MissingSetting(ENV_KEEP_SAVES).into()),
                "{bad}"
            );
        }
    }
}
