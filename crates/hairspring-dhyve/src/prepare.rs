//! Prepare: one cold boot of the guest to its ready stop, a checkpoint taken there, and a shutdown. The result is the
//! checkpoint record every restore starts from.
//!
//! The host lock is held for the whole of it. Anything that goes wrong is an infrastructure error and no checkpoint
//! record is returned.
use crate::checkpoint::{CheckpointRecord, RecordError, RestoreKeys};
use crate::compose_log::ComposeLog;
use crate::director::{CloseWhy, ControlError, Director, DirectorSpec, Mode, Report};
use crate::error::{InfraError, InfraKind};
use crate::fwcfg::{Files, Inputs};
use crate::host::Timings;
use crate::hostlock::HostLock;
use crate::layout::{RunPaths, StateLayout, CHECKPOINT_FILES};
use crate::logs::{keep_tail, len_now, Breach};
use crate::pins::verify;
use crate::session::{Ended, Session, Watch};
use crate::spawn::Spawner;
use crate::start_order::{start_order, StartOrder, MAX_STARTS};
use crate::vm_end::wrong_stop;
use crate::vmargs::prepare_args;
use crate::vmm_version::LoadedModule;
use crate::vmname::{Stamp, VmName};
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// What a prepare produced.
#[derive(Debug, Clone)]
pub struct Prepared {
    pub stamp: Stamp,
    pub record: CheckpointRecord,
    /// The inputs the checkpointed run was given.
    pub inputs: Inputs,
    /// `field=sha256` of those inputs' files.
    pub input_hashes: Vec<(String, String)>,
    pub name: VmName,
    pub elapsed: Duration,
    /// The `vmm` module's line of the module list when the prepare started. Every restore must see the same line.
    pub vmm: LoadedModule,
    /// The prepare's own files. They are kept (the VM's standard error in full among them) only in a session that keeps
    /// everything; otherwise the directory is gone.
    pub prepare_run: RunPaths,
    /// SHA-256 of the VM program's arguments with the VM name and the run directory masked.
    pub argv_masked_sha256: String,
    /// Whether the prepare's standard error held the warning that the CPU cannot trap the random-number instruction;
    /// `None` when it could not be read. Read before the run files are removed.
    pub rdrand_warning: Option<bool>,
    /// What a user-program guest image said about itself; `None` for a guest whose program is built in.
    pub image: Option<crate::image_info::GuestImage>,
}

pub(crate) const PREPARE_RUN: u32 = 1;

/// What a prepare writes that is as large as the guest's memory. Unless the prepare ends well, or everything is to be kept, it is
/// removed when this is dropped: after a stop or an error nobody else knows of it. What was there before is left alone.
struct Unfinished {
    files: Vec<PathBuf>,
    dir: Option<PathBuf>,
}

impl Unfinished {
    fn watch(ckpt_dir: &Path, memory: &Path, keep_all: bool) -> Unfinished {
        let is_there = |p: &Path| std::fs::symlink_metadata(p).is_ok();
        if keep_all {
            return Unfinished {
                files: Vec::new(),
                dir: None,
            };
        }
        Unfinished {
            files: CHECKPOINT_FILES
                .iter()
                .map(|f| ckpt_dir.join(f))
                .chain([memory.to_path_buf()])
                .filter(|p| !is_there(p))
                .collect(),
            dir: (!is_there(ckpt_dir)).then(|| ckpt_dir.to_path_buf()),
        }
    }

    fn is_finished(&mut self) {
        self.files.clear();
        self.dir = None;
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        for file in &self.files {
            let _ = std::fs::remove_file(file);
        }
        // Only an empty directory goes: what else may be in it is not this prepare's.
        if let Some(dir) = &self.dir {
            let _ = std::fs::remove_dir(dir);
        }
    }
}

struct Boot {
    stamp: Stamp,
    name: VmName,
    run: RunPaths,
    ckpt_dir: PathBuf,
    fwcfg: Files,
    inputs: Inputs,
    started: Instant,
    vmm: LoadedModule,
    spawner: Spawner,
}

/// Waits until the three files exist, are not empty, and keep their sizes across two looks at least `gap` apart.
pub(crate) fn wait_settled(files: &[PathBuf; 3], timings: &Timings) -> Result<(), String> {
    let started = Instant::now();
    let mut previous: Option<(Instant, [u64; 3])> = None;
    loop {
        let sizes = files.clone().map(|f| len_now(&f));
        let present = files.iter().all(|f| f.is_file()) && sizes.iter().all(|s| *s > 0);
        previous = match (present, previous) {
            (true, Some((at, before))) if before == sizes => {
                if at.elapsed() >= timings.checkpoint_stable_gap {
                    return Ok(());
                }
                Some((at, before))
            }
            (true, _) => Some((Instant::now(), sizes)),
            (false, _) => None,
        };
        if started.elapsed() >= timings.checkpoint_wait {
            return Err("the checkpoint files did not settle in time".to_string());
        }
        sleep(timings.checkpoint_read_every);
    }
}

fn on_ready(
    spawner: Spawner,
    name: VmName,
    files: [PathBuf; 3],
    timings: Timings,
) -> crate::director::OnReady {
    Box::new(move |_event| {
        spawner.checkpoint(&name).map_err(|e| e.to_string())?;
        wait_settled(&files, &timings)
    })
}

/// No connection was made. When the VM had already exited, its status says more than the wait does.
fn connect_failure(exit: Option<i32>) -> InfraError {
    match exit {
        Some(n) if n != 0 => InfraError::new(
            InfraKind::NoConnect,
            format!("the VM exited with status {n}"),
        ),
        _ => InfraError::bare(InfraKind::NoConnect),
    }
}

fn failure_of(report: &Report, exit: Option<i32>) -> Option<InfraError> {
    match &report.error {
        Some(ControlError::NoConnect) => return Some(connect_failure(exit)),
        Some(ControlError::Cancelled) if !report.connected => return Some(connect_failure(exit)),
        Some(ControlError::Cancelled) => return Some(InfraError::bare(InfraKind::PrepareTimeout)),
        Some(ControlError::Lost(why)) => {
            return Some(InfraError::new(InfraKind::ControlLost, why.clone()))
        }
        Some(ControlError::Wire(e)) => {
            return Some(InfraError::new(InfraKind::ControlLost, e.to_string()))
        }
        None => {}
    }
    if report.ready == 0 {
        return Some(InfraError::bare(InfraKind::NoReady));
    }
    if let Some(why) = &report.callback_failure {
        return Some(InfraError::new(InfraKind::Checkpoint, why.clone()));
    }
    if !report.shutdown_sent {
        let why = match report.close {
            Some(CloseWhy::NotHeld) => "the stop was no longer held",
            _ => "no shutdown command was sent",
        };
        return Some(InfraError::new(InfraKind::ShutdownFailed, why));
    }
    match exit {
        Some(0) => None,
        Some(n) => Some(InfraError::new(
            InfraKind::ShutdownFailed,
            format!("exit status {n}"),
        )),
        None => Some(InfraError::new(
            InfraKind::ShutdownFailed,
            "the VM was ended by a signal",
        )),
    }
}

impl Session {
    /// Boots the guest to its ready stop, checkpoints it there and shuts it down.
    pub fn prepare(&self, inputs: Inputs) -> Result<Prepared, InfraError> {
        self.prepare_ticking(inputs, None)
    }

    /// As [`Session::prepare`], calling `tick` with the time the prepare has lasted now and then. A `false` answer ends the
    /// prepare, which is then an error.
    pub fn prepare_ticking(
        &self,
        inputs: Inputs,
        tick: Option<&dyn Fn(Duration) -> bool>,
    ) -> Result<Prepared, InfraError> {
        // Before the lock, the stamp, the counter or any file: a refused run leaves nothing behind.
        self.check_access()?;
        self.count_prepare()?;
        verify(&self.host)?;
        let lock = self.lock()?;
        // A session with one stamp has one name for a prepare, and one that may prepare once starts one machine.
        let starts = if self.host.session_stamp.is_some() || self.prepares.is_some() {
            1
        } else {
            MAX_STARTS
        };
        let mut start = 1;
        loop {
            let done = self.start_from_power_on(&lock, inputs, tick);
            let is_early = matches!(&done, Err(e) if e.kind == InfraKind::BeganEarly);
            // A run that was asked to stop meanwhile starts nothing more.
            let is_wanted = || tick.is_none_or(|t| t(Duration::ZERO));
            if !is_early || start >= starts || !is_wanted() {
                return done;
            }
            self.say(format!(
                "{}. It is started again ({} of {starts})",
                InfraKind::BeganEarly.text(),
                start + 1
            ));
            start += 1;
        }
    }

    /// One start from power-on to the ready stop, under a stamp of its own.
    fn start_from_power_on(
        &self,
        lock: &HostLock,
        inputs: Inputs,
        tick: Option<&dyn Fn(Duration) -> bool>,
    ) -> Result<Prepared, InfraError> {
        let started = Instant::now();
        let stamp = match &self.host.session_stamp {
            Some(stamp) => stamp.clone(),
            None => lock
                .allocate_stamp()
                .map_err(|e| InfraError::new(InfraKind::FileOperation, e.to_string()))?,
        };
        let name = VmName::new(&stamp, PREPARE_RUN)
            .map_err(|e| InfraError::new(InfraKind::Settings, e.to_string()))?;
        let spawner = self
            .spawner(&stamp)
            .with_start_limit(self.host.shape.prepare_limit());
        let run = self.layout.run_paths(&stamp, &name);
        let ckpt_dir = self.layout.checkpoint_dir(&stamp);
        let mut unfinished = Unfinished::watch(&ckpt_dir, &run.state_mem, self.keep_all);
        self.make_dirs(&run)?;
        std::fs::create_dir_all(&ckpt_dir)
            .map_err(|e| InfraError::io("create the checkpoint directory", &e))?;
        // A chained session never writes over a checkpoint: a state directory that holds one is refused before any VM starts,
        // as a second prepare is.
        if self.saves.is_some() && StateLayout::checkpoint_present(&ckpt_dir) {
            return Err(InfraError::bare(InfraKind::SecondPrepare));
        }
        // The run writes the guest's memory to a file and keeps a checkpoint as big again, beside the image built for it.
        self.check_space(
            &spawner,
            &self.prepare_bounds(),
            crate::logs::Bounds::prepare_bytes(
                self.host.shape.memory_bytes(),
                crate::logs::len_now(&self.host.initrd),
            ),
        )?;
        let fwcfg = inputs
            .write(&run.fwcfg_dir)
            .map_err(crate::trial::inputs_error)?;
        spawner.destroy(&name)?;
        // A start may load a module by itself when none is loaded, so it is checked each time, just before.
        let vmm = spawner.vmm_identity()?;
        let done = self.boot_and_checkpoint(
            &Boot {
                stamp,
                name,
                run: run.clone(),
                ckpt_dir: ckpt_dir.clone(),
                fwcfg,
                inputs,
                started,
                vmm,
                spawner,
            },
            tick,
        );
        if done.is_ok() {
            unfinished.is_finished();
        } else if !self.keep_all {
            keep_tail(&run.run_log);
            keep_tail(&run.uart_log);
        }
        // A start that is made again leaves no save and no copy of the guest's memory, and nobody would remove them later.
        if matches!(&done, Err(e) if e.kind == InfraKind::BeganEarly) && !self.keep_all {
            remove_run_files(&ckpt_dir);
            self.clean_run(&run, true);
        }
        done
    }

    fn boot_and_checkpoint(
        &self,
        boot: &Boot,
        tick: Option<&dyn Fn(Duration) -> bool>,
    ) -> Result<Prepared, InfraError> {
        let Boot {
            stamp,
            name,
            run,
            ckpt_dir,
            fwcfg,
            inputs,
            started,
            vmm,
            spawner,
        } = boot;
        let director = Director::start(
            DirectorSpec {
                sock_path: run.control_sock.clone(),
                mode: Mode::Make,
                run_log: run.run_log.clone(),
                restore: None,
                connect_wait: self.timings.connect_wait,
                resume_limit: self.timings.resume_limit,
                resume_poll: self.timings.resume_poll,
                shutdown_delay: self.timings.shutdown_delay,
                second_stop_limit: Duration::ZERO,
                // Zero means no limit: a prepare is saved and shut down at its stop, and is sent no target.
                branch_target: self.host.shape.prepare_limit().unwrap_or(0),
            },
            on_ready(
                spawner.clone(),
                name.clone(),
                self.layout.checkpoint_files(stamp),
                self.timings,
            ),
        )
        .map_err(|e| InfraError::io("listen on the control socket", &e))?;
        let args = prepare_args(&self.host, run, fwcfg, name);
        let argv_masked_sha256 = crate::trial::masked_hash(&args, name, run);
        let mut guard = self.start_guarded(spawner.clone(), name.clone(), &args, run, director)?;
        let bounds = self.prepare_bounds();
        let watch = Watch {
            cap: self.timings.prepare_cap,
            bounds: &bounds,
            run_log: &run.run_log,
            uart_log: &run.uart_log,
            every: self.timings.watch_every,
            stop_on_failure: true,
            stop_on_launch_failure: self.user_guest,
            set_up_first: Some(&run.control_sock),
            tick,
            grace_after_done: Some(self.timings.helper_cap),
        };
        let ended = guard.wait(&watch);
        // As it stood when the wait ended: ending the VM takes a moment, and a `ready` said meanwhile came too late.
        let ready_in_time = guard.ready_seen();
        let (exit, report) = guard.finish()?;
        // Read again now that the log is whole: a short start can end before the wait looks. The log is this start's own and is cut only
        // after this, so its beginning is there. A VM that connected has written its line, unless the log cannot be read.
        let order = start_order(&run.run_log, &run.control_sock);
        if order == StartOrder::GuestFirst {
            return Err(InfraError::bare(InfraKind::BeganEarly));
        }
        if let Some(e) = wrong_stop(exit, &run.run_log) {
            return Err(e);
        }
        let end = self.check_prepare_end(ended, &report, ready_in_time, exit);
        let logs = self.read_prepare_logs(run, end.is_ok())?;
        let end =
            end.map_err(|e| self.say_not_ready(e, ended, ready_in_time, started.elapsed(), run));
        end?;
        // The start went well otherwise, but its log does not show that the machine was set up first.
        if order != StartOrder::SetUpFirst {
            return Err(InfraError::bare(InfraKind::BeganEarly));
        }
        let ready = report
            .ready_event
            .ok_or_else(|| InfraError::bare(InfraKind::NoReady))?;
        let record = CheckpointRecord::read(stamp, ckpt_dir, RestoreKeys::from_event(&ready))
            .and_then(|record| record.check_version(vmm.saves).map(|()| record))
            .map_err(|e| match e {
                RecordError::Module(why) => {
                    InfraError::new(InfraKind::ModuleMismatch, why.to_string())
                }
                other => InfraError::new(InfraKind::Checkpoint, other.to_string()),
            })?;
        if !self.keep_all {
            remove_run_files(&run.dir);
        }
        Ok(Prepared {
            stamp: stamp.clone(),
            record,
            inputs: *inputs,
            input_hashes: fwcfg.hashes(),
            name: name.clone(),
            elapsed: started.elapsed(),
            vmm: vmm.clone(),
            prepare_run: run.clone(),
            argv_masked_sha256,
            rdrand_warning: logs.rdrand,
            image: logs.image,
        })
    }

    /// A program in ready mode that never said `ready` before the time ran out, or before a log of the VM was full (what
    /// the program prints fills them): the error says so, names the time and shows the end of what the program printed. Any
    /// other error is returned as it was.
    fn say_not_ready(
        &self,
        e: InfraError,
        ended: Ended,
        ready_in_time: bool,
        waited: Duration,
        run: &RunPaths,
    ) -> InfraError {
        let Some(secs) = self.ready_timeout_secs else {
            return e;
        };
        let Some(why) = not_ready_why(ended, e.kind, ready_in_time) else {
            return e;
        };
        let serial = crate::serial::read(&run.uart_log, self.bounds.uart_log_bytes)
            .ok()
            .flatten()
            .unwrap_or_default();
        let waited = waited.as_secs();
        if let Some(project) = &self.project {
            use crate::compose_errors::{not_ready_in_time, not_ready_log_full};
            let log = ComposeLog::of_start(&serial.lines, project.names.len());
            return match why {
                NotReady::TimeRanOut => not_ready_in_time(secs, &log, project),
                NotReady::RunLogFull => not_ready_log_full(waited, Some(&log), project),
                NotReady::ConsoleFull => not_ready_log_full(waited, None, project),
            };
        }
        match why {
            NotReady::TimeRanOut => crate::ready_errors::not_ready_in_time(secs, &serial.lines),
            NotReady::RunLogFull => {
                crate::ready_errors::not_ready_log_full(waited, secs, Some(&serial.lines))
            }
            NotReady::ConsoleFull => crate::ready_errors::not_ready_log_full(waited, secs, None),
        }
    }

    fn check_prepare_end(
        &self,
        ended: Ended,
        report: &Report,
        ready_in_time: bool,
        exit: Option<i32>,
    ) -> Result<(), InfraError> {
        match ended {
            Ended::Breach(_) => return Err(InfraError::bare(InfraKind::LogBound)),
            Ended::Cap | Ended::Stopped => {
                if !report.connected {
                    return Err(connect_failure(exit));
                }
                if !ready_in_time {
                    return Err(InfraError::bare(InfraKind::NoReady));
                }
                if let Some(e) = failure_of(report, exit) {
                    return Err(e);
                }
                return Err(InfraError::bare(InfraKind::PrepareTimeout));
            }
            // The log's verdict, read next, says what the launcher could not do.
            Ended::Exited(_) | Ended::EndpointFailed | Ended::LaunchFailed | Ended::BeganEarly => {}
        }
        match failure_of(report, exit) {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

/// Why a prepare in ready mode ended with no `ready` from the program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NotReady {
    TimeRanOut,
    RunLogFull,
    ConsoleFull,
}

/// The reason, when the end of the prepare is the program's not saying `ready`. After a `ready` in time it never is.
fn not_ready_why(ended: Ended, kind: InfraKind, ready_in_time: bool) -> Option<NotReady> {
    match ended {
        _ if ready_in_time => None,
        Ended::Cap if kind == InfraKind::NoReady => Some(NotReady::TimeRanOut),
        Ended::Breach(Breach::RunLog(_)) if kind == InfraKind::LogBound => {
            Some(NotReady::RunLogFull)
        }
        Ended::Breach(Breach::UartLog(_)) if kind == InfraKind::LogBound => {
            Some(NotReady::ConsoleFull)
        }
        _ => None,
    }
}

/// Removes the files of a prepare that succeeded: the logs and inputs are no longer needed.
fn remove_run_files(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(test)]
mod not_ready_tests {
    use super::*;

    #[test]
    fn a_full_log_or_the_time_is_the_programs_not_saying_ready_only_before_it_said_it() {
        let run_log = Ended::Breach(Breach::RunLog(1));
        let console = Ended::Breach(Breach::UartLog(1));
        for (ended, kind, why) in [
            (Ended::Cap, InfraKind::NoReady, NotReady::TimeRanOut),
            (run_log, InfraKind::LogBound, NotReady::RunLogFull),
            (console, InfraKind::LogBound, NotReady::ConsoleFull),
        ] {
            assert_eq!(not_ready_why(ended, kind, false), Some(why));
            assert_eq!(
                not_ready_why(ended, kind, true),
                None,
                "{why:?} after `ready`"
            );
            // Another error found first, such as a launch failure, keeps its own message.
            assert_eq!(not_ready_why(ended, InfraKind::ReadyMode, false), None);
        }
    }
}
