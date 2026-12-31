//! Reading the VM's `run.log` for the two things the control endpoint needs to know: that a held stop is still held (so a
//! shutdown reaches a stopped guest), and that a RESUME was taken (so a restore is running and not stuck at its stop).
//!
//! A line of interest is `[det_counter=<n>] <text>`. Only complete lines (ending in a newline) are read, because the VM
//! writes one log line in three writes. A restore replays its stop, then logs some lines that belong to the replay itself
//! and are skipped, then logs the line that shows its control connection was made: that is the first sign of RESUME.
//! Two kinds of line are skipped, and a restore whose restored instruction pointer is unknown skips only the second:
//!  1. a debug exit at exactly the restored instruction pointer (`VMEXIT reason=DEBUG(21) rip=0x<hex>`);
//!  2. the one `VTIME 0 -> <vtime> (+<branches> branches)` line whose values are the stop's own.

use crate::wire::Kind;

/// The most of a line shown in a message.
pub const SHOWN_BYTES: usize = 80;
/// The text the VM logs when its control connection is made.
const CONNECT_PREFIX: &str = "director runtime connected";
const EXCLUDED_PREFIXES: [&str; 2] = ["director stale resume", "director unknown command"];

/// The text of the stop line for an event.
pub fn stop_text(stop_seq: u64, branch_count: u64) -> String {
    format!("director stop kind=1 stop_seq={stop_seq} branch_count={branch_count} probe_id=0")
}

/// [`stop_text`] for a stop of `kind`: the number logged is the message type (`Ready` 1, `Stopped` 2).
pub fn stop_text_of(kind: Kind, stop_seq: u64, branch_count: u64) -> String {
    format!(
        "director stop kind={} stop_seq={stop_seq} branch_count={branch_count} probe_id=0",
        kind.code()
    )
}

/// The text of the connect line for a control socket.
pub fn connect_text(sock: &str) -> String {
    format!("{CONNECT_PREFIX} control={sock}")
}

/// `(counter, text)` of a `[det_counter=<n>] <text>` line.
pub fn parse_det(line: &str) -> Option<(u64, &str)> {
    let rest = line.strip_prefix("[det_counter=")?;
    let (digits, text) = rest.split_once("] ")?;
    if digits.is_empty() || digits.len() > 19 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((digits.parse().ok()?, text))
}

/// The first bytes of a log line as printable ASCII only: a log line can carry the guest's serial text, control
/// characters and escape sequences, so nothing else is ever kept or shown.
pub fn shown(text: &str) -> String {
    text.bytes()
        .take(SHOWN_BYTES)
        .map(|b| {
            if (0x20..0x7f).contains(&b) {
                b as char
            } else {
                '?'
            }
        })
        .collect()
}

/// Whether the stop line is the last det line in `raw`: `Some(true)` when no det line follows it (a partial one counts),
/// `Some(false)` when one does, `None` when the stop line is not there.
pub fn stop_held(raw: &[u8], stop_seq: u64, branch_count: u64) -> Option<bool> {
    stop_held_in(raw, stop_seq, branch_count)
}

/// [`stop_held`] on a reader, a line at a time, so a large log is not held in memory.
pub fn stop_held_in<R: std::io::BufRead>(
    reader: R,
    stop_seq: u64,
    branch_count: u64,
) -> Option<bool> {
    line_held_in(reader, &stop_text(stop_seq, branch_count))
}

/// Whether the det line `stop` is the last one, as [`stop_held`] says it.
pub(crate) fn line_held_in<R: std::io::BufRead>(mut reader: R, stop: &str) -> Option<bool> {
    let mut seen = false;
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) => return seen.then_some(true),
            // A log that cannot be read is not shown to hold the stop: no shutdown is sent on it.
            Err(_) => return None,
            Ok(_) => {}
        }
        let complete = line.last() == Some(&b'\n');
        let text = String::from_utf8_lossy(&line);
        let text = text.trim_end_matches('\n');
        if !complete {
            // A partial last line counts as a det line only when it has begun to be one.
            return seen.then(|| !text.starts_with("[det_counter="));
        }
        let Some((_, body)) = parse_det(text) else {
            continue;
        };
        if seen {
            return Some(false);
        }
        seen = body == stop;
    }
}

/// A control stop the VM logged: `director stop kind=<k> stop_seq=<n> branch_count=<n> probe_id=<n>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StopLine {
    pub kind: u64,
}

fn digits(text: &str) -> Option<u64> {
    (!text.is_empty() && text.len() <= 19 && text.bytes().all(|b| b.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

/// The stop line form, with digits only in every number.
pub fn parse_stop(text: &str) -> Option<StopLine> {
    let rest = text.strip_prefix("director stop kind=")?;
    let mut parts = rest.split(' ');
    let kind = digits(parts.next()?)?;
    for key in ["stop_seq=", "branch_count=", "probe_id="] {
        digits(parts.next()?.strip_prefix(key)?)?;
    }
    parts.next().is_none().then_some(StopLine { kind })
}

/// The first control stop logged after the connect line of `sock`. A VM that stops again after it was resumed shows one;
/// which kind it is says what stopped it, and is recorded, not guessed. Reads a line at a time.
pub fn stop_after_connect<R: std::io::BufRead>(reader: R, sock: &str) -> Option<StopLine> {
    let connect = connect_text(sock);
    let mut after = false;
    for line in reader.split(b'\n') {
        let Ok(bytes) = line else {
            return None;
        };
        let text = String::from_utf8_lossy(&bytes);
        let Some((_, body)) = parse_det(&text) else {
            continue;
        };
        if after {
            if let Some(stop) = parse_stop(body) {
                return Some(stop);
            }
        }
        after = after || body == connect;
    }
    None
}

/// The branch count the VM's fence is armed at for every trial: the restore's `deterministic.max_branches`, and the target the
/// RESUME answer carries.
const FENCE_ARMED_PREFIX: &str = "fence armed at target=";
const FENCE_EXIT_TEXT: &str = "VMEXIT reason=DET_FENCE(29) ";
const VMEXIT_TEXT: &str = "VMEXIT reason=";
const FINAL_HASHES: [&str; 3] = [
    "STATE_HASH final_regs=0x",
    "STATE_HASH final_mem=0x",
    "STATE_HASH final_devices=0x",
];
const DEVICE_CAPTURE_TEXT: &str = "DEVICE_CAPTURE empty ";
/// How many of the last det lines are kept to read the end from: the fence exit, three hashes, and one note.
const END_LINES: usize = 8;

fn is_hash(text: &str, prefix: &str) -> bool {
    text.strip_prefix(prefix).is_some_and(|hex| {
        !hex.is_empty() && hex.len() <= 16 && hex.bytes().all(|b| b.is_ascii_hexdigit())
    })
}

/// How the VM of a restore ended, as far as its run log shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LogEnd {
    /// Not read: the caller has no run log (a console log alone), so nothing is said about the end.
    #[default]
    Unchecked,
    /// The program used up the branch limit: the fence fired and the VM ended (see [`log_end`]).
    BranchLimit,
    /// The guest asked the VM to exit with this status (`VMCALL_EXIT`), and the log ends there.
    Exit(i32),
    /// Anything else, including a log that cannot be read whole.
    Other,
}

/// The text bhyve writes to its standard error, which shares the run log, when it cannot tell its director that the fence fired
/// because the host has closed the connection (`director_runtime.c`, `director_runtime_send_event`). It has no det prefix.
const EVENT_WRITE_FAILED: &str = "director event write failed";
const VMCALL_EXIT_REASON: &str = "VMEXIT reason=VMCALL(26) ";
const VMCALL_LINE: &str = "VMCALL ";
const VMCALL_EXIT_TEXT: &str = "VMCALL_EXIT: code=";
/// Marks a line of the end that is not a det line.
const NOT_DET: char = '\u{0}';

/// Reads how the VM of a restore ended from its run log, as positive proof only; anything not shown whole is [`LogEnd::Other`].
///
/// Both ends below need a log that is whole (every line ends in a newline), the connect line of `sock`, and no line of the
/// VM talking to its director after it. After the last exit line the log holds only the lines bhyve writes on that end, then the
/// three final state hashes in order, then at most the note that no device state was captured:
///
/// * [`LogEnd::BranchLimit`]: the fence was armed at the branch limit (`fence armed at target=<limit>`) before the connect line or straight after it, the last exit is
///   `VMEXIT reason=DET_FENCE(29)`, and after the note may come the one line `director event write failed` that bhyve writes
///   (with no det prefix) when the host has closed its end; nothing else. Which of that line or death by SIGPIPE follows is not
///   shown by the log, so both are accepted and the exit status is not read.
/// * [`LogEnd::Exit`]: the last exit is `VMEXIT reason=VMCALL(26)`, followed by `VMCALL` lines and, last of them,
///   `VMCALL_EXIT: code=<n>`. A guest that exits in the normal way ends so, with `n` equal to
///   the reported code (or 128 plus the signal).
///
/// A guest halt or power-off, a VM that was destroyed, a log cut short and a log with more after the hashes are `Other`.
pub fn log_end<R: std::io::BufRead>(reader: R, sock: &str) -> LogEnd {
    log_end_at(
        reader,
        sock,
        hairspring_engine::config::DHYVE_DEFAULT_BRANCH_LIMIT,
    )
}

/// [`log_end`] for a VM whose fence was armed at `limit` branches (the target's `branch_limit`).
pub fn log_end_at<R: std::io::BufRead>(mut reader: R, sock: &str, limit: u64) -> LogEnd {
    let armed_text = format!("{FENCE_ARMED_PREFIX}{limit}");
    let connect = connect_text(sock);
    let (mut armed, mut connected) = (false, false);
    let mut end: std::collections::VecDeque<String> = std::collections::VecDeque::new();
    let mut raw = Vec::new();
    loop {
        raw.clear();
        match reader.read_until(b'\n', &mut raw) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => return LogEnd::Other,
        }
        if raw.last() != Some(&b'\n') {
            return LogEnd::Other;
        }
        raw.pop();
        let line = String::from_utf8_lossy(&raw).into_owned();
        let body = parse_det(&line).map(|(_, body)| body);
        if !connected {
            match body {
                Some(b) if b == armed_text => armed = true,
                Some(b) if b == connect => connected = true,
                _ => {}
            }
            continue;
        }
        // The VM talking to its director after the resume (a stop, a refusal) is not the VM ending on its own.
        if body.is_some_and(|b| b.starts_with("director ")) {
            return LogEnd::Other;
        }
        if end.len() == END_LINES {
            end.pop_front();
        }
        // The fence's own line can come straight after the connect line, before the guest has run (see `with_fence`).
        if !armed && end.is_empty() && body == Some(armed_text.as_str()) {
            armed = true;
            continue;
        }
        end.push_back(body.map_or_else(|| format!("{NOT_DET}{line}"), str::to_string));
    }
    if !connected {
        return LogEnd::Other;
    }
    // Everything after the last exit line, as the hashes and what may follow them; the exit lines before it are read below.
    let Some(exit) = end.iter().rposition(|l| l.starts_with(VMEXIT_TEXT)) else {
        return LogEnd::Other;
    };
    let tail: Vec<&str> = end.iter().skip(exit).map(String::as_str).collect();
    let Some(hashes) = tail.iter().position(|l| is_hash(l, FINAL_HASHES[0])) else {
        return LogEnd::Other;
    };
    let (before, from_hashes) = tail.split_at(hashes);
    let mut rest = from_hashes.iter().copied();
    let all_hashes = rest.next().is_some()
        && FINAL_HASHES[1..]
            .iter()
            .all(|prefix| rest.next().is_some_and(|l| is_hash(l, prefix)));
    if !all_hashes {
        return LogEnd::Other;
    }
    let after: Vec<&str> = rest.collect();
    let (note, failed) = match after.as_slice() {
        [] => (false, false),
        [n] if n.starts_with(DEVICE_CAPTURE_TEXT) => (true, false),
        [w] if is_write_failed(w) => (false, true),
        [n, w] if n.starts_with(DEVICE_CAPTURE_TEXT) && is_write_failed(w) => (true, true),
        _ => return LogEnd::Other,
    };
    let _ = note;
    match before {
        [fence] if armed && fence.starts_with(FENCE_EXIT_TEXT) => LogEnd::BranchLimit,
        [first, middle @ .., last] if first.starts_with(VMCALL_EXIT_REASON) && !failed => {
            let code = last
                .strip_prefix(VMCALL_EXIT_TEXT)
                .filter(|c| !c.is_empty() && c.len() <= 4 && c.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|c| c.parse().ok());
            let others_are_vmcalls = middle.iter().all(|l| l.starts_with(VMCALL_LINE));
            match code {
                Some(code) if others_are_vmcalls => LogEnd::Exit(code),
                _ => LogEnd::Other,
            }
        }
        _ => LogEnd::Other,
    }
}

fn is_write_failed(line: &str) -> bool {
    line.strip_prefix(NOT_DET) == Some(EVENT_WRITE_FAILED)
}

/// What the scan has decided so far.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScanState {
    Pending,
    /// The connect line came first: RESUME was taken.
    Seen,
    /// The first line that counts was the VM refusing the command.
    Excluded(String),
    /// The first line that counts was something else.
    Other(String),
}

/// What a restore's scan needs to know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreScanKeys {
    /// The kind of the stop the checkpoint was taken at.
    pub kind: Kind,
    pub stop_seq: u64,
    pub branch_count: u64,
    pub vtime_ns: u64,
    pub vcpu_id: u32,
    /// The restored instruction pointer; `None` when it could not be read from the checkpoint.
    pub rip: Option<u64>,
    /// The control socket path of this restore.
    pub sock: String,
}

/// An incremental reader of the bytes of `run.log`.
#[derive(Debug, Clone)]
pub struct RestoreScan {
    keys: RestoreScanKeys,
    stop: String,
    connect: String,
    tail: Vec<u8>,
    seen_stop: bool,
    vtime_skipped: bool,
    /// The line that says the fence was armed at this restore's own limit, until it has been passed.
    fence: Option<String>,
    skipped: u32,
    state: ScanState,
}

impl RestoreScan {
    pub fn new(keys: RestoreScanKeys) -> RestoreScan {
        RestoreScan {
            stop: stop_text_of(keys.kind, keys.stop_seq, keys.branch_count),
            connect: connect_text(&keys.sock),
            keys,
            tail: Vec::new(),
            seen_stop: false,
            vtime_skipped: false,
            fence: None,
            skipped: 0,
            state: ScanState::Pending,
        }
    }

    /// The same scan for a restore whose fence is armed at `target` branches (0: it has none). The line about
    /// the fence nearly always comes before the stop line, but real logs have shown it straight after that line, or after
    /// the connect line. After the stop line it is passed over once, and only at this very target.
    pub fn with_fence(self, target: u64) -> RestoreScan {
        RestoreScan {
            fence: (target != 0).then(|| format!("{FENCE_ARMED_PREFIX}{target}")),
            ..self
        }
    }

    pub fn state(&self) -> &ScanState {
        &self.state
    }

    /// How many lines of the skipped kinds have been passed since the stop line.
    pub fn skipped(&self) -> u32 {
        self.skipped
    }

    fn is_dropped_debug(&self, text: &str) -> bool {
        let Some(rip) = self.keys.rip else {
            return false;
        };
        text.strip_prefix("VMEXIT reason=DEBUG(21) rip=0x")
            .filter(|h| !h.is_empty() && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
            .and_then(|h| u64::from_str_radix(h, 16).ok())
            == Some(rip)
    }

    fn is_start_vtime(&self, text: &str) -> bool {
        if self.vtime_skipped {
            return false;
        }
        let Some(rest) = text.strip_prefix("VTIME 0 -> ") else {
            return false;
        };
        let Some((vtime, tail)) = rest.split_once(" (+") else {
            return false;
        };
        let Some(branches) = tail.strip_suffix(" branches)") else {
            return false;
        };
        digits(vtime) == Some(self.keys.vtime_ns)
            && digits(branches) == Some(self.keys.branch_count)
    }

    /// Takes the next bytes of the log and returns the state.
    pub fn feed(&mut self, data: &[u8]) -> &ScanState {
        if self.state != ScanState::Pending {
            return &self.state;
        }
        self.tail.extend_from_slice(data);
        let buffered = std::mem::take(&mut self.tail);
        let text = String::from_utf8_lossy(&buffered).into_owned();
        let mut parts: Vec<&str> = text.split('\n').collect();
        let tail = parts.pop().unwrap_or("");
        for line in parts {
            let Some((_, body)) = parse_det(line) else {
                continue;
            };
            if self.fence.as_deref() == Some(body) {
                // Said once for each start, before the stop line or after it.
                self.fence = None;
                self.skipped += u32::from(self.seen_stop);
                continue;
            }
            if !self.seen_stop {
                self.seen_stop = body == self.stop;
                continue;
            }
            if self.is_dropped_debug(body) {
                self.skipped += 1;
                continue;
            }
            if self.is_start_vtime(body) {
                self.vtime_skipped = true;
                self.skipped += 1;
                continue;
            }
            self.state = if body == self.connect {
                ScanState::Seen
            } else if EXCLUDED_PREFIXES.iter().any(|p| body.starts_with(p)) {
                ScanState::Excluded(shown(body))
            } else {
                ScanState::Other(shown(body))
            };
            return &self.state;
        }
        self.tail = tail.as_bytes().to_vec();
        &self.state
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOCK: &str = "/w/state/run/ctl.sock";

    fn keys(rip: Option<u64>) -> RestoreScanKeys {
        RestoreScanKeys {
            kind: Kind::Ready,
            stop_seq: 3,
            branch_count: 1000,
            vtime_ns: 5_000,
            vcpu_id: 0,
            rip,
            sock: SOCK.to_string(),
        }
    }

    fn det(n: u64, text: &str) -> String {
        format!("[det_counter={n}] {text}\n")
    }

    fn stop() -> String {
        det(1, &stop_text(3, 1000))
    }

    fn feed_all(scan: &mut RestoreScan, text: &str) -> ScanState {
        scan.feed(text.as_bytes()).clone()
    }

    #[test]
    fn det_lines_parse_strictly() {
        assert_eq!(parse_det("[det_counter=12] hello"), Some((12, "hello")));
        assert_eq!(parse_det("[det_counter=] x"), None);
        assert_eq!(parse_det("[det_counter=1x] x"), None);
        assert_eq!(parse_det("[det_counter=1]x"), None);
        assert_eq!(parse_det("det_counter=1] x"), None);
        assert_eq!(
            parse_det(&format!("[det_counter={}] x", "9".repeat(25))),
            None
        );
    }

    #[test]
    fn the_connect_line_straight_after_the_stop_is_a_resume_that_was_taken() {
        let mut scan = RestoreScan::new(keys(Some(0x1234)));
        let log = format!("{}{}", stop(), det(2, &connect_text(SOCK)));
        assert_eq!(feed_all(&mut scan, &log), ScanState::Seen);
        assert_eq!(scan.skipped(), 0);
    }

    #[test]
    fn a_debug_exit_at_the_restored_rip_and_the_start_vtime_line_are_skipped() {
        let mut scan = RestoreScan::new(keys(Some(0xffff_ffff_8123_4567)));
        let log = [
            stop(),
            det(2, "VMEXIT reason=DEBUG(21) rip=0xffffffff81234567"),
            det(3, "VTIME 0 -> 5000 (+1000 branches)"),
            det(4, &connect_text(SOCK)),
        ]
        .concat();
        assert_eq!(feed_all(&mut scan, &log), ScanState::Seen);
        assert_eq!(scan.skipped(), 2);
    }

    #[test]
    fn a_debug_exit_at_another_rip_decides_the_state_as_other() {
        let mut scan = RestoreScan::new(keys(Some(0x1234)));
        let log = [
            stop(),
            det(2, "VMEXIT reason=DEBUG(21) rip=0x9999"),
            det(3, &connect_text(SOCK)),
        ]
        .concat();
        assert!(
            matches!(feed_all(&mut scan, &log), ScanState::Other(t) if t.contains("rip=0x9999"))
        );
    }

    #[test]
    fn with_the_rip_unknown_no_debug_line_is_skipped() {
        let mut scan = RestoreScan::new(keys(None));
        let log = [
            stop(),
            det(2, "VMEXIT reason=DEBUG(21) rip=0x1234"),
            det(3, &connect_text(SOCK)),
        ]
        .concat();
        assert!(matches!(feed_all(&mut scan, &log), ScanState::Other(_)));
    }

    #[test]
    fn only_the_first_start_vtime_line_with_the_stops_own_values_is_skipped() {
        let mut scan = RestoreScan::new(keys(None));
        let log = [
            stop(),
            det(2, "VTIME 0 -> 5000 (+1000 branches)"),
            det(3, "VTIME 0 -> 5000 (+1000 branches)"),
        ]
        .concat();
        assert!(matches!(feed_all(&mut scan, &log), ScanState::Other(_)));
        let mut scan = RestoreScan::new(keys(None));
        let log = [stop(), det(2, "VTIME 0 -> 5001 (+1000 branches)")].concat();
        assert!(matches!(feed_all(&mut scan, &log), ScanState::Other(_)));
    }

    #[test]
    fn the_fence_line_may_follow_the_stop_line_once_and_only_at_this_restores_own_limit() {
        // The start of the log of a real trial, whose VM logged the two lines in this order.
        let fence = "fence armed at target=4763978711";
        let connect = connect_text(SOCK);
        let scan_of = |target: u64, lines: &[&str]| {
            let mut scan = RestoreScan::new(keys(None)).with_fence(target);
            let log: String = lines.iter().map(|l| det(2, l)).collect();
            (feed_all(&mut scan, &log), scan.skipped())
        };
        let stop = stop_text(3, 1000);
        let good = 4_763_978_711;
        assert_eq!(
            scan_of(good, &[&stop, fence, &connect]),
            (ScanState::Seen, 1)
        );
        assert_eq!(
            scan_of(good, &[fence, &stop, &connect]),
            (ScanState::Seen, 0)
        );
        for (target, lines) in [
            (good + 1, vec![stop.as_str(), fence, &connect]),
            (0, vec![stop.as_str(), fence, &connect]),
            (good, vec![stop.as_str(), fence, fence, &connect]),
            (good, vec![fence, stop.as_str(), fence, &connect]),
        ] {
            let (state, _) = scan_of(target, &lines);
            assert!(
                matches!(&state, ScanState::Other(t) if t == fence),
                "{target} {lines:?}: {state:?}"
            );
        }
    }

    #[test]
    fn a_refused_command_is_excluded() {
        for text in [
            "director stale resume stop_seq=2",
            "director unknown command 9",
        ] {
            let mut scan = RestoreScan::new(keys(None));
            let log = [stop(), det(2, text)].concat();
            assert!(
                matches!(feed_all(&mut scan, &log), ScanState::Excluded(t) if t.starts_with("director")),
                "{text}"
            );
        }
    }

    #[test]
    fn the_connect_line_of_another_socket_is_not_this_restores() {
        let mut scan = RestoreScan::new(keys(None));
        let log = [stop(), det(2, &connect_text("/other/ctl.sock"))].concat();
        assert!(matches!(feed_all(&mut scan, &log), ScanState::Other(_)));
    }

    #[test]
    fn lines_before_the_stop_line_and_lines_that_are_not_det_lines_are_ignored() {
        let mut scan = RestoreScan::new(keys(None));
        let log = [
            "plain stderr line\n".to_string(),
            det(1, "something before"),
            stop().replace("[det_counter=1]", "[det_counter=2]"),
            "another plain line\n".to_string(),
            det(3, &connect_text(SOCK)),
        ]
        .concat();
        assert_eq!(feed_all(&mut scan, &log), ScanState::Seen);
    }

    #[test]
    fn a_partial_line_waits_for_its_newline_across_feeds() {
        let mut scan = RestoreScan::new(keys(None));
        let whole = [stop(), det(2, &connect_text(SOCK))].concat();
        let (first, second) = whole.split_at(whole.len() - 10);
        assert_eq!(feed_all(&mut scan, first), ScanState::Pending);
        assert_eq!(feed_all(&mut scan, second), ScanState::Seen);
    }

    #[test]
    fn once_decided_the_state_does_not_change() {
        let mut scan = RestoreScan::new(keys(None));
        let log = [
            stop(),
            det(2, &connect_text(SOCK)),
            det(3, "director stale resume"),
        ]
        .concat();
        assert_eq!(feed_all(&mut scan, &log), ScanState::Seen);
        assert_eq!(feed_all(&mut scan, "[det_counter=9] x\n"), ScanState::Seen);
    }

    #[test]
    fn a_shown_line_is_cut_to_printable_ascii_whatever_it_held() {
        let mut scan = RestoreScan::new(keys(None));
        let long = "\u{e9}".repeat(100);
        let log = [stop(), det(2, &long)].concat();
        let ScanState::Other(t) = feed_all(&mut scan, &log) else {
            panic!("not other");
        };
        assert!(
            t.len() <= SHOWN_BYTES && t.bytes().all(|b| (0x20..0x7f).contains(&b)),
            "{t:?}"
        );
    }

    #[test]
    fn a_held_stop_has_no_det_line_after_it() {
        let held = stop();
        assert_eq!(stop_held(held.as_bytes(), 3, 1000), Some(true));
        let moved = [stop(), det(2, "VMEXIT x")].concat();
        assert_eq!(stop_held(moved.as_bytes(), 3, 1000), Some(false));
        let partial = [stop(), "[det_counter=2] VM".to_string()].concat();
        assert_eq!(stop_held(partial.as_bytes(), 3, 1000), Some(false));
        let plain_tail = [stop(), "stderr noise".to_string()].concat();
        assert_eq!(stop_held(plain_tail.as_bytes(), 3, 1000), Some(true));
        assert_eq!(stop_held(b"", 3, 1000), None);
        assert_eq!(stop_held(det(1, "other").as_bytes(), 3, 1000), None);
    }

    #[test]
    fn a_stop_after_the_connect_line_is_found_with_its_kind_and_one_before_it_is_not() {
        let after = [
            stop(),
            det(2, &connect_text(SOCK)),
            det(
                3,
                "director stop kind=2 stop_seq=9 branch_count=4000000000 probe_id=0",
            ),
        ]
        .concat();
        assert_eq!(
            stop_after_connect(after.as_bytes(), SOCK),
            Some(StopLine { kind: 2 })
        );
        let other_kind = [
            det(1, &connect_text(SOCK)),
            det(
                2,
                "director stop kind=1 stop_seq=9 branch_count=5 probe_id=0",
            ),
        ]
        .concat();
        assert_eq!(
            stop_after_connect(other_kind.as_bytes(), SOCK),
            Some(StopLine { kind: 1 })
        );
        let before = [stop(), det(2, &connect_text(SOCK)), det(3, "VMEXIT x")].concat();
        assert_eq!(stop_after_connect(before.as_bytes(), SOCK), None);
        assert_eq!(stop_after_connect(stop().as_bytes(), SOCK), None);
        let other_sock = [
            det(1, &connect_text("/other")),
            det(
                2,
                "director stop kind=2 stop_seq=1 branch_count=1 probe_id=0",
            ),
        ]
        .concat();
        assert_eq!(stop_after_connect(other_sock.as_bytes(), SOCK), None);
        assert_eq!(stop_after_connect(&b"\xff\xfe"[..], SOCK), None);
    }

    #[test]
    fn only_the_exact_stop_line_form_with_plain_digits_counts() {
        assert_eq!(
            parse_stop("director stop kind=1 stop_seq=2 branch_count=3 probe_id=4"),
            Some(StopLine { kind: 1 })
        );
        for bad in [
            "director stop kind=+1 stop_seq=2 branch_count=3 probe_id=4",
            "director stop kind=1 stop_seq=2 branch_count=3",
            "director stop kind=1 stop_seq=2 branch_count=3 probe_id=4 extra",
            "director stop kind=x stop_seq=2 branch_count=3 probe_id=4",
            "director stopped kind=1 stop_seq=2 branch_count=3 probe_id=4",
            "director stop kind=1 stop_seq=2 probe_id=4 branch_count=3",
        ] {
            assert_eq!(parse_stop(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_signed_number_in_the_start_time_line_is_not_the_stops_own() {
        let mut scan = RestoreScan::new(keys(None));
        let log = [stop(), det(2, "VTIME 0 -> +5000 (+1000 branches)")].concat();
        assert!(matches!(feed_all(&mut scan, &log), ScanState::Other(_)));
    }

    #[test]
    fn shown_text_is_printable_ascii_and_short() {
        let nasty = "deterministic \u{1b}[31m red \u{e9} \u{0}";
        let out = shown(nasty);
        assert!(out.bytes().all(|b| (0x20..0x7f).contains(&b)), "{out:?}");
        assert!(!out.contains('\u{1b}'));
        assert!(shown(&"a".repeat(500)).len() <= SHOWN_BYTES);
    }

    /// A reader that gives its bytes and then an error.
    struct Failing<'a>(&'a [u8], bool);

    impl std::io::Read for Failing<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.0.is_empty() {
                self.1 = true;
                return Err(std::io::Error::other("disk"));
            }
            let n = self.0.len().min(buf.len());
            buf[..n].copy_from_slice(&self.0[..n]);
            self.0 = &self.0[n..];
            Ok(n)
        }
    }

    #[test]
    fn a_read_error_after_the_stop_line_is_not_a_held_stop() {
        let log = stop();
        let reader = std::io::BufReader::new(Failing(log.as_bytes(), false));
        assert_eq!(stop_held_in(reader, 3, 1000), None);
        let reader = std::io::BufReader::new(Failing(b"", false));
        assert_eq!(stop_held_in(reader, 3, 1000), None);
    }

    #[test]
    fn the_held_check_reads_a_reader_too() {
        let held = stop();
        assert_eq!(stop_held_in(held.as_bytes(), 3, 1000), Some(true));
        let moved = [stop(), det(2, "x")].concat();
        assert_eq!(stop_held_in(moved.as_bytes(), 3, 1000), Some(false));
        assert_eq!(stop_held_in(&b""[..], 3, 1000), None);
    }

    // The end of a real run whose program spun until the branch limit: the log of a restore (its first lines, the connect line
    // with the socket path replaced, and its last fourteen lines). Nothing else is added or changed.
    const LIMIT_END: &str = include_str!("../tests/fixtures/branch_limit_end.txt");
    const FIXTURE_SOCK: &str = "/run/example/ctl.sock";

    fn ends(text: &str) -> bool {
        log_end(text.as_bytes(), FIXTURE_SOCK) == LogEnd::BranchLimit
    }

    fn without_lines_containing(text: &str, needle: &str) -> String {
        text.lines()
            .filter(|l| !l.contains(needle))
            .map(|l| format!("{l}\n"))
            .collect()
    }

    #[test]
    fn the_real_end_at_the_branch_limit_is_recognised() {
        assert!(ends(LIMIT_END));
    }

    #[test]
    fn a_log_that_is_cut_short_anywhere_in_that_end_is_not_a_branch_limit() {
        // Cut in the middle of the last line, or with whole lines missing from the end.
        assert!(!ends(&LIMIT_END[..LIMIT_END.len() - 1]));
        assert!(!ends(&LIMIT_END[..LIMIT_END.len() - 10]));
        let mut kept = LIMIT_END.to_string();
        while let Some(cut) = kept[..kept.len() - 1].rfind('\n') {
            kept.truncate(cut + 1);
            if kept.contains("DET_FENCE") && kept.matches("STATE_HASH").count() == 3 {
                continue;
            }
            assert!(!ends(&kept), "{kept}");
        }
    }

    #[test]
    fn the_same_hash_lines_after_a_normal_end_or_a_halt_are_not_a_branch_limit() {
        let hashes = "STATE_HASH final_regs=0x1\n[det_counter=9] STATE_HASH final_mem=0x2\n[det_counter=9] STATE_HASH final_devices=0x3\n";
        for before in [
            "VMEXIT reason=VMCALL(26) rip=0x4003a7\n[det_counter=8] VMCALL_EXIT: code=0",
            "VMEXIT reason=HLT(1) rip=0x1",
            "VMEXIT reason=SUSPENDED(14) rip=0x1",
        ] {
            let head = LIMIT_END.lines().take(3).collect::<Vec<_>>().join("\n");
            let text = format!("{head}\n[det_counter=7] {before}\n[det_counter=9] {hashes}");
            assert!(!ends(&text), "{text}");
        }
    }

    #[test]
    fn a_killed_vm_is_not_a_branch_limit() {
        // The VM was destroyed while it ran: its log ends with a suspend, not with the fence and the state hashes.
        let text = without_lines_containing(LIMIT_END, "STATE_HASH")
            .replace("DET_FENCE(29)", "SUSPENDED(14)");
        assert!(!ends(&text));
        assert!(!ends(&without_lines_containing(LIMIT_END, "STATE_HASH")));
    }

    #[test]
    fn the_fence_must_have_been_armed_at_our_limit_and_the_connect_line_must_be_ours() {
        assert!(!ends(&without_lines_containing(LIMIT_END, "fence armed")));
        assert!(!ends(
            &LIMIT_END.replace("target=4000000000", "target=4000000001")
        ));
        assert_eq!(
            log_end(LIMIT_END.as_bytes(), "/other/ctl.sock"),
            LogEnd::Other
        );
    }

    #[test]
    fn the_fence_line_may_come_before_the_stop_after_it_or_straight_after_the_connect_line() {
        // All three orders are in logs of real trials.
        let mut lines: Vec<&str> = LIMIT_END.lines().collect();
        assert!(lines[0].contains("fence armed") && lines[2].contains("runtime connected"));
        let text = |l: &[&str]| l.join("\n") + "\n";
        lines.swap(0, 1);
        assert!(ends(&text(&lines)), "after the stop line");
        lines.swap(1, 2);
        assert!(ends(&text(&lines)), "straight after the connect line");
        let other = text(&lines).replace("target=4000000000", "target=4000000001");
        assert!(!ends(&other), "another limit");
        lines.swap(2, 3);
        assert!(!ends(&text(&lines)), "once the guest has run");
    }

    #[test]
    fn a_fence_armed_at_the_targets_own_limit_is_a_branch_limit_and_only_at_that_limit() {
        let at = |limit: u64, text: &str| log_end_at(text.as_bytes(), FIXTURE_SOCK, limit);
        let raised = LIMIT_END.replace("target=4000000000", "target=12000000000");
        assert_eq!(at(12_000_000_000, &raised), LogEnd::BranchLimit);
        assert_eq!(at(4_000_000_000, &raised), LogEnd::Other);
        assert_eq!(at(12_000_000_000, LIMIT_END), LogEnd::Other);
        assert_eq!(at(4_000_000_000, LIMIT_END), LogEnd::BranchLimit);
    }

    #[test]
    fn anything_after_the_hashes_or_between_them_is_not_a_branch_limit() {
        assert!(!ends(&format!(
            "{LIMIT_END}[det_counter=249929] VMEXIT reason=INOUT(0) rip=0x1\n"
        )));
        assert!(!ends(&format!("{LIMIT_END}stray text\n")));
        assert!(!ends(&LIMIT_END.replace(
            "[det_counter=249927]",
            "[det_counter=249927] VMEXIT reason=HLT(1) rip=0x1\n[det_counter=249927]"
        )));
        // The only thing allowed after the hashes is the note that no device state was captured.
        assert!(ends(&format!(
            "{LIMIT_END}[det_counter=249929] DEVICE_CAPTURE empty detail=none\n"
        )));
    }

    #[test]
    fn a_stop_logged_after_the_connect_line_is_not_a_branch_limit() {
        let text = LIMIT_END.replace(
            "[det_counter=249915]",
            "[det_counter=249914] director stop kind=2 stop_seq=9 branch_count=4000000000 probe_id=0\n[det_counter=249915]",
        );
        assert!(!ends(&text));
    }

    // The end of a real run whose program exited: the guest's exit call, then the three hashes (taken from real logs).
    const EXIT_END: &str = "[det_counter=1] fence armed at target=4000000000\n\
[det_counter=2] director runtime connected control=/run/example/ctl.sock\n\
[det_counter=24387] VMEXIT reason=VMCALL(26) rip=0x4003a7\n\
[det_counter=24388] VMCALL nr=0xff rbx=0 rcx=0x65 rdx=0xfffffff3\n\
[det_counter=24389] VMCALL_EXIT: code=1\n\
[det_counter=24390] STATE_HASH final_regs=0x10b8a092f329ec41\n\
[det_counter=24391] STATE_HASH final_mem=0xb39aab212f488a4\n\
[det_counter=24392] STATE_HASH final_devices=0x553e8fc8660d404c\n";

    fn end_of(text: &str) -> LogEnd {
        log_end(text.as_bytes(), FIXTURE_SOCK)
    }

    #[test]
    fn the_real_end_of_a_program_that_exited_carries_its_status() {
        assert_eq!(end_of(EXIT_END), LogEnd::Exit(1));
        assert_eq!(end_of(LIMIT_END), LogEnd::BranchLimit);
    }

    #[test]
    fn an_exit_end_that_is_cut_changed_or_followed_by_more_is_not_an_exit() {
        assert_eq!(end_of(&EXIT_END[..EXIT_END.len() - 1]), LogEnd::Other);
        assert_eq!(
            end_of(&without_lines_containing(EXIT_END, "VMCALL_EXIT")),
            LogEnd::Other
        );
        assert_eq!(
            end_of(&without_lines_containing(EXIT_END, "final_mem")),
            LogEnd::Other
        );
        assert_eq!(
            end_of(&EXIT_END.replace("VMCALL(26)", "HLT(1)")),
            LogEnd::Other
        );
        assert_eq!(end_of(&EXIT_END.replace("code=1", "code=x")), LogEnd::Other);
        assert_eq!(
            end_of(&format!("{EXIT_END}director event write failed\n")),
            LogEnd::Other
        );
        assert_eq!(
            end_of(&format!(
                "{EXIT_END}[det_counter=9] VMEXIT reason=INOUT(0) rip=0x1\n"
            )),
            LogEnd::Other
        );
    }

    #[test]
    fn the_fence_end_may_carry_the_one_line_bhyve_writes_when_it_cannot_tell_its_director() {
        let failed = "director event write failed\n";
        assert_eq!(end_of(&format!("{LIMIT_END}{failed}")), LogEnd::BranchLimit);
        let note = "[det_counter=249929] DEVICE_CAPTURE empty detail=none\n";
        assert_eq!(
            end_of(&format!("{LIMIT_END}{note}{failed}")),
            LogEnd::BranchLimit
        );
        // No other text, not twice, not before the note, and not after the exit end.
        assert_eq!(
            end_of(&format!("{LIMIT_END}{failed}{failed}")),
            LogEnd::Other
        );
        assert_eq!(
            end_of(&format!("{LIMIT_END}director event write failed: x\n")),
            LogEnd::Other
        );
        assert_eq!(end_of(&format!("{LIMIT_END}{failed}{note}")), LogEnd::Other);
        assert_eq!(
            end_of(&format!("{LIMIT_END}{failed}stray\n")),
            LogEnd::Other
        );
    }
}
