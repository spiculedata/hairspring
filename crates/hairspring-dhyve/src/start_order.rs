//! Whether a machine that was started from power-on had been set up before its guest began. The VM program logs that it is connected to its
//! director near the end of its set-up, so that line must come before the first exit of the guest. When the guest was
//! first, it may have read tables that were not written yet, and then its start differs from every other. A restore has no such
//! order: its guest was set up long before.
use crate::runlog::{connect_text, parse_det};
use crate::safe_open::open_regular;
use std::io::{BufRead, BufReader};
use std::path::Path;

const FIRST_EXIT: &str = "VMEXIT ";
/// How often a machine is started at most until one start can be used.
pub(crate) const MAX_STARTS: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StartOrder {
    SetUpFirst,
    GuestFirst,
    /// Neither line is there yet, or the log cannot be read.
    NotShown,
}

/// What the run log of a start shows, up to the first of the two lines.
pub(crate) fn start_order(run_log: &Path, sock: &Path) -> StartOrder {
    open_regular(run_log).map_or(StartOrder::NotShown, |f| {
        order_in(BufReader::new(f), &sock.display().to_string())
    })
}

fn order_in<R: BufRead>(mut reader: R, sock: &str) -> StartOrder {
    let connected = connect_text(sock);
    let mut raw = Vec::new();
    loop {
        raw.clear();
        match reader.read_until(b'\n', &mut raw) {
            Ok(n) if n > 0 && raw.last() == Some(&b'\n') => raw.pop(),
            _ => return StartOrder::NotShown,
        };
        let line = String::from_utf8_lossy(&raw);
        match parse_det(&line) {
            Some((_, text)) if text == connected => return StartOrder::SetUpFirst,
            Some((_, text)) if text.starts_with(FIRST_EXIT) => return StartOrder::GuestFirst,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOCK: &str = "/state/runs/T/r01/ctl.sock";

    // The first lines of real logs, with the paths replaced and the odd one's lines between left out.
    const GOOD: &str = "bhyve: Invalid reference in configuration value \"console=ttyS0\"\n\
        [det_counter=1] VTIME_INIT\n\
        [det_counter=2] det_uart: opened deterministic console\n\
        [det_counter=3] VTIME 0 -> 238492 (+59623 branches)\n\
        [det_counter=4] director runtime connected control=/state/runs/T/r01/ctl.sock\n\
        [det_counter=5] VMEXIT reason=INOUT(0) rip=0x4dfee48\n\
        [det_counter=6]   INOUT port=0x3fb out bytes=1\n";
    const GOOD_TOO: &str = "[det_counter=1] VTIME_INIT\n\
        [det_counter=2] det_uart: opened deterministic console\n\
        [det_counter=3] director runtime connected control=/state/runs/T/r01/ctl.sock\n\
        [det_counter=4] VTIME 0 -> 238492 (+59623 branches)\n\
        [det_counter=5] VMEXIT reason=INOUT(0) rip=0x4dfee48\n";
    const ODD: &str = "[det_counter=1] VTIME_INIT\n\
        [det_counter=2] det_uart: opened deterministic console\n\
        [det_counter=3] VTIME 0 -> 238492 (+59623 branches)\n\
        [det_counter=4] VMEXIT reason=INOUT(0) rip=0x4dfee48\n\
        [det_counter=5]   INOUT port=0x3fb out bytes=1\n\
        [det_counter=289] director runtime connected control=/state/runs/T/r01/ctl.sock\n";

    fn order(text: &str) -> StartOrder {
        order_in(text.as_bytes(), SOCK)
    }

    #[test]
    fn the_line_of_the_set_up_must_come_before_the_guests_first_exit() {
        assert_eq!(order(GOOD), StartOrder::SetUpFirst);
        assert_eq!(order(GOOD_TOO), StartOrder::SetUpFirst);
        assert_eq!(order(ODD), StartOrder::GuestFirst);
    }

    #[test]
    fn a_log_with_its_beginning_cut_off_or_without_the_line_is_no_proof() {
        let from = |text: &'static str, at: &str| order(&text[text.find(at).unwrap()..]);
        assert_eq!(from(GOOD, "[det_counter=5]"), StartOrder::GuestFirst);
        assert_eq!(order(""), StartOrder::NotShown);
        assert_eq!(order("[det_counter=1] VTIME_INIT\n"), StartOrder::NotShown);
        // Half a line may still become another, and another machine's socket is not this one's.
        let line = "[det_counter=1] director runtime connected control=/state/runs/T/r01/ctl.sock";
        assert_eq!(order(line), StartOrder::NotShown);
        assert_eq!(order(&format!("{line}2\n")), StartOrder::NotShown);
        // What the guest prints is in the log as text of the console.
        let printed = format!("[det_counter=1] det_uart: TX \"{line}\"\n");
        assert_eq!(order(&printed), StartOrder::NotShown);
        assert_eq!(
            start_order(Path::new("/nonexistent/run.log"), Path::new(SOCK)),
            StartOrder::NotShown
        );
    }
}
