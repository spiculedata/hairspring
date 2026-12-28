//! What one collected trial of a user's program means. The program's output reaches the serial log only in frames (see
//! `frames`), so a line the program prints can never be taken for a line of the launcher's: the exit report, the cut
//! mark, the out-of-memory mark and the launch-failure line count only when they are not framed.
//!
//! The existing judge and `serial::parse` are not used for what they cannot be: `serial::parse` still finds the exit
//! report, which is the last line of the log when it is the launcher's.
use crate::error::{InfraError, InfraKind};
use crate::frames::{decode, is_frame, Decoded};
use crate::judge::{first_marker, infra_of, props_of_lines, unusable, Judged};
use crate::serial::Serial;
use crate::session::Ended;
use crate::trial::TrialRun;
use hairspring_engine::verdict::{judge, TrialFacts, Verdict};

/// The kind of control stop the VM logs when the guest has used its branch count.
pub const BRANCH_LIMIT_STOP_KIND: u64 = 2;
const CUT: &str = "HS_CUT";
const OOM: &str = "HS_OOM";
const LAUNCH_FAIL: &str = "HS_LAUNCH_FAIL ";
const MAX_STAGE_BYTES: usize = 16;
const MAX_ERRNO_DIGITS: usize = 5;

pub const BUDGET_USED: &str = "the program used its instruction budget";
pub const OUT_OF_MEMORY: &str = "the guest ran out of memory";
const EXIT_PREFIX: &[u8] = b"HS_EXIT ";
const JOB_PREFIX: &[u8] = b"HS_JOB ";
const MANY_EXITS: &str = "the console held more than one exit report";
const STRAY_TEXT: &str = "the console held a line the guest does not write";
const CUT_TEXT: &str = "the program wrote more output than was kept";
const UNREADABLE_TEXT: &str = "the program's output could not be read back";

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
    let rest = line.strip_prefix(LAUNCH_FAIL).unwrap_or("");
    let mut parts = rest.split(' ');
    let stage = parts.next().filter(|s| {
        !s.is_empty()
            && s.len() <= MAX_STAGE_BYTES
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b == b'_' || b == b'-')
    });
    let errno = parts.next().filter(|e| {
        !e.is_empty() && e.len() <= MAX_ERRNO_DIGITS && e.bytes().all(|b| b.is_ascii_digit())
    });
    match (stage, errno, parts.next()) {
        (Some(stage), Some(errno), None) => format!("stage {stage}, error {errno}"),
        _ => String::new(),
    }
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
    }
}

fn is_branch_limit(run: &TrialRun) -> bool {
    run.stop_after_resume
        .is_some_and(|s| s.kind == BRANCH_LIMIT_STOP_KIND)
}

/// Judges `run`, a trial of a user's program. `timeout_secs` is the time the trial was allowed.
pub fn judge_user_trial(run: &TrialRun, timeout_secs: u64) -> Result<Judged, InfraError> {
    let limit = is_branch_limit(run);
    if let Some(e) = infra_of(run, limit) {
        return Err(e);
    }
    let serial = run
        .serial
        .as_ref()
        .ok_or_else(|| InfraError::bare(InfraKind::SerialMissing))?;
    judge_user_log(serial, run.ended == Ended::Cap, limit, timeout_secs)
}

/// What the console log of one trial means. `ended_at_cap` is that the trial ended because its time ran out, and
/// `branch_limit` that the VM stopped because the program used its branch count.
///
/// The log is the program's to write to as well as the launcher's (a program can open the console through
/// `/proc/1/fd/1`), so a line the launcher writes is believed only when it is the only one of its kind: a trial that
/// ended at its cap is a timeout whatever exit report is in the log, more than one unframed exit report is no report, and
/// a line after the job line that nothing in the guest is meant to write keeps a clean exit from being a pass.
pub fn judge_user_log(
    serial: &Serial,
    ended_at_cap: bool,
    branch_limit: bool,
    timeout_secs: u64,
) -> Result<Judged, InfraError> {
    let marks = marks_of(&serial.lines);
    if let Some(detail) = &marks.launch_failure {
        let text = InfraError::new(InfraKind::LaunchFailed, detail.clone()).to_string();
        let facts = TrialFacts {
            config_fault: Some(text),
            ..TrialFacts::default()
        };
        return Ok(judged(judge(&facts), Some(serial)));
    }
    if branch_limit {
        return Ok(judged(Verdict::Inconclusive(BUDGET_USED.into()), None));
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
    let exit = serial.exit.filter(|_| !timed_out);
    let decoded = decode(&serial.lines);
    let props = props_of_lines(&decoded.ordered);
    let unusable_evidence = if marks.cut {
        Some(CUT_TEXT.to_string())
    } else if decoded.malformed > 0 {
        Some(UNREADABLE_TEXT.to_string())
    } else if has_stray_line(&serial.lines) {
        Some(STRAY_TEXT.to_string())
    } else {
        unusable(serial, &props)
    };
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

/// How many unframed lines are exit reports.
fn exit_reports(lines: &[Vec<u8>]) -> usize {
    lines
        .iter()
        .filter(|l| !is_frame(l) && l.starts_with(EXIT_PREFIX))
        .count()
}

/// Whether, after the first job line, there is an unframed line that is not one the launcher writes: the program's own
/// output is always framed, so such a line came from the kernel or from the program writing to the console itself.
fn has_stray_line(lines: &[Vec<u8>]) -> bool {
    let Some(start) = lines.iter().position(|l| l.starts_with(JOB_PREFIX)) else {
        return false;
    };
    lines[start + 1..].iter().any(|l| {
        !(l.is_empty()
            || is_frame(l)
            || l == CUT.as_bytes()
            || l == OOM.as_bytes()
            || l.starts_with(LAUNCH_FAIL.as_bytes())
            || l.starts_with(EXIT_PREFIX))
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
        judge_user_log(&serial, at_cap, false, 5).unwrap().verdict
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
            judge_user_log(&serial, false, false, 5).unwrap().verdict,
            Verdict::Pass
        );
    }
}
