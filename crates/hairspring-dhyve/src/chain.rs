//! The chained slice: a restore of c1 that is resumed, runs to the guest's second stop, is checkpointed there (c2) and is
//! shut down. It is one VM run under the host lock, like a prepare or a trial, and its end is one row of the END-code table
//! (`ChainEnd`). Anything that goes wrong is an infrastructure end and nothing is re-run inside a window.
//!
//! The sub-deadlines are enforced in order, as the chain design states them: the VM has `second_stop` (70 s) from the slice's VM start
//! start to its second stop, the save and the wait for its files share one bound `save_wait` (120 s), and the outer
//! `cap` (200 s) is a backstop. In order they add up to the cap, so the cap lands inside the save only when the save has
//! hung. A kill that lands while the save
//! is running leaves the host kernel mid-save and c2's files possibly partial: it is its own row
//! (`CapDuringSave`), and no c2 of such a slice is ever returned, so no restore of it can be asked for. The files stay
//! where they are as evidence, and a later save into that directory is refused because its `boot` exists.
use crate::chain_end::{compare_chain, compare_dirs, ChainEnd};
use crate::checkpoint::{CheckpointRecord, RecordError, RestoreKeys};
use crate::director::{ChainOutcome, ControlError, Director, DirectorSpec, Mode, Report};
use crate::error::{InfraError, InfraKind};
use crate::fwcfg::Inputs;
use crate::layout::StateLayout;
use crate::logs::{dir_bytes, keep_tail};
use crate::middle_stop::StopAt;
use crate::pins::verify;
use crate::prepare::{wait_settled, Prepared};
use crate::runlog::RestoreScanKeys;
use crate::session::{Ended, Session, Watch};
use crate::trial::inputs_error;
use crate::vm_end::wrong_stop;
use crate::vmargs::restore_args_at;
use crate::vmname::{Stamp, VmName};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The slice is run number 2 of the prepare's stamp (the prepare is 1); the c2 restores follow it from 3.
pub const SLICE_RUN: u32 = 2;
/// How long the VM has, from the start of its VM program (`Director::start`, just before the VM starts), to reach its second stop.
pub const SECOND_STOP_LIMIT: Duration = Duration::from_secs(70);
/// The outer cap of a slice: a backstop behind the sub-deadlines.
pub const SLICE_CAP: Duration = Duration::from_secs(200);
/// The one bound on the save and the wait for its three files to settle.
pub const SAVE_WAIT: Duration = Duration::from_secs(120);

/// The two deadlines of a slice; tests give shorter ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChainTimings {
    pub cap: Duration,
    pub second_stop: Duration,
    pub save_wait: Duration,
}

impl Default for ChainTimings {
    fn default() -> ChainTimings {
        ChainTimings {
            cap: SLICE_CAP,
            second_stop: SECOND_STOP_LIMIT,
            save_wait: SAVE_WAIT,
        }
    }
}

/// Why a slice gave no c2: the row of the END-code table, and the fault behind it when there was one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainError {
    pub end: ChainEnd,
    pub fault: Option<InfraError>,
}

impl ChainError {
    fn of(end: ChainEnd) -> ChainError {
        ChainError { end, fault: None }
    }

    fn infra(e: InfraError) -> ChainError {
        let end = match e.kind {
            InfraKind::CheckpointChanged => ChainEnd::C1ChangedInSlice,
            InfraKind::WrongStop => ChainEnd::WrongStop,
            _ => ChainEnd::OtherInfra,
        };
        ChainError {
            end,
            fault: Some(e),
        }
    }
}

impl std::fmt::Display for ChainError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match (&self.fault, self.end.label()) {
            (Some(e), _) => write!(f, "{e}"),
            (None, Some(label)) => write!(f, "{label}"),
            (None, None) => write!(f, "{}", self.end.code()),
        }
    }
}

impl std::error::Error for ChainError {}

/// The sizes of a checkpoint's three files, recorded and not gated (only `boot` and the `memsize` of the meta are gates).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileSizes {
    pub boot: u64,
    pub kern: u64,
    pub meta: u64,
}

impl FileSizes {
    fn of(dir: &Path) -> FileSizes {
        let len = |f: &str| std::fs::metadata(dir.join(f)).map_or(0, |m| m.len());
        FileSizes {
            boot: len("boot"),
            kern: len("boot.kern"),
            meta: len("boot.meta"),
        }
    }
}

/// What a slice that went as it should produced.
#[derive(Debug, Clone)]
pub struct Chained {
    /// The checkpoint taken at the second stop; every restore of it starts from here.
    pub c2: CheckpointRecord,
    /// c1's hashes, as they were when the slice ended.
    pub c1_hashes: [String; 3],
    pub name: VmName,
    pub stamp: Stamp,
    pub report: Report,
    pub vm_exit: Option<i32>,
    pub elapsed: Duration,
    pub c1_sizes: FileSizes,
    pub c2_sizes: FileSizes,
}

impl Chained {
    /// The prepare's own record with c2 in place of c1: the base a restore of c2 is given. Its inputs, stamp and module
    /// line are the prepare's.
    pub fn as_base(&self, prepared: &Prepared) -> Prepared {
        Prepared {
            record: self.c2.clone(),
            ..prepared.clone()
        }
    }
}

/// The row a slice that ended without a clean shutdown belongs to; `None` when it ended as it should.
fn classify(
    ended: Ended,
    saving: bool,
    refused: bool,
    report: &Report,
    exit: Option<i32>,
) -> Option<ChainEnd> {
    let shut_down = report.chain == Some(ChainOutcome::ShutDown);
    match ended {
        Ended::Breach(_) => return Some(ChainEnd::OtherInfra),
        // The shutdown was sent and the VM did not go: that is the VM's own end, not the cap.
        Ended::Cap | Ended::Stopped if shut_down => return Some(ChainEnd::ShutdownFailed),
        Ended::Cap | Ended::Stopped => return Some(ChainEnd::of_cap(saving)),
        Ended::Exited(_) | Ended::EndpointFailed | Ended::LaunchFailed | Ended::BeganEarly => {}
    }
    if refused {
        return Some(ChainEnd::ThirdSave);
    }
    match &report.error {
        Some(ControlError::Lost(_) | ControlError::Wire(_)) => return Some(ChainEnd::SocketEnded),
        Some(ControlError::NoConnect | ControlError::Cancelled) => {
            return Some(ChainEnd::OtherInfra)
        }
        None => {}
    }
    if let Some(end) = report.chain.and_then(ChainEnd::of_outcome) {
        return Some(end);
    }
    if !shut_down {
        return Some(ChainEnd::OtherInfra);
    }
    (exit != Some(0)).then_some(ChainEnd::ShutdownFailed)
}

/// c2's record, read after c1 has been checked. A c2 of another module is not a c2 gate until c1, its size and its memsize
/// have been checked (c1 is checked before c2), so that failure goes through the gates in their order.
fn record_of(
    c1: &CheckpointRecord,
    stamp: &Stamp,
    dir: &Path,
    report: &Report,
) -> Result<CheckpointRecord, ChainEnd> {
    if !c1.unchanged() {
        return Err(ChainEnd::C1ChangedInSlice);
    }
    let event = report.second_event.ok_or(ChainEnd::OtherInfra)?;
    CheckpointRecord::read(stamp, dir, RestoreKeys::from_event(&event)).map_err(|e| match e {
        RecordError::Io(_) => ChainEnd::FilesAbsent,
        RecordError::Module(_) => compare_dirs(c1, dir).err().unwrap_or(ChainEnd::C2Module),
        RecordError::Rip(_) => ChainEnd::SaveFailed,
    })
}

/// Which slice of which kind of session a run is: the chained session's one slice, or crash-point slice `k` of a crash-point
/// session, whose run number and checkpoint directory are its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SliceKind {
    Chain,
    Point(u8),
    /// Stopped at a branch count, not at the guest's own stop.
    Stop(StopAt),
}

impl SliceKind {
    /// The slice's run number under the stamp: 2 for the chained slice; `k + 1` for crash-point slice `k` (runs 2 to 4).
    fn run(self) -> u32 {
        match self {
            SliceKind::Chain => SLICE_RUN,
            SliceKind::Point(k) => u32::from(k) + 1,
            SliceKind::Stop(at) => at.run,
        }
    }

    /// The numbered checkpoint directory of a slice that has one.
    fn point(self) -> Option<u8> {
        match self {
            SliceKind::Chain => None,
            SliceKind::Point(k) => Some(k),
            SliceKind::Stop(at) => Some(at.slot),
        }
    }
}

struct Slice {
    kind: SliceKind,
    stamp: Stamp,
    name: VmName,
    c2_dir: PathBuf,
    spawner: crate::spawn::Spawner,
    started: Instant,
    /// The branch limit the slice's VM is given.
    limit: u64,
}

impl Session {
    /// The same session with other slice deadlines.
    pub fn with_chain_timings(&self, chain: ChainTimings) -> Session {
        Session {
            chain,
            ..self.clone()
        }
    }

    /// Restores c1 (`prepared`), lets the guest run to its second stop, checkpoints it there (c2) and shuts it down.
    /// `inputs` are the same six files every later restore of c2 is given, but for the seed. The session should be a
    /// chained one (`with_chain_saves`): without its budget the save is not allowed at all.
    pub fn chain_slice(&self, prepared: &Prepared, inputs: Inputs) -> Result<Chained, ChainError> {
        self.slice_of(prepared, inputs, SliceKind::Chain)
    }

    /// Crash-point slice `point` (1 to 3) of a crash-point session (`with_crash_saves`): a restore of c1 (`prepared`), run to
    /// the guest's second stop, checkpointed there into point `point`'s own directory as run `point + 1`, and shut down.
    /// `inputs` carry the slice's own trigger. A point outside 1 to 3 is refused before anything starts.
    pub fn crash_slice(
        &self,
        prepared: &Prepared,
        inputs: Inputs,
        point: u8,
    ) -> Result<Chained, ChainError> {
        if !(1..=crate::layout::POINTS).contains(&point) {
            return Err(ChainError::infra(InfraError::new(
                InfraKind::Settings,
                "a crash point is 1 to 3",
            )));
        }
        self.slice_of(prepared, inputs, SliceKind::Point(point))
    }

    pub(crate) fn stop_slice_of(
        &self,
        prepared: &Prepared,
        inputs: Inputs,
        at: StopAt,
    ) -> Result<Chained, ChainError> {
        self.slice_of(prepared, inputs, SliceKind::Stop(at))
    }

    fn slice_of(
        &self,
        prepared: &Prepared,
        inputs: Inputs,
        kind: SliceKind,
    ) -> Result<Chained, ChainError> {
        let started = Instant::now();
        // The slice carries the job of the prepare it restores, so the six input files differ between the runs of a chain
        // only in the seed.
        if inputs.job != prepared.inputs.job {
            return Err(ChainError::infra(InfraError::new(
                InfraKind::InputFiles,
                "the slice's job is not the prepare's",
            )));
        }
        self.check_access().map_err(ChainError::infra)?;
        verify(&self.host).map_err(ChainError::infra)?;
        let lock = self.lock().map_err(ChainError::infra)?;
        let stamp = prepared.stamp.clone();
        let name = VmName::new(&stamp, kind.run())
            .map_err(|e| ChainError::infra(InfraError::new(InfraKind::Settings, e.to_string())))?;
        let c2_dir = match kind {
            SliceKind::Chain => Some(self.layout.chain_checkpoint_dir(&stamp)),
            SliceKind::Point(k) => self.layout.point_checkpoint_dir(&stamp, k),
            SliceKind::Stop(at) => self.layout.stop_checkpoint_dir(&stamp, at.slot),
        }
        .ok_or_else(|| {
            ChainError::infra(InfraError::new(InfraKind::Settings, "no such crash point"))
        })?;
        let limit = match kind {
            // The VM arms its fence from its own option and again from the resume, and logs have shown the two in either
            // order: both are given the count that is asked for.
            SliceKind::Stop(at) => at.target,
            _ => self
                .host
                .shape
                .trial_limit(prepared.record.keys.branch_count)
                .map_err(|e| ChainError::infra(InfraError::new(InfraKind::Settings, e)))?,
        };
        let restoring = self
            .spawner(&stamp)
            .with_checkpoint_dir(&prepared.record.dir)
            .with_start_limit(Some(limit));
        // The slice's point is given after its checkpoint directory, which takes any point away.
        let spawner = match kind.point() {
            None => restoring,
            Some(k) => restoring.with_slice(k),
        };
        let slice = Slice {
            kind,
            stamp,
            name,
            c2_dir,
            spawner,
            started,
            limit,
        };
        let done = self.run_slice(prepared, inputs, &slice);
        drop(lock);
        done
    }

    fn run_slice(
        &self,
        prepared: &Prepared,
        inputs: Inputs,
        slice: &Slice,
    ) -> Result<Chained, ChainError> {
        let Slice {
            kind,
            stamp,
            name,
            c2_dir,
            spawner,
            started,
            limit,
        } = slice;
        let run = self.layout.run_paths(stamp, name);
        self.make_dirs(&run).map_err(ChainError::infra)?;
        std::fs::create_dir_all(c2_dir)
            .map_err(|e| ChainError::infra(InfraError::io("create the chain directory", &e)))?;
        // Files already in the chain directory (a launch over a finished session, a partial c2 of an earlier slice) are
        // never written over: the slice is refused before anything starts, as a third save is.
        if StateLayout::checkpoint_present(c2_dir) {
            return Err(ChainError::of(ChainEnd::ThirdSave));
        }
        if !prepared.record.unchanged() {
            return Err(ChainError::of(ChainEnd::C1ChangedInSlice));
        }
        self.check_space(
            spawner,
            &self.trial_bounds(),
            dir_bytes(&prepared.record.dir),
        )
        .map_err(ChainError::infra)?;
        let fwcfg = inputs
            .write(&run.fwcfg_dir)
            .map_err(|e| ChainError::infra(inputs_error(e)))?;
        spawner.destroy(name).map_err(ChainError::infra)?;
        if spawner.vmm_identity().map_err(ChainError::infra)? != prepared.vmm {
            return Err(ChainError::infra(InfraError::bare(InfraKind::VmmChanged)));
        }
        let refused = Arc::new(AtomicBool::new(false));
        let c1 = &prepared.record;
        let director = Director::start(
            DirectorSpec {
                sock_path: run.control_sock.clone(),
                mode: match kind {
                    SliceKind::Stop(_) => Mode::StopAt,
                    _ => Mode::Chain,
                },
                run_log: run.run_log.clone(),
                restore: Some(RestoreScanKeys {
                    kind: c1.keys.kind,
                    stop_seq: c1.keys.stop_seq,
                    branch_count: c1.keys.branch_count,
                    vtime_ns: c1.keys.vtime_ns,
                    vcpu_id: c1.keys.vcpu_id,
                    rip: Some(c1.rip),
                    sock: run.control_sock.display().to_string(),
                }),
                connect_wait: self.timings.connect_wait,
                resume_limit: self.timings.resume_limit,
                resume_poll: self.timings.resume_poll,
                shutdown_delay: self.timings.shutdown_delay,
                second_stop_limit: self.chain.second_stop,
                branch_target: *limit,
            },
            save_c2(
                spawner.clone(),
                name.clone(),
                [
                    c2_dir.join("boot"),
                    c2_dir.join("boot.kern"),
                    c2_dir.join("boot.meta"),
                ],
                self.timings,
                self.chain.save_wait,
                Arc::clone(&refused),
                kind.point(),
            ),
        )
        .map_err(|e| ChainError::infra(InfraError::io("listen on the control socket", &e)))?;
        let args = restore_args_at(&self.host, &run, &fwcfg, c1, name, *limit);
        let mut guard = self
            .start_guarded(spawner.clone(), name.clone(), &args, &run, director)
            .map_err(ChainError::infra)?;
        let bounds = self.trial_bounds();
        let watch = Watch {
            cap: self.chain.cap,
            bounds: &bounds,
            run_log: &run.run_log,
            uart_log: &run.uart_log,
            every: self.timings.watch_every,
            stop_on_failure: true,
            tick: None,
            stop_on_launch_failure: false,
            set_up_first: None,
            grace_after_done: Some(self.timings.helper_cap),
        };
        let ended = guard.wait(&watch);
        // Read before the VM is ended: a kill that lands while the save runs is a different row.
        let saving = guard.saving();
        let (exit, report) = guard.finish().map_err(ChainError::infra)?;
        let wrong_stop = wrong_stop(exit, &run.run_log);
        if !self.keep_all {
            keep_tail(&run.run_log);
            keep_tail(&run.uart_log);
        }
        if let Some(e) = wrong_stop {
            return Err(ChainError::infra(e));
        }
        let refused = refused.load(Ordering::SeqCst);
        if let Some(end) = classify(ended, saving, refused, &report, exit) {
            return Err(ChainError::of(end));
        }
        let c2 = record_of(c1, stamp, c2_dir, &report).map_err(ChainError::of)?;
        compare_chain(c1, &c2).map_err(ChainError::of)?;
        Ok(Chained {
            c1_sizes: FileSizes::of(&c1.dir),
            c2_sizes: FileSizes::of(&c2.dir),
            c1_hashes: c1.hashes.clone(),
            c2,
            name: name.clone(),
            stamp: stamp.clone(),
            report,
            vm_exit: exit,
            elapsed: started.elapsed(),
        })
    }
}

/// What is left of the one bound on the save and its files wait once the save has taken `spent`, never more than the
/// files wait alone is allowed.
fn files_wait(save_wait: Duration, spent: Duration, checkpoint_wait: Duration) -> Duration {
    save_wait.saturating_sub(spent).min(checkpoint_wait)
}

/// The callback of the second stop: the save into the chain directory (or, for a crash-point slice `point`, that point's
/// directory), then the wait for its three files to settle.
fn save_c2(
    spawner: crate::spawn::Spawner,
    name: VmName,
    files: [PathBuf; 3],
    timings: crate::host::Timings,
    save_wait: Duration,
    refused: Arc<AtomicBool>,
    point: Option<u8>,
) -> crate::director::OnReady {
    Box::new(move |_event| {
        // The save and the wait for its files share one bound.
        let begun = Instant::now();
        let saver = spawner.clone().with_helper_cap(save_wait);
        let saved = match point {
            None => saver.checkpoint_c2(&name),
            Some(_) => saver.checkpoint_point(&name),
        };
        if let Err(e) = saved {
            refused.store(e.kind == InfraKind::Refused, Ordering::SeqCst);
            return Err(e.to_string());
        }
        let timings = crate::host::Timings {
            checkpoint_wait: files_wait(save_wait, begun.elapsed(), timings.checkpoint_wait),
            ..timings
        };
        wait_settled(&files, &timings)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_c1_before_the_slice_is_the_c1_row_and_any_other_fault_is_other() {
        let changed = ChainError::infra(InfraError::bare(InfraKind::CheckpointChanged));
        assert_eq!(changed.end, ChainEnd::C1ChangedInSlice);
        let other = ChainError::infra(InfraError::bare(InfraKind::HostBusy));
        assert_eq!(other.end, ChainEnd::OtherInfra);
    }

    #[test]
    fn a_refused_save_ends_reprepare_after_a_breach_or_the_cap_and_before_the_directors_outcome() {
        // the breach and the cap are read first; a refusal outranks everything the Director saw after them.
        let report = Report::new();
        let refused = |ended| classify(ended, false, true, &report, None);
        assert_eq!(
            refused(Ended::Breach(crate::logs::Breach::RunLog(1))),
            Some(ChainEnd::OtherInfra)
        );
        assert_eq!(refused(Ended::Cap), Some(ChainEnd::CapReached));
        assert_eq!(refused(Ended::Exited(Some(0))), Some(ChainEnd::ThirdSave));
        assert_eq!(refused(Ended::EndpointFailed), Some(ChainEnd::ThirdSave));
        // A save that was approved and then failed is the Director's own outcome, not a refusal.
        let failed = Report {
            chain: Some(ChainOutcome::CallbackFailed),
            ..Report::new()
        };
        assert_eq!(
            classify(Ended::Exited(Some(0)), false, false, &failed, None),
            Some(ChainEnd::SaveFailed)
        );
    }

    #[test]
    fn the_files_wait_gets_what_the_save_left_of_the_one_bound() {
        let s = Duration::from_secs;
        assert_eq!(files_wait(s(120), s(0), s(120)), s(120));
        assert_eq!(files_wait(s(120), s(50), s(120)), s(70));
        assert_eq!(files_wait(s(120), s(200), s(120)), s(0));
        assert_eq!(files_wait(s(120), s(10), s(30)), s(30));
    }

    #[test]
    fn the_defaults_are_the_designs_deadlines_in_order() {
        let t = ChainTimings::default();
        assert_eq!(
            (
                t.second_stop.as_secs(),
                t.save_wait.as_secs(),
                t.cap.as_secs()
            ),
            (70, 120, 200)
        );
        // 70 + 120 + 10 (the held check and the shutdown) is the cap: the backstop only fires when something hung.
        assert_eq!(
            (t.second_stop + t.save_wait).as_secs() + 10,
            t.cap.as_secs()
        );
    }
}
