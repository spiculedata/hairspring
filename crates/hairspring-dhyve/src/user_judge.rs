//! What one collected trial of a user's program means. The program's output reaches the serial log only in frames (see
//! `frames`), so a line the program prints can never be taken for a line of the launcher's: the exit report, the cut
//! mark, the out-of-memory mark and the launch-failure line count only when they are not framed.
//!
//! The existing judge and `serial::parse` are not used for what they cannot be: `serial::parse` still finds the exit
//! report, which is the last line of the log when it is the launcher's.
use crate::error::{InfraError, InfraKind};
use crate::frames::{decode, is_frame, Decoded};
use crate::judge::{first_marker, infra_of, props_of_lines, unusable, Judged};
use crate::runlog::LogEnd;
use crate::serial::Serial;
use crate::session::Ended;
use crate::trial::TrialRun;
use hairspring_engine::verdict::{judge, TrialFacts, Verdict};

const CUT: &str = "HS_CUT";
const OOM: &str = "HS_OOM";
const LAUNCH_FAIL: &str = "HS_LAUNCH_FAIL ";
const MAX_STAGE_BYTES: usize = 24;
const MAX_ERRNO_DIGITS: usize = 5;

pub const BUDGET_USED: &str = "the program used its instruction budget";
pub const OUT_OF_MEMORY: &str = "the guest ran out of memory";
const EXIT_PREFIX: &[u8] = b"HS_EXIT ";
const JOB_PREFIX: &[u8] = b"HS_JOB ";
/// Ready mode only: the one line, just before the exit report, that says whether the launcher handed the seed to a process that
/// had the seed pipe open (`1`) or no process ever did (`0`). `1` is not proof that the seed was read.
const SEED_NOT_READ: &[u8] = b"HS_SEED_READ 0";
const SEED_READ: &[u8] = b"HS_SEED_READ 1";
pub(crate) const MANY_EXITS: &str = "the console held more than one exit report";
pub(crate) const STRAY_TEXT: &str = "the console held a line the guest does not write";
const CUT_TEXT: &str = "the program wrote more output than was kept";
pub(crate) const UNREADABLE_TEXT: &str = "the program's output could not be read back";

/// The launcher's own marks among the log's lines.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Marks {
    pub cut: bool,
    pub oom: bool,
    pub launch_failure: Option<String>,
}

/// The detail of a launch-failure line, whose stage and error number are the guest's and so are read strictly. Empty when
/// the line is not exactly `HS_LAUNCH_FAIL <stage> <errno>`.
pub(crate) fn launch_failure_detail(line: &str) -> String {
    match launch_failure_parts(line) {
        Some((stage, errno)) => format!("stage {stage}, error {errno}"),
        None => String::new(),
    }
}

/// The stage and the error number of a launch-failure line, read as strictly as [`launch_failure_detail`]. `None` when the line
/// is not exactly `HS_LAUNCH_FAIL <stage> <errno>`.
pub(crate) fn launch_failure_parts(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix(LAUNCH_FAIL)?;
    let mut parts = rest.split(' ');
    let stage = parts.next().filter(|s| {
        !s.is_empty()
            && s.len() <= MAX_STAGE_BYTES
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b == b'_' || b == b'-')
    })?;
    let errno = parts.next().filter(|e| {
        !e.is_empty() && e.len() <= MAX_ERRNO_DIGITS && e.bytes().all(|b| b.is_ascii_digit())
    })?;
    parts.next().is_none().then_some((stage, errno))
}

/// The first launch-failure line among the console's lines, as its stage and error number.
pub(crate) fn first_launch_failure(lines: &[Vec<u8>]) -> Option<(String, String)> {
    let line = lines
        .iter()
        .filter_map(|l| std::str::from_utf8(l).ok())
        .find(|l| l.starts_with(LAUNCH_FAIL))?;
    launch_failure_parts(line).map(|(s, e)| (s.to_string(), e.to_string()))
}

pub(crate) fn marks_of(lines: &[Vec<u8>]) -> Marks {
    let mut marks = Marks::default();
    for line in lines.iter().filter_map(|l| std::str::from_utf8(l).ok()) {
        if line == CUT {
            marks.cut = true;
        } else if line == OOM {
            marks.oom = true;
        } else if line.starts_with(LAUNCH_FAIL) && marks.launch_failure.is_none() {
            marks.launch_failure = Some(launch_failure_detail(line));
        }
    }
    marks
}

fn first_of(decoded: &Decoded) -> Option<String> {
    first_marker(&decoded.stdout).or_else(|| first_marker(&decoded.stderr))
}

fn judged(verdict: Verdict, serial: Option<&Serial>) -> Judged {
    Judged {
        verdict,
        exit_code: serial.and_then(|s| s.exit).and_then(|e| e.code),
        signal: serial.and_then(|s| s.exit).and_then(|e| e.signal),
        started: true,
    }
}

/// Judges `run`, a trial of a user's program. `timeout_secs` is the time the trial was allowed.
pub fn judge_user_trial(run: &TrialRun, timeout_secs: u64) -> Result<Judged, InfraError> {
    judge_user_trial_as(run, timeout_secs, false)
}

/// As [`judge_user_trial`], for a trial of a target in ready mode when `ready` is set: the launcher then ends the trial with
/// one `HS_SEED_READ 0|1` line before the exit report, which is accepted (see [`seed_read`]). Anywhere else that line is a
/// line the guest does not write.
pub fn judge_user_trial_as(
    run: &TrialRun,
    timeout_secs: u64,
    ready: bool,
) -> Result<Judged, InfraError> {
    let limit = run.log_end == LogEnd::BranchLimit;
    if let Some(e) = infra_of(run, limit) {
        return Err(e);
    }
    let serial = run
        .serial
        .as_ref()
        .ok_or_else(|| InfraError::bare(InfraKind::SerialMissing))?;
    judge_user_log_as(
        serial,
        run.ended == Ended::Cap,
        run.log_end,
        timeout_secs,
        ready,
    )
}

/// What the console log of one trial means. `ended_at_cap` is that the trial ended because its time ran out, and
/// `end` how the run log shows the VM ended.
///
/// The log is the program's to write to as well as the launcher's (a program can open the console through
/// `/proc/1/fd/1`), so a line the launcher writes is believed only when it is the only one of its kind: a trial that
/// ended at its cap is a timeout whatever exit report is in the log, more than one unframed exit report is no report, and
/// a line after the job line that nothing in the guest is meant to write keeps a clean exit from being a pass.
pub fn judge_user_log(
    serial: &Serial,
    ended_at_cap: bool,
    end: LogEnd,
    timeout_secs: u64,
) -> Result<Judged, InfraError> {
    judge_user_log_as(serial, ended_at_cap, end, timeout_secs, false)
}

/// As [`judge_user_log`], for a log of ready mode when `ready` is set (see [`judge_user_trial_as`]).
pub fn judge_user_log_as(
    serial: &Serial,
    ended_at_cap: bool,
    end: LogEnd,
    timeout_secs: u64,
    ready: bool,
) -> Result<Judged, InfraError> {
    let marks = marks_of(&serial.lines);
    if let Some(detail) = &marks.launch_failure {
        let text = InfraError::new(InfraKind::LaunchFailed, detail.clone()).to_string();
        let facts = TrialFacts {
            config_fault: Some(text),
            ..TrialFacts::default()
        };
        return Ok(Judged {
            started: false,
            ..judged(judge(&facts), Some(serial))
        });
    }
    if end == LogEnd::BranchLimit {
        // The VM ended at the fence. Whatever exit report is in the console log, the VM did not end by exiting, and the report is
        // not believed (a program can write one itself). What the program wrote before that still counts: a
        // finding in it wins, and a marker written straight to the console is not trusted and not hidden (it is an error).
        let decoded = decode(&serial.lines);
        let props = props_of_lines(&decoded.ordered);
        if let Some(marker) = first_of(&decoded).filter(|_| props.verdict().is_empty()) {
            let facts = TrialFacts {
                timeout_secs,
                marker_line: Some(marker),
                ..TrialFacts::default()
            };
            return Ok(judged(judge(&facts), None));
        }
        if !props.verdict().is_empty() {
            let facts = TrialFacts {
                timeout_secs,
                property_failures: props.verdict(),
                marker_line: first_of(&decoded),
                ..TrialFacts::default()
            };
            return Ok(judged(judge(&facts), None));
        }
        if first_marker(&serial.lines).is_none() {
            return Ok(judged(Verdict::Inconclusive(BUDGET_USED.into()), None));
        }
        return Err(InfraError::bare(InfraKind::NoExitStatus));
    }
    if marks.oom {
        return Ok(judged(Verdict::Inconclusive(OUT_OF_MEMORY.into()), None));
    }
    let timed_out = ended_at_cap;
    if serial.exit.is_none() && !timed_out {
        return Err(InfraError::bare(InfraKind::NoExitStatus));
    }
    if !timed_out && exit_reports(&serial.lines) > 1 {
        return Ok(judged(Verdict::Inconclusive(MANY_EXITS.into()), None));
    }
    let mut exit = serial.exit.filter(|_| !timed_out);
    let decoded = decode(&serial.lines);
    let props = props_of_lines(&decoded.ordered);
    // A pass needs an exit report and an end of the VM that agrees with it: the guest's exit call with the same status. An
    // exit report on any other end is not believed, and a finding in the output still counts.
    if exit.is_some_and(|e| !end_agrees(end, e.code, e.signal)) {
        if props.verdict().is_empty() && first_of(&decoded).is_none() {
            return Err(InfraError::bare(InfraKind::ExitReportMismatch));
        }
        exit = None;
    }
    let unusable_evidence = if marks.cut {
        Some(CUT_TEXT.to_string())
    } else if decoded.malformed > 0 {
        Some(UNREADABLE_TEXT.to_string())
    } else if has_stray_line(&serial.lines, ready) {
        Some(STRAY_TEXT.to_string())
    } else {
        unusable(serial, &props)
    };
    // Any sign of a finding, or of output that is incomplete, anywhere in what was read, wins over the missing-library reading.
    let sign_of_a_finding = unusable_evidence.is_some()
        || first_of(&decoded).is_some()
        || first_marker(&serial.lines).is_some()
        || !props.verdict().is_empty();
    if let Some(line) = exit
        .filter(|e| e.code == Some(MISSING_LIBRARY_EXIT) && e.signal.unwrap_or(0) == 0)
        .filter(|_| !sign_of_a_finding)
        .and_then(|_| loader_line(&decoded.ordered))
    {
        // All the program printed is a line of the loader's shape, and it exited 127. That is a fault of the root file system
        // as far as a trial can tell, but a program can print such a line itself, so only what was read is said.
        return Ok(judged(
            Verdict::Infra(format!(
                "the program appears to need a shared library that is not in the directory it was given; its only output was: {line}"
            )),
            Some(serial),
        ));
    }
    let facts = TrialFacts {
        timeout_secs,
        timed_out,
        exit_code: exit.and_then(|e| e.code),
        signal: exit.and_then(|e| e.signal),
        property_failures: if timed_out {
            Vec::new()
        } else {
            props.verdict()
        },
        marker_line: first_of(&decoded),
        unusable_evidence,
        ..TrialFacts::default()
    };
    Ok(judged(judge(&facts), exit.as_ref().and(Some(serial))))
}

/// Whether the end of the VM agrees with a reported exit: the log was not read, or it shows the guest's exit call with the status
/// the report gives (a signal is 128 plus its number, as the guest's exit call carries it).
pub(crate) fn end_agrees(end: LogEnd, code: Option<i32>, signal: Option<i32>) -> bool {
    match end {
        LogEnd::Unchecked => true,
        LogEnd::Exit(status) => {
            let reported = match signal.unwrap_or(0) {
                0 => code,
                s => Some(128 + s),
            };
            reported == Some(status)
        }
        LogEnd::BranchLimit | LogEnd::Other => false,
    }
}

/// The exit code the dynamic loader gives a program it could not start.
const MISSING_LIBRARY_EXIT: i32 = 127;
const LOADER_TEXT: &str = ": error while loading shared libraries: ";
const MAX_SHOWN_CHARS: usize = 200;
const MUSL_TEXT: &str = "Error loading shared library ";

/// The line shown to the person, when the program's whole output is one line of the loader's shape: glibc's
/// `NAME: error while loading shared libraries: LIB: ...`, or musl's `Error loading shared library LIB: ... (needed by ...)`.
/// The name in the line is not compared with the program's: musl ignores it and a child can print any. The caller asks only
/// when the program exited 127 and the log shows no sign of a finding.
fn loader_line(lines: &[Vec<u8>]) -> Option<String> {
    let mut text = lines.iter().filter(|l| !l.is_empty());
    let (only, rest) = (text.next()?, text.next());
    if rest.is_some() {
        return None;
    }
    let only = std::str::from_utf8(only).ok()?;
    let one_word = |t: &str| !t.is_empty() && !t.contains(char::is_whitespace);
    let shaped = if let Some((name, rest)) = only.split_once(LOADER_TEXT) {
        one_word(name) && rest.split(": ").next().is_some_and(one_word)
    } else if let Some(rest) = only.strip_prefix(MUSL_TEXT) {
        rest.split_once(": ")
            .is_some_and(|(library, tail)| one_word(library) && tail.contains("(needed by "))
    } else {
        false
    };
    shaped.then(|| shown(only))
}

/// A guest's line as it is put in a message: control characters replaced, and cut short.
pub(crate) fn shown(line: &str) -> String {
    shown_up_to(line, MAX_SHOWN_CHARS)
}

pub(crate) fn shown_up_to(line: &str, most: usize) -> String {
    let mut out: String = safe_chars(line).chars().take(most).collect();
    if line.chars().count() > most {
        out.push_str("...");
    }
    out
}

/// The line with every control or unsafe character shown as `?`, whole and not cut.
pub(crate) fn safe_chars(line: &str) -> String {
    line.chars()
        .map(|c| {
            if c.is_control() || hairspring_core::environment::is_unsafe_display_char(c) {
                '?'
            } else {
                c
            }
        })
        .collect()
}

/// How many unframed lines are exit reports.
fn exit_reports(lines: &[Vec<u8>]) -> usize {
    lines
        .iter()
        .filter(|l| !is_frame(l) && l.starts_with(EXIT_PREFIX))
        .count()
}

/// Where the launcher's seed line is, and what it says, when it is one a ready-mode trial may have: exactly one unframed line
/// `HS_SEED_READ 0` or `HS_SEED_READ 1` after the job line, and an unframed exit report after it. The program's own output is
/// framed, so it cannot be mistaken for the line. A program running as root can still write to the console itself: a second line,
/// or one with no exit report after it, is not accepted, but one written in place of the launcher's is, so the line is a hint.
fn seed_line(lines: &[Vec<u8>], ready: bool) -> Option<(usize, bool)> {
    if !ready {
        return None;
    }
    let start = lines.iter().position(|l| l.starts_with(JOB_PREFIX))?;
    let mut found = lines
        .iter()
        .enumerate()
        .skip(start + 1)
        .filter(|(_, l)| l.as_slice() == SEED_NOT_READ || l.as_slice() == SEED_READ);
    let (at, line) = found.next()?;
    let exit_after = lines[at + 1..]
        .iter()
        .any(|l| !is_frame(l) && l.starts_with(EXIT_PREFIX));
    (found.next().is_none() && exit_after).then(|| (at, line.as_slice() == SEED_READ))
}

/// Whether the seed was handed to a process that had the seed pipe open, as the launcher says at the end of a ready-mode trial:
/// `Some(true)` for `HS_SEED_READ 1` (opened, not necessarily read), `Some(false)` for `HS_SEED_READ 0` (no process opened it), `None` when there is no such line (or `ready` is not set, or the line is not where the
/// launcher puts it). A trial with no `1` says nothing about what a seed does; a missing line is to be treated as `0`. The line is a hint, not proof.
pub fn seed_read(serial: &Serial, ready: bool) -> Option<bool> {
    seed_line(&serial.lines, ready).map(|(_, read)| read)
}

/// Whether, after the first job line, there is an unframed line that is not one the launcher writes: the program's own
/// output is always framed, so such a line came from the kernel or from the program writing to the console itself.
pub(crate) fn has_stray_line(lines: &[Vec<u8>], ready: bool) -> bool {
    let Some(start) = lines.iter().position(|l| l.starts_with(JOB_PREFIX)) else {
        return false;
    };
    let seed_at = seed_line(lines, ready).map(|(at, _)| at);
    lines.iter().enumerate().skip(start + 1).any(|(at, l)| {
        !(l.is_empty()
            || is_frame(l)
            || l == CUT.as_bytes()
            || l == OOM.as_bytes()
            || l.starts_with(LAUNCH_FAIL.as_bytes())
            || l.starts_with(EXIT_PREFIX)
            || seed_at == Some(at))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_launchers_marks_are_found_only_when_they_are_whole_unframed_lines() {
        let lines: Vec<Vec<u8>> = ["boot", "HS_CUT", "O HS_OOM", "HS_OOM extra", "E HS_CUT"]
            .iter()
            .map(|s| s.as_bytes().to_vec())
            .collect();
        let marks = marks_of(&lines);
        assert!(marks.cut);
        assert!(!marks.oom, "a framed or longer line is not the mark");
        assert_eq!(marks.launch_failure, None);
    }

    #[test]
    fn a_launch_failure_line_is_read_strictly() {
        let text = |l: &str| launch_failure_detail(l);
        assert_eq!(text("HS_LAUNCH_FAIL exec 2"), "stage exec, error 2");
        assert_eq!(
            text("HS_LAUNCH_FAIL entropy-wait 0"),
            "stage entropy-wait, error 0"
        );
        for bad in [
            "HS_LAUNCH_FAIL",
            "HS_LAUNCH_FAIL exec",
            "HS_LAUNCH_FAIL Exec 2",
            "HS_LAUNCH_FAIL exec -2",
            "HS_LAUNCH_FAIL exec 2 3",
            "HS_LAUNCH_FAIL exec 123456",
            "HS_LAUNCH_FAIL \u{1b}[31m 2",
            "HS_LAUNCH_FAIL averyveryverylongstagename 2",
        ] {
            assert_eq!(text(bad), "", "{bad}");
        }
    }

    fn log(text: &str) -> Serial {
        crate::serial::parse(text.as_bytes(), false)
    }

    const BOOT: &str = "HS_RUNNER 1 rc=0\nHS_USER_GUEST 1\nHS_READY\nHS_JOB 1 rc=0\n";

    fn judged_log(body: &str, at_cap: bool) -> Verdict {
        let serial = log(&format!("{BOOT}{body}"));
        judge_user_log(&serial, at_cap, LogEnd::Unchecked, 5)
            .unwrap()
            .verdict
    }

    fn infra_text(body: &str) -> String {
        match judged_log(body, false) {
            Verdict::Infra(text) => text,
            other => panic!("{other:?} for {body}"),
        }
    }

    const GLIBC: &str = "/app/hello: error while loading shared libraries: libfoo.so.1: cannot open shared object file: No such file or directory";
    const MUSL: &str =
        "Error loading shared library libfoo.so.1: No such file or directory (needed by /app/hello)";

    #[test]
    fn a_loader_line_alone_with_exit_127_is_an_error_that_says_the_program_appears_to_need_a_library(
    ) {
        for line in [GLIBC, MUSL] {
            let text = infra_text(&format!("E {line}\nHS_EXIT 127 0\n"));
            assert!(
                text.contains("appears to need") && text.contains(line),
                "{text}"
            );
            assert!(!text.contains("could not start"), "{text}");
        }
    }

    #[test]
    fn the_name_the_loader_prints_is_not_compared_with_the_program_s() {
        // A script's child, or musl, which ignores argv0, can print any name: the line is shown and nothing is claimed of it.
        let text = infra_text(
            "E /bin/other: error while loading shared libraries: libfoo.so.1: gone\nHS_EXIT 127 0\n",
        );
        assert!(text.contains("/bin/other"), "{text}");
    }

    #[test]
    fn any_sign_of_a_finding_wins_over_the_missing_library_reading() {
        for body in [
            // Cut output is incomplete: it can never be a missing library.
            format!("E {GLIBC}\nHS_CUT\nHS_EXIT 127 0\n"),
            format!("E {MUSL}\nHS_CUT\nHS_EXIT 127 0\n"),
            // A property failure written straight to the console, before or after the job line, or among the output.
            format!("E {GLIBC}\nHAIRSPRING_VIOLATION: broken\nHS_EXIT 127 0\n"),
            format!("E {MUSL}\nHAIRSPRING_VIOLATION: broken\nHS_EXIT 127 0\n"),
            format!("HAIRSPRING_VIOLATION: broken\nE {GLIBC}\nHS_EXIT 127 0\n"),
            // The program's own earlier finding, framed.
            format!("E HAIRSPRING_VIOLATION: broken\nE {GLIBC}\nHS_EXIT 127 0\n"),
            // Output that could not be read back whole.
            format!("E {GLIBC}\nE garbled \u{1}\nHS_EXIT 127 0\n"),
        ] {
            let v = judged_log(&body, false);
            assert!(!matches!(v, Verdict::Infra(_)), "{v:?} for {body}");
        }
        // Before the job line there is the boot, which is not looked at: but a marker there is still a sign.
        let serial = log(&format!(
            "HAIRSPRING_VIOLATION: early\n{BOOT}E {GLIBC}\nHS_EXIT 127 0\n"
        ));
        let v = judge_user_log(&serial, false, LogEnd::Unchecked, 5)
            .unwrap()
            .verdict;
        assert!(!matches!(v, Verdict::Infra(_)), "{v:?}");
    }

    #[test]
    fn a_truncated_log_is_never_a_missing_library() {
        let serial =
            crate::serial::parse(format!("{BOOT}E {GLIBC}\nHS_EXIT 127 0\n").as_bytes(), true);
        let v = judge_user_log(&serial, false, LogEnd::Unchecked, 5)
            .unwrap()
            .verdict;
        assert!(!matches!(v, Verdict::Infra(_)), "{v:?}");
    }

    #[test]
    fn a_loader_line_shape_is_needed_and_other_exit_codes_are_the_programs_own() {
        let musl_without_needed =
            "E Error loading shared library libfoo.so.1: gone\nHS_EXIT 127 0\n";
        assert!(matches!(
            judged_log(musl_without_needed, false),
            Verdict::Violation(_)
        ));
        assert!(matches!(
            judged_log(&format!("E {MUSL}\nHS_EXIT 1 0\n"), false),
            Verdict::Violation(_)
        ));
        assert!(matches!(
            judged_log(
                "E some words: error while loading shared libraries: libfoo.so.1: gone\nHS_EXIT 127 0\n",
                false
            ),
            Verdict::Violation(_)
        ));
    }

    #[test]
    fn a_program_that_exits_127_for_its_own_reasons_stays_a_finding() {
        for body in [
            "HS_EXIT 127 0\n",
            "E not found\nHS_EXIT 127 0\n",
            "E /app/hello: error while loading shared libraries: libfoo.so.1: gone\nE and then more\nHS_EXIT 127 0\n",
        ] {
            assert!(matches!(judged_log(body, false), Verdict::Violation(_)), "{body}");
        }
    }

    #[test]
    fn the_line_shown_is_shortened_and_has_no_control_characters() {
        let long = format!(
            "/a: error while loading shared libraries: {}: x",
            "l".repeat(500)
        );
        let text = infra_text(&format!("E {long}\nHS_EXIT 127 0\n"));
        assert!(text.chars().count() < 400, "{}", text.len());
        assert!(!text.chars().any(char::is_control), "{text:?}");
    }

    #[test]
    fn a_child_that_prints_the_loader_line_while_the_program_exits_otherwise_is_not_a_missing_library(
    ) {
        let line = "E /app/child: error while loading shared libraries: libfoo.so.1: gone\n";
        assert!(matches!(
            judged_log(&format!("{line}HS_EXIT 1 0\n"), false),
            Verdict::Violation(_)
        ));
        assert_eq!(
            judged_log(&format!("{line}HS_EXIT 0 0\n"), false),
            Verdict::Pass
        );
    }

    #[test]
    fn an_ordinary_log_passes_and_a_nonzero_exit_is_a_finding() {
        assert_eq!(judged_log("O hi\nHS_EXIT 0 0\n", false), Verdict::Pass);
        assert!(matches!(
            judged_log("HS_EXIT 3 0\n", false),
            Verdict::Violation(_)
        ));
    }

    #[test]
    fn an_exit_line_written_straight_to_the_console_and_then_a_hang_is_not_a_pass() {
        // The program opened the console through /proc/1/fd/1 and wrote the line itself, then never ended.
        for v in [
            judged_log("HS_EXIT 0 0\n", true),
            judged_log("O some\nHS_EXIT 0 0\n", true),
        ] {
            assert!(matches!(v, Verdict::Hang(_)), "{v:?}");
        }
    }

    #[test]
    fn exactly_one_unframed_exit_report_is_required() {
        for body in [
            "HS_EXIT 0 0\nHS_EXIT 0 0\n",
            "HS_EXIT 0 0\nO x\nHS_EXIT 3 0\n",
            "HS_EXIT 7 0\nHS_EXIT 0 0\n",
        ] {
            let v = judged_log(body, false);
            assert!(matches!(v, Verdict::Inconclusive(_)), "{body}: {v:?}");
        }
        // A forged line inside a frame is only text.
        assert_eq!(
            judged_log("O HS_EXIT 3 0\nHS_EXIT 0 0\n", false),
            Verdict::Pass
        );
    }

    #[test]
    fn a_line_the_launcher_does_not_write_after_the_job_line_makes_a_clean_exit_inconclusive() {
        for stray in [
            "kernel: something",
            "OK done",
            "[    1.0] BUG: bad",
            "HS_READY",
            "HS_JOB 2 rc=0",
        ] {
            let v = judged_log(&format!("{stray}\nHS_EXIT 0 0\n"), false);
            assert!(matches!(v, Verdict::Inconclusive(_)), "{stray}: {v:?}");
        }
        // A finding is still a finding.
        assert!(matches!(
            judged_log("kernel: something\nHS_EXIT 3 0\n", false),
            Verdict::Violation(_)
        ));
    }

    #[test]
    fn what_the_guest_and_the_launcher_write_after_the_job_line_is_not_a_stray() {
        let body = "O a\nE b\nO+ c\nO d\n\nHS_CUT\nHS_EXIT 0 0\n";
        assert_eq!(
            judged_log(body, false),
            Verdict::Inconclusive("the program wrote more output than was kept".into())
        );
        assert_eq!(
            judged_log("O a\nO+ \nO \nHS_EXIT 0 0\n", false),
            Verdict::Pass
        );
    }

    #[test]
    fn lines_before_the_job_line_are_the_boot_and_are_not_looked_at() {
        let serial =
            log("[ 0.1] kernel noise\nHS_USER_GUEST 1\nHS_READY\nHS_JOB 1 rc=0\nHS_EXIT 0 0\n");
        assert_eq!(
            judge_user_log(&serial, false, LogEnd::Unchecked, 5)
                .unwrap()
                .verdict,
            Verdict::Pass
        );
    }

    fn judged_ready(body: &str) -> Verdict {
        let serial = log(&format!("{BOOT}{body}"));
        judge_user_log_as(&serial, false, LogEnd::Unchecked, 5, true)
            .unwrap()
            .verdict
    }

    fn seed_of(body: &str, ready: bool) -> Option<bool> {
        seed_read(&log(&format!("{BOOT}{body}")), ready)
    }

    #[test]
    fn a_ready_mode_trial_may_end_with_the_seed_line_before_the_exit_report() {
        for line in ["HS_SEED_READ 0", "HS_SEED_READ 1"] {
            assert_eq!(
                judged_ready(&format!("O a\n{line}\nHS_EXIT 0 0\n")),
                Verdict::Pass,
                "{line}"
            );
        }
        assert_eq!(
            seed_of("O a\nHS_SEED_READ 1\nHS_EXIT 0 0\n", true),
            Some(true)
        );
        assert_eq!(
            seed_of("O a\nHS_SEED_READ 0\nHS_EXIT 0 0\n", true),
            Some(false)
        );
        // After the cut and out-of-memory marks, where the launcher puts it.
        assert_eq!(
            seed_of("O a\nHS_CUT\nHS_SEED_READ 1\nHS_EXIT 0 0\n", true),
            Some(true)
        );
        // No line (an older image): nothing is said, and the trial is judged as it was.
        assert_eq!(seed_of("O a\nHS_EXIT 0 0\n", true), None);
        assert_eq!(judged_ready("O a\nHS_EXIT 0 0\n"), Verdict::Pass);
    }

    #[test]
    fn outside_ready_mode_the_seed_line_is_a_line_the_guest_does_not_write() {
        for line in ["HS_SEED_READ 0", "HS_SEED_READ 1"] {
            let body = format!("{line}\nHS_EXIT 0 0\n");
            assert!(
                matches!(judged_log(&body, false), Verdict::Inconclusive(_)),
                "{line}"
            );
            assert_eq!(seed_of(&body, false), None);
        }
    }

    #[test]
    fn the_seed_line_is_refused_twice_with_another_value_or_after_the_exit_report() {
        for body in [
            "HS_SEED_READ 1\nHS_SEED_READ 1\nHS_EXIT 0 0\n",
            "HS_SEED_READ 0\nHS_SEED_READ 1\nHS_EXIT 0 0\n",
            "HS_SEED_READ 2\nHS_EXIT 0 0\n",
            "HS_SEED_READ\nHS_EXIT 0 0\n",
            "HS_SEED_READ 1 \nHS_EXIT 0 0\n",
            "HS_SEED_READ  1\nHS_EXIT 0 0\n",
            "HS_SEED_READ true\nHS_EXIT 0 0\n",
            "HS_EXIT 0 0\nHS_SEED_READ 1\n",
            "HS_SEED_READ 1\n",
        ] {
            let serial = log(&format!("{BOOT}{body}"));
            assert!(has_stray_line(&serial.lines, true), "{body}");
            assert_eq!(seed_read(&serial, true), None, "{body}");
        }
    }

    #[test]
    fn a_program_cannot_make_the_seed_line_by_printing_it() {
        // Its output is framed: the line inside a frame is only text, in either mode.
        for ready in [false, true] {
            let serial = log(&format!(
                "{BOOT}O HS_SEED_READ 1\nE HS_SEED_READ 0\nHS_EXIT 0 0\n"
            ));
            assert!(!has_stray_line(&serial.lines, ready));
            assert_eq!(seed_read(&serial, ready), None);
        }
        // One it writes to the console itself, beside the launcher's, makes two, and the trial is not trusted (one that replaces the
        // launcher's is not caught: the line is a hint).
        let body = "HS_SEED_READ 1\nHS_SEED_READ 0\nHS_EXIT 0 0\n";
        assert!(matches!(judged_ready(body), Verdict::Inconclusive(_)));
        // And one written when the launcher wrote none (a program killed at the cap) has no exit report after it.
        assert_eq!(seed_of("HS_SEED_READ 1\n", true), None);
    }

    #[test]
    fn every_stage_the_launcher_can_print_is_read_whole() {
        // The names are those in the launcher's sources: a stage that does not fit loses its name and its number.
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../guest/dhyve/src");
        let mut stages = std::collections::BTreeSet::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("c") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for line in text.lines() {
                stages.extend(stage_names_of(line));
            }
        }
        for known in [
            "oom-before-ready",
            "ended-before-ready",
            "ended-at-ready",
            "seed-before-ready",
            "ready-twice",
            "ready-word",
            "autogroup",
            "exec",
        ] {
            assert!(stages.contains(known), "{known} not found in {stages:?}");
        }
        for stage in &stages {
            let line = format!("HS_LAUNCH_FAIL {stage} 125");
            assert_eq!(
                launch_failure_detail(&line),
                format!("stage {stage}, error 125"),
                "{stage} ({} bytes)",
                stage.len()
            );
        }
    }

    /// The stage names on one line of a launcher source: the first string of a call that prints a failure, a `stage = "..."`
    /// assignment, and the strings of the child-failure table.
    fn stage_names_of(line: &str) -> Vec<String> {
        let mut names = Vec::new();
        for call in [
            "report_fail(\"",
            "ready_fail(\"",
            "end_run(\"",
            "stage = \"",
        ] {
            let mut rest = line;
            while let Some(at) = rest.find(call) {
                rest = &rest[at + call.len()..];
                if let Some(end) = rest.find('"') {
                    names.push(rest[..end].to_string());
                }
            }
        }
        if line.contains("CHILD_STAGE[] =") {
            names.extend(
                line.split('"')
                    .skip(1)
                    .step_by(2)
                    .filter(|n| *n != "?")
                    .map(str::to_string),
            );
        }
        names
    }
}
