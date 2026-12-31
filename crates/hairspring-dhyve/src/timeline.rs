//! Reading a restored VM's whole run log for the exact branch count of each thing the guest wrote (experimental, for branch
//! points). The VM logs how many branches passed before each exit, so the count of an exit is the count of the save plus every
//! one of those since the control connection was made. A console line is logged as sent at the exit that wrote its last byte.
use crate::runlog::{connect_text, parse_det};
use std::collections::BTreeMap;
use std::io::BufRead;

const SENT: &str = "det_uart: TX \"";
const HASH: &str = "STATE_HASH ";
const STOP: &str = "director stop kind=";

/// What a run log says of counts.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Timeline {
    /// The count the run was restored at.
    pub start: u64,
    /// The count at its last exit.
    pub end: u64,
    /// Each console line as the VM logged it, with the count at the exit that wrote its last byte.
    pub lines: Vec<(u64, String)>,
    /// The state at the end, by name (`final_regs`, `final_mem`, `final_devices`).
    pub hashes: BTreeMap<String, String>,
}

/// `VTIME <a> -> <b> (+<n> branches)` as its three numbers.
fn step_of(text: &str) -> Option<(u64, u64, u64)> {
    let rest = text.strip_prefix("VTIME ")?;
    let (from, rest) = rest.split_once(" -> ")?;
    let (to, rest) = rest.split_once(" (+")?;
    let by = rest.strip_suffix(" branches)")?;
    Some((from.parse().ok()?, to.parse().ok()?, by.parse().ok()?))
}

fn restored_count(text: &str) -> Option<u64> {
    let rest = text.strip_prefix(STOP)?;
    let count = rest
        .split(' ')
        .find_map(|p| p.strip_prefix("branch_count="))?;
    count.parse().ok()
}

/// Reads the log of the run whose control socket is `sock`. The message says why the counts of a log cannot be told.
pub(crate) fn read<R: BufRead>(reader: R, sock: &str) -> Result<Timeline, &'static str> {
    let connect = connect_text(sock);
    let mut out = Timeline::default();
    let mut start: Option<u64> = None;
    let mut connected = false;
    let mut vtime: Option<u64> = None;
    for line in reader.split(b'\n') {
        let line = line.map_err(|_| "the log could not be read")?;
        let text = String::from_utf8_lossy(&line);
        let Some((_, body)) = parse_det(&text) else {
            continue;
        };
        if !connected {
            start = start.or_else(|| restored_count(body));
            if body == connect {
                connected = true;
                out.start = start.ok_or("the log does not say where the run was restored")?;
                out.end = out.start;
            }
        } else if let Some((from, to, by)) = step_of(body) {
            // Each count goes on from the last: a log with a part missing gives no counts at all.
            if vtime.is_some_and(|v| v != from) {
                return Err("a part of the log is missing");
            }
            vtime = Some(to);
            out.end = out
                .end
                .checked_add(by)
                .ok_or("a count in the log is out of range")?;
        } else if let Some(sent) = body.strip_prefix(SENT).and_then(|r| r.strip_suffix('"')) {
            out.lines.push((out.end, sent.to_string()));
        } else if let Some((name, value)) = body.strip_prefix(HASH).and_then(|r| r.split_once('='))
        {
            out.hashes.insert(name.to_string(), value.to_string());
        }
    }
    if connected {
        Ok(out)
    } else {
        Err("the log does not show that the run went on")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOCK: &str = "/s/ctl.sock";

    fn log(body: &[&str]) -> String {
        let head = [
            "director stop kind=1 stop_seq=1 branch_count=434472893 probe_id=0",
            "VTIME 0 -> 1752450202 (+434472893 branches)",
            "director runtime connected control=/s/ctl.sock",
        ];
        head.iter()
            .chain(body)
            .enumerate()
            .map(|(i, l)| format!("[det_counter={}] {l}\n", i + 1))
            .collect()
    }

    fn read_log(body: &[&str]) -> Result<Timeline, &'static str> {
        read(log(body).as_bytes(), SOCK)
    }

    #[test]
    fn counts_add_up_from_the_save_and_each_line_has_the_count_of_its_last_byte() {
        let t = read_log(&[
            "VTIME 1752450202 -> 1752450226 (+6 branches)",
            "VMEXIT reason=INOUT(0) rip=0xffffffff81e9c251",
            "  INOUT port=0x3f8 out bytes=1",
            "det_uart: TX \"HS_JOB 00000000000000000001 rc=0\"",
            "VTIME 1752450226 -> 1752450374 (+37 branches)",
            "det_uart: TX \"O VTIME 1 -> 2 (+9 branches)\"",
            "STATE_HASH final_regs=0x01",
            "STATE_HASH final_mem=0x02",
        ])
        .unwrap();
        assert_eq!((t.start, t.end), (434_472_893, 434_472_936));
        let line = |at: u64, text: &str| (at, text.to_string());
        assert_eq!(
            t.lines,
            [
                line(434_472_899, "HS_JOB 00000000000000000001 rc=0"),
                line(434_472_936, "O VTIME 1 -> 2 (+9 branches)")
            ]
        );
        assert_eq!(t.hashes["final_regs"], "0x01");
        assert_eq!(t.hashes["final_mem"], "0x02");
    }

    #[test]
    fn a_log_with_a_part_missing_gives_no_counts() {
        let gap = read_log(&[
            "VTIME 1752450202 -> 1752450226 (+6 branches)",
            "VTIME 1752450227 -> 1752450374 (+37 branches)",
        ]);
        assert_eq!(gap, Err("a part of the log is missing"));
        assert!(read(&b"[det_counter=1] VTIME_INIT\n"[..], SOCK).is_err());
        let other = log(&[]).replace("/s/ctl", "/t/ctl");
        assert!(read(other.as_bytes(), SOCK).is_err());
        let no_stop = "[det_counter=1] director runtime connected control=/s/ctl.sock\n";
        assert!(read(no_stop.as_bytes(), SOCK).is_err());
    }
}
