//! Which ends of the VM program are normal, as far as its exit status says, and the one status that has a meaning of its own.
use crate::error::{InfraError, InfraKind};
use crate::runlog::{parse_det, LogEnd};
use crate::safe_open::open_regular;
use std::io::{BufRead, BufReader};
use std::path::Path;

/// The VM program ends with this status when the guest was not stopped at the count that it was told to stop at. Nothing of such a
/// run may be used, and the status alone says so: a log without its line changes nothing.
const WRONG_STOP_STATUS: i32 = 6;
const WRONG_STOP: &str = "WRONG_STOP target=";

/// The error of a VM that ended with [`WRONG_STOP_STATUS`]; `None` for any other status. The two counts are added when the run log
/// has them.
pub(crate) fn wrong_stop(status: Option<i32>, run_log: &Path) -> Option<InfraError> {
    if status != Some(WRONG_STOP_STATUS) {
        return None;
    }
    let counts = open_regular(run_log)
        .ok()
        .and_then(|f| wrong_stop_counts(BufReader::new(f)));
    let detail = counts.map_or_else(String::new, |(target, count)| {
        format!("told {target}, stopped at {count}")
    });
    Some(InfraError::new(InfraKind::WrongStop, detail))
}

/// The counts of the first line `WRONG_STOP target=<n> count=<n>, exiting`.
fn wrong_stop_counts<R: BufRead>(reader: R) -> Option<(u64, u64)> {
    reader.split(b'\n').map_while(Result::ok).find_map(|line| {
        let line = String::from_utf8_lossy(&line);
        let (_, text) = parse_det(&line)?;
        let (target, count) = text
            .strip_prefix(WRONG_STOP)?
            .strip_suffix(", exiting")?
            .split_once(" count=")?;
        let number = |t: &str| {
            t.bytes()
                .all(|b| b.is_ascii_digit())
                .then(|| t.parse().ok())
        };
        Some((number(target)??, number(count)??))
    })
}

impl LogEnd {
    /// This end, or [`LogEnd::Other`] when the VM program's exit status does not belong to it. The normal ends are:
    ///
    /// * the guest's exit call: the VM program ends with 0, whatever status the guest gave;
    /// * the branch limit: it cannot tell the closed connection, so it ends with 4, or by a signal (`None`).
    pub(crate) fn with_status(self, status: Option<i32>) -> LogEnd {
        let is_normal = match self {
            LogEnd::Exit(_) => status == Some(0),
            LogEnd::BranchLimit => matches!(status, Some(4) | None),
            LogEnd::Unchecked | LogEnd::Other => true,
        };
        if is_normal {
            self
        } else {
            LogEnd::Other
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_that_does_not_belong_to_the_end_in_the_log_makes_it_another_end() {
        let (exit, limit) = (LogEnd::Exit(3), LogEnd::BranchLimit);
        assert_eq!(exit.with_status(Some(0)), exit);
        assert_eq!(limit.with_status(Some(4)), limit);
        assert_eq!(limit.with_status(None), limit);
        for status in [Some(1), Some(3), Some(4), Some(6), Some(70), None] {
            assert_eq!(exit.with_status(status), LogEnd::Other, "{status:?}");
        }
        for status in [0, 1, 2, 3, 5, 6, 100] {
            assert_eq!(limit.with_status(Some(status)), LogEnd::Other, "{status}");
        }
    }

    #[test]
    fn only_a_whole_line_of_the_vm_program_gives_the_counts() {
        let counts = |text: &str| wrong_stop_counts(text.as_bytes());
        let line = "[det_counter=9] WRONG_STOP target=100 count=105, exiting\n";
        assert_eq!(counts(line), Some((100, 105)));
        assert_eq!(counts(&format!("noise\n{line}more\n")), Some((100, 105)));
        for other in [
            "",
            "WRONG_STOP target=100 count=105, exiting\n",
            "[det_counter=9] WRONG_STOP target=100 count=105\n",
            "[det_counter=9] WRONG_STOP target= count=105, exiting\n",
            "[det_counter=9] WRONG_STOP target=1 count=+5, exiting\n",
            "[det_counter=9] WRONG_STOP target=1 count=99999999999999999999999, exiting\n",
            "[det_counter=9] det_uart: TX \"WRONG_STOP target=1 count=2, exiting\"\n",
        ] {
            assert_eq!(counts(other), None, "{other}");
        }
    }

    #[test]
    fn the_status_alone_is_the_error_and_no_other_status_is() {
        let nowhere = Path::new("/nonexistent/run.log");
        let e = wrong_stop(Some(6), nowhere).unwrap();
        assert_eq!(
            e.to_string(),
            "the machine did not stop at the count it was told to; this trial gives no answer"
        );
        for status in [Some(0), Some(4), Some(5), Some(7), None] {
            assert_eq!(wrong_stop(status, nowhere), None);
        }
    }
}
