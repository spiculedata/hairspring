//! What a prepare's logs say, read before its run files are removed: whether the CPU can trap the random-number
//! instruction, and, for a user-program image, whether the guest is one that runs user programs and found the program
//! startable.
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
    if serial
        .lines
        .iter()
        .any(|l| String::from_utf8_lossy(l).contains(UNPACK_FAILED))
    {
        return Err(InfraError::new(InfraKind::RootFs, UNPACK_TEXT));
    }
    if let Some(detail) = marks_of(&serial.lines).launch_failure {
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
        let image = prepare_log_verdict(&serial, finished)?;
        Ok(PrepareLogs { rdrand, image })
    }
}
