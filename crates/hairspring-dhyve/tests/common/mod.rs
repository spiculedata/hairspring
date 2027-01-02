//! A rig for the conformance tests: the fake VM programs, started through symlinks named for the programs they stand in
//! for, in a short directory (a Unix socket path must be short), with scripts and records as plain files.
#![allow(dead_code)]
use hairspring_dhyve::host::{HostConfig, Timings};
use hairspring_dhyve::logs::Bounds;
use hairspring_dhyve::session::Session;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

const DRIVER: &str = env!("CARGO_BIN_EXE_dhyve-session-driver");
/// The stamp the driver binary runs under.
pub const DRIVER_STAMP: &str = "20261201T0540Z";

/// The session driver binary with every setting a session needs, run against this rig's fake programs.
pub fn drive_binary(rig: &Rig, args: &[&str]) -> std::process::Output {
    drive_binary_with(rig, args, &[])
}

/// The same with more variables set.
pub fn drive_binary_with(rig: &Rig, args: &[&str], extra: &[(&str, &str)]) -> std::process::Output {
    use hairspring_dhyve::host::{
        ENV_BHYVE, ENV_BHYVECTL, ENV_INITRD, ENV_KERNEL, ENV_LIB, ENV_PIN_BHYVE, ENV_PIN_BHYVECTL,
        ENV_PIN_LIB, ENV_RUN_DIR, ENV_STAMP, ENV_STATE, ENV_VMMCTL, ENV_VMM_DIR,
    };
    let pin = |p: &Path| hairspring_core::environment::sha256_file(p).unwrap();
    let vars: Vec<(&str, String)> = vec![
        (ENV_RUN_DIR, rig.host.run_dir.display().to_string()),
        (ENV_VMMCTL, rig.host.vmmctl.display().to_string()),
        (ENV_VMM_DIR, rig.host.vmm_dir.display().to_string()),
        ("HAIRSPRING_DHYVE_ENV", rig.host.env.display().to_string()),
        (
            "HAIRSPRING_DHYVE_KLDSTAT",
            rig.host.kldstat.display().to_string(),
        ),
        (
            "HAIRSPRING_DHYVE_CPUSET",
            rig.host.cpuset.display().to_string(),
        ),
        (ENV_BHYVE, rig.host.bhyve.display().to_string()),
        (ENV_BHYVECTL, rig.host.bhyvectl.display().to_string()),
        (ENV_LIB, rig.host.lib_dir.display().to_string()),
        (ENV_STATE, rig.host.state_dir.display().to_string()),
        (ENV_KERNEL, rig.host.kernel.display().to_string()),
        (ENV_INITRD, rig.host.initrd.display().to_string()),
        (ENV_STAMP, DRIVER_STAMP.to_string()),
        (ENV_PIN_BHYVE, pin(&rig.host.bhyve)),
        (ENV_PIN_BHYVECTL, pin(&rig.host.bhyvectl)),
        (
            ENV_PIN_LIB,
            hairspring_dhyve::pins::lib_manifest_pin(&rig.host.lib_dir).unwrap(),
        ),
    ];
    let mut command = std::process::Command::new(DRIVER);
    command.args(args).arg("--allow-fake").env_clear();
    for (name, value) in vars {
        command.env(name, value);
    }
    for (name, value) in extra {
        command.env(name, value);
    }
    command.output().unwrap()
}

static NEXT: AtomicU32 = AtomicU32::new(0);
const FAKE: &str = env!("CARGO_BIN_EXE_dhyve-fake-vmm");

pub struct Rig {
    pub root: PathBuf,
    pub fake: PathBuf,
    pub host: HostConfig,
}

/// A name the first prepare of a fresh rig gets.
pub const FIRST_NAME: &str = "vmvx_00000000T0001Z_XB_r01";
/// The stamp the first prepare of a fresh rig gets.
pub const FIRST_STAMP: &str = "00000000T0001Z";

pub fn tiny_bounds() -> Bounds {
    Bounds {
        run_log_bytes: 256 * 1024,
        uart_log_bytes: 64 * 1024,
        min_free_kib: 1,
    }
}

/// The connect limit for every test that is not about the limit itself. A pass never waits this long; a loaded runner can need
/// far more than a second to start the fake VM program. Tests of the limit set their own short one.
pub const TEST_CONNECT_WAIT: Duration = Duration::from_secs(60);

/// The connect limit of a test whose fake VM never connects: the limit is what is under test, so the test waits this long. The VM
/// must be up by then, as must the one of a prepare that goes before.
pub const SHORT_CONNECT_WAIT: Duration = HANG_CAP;

/// The time limit in seconds of a trial whose guest ends by itself: a loaded machine can need seconds to start the fake VM, and no
/// test waits for this limit.
pub const AMPLE_SECS: u64 = 60;

/// The time limit in seconds of a trial whose guest never ends, or that runs beside one. The test waits this long. It counts from
/// the VM's start, so it must leave a loaded machine the time to start it.
pub const HANG_SECS: u64 = 4;
pub const HANG_CAP: Duration = Duration::from_secs(HANG_SECS);

/// The limit for a run on `rig`, by the words its seeds were given: short only if one of them waits for it.
pub fn trial_secs(rig: &Rig) -> u64 {
    let waits = |path: PathBuf| {
        let words = std::fs::read_to_string(path).unwrap_or_default();
        words.contains("hang") || words.contains("no_connect")
    };
    let files = std::fs::read_dir(&rig.fake).unwrap().flatten();
    let mut words = files.filter(|f| f.file_name().to_string_lossy().starts_with("words."));
    match words.any(|f| waits(f.path())) {
        true => HANG_SECS,
        false => AMPLE_SECS,
    }
}

/// `quick()`, with the short connect limit when a mode word is `no_connect`.
pub fn quick_for(words: &[&str]) -> Timings {
    if words.iter().any(|w| w.contains("no_connect")) {
        return Timings {
            connect_wait: SHORT_CONNECT_WAIT,
            ..quick()
        };
    }
    quick()
}

pub fn quick() -> Timings {
    Timings {
        connect_wait: TEST_CONNECT_WAIT,
        prepare_cap: Duration::from_secs(15),
        trial_cap: Duration::from_secs(8),
        ..Timings::fast()
    }
}

impl Rig {
    pub fn new(name: &str) -> Rig {
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let root = PathBuf::from(format!("/tmp/hsfk-{}-{n}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let fake = root.join("fake");
        let lib = root.join("lib");
        for dir in [&fake, &lib, &root.join("img")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        for program in ["bhyve", "bhyvectl", "env", "kldstat", "sysctl", "cpuset"] {
            std::os::unix::fs::symlink(FAKE, fake.join(program)).unwrap();
        }
        std::fs::write(fake.join("lib"), lib.display().to_string()).unwrap();
        // What the account that runs Hairspring has been given: a device it owns and a socket directory private to it.
        let vmmctl = root.join("vmmctl");
        let run_dir = root.join("bhyve-run");
        std::fs::write(&vmmctl, b"").unwrap();
        std::fs::set_permissions(&vmmctl, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::create_dir(&run_dir).unwrap();
        std::fs::set_permissions(&run_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::write(fake.join("run-dir"), run_dir.display().to_string()).unwrap();
        let vmm_dir = root.join("vmm");
        std::fs::create_dir(&vmm_dir).unwrap();
        std::fs::write(fake.join("vm-dir"), vmm_dir.display().to_string()).unwrap();
        std::fs::write(root.join("img/kernel"), b"kernel").unwrap();
        std::fs::write(root.join("img/initrd"), b"initrd").unwrap();
        let host = HostConfig {
            env: fake.join("env"),
            vmmctl,
            run_dir,
            vmm_dir,
            kldstat: fake.join("kldstat"),
            cpuset: fake.join("cpuset"),
            // The stand-ins are links to one program.
            require_regular_files: false,
            ..HostConfig::new(
                fake.join("bhyve"),
                fake.join("bhyvectl"),
                lib,
                root.join("st"),
                root.join("img/kernel"),
                root.join("img/initrd"),
            )
        };
        Rig { root, fake, host }
    }

    pub fn session(&self) -> Session {
        self.session_with(quick())
    }

    pub fn session_with(&self, timings: Timings) -> Session {
        Session::new(self.host.clone(), timings, tiny_bounds())
    }

    fn put(&self, file: &str, lines: &[&str]) {
        let mut text = lines.join("\n");
        text.push('\n');
        std::fs::write(self.fake.join(file), text).unwrap();
    }

    /// One line per start of the fake `bhyve`; the first is the prepare.
    pub fn modes(&self, lines: &[&str]) {
        self.put("modes", lines);
    }

    pub fn ctl(&self, lines: &[&str]) {
        self.put("ctl", lines);
    }

    pub fn events(&self, lines: &[&str]) {
        self.put("events", lines);
    }

    /// The program's output before it says `ready`, in frames, as a ready-mode start prints it.
    pub fn put_pre_ready(&self, lines: &[&str]) {
        self.put("pre_ready_events", lines);
    }

    pub fn expect_lib(&self, value: &str) {
        std::fs::write(self.fake.join("lib"), value).unwrap();
    }

    pub fn env_mode(&self, mode: &str) {
        self.put("env-mode", &[mode]);
    }

    /// The names of the VMs the fake kernel has, sorted.
    pub fn vm_nodes(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.host.vmm_dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// The names of the entries in the socket directory, sorted.
    pub fn sockets(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.host.run_dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    pub fn seed_vm(&self, name: &str) {
        self.put("vms", &[name]);
        std::fs::write(self.host.vmm_dir.join(name), b"").unwrap();
    }

    fn read_lines(&self, file: &str) -> Vec<String> {
        std::fs::read_to_string(self.fake.join(file))
            .unwrap_or_default()
            .lines()
            .map(String::from)
            .collect()
    }

    pub fn calls(&self) -> Vec<String> {
        self.read_lines("calls.log")
    }

    /// The arguments of each `bhyve` start, with this rig's directory masked.
    pub fn start_args(&self) -> Vec<String> {
        let root = self.root.display().to_string();
        self.read_lines("args.log")
            .into_iter()
            .map(|l| l.replace(&root, "ROOT").replace('\u{1f}', " "))
            .collect()
    }

    /// The arguments of each `bhyve` start as separate words, with this rig's directory masked.
    pub fn start_words(&self) -> Vec<Vec<String>> {
        let root = self.root.display().to_string();
        self.read_lines("args.log")
            .into_iter()
            .map(|l| {
                l.replace(&root, "ROOT")
                    .split('\u{1f}')
                    .map(String::from)
                    .collect()
            })
            .collect()
    }

    /// The six input files each guest read, one line for each.
    pub fn inputs(&self) -> Vec<String> {
        self.read_lines("inputs.log")
    }

    /// Forgets what the fake recorded and what the state directory holds, to run another session in the same rig.
    pub fn reset(&self) {
        for f in [
            "calls.log",
            "args.log",
            "trials.log",
            "inputs.log",
            "vms",
            "bhyve.count",
            "restored",
            "starts.log",
            "kld.count",
            "user_image.log",
            "groups.log",
            "faults.log",
        ] {
            let _ = std::fs::remove_file(self.fake.join(f));
        }
        self.clear_vm_nodes();
        let _ = std::fs::remove_dir_all(&self.host.state_dir);
    }

    /// Forgets what the fake recorded but keeps the state directory, to run another session over a finished one.
    pub fn forget_calls(&self) {
        for f in [
            "calls.log",
            "args.log",
            "trials.log",
            "inputs.log",
            "vms",
            "bhyve.count",
            "kld.count",
            "restored",
            "starts.log",
        ] {
            let _ = std::fs::remove_file(self.fake.join(f));
        }
        self.clear_vm_nodes();
    }

    fn clear_vm_nodes(&self) {
        for name in self.vm_nodes() {
            let _ = std::fs::remove_file(self.host.vmm_dir.join(name));
        }
    }

    /// One line for every start of the fake `bhyve`, the prepare and the slice included: `<name> seed=<n> job=<n>`.
    pub fn starts(&self) -> Vec<String> {
        self.read_lines("starts.log")
    }

    /// One line for every start of the fake `bhyve`: `<name> leader=<true|false>`, whether it led its own process group.
    pub fn groups(&self) -> Vec<String> {
        self.read_lines("groups.log")
    }

    /// What the fake found in the image its prepare was given: one line per entry of the appended archive.
    pub fn user_image(&self) -> Vec<String> {
        self.read_lines("user_image.log")
    }

    /// A small root filesystem for a user's program, in this rig's directory: `bin/app` and `etc/conf`.
    pub fn rootfs(&self) -> PathBuf {
        let root = self.root.join("rootfs");
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::create_dir_all(root.join("etc")).unwrap();
        if !root.join("bin/app").exists() {
            write_program(&root.join("bin/app"));
        }
        std::fs::write(root.join("etc/conf"), b"x=1").unwrap();
        root
    }

    pub fn trials(&self) -> Vec<String> {
        self.read_lines("trials.log")
    }

    pub fn vms(&self) -> Vec<String> {
        self.read_lines("vms")
    }

    /// Files and sockets left under the state directory with the given extension.
    pub fn left(&self, extension: &str) -> Vec<PathBuf> {
        self.left_where(|p| p.extension().is_some_and(|e| e == extension))
    }

    /// As [`Rig::left`], for files with just this name.
    pub fn left_named(&self, name: &str) -> Vec<PathBuf> {
        self.left_where(|p| p.file_name().is_some_and(|n| n == name))
    }

    fn left_where(&self, wanted: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
        fn walk(dir: &Path, wanted: &dyn Fn(&Path) -> bool, out: &mut Vec<PathBuf>) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, wanted, out);
                } else if wanted(&path) {
                    out.push(path);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.host.state_dir, &wanted, &mut out);
        out
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The target of a run of a user's program: `/bin/app --x`, one variable, a directory, and the rig's small root filesystem.
/// A file that passes the host's check of a program: a static x86-64 ELF header with an execute bit.
pub fn write_program(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let mut header = vec![0u8; 64];
    header[..4].copy_from_slice(b"\x7fELF");
    header[4] = 2;
    header[5] = 1;
    header[6] = 1;
    header[18..20].copy_from_slice(&62u16.to_le_bytes());
    std::fs::write(path, header).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

pub fn user_spec(rig: &Rig, timeout_secs: u64) -> hairspring_engine::config::TargetSpec {
    use hairspring_engine::config::{Budget, TargetKind, TargetSpec};
    TargetSpec {
        name: "demo".into(),
        description: String::new(),
        kind: TargetKind::Process {
            command: vec!["/bin/app".into(), "--x".into()],
            env: std::collections::BTreeMap::from([("K".to_string(), "v".to_string())]),
            cwd: Some("/work".into()),
            hermit_args: vec![],
            trial_timeout_secs: Some(timeout_secs),
            scheduler: hairspring_engine::scheduler::SchedulerSpec::default(),
            hang_is_violation: false,
            parallelism: 1,
            pass_env: true,
            backend: Some("dhyve".into()),
            rootfs: Some(rig.rootfs().display().to_string()),
            memory_mib: None,
            branch_limit: None,
            checkpoint_at: None,
            ready_timeout_secs: None,
            branch_points: false,
        },
        budget: Budget::default(),
    }
}
