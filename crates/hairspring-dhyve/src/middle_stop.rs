//! Experimental and off by default: stop a restored VM at a chosen branch count, save it there and end it, and restore that
//! save. Only a session made with `Session::with_stop_saves` can do it; `crate::branch` is what uses it. Every restore has the
//! same absolute branch limit, the one an uninterrupted run has.
use crate::chain::{ChainError, Chained};
use crate::chain_end::ChainEnd;
use crate::commands;
use crate::error::{InfraError, InfraKind};
use crate::fwcfg::Inputs;
use crate::layout::STOPS;
use crate::prepare::Prepared;
use crate::session::Session;
use crate::trial::TrialRun;

/// The most stops one session may save at.
pub const MAX_STOPS: u8 = STOPS;
/// The highest run number of a session: run 1 is the prepare.
pub const MAX_STOP_RUN: u32 = commands::MAX_STOP_RUN;

/// One stop: where its save goes, the run that makes it, and the absolute branch count to stop at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StopAt {
    pub slot: u8,
    pub run: u32,
    pub target: u64,
}

/// The registers that say where a stop landed, from the register file bhyve writes when its fence fires (`det_state.c`,
/// `struct det_register_snapshot`): four 32-bit words, 34 scalars, then eight segments of a selector and a 16-byte descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StopRegs {
    pub rip: u64,
    pub rcx: u64,
    pub r14: u64,
    pub cs: u64,
}

const REGS_HEAD: [u32; 4] = [1, 34, 8, 2];
const SCALARS_AT: usize = 16;
const SEGMENTS_AT: usize = SCALARS_AT + 34 * 8;
const SEGMENT_BYTES: usize = 24;
const RCX: usize = SCALARS_AT + 2 * 8;
const R14: usize = SCALARS_AT + 14 * 8;
const RIP: usize = SCALARS_AT + 26 * 8;
const CS: usize = SEGMENTS_AT + SEGMENT_BYTES;
const REGS_BYTES: usize = SEGMENTS_AT + 8 * SEGMENT_BYTES + 2 * 16;

impl StopRegs {
    /// `None` when the bytes are not a register file of the layout above (its size and its counts are checked).
    pub fn parse(raw: &[u8]) -> Option<StopRegs> {
        let word = |at: usize| Some(u32::from_le_bytes(raw.get(at..at + 4)?.try_into().ok()?));
        let head_ok = (1..4).all(|i| word(i * 4) == Some(REGS_HEAD[i]));
        if raw.len() != REGS_BYTES || !head_ok {
            return None;
        }
        let at = |at: usize| Some(u64::from_le_bytes(raw.get(at..at + 8)?.try_into().ok()?));
        Some(StopRegs {
            rip: at(RIP)?,
            rcx: at(RCX)?,
            r14: at(R14)?,
            cs: at(CS)?,
        })
    }

    /// A register file that parses to these, for the fake and the tests.
    pub fn synthetic(&self) -> Vec<u8> {
        let mut raw = vec![0u8; REGS_BYTES];
        for (i, w) in REGS_HEAD.iter().enumerate() {
            raw[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
        }
        for (at, v) in [
            (RIP, self.rip),
            (RCX, self.rcx),
            (R14, self.r14),
            (CS, self.cs),
        ] {
            raw[at..at + 8].copy_from_slice(&v.to_le_bytes());
        }
        raw
    }
}

fn settings(text: &str) -> InfraError {
    InfraError::new(InfraKind::Settings, text)
}

impl Session {
    /// Restores the first save (`prepared`), stops it at `at.target` branches, saves it into slot `at.slot` and shuts it down.
    pub fn stop_slice(
        &self,
        prepared: &Prepared,
        inputs: Inputs,
        at: StopAt,
    ) -> Result<Chained, ChainError> {
        let bad = if !self.stops {
            Some("this session does not stop at a branch count")
        } else if !(1..=MAX_STOPS).contains(&at.slot) || !(2..=MAX_STOP_RUN).contains(&at.run) {
            Some("no such slot or run")
        } else if at.target <= prepared.record.keys.branch_count {
            Some("the branch count is not after the save")
        } else {
            None
        };
        match bad {
            Some(text) => Err(ChainError {
                end: ChainEnd::OtherInfra,
                fault: Some(settings(text)),
            }),
            None => self.stop_slice_of(prepared, inputs, at),
        }
    }

    /// Restores `base` (the first save, or a stop's, see `Chained::as_base`) as run number `run` with the absolute branch limit
    /// `limit`, and lets it run to its end.
    pub fn restore_stop_trial(
        &self,
        base: &Prepared,
        run: u32,
        inputs: Inputs,
        limit: u64,
    ) -> Result<TrialRun, InfraError> {
        if !self.stops {
            return Err(settings(
                "this session does not restore a stop at a branch count",
            ));
        }
        if !(2..=MAX_STOP_RUN).contains(&run) || limit <= base.record.keys.branch_count {
            return Err(settings("no such run, or a limit that is already passed"));
        }
        self.restore_at(base, 0, run, inputs, limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_register_file_is_read_at_the_layout_of_the_source_and_nothing_else_is_read_as_one() {
        let regs = StopRegs {
            rip: 0x40_1234,
            rcx: 77,
            r14: 0x5645_4330,
            cs: 0x33,
        };
        let raw = regs.synthetic();
        assert_eq!(raw.len(), 512);
        assert_eq!(raw[224..232], 0x40_1234u64.to_le_bytes());
        assert_eq!(StopRegs::parse(&raw), Some(regs));
        assert_eq!(StopRegs::parse(&raw[1..]), None);
        let mut other = raw.clone();
        other[4] = 33;
        assert_eq!(StopRegs::parse(&other), None);
    }
}
