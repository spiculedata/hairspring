//! What one collected trial means. Anything wrong with the host or the tooling is an infrastructure error and never a
//! finding about the program. What is left is declared as facts for the engine's verdict ladder, which decides.
use crate::director::{ControlError, ResumeResult};
use crate::error::{InfraError, InfraKind};
use crate::runlog::LogEnd;
use crate::serial::Serial;
use crate::session::Ended;
use crate::trial::TrialRun;
use crate::user_judge::marks_of;
use hairspring_core::point::encoding::sha256_hex;
use hairspring_engine::verdict::{is_marker_line, judge, TrialFacts, Verdict};
use hairspring_props::limits::EVENT_PREFIX;
use hairspring_props::{TrialEvents, TrialProps};

/// A judged trial.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judged {
    pub verdict: Verdict,
    pub exit_code: Option<i32>,
    pub signal: Option<i32>,
    /// False when the guest said that the program could not be started. Such a trial shows nothing about the program, and does
    /// not show that the checkpoint works.
    pub started: bool,
}

fn marker_line(serial: &Serial) -> Option<String> {
    first_marker(&serial.lines)
}

/// The first line of `lines` that starts with a violation marker.
pub(crate) fn first_marker(lines: &[Vec<u8>]) -> Option<String> {
    lines
        .iter()
        .filter_map(|l| std::str::from_utf8(l).ok())
        .find(|l| is_marker_line(l))
        .map(str::to_string)
}

fn props_of(serial: &Serial) -> TrialProps {
    props_of_lines(&serial.lines)
}

/// The properties the event lines among `lines` report.
pub(crate) fn props_of_lines(lines: &[Vec<u8>]) -> TrialProps {
    TrialEvents::from_lines(lines.iter().map(Vec::as_slice)).fold()
}

pub(crate) fn unusable(serial: &Serial, props: &TrialProps) -> Option<String> {
    if serial.truncated {
        return Some("the serial log was longer than the size read".to_string());
    }
    if props.is_degraded() {
        return Some("guest events were lost or contradictory".to_string());
    }
    let missing = props.report_missing();
    (!missing.is_empty()).then(|| {
        format!(
            "process {} sent no end report (cut off, or it ended before reporting)",
            missing.join(", ")
        )
    })
}

/// The infrastructure failure the control channel and the VM's end show, if any. A user program may use up the branch
/// limit, which ends the VM: that is not a fault of the host, and `limit` says the log showed that end whole.
pub(crate) fn infra_of(run: &TrialRun, limit: bool) -> Option<InfraError> {
    // Said first: whatever else went wrong, this is why nothing of the trial may be used.
    if let Some(e) = &run.wrong_stop {
        return Some(e.clone());
    }
    let c = &run.control;
    if !c.connected {
        return Some(InfraError::bare(InfraKind::NoConnect));
    }
    if c.ready == 0 {
        return Some(InfraError::bare(InfraKind::NoReady));
    }
    if c.stopped > 0 && !limit {
        return Some(InfraError::bare(InfraKind::StoppedAgain));
    }
    if let Some(ControlError::Lost(why)) = &c.error {
        return Some(InfraError::new(InfraKind::ControlLost, why.clone()));
    }
    if let Some(ControlError::Wire(e)) = &c.error {
        return Some(InfraError::new(InfraKind::ControlLost, e.to_string()));
    }
    match &c.resume {
        ResumeResult::Seen => {}
        ResumeResult::Unseen(_) if limit => {}
        ResumeResult::Unseen(why) => {
            return Some(InfraError::new(InfraKind::ResumeNotTaken, why.clone()))
        }
        ResumeResult::NotSent => return Some(InfraError::bare(InfraKind::ResumeNotTaken)),
    }
    if matches!(run.ended, Ended::Breach(_)) {
        return Some(InfraError::bare(InfraKind::LogBound));
    }
    // The VM ended without the guest's exit report and its log shows a control stop after the connect line: it stopped
    // again after it was resumed. Which stop it was is recorded and not guessed.
    if let Some(stop) = run.stop_after_resume.filter(|_| !limit) {
        return Some(InfraError::new(
            InfraKind::StoppedAgain,
            format!("stop kind {}", stop.kind),
        ));
    }
    let serial = match &run.serial {
        Some(s) if !s.lines.is_empty() => s,
        _ => return Some(InfraError::bare(InfraKind::SerialMissing)),
    };
    // The guest's init powers the machine off when the program could not be started. That is an error too, and says more.
    if marks_of(&serial.lines).launch_failure.is_some() {
        return None;
    }
    abnormal_end(run, serial)
}

/// The error of a VM that ended by itself and in no normal way (see [`LogEnd`]). What its guest wrote before that is no evidence
/// about the program, a finding no more than a pass.
fn abnormal_end(run: &TrialRun, serial: &Serial) -> Option<InfraError> {
    if !matches!(run.ended, Ended::Exited(_)) || run.log_end != LogEnd::Other {
        return None;
    }
    Some(InfraError::bare(match serial.exit {
        Some(_) => InfraKind::ExitReportMismatch,
        None => InfraKind::NoExitStatus,
    }))
}

/// Judges `run`. `timeout_secs` is the time the trial was allowed, for the text of a hang.
pub fn judge_trial(
    run: &TrialRun,
    timeout_secs: u64,
    hang_is_violation: bool,
) -> Result<Judged, InfraError> {
    if let Some(e) = infra_of(run, false) {
        return Err(e);
    }
    let serial = run
        .serial
        .as_ref()
        .ok_or_else(|| InfraError::bare(InfraKind::SerialMissing))?;
    if let Some(e) = abnormal_end(run, serial) {
        return Err(e);
    }
    let timed_out = serial.exit.is_none() && run.ended == Ended::Cap;
    if serial.exit.is_none() && !timed_out {
        return Err(InfraError::bare(InfraKind::NoExitStatus));
    }
    let props = props_of(serial);
    let facts = TrialFacts {
        timeout_secs,
        timed_out,
        exit_code: serial.exit.and_then(|e| e.code),
        signal: serial.exit.and_then(|e| e.signal),
        property_failures: if timed_out {
            Vec::new()
        } else {
            props.verdict()
        },
        marker_line: marker_line(serial),
        unusable_evidence: unusable(serial, &props),
        ..TrialFacts::default()
    };
    Ok(Judged {
        verdict: judge(&facts).with_hang_policy(hang_is_violation),
        exit_code: facts.exit_code,
        signal: facts.signal,
        started: true,
    })
}

/// What a trial showed, as counts and digests, for a session summary. The digests say whether two trials' serial output
/// and event lines were equal; they say nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observed {
    pub resume_seen: bool,
    pub exit_reported: bool,
    pub serial_digest: Option<String>,
    pub events_digest: Option<String>,
}

/// Whether a serial line is one the digests leave out: the guest's own print of the seed it read, and its long-line check.
fn left_out_of_digests(line: &[u8]) -> bool {
    line.starts_with(b"HS_SEED ") || line.starts_with(b"HS_LONG")
}

/// SHA-256 of the lines `keep` takes, each followed by a line feed, leaving out `HS_SEED` and `HS_LONG` lines.
pub fn digest_lines(lines: &[Vec<u8>], keep: &dyn Fn(&[u8]) -> bool) -> String {
    let kept: Vec<u8> = lines
        .iter()
        .filter(|l| !left_out_of_digests(l) && keep(l))
        .flat_map(|l| l.iter().copied().chain(std::iter::once(b'\n')))
        .collect();
    sha256_hex(&kept)
}

/// The value after the first `HS_SEED ` line of a serial log, if it is one whole number.
pub fn printed_seed(serial: &Serial) -> Option<u64> {
    serial
        .lines
        .iter()
        .find_map(|l| l.strip_prefix(b"HS_SEED "))
        .and_then(|v| std::str::from_utf8(v).ok())
        .filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|v| v.parse().ok())
}

pub fn observe(run: &TrialRun) -> Observed {
    let digest =
        |keep: &dyn Fn(&[u8]) -> bool| run.serial.as_ref().map(|s| digest_lines(&s.lines, keep));
    Observed {
        resume_seen: run.control.resume == ResumeResult::Seen,
        exit_reported: run.serial.as_ref().is_some_and(|s| s.exit.is_some()),
        serial_digest: digest(&|_| true),
        events_digest: run
            .serial
            .as_ref()
            .is_some_and(|s| {
                s.lines
                    .iter()
                    .any(|l| l.starts_with(EVENT_PREFIX.as_bytes()))
            })
            .then(|| digest(&|l| l.starts_with(EVENT_PREFIX.as_bytes())))
            .flatten(),
    }
}
