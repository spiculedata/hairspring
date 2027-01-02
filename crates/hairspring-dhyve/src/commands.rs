//! The argument lists of every command this backend runs, and the allow-list that decides whether a list may be run.
//!
//! Nothing here runs as root, and nothing goes through `sudo`: the account that runs Hairspring has been given the VM
//! device (see `access`). The three commands that drive a VM (start, destroy, checkpoint) run as
//! `env -i LD_LIBRARY_PATH=<lib> <program> ...` with the pinned programs and library directory; a start also runs under
//! `cpuset -l <core>` (the guest's processor is held to the same core by an argument, `-p`). `env` and `cpuset` replace
//! themselves with the next program, so the process that is started is the VM program, with this user's uid. The only other
//! commands are read-only questions: the machine check's, `kldstat` and a free-space question. Nothing else is ever run. A program that loads or unloads a kernel module is refused by
//! name, and a command that names a VM of another stamp than this session's, or a checkpoint anywhere but this session's
//! checkpoint directory, is refused. A chained session (`with_chain_saves`) has a second checkpoint directory, written
//! once by a restore of the first; each of the two saves is given once and never into the directory being restored.
//! A crash-point session (`with_crash_saves`) has four saves instead: the prepare's, into the checkpoint directory, and one
//! for each of three slices, each into the slice's own point directory and nowhere else; its recoveries never save.
use crate::host::{HostConfig, ALLOWED_CORES};
use crate::layout::{StateLayout, CHECKPOINT_FILES, POINTS, STOPS};
use crate::shape::LimitFrom;
use crate::startcheck::{start_args_ok, LimitRule};
use crate::vmm_version::SETTINGS;
use crate::vmname::{Stamp, VmName};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU8, Ordering};
use std::sync::Arc;

/// The read-only programs of the machine check, by pinned absolute path.
pub const KLDSTAT: &str = "/sbin/kldstat";
pub const SYSCTL: &str = "/sbin/sysctl";
pub const DF: &str = "/bin/df";
/// The settings that may be asked for: two for the machine check, one read for the run's input id (the CPU model), one for a
/// kept save (when the host was started), and four for the free memory before several VMs start.
pub const SYSCTL_NAMES: [&str; 8] = [
    "kern.osrelease",
    "machdep.panic_on_nmi",
    "hw.model",
    "kern.boottime",
    "hw.pagesize",
    "vm.stats.vm.v_free_count",
    "vm.stats.vm.v_inactive_count",
    "kstat.zfs.misc.arcstats.size",
];
/// The programs that are refused by name.
const MODULE_PROGRAMS: [&str; 2] = ["kldload", "kldunload"];
/// A command that may be run, by what it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Approved {
    Bhyve,
    Destroy,
    Checkpoint,
    Kldstat,
    KldstatIdentity,
    /// `kldstat -v -n vmm`: the module's line with the path of the file it was loaded from.
    KldstatVerbose,
    Sysctl,
    /// `sysctl -N hw.vmm.vmx`: the names of the loaded module's settings.
    ModuleSettings,
    FreeSpace,
}

/// Why a command was refused. The text never carries the argument list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The command names a program that loads or unloads a kernel module.
    KernelModule,
    NotAllowed,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::KernelModule => write!(
                f,
                "refused to run a program that loads or unloads kernel modules: an operator does that, never this backend"
            ),
            Refusal::NotAllowed => write!(f, "refused to run a command this backend does not use"),
        }
    }
}

impl std::error::Error for Refusal {}

fn base_name(text: &str) -> &str {
    text.rsplit('/').next().unwrap_or(text)
}

fn names_module_program(arg: &str) -> bool {
    let value = arg.split_once('=').map_or(arg, |(_, v)| v);
    MODULE_PROGRAMS.contains(&base_name(arg)) || MODULE_PROGRAMS.contains(&base_name(value))
}

fn plain(arg: &str) -> bool {
    !arg.contains(['\0', '\n'])
}

fn refuse_module_programs(argv: &[String]) -> Result<(), Refusal> {
    if argv.iter().any(|a| names_module_program(a)) {
        return Err(Refusal::KernelModule);
    }
    if argv.is_empty() || !argv.iter().all(|a| plain(a)) {
        return Err(Refusal::NotAllowed);
    }
    Ok(())
}

/// Whether `argv` is one of the read-only questions the machine check and the free-space check ask, with `kldstat`
/// taken to be the pinned one. These need no host settings, so the machine check can use this without any.
pub fn check_read_only(argv: &[String]) -> Result<Approved, Refusal> {
    check_read_only_with(KLDSTAT, argv)
}

fn check_read_only_with(kldstat: &str, argv: &[String]) -> Result<Approved, Refusal> {
    refuse_module_programs(argv)?;
    let as_strs: Vec<&str> = argv.iter().map(String::as_str).collect();
    match as_strs.as_slice() {
        [program, "-q", "-n", "vmm"] if *program == kldstat => Ok(Approved::Kldstat),
        [program, "-n", "vmm"] if *program == kldstat => Ok(Approved::KldstatIdentity),
        [program, "-v", "-n", "vmm"] if *program == kldstat => Ok(Approved::KldstatVerbose),
        [SYSCTL, "-n", name] if SYSCTL_NAMES.contains(name) => Ok(Approved::Sysctl),
        [SYSCTL, "-N", SETTINGS] => Ok(Approved::ModuleSettings),
        [DF, "-Pk", dir] if !dir.starts_with('-') && !dir.is_empty() => Ok(Approved::FreeSpace),
        _ => Err(Refusal::NotAllowed),
    }
}

const FIRST_SAVE: u8 = 1;
const SECOND_SAVE: u8 = 2;
/// The highest run number a crash-point session's commands name: the prepare, three slices and six recoveries.
pub const MAX_CRASH_RUN: u32 = 10;
/// The VM starts a crash-point session may run: one for each run name. Destroys are not capped here: a refused destroy could
/// strand a running VM, and every destroy already names one of this session's ten VMs, so a bound on their number is the
/// stage's job.
pub const MAX_CRASH_STARTS: u32 = 10;

/// The highest run number, and the VM starts, of a session that stops at chosen branch counts (see `middle_stop`).
pub const MAX_STOP_RUN: u32 = 40;

/// The saves a chained session may run, shared by every copy of the commands that were given it: two for a chained session,
/// one into each checkpoint directory; four for a crash-point session (bit 0 the prepare's, bit `k` slice `k`'s), and its
/// count of VM starts. A save is used up when it is run (`Commands::check_run`), not when it is asked about, and a save
/// that is used is never given again, so a second prepare or a third the save cannot overwrite a checkpoint.
#[derive(Debug, Default)]
pub struct SaveBudget {
    used: AtomicU8,
    starts: AtomicU32,
}

impl SaveBudget {
    pub fn new() -> SaveBudget {
        SaveBudget::default()
    }

    /// Takes `save`; false when it was already taken.
    fn take(&self, save: u8) -> bool {
        self.used.fetch_or(save, Ordering::SeqCst) & save == 0
    }

    /// Takes one VM start of at most `limit`; false when the limit is already used. A start refused takes nothing.
    fn take_start(&self, limit: u32) -> bool {
        let mut seen = self.starts.load(Ordering::SeqCst);
        loop {
            if seen >= limit {
                return false;
            }
            match self
                .starts
                .compare_exchange(seen, seen + 1, Ordering::SeqCst, Ordering::SeqCst)
            {
                Ok(_) => return true,
                Err(now) => seen = now,
            }
        }
    }
}

/// What a crash-point session's commands are allowed, beyond a chained session's.
#[derive(Debug, Clone)]
struct CrashMode {
    /// The point whose slice these commands are (1 to `POINTS`), set only by `with_slice`; the prepare and every recovery
    /// have none, and so save into no point directory.
    slice: Option<u8>,
    /// Where each point's checkpoint is kept: the only directories a slice may save into, one each.
    point_dirs: Vec<PathBuf>,
    /// The VM starts the session may run.
    max_starts: u32,
    /// A session that stops at chosen branch counts: its point directories hold saves at a branch count, which are restored as such.
    at_count: bool,
}

/// Builds argument lists and checks them, for one session stamp.
#[derive(Debug, Clone)]
pub struct Commands {
    host: HostConfig,
    stamp: Stamp,
    checkpoint_dir: PathBuf,
    chain_dir: PathBuf,
    /// This stamp's own checkpoint directory, the prepare's: the only one a restore may save a second checkpoint from.
    prepare_dir: PathBuf,
    /// Set for a chained session: the prepare saves into the checkpoint directory, a restore of it saves into the chain
    /// directory, and each save is run once. Without it the chain directory is not a target.
    saves: Option<Arc<SaveBudget>>,
    /// The checkpoint directory was set by `with_checkpoint_dir`: these commands restore it, so they may not save into it.
    restoring: bool,
    /// Set for a crash-point session (crash-point mode only); absent in every other mode, whose behaviour is unchanged.
    crash: Option<CrashMode>,
    /// The highest run number a name may carry; `None` outside a crash-point session.
    max_run: Option<u32>,
    /// The branch limit the VM starts of these commands must carry, when the target's limit is counted from the checkpoint
    /// (`Some(None)` for no limit, the prepare's). `None` is not told: every start is then refused. Not read when the limit
    /// is counted from power-on, where it is the target's own.
    start_limit: Option<Option<u64>>,
    /// The one directory whose save was taken at a branch count and may be restored by commands that are no stops session's.
    point_dir: Option<PathBuf>,
    /// For a stops session: the kept save it may stop a restore of, beside the save of its own prepare.
    stop_base: Option<PathBuf>,
}

fn shown(path: &Path) -> String {
    path.display().to_string()
}

/// The checkpoint argument that saves into `dir`.
fn save_target(dir: &Path) -> String {
    format!("--checkpoint={}", dir.join("boot").display())
}

impl Commands {
    pub fn new(host: &HostConfig, stamp: &Stamp) -> Commands {
        let layout = StateLayout::new(&host.state_dir, host.session_stamp.is_some());
        Commands {
            checkpoint_dir: layout.checkpoint_dir(stamp),
            chain_dir: layout.chain_checkpoint_dir(stamp),
            prepare_dir: layout.checkpoint_dir(stamp),
            host: host.clone(),
            stamp: stamp.clone(),
            saves: None,
            restoring: false,
            crash: None,
            max_run: None,
            start_limit: None,
            point_dir: None,
            stop_base: None,
        }
    }

    /// The same commands for restores of the save in `dir`, which was taken at a branch count.
    pub fn with_point_dir(self, dir: Option<&Path>) -> Commands {
        Commands {
            point_dir: dir.map(Path::to_path_buf),
            ..self
        }
    }

    /// The same commands for a stops session whose first save is a kept one, in `dir`. Nothing is ever saved into it.
    pub fn with_stop_base(self, dir: Option<&Path>) -> Commands {
        Commands {
            stop_base: dir.map(Path::to_path_buf),
            ..self
        }
    }

    /// The same commands for starts that carry `limit` as their branch limit (`None` for no limit), for a target whose
    /// limit is counted from the checkpoint: the prepare's commands are given `None`, a restore's the limit for its
    /// checkpoint (`VmShape::trial_limit`). Without it such a target's starts are all refused.
    pub fn with_start_limit(self, limit: Option<u64>) -> Commands {
        Commands {
            start_limit: Some(limit),
            ..self
        }
    }

    /// The limit a start must carry, by the rule of the host's shape (see `startcheck::start_args_ok`).
    fn expected_limit(&self) -> LimitRule {
        match (self.host.shape.limit_from(), self.start_limit) {
            (LimitFrom::PowerOn, _) => LimitRule::PowerOn(self.host.shape.branch_limit()),
            (LimitFrom::Checkpoint, Some(told)) => LimitRule::Exactly(told),
            (LimitFrom::Checkpoint, None) => LimitRule::Untold,
        }
    }

    /// The same commands for a chained session, whose two saves are `saves`: one into the checkpoint directory by commands
    /// that do not restore it, one into the chain directory by commands that restore the checkpoint directory.
    pub fn with_chain_saves(self, saves: Arc<SaveBudget>) -> Commands {
        Commands {
            saves: Some(saves),
            ..self
        }
    }

    /// The same commands for a crash-point session, whose four saves and ten starts are `saves`: the prepare saves into the
    /// checkpoint directory; a slice (`with_slice`) saves into its own point directory; a recovery saves nowhere. Names
    /// carry run numbers 1 to `MAX_CRASH_RUN` only.
    pub fn with_crash_saves(self, saves: Arc<SaveBudget>) -> Commands {
        let layout = StateLayout::new(&self.host.state_dir, self.host.session_stamp.is_some());
        let point_dirs = (1..=POINTS)
            .filter_map(|k| layout.point_checkpoint_dir(&self.stamp, k))
            .collect();
        Commands {
            saves: Some(saves),
            crash: Some(CrashMode {
                slice: None,
                point_dirs,
                max_starts: MAX_CRASH_STARTS,
                at_count: false,
            }),
            max_run: Some(MAX_CRASH_RUN),
            ..self
        }
    }

    /// The same commands for a session that stops at chosen branch counts (experimental, off unless asked for): as a
    /// crash-point session, with `STOPS` slices, `MAX_STOP_RUN` names and starts, and a save of a slice restored with
    /// `kind=fence`. No other commands may restore with that kind.
    pub fn with_stop_saves(self, saves: Arc<SaveBudget>) -> Commands {
        let layout = StateLayout::new(&self.host.state_dir, self.host.session_stamp.is_some());
        let point_dirs = (1..=STOPS)
            .filter_map(|k| layout.stop_checkpoint_dir(&self.stamp, k))
            .collect();
        Commands {
            saves: Some(saves),
            crash: Some(CrashMode {
                slice: None,
                point_dirs,
                max_starts: MAX_STOP_RUN,
                at_count: true,
            }),
            max_run: Some(MAX_STOP_RUN),
            ..self
        }
    }

    /// The one kind of stop these commands may restore: `fence` when they restore one of such a session's saves at a branch count.
    fn restore_kind(&self) -> &'static str {
        match &self.crash {
            Some(c) if c.at_count && c.point_dirs.contains(&self.checkpoint_dir) => "fence",
            None if self.point_dir.as_ref() == Some(&self.checkpoint_dir) => "fence",
            _ => "ready",
        }
    }

    /// These commands as slice `point`'s: a restore of the prepare's checkpoint that may save once into that point's
    /// directory. Call it after `with_checkpoint_dir`, which takes it away; a point outside 1 to `POINTS` gives no save.
    pub fn with_slice(self, point: u8) -> Commands {
        Commands {
            crash: self.crash.map(|c| CrashMode {
                slice: (1..=c.point_dirs.len())
                    .contains(&usize::from(point))
                    .then_some(point),
                ..c
            }),
            ..self
        }
    }

    /// What every VM command starts with: `env -i LD_LIBRARY_PATH=<lib>`, which clears the environment and gives the
    /// pinned library directory.
    fn clean_env_prefix(&self) -> Vec<String> {
        vec![
            shown(&self.host.env),
            "-i".to_string(),
            format!("LD_LIBRARY_PATH={}", self.host.lib_dir.display()),
        ]
    }

    /// The same commands for a checkpoint that is kept in `dir`: a restore named under a stamp of its own still restores the
    /// checkpoint of the prepare.
    pub fn with_checkpoint_dir(self, dir: &Path) -> Commands {
        Commands {
            checkpoint_dir: dir.to_path_buf(),
            restoring: true,
            // Moving to another checkpoint directory takes a slice's save away: `with_slice` gives it back, once.
            crash: self.crash.map(|c| CrashMode { slice: None, ..c }),
            ..self
        }
    }

    /// Start a VM on the pinned core: the pinned `bhyve` with `args`, whose last element is the VM's name.
    pub fn bhyve(&self, args: &[String]) -> Vec<String> {
        let mut argv = self.clean_env_prefix();
        argv.extend([
            shown(&self.host.cpuset),
            "-l".to_string(),
            self.host.core.to_string(),
            shown(&self.host.bhyve),
        ]);
        argv.extend_from_slice(args);
        argv
    }

    pub fn destroy(&self, name: &VmName) -> Vec<String> {
        let mut argv = self.clean_env_prefix();
        argv.extend([
            shown(&self.host.bhyvectl),
            "--destroy".to_string(),
            format!("--vm={name}"),
        ]);
        argv
    }

    /// Checkpoint a running VM into this session's checkpoint directory.
    pub fn checkpoint(&self, name: &VmName) -> Vec<String> {
        self.save_into(&self.checkpoint_dir, name)
    }

    /// Checkpoint a running VM into this session's chain directory (see `StateLayout::chain_checkpoint_dir`).
    pub fn checkpoint_c2(&self, name: &VmName) -> Vec<String> {
        self.save_into(&self.chain_dir, name)
    }

    /// Checkpoint a running VM into this slice's own point directory; `None` for commands that are no slice's.
    pub fn checkpoint_point(&self, name: &VmName) -> Option<Vec<String>> {
        let dir = self.slice_dir()?;
        Some(self.save_into(dir, name))
    }

    /// The one rule that says where a crash-point session's commands may save, and with which budget bit: the prepare
    /// (commands that restore nothing and are no slice's) into the checkpoint directory with bit 1; slice `k` (a restore
    /// of the prepare's own directory, given point `k`) into point `k`'s directory with bit `1 << k`; nothing for any other
    /// commands. Both the approval of a target and the slot a save takes are read from this, so they cannot disagree.
    fn crash_save_plan(&self) -> Option<(&Path, u8)> {
        let crash = self.crash.as_ref()?;
        if !self.restoring {
            return crash
                .slice
                .is_none()
                .then_some((self.checkpoint_dir.as_path(), FIRST_SAVE));
        }
        let point = crash.slice?;
        if self.checkpoint_dir != self.prepare_dir && !self.stops_from_here(crash, point) {
            return None;
        }
        let dir = crash.point_dirs.get(usize::from(point).checked_sub(1)?)?;
        Some((dir.as_path(), 1 << point))
    }

    /// Whether slice `point` of a stops session may restore the save in the checkpoint directory when that is not the
    /// prepare's: the kept save it was told of, or the save of an earlier slot.
    fn stops_from_here(&self, crash: &CrashMode, point: u8) -> bool {
        let earlier = usize::from(point)
            .saturating_sub(1)
            .min(crash.point_dirs.len());
        crash.at_count
            && (self.stop_base.as_ref() == Some(&self.checkpoint_dir)
                || crash.point_dirs[..earlier].contains(&self.checkpoint_dir))
    }

    /// The point directory of the slice these commands are, if they are one.
    fn slice_dir(&self) -> Option<&Path> {
        let crash = self.crash.as_ref()?;
        crash.slice?;
        self.crash_save_plan().map(|(dir, _)| dir)
    }

    fn save_into(&self, dir: &Path, name: &VmName) -> Vec<String> {
        let mut argv = self.clean_env_prefix();
        argv.extend([
            shown(&self.host.bhyvectl),
            save_target(dir),
            format!("--vm={name}"),
        ]);
        argv
    }

    /// Whether the `vmm` module is loaded, asked of the pinned `kldstat`. The machine check has no host settings to take
    /// a path from, and `check_read_only` accepts exactly this question for the pinned program.
    pub fn pinned_kldstat() -> Vec<String> {
        [KLDSTAT, "-q", "-n", "vmm"].map(String::from).to_vec()
    }

    /// Whether the `vmm` module is loaded.
    pub fn kldstat(&self) -> Vec<String> {
        vec![
            shown(&self.host.kldstat),
            "-q".into(),
            "-n".into(),
            "vmm".into(),
        ]
    }

    /// What the loaded `vmm` module is: its line of the module list.
    pub fn kldstat_identity(&self) -> Vec<String> {
        vec![shown(&self.host.kldstat), "-n".into(), "vmm".into()]
    }

    /// What the loaded `vmm` module is, with the path of its file.
    pub fn kldstat_verbose(&self) -> Vec<String> {
        vec![
            shown(&self.host.kldstat),
            "-v".into(),
            "-n".into(),
            "vmm".into(),
        ]
    }

    pub fn sysctl(name: &str) -> Vec<String> {
        [SYSCTL, "-n", name].map(String::from).to_vec()
    }

    /// The names of the loaded module's settings, which tell its version (see `vmm_version`).
    pub fn module_settings() -> Vec<String> {
        [SYSCTL, "-N", SETTINGS].map(String::from).to_vec()
    }

    pub fn free_space(dir: &Path) -> Vec<String> {
        vec![DF.to_string(), "-Pk".to_string(), shown(dir)]
    }

    /// Whether `argv` is exactly one of the shapes this backend runs.
    pub fn check(&self, argv: &[String]) -> Result<Approved, Refusal> {
        refuse_module_programs(argv)?;
        let prefix = self.clean_env_prefix();
        if let Some(rest) = argv.strip_prefix(prefix.as_slice()) {
            return self.check_vm_command(rest);
        }
        check_read_only_with(&shown(&self.host.kldstat), argv)
    }

    fn named(&self, text: &str) -> bool {
        VmName::parse(text).is_some_and(|n| n.stamp() == self.stamp && n.within(self.max_run))
    }

    fn check_vm_command(&self, rest: &[String]) -> Result<Approved, Refusal> {
        // The caller has already refused module programs and unprintable arguments.
        let cpuset = shown(&self.host.cpuset);
        if rest.first() == Some(&cpuset) {
            return self.check_start(&rest[1..]);
        }
        let (program, args) = rest.split_first().ok_or(Refusal::NotAllowed)?;
        if *program != shown(&self.host.bhyvectl) {
            return Err(Refusal::NotAllowed);
        }
        let vm = |arg: &String| arg.strip_prefix("--vm=").is_some_and(|n| self.named(n));
        match args {
            [flag, name] if flag == "--destroy" && vm(name) => Ok(Approved::Destroy),
            [t, name] if self.save_target_ok(t) && vm(name) => Ok(Approved::Checkpoint),
            _ => Err(Refusal::NotAllowed),
        }
    }

    /// Whether `target` (a `--checkpoint=` argument) is where these commands may save. Commands that restore the checkpoint
    /// directory never save into it: in a chained session they save only into the chain directory (never when that is the
    /// directory restored), and otherwise they save nowhere. The others save into the checkpoint directory.
    fn save_target_ok(&self, target: &str) -> bool {
        if self.crash.is_some() {
            return self.crash_target_ok(target);
        }
        match (&self.saves, self.restoring) {
            // Only a restore of the prepare's own directory saves, and only into the chain directory.
            (Some(_), true) => {
                self.checkpoint_dir == self.prepare_dir
                    && self.prepare_dir != self.chain_dir
                    && target == save_target(&self.chain_dir)
            }
            (None, true) => false,
            (_, false) => target == save_target(&self.checkpoint_dir),
        }
    }

    /// A crash-point session saves in two ways only (see `crash_save_plan`); the target must be exactly the one that plan names,
    /// which is built from the commands themselves and never from the argument text.
    fn crash_target_ok(&self, target: &str) -> bool {
        self.crash_save_plan()
            .is_some_and(|(dir, _)| target == save_target(dir))
    }

    /// Whether `argv` is one of the shapes, and, if it is a save, whether the session still has that save to give: the
    /// answer to ask when the command is about to be run. A save that is approved is used up, even if the command then
    /// fails, because it may have written some of the directory. A save through a link is refused, whatever the link
    /// points at.
    pub fn check_run(&self, argv: &[String]) -> Result<Approved, Refusal> {
        let approved = self.check(argv)?;
        if approved == Approved::Bhyve && !self.take_crash_start() {
            return Err(Refusal::NotAllowed);
        }
        if approved == Approved::Checkpoint {
            if self.saves.is_some() && self.checkpoint_exists(self.save_slot(argv).0) {
                return Err(Refusal::NotAllowed);
            }
            self.use_save(argv)?;
        }
        Ok(approved)
    }

    /// Takes one VM start of a crash-point session's ten; every other session has no such count.
    fn take_crash_start(&self) -> bool {
        match (&self.crash, &self.saves) {
            (Some(crash), Some(saves)) => saves.take_start(crash.max_starts),
            _ => true,
        }
    }

    /// The one place that works out which save `argv` is and where it writes: the chain directory and the second save when
    /// a chained, restoring session saves into the chain directory, the checkpoint directory and the first save otherwise.
    /// A crash-point session decides by what the commands are (the slice's point directory and its own bit, or the
    /// checkpoint directory and the prepare's bit), never by the text of `argv`.
    fn save_slot(&self, argv: &[String]) -> (&Path, u8) {
        if self.crash.is_some() {
            // Only asked about an approved save, which always has a plan; the fall-back is never reached.
            return self
                .crash_save_plan()
                .unwrap_or((&self.checkpoint_dir, FIRST_SAVE));
        }
        if self.saves.is_some() && self.restoring && argv.contains(&save_target(&self.chain_dir)) {
            (&self.chain_dir, SECOND_SAVE)
        } else {
            (&self.checkpoint_dir, FIRST_SAVE)
        }
    }

    /// Whether any of a checkpoint's three files is already in `dir` (a link counts). In a chained session the budget is in
    /// memory, so this is what stops a relaunched driver, or a retry after a save that began, from writing over a
    /// checkpoint a restore depends on. Sessions that are not chained are not asked.
    fn checkpoint_exists(&self, dir: &Path) -> bool {
        StateLayout::checkpoint_present(dir)
    }

    fn use_save(&self, argv: &[String]) -> Result<(), Refusal> {
        let Some(saves) = &self.saves else {
            return Ok(());
        };
        let (dir, save) = self.save_slot(argv);
        if self.through_link(dir) || !saves.take(save) {
            return Err(Refusal::NotAllowed);
        }
        Ok(())
    }

    /// Whether the checkpoint directory `dir`, a directory of it below the state directory, or any of the three files a
    /// save writes, is a link now. Only the state at the time of asking is seen: the command runs a moment later.
    fn through_link(&self, dir: &Path) -> bool {
        let is_link =
            |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink());
        dir.ancestors()
            .take_while(|p| *p != self.host.state_dir && p.starts_with(&self.host.state_dir))
            .any(is_link)
            || CHECKPOINT_FILES.iter().any(|f| is_link(&dir.join(f)))
    }

    /// `-l <core> <bhyve> <args...>` after the `cpuset` program.
    fn check_start(&self, rest: &[String]) -> Result<Approved, Refusal> {
        let [flag, core, program, args @ ..] = rest else {
            return Err(Refusal::NotAllowed);
        };
        let core_ok =
            core == &self.host.core.to_string() && ALLOWED_CORES.contains(&self.host.core);
        if flag != "-l" || !core_ok || *program != shown(&self.host.bhyve) {
            return Err(Refusal::NotAllowed);
        }
        let layout = StateLayout::new(&self.host.state_dir, self.host.session_stamp.is_some());
        if !start_args_ok(
            &self.host,
            &layout,
            &self.stamp,
            &self.checkpoint_dir,
            self.max_run,
            self.expected_limit(),
            self.restore_kind(),
            args,
        ) {
            return Err(Refusal::NotAllowed);
        }
        Ok(Approved::Bhyve)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The machine check's question is built without host settings, and it is one the read-only check approves. (The
    /// machine check itself is compiled only for FreeBSD, so this is what a build on another system can pin.)
    #[test]
    fn the_machine_checks_module_question_is_approved_for_the_pinned_program() {
        assert_eq!(
            check_read_only(&Commands::pinned_kldstat()),
            Ok(Approved::Kldstat)
        );
        assert_eq!(Commands::pinned_kldstat()[0], KLDSTAT);
    }

    #[test]
    fn a_stop_starts_only_from_the_prepares_save_the_named_kept_one_or_an_earlier_stop() {
        let budget = || Arc::new(SaveBudget::new());
        let layout = StateLayout::new(Path::new("/w/state"), false);
        let slot = |k| layout.stop_checkpoint_dir(&stamp(), k).unwrap();
        let kept = Path::new("/w/state/kept/aa");
        let base = || {
            commands()
                .with_stop_base(Some(kept))
                .with_stop_saves(budget())
        };
        let saves = |c: Commands| {
            c.checkpoint_point(&name(3))
                .is_some_and(|argv| c.check(&argv) == Ok(Approved::Checkpoint))
        };
        let from = |dir: &Path, k| base().with_checkpoint_dir(dir).with_slice(k);
        assert!(saves(from(&layout.checkpoint_dir(&stamp()), 1)));
        assert!(saves(from(kept, 1)));
        assert!(saves(from(&slot(1), 2)));
        for (dir, k) in [
            (slot(1), 1),
            (slot(2), 1),
            (PathBuf::from("/w/state/kept/bb"), 1),
            (layout.chain_checkpoint_dir(&stamp()), 1),
        ] {
            assert!(!saves(from(&dir, k)), "{} {k}", dir.display());
        }
        // A crash-point session never starts a slice from any of them.
        let crash = commands()
            .with_stop_base(Some(kept))
            .with_crash_saves(budget());
        assert!(!saves(crash.with_checkpoint_dir(kept).with_slice(1)));
    }

    #[test]
    fn a_save_at_a_count_is_restored_as_one_only_from_the_directory_that_was_named() {
        let point = Path::new("/w/state/ckpt-s1/x");
        let c = commands().with_point_dir(Some(point));
        assert_eq!(c.restore_kind(), "ready");
        assert_eq!(c.clone().with_checkpoint_dir(point).restore_kind(), "fence");
        let other = Path::new("/w/state/ckpt-s2/x");
        assert_eq!(c.with_checkpoint_dir(other).restore_kind(), "ready");
        assert_eq!(
            commands().with_checkpoint_dir(point).restore_kind(),
            "ready"
        );
    }

    #[test]
    fn one_function_names_the_slot_and_directory_of_a_save() {
        let prepare = commands().with_chain_saves(Arc::new(SaveBudget::new()));
        let n = name(2);
        assert_eq!(
            prepare.save_slot(&prepare.checkpoint(&n)),
            (prepare.checkpoint_dir.as_path(), FIRST_SAVE)
        );
        let slice = prepare.clone().with_checkpoint_dir(&prepare.checkpoint_dir);
        assert_eq!(
            slice.save_slot(&slice.checkpoint_c2(&n)),
            (slice.chain_dir.as_path(), SECOND_SAVE)
        );
        // Not chained: always the first slot, even for a chain-shaped command.
        let plain = commands().with_checkpoint_dir(Path::new("/w/state/ckpt"));
        assert_eq!(plain.save_slot(&plain.checkpoint_c2(&n)).1, FIRST_SAVE);
    }

    fn host() -> HostConfig {
        HostConfig::new(
            "/w/bin/bhyve".into(),
            "/w/bin/bhyvectl".into(),
            "/w/lib".into(),
            "/w/state".into(),
            "/w/img/kernel".into(),
            "/w/img/initrd".into(),
        )
    }

    fn stamp() -> Stamp {
        Stamp::parse("20261123T1530Z").unwrap()
    }

    fn commands() -> Commands {
        Commands::new(&host(), &stamp())
    }

    fn name(run: u32) -> VmName {
        VmName::new(&stamp(), run).unwrap()
    }

    fn strings(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|p| p.to_string()).collect()
    }

    /// A start with few options; one without `-p` is refused.
    fn start_args(n: &VmName) -> Vec<String> {
        let run = format!(
            "/w/state/runs/{}/r{:02}",
            n.stamp().as_str(),
            n.run_number()
        );
        strings(&[
            "-c",
            "1",
            "-o",
            "dhyve.director.enabled=true",
            "-f",
            &format!("name=opt/hs/seed,file={run}/fwcfg/seed"),
            "-p",
            "0:1",
            n.as_str(),
        ])
    }

    #[test]
    fn only_a_machine_from_a_save_at_a_count_may_be_given_a_request() {
        let point = Path::new("/w/state/ckpt-s1/x");
        let n = name(4);
        let args = |file: &str| {
            let mut args = start_args(&n);
            let field = format!("name=opt/hs/ask,file={file}");
            args.splice(0..0, strings(&["-f", &field]));
            args
        };
        let run = format!("/w/state/runs/{}/r04", n.stamp().as_str());
        let own = format!("{run}/fwcfg/ask");
        let approved = |c: &Commands, file: &str| c.check(&c.bhyve(&args(file))).is_ok();
        let from_point = commands()
            .with_point_dir(Some(point))
            .with_checkpoint_dir(point);
        assert!(approved(&from_point, &own));
        assert!(!approved(&from_point, "/etc/passwd"));
        assert!(!approved(&commands(), &own), "the prepare or a trial");
        let trial = commands().with_point_dir(Some(point));
        assert!(!approved(&trial, &own));
    }

    #[test]
    fn the_vm_commands_have_exactly_the_clean_environment_wrapper_shape() {
        let c = commands();
        let wrapper = ["/usr/bin/env", "-i", "LD_LIBRARY_PATH=/w/lib"];
        let mut destroy = strings(&wrapper);
        destroy.extend(strings(&[
            "/w/bin/bhyvectl",
            "--destroy",
            "--vm=vmvx_20261123T1530Z_XB_r04",
        ]));
        assert_eq!(c.destroy(&name(4)), destroy);
        let mut checkpoint = strings(&wrapper);
        checkpoint.extend(strings(&[
            "/w/bin/bhyvectl",
            "--checkpoint=/w/state/ckpt/20261123T1530Z/boot",
            "--vm=vmvx_20261123T1530Z_XB_r01",
        ]));
        assert_eq!(c.checkpoint(&name(1)), checkpoint);
        let mut start = strings(&wrapper);
        start.extend(strings(&[
            "/usr/bin/cpuset",
            "-l",
            "1",
            "/w/bin/bhyve",
            "-c",
            "1",
        ]));
        assert_eq!(c.bhyve(&strings(&["-c", "1"])), start);
    }

    #[test]
    fn every_command_it_builds_is_approved_as_what_it_is() {
        let c = commands();
        let n = name(4);
        assert_eq!(c.check(&c.destroy(&n)), Ok(Approved::Destroy));
        assert_eq!(c.check(&c.checkpoint(&name(1))), Ok(Approved::Checkpoint));
        assert_eq!(c.check(&c.bhyve(&start_args(&n))), Ok(Approved::Bhyve));
        assert_eq!(c.check(&c.kldstat()), Ok(Approved::Kldstat));
        assert_eq!(
            c.check(&c.kldstat_identity()),
            Ok(Approved::KldstatIdentity)
        );
        assert_eq!(c.check(&c.kldstat_verbose()), Ok(Approved::KldstatVerbose));
        assert_eq!(
            c.check(&Commands::sysctl("kern.module_path")),
            Err(Refusal::NotAllowed)
        );
        assert_eq!(
            c.check(&Commands::sysctl("kern.osrelease")),
            Ok(Approved::Sysctl)
        );
        assert_eq!(
            c.check(&Commands::sysctl("machdep.panic_on_nmi")),
            Ok(Approved::Sysctl)
        );
        assert_eq!(
            c.check(&Commands::module_settings()),
            Ok(Approved::ModuleSettings)
        );
        for argv in [
            ["/sbin/sysctl", "-N", "hw.vmm"],
            ["/sbin/sysctl", "-n", "hw.vmm.vmx"],
            ["/sbin/sysctl", "-N", "hw.vmm.vmx.det_timer_margin=1"],
            ["sysctl", "-N", "hw.vmm.vmx"],
        ] {
            assert_eq!(c.check(&argv.map(String::from)), Err(Refusal::NotAllowed));
        }
        assert_eq!(
            c.check(&Commands::free_space(&PathBuf::from("/w/state"))),
            Ok(Approved::FreeSpace)
        );
    }

    #[test]
    fn a_session_with_its_own_stamp_keeps_its_checkpoint_in_the_ckpt_directory() {
        let mut h = host();
        h.session_stamp = Some(stamp());
        let c = Commands::new(&h, &stamp());
        assert!(c
            .checkpoint(&name(1))
            .contains(&"--checkpoint=/w/state/ckpt/boot".to_string()));
        assert_eq!(c.check(&c.checkpoint(&name(1))), Ok(Approved::Checkpoint));
    }

    #[test]
    fn module_programs_are_refused_by_name_whatever_the_path_or_wrapper() {
        let c = commands();
        for argv in [
            strings(&["/sbin/kldload", "/w/bin/vmm.ko"]),
            strings(&["/sbin/kldunload", "vmm"]),
            strings(&["kldload", "vmm"]),
            strings(&["/tmp/anywhere/kldunload", "vmm"]),
            strings(&["/usr/bin/env", "-i", "/sbin/kldload", "/w/bin/vmm.ko"]),
            strings(&[
                "/usr/bin/env",
                "-i",
                "LD_LIBRARY_PATH=/w/lib",
                "/sbin/kldunload",
                "vmm",
            ]),
            strings(&["/bin/sh", "-c", "x", "--prog=/sbin/kldload"]),
        ] {
            assert_eq!(c.check(&argv), Err(Refusal::KernelModule), "{argv:?}");
        }
    }

    /// No shape that is approved can start a program that loads a module, whatever is put in any place of an argument
    /// list. Every combination of a prefix, a program and a tail is tried; an approved one must name only the pinned
    /// programs, and none may carry a module program anywhere.
    #[test]
    fn no_argument_shape_can_cause_a_module_load() {
        let c = commands();
        let n = name(2);
        let mut seeds: Vec<Vec<String>> = vec![
            c.destroy(&n),
            c.checkpoint(&name(1)),
            c.bhyve(&start_args(&n)),
            c.kldstat(),
            c.kldstat_identity(),
            c.kldstat_verbose(),
            Commands::sysctl("kern.osrelease"),
            Commands::free_space(Path::new("/w/state")),
        ];
        let intruders = [
            "/sbin/kldload",
            "kldunload",
            "/x/kldload",
            "--vm=/sbin/kldload",
            "-o=kldunload",
        ];
        let mut all = seeds.clone();
        for seed in seeds.drain(..) {
            for at in 0..=seed.len() {
                for intruder in intruders {
                    let mut inserted = seed.clone();
                    inserted.insert(at, intruder.to_string());
                    all.push(inserted);
                    if at < seed.len() {
                        let mut replaced = seed.clone();
                        replaced[at] = intruder.to_string();
                        all.push(replaced);
                    }
                }
            }
        }
        let programs = [
            "/usr/bin/env",
            "/usr/bin/cpuset",
            "/w/bin/bhyve",
            "/w/bin/bhyvectl",
            "/sbin/kldstat",
            "/sbin/sysctl",
            "/bin/df",
        ];
        for argv in &all {
            let verdict = c.check(argv);
            let module = argv.iter().any(|a| names_module_program(a));
            if module {
                assert_eq!(verdict, Err(Refusal::KernelModule), "{argv:?}");
            }
            if verdict.is_ok() {
                assert!(!module, "{argv:?}");
                assert!(
                    argv.iter().all(|a| programs.contains(&a.as_str())
                        || !a.starts_with('/')
                        || a.starts_with("/w/")
                        || a.starts_with("--")),
                    "{argv:?}"
                );
            }
        }
        assert!(all.len() > 100);
    }

    #[test]
    fn a_command_that_is_not_one_of_the_shapes_is_refused() {
        let c = commands();
        let n = name(4);
        let good = c.destroy(&n);
        let edit = |at: usize, text: &str| {
            let mut v = good.clone();
            v[at] = text.to_string();
            v
        };
        let without_i = {
            let mut v = good.clone();
            v.remove(1);
            v
        };
        let under_sudo = {
            let mut v = strings(&["/usr/local/bin/sudo", "-n"]);
            v.extend(good.clone());
            v
        };
        let extra_env = {
            let mut v = good.clone();
            v.insert(3, "HOME=/root".into());
            v
        };
        let start = c.bhyve(&start_args(&n));
        let start_without_cpuset = {
            let mut v = start.clone();
            v.drain(3..6);
            v
        };
        let start_other_core = {
            let mut v = start.clone();
            v[5] = "0".into();
            v
        };
        let start_other_option = {
            let mut args = start_args(&n);
            args.insert(0, "-o".into());
            args.insert(1, "evil.option=1".into());
            c.bhyve(&args)
        };
        let start_other_flag = c.bhyve(&strings(&["-x", "1", n.as_str()]));
        let start_other_stamp = c.bhyve(&start_args(
            &VmName::new(&Stamp::parse("20261124T0000Z").unwrap(), 2).unwrap(),
        ));
        let other_stamp = VmName::new(&Stamp::parse("20261124T0000Z").unwrap(), 2).unwrap();
        for (what, argv) in [
            ("no -i", without_i),
            ("under sudo", under_sudo),
            ("other lib", edit(2, "LD_LIBRARY_PATH=/usr/lib")),
            ("extra env", extra_env),
            ("other flag", edit(4, "--create")),
            ("plain name", edit(5, "--vm=hs_1")),
            ("other stamp destroy", c.destroy(&other_stamp)),
            ("other stamp checkpoint", c.checkpoint(&other_stamp)),
            ("other program", edit(3, "/bin/sh")),
            (
                "no wrapper",
                strings(&["/w/bin/bhyve", "-c", "1", n.as_str()]),
            ),
            ("no cpuset", start_without_cpuset),
            ("other core", start_other_core),
            ("other option", start_other_option),
            ("other start flag", start_other_flag),
            ("other stamp start", start_other_stamp),
            ("no name", c.bhyve(&strings(&["-c", "1"]))),
            ("empty", Vec::new()),
            ("sysctl write", strings(&["/sbin/sysctl", "-w", "x=1"])),
            (
                "other sysctl",
                strings(&["/sbin/sysctl", "-n", "kern.ostype"]),
            ),
            ("kldstat other", strings(&["/sbin/kldstat", "-v"])),
            ("df option", strings(&["/bin/df", "-Pk", "-x"])),
            ("newline", strings(&["/bin/df", "-Pk", "a\nb"])),
        ] {
            assert_eq!(c.check(&argv), Err(Refusal::NotAllowed), "{what}");
        }
        let elsewhere = {
            let mut v = c.checkpoint(&name(1));
            v[4] = "--checkpoint=/w/state/ckpt/other/boot".into();
            v
        };
        let traversing = {
            let mut v = c.checkpoint(&name(1));
            v[4] = "--checkpoint=/w/state/ckpt/20261123T1530Z/../x/boot".into();
            v
        };
        for argv in [elsewhere, traversing] {
            assert_eq!(c.check(&argv), Err(Refusal::NotAllowed));
        }
    }

    #[test]
    fn refusals_say_nothing_about_the_argument_list() {
        let text = Refusal::NotAllowed.to_string();
        assert!(!text.contains("--"));
        assert!(Refusal::KernelModule.to_string().contains("kernel modules"));
    }

    /// The crash-point session's commands (crash-point mode): the allow-list tests of the save target and the run names.
    mod crash {
        use super::*;
        use crate::layout::POINTS;

        fn scratch(tag: &str) -> PathBuf {
            let dir =
                std::env::temp_dir().join(format!("hs-dhyve-cmd-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            dir
        }

        fn host_in(state: &Path) -> HostConfig {
            let mut h = host();
            h.state_dir = state.to_path_buf();
            h
        }

        fn prepare_in(state: &Path, budget: &Arc<SaveBudget>) -> Commands {
            Commands::new(&host_in(state), &stamp()).with_crash_saves(Arc::clone(budget))
        }

        fn point_dir(c: &Commands, k: u8) -> PathBuf {
            StateLayout::new(&c.host.state_dir, false)
                .point_checkpoint_dir(&c.stamp, k)
                .unwrap()
        }

        /// The commands of slice `k`: a restore of c1 that may save into point `k`'s directory.
        fn slice(prepare: &Commands, k: u8) -> Commands {
            prepare
                .clone()
                .with_checkpoint_dir(&prepare.prepare_dir)
                .with_slice(k)
        }

        /// The commands of a recovery of c(pk): a restore of point k's directory.
        fn recovery(prepare: &Commands, k: u8) -> Commands {
            prepare.clone().with_checkpoint_dir(&point_dir(prepare, k))
        }

        fn fresh() -> (PathBuf, Arc<SaveBudget>, Commands) {
            static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let tag = format!("c{}", N.fetch_add(1, Ordering::SeqCst));
            let state = scratch(&tag);
            let budget = Arc::new(SaveBudget::new());
            let prepare = prepare_in(&state, &budget);
            (state, budget, prepare)
        }

        /// A start of `run` in `c`'s own state directory.
        fn start_in(c: &Commands, run: u32) -> Vec<String> {
            let n = name(run);
            let runs = format!(
                "{}/runs/{}/r{run:02}",
                c.host.state_dir.display(),
                stamp().as_str()
            );
            c.bhyve(&strings(&[
                "-c",
                "1",
                "-o",
                "dhyve.director.enabled=true",
                "-f",
                &format!("name=opt/hs/seed,file={runs}/fwcfg/seed"),
                "-p",
                "0:1",
                n.as_str(),
            ]))
        }

        fn save(c: &Commands, dir: &Path, run: u32) -> Vec<String> {
            c.save_into(dir, &name(run))
        }

        #[test]
        fn a_slice_saves_into_its_own_point_directory_and_nowhere_else() {
            let (_s, _b, prepare) = fresh();
            let sl1 = slice(&prepare, 1);
            let own = sl1.checkpoint_point(&name(2)).unwrap();
            assert_eq!(sl1.check_run(&own), Ok(Approved::Checkpoint));
            let sl2 = slice(&prepare, 2);
            let other = save(&sl2, &point_dir(&prepare, 2), 3);
            assert_eq!(sl2.check_run(&other), Ok(Approved::Checkpoint));
        }

        #[test]
        fn a_slice_refuses_every_other_save_target() {
            let (_s, _b, prepare) = fresh();
            let sl1 = slice(&prepare, 1);
            // argv text naming another point's directory.
            for k in [2, 3] {
                let argv = save(&sl1, &point_dir(&prepare, k), 2);
                assert_eq!(sl1.check_run(&argv), Err(Refusal::NotAllowed), "p{k}");
            }
            // slice 2 into slice 1's directory.
            let sl2 = slice(&prepare, 2);
            let argv = save(&sl2, &point_dir(&prepare, 1), 3);
            assert_eq!(sl2.check_run(&argv), Err(Refusal::NotAllowed));
            // any slice into c1's directory.
            for k in 1..=POINTS {
                let sl = slice(&prepare, k);
                let argv = save(&sl, &prepare.prepare_dir, u32::from(k) + 1);
                assert_eq!(sl.check_run(&argv), Err(Refusal::NotAllowed), "slice {k}");
            }
            // The chain mode directory is no target of a crash session.
            let argv = save(&sl1, &prepare.chain_dir, 2);
            assert_eq!(sl1.check_run(&argv), Err(Refusal::NotAllowed));
        }

        #[test]
        fn commands_given_a_point_that_do_not_restore_c1_approve_no_save_into_c1_or_any_point() {
            // The prepare's save is spent and c1 holds its files: a slice built the wrong way round must not write over them.
            let (_s, _b, prepare) = fresh();
            let p = prepare.checkpoint(&name(1));
            assert_eq!(prepare.check_run(&p), Ok(Approved::Checkpoint));
            std::fs::create_dir_all(&prepare.prepare_dir).unwrap();
            for f in CHECKPOINT_FILES {
                std::fs::write(prepare.prepare_dir.join(f), b"c1").unwrap();
            }
            let odd = prepare.clone().with_slice(1);
            assert_eq!(odd.check_run(&p), Err(Refusal::NotAllowed));
            assert_eq!(odd.check(&p), Err(Refusal::NotAllowed));
            let own = save(&odd, &point_dir(&prepare, 1), 2);
            assert_eq!(odd.check_run(&own), Err(Refusal::NotAllowed));
            assert!(odd.checkpoint_point(&name(2)).is_none());
        }

        #[test]
        fn the_approval_and_the_slot_of_a_save_always_name_the_same_directory() {
            let (_s, _b, prepare) = fresh();
            let all_dirs = || {
                let mut dirs: Vec<PathBuf> = (1..=POINTS).map(|k| point_dir(&prepare, k)).collect();
                dirs.push(prepare.prepare_dir.clone());
                dirs.push(prepare.chain_dir.clone());
                dirs
            };
            let mut variants = vec![prepare.clone(), prepare.clone().with_slice(1)];
            for k in 0..=POINTS + 1 {
                variants.push(slice(&prepare, k));
                variants.push(recovery(&prepare, k.clamp(1, POINTS)));
                variants.push(slice(&prepare, k).with_checkpoint_dir(&point_dir(&prepare, 1)));
                variants.push(recovery(&prepare, 1).with_slice(k));
            }
            for c in &variants {
                for dir in all_dirs() {
                    let argv = save(c, &dir, 2);
                    if c.check(&argv) == Ok(Approved::Checkpoint) {
                        assert_eq!(c.save_slot(&argv).0, dir.as_path(), "{c:?}");
                    }
                }
            }
        }

        #[test]
        fn a_recovery_never_saves() {
            let (_s, _b, prepare) = fresh();
            for k in 1..=POINTS {
                let rec = recovery(&prepare, k);
                // not its own directory, not another point's, not c1's.
                let mut dirs: Vec<PathBuf> = (1..=POINTS).map(|j| point_dir(&prepare, j)).collect();
                dirs.push(prepare.prepare_dir.clone());
                dirs.push(prepare.chain_dir.clone());
                for dir in dirs {
                    let argv = save(&rec, &dir, 5);
                    assert_eq!(rec.check_run(&argv), Err(Refusal::NotAllowed), "{dir:?}");
                    assert_eq!(rec.check(&argv), Err(Refusal::NotAllowed), "{dir:?}");
                }
            }
        }

        #[test]
        fn moving_a_slices_commands_to_another_checkpoint_directory_removes_its_save() {
            let (_s, _b, prepare) = fresh();
            let moved = slice(&prepare, 1).with_checkpoint_dir(&point_dir(&prepare, 1));
            let argv = save(&moved, &point_dir(&prepare, 1), 2);
            assert_eq!(moved.check_run(&argv), Err(Refusal::NotAllowed));
            assert!(moved.checkpoint_point(&name(2)).is_none());
        }

        #[test]
        fn a_slice_given_no_point_or_a_point_outside_one_to_three_has_no_save() {
            let (_s, _b, prepare) = fresh();
            let restoring = prepare.clone().with_checkpoint_dir(&prepare.prepare_dir);
            assert!(restoring.checkpoint_point(&name(2)).is_none());
            for k in [0, POINTS + 1, 255] {
                let sl = slice(&prepare, k);
                assert!(sl.checkpoint_point(&name(2)).is_none(), "{k}");
                let argv = save(&sl, &point_dir(&prepare, 1), 2);
                assert_eq!(sl.check_run(&argv), Err(Refusal::NotAllowed), "{k}");
            }
        }

        #[test]
        fn the_prepare_saves_only_into_c1s_directory() {
            let (_s, _b, prepare) = fresh();
            // The prepare may save only into c1, never into a point directory.
            for k in 1..=POINTS {
                let argv = save(&prepare, &point_dir(&prepare, k), 1);
                assert_eq!(prepare.check_run(&argv), Err(Refusal::NotAllowed), "p{k}");
            }
            assert_eq!(
                prepare.check_run(&prepare.checkpoint(&name(1))),
                Ok(Approved::Checkpoint)
            );
        }

        #[test]
        fn each_save_is_given_once_and_a_fifth_is_refused() {
            let (_s, _b, prepare) = fresh();
            let p = prepare.checkpoint(&name(1));
            assert_eq!(prepare.check_run(&p), Ok(Approved::Checkpoint));
            for k in 1..=POINTS {
                let sl = slice(&prepare, k);
                let argv = sl.checkpoint_point(&name(u32::from(k) + 1)).unwrap();
                assert_eq!(sl.check_run(&argv), Ok(Approved::Checkpoint), "slice {k}");
            }
            // nothing is left, whoever asks and whichever directory.
            assert_eq!(prepare.check_run(&p), Err(Refusal::NotAllowed));
            for k in 1..=POINTS {
                let sl = slice(&prepare, k);
                let argv = sl.checkpoint_point(&name(u32::from(k) + 1)).unwrap();
                assert_eq!(sl.check_run(&argv), Err(Refusal::NotAllowed), "again {k}");
            }
        }

        #[test]
        fn an_approved_save_is_used_up_even_if_the_command_then_fails() {
            let (_s, _b, prepare) = fresh();
            let sl = slice(&prepare, 1);
            let argv = sl.checkpoint_point(&name(2)).unwrap();
            assert_eq!(sl.check_run(&argv), Ok(Approved::Checkpoint));
            // Nothing was written (the command failed): a retry is still refused.
            assert!(!StateLayout::checkpoint_present(&point_dir(&prepare, 1)));
            assert_eq!(sl.check_run(&argv), Err(Refusal::NotAllowed));
            // The refusal of one point's retry takes nothing from another's.
            let sl2 = slice(&prepare, 2);
            let argv2 = sl2.checkpoint_point(&name(3)).unwrap();
            assert_eq!(sl2.check_run(&argv2), Ok(Approved::Checkpoint));
        }

        #[test]
        fn a_target_that_already_holds_a_checkpoint_file_is_refused_with_the_budget_unspent() {
            let (_s, budget, prepare) = fresh();
            let dir = point_dir(&prepare, 1);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("boot.meta"), b"x").unwrap();
            let sl = slice(&prepare, 1);
            let argv = sl.checkpoint_point(&name(2)).unwrap();
            assert_eq!(sl.check_run(&argv), Err(Refusal::NotAllowed));
            assert!(budget.take(1 << 1), "the refused save took nothing");
        }

        #[test]
        fn a_save_through_a_link_is_refused_whatever_the_link_points_at() {
            let (state, _b, prepare) = fresh();
            let elsewhere = state.join("elsewhere");
            std::fs::create_dir_all(&elsewhere).unwrap();
            // the point directory is a link to a directory of another point's name.
            #[cfg(unix)]
            {
                std::os::unix::fs::symlink(&elsewhere, state.join("ckpt-p3")).unwrap();
                let sl = slice(&prepare, 3);
                let argv = sl.checkpoint_point(&name(4)).unwrap();
                assert_eq!(sl.check_run(&argv), Err(Refusal::NotAllowed));
                // A file of the checkpoint that is a link.
                let dir = point_dir(&prepare, 2);
                std::fs::create_dir_all(&dir).unwrap();
                std::os::unix::fs::symlink(elsewhere.join("boot"), dir.join("boot")).unwrap();
                let sl2 = slice(&prepare, 2);
                let argv2 = sl2.checkpoint_point(&name(3)).unwrap();
                assert_eq!(sl2.check_run(&argv2), Err(Refusal::NotAllowed));
            }
        }

        #[test]
        fn a_crash_session_bounds_run_numbers_to_one_to_ten_in_every_command_that_names_a_vm() {
            let (_s, _b, prepare) = fresh();
            // destroy and save.
            assert_eq!(
                prepare.check(&prepare.destroy(&name(10))),
                Ok(Approved::Destroy)
            );
            assert_eq!(
                prepare.check(&prepare.destroy(&name(11))),
                Err(Refusal::NotAllowed)
            );
            assert_eq!(
                prepare.check(&prepare.destroy(&name(99))),
                Err(Refusal::NotAllowed)
            );
            let sl = slice(&prepare, 1);
            let big = sl.checkpoint_point(&name(11)).unwrap();
            assert_eq!(sl.check_run(&big), Err(Refusal::NotAllowed));
            // a start.
            assert_eq!(prepare.check(&start_in(&prepare, 10)), Ok(Approved::Bhyve));
            assert_eq!(
                prepare.check(&start_in(&prepare, 11)),
                Err(Refusal::NotAllowed)
            );
        }

        #[test]
        fn chain_mode_still_approves_runs_one_to_ninety_nine_for_destroy_save_and_start() {
            // Chain mode has no run-number bound below 100.
            let c = commands();
            for run in [1, 14, 15, 99] {
                assert_eq!(
                    c.check(&c.destroy(&name(run))),
                    Ok(Approved::Destroy),
                    "{run}"
                );
                assert_eq!(
                    c.check(&c.bhyve(&start_args(&name(run)))),
                    Ok(Approved::Bhyve),
                    "{run}"
                );
            }
            assert_eq!(c.check(&c.checkpoint(&name(14))), Ok(Approved::Checkpoint));
        }

        #[test]
        fn a_crash_session_allows_ten_starts_and_refuses_the_eleventh() {
            // the prepare, three slices and six recoveries.
            let (_s, _b, prepare) = fresh();
            let start = start_in(&prepare, 2);
            for i in 1..=10 {
                assert_eq!(prepare.check_run(&start), Ok(Approved::Bhyve), "start {i}");
            }
            assert_eq!(prepare.check_run(&start), Err(Refusal::NotAllowed));
            // Another copy of the commands shares the count.
            let sl = slice(&prepare, 1);
            assert_eq!(sl.check_run(&start_in(&sl, 2)), Err(Refusal::NotAllowed));
        }

        #[test]
        fn chain_mode_has_no_start_count() {
            let c = commands().with_chain_saves(Arc::new(SaveBudget::new()));
            let start = c.bhyve(&start_args(&name(2)));
            for _ in 0..30 {
                assert_eq!(c.check_run(&start), Ok(Approved::Bhyve));
            }
        }

        #[test]
        fn chain_mode_is_unchanged() {
            // The chain directory is still the one target of a restore of c1; a point directory is not.
            let c = commands().with_chain_saves(Arc::new(SaveBudget::new()));
            let sl = c.clone().with_checkpoint_dir(&c.prepare_dir);
            assert_eq!(
                sl.check(&sl.checkpoint_c2(&name(2))),
                Ok(Approved::Checkpoint)
            );
            let layout = StateLayout::new(&host().state_dir, false);
            let p1 = layout.point_checkpoint_dir(&stamp(), 1).unwrap();
            assert_eq!(sl.check(&save(&sl, &p1, 2)), Err(Refusal::NotAllowed));
        }
    }
}
