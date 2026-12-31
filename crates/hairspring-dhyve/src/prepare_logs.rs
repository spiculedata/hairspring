//! What a prepare's logs say, read before its run files are removed: whether the CPU can trap the random-number
//! instruction, and, for a user-program image, whether the guest is one that runs user programs and found the program
//! startable.
use crate::compose_log::ComposeLog;
use crate::error::{InfraError, InfraKind};
use crate::image_info::{image_of, GuestImage};
use crate::layout::RunPaths;
use crate::safe_open::open_regular;
use crate::serial::{self, Serial};
use crate::session::Session;
use crate::user_judge::marks_of;
use std::io::{BufRead, BufReader};

/// The line the VM program writes to its standard error when the CPU cannot trap the instruction.
pub(crate) const RDRAND_WARNING: &str = "RDRAND exit not supported";
/// The line a user-program guest prints, as itself, before it reports ready.
pub(crate) const USER_GUEST_LINE: &str = "HS_USER_GUEST 1";
/// What the kernel prints when it could not unpack the initial RAM disk, the line the guest cannot recount past.
pub(crate) const UNPACK_FAILED: &str = "Initramfs unpacking failed";
const NO_FEATURES: &str = "it does not say which features it has";
const UNPACK_TEXT: &str = "the kernel could not unpack the image";
/// What the kernel prints when it stops for want of memory while it unpacks: a guest that says so has not shown that its image
/// cannot run programs, and a larger `memory_mib` may do.
const MEMORY_MARKS: [&str; 2] = ["System is deadlocked on memory", "Out of memory"];
/// Any other panic ("Unable to mount root fs", "No working init found", ...): the memory is not what the kernel blamed.
const PANIC_MARK: &str = "Kernel panic";
const MEMORY_TEXT: &str = "the guest stopped with a kernel panic, most likely because it ran out of memory while it unpacked the files; a larger `memory_mib` may do";
const PANIC_TEXT: &str =
    "the guest kernel panicked, and the base image may be broken (the log says why)";

/// What a prepare's logs said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PrepareLogs {
    /// Whether the VM warned about the random-number instruction; `None` when its log could not be read.
    pub rdrand: Option<bool>,
    /// What a user-program image said about itself; `None` for a guest whose program is built in.
    pub image: Option<GuestImage>,
}

/// Whether any line of the file at `path` holds `needle`; `None` when it cannot be read. Read a line at a time.
fn file_holds(path: &std::path::Path, needle: &str) -> Option<bool> {
    let reader = BufReader::new(open_regular(path).ok()?);
    for line in reader.split(b'\n') {
        if String::from_utf8_lossy(&line.ok()?).contains(needle) {
            return Some(true);
        }
    }
    Some(false)
}

fn has_user_guest_line(serial: &Serial) -> bool {
    serial
        .lines
        .iter()
        .any(|l| l.as_slice() == USER_GUEST_LINE.as_bytes())
}

/// What a user-program prepare's console log means. `finished` says the prepare itself went well. Returns what the image
/// said about itself, or the reason the run cannot go on: the kernel could not unpack the archive, the launcher could not
/// start the program (this includes a recount of the tree that did not match), or the guest is not one that runs user
/// programs.
pub fn prepare_log_verdict(
    serial: &Serial,
    finished: bool,
) -> Result<Option<GuestImage>, InfraError> {
    prepare_log_verdict_as(serial, finished, false)
}

/// As [`prepare_log_verdict`]; with `ready` set, a failure of the launcher is told in the words of ready mode, with the end of
/// the program's output.
pub(crate) fn prepare_log_verdict_as(
    serial: &Serial,
    finished: bool,
    ready: bool,
) -> Result<Option<GuestImage>, InfraError> {
    if serial
        .lines
        .iter()
        .any(|l| String::from_utf8_lossy(l).contains(UNPACK_FAILED))
    {
        return Err(InfraError::new(InfraKind::RootFs, UNPACK_TEXT));
    }
    let says = |marks: &[&str]| {
        serial.lines.iter().any(|l| {
            let line = String::from_utf8_lossy(l);
            marks.iter().any(|m| line.contains(m))
        })
    };
    if says(&MEMORY_MARKS) {
        return Err(InfraError::new(InfraKind::RootFs, MEMORY_TEXT));
    }
    if says(&[PANIC_MARK]) {
        return Err(InfraError::new(InfraKind::RootFs, PANIC_TEXT));
    }
    if let Some(detail) = marks_of(&serial.lines).launch_failure {
        if let Some(e) = ready
            .then(|| crate::ready_errors::launch_failure(&serial.lines))
            .flatten()
        {
            return Err(e);
        }
        return Err(InfraError::new(InfraKind::LaunchFailed, detail));
    }
    if !finished {
        return Ok(None);
    }
    if !has_user_guest_line(serial) {
        return Err(InfraError::bare(InfraKind::WrongImage));
    }
    image_of(&serial.lines)
        .map(Some)
        .ok_or_else(|| InfraError::new(InfraKind::WrongImage, NO_FEATURES))
}

impl Session {
    /// Reads the prepare's logs. `finished` says the prepare itself went well.
    pub(crate) fn read_prepare_logs(
        &self,
        run: &RunPaths,
        finished: bool,
    ) -> Result<PrepareLogs, InfraError> {
        let rdrand = file_holds(&run.run_log, RDRAND_WARNING);
        if !self.user_guest {
            return Ok(PrepareLogs {
                rdrand,
                image: None,
            });
        }
        let serial = serial::read(&run.uart_log, self.bounds.uart_log_bytes)
            .ok()
            .flatten()
            .unwrap_or_default();
        if let Some(project) = &self.project {
            let log = ComposeLog::of_start(&serial.lines, project.names.len());
            if let Some(e) = crate::compose_errors::start_failure(&log, project) {
                return Err(e);
            }
        }
        let image = prepare_log_verdict_as(&serial, finished, self.ready_timeout_secs.is_some())?;
        Ok(PrepareLogs { rdrand, image })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn serial(lines: &[&str]) -> Serial {
        Serial {
            lines: lines.iter().map(|l| l.as_bytes().to_vec()).collect(),
            ..Serial::default()
        }
    }

    #[test]
    fn a_guest_that_ran_out_of_memory_is_told_to_use_a_larger_memory() {
        for line in [
            "Kernel panic - not syncing: System is deadlocked on memory",
            "Out of memory: Killed process 1 (init)",
        ] {
            for finished in [true, false] {
                let err = prepare_log_verdict(&serial(&[line]), finished).unwrap_err();
                assert_eq!(err.kind, InfraKind::RootFs, "{line}");
                assert!(err.detail.contains("ran out of memory"), "{err}");
            }
        }
    }

    #[test]
    fn a_guest_that_panicked_for_another_reason_is_not_told_to_use_more_memory() {
        for line in [
            "Kernel panic - not syncing: VFS: Unable to mount root fs on unknown-block(0,0)",
            "Kernel panic - not syncing: No working init found.  Try passing init= option to kernel.",
        ] {
            for finished in [true, false] {
                let err = prepare_log_verdict(&serial(&[line]), finished).unwrap_err();
                assert_eq!(err.kind, InfraKind::RootFs, "{line}");
                assert!(err.detail.contains("base image may be broken"), "{err}");
                assert!(!err.detail.contains("memory_mib"), "{err}");
            }
        }
    }

    #[test]
    fn a_guest_that_says_nothing_of_the_kind_is_still_reported_as_the_wrong_image() {
        let err = prepare_log_verdict(&serial(&["hello"]), true).unwrap_err();
        assert_eq!(err.kind, InfraKind::WrongImage);
    }
}
