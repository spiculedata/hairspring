//! Starting programs. Every program this backend starts goes through here and through the allow-list in `commands`: a
//! command that is not one of the allowed shapes is refused before anything is spawned. The environment of a started
//! program is cleared (the VM commands set their own library path through `env`), nothing is read from standard input,
//! and a VM is started in its own process group.
use crate::access::effective_uid;
use crate::bounded::{run_bounded, BoundedError};
use crate::ckptmeta::SaveForm;
use crate::commands::{Approved, Commands, SaveBudget};
use crate::error::{InfraError, InfraKind};
use crate::host::{HostConfig, Timings};
use crate::leftover::remove_own_socket;
use crate::logs::parse_free_kib;
use crate::vmm_version::{version_of, LoadedModule};
use crate::vmname::{Stamp, VmName};
use std::fs::File;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// What a short helper command said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub code: Option<i32>,
    pub stdout: String,
}

/// Told of each VM command as it is run: a VM start and its end, a destroy and a checkpoint. The words are
/// the steps log's: `kind`, `state` (`start` or `done`), the VM name, the exit status (`running` for a start that has
/// not ended) and the command's argument list.
pub trait SpawnLog: Send + Sync + std::fmt::Debug {
    fn row(&self, kind: &str, state: &str, reference: &str, rc: &str, argv: &[String]);
}

/// Runs the allowed commands for one session stamp.
#[derive(Debug, Clone)]
pub struct Spawner {
    commands: Commands,
    /// Where each VM leaves a socket named for it.
    run_dir: PathBuf,
    /// The directory with an entry for each VM that exists.
    vmm_dir: PathBuf,
    timings: Timings,
    log: Option<std::sync::Arc<dyn SpawnLog>>,
}

fn infra_of(e: BoundedError) -> InfraError {
    match e {
        BoundedError::Refused(r) => InfraError::new(InfraKind::Refused, r.to_string()),
        BoundedError::TimedOut => InfraError::new(
            InfraKind::StartFailed,
            "a helper command did not answer in time",
        ),
        BoundedError::Start(k) | BoundedError::Wait(k) => {
            InfraError::new(InfraKind::StartFailed, k)
        }
    }
}

impl Spawner {
    pub fn new(host: &HostConfig, timings: Timings, stamp: &Stamp) -> Spawner {
        Spawner {
            commands: Commands::new(host, stamp),
            run_dir: host.run_dir.clone(),
            vmm_dir: host.vmm_dir.clone(),
            timings,
            log: None,
        }
    }

    /// The same spawner with a shorter bound on each helper command.
    pub fn with_helper_cap(self, cap: std::time::Duration) -> Spawner {
        Spawner {
            timings: Timings {
                helper_cap: cap.min(self.timings.helper_cap),
                ..self.timings
            },
            ..self
        }
    }

    /// The same spawner telling `log` of each VM command.
    pub fn with_log(self, log: Option<std::sync::Arc<dyn SpawnLog>>) -> Spawner {
        Spawner { log, ..self }
    }

    fn tell(&self, kind: &str, state: &str, name: &VmName, rc: &str, argv: &[String]) {
        if let Some(log) = &self.log {
            log.row(kind, state, name.as_str(), rc, argv);
        }
    }

    /// Records that the VM program started under `name` has ended with `code`.
    pub fn tell_ended(&self, name: &VmName, code: Option<i32>) {
        let rc = code.map_or_else(|| "-".to_string(), |c| c.to_string());
        self.tell("R4", "done", name, &rc, &[]);
    }

    /// The same spawner for a chained session, whose two saves are `saves`, shared by every spawner given the same one.
    pub fn with_chain_saves(self, saves: Option<std::sync::Arc<SaveBudget>>) -> Spawner {
        match saves {
            Some(saves) => Spawner {
                commands: self.commands.with_chain_saves(saves),
                ..self
            },
            None => self,
        }
    }

    /// The same spawner for a crash-point session, whose four saves and ten starts are `saves`.
    pub fn with_crash_saves(self, saves: Option<std::sync::Arc<SaveBudget>>) -> Spawner {
        match saves {
            Some(saves) => Spawner {
                commands: self.commands.with_crash_saves(saves),
                ..self
            },
            None => self,
        }
    }

    /// The same spawner for a session of stops at chosen branch counts (see `Commands::with_stop_saves`).
    pub fn with_stop_saves(self, saves: Option<std::sync::Arc<SaveBudget>>) -> Spawner {
        match saves {
            Some(saves) => Spawner {
                commands: self.commands.with_stop_saves(saves),
                ..self
            },
            None => self,
        }
    }

    /// The same spawner with the directories a stop or a branch restores from (see `Commands::with_point_dir` and
    /// `Commands::with_stop_base`).
    pub fn with_point_dirs(self, point: Option<&Path>, base: Option<&Path>) -> Spawner {
        Spawner {
            commands: self.commands.with_point_dir(point).with_stop_base(base),
            ..self
        }
    }

    /// The same spawner as crash-point slice `point`'s (after `with_checkpoint_dir`, which takes the point away).
    pub fn with_slice(self, point: u8) -> Spawner {
        Spawner {
            commands: self.commands.with_slice(point),
            ..self
        }
    }

    /// The same spawner for starts that carry `limit` as their branch limit (`None` for none); see
    /// `Commands::with_start_limit`. Needed only by a target whose limit is counted from the checkpoint.
    pub fn with_start_limit(self, limit: Option<u64>) -> Spawner {
        Spawner {
            commands: self.commands.with_start_limit(limit),
            ..self
        }
    }

    /// The same spawner for a checkpoint kept in `dir`, which a restore under another stamp still restores.
    pub fn with_checkpoint_dir(self, dir: &Path) -> Spawner {
        Spawner {
            commands: self.commands.with_checkpoint_dir(dir),
            ..self
        }
    }

    fn approve(&self, argv: &[String], expected: Approved) -> Result<(), InfraError> {
        match self.commands.check_run(argv) {
            Ok(got) if got == expected => Ok(()),
            Ok(_) => Err(InfraError::new(
                InfraKind::Refused,
                "not the command that was asked for",
            )),
            Err(r) => Err(InfraError::new(InfraKind::Refused, r.to_string())),
        }
    }

    fn run_helper(&self, argv: &[String], expected: Approved) -> Result<Said, InfraError> {
        self.approve(argv, expected)?;
        let (program, args) = argv
            .split_first()
            .ok_or_else(|| InfraError::bare(InfraKind::Refused))?;
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let answer = run_bounded(program, &args, self.timings.helper_cap).map_err(infra_of)?;
        Ok(Said {
            code: answer.code,
            stdout: answer.stdout,
        })
    }

    /// Runs the VM command `argv` of kind `kind` (a destroy or the save) for `name`, and tells the log a row for it whatever came of
    /// it: its exit status, `timeout` when it did not answer in time, or `-` when it could not be run.
    fn run_told(
        &self,
        kind: &str,
        name: &VmName,
        argv: &[String],
        expected: Approved,
    ) -> Result<Said, InfraError> {
        self.approve(argv, expected)?;
        let (program, args) = argv
            .split_first()
            .ok_or_else(|| InfraError::bare(InfraKind::Refused))?;
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        match run_bounded(program, &args, self.timings.helper_cap) {
            Ok(answer) => {
                let rc = answer.code.map_or("-".into(), |c| c.to_string());
                self.tell(kind, "done", name, &rc, argv);
                Ok(Said {
                    code: answer.code,
                    stdout: answer.stdout,
                })
            }
            Err(e) => {
                let rc = if matches!(e, BoundedError::TimedOut) {
                    "timeout"
                } else {
                    "-"
                };
                self.tell(kind, "done", name, rc, argv);
                Err(infra_of(e))
            }
        }
    }

    /// Destroys the VM named `name`. Its exit status is returned: destroying a VM that is not there fails, which is the
    /// usual case before a start, and a failure while the VM is alive is judged by the caller.
    pub fn destroy(&self, name: &VmName) -> Result<Option<i32>, InfraError> {
        let argv = self.commands.destroy(name);
        Ok(self.run_told("R5", name, &argv, Approved::Destroy)?.code)
    }

    /// Whether the kernel still has a VM of this name: its entry is in the VM directory. A directory that cannot be read
    /// says nothing, and is taken to mean the VM is still there.
    pub fn vm_exists(&self, name: &VmName) -> bool {
        match std::fs::symlink_metadata(self.vmm_dir.join(name.as_str())) {
            Ok(_) => true,
            Err(e) => e.kind() != std::io::ErrorKind::NotFound,
        }
    }

    /// The command a person runs, as this user, to destroy the VM `name` by hand.
    pub fn manual_destroy_command(&self, name: &VmName) -> String {
        self.commands.destroy(name).join(" ")
    }

    /// The path of the socket of `name`, for a message.
    pub fn socket_path(&self, name: &VmName) -> PathBuf {
        self.run_dir.join(name.as_str())
    }

    /// Removes the socket a VM left in the socket directory, if it is ours. Call it only when the VM is certainly gone: a
    /// destroy that succeeded, or its process reaped. A failure is a warning only.
    pub(crate) fn remove_leftover_socket(&self, name: &VmName) {
        let outcome = remove_own_socket(&self.run_dir, name, effective_uid());
        if let Some(warning) = outcome.warning(name, &self.run_dir) {
            eprintln!("warning: {warning}");
        }
    }

    /// Checkpoints the running VM `name` into this session's checkpoint directory.
    pub fn checkpoint(&self, name: &VmName) -> Result<(), InfraError> {
        self.save("R6", name, self.commands.checkpoint(name))
    }

    /// Checkpoints the running, restored VM `name` into this session's chain directory (the second save of a chained
    /// session).
    #[cfg_attr(not(test), allow(dead_code))] // Used by the chained slice, which is built after this.
    pub fn checkpoint_c2(&self, name: &VmName) -> Result<(), InfraError> {
        self.save("R6", name, self.commands.checkpoint_c2(name))
    }

    /// Checkpoints the running, restored VM `name` into this slice's own point directory (a crash-point session's slice
    /// save). Commands that are no slice's refuse it.
    pub fn checkpoint_point(&self, name: &VmName) -> Result<(), InfraError> {
        match self.commands.checkpoint_point(name) {
            Some(argv) => self.save("R6", name, argv),
            None => Err(InfraError::new(
                InfraKind::Refused,
                "refused to run a command this backend does not use",
            )),
        }
    }

    fn save(&self, kind: &str, name: &VmName, argv: Vec<String>) -> Result<(), InfraError> {
        let said = self.run_told(kind, name, &argv, Approved::Checkpoint)?;
        match said.code {
            Some(0) => Ok(()),
            Some(n) => Err(InfraError::new(
                InfraKind::Checkpoint,
                format!("the checkpoint command exited {n}"),
            )),
            None => Err(InfraError::new(
                InfraKind::Checkpoint,
                "the checkpoint command was ended by a signal",
            )),
        }
    }

    /// Whether the `vmm` module is loaded, and what it is: its line of the module list. A VM start may load a module on
    /// its own when none is loaded, so this runs under the host lock before every start, and a start is refused unless
    /// the answer is loaded and is one of the versions this crate works with.
    pub fn vmm_identity(&self) -> Result<LoadedModule, InfraError> {
        let loaded = self.run_helper(&self.commands.kldstat(), Approved::Kldstat)?;
        if loaded.code != Some(0) {
            return Err(InfraError::new(
                InfraKind::VmmNotLoaded,
                format!(
                    "the module list command {}. {}; {}.",
                    match loaded.code {
                        Some(code) => format!("exited {code}"),
                        None => "was ended by a signal".to_string(),
                    },
                    crate::access::load_short!(),
                    crate::access::doctor_pointer!()
                ),
            ));
        }
        let said = self.run_helper(&self.commands.kldstat_identity(), Approved::KldstatIdentity)?;
        let line = said
            .stdout
            .lines()
            .rev()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
            .ok_or_else(|| InfraError::new(InfraKind::VmmNotLoaded, "the module list was empty"))?;
        let saves = self.module_version().ok_or_else(|| {
            InfraError::new(InfraKind::VmmVersion, crate::access::version_untold!())
        })?;
        Ok(LoadedModule { line, saves })
    }

    /// Which version of the module is running, by the names of its settings; `None` when that cannot be told.
    pub(crate) fn module_version(&self) -> Option<SaveForm> {
        #[cfg_attr(not(feature = "fake-vmm"), allow(unused_mut))]
        let mut argv = Commands::module_settings();
        self.approve(&argv, Approved::ModuleSettings).ok()?;
        // With the stand-in programs only: the question goes to the one beside the stand-in `kldstat`.
        #[cfg(feature = "fake-vmm")]
        if let Some(stand_in) = self.beside_kldstat("sysctl").filter(|p| p.exists()) {
            argv[0] = stand_in.display().to_string();
        }
        let args: Vec<&str> = argv[1..].iter().map(String::as_str).collect();
        let said = run_bounded(&argv[0], &args, self.timings.helper_cap).ok()?;
        said.success.then(|| version_of(&said.stdout)).flatten()
    }

    /// What `kldstat -v -n vmm` says about the loaded module, asked once as a question only (the pair of asks that checks
    /// the module against the prepare's is not touched). `None` when it cannot be read.
    pub(crate) fn module_listing(&self) -> Option<String> {
        let said = self
            .run_helper(&self.commands.kldstat_verbose(), Approved::KldstatVerbose)
            .ok()?;
        (said.code == Some(0)).then_some(said.stdout)
    }

    /// What a test wrote into `file` beside the stand-in programs.
    #[cfg(feature = "fake-vmm")]
    fn told_by_a_test(&self, file: &str) -> Option<String> {
        std::fs::read_to_string(self.beside_kldstat(file)?).ok()
    }

    #[cfg(feature = "fake-vmm")]
    fn beside_kldstat(&self, file: &str) -> Option<PathBuf> {
        let kldstat = self.commands.kldstat();
        Some(Path::new(kldstat.first()?).parent()?.join(file))
    }

    /// One line of a read-only setting, or `None` when it cannot be read.
    pub(crate) fn sysctl_line(&self, name: &str) -> Option<String> {
        // With the stand-in programs only: what a test says the host answers.
        #[cfg(feature = "fake-vmm")]
        if let Some(said) = self.told_by_a_test(&format!("sysctl-{name}")) {
            return Some(said);
        }
        let said = self
            .run_helper(&Commands::sysctl(name), Approved::Sysctl)
            .ok()?;
        if said.code != Some(0) {
            return None;
        }
        said.stdout
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .map(str::to_string)
    }

    /// The free space under `dir`, in KiB.
    pub fn free_kib(&self, dir: &Path) -> Result<u64, InfraError> {
        // With the stand-in programs only: what a test says is free.
        #[cfg(feature = "fake-vmm")]
        if let Some(kib) = self.told_by_a_test("free-kib").and_then(|s| s.parse().ok()) {
            return Ok(kib);
        }
        let argv = Commands::free_space(dir);
        let said = self.run_helper(&argv, Approved::FreeSpace)?;
        parse_free_kib(&said.stdout)
            .ok_or_else(|| InfraError::new(InfraKind::LowSpace, "the free space could not be read"))
    }

    /// Starts a VM with `args` (the last of which is its name), its standard error written to `run_log`, in its own
    /// process group.
    pub fn start_vm(&self, args: &[String], run_log: &Path) -> Result<Child, InfraError> {
        let argv = self.commands.bhyve(args);
        self.approve(&argv, Approved::Bhyve)?;
        let log = File::create(run_log).map_err(|e| InfraError::io("create the run log", &e))?;
        let (program, rest) = argv
            .split_first()
            .ok_or_else(|| InfraError::bare(InfraKind::Refused))?;
        if let Some(name) = args.last().and_then(|n| VmName::parse(n)) {
            self.tell("R4", "start", &name, "running", &argv);
        }
        let started = Command::new(program)
            .args(rest)
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(log))
            .process_group(0)
            .spawn();
        started.map_err(|e| {
            // A start row is always closed, so a spawn that failed leaves a done row with no status.
            if let Some(name) = args.last().and_then(|n| VmName::parse(n)) {
                self.tell_ended(&name, None);
            }
            InfraError::new(InfraKind::StartFailed, e.kind().to_string())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host() -> HostConfig {
        HostConfig {
            env: "/nonexistent/env".into(),
            kldstat: "/nonexistent/kldstat".into(),
            ..HostConfig::new(
                "/nonexistent/bhyve".into(),
                "/nonexistent/bhyvectl".into(),
                "/nonexistent/lib".into(),
                std::env::temp_dir(),
                "/nonexistent/k".into(),
                "/nonexistent/i".into(),
            )
        }
    }

    fn stamp() -> Stamp {
        Stamp::from_counter(1)
    }

    fn spawner() -> Spawner {
        Spawner::new(&host(), Timings::fast(), &stamp())
    }

    #[test]
    fn a_program_that_loads_a_module_is_refused_before_anything_is_spawned() {
        let argv = vec!["/sbin/kldload".to_string(), "vmm".to_string()];
        let err = spawner().run_helper(&argv, Approved::Destroy).unwrap_err();
        assert_eq!(err.kind, InfraKind::Refused);
        assert!(err.detail.contains("kernel modules"), "{err}");
    }

    #[test]
    fn a_command_that_is_not_the_one_asked_for_is_refused() {
        let s = spawner();
        let name = VmName::new(&stamp(), 1).unwrap();
        let destroy = s.commands.destroy(&name);
        let err = s.run_helper(&destroy, Approved::Checkpoint).unwrap_err();
        assert_eq!(err.kind, InfraKind::Refused);
    }

    #[test]
    fn a_vm_start_with_a_name_outside_the_grammar_is_refused_and_creates_no_log() {
        let log = std::env::temp_dir().join(format!("hs-dhyve-spawn-{}.log", std::process::id()));
        let _ = std::fs::remove_file(&log);
        let args = vec!["-c".to_string(), "1".to_string(), "hs_plain".to_string()];
        let err = spawner().start_vm(&args, &log).unwrap_err();
        assert_eq!(err.kind, InfraKind::Refused);
        assert!(!log.exists());
    }

    #[test]
    fn a_program_that_cannot_be_started_is_a_start_failure() {
        let name = VmName::new(&stamp(), 1).unwrap();
        let err = spawner().destroy(&name).unwrap_err();
        assert_eq!(err.kind, InfraKind::StartFailed);
        let err = spawner().vmm_identity().unwrap_err();
        assert_eq!(err.kind, InfraKind::StartFailed);
    }

    #[test]
    fn free_space_is_read_from_the_real_df() {
        assert!(spawner().free_kib(&std::env::temp_dir()).unwrap() > 0);
    }

    fn chained_pair(budget: &std::sync::Arc<crate::commands::SaveBudget>) -> (Spawner, Spawner) {
        let prepare = spawner().with_chain_saves(Some(budget.clone()));
        let slice = spawner()
            .with_chain_saves(Some(budget.clone()))
            .with_checkpoint_dir(
                &crate::layout::StateLayout::new(&host().state_dir, false).checkpoint_dir(&stamp()),
            );
        (prepare, slice)
    }

    #[test]
    fn two_spawners_that_share_a_budget_share_its_two_saves() {
        use crate::commands::SaveBudget;
        let budget = std::sync::Arc::new(SaveBudget::new());
        let (prepare, slice) = chained_pair(&budget);
        let name = VmName::new(&stamp(), 1).unwrap();
        // Each save is approved once (the program is not there, so the command then fails to start), and never again.
        assert_eq!(
            prepare.checkpoint(&name).unwrap_err().kind,
            InfraKind::StartFailed
        );
        assert_eq!(
            prepare.checkpoint(&name).unwrap_err().kind,
            InfraKind::Refused
        );
        assert_eq!(
            slice.checkpoint_c2(&name).unwrap_err().kind,
            InfraKind::StartFailed
        );
        assert_eq!(
            slice.checkpoint_c2(&name).unwrap_err().kind,
            InfraKind::Refused
        );
        // A copy of either spawner is the same budget: no third save, from anywhere.
        assert_eq!(
            prepare.clone().checkpoint(&name).unwrap_err().kind,
            InfraKind::Refused
        );
        assert_eq!(
            slice.clone().checkpoint_c2(&name).unwrap_err().kind,
            InfraKind::Refused
        );
    }

    #[test]
    fn a_spawner_with_no_budget_is_not_limited_and_a_restoring_one_never_saves_into_c1() {
        let name = VmName::new(&stamp(), 1).unwrap();
        for _ in 0..2 {
            assert_eq!(
                spawner().checkpoint(&name).unwrap_err().kind,
                InfraKind::StartFailed
            );
        }
        let budget = std::sync::Arc::new(crate::commands::SaveBudget::new());
        let (_, slice) = chained_pair(&budget);
        assert_eq!(
            slice.checkpoint(&name).unwrap_err().kind,
            InfraKind::Refused
        );
    }

    #[test]
    fn a_session_with_chain_saves_gives_every_spawner_one_budget() {
        use crate::logs::Bounds;
        let session = crate::session::Session::new(
            host(),
            Timings::fast(),
            Bounds {
                run_log_bytes: 1024,
                uart_log_bytes: 1024,
                min_free_kib: 1,
            },
        )
        .with_chain_saves();
        let name = VmName::new(&stamp(), 1).unwrap();
        let first = session.spawner(&stamp());
        let second = session.clone().spawner(&stamp());
        assert_eq!(
            first.checkpoint(&name).unwrap_err().kind,
            InfraKind::StartFailed
        );
        assert_eq!(
            second.checkpoint(&name).unwrap_err().kind,
            InfraKind::Refused
        );
    }
}
