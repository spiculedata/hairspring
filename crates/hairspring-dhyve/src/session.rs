//! A session: one host's settings, with the parts shared by a prepare and a trial: taking the host lock, waiting for a VM
//! while watching its logs, and a guard that owns a started VM so that it is ended on every path, a panic included.
use crate::bounded::reap_within;
use crate::commands::SaveBudget;
use crate::director::{Director, Progress, Report};
use crate::error::{InfraError, InfraKind};
use crate::fwcfg::{FaultField, Inputs, GUEST_JOB};
use crate::host::{HostConfig, Timings};
use crate::hostlock::{HostLock, LockError};
use crate::layout::{RunPaths, StateLayout};
use crate::logs::{len_now, Bounds, Breach};
use crate::shape::VmShape;
use crate::signal::Terminator;
use crate::spawn::{SpawnLog, Spawner};
use crate::start_order::{start_order, StartOrder};
use crate::vmname::{Stamp, VmName};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// How often a waiting loop looks at the VM and the endpoint.
const LOOK_EVERY: Duration = Duration::from_millis(10);
/// How often a wait that was given a `tick` calls it, and so how long a prepare can go without a word.
pub(crate) const TICK_EVERY: Duration = Duration::from_secs(5);

/// Why a wait for a VM ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// The VM exited, with this status (`None` for a signal).
    Exited(Option<i32>),
    /// The time cap passed.
    Cap,
    /// A log passed its bound.
    Breach(Breach),
    /// The control endpoint ended without doing its task.
    EndpointFailed,
    /// The guest's console holds the launcher's failure line, so nothing more can come of the VM.
    LaunchFailed,
    /// The guest of a start from power-on began before the machine was set up, so the start is of no use.
    BeganEarly,
    /// Whoever asked for the run wants no more of it (see [`Session::heard`]), so nothing is known of how it would have ended.
    Stopped,
}

/// What a wait for a trial adds to the name of what is waited for.
pub(crate) fn so_far(elapsed: Duration) -> String {
    format!(": {} s so far", elapsed.as_secs())
}

/// Sets `stop` when a panic goes past it, so that nobody waits for a trial that nobody will look at.
struct StopOnPanic<'a>(&'a AtomicBool);

impl Drop for StopOnPanic<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.store(true, Ordering::SeqCst);
        }
    }
}

/// Whether the console log holds the launcher's failure line. The guest prints it and then does not always end the VM, so
/// a wait that looked only at the process would run to its cap.
/// Only a complete line counts: the guest may be half way through writing it.
fn console_has_launch_failure(uart_log: &Path, bounds: &Bounds) -> bool {
    use std::io::Read;
    let Ok(file) = crate::safe_open::open_regular(uart_log) else {
        return false;
    };
    let mut bytes = Vec::new();
    if file
        .take(bounds.uart_log_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .is_err()
    {
        return false;
    }
    let Some(last_newline) = bytes.iter().rposition(|b| *b == b'\n') else {
        return false;
    };
    let serial = crate::serial::parse(&bytes[..=last_newline], false);
    crate::user_judge::marks_of(&serial.lines)
        .launch_failure
        .is_some()
}

/// What a wait watches.
pub struct Watch<'a> {
    pub cap: Duration,
    pub bounds: &'a Bounds,
    pub run_log: &'a Path,
    pub uart_log: &'a Path,
    pub every: Duration,
    /// Stop as soon as the endpoint has failed, without waiting for the VM.
    pub stop_on_failure: bool,
    /// Stop as soon as the console holds the launcher's `HS_LAUNCH_FAIL` line (a prepare of a user's program).
    pub stop_on_launch_failure: bool,
    /// The control socket of a start from power-on: stop as soon as the run log shows that the guest began before the machine was set
    /// up. `None` for a restore.
    pub set_up_first: Option<&'a Path>,
    /// Told how long the wait has lasted, now and then ([`TICK_EVERY`]); a `false` answer ends the wait as if its time had run
    /// out, and the caller knows why. Used to keep a long prepare from being silent.
    pub tick: Option<&'a dyn Fn(Duration) -> bool>,
    /// Once the endpoint is done, how long the VM has to exit; `None` waits for the cap.
    pub grace_after_done: Option<Duration>,
}

#[derive(Debug, Clone)]
pub struct Session {
    pub(crate) host: HostConfig,
    pub(crate) timings: Timings,
    pub(crate) bounds: Bounds,
    pub(crate) layout: StateLayout,
    /// Keep every log, input file and the prepare's run directory, in full.
    pub(crate) keep_all: bool,
    pub(crate) terminator: Terminator,
    /// When set, a second prepare in this session is refused.
    pub(crate) prepares: Option<Arc<AtomicU32>>,
    /// Told of each VM command, for a steps log.
    pub(crate) spawn_log: Option<Arc<dyn SpawnLog>>,
    /// Set for a chained session: the two saves it may run, shared by every copy of it and every spawner it makes.
    pub(crate) saves: Option<Arc<SaveBudget>>,
    /// The budget is a crash-point session's: four saves, ten starts, one point directory for each slice.
    pub(crate) crash: bool,
    /// The budget is the one for stops at chosen branch counts (see `middle_stop`). Off unless asked for.
    pub(crate) stops: bool,
    /// The save at a branch count that this session's trials start from.
    pub(crate) point_dir: Option<PathBuf>,
    /// The kept save that this session's stops may start from.
    pub(crate) stop_base: Option<PathBuf>,
    /// What the console already held when the save that is restored was made (see `branch`).
    pub(crate) before: Option<Arc<crate::branch::Before>>,
    /// The request the one restore of a command is given beside its inputs (see `ask`).
    pub(crate) ask: Option<Arc<str>>,
    /// The guest image is a user-program one: a prepare is refused unless its serial log says so, and says what the
    /// launcher found wrong when it does.
    pub(crate) user_guest: bool,
    /// Set for a program that is saved once it says `ready`: the seconds it has to say so.
    pub(crate) ready_timeout_secs: Option<u64>,
    /// Set for a Compose project: what its console lines are judged and explained by.
    pub(crate) project: Option<Arc<crate::compose_judge::Project>>,
    /// The launcher looks at its seed again while the program runs (experimental).
    pub(crate) branch_points: bool,
    /// The deadlines of a chained slice.
    pub(crate) chain: crate::chain::ChainTimings,
    /// What was said to the user about a VM that may be left, so a test can read it. It is also written to standard error.
    pub(crate) warnings: Arc<Mutex<Vec<String>>>,
    /// Plain lines the session has said (see `say`).
    pub(crate) notices: Arc<Mutex<Vec<String>>>,
    /// Set once nothing more is wanted of this session: every wait for a VM ends then. Shared by every copy of the session.
    pub(crate) stop: Arc<AtomicBool>,
    /// The build of Hairspring this session runs in, for the run's input id.
    pub(crate) build: String,
    #[cfg(feature = "fake-vmm")]
    pub(crate) panic_in_wait: bool,
}

impl Session {
    /// What the trial of `seed` is given when it starts where every seed starts: the seed, and for a target with faults the faults of that
    /// seed. Every trial takes its inputs from here, because those of another seed would hold that seed's faults.
    pub(crate) fn inputs_of(&self, seed: u64) -> Result<Inputs, InfraError> {
        let faults = self.project.as_ref().and_then(|p| p.faults.as_ref());
        let faults = faults.map(|f| f.field(seed)).transpose()?;
        Ok(self.inputs_with(seed, faults))
    }

    /// What the prepare is given. Its schedule has no faults, and is the same for every seed.
    pub(crate) fn inputs_before_the_save(&self, seed: u64) -> Result<Inputs, InfraError> {
        let faults = self.project.as_ref().and_then(|p| p.faults.as_ref());
        let faults = faults.map(|f| f.field_before_the_save()).transpose()?;
        Ok(self.inputs_with(seed, faults))
    }

    fn inputs_with(&self, seed: u64, faults: Option<FaultField>) -> Inputs {
        let inputs = Inputs::new(seed, GUEST_JOB).with_faults(faults);
        match self.branch_points {
            true => inputs.with_look(0),
            false => inputs,
        }
    }

    pub fn new(host: HostConfig, timings: Timings, bounds: Bounds) -> Session {
        Session {
            layout: StateLayout::new(&host.state_dir, host.session_stamp.is_some()),
            host,
            timings,
            bounds,
            keep_all: false,
            terminator: Terminator::System,
            prepares: None,
            spawn_log: None,
            saves: None,
            crash: false,
            stops: false,
            point_dir: None,
            stop_base: None,
            before: None,
            ask: None,
            user_guest: false,
            ready_timeout_secs: None,
            project: None,
            branch_points: false,
            chain: crate::chain::ChainTimings::default(),
            warnings: Arc::new(Mutex::new(Vec::new())),
            notices: Arc::new(Mutex::new(Vec::new())),
            stop: Arc::new(AtomicBool::new(false)),
            build: concat!("dhyve-", env!("CARGO_PKG_VERSION")).to_string(),
            #[cfg(feature = "fake-vmm")]
            panic_in_wait: false,
        }
    }

    /// The same session, saying its notices into `notices`.
    pub fn with_notices(self, notices: Arc<Mutex<Vec<String>>>) -> Session {
        Session { notices, ..self }
    }

    /// The same session for a VM of `shape`: the host's settings carry it, and the waits that depend on the memory are those of
    /// that memory. Safe to call again: the waits are taken from the shape the session had.
    pub fn with_shape(&self, shape: VmShape) -> Session {
        let (from, to) = (self.host.shape.wait_factor(), shape.wait_factor());
        Session {
            host: self.host.clone().with_shape(shape),
            timings: self.timings.scaled(from, to),
            ..self.clone()
        }
    }

    /// The same session, naming the build of Hairspring it runs in (what `hairspring --version` prints). Without it the
    /// build is the backend's crate version, which cannot tell two builds of one version apart.
    pub fn with_build(self, build: &str) -> Session {
        Session {
            build: build.to_string(),
            ..self
        }
    }

    /// Tells the user of something that is not a verdict of the run: written to standard error, which is what
    /// `hairspring test` shows, and kept for [`Session::warnings`].
    pub(crate) fn warn(&self, text: String) {
        eprintln!("warning: {text}");
        if let Ok(mut all) = self.warnings.lock() {
            all.push(text);
        }
    }

    /// Tells the user something plain at the start of a run: written to standard error, and kept for [`Session::notices`].
    pub(crate) fn say(&self, text: String) {
        eprintln!("{text}");
        if let Ok(mut all) = self.notices.lock() {
            all.push(text);
        }
    }

    /// What the session said with `say`.
    pub fn notices(&self) -> Vec<String> {
        self.notices
            .lock()
            .map_or_else(|_| Vec::new(), |n| n.clone())
    }

    /// The warnings given so far (a VM that may be left over).
    pub fn warnings(&self) -> Vec<String> {
        self.warnings
            .lock()
            .map_or_else(|_| Vec::new(), |w| w.clone())
    }

    pub fn timings(&self) -> &Timings {
        &self.timings
    }

    /// The same session with trials cut off after `cap`.
    pub fn with_trial_cap(&self, cap: Duration) -> Session {
        Session {
            timings: Timings {
                trial_cap: cap,
                ..self.timings
            },
            ..self.clone()
        }
    }

    /// The same session, whose Compose project has this plan of faults in place of its own.
    pub(crate) fn with_faults(&self, faults: crate::compose_faults::FaultPlan) -> Session {
        let project = self.project.as_deref().map(|project| {
            Arc::new(crate::compose_judge::Project {
                faults: Some(faults),
                ..project.clone()
            })
        });
        Session {
            project,
            ..self.clone()
        }
    }

    /// The same session with a prepare cut off after `cap`.
    pub fn with_prepare_cap(&self, cap: Duration) -> Session {
        Session {
            timings: Timings {
                prepare_cap: cap,
                ..self.timings
            },
            ..self.clone()
        }
    }

    /// The same session for a program that is saved once it says `ready` (experimental): the prepare is given `secs` seconds,
    /// from power-on to the save, and its failures are told in the words of that mode.
    pub fn with_ready(&self, secs: u64) -> Session {
        Session {
            ready_timeout_secs: Some(secs),
            ..self.with_prepare_cap(Duration::from_secs(secs))
        }
    }

    /// The seconds a program has to say `ready` when the session is for ready mode.
    pub fn ready_timeout_secs(&self) -> Option<u64> {
        self.ready_timeout_secs
    }

    /// The same session keeping every log and input file in full.
    pub fn with_keep_all(&self) -> Session {
        Session {
            keep_all: true,
            ..self.clone()
        }
    }

    /// The same session refusing a second prepare, whichever copy of it asks.
    pub fn with_one_prepare(&self) -> Session {
        Session {
            prepares: Some(Arc::new(AtomicU32::new(0))),
            ..self.clone()
        }
    }

    /// The same session as a chained one: its spawners are given one budget of two saves, so that a second prepare or a
    /// third the save cannot overwrite a checkpoint, whichever copy of the session or spawner asks.
    pub fn with_chain_saves(&self) -> Session {
        Session {
            saves: Some(Arc::new(SaveBudget::new())),
            ..self.clone()
        }
    }

    /// The same session as a crash-point one: its spawners are given one budget of four saves and ten starts, the prepare's
    /// save and one for each of three slices, each into its own point directory.
    pub fn with_crash_saves(&self) -> Session {
        Session {
            saves: Some(Arc::new(SaveBudget::new())),
            crash: true,
            ..self.clone()
        }
    }

    /// The same session, which may stop a restored VM at a chosen branch count and save it there (see `middle_stop`).
    /// Experimental; only a branch uses it.
    pub fn with_stop_saves(&self) -> Session {
        Session {
            saves: Some(Arc::new(SaveBudget::new())),
            stops: true,
            ..self.clone()
        }
    }

    /// The same session telling `log` of each VM command it runs.
    pub fn with_spawn_log(&self, log: Arc<dyn SpawnLog>) -> Session {
        Session {
            spawn_log: Some(log),
            ..self.clone()
        }
    }

    /// The same session ending VMs through `terminator`. Tests stand in one that always refuses, as a signal to a process
    /// that cannot be signalled any more is.
    pub fn with_terminator(&self, terminator: Terminator) -> Session {
        Session {
            terminator,
            ..self.clone()
        }
    }

    /// The same session that panics in the first wait after a VM start, so the cleanup on unwinding can be tested.
    #[cfg(feature = "fake-vmm")]
    pub fn with_panic_in_wait(&self) -> Session {
        Session {
            panic_in_wait: true,
            ..self.clone()
        }
    }

    pub(crate) fn spawner(&self, stamp: &Stamp) -> Spawner {
        let spawner = Spawner::new(&self.host, self.timings, stamp)
            .with_log(self.spawn_log.clone())
            .with_point_dirs(self.point_dir.as_deref(), self.stop_base.as_deref());
        if self.stops {
            spawner.with_stop_saves(self.saves.clone())
        } else if self.crash {
            spawner.with_crash_saves(self.saves.clone())
        } else {
            spawner.with_chain_saves(self.saves.clone())
        }
    }

    /// Whether this account may use the VM device and the socket directory (see `access`). It is asked first by every
    /// prepare, trial, slice and image build, before the host lock is taken and before anything is written, so a run that
    /// is refused leaves nothing behind (a run as root, by mistake, leaves no root-owned lock file).
    pub(crate) fn check_access(&self) -> Result<(), InfraError> {
        crate::access::check_infra(&self.host.vmmctl, &self.host.run_dir)
    }

    /// Takes the host lock for one prepare or one trial.
    pub(crate) fn lock(&self) -> Result<HostLock, InfraError> {
        HostLock::acquire(
            &self.host.state_dir,
            self.timings.lock_wait,
            Duration::from_millis(20),
        )
        .map_err(|e| match e {
            LockError::Busy => InfraError::bare(InfraKind::HostBusy),
            LockError::Io(m) => InfraError::new(InfraKind::FileOperation, m),
        })
    }

    /// Counts a prepare; refuses the second when the session allows only one.
    pub(crate) fn count_prepare(&self) -> Result<(), InfraError> {
        match &self.prepares {
            Some(n) if n.fetch_add(1, Ordering::SeqCst) >= 1 => {
                Err(InfraError::bare(InfraKind::SecondPrepare))
            }
            _ => Ok(()),
        }
    }

    /// Makes the directories a VM run needs and checks its control socket path fits.
    pub(crate) fn make_dirs(&self, run: &RunPaths) -> Result<(), InfraError> {
        if !run.socket_path_fits() {
            return Err(InfraError::new(
                InfraKind::Settings,
                "the state directory path is too long",
            ));
        }
        std::fs::create_dir_all(&run.dir)
            .map_err(|e| InfraError::io("create the run directory", &e))
    }

    /// The bounds of the prepare: a trial's, with more room in the VM's log when a program is given time to say `ready`.
    pub(crate) fn prepare_bounds(&self) -> Bounds {
        self.ready_timeout_secs
            .map_or(self.bounds, |secs| self.bounds.for_ready(secs))
    }

    /// The bounds of a trial: the log's room is for the time a trial may take, by the rule of a prepare that waits for `ready`.
    pub(crate) fn trial_bounds(&self) -> Bounds {
        let secs = self.timings.trial_cap.as_secs_f64().ceil() as u64;
        self.bounds.for_ready(secs)
    }

    /// Does `work`, which waits for trials of this session, and asks `is_wanted` now and then whether to go on, with the time it has
    /// taken so far. After a `false` it is not asked again: the trials that run are ended ([`Ended::Stopped`]), and so is any that is
    /// started later. What `work` gives is given back all the same, because a trial may have ended by itself just before.
    pub(crate) fn heard<T: Send>(
        &self,
        is_wanted: &mut dyn FnMut(Duration) -> bool,
        work: impl FnOnce() -> T + Send,
    ) -> T {
        let started = Instant::now();
        std::thread::scope(|scope| {
            let _stop = StopOnPanic(&self.stop);
            let (working, done) = channel::<()>();
            let worker = scope.spawn(move || {
                // Dropped at its end, however it ends.
                let _working = working;
                work()
            });
            let mut go_on = true;
            while let Err(RecvTimeoutError::Timeout) = done.recv_timeout(self.timings.listen_every)
            {
                if go_on && !is_wanted(started.elapsed()) {
                    go_on = false;
                    self.stop.store(true, Ordering::SeqCst);
                }
            }
            worker
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        })
    }

    /// Checks there is room for the logs that `bounds` allow and a restore.
    pub(crate) fn check_space(
        &self,
        spawner: &Spawner,
        bounds: &Bounds,
        checkpoint_bytes: u64,
    ) -> Result<(), InfraError> {
        let free = spawner.free_kib(&self.host.state_dir)?;
        let need = bounds.required_free_kib(checkpoint_bytes);
        if free < need {
            return Err(InfraError::new(
                InfraKind::LowSpace,
                format!("{free} KiB free, {need} KiB needed"),
            ));
        }
        Ok(())
    }

    /// Waits for `child`, looking at the endpoint and the log sizes.
    pub(crate) fn wait(&self, child: &mut Child, director: &Director, w: &Watch) -> Ended {
        let started = Instant::now();
        let mut last_look = Instant::now();
        let mut done_at: Option<Instant> = None;
        let mut last_tick: Option<Instant> = None;
        let mut unset_up = w.set_up_first;
        loop {
            if let Some(tick) = w.tick {
                if last_tick.is_none_or(|at| at.elapsed() >= TICK_EVERY) {
                    last_tick = Some(Instant::now());
                    if !tick(started.elapsed()) {
                        return Ended::Cap;
                    }
                }
            }
            match child.try_wait() {
                Ok(Some(status)) => return Ended::Exited(status.code()),
                Ok(None) => {}
                Err(_) => return Ended::Exited(None),
            }
            if self.stop.load(Ordering::SeqCst) {
                return Ended::Stopped;
            }
            if started.elapsed() >= w.cap {
                return Ended::Cap;
            }
            match director.progress() {
                Progress::Failed if w.stop_on_failure => return Ended::EndpointFailed,
                Progress::Done if done_at.is_none() => done_at = Some(Instant::now()),
                _ => {}
            }
            if let (Some(at), Some(grace)) = (done_at, w.grace_after_done) {
                if at.elapsed() >= grace {
                    return Ended::Cap;
                }
            }
            if last_look.elapsed() >= w.every {
                last_look = Instant::now();
                if let Some(sock) = unset_up {
                    match start_order(w.run_log, sock) {
                        StartOrder::GuestFirst => return Ended::BeganEarly,
                        StartOrder::SetUpFirst => unset_up = None,
                        StartOrder::NotShown => {}
                    }
                }
                if let Some(breach) = w.bounds.breach(len_now(w.run_log), len_now(w.uart_log)) {
                    return Ended::Breach(breach);
                }
                if w.stop_on_launch_failure && console_has_launch_failure(w.uart_log, w.bounds) {
                    return Ended::LaunchFailed;
                }
            }
            sleep(LOOK_EVERY);
        }
    }

    /// Starts a VM and returns the guard that owns it.
    pub(crate) fn start_guarded<'a>(
        &'a self,
        spawner: Spawner,
        name: VmName,
        args: &[String],
        run: &RunPaths,
        director: Director,
    ) -> Result<VmGuard<'a>, InfraError> {
        let child = match spawner.start_vm(args, &run.run_log) {
            Ok(c) => c,
            Err(e) => {
                director.cancel();
                director.finish(&run.control_sock);
                return Err(e);
            }
        };
        Ok(VmGuard {
            session: self,
            spawner,
            name,
            sock: run.control_sock.clone(),
            child: Some(child),
            director: Some(director),
        })
    }
}

/// What to tell the user when a VM may still exist: its name, where its socket was left, and the command that destroys it.
fn not_gone_warning(spawner: &Spawner, name: &VmName) -> String {
    format!(
        "the VM {name} may still exist and may still be running; its socket {} was left in place. Check with `ls /dev/vmm`, \
         and remove it, as this user, with `{}`",
        spawner.socket_path(name).display(),
        spawner.manual_destroy_command(name)
    )
}

/// Owns a started VM, its starter process and the control endpoint. [`VmGuard::finish`] ends them and says how it went;
/// dropping the guard, including by a panic, ends them as well as it can, so no VM, child process or control socket is
/// left behind.
pub(crate) struct VmGuard<'a> {
    session: &'a Session,
    spawner: Spawner,
    name: VmName,
    sock: PathBuf,
    child: Option<Child>,
    director: Option<Director>,
}

impl VmGuard<'_> {
    pub(crate) fn wait(&mut self, w: &Watch) -> Ended {
        #[cfg(feature = "fake-vmm")]
        if self.session.panic_in_wait {
            panic!("a test asked for a panic while waiting for the VM");
        }
        match (self.child.as_mut(), self.director.as_ref()) {
            (Some(child), Some(director)) => self.session.wait(child, director, w),
            _ => Ended::Exited(None),
        }
    }

    /// Whether a chained restore's save is running now.
    pub(crate) fn saving(&self) -> bool {
        self.director.as_ref().is_some_and(Director::saving)
    }

    /// Whether the VM has reported its ready stop so far.
    pub(crate) fn ready_seen(&self) -> bool {
        self.director.as_ref().is_some_and(Director::ready_seen)
    }

    /// The one way a VM is ended, on every path (a finished run, an error, a panic):
    ///
    /// 1. it is destroyed;
    /// 2. its process is ended: waited for, then sent SIGTERM through its group, then SIGKILL, each wait bounded;
    /// 3. if the destroy did not succeed it is destroyed once more (the only second destroy);
    /// 4. whether the VM is gone is decided from the facts: its process has ended, and a destroy exited 0 or the kernel
    ///    has no VM of its name;
    /// 5. its socket is removed only if it is gone. If it is not, the socket is left and a warning names the VM and the
    ///    exact command that destroys it.
    ///
    /// The verdict of the run is never changed by the warning and never hidden by it: a process that will not end, or one
    /// that went only when signalled after a destroy that failed twice, is the same error as before.
    fn end_vm(&mut self) -> Result<Option<i32>, InfraError> {
        let grace = self.session.timings.kill_grace;
        let terminator = self.session.terminator;
        let Some(child) = self.child.as_mut() else {
            return Ok(None);
        };
        let on_its_own = matches!(child.try_wait(), Ok(Some(_)));
        let first = self.spawner.destroy(&self.name);
        let mut ended = on_its_own || reap_within(child, grace);
        let needed_a_signal = !ended;
        if !ended {
            terminator.terminate_group(child);
            ended = reap_within(child, grace);
        }
        if !ended {
            terminator.kill_child(child);
            ended = reap_within(child, grace);
        }
        let destroyed = if matches!(first, Ok(Some(0))) {
            true
        } else {
            matches!(self.spawner.destroy(&self.name), Ok(Some(0)))
        };
        if let Some(d) = &self.director {
            d.vm_exited();
        }
        let gone = ended && (destroyed || !self.spawner.vm_exists(&self.name));
        if gone {
            self.spawner.remove_leftover_socket(&self.name);
        } else {
            self.session
                .warn(not_gone_warning(&self.spawner, &self.name));
        }
        if !ended {
            return Err(InfraError::bare(InfraKind::VmDidNotExit));
        }
        // The destroy command failed while the VM was alive, and the VM went only when it was signalled.
        if needed_a_signal && !destroyed {
            return Err(InfraError::new(
                InfraKind::VmDidNotExit,
                "the destroy command did not succeed",
            ));
        }
        let code = child.wait().ok().and_then(|s| s.code());
        self.spawner.tell_ended(&self.name, code);
        Ok(code)
    }

    /// Ends the VM and the endpoint and returns the VM's exit status and what the endpoint saw.
    pub(crate) fn finish(mut self) -> Result<(Option<i32>, Report), InfraError> {
        let ended = self.end_vm();
        let director = self.director.take();
        let report = director.map(|d| {
            if !d.is_finished() {
                d.cancel();
            }
            d.finish(&self.sock)
        });
        self.child = None;
        match (ended, report) {
            (Ok(code), Some(report)) => Ok((code, report)),
            (Err(e), _) => Err(e),
            (Ok(_), None) => Err(InfraError::bare(InfraKind::ControlLost)),
        }
    }
}

impl Drop for VmGuard<'_> {
    fn drop(&mut self) {
        if self.child.is_none() && self.director.is_none() {
            return;
        }
        let _ = self.end_vm();
        if let Some(d) = self.director.take() {
            d.cancel();
            d.finish(&self.sock);
        }
    }
}

#[cfg(test)]
mod launch_line_tests {
    use super::*;

    fn holds(bytes: &[u8]) -> bool {
        let path = std::env::temp_dir().join(format!("hs-dhyve-console-{}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        let found = console_has_launch_failure(&path, &Bounds::interim());
        let _ = std::fs::remove_file(&path);
        found
    }

    #[test]
    fn only_a_complete_launch_failure_line_counts() {
        assert!(holds(b"boot\nHS_LAUNCH_FAIL exec 2\n"));
        assert!(holds(b"HS_LAUNCH_FAIL exec 2\nlater half a li"));
        assert!(!holds(b"boot\nHS_LAUNCH_FAIL exec 2"), "no newline yet");
        assert!(!holds(b"boot\nHS_LAUNCH_FA"));
        assert!(
            !holds(b"E HS_LAUNCH_FAIL exec 2\n"),
            "framed output is the program's"
        );
        assert!(!holds(b""));
    }
}

#[cfg(test)]
mod shape_tests {
    use super::*;

    fn session() -> Session {
        let host = HostConfig::new(
            "/w/bhyve".into(),
            "/w/bhyvectl".into(),
            "/w/lib".into(),
            "/w/state".into(),
            "/w/kernel".into(),
            "/w/initrd".into(),
        );
        Session::new(host, Timings::standard(), Bounds::interim())
    }

    #[test]
    fn a_caller_that_panics_while_it_is_asked_ends_the_work_and_the_panic_goes_on() {
        let mut session = session();
        session.timings.listen_every = Duration::from_millis(5);
        let stop = session.stop.clone();
        let heard = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            session.heard(&mut |_| panic!("asked"), || {
                while !stop.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(1));
                }
            })
        }));
        assert_eq!(heard.unwrap_err().downcast_ref::<&str>(), Some(&"asked"));
    }

    #[test]
    fn what_the_work_gives_is_kept_also_when_it_is_no_longer_wanted() {
        let mut session = session();
        session.timings.listen_every = Duration::from_millis(5);
        let mut asked = 0;
        let given = session.heard(
            &mut |_| {
                asked += 1;
                false
            },
            || {
                std::thread::sleep(Duration::from_millis(100));
                7
            },
        );
        assert_eq!((given, asked), (7, 1), "it is asked once after a no");
    }

    #[test]
    fn a_shape_sets_the_host_and_scales_the_waits_from_the_shape_the_session_had() {
        let base = session();
        let big = base.with_shape(VmShape::new(2048, 4_000_000_000).unwrap());
        assert_eq!(big.host.shape.memory_mib(), 2048);
        assert_eq!(big.timings.prepare_cap, base.timings.prepare_cap * 8);
        assert_eq!(big.timings.trial_cap, base.timings.trial_cap);
        // Asking again for the same shape changes nothing, and going back gives the first waits.
        let again = big.with_shape(big.host.shape);
        assert_eq!(again.timings, big.timings);
        assert_eq!(big.with_shape(VmShape::default()).timings, base.timings);
        assert!(base.with_shape(VmShape::default()).host.shape.is_default());
    }
}
