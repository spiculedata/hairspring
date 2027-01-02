//! One trial: a restore of the checkpoint, given its own input files, resumed through the control endpoint and read to the
//! guest's exit report. This module only collects what happened; `judge` says what it means.
use crate::director::{Director, DirectorSpec, Mode, Report};
use crate::error::{InfraError, InfraKind};
use crate::final_state::{final_state, FinalState};
use crate::fwcfg::Inputs;
use crate::hostlock::HostLock;
use crate::layout::RunPaths;
use crate::logs::{dir_bytes, keep_tail, len_now};
use crate::pins::verify;
use crate::prepare::Prepared;
use crate::runlog::{log_end_at, stop_after_connect, LogEnd, RestoreScanKeys, StopLine};
use crate::safe_open::open_regular;
use crate::serial::{self, Serial};
use crate::session::{Ended, Session, VmGuard, Watch};
use crate::spawn::Spawner;
use crate::vm_end::wrong_stop;
use crate::vmargs::restore_args_at;
use crate::vmname::{Stamp, VmName, NAMES_PER_STAMP};
use hairspring_core::point::encoding::sha256_hex;
use std::io::BufReader;
use std::time::{Duration, Instant};

/// The first restore is the second name of its stamp: the prepare is the first.
pub(crate) const FIRST_RESTORE_RUN: u32 = 2;

/// Everything seen of one restored run.
#[derive(Debug, Clone)]
pub struct TrialRun {
    pub name: VmName,
    pub stamp: Stamp,
    pub inputs: Inputs,
    pub input_hashes: Vec<(String, String)>,
    pub control: Report,
    pub ended: Ended,
    pub vm_exit: Option<i32>,
    /// Set when the VM program says that the guest was not stopped where it was told to: nothing of this trial may be used.
    pub wrong_stop: Option<InfraError>,
    /// The serial log; `None` when the file was never there or was refused.
    pub serial: Option<Serial>,
    /// The seeds this VM's guest said it took anew, one for each `HS_BRANCH` line it wrote (see `branch`). Those lines are not
    /// in `serial`. Always empty for a run that does not start from a chosen moment.
    pub(crate) new_seeds: Vec<String>,
    /// For a target with branch points, what the run is held against when it is repeated (see [`crate::behaviour`]). Read from
    /// the whole logs, before they are cut. `None` when they do not tell it.
    pub(crate) behaviour: Option<String>,
    /// A control stop was logged after the connect line: the VM stopped again after it was resumed. The kind says which
    /// stop it was.
    pub stop_after_resume: Option<StopLine>,
    /// How the VM ended as its run log shows it, read only when the VM ended by itself: the end bhyve makes when the program
    /// has used up the branch limit, the guest's own exit call, or anything else (see [`crate::runlog::log_end`]). Positive proof
    /// only: a log that cannot be read whole is `Other`.
    pub log_end: LogEnd,
    /// The VM's final state, when it ended by itself and its log says so whole.
    pub final_state: Option<FinalState>,
    pub run_log_len: u64,
    pub uart_len: u64,
    pub elapsed: Duration,
    pub run: RunPaths,
    /// SHA-256 of the VM program's arguments with the VM name and the run directory masked: the record that two trials
    /// were started alike, without keeping the arguments.
    pub argv_masked_sha256: String,
}

/// Whether a restore whose ordinal is `ordinal` may take run number `ordinal + first_run`. A session that is not a crash-point
/// one numbers its restores from run 2, as it always has. A crash-point session's restores are runs 5 to 10, after the prepare
/// and the three slices: no number that is the prepare's, a slice's or past the tenth may be taken, so a restore can never
/// write over another run's files.
pub(crate) fn restore_run_ok(crash: bool, first_run: u32, ordinal: u32) -> bool {
    if !crash {
        return first_run == FIRST_RESTORE_RUN;
    }
    let number = ordinal.saturating_add(first_run);
    first_run == crate::driver_crash::FIRST_RECOVERY_RUN
        && (first_run + 1..=crate::commands::MAX_CRASH_RUN).contains(&number)
}

/// A file that reads back different from what was written is the input gate failing; one that cannot be written is a file
/// operation failing.
pub(crate) fn inputs_error(e: crate::fwcfg::FwcfgError) -> InfraError {
    match e {
        crate::fwcfg::FwcfgError::Mismatch(_) => {
            InfraError::new(InfraKind::InputFiles, e.to_string())
        }
        crate::fwcfg::FwcfgError::Io(_) => InfraError::new(InfraKind::FileOperation, e.to_string()),
    }
}

pub(crate) fn masked_hash(args: &[String], name: &VmName, run: &RunPaths) -> String {
    let dir = run.dir.display().to_string();
    let text: String = args
        .iter()
        .map(|a| a.replace(name.as_str(), "NAME").replace(&dir, "RUN"))
        .collect::<Vec<_>>()
        .join("\n");
    sha256_hex(text.as_bytes())
}

impl Session {
    /// Restores the checkpoint in `prepared` as trial number `ordinal` (from 0), with `inputs` as its input files.
    pub fn restore_trial(
        &self,
        prepared: &Prepared,
        ordinal: u32,
        inputs: Inputs,
    ) -> Result<TrialRun, InfraError> {
        self.restore_trial_from(prepared, FIRST_RESTORE_RUN, ordinal, inputs)
    }

    /// [`restore_trial`](Session::restore_trial) for a session whose restores start at run number `first_run` rather than 2
    /// (a crash-point session has its prepare and three slices before them): the run is number `ordinal + first_run`.
    pub fn restore_trial_from(
        &self,
        prepared: &Prepared,
        first_run: u32,
        ordinal: u32,
        inputs: Inputs,
    ) -> Result<TrialRun, InfraError> {
        if !restore_run_ok(self.crash, first_run, ordinal) {
            return Err(InfraError::new(
                InfraKind::Settings,
                "that run number is not one a restore may take",
            ));
        }
        self.restore_numbered(
            prepared,
            ordinal.saturating_add(first_run),
            inputs,
            false,
            None,
        )
    }

    /// A restore as run `ordinal + first_run` whose branch limit is `limit`, an absolute count.
    pub(crate) fn restore_at(
        &self,
        prepared: &Prepared,
        first_run: u32,
        ordinal: u32,
        inputs: Inputs,
        limit: u64,
    ) -> Result<TrialRun, InfraError> {
        let number = ordinal.saturating_add(first_run);
        self.restore_numbered(prepared, number, inputs, false, Some(limit))
    }

    /// [`restore_trial`](Session::restore_trial) for the last seed of a run of several at once, when it is the only one of its group:
    /// no other VM may be there and the memory has to be enough, as for any group.
    pub(crate) fn restore_alone(
        &self,
        prepared: &Prepared,
        ordinal: u32,
        inputs: Inputs,
    ) -> Result<TrialRun, InfraError> {
        self.restore_numbered(
            prepared,
            ordinal.saturating_add(FIRST_RESTORE_RUN),
            inputs,
            true,
            None,
        )
    }

    /// [`restore_trial`](Session::restore_trial) once more for a seed whose first trial does not count: under a stamp of its own,
    /// because its first VM had a name already. A seed that ran beside others is started only when no other VM is there, because it
    /// has to be alone. `limit` is the absolute branch limit when it is not the target's own.
    pub(crate) fn restore_again(
        &self,
        prepared: &Prepared,
        inputs: Inputs,
        limit: Option<u64>,
    ) -> Result<TrialRun, InfraError> {
        self.restore_numbered(
            prepared,
            NAMES_PER_STAMP,
            inputs,
            self.seeds_at_once() > 1,
            limit,
        )
    }

    /// `limit` is the absolute branch limit when it is not the target's own.
    fn restore_numbered(
        &self,
        prepared: &Prepared,
        number: u32,
        inputs: Inputs,
        alone: bool,
        limit: Option<u64>,
    ) -> Result<TrialRun, InfraError> {
        let started = Instant::now();
        let limit = match limit {
            Some(limit) => {
                self.check_host()?;
                limit
            }
            None => self.before_restore(prepared)?,
        };
        let lock = self.lock()?;
        if alone {
            self.no_vm_is_there()?;
        }
        let (stamp, name) = self.restore_name(&lock, prepared, number)?;
        let spawner = self.restore_spawner(prepared, &stamp, limit);
        let run = self.layout.run_paths(&stamp, &name);
        self.make_dirs(&run)?;
        if !prepared.record.unchanged() {
            return Err(InfraError::bare(InfraKind::CheckpointChanged));
        }
        if alone {
            self.room_for(1, &spawner, &prepared.record.dir)
                .inspect_err(|_| self.clean_run(&run, false))?;
        } else {
            self.check_space(
                &spawner,
                &self.trial_bounds(),
                dir_bytes(&prepared.record.dir),
            )?;
        }
        let running = self.start_restore(prepared, spawner, stamp, name, inputs, limit, started)?;
        // A VM that will not end is an error, and nobody removes its files later: its logs are left, the copy of its memory is not.
        let ended = self
            .see_out(running)
            .inspect_err(|_| self.clean_run(&run, true))?;
        drop(lock);
        Ok(self.collect(ended))
    }

    fn check_host(&self) -> Result<(), InfraError> {
        self.check_access()?;
        verify(&self.host)?;
        Ok(())
    }

    /// What is checked before the host lock is taken for a restore. The answer is the one value of the trial's limit: the VM is
    /// given it, the director answers the resume with it, and the end of the log is read against it.
    pub(crate) fn before_restore(&self, prepared: &Prepared) -> Result<u64, InfraError> {
        self.check_host()?;
        self.host
            .shape
            .trial_limit(prepared.record.keys.branch_count)
            .map_err(|e| InfraError::new(InfraKind::Settings, e))
    }

    /// The stamp and the name of restore `number`: the prepare's stamp while it has names left, then a fresh one for each.
    pub(crate) fn restore_name(
        &self,
        lock: &HostLock,
        prepared: &Prepared,
        number: u32,
    ) -> Result<(Stamp, VmName), InfraError> {
        let (stamp, number) = if number < NAMES_PER_STAMP {
            (prepared.stamp.clone(), number)
        } else if self.host.session_stamp.is_some() {
            return Err(InfraError::new(
                InfraKind::Settings,
                "the session's stamp has no names left",
            ));
        } else {
            let fresh = lock
                .allocate_stamp()
                .map_err(|e| InfraError::new(InfraKind::FileOperation, e.to_string()))?;
            (fresh, 1)
        };
        let name = VmName::new(&stamp, number)
            .map_err(|e| InfraError::new(InfraKind::Settings, e.to_string()))?;
        Ok((stamp, name))
    }

    pub(crate) fn restore_spawner(
        &self,
        prepared: &Prepared,
        stamp: &Stamp,
        limit: u64,
    ) -> Spawner {
        self.spawner(stamp)
            .with_checkpoint_dir(&prepared.record.dir)
            .with_start_limit(Some(limit))
    }

    /// Starts the restore `name`, whose directory is there, under the host lock and once the save has been checked.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start_restore(
        &self,
        prepared: &Prepared,
        spawner: Spawner,
        stamp: Stamp,
        name: VmName,
        inputs: Inputs,
        limit: u64,
        started: Instant,
    ) -> Result<Running<'_>, InfraError> {
        let run = self.layout.run_paths(&stamp, &name);
        let fwcfg = inputs.write(&run.fwcfg_dir).map_err(inputs_error)?;
        let fwcfg = match &self.ask {
            Some(ask) => fwcfg.with_ask(ask, &run.fwcfg_dir).map_err(inputs_error)?,
            None => fwcfg,
        };
        spawner.destroy(&name)?;
        // A start may load a module by itself when none is loaded, and the module must be the one the checkpoint came
        // from, so it is checked each time, just before.
        if spawner.vmm_identity()? != prepared.vmm {
            return Err(InfraError::bare(InfraKind::VmmChanged));
        }
        let record = &prepared.record;
        let director = Director::start(
            DirectorSpec {
                sock_path: run.control_sock.clone(),
                mode: Mode::Restore,
                run_log: run.run_log.clone(),
                restore: Some(RestoreScanKeys {
                    kind: record.keys.kind,
                    stop_seq: record.keys.stop_seq,
                    branch_count: record.keys.branch_count,
                    vtime_ns: record.keys.vtime_ns,
                    vcpu_id: record.keys.vcpu_id,
                    rip: Some(record.rip),
                    sock: run.control_sock.display().to_string(),
                }),
                connect_wait: self.timings.connect_wait,
                resume_limit: self.timings.resume_limit,
                resume_poll: self.timings.resume_poll,
                shutdown_delay: self.timings.shutdown_delay,
                second_stop_limit: Duration::ZERO,
                branch_target: limit,
            },
            Box::new(|_| Ok(())),
        )
        .map_err(|e| InfraError::io("listen on the control socket", &e))?;
        let args = restore_args_at(&self.host, &run, &fwcfg, record, &name, limit);
        let argv_masked_sha256 = masked_hash(&args, &name, &run);
        let guard = self.start_guarded(spawner, name.clone(), &args, &run, director)?;
        Ok(Running {
            guard,
            name,
            stamp,
            inputs,
            input_hashes: fwcfg.hashes(),
            run,
            started,
            argv_masked_sha256,
            limit,
        })
    }

    /// Waits for a started restore to end, or ends it, and says what happened.
    pub(crate) fn see_out(&self, mut running: Running<'_>) -> Result<Collected, InfraError> {
        let bounds = self.trial_bounds();
        let watch = Watch {
            cap: self.timings.trial_cap,
            bounds: &bounds,
            run_log: &running.run.run_log,
            uart_log: &running.run.uart_log,
            every: self.timings.watch_every,
            stop_on_failure: true,
            tick: None,
            stop_on_launch_failure: false,
            set_up_first: None,
            grace_after_done: None,
        };
        let ended = running.guard.wait(&watch);
        let (vm_exit, control) = running.guard.finish()?;
        Ok(Collected {
            name: running.name,
            stamp: running.stamp,
            inputs: running.inputs,
            input_hashes: running.input_hashes,
            control,
            ended,
            vm_exit,
            run: running.run,
            started: running.started,
            argv_masked_sha256: running.argv_masked_sha256,
            limit: running.limit,
        })
    }

    pub(crate) fn collect(&self, c: Collected) -> TrialRun {
        let read = serial::read_bytes(&c.run.uart_log, self.bounds.uart_log_bytes)
            .ok()
            .flatten();
        let behaviour = match &read {
            Some((own, false)) if c.inputs.look.is_some() => {
                let before = self.before.as_ref().map_or(&[][..], |b| &b.console);
                let console = [before, own.as_slice()].concat();
                crate::branch::timeline_of(&c.run)
                    .ok()
                    .and_then(|t| crate::behaviour::record(&console, &t))
            }
            _ => None,
        };
        let (serial, new_seeds) = match (read, &self.before) {
            (Some((own, cut)), Some(before)) => {
                let (serial, seeds) = crate::branch::joined(before, &own, cut);
                (Some(serial), seeds)
            }
            (read, _) => (read.map(|(own, cut)| serial::parse(&own, cut)), Vec::new()),
        };
        let reported_exit = serial.as_ref().is_some_and(|s| s.exit.is_some());
        let sock = c.run.control_sock.display().to_string();
        let stop_after_resume = if reported_exit {
            None
        } else {
            open_regular(&c.run.run_log)
                .ok()
                .and_then(|f| stop_after_connect(BufReader::new(f), &sock))
        };
        let log_end = if matches!(c.ended, Ended::Exited(_)) {
            open_regular(&c.run.run_log).map_or(LogEnd::Other, |f| {
                log_end_at(BufReader::new(f), &sock, c.limit).with_status(c.vm_exit)
            })
        } else {
            LogEnd::Other
        };
        // Before the log is cut to its tail: the branches are counted over all of it.
        let final_state = matches!(c.ended, Ended::Exited(_))
            .then(|| open_regular(&c.run.run_log).ok())
            .flatten()
            .and_then(|f| final_state(BufReader::new(f)));
        let wrong_stop = wrong_stop(c.vm_exit, &c.run.run_log);
        let run_log_len = len_now(&c.run.run_log);
        let uart_len = len_now(&c.run.uart_log);
        if !self.keep_all {
            keep_tail(&c.run.run_log);
            keep_tail(&c.run.uart_log);
        }
        TrialRun {
            name: c.name,
            stamp: c.stamp,
            inputs: c.inputs,
            input_hashes: c.input_hashes,
            control: c.control,
            ended: c.ended,
            vm_exit: c.vm_exit,
            wrong_stop,
            serial,
            new_seeds,
            behaviour,
            stop_after_resume,
            log_end,
            final_state,
            run_log_len,
            uart_len,
            elapsed: c.started.elapsed(),
            run: c.run,
            argv_masked_sha256: c.argv_masked_sha256,
        }
    }

    /// Removes a trial's files, or leaves its kept tails for a finding or an error. A session that keeps everything
    /// removes nothing. What is kept never holds the memory file (`state_mem.bin`, a whole copy of the guest's memory, up to
    /// 2 GiB): nothing reads it once the trial is judged (a chained or crash-point slice saves into a checkpoint directory of
    /// its own, and the bundle records the files' sizes before this runs).
    pub fn clean_trial(&self, trial: &TrialRun, keep: bool) {
        self.clean_run(&trial.run, keep);
    }

    /// [`clean_trial`](Session::clean_trial) for the files of a run that gave no trial.
    pub(crate) fn clean_run(&self, run: &RunPaths, keep: bool) {
        if self.keep_all {
            return;
        }
        if keep {
            let _ = std::fs::remove_dir_all(&run.fwcfg_dir);
            let _ = std::fs::remove_file(&run.state_mem);
        } else {
            let _ = std::fs::remove_dir_all(&run.dir);
        }
    }
}

/// A restore that has been started. Dropping it ends its VM.
pub(crate) struct Running<'a> {
    guard: VmGuard<'a>,
    name: VmName,
    stamp: Stamp,
    inputs: Inputs,
    input_hashes: Vec<(String, String)>,
    pub(crate) run: RunPaths,
    started: Instant,
    argv_masked_sha256: String,
    limit: u64,
}

pub(crate) struct Collected {
    name: VmName,
    stamp: Stamp,
    inputs: Inputs,
    input_hashes: Vec<(String, String)>,
    control: Report,
    ended: Ended,
    vm_exit: Option<i32>,
    run: RunPaths,
    started: Instant,
    argv_masked_sha256: String,
    /// The branch limit the VM was given.
    limit: u64,
}
