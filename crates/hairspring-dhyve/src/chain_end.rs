//! How a chained session ends: the END-code table of the chain design, one row for each stop condition and each
//! `CHAIN-INFRA:<reason>`, and the c2 checks that decide some of them. Codes inherited from the smallest shape keep their
//! meaning. `C2-FENCE=` and `CHAIN-GRAMMAR=` are validity rows read after the window; they end nothing and are not here.
//!
//! A crash-point session (`EndMode::Crash`) has the same rows under its own names: the checkpoint of slice `k` is `c(pk)`,
//! its gates are `END:CP-CHECK` and `END:CP-CHANGED` with `CP-FAIL:` labels, and every `CHAIN-INFRA:` and `CP-FAIL:` label
//! ends with ` k=<k>`. The chain mode's own table (`label`, `code`) is not changed by it.
use crate::checkpoint::CheckpointRecord;
use crate::ckptmeta;
use crate::director::ChainOutcome;
use std::path::Path;

/// Which session's table a row is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndMode {
    /// The chained session: the table as `label` and `code` give it.
    Chain,
    /// The crash-point session: `CP-` for the `C2-` rows and the slice or point index on every label.
    Crash,
}

/// One row of the table. Each has at most one label text and exactly one END code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChainEnd {
    /// A run cannot start and end by the deadline.
    StartRule,
    /// The slice's outer cap was reached outside the save.
    CapReached,
    /// The outer cap was reached while a checkpoint process was alive: c2's files may be partial and no c2 is ever offered.
    CapDuringSave,
    NoSecondStop,
    /// A second READY with a `stop_seq` other than the restore's plus one, or a stop that was not held.
    SecondStopNotAsRequired,
    SocketEnded,
    SaveFailed,
    FilesAbsent,
    ShutdownFailed,
    /// The guest was not stopped at the count it was told to stop at.
    WrongStop,
    OtherInfra,
    /// c1's files changed during or after the slice.
    C1ChangedInSlice,
    /// c1's sha changed, found by the check before a restore.
    C1ChangedBeforeRestore,
    /// c2's memory file is not the size of c1's.
    C2Size,
    C2Memsize,
    C2Module,
    /// c2's sha changed after the save, found by the check before a restore.
    C2Changed,
    /// A third the save in the session.
    ThirdSave,
}

impl ChainEnd {
    /// The label text, where the row has one.
    pub fn label(self) -> Option<&'static str> {
        Some(match self {
            ChainEnd::StartRule | ChainEnd::C1ChangedBeforeRestore | ChainEnd::ThirdSave => {
                return None
            }
            ChainEnd::CapReached => "CHAIN-INFRA:cap reached",
            ChainEnd::CapDuringSave => "CHAIN-INFRA:cap reached during R6",
            ChainEnd::NoSecondStop => "CHAIN-INFRA:no second stop",
            ChainEnd::SecondStopNotAsRequired => "CHAIN-INFRA:second stop not as required",
            ChainEnd::SocketEnded => "CHAIN-INFRA:socket ended",
            ChainEnd::SaveFailed => "CHAIN-INFRA:R6 failed",
            ChainEnd::FilesAbsent => "CHAIN-INFRA:files absent",
            ChainEnd::ShutdownFailed => "CHAIN-INFRA:shutdown failed",
            ChainEnd::WrongStop => "CHAIN-INFRA:stopped at the wrong count",
            ChainEnd::OtherInfra => "CHAIN-INFRA:other",
            ChainEnd::C1ChangedInSlice => "CHAIN-INFRA:c1 changed",
            ChainEnd::C2Size => "C2-FAIL:size",
            ChainEnd::C2Memsize => "C2-FAIL:memsize",
            ChainEnd::C2Module => "C2-FAIL:module",
            ChainEnd::C2Changed => "C2-FAIL:sha",
        })
    }

    /// The label text of this row in `mode`, for slice or point `k` (1 to 3; the chain mode has no index and ignores it).
    pub fn label_in(self, mode: EndMode, k: u8) -> Option<String> {
        match mode {
            EndMode::Chain => self.label().map(str::to_string),
            EndMode::Crash => {
                let text = match self {
                    ChainEnd::C2Size => "CP-FAIL:size",
                    ChainEnd::C2Memsize => "CP-FAIL:memsize",
                    ChainEnd::C2Module => "CP-FAIL:module",
                    ChainEnd::C2Changed => "CP-FAIL:sha",
                    other => other.label()?,
                };
                Some(format!("{text} k={k}"))
            }
        }
    }

    /// The `END:` code of this row in `mode`.
    pub fn code_in(self, mode: EndMode) -> &'static str {
        match (mode, self) {
            (EndMode::Crash, ChainEnd::C2Size | ChainEnd::C2Memsize | ChainEnd::C2Module) => {
                "END:CP-CHECK"
            }
            (EndMode::Crash, ChainEnd::C2Changed) => "END:CP-CHANGED",
            _ => self.code(),
        }
    }

    /// The `END:` code printed after cleanup.
    pub fn code(self) -> &'static str {
        match self {
            ChainEnd::StartRule => "END:WCAP",
            ChainEnd::CapReached | ChainEnd::CapDuringSave => "END:CHAIN-CAP",
            ChainEnd::NoSecondStop
            | ChainEnd::SecondStopNotAsRequired
            | ChainEnd::SocketEnded
            | ChainEnd::SaveFailed
            | ChainEnd::FilesAbsent
            | ChainEnd::ShutdownFailed
            | ChainEnd::WrongStop
            | ChainEnd::OtherInfra => "END:CHAIN-FAIL",
            ChainEnd::C1ChangedInSlice | ChainEnd::C1ChangedBeforeRestore => "END:CKPT-CHANGED",
            ChainEnd::C2Size | ChainEnd::C2Memsize | ChainEnd::C2Module => "END:C2-CHECK",
            ChainEnd::C2Changed => "END:C2-CHANGED",
            ChainEnd::ThirdSave => "END:REPREPARE",
        }
    }

    /// The row for a slice killed at its outer cap, given whether the save was running at the time.
    pub fn of_cap(saving: bool) -> ChainEnd {
        if saving {
            ChainEnd::CapDuringSave
        } else {
            ChainEnd::CapReached
        }
    }

    /// The row for how the Director's second stop came out; `None` when it went as it should.
    pub fn of_outcome(outcome: ChainOutcome) -> Option<ChainEnd> {
        match outcome {
            ChainOutcome::NoSecondStop => Some(ChainEnd::NoSecondStop),
            ChainOutcome::WrongSeq | ChainOutcome::NotHeld => {
                Some(ChainEnd::SecondStopNotAsRequired)
            }
            ChainOutcome::CallbackFailed => Some(ChainEnd::SaveFailed),
            ChainOutcome::Stopped => Some(ChainEnd::OtherInfra),
            ChainOutcome::ShutDown => None,
        }
    }
}

fn size_of(dir: &Path, file: &str) -> Option<u64> {
    std::fs::metadata(dir.join(file)).ok().map(|m| m.len())
}

fn memsize_of(dir: &Path) -> Option<u64> {
    let meta = std::fs::read_to_string(dir.join("boot.meta")).ok()?;
    ckptmeta::memsize(&meta).ok()
}

/// The gates a c2 must pass against c1 (size first, then memory size, then module): c1's files are checked first (a c1 failure is never
/// reported as a c2 gate), then c2's memory file the size of c1's, c2's `memsize` equal to c1's, and the module check for
/// c2. The `.kern` and `.meta` file sizes are recorded elsewhere and gate nothing. The fence decode is not here.
pub fn compare_chain(c1: &CheckpointRecord, c2: &CheckpointRecord) -> Result<(), ChainEnd> {
    compare_dirs(c1, &c2.dir)
}

/// [`compare_chain`] on c2's directory, for a c2 whose record could not be read (its module is not the expected one): the
/// gates are checked in the same order, c1 first, then size, then memsize, then the module.
pub fn compare_dirs(c1: &CheckpointRecord, c2_dir: &Path) -> Result<(), ChainEnd> {
    if !c1.unchanged() {
        return Err(ChainEnd::C1ChangedInSlice);
    }
    if size_of(&c1.dir, "boot").is_none() || size_of(&c1.dir, "boot") != size_of(c2_dir, "boot") {
        return Err(ChainEnd::C2Size);
    }
    let memsize = memsize_of(c2_dir);
    if memsize.is_none() || memsize != memsize_of(&c1.dir) {
        return Err(ChainEnd::C2Memsize);
    }
    let module = std::fs::read_to_string(c2_dir.join("boot.meta"))
        .ok()
        .and_then(|meta| ckptmeta::check_module(&meta).ok());
    module.ok_or(ChainEnd::C2Module)
}

impl ChainChecks {
    /// Whether c1 (when asked) and every c(pk) are still the files recorded, before a restore of the point at index
    /// `point` (0 to 2) of `points`. All checkpoints stay on disk through the session, so all are read each time: c1 first
    /// (a change is `END:CKPT-CHANGED`, no label, index 0), then the point about to be restored, then the others in order.
    /// An error carries the point (1 to 3) whose files changed, which is the `k` of its label.
    pub fn before_point_restore(
        &self,
        c1: &CheckpointRecord,
        points: &[&CheckpointRecord],
        point: usize,
    ) -> Result<(), (ChainEnd, u8)> {
        if self.recheck_c1_before_c2_restore && !c1.unchanged() {
            return Err((ChainEnd::C1ChangedBeforeRestore, 0));
        }
        let order = std::iter::once(point).chain((0..points.len()).filter(|i| *i != point));
        for i in order {
            if points.get(i).is_some_and(|p| !p.unchanged()) {
                return Err((ChainEnd::C2Changed, u8::try_from(i + 1).unwrap_or(u8::MAX)));
            }
        }
        Ok(())
    }
}

/// Checks run before each restore of c2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChainChecks {
    /// Whether c1's files are checked again before each c2 restore. This is a setting, on by default.
    pub recheck_c1_before_c2_restore: bool,
}

impl Default for ChainChecks {
    fn default() -> ChainChecks {
        ChainChecks {
            recheck_c1_before_c2_restore: true,
        }
    }
}

impl ChainChecks {
    /// Whether c1 (when asked) and c2 are still the files recorded. A c1 change is `END:CKPT-CHANGED` with no new label; a
    /// c2 change is `END:C2-CHANGED`.
    pub fn before_c2_restore(
        &self,
        c1: &CheckpointRecord,
        c2: &CheckpointRecord,
    ) -> Result<(), ChainEnd> {
        if self.recheck_c1_before_c2_restore && !c1.unchanged() {
            return Err(ChainEnd::C1ChangedBeforeRestore);
        }
        if !c2.unchanged() {
            return Err(ChainEnd::C2Changed);
        }
        Ok(())
    }
}
