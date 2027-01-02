//! The text `hairspring confirm` prints for one confirmation: a line per check with its command and notes, the finding,
//! and what the environment says about it.
use hairspring_engine::confirm::FindingStatus;
use std::collections::BTreeMap;
use std::io::{self, Write};

/// One check as it is printed.
pub(super) struct CheckLine {
    pub kind: String,
    pub status: String,
    pub passed: u32,
    pub failed: u32,
    pub inconclusive: u32,
    pub command: String,
    pub detail: BTreeMap<String, String>,
}

const ENVIRONMENT_DIFFERS: &str = "environment differs";

/// The exit code of a confirmation, from what its own checks show and nothing before them: 1 when the failure repeats, 0
/// when it did not on the environment it was recorded in, 3 when that says nothing about whether the bug is fixed, or when a
/// check gave no answer or did not run (`None`).
pub(super) fn exit_code(answer: Option<FindingStatus>) -> i32 {
    match answer {
        Some(FindingStatus::Confirmed | FindingStatus::Verified) => crate::EXIT_VIOLATION,
        Some(FindingStatus::NotReproducible) => crate::EXIT_OK,
        _ => crate::EXIT_INCONCLUSIVE,
    }
}

/// Said when `finding` alone would make a reader expect another exit code than the 3 of a check without an answer.
pub(super) fn write_no_answer(
    out: &mut dyn Write,
    answer: Option<FindingStatus>,
    finding: &str,
) -> io::Result<()> {
    let alone = FindingStatus::parse(finding);
    if answer.is_none() && exit_code(alone) != crate::EXIT_INCONCLUSIVE {
        writeln!(
            out,
            "a check of this confirmation gave no answer or did not run, so it exits {}",
            crate::EXIT_INCONCLUSIVE
        )?;
    }
    Ok(())
}

fn explanation(finding: &str) -> &'static str {
    match finding {
        "verified" => "the failure repeats on reruns and on a replay, and the strict verify agrees",
        "confirmed" => "the failure repeats on reruns and on a replay of its bundle",
        "rerun_repeated" => "reruns repeat the failure, but no replay of the bundle has yet",
        "not_reproducible" => {
            "a rerun or the replay did not repeat the failure on the environment it was recorded in"
        }
        "control_failed" => "control failed: the fixed build still fails at this seed",
        _ => "no check has repeated the failure",
    }
}

/// How the runs of a check ended. Those for the needed faults have no good or bad end: one that did not fail is an answer as well.
fn counts_text(line: &CheckLine) -> String {
    if line.kind == NEEDED_FAULTS {
        return answers_text(line.passed, line.inconclusive);
    }
    format!(
        "{} passed, {} failed, {} inconclusive",
        line.passed, line.failed, line.inconclusive
    )
}

pub(super) const NEEDED_FAULTS: &str = hairspring_engine::confirm::CheckKind::NeededFaults.as_str();

pub(super) fn answers_text(answered: u32, unanswered: u32) -> String {
    format!("{answered} gave an answer, {unanswered} gave none")
}

/// A line per check with its command and notes, and what to make of it when the environment differs.
pub(super) fn write_checks(out: &mut dyn Write, lines: &[CheckLine]) -> io::Result<()> {
    for line in lines {
        writeln!(
            out,
            "  {:<16} {:<13} {}",
            line.kind,
            line.status,
            counts_text(line)
        )?;
        if !line.command.is_empty() {
            writeln!(out, "    command: {}", line.command)?;
        }
        for (key, value) in &line.detail {
            writeln!(out, "    {key}: {value}")?;
        }
    }
    let differs = lines.iter().any(|l| {
        l.detail
            .get("inconclusive")
            .is_some_and(|v| v.contains(ENVIRONMENT_DIFFERS))
    });
    if differs {
        writeln!(
            out,
            "inconclusive: environment differs from the recording; this does not show the bug is fixed"
        )?;
    }
    if lines.iter().any(|l| l.detail.contains_key("other_failure")) {
        writeln!(
            out,
            "another failure: the seed still fails, but not as recorded; this does not show the bug is fixed"
        )?;
    }
    Ok(())
}

pub(super) fn write_confirmation(
    out: &mut dyn Write,
    lines: &[CheckLine],
    finding: &str,
    pinned: bool,
) -> io::Result<()> {
    write_checks(out, lines)?;
    let pin = match finding {
        "confirmed" | "verified" if pinned => " (environment pinned)",
        "confirmed" | "verified" => " (environment not pinned)",
        _ => "",
    };
    writeln!(out, "finding: {finding}{pin}: {}", explanation(finding))
}
