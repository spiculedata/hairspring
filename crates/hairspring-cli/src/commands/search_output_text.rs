//! The text form of `hairspring search-output`. Guest text arrives from the service with its control characters spelled
//! out, so printing it does nothing to a terminal.
use super::search_output::{Found, Only, Split};
use crate::ctx::CmdResult;
use hairspring_service::{OutputContextLine, OutputHit, OutputRun, OutputTrial};
use std::io::Write;

/// Shows that a line goes on.
const CUT: &str = "...";

fn mark(cut: bool) -> &'static str {
    if cut {
        CUT
    } else {
        ""
    }
}

fn write_context(lines: &[OutputContextLine], out: &mut dyn Write) -> CmdResult<()> {
    for l in lines {
        writeln!(out, "    {:>6}  {}{}", l.line, l.text, mark(l.cut))?;
    }
    Ok(())
}

/// Which service a stream is from, when it is not the program under test or the test service.
fn from_service(name: Option<&str>) -> String {
    name.map_or(String::new(), |n| format!("service {n}  "))
}

fn write_hit(h: &OutputHit, out: &mut dyn Write) -> CmdResult<()> {
    let g = &h.guest;
    writeln!(
        out,
        "{}  seed {}  trial {}  {}{} line {}",
        h.group,
        h.seed,
        h.seq,
        from_service(g.service.as_deref()),
        h.stream,
        h.line
    )?;
    write_context(&g.context_before, out)?;
    writeln!(
        out,
        "  > {:>6}  {}{}{}{}{}",
        h.line,
        mark(g.before_cut),
        g.before,
        g.matched,
        g.after,
        mark(g.after_cut)
    )?;
    write_context(&g.context_after, out)
}

fn write_trial(t: &OutputTrial, out: &mut dyn Write) -> CmdResult<()> {
    let said = match (t.text, &t.first) {
        ("present", Some(first)) => {
            let lines = if t.lines == 1 { "line" } else { "lines" };
            let service = first.guest.as_ref().map(|g| g.service.as_str());
            format!(
                "has it: {} {lines}, first at {}{} line {}",
                t.lines,
                from_service(service),
                first.stream,
                first.line
            )
        }
        ("absent", _) => "does not have it".to_owned(),
        _ => format!("cannot tell: {}", reason(t.why)),
    };
    writeln!(
        out,
        "{:<6}  seed {}  trial {}  {said}",
        t.group, t.seed, t.seq
    )?;
    Ok(())
}

fn reason(why: Option<&str>) -> &'static str {
    match why {
        Some("not_kept") => "no output was kept",
        Some("over_allowance") => "its output was dropped, the run had used its allowance",
        Some("stream_missing") => "only one of its streams was kept",
        Some("cut") => "part of its output was cut",
        Some("lost") => "part of its output was lost before it was recorded",
        _ => "its stored output cannot be read",
    }
}

fn write_split(name: &str, s: Split, out: &mut dyn Write) -> CmdResult<()> {
    writeln!(
        out,
        "  {name:<7} {:>8} {:>14} {:>12}",
        s.present, s.absent, s.unknown
    )?;
    Ok(())
}

/// Why the run's stored trials may not be all it ran.
fn missing_trials(why: &str, run: &OutputRun) -> String {
    match why {
        "not_finished" => "the run has not finished, so more trials can follow".to_owned(),
        "ended_in_error" => {
            "the run ended in an error: trials that were not reported cannot be searched".to_owned()
        }
        "cancelled" => {
            "the run was cancelled: trials that were not reported cannot be searched".to_owned()
        }
        "not_stored" => format!(
            "trials not read: {} (ran, but not stored)",
            run.trials_run.saturating_sub(run.trials_stored)
        ),
        _ => "it is not known how many trials the run ran, so some may be missing".to_owned(),
    }
}

fn write_gaps(found: &Found, out: &mut dyn Write) -> CmdResult<()> {
    let r = &found.read;
    let gaps = [
        (r.not_kept, "no output was kept"),
        (
            r.over_allowance,
            "output dropped, the run had used its allowance",
        ),
        (r.unreadable, "stored output that cannot be read"),
    ];
    for (count, what) in gaps.into_iter().filter(|(n, _)| *n > 0) {
        writeln!(out, "  trials not read: {count} ({what})")?;
    }
    if r.searched_in_part > 0 {
        writeln!(
            out,
            "  trials read in part: {} (some of the output was cut, lost or not kept)",
            r.searched_in_part
        )?;
    }
    if let Some(why) = found.run.incomplete {
        writeln!(out, "  {}", missing_trials(why, &found.run))?;
    }
    Ok(())
}

fn write_summary(found: &Found, out: &mut dyn Write) -> CmdResult<()> {
    let s = found.splits();
    writeln!(
        out,
        "run {}: trials searched {}, of which read whole {}",
        found.run_id, found.read.trials, found.read.searched
    )?;
    writeln!(
        out,
        "  {:<7} {:>8} {:>14} {:>12}",
        "", "has it", "does not", "cannot tell"
    )?;
    write_split("failed", s.failed, out)?;
    write_split("passed", s.passed, out)?;
    write_split("other", s.other, out)?;
    write_gaps(found, out)?;
    let none = [s.failed, s.passed, s.other].iter().all(|s| s.present == 0);
    let Only { trials, stream } = &found.only;
    let is_filtered = !trials.is_empty() || !stream.is_empty();
    if found.read.trials == 0 {
        writeln!(out, "no stored trial fits, so nothing was searched")?;
    } else if none && !found.read_everything() {
        writeln!(
            out,
            "no line that was read has the text; what was not read may have it"
        )?;
    } else if none && is_filtered {
        writeln!(
            out,
            "no trial{trials} has the text{stream}; nothing else was searched"
        )?;
    } else if none {
        writeln!(out, "no trial's output has the text")?;
    }
    Ok(())
}

pub(super) fn write(found: &Found, seeds: bool, out: &mut dyn Write) -> CmdResult<()> {
    if seeds {
        for t in &found.trials {
            write_trial(t, out)?;
        }
    }
    for h in &found.hits {
        write_hit(h, out)?;
    }
    if found.more.is_some() {
        writeln!(
            out,
            "more lines have the text: these are the first {} (--limit)",
            found.hits.len()
        )?;
    }
    if !found.hits.is_empty() || (seeds && !found.trials.is_empty()) {
        writeln!(out)?;
    }
    write_summary(found, out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hairspring_service::{OutputHitText, OutputPlace, OutputPlaceText};

    fn text(write: impl FnOnce(&mut Vec<u8>) -> CmdResult<()>) -> String {
        let mut out = Vec::new();
        write(&mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn a_line_and_a_trial_name_the_service_when_there_is_one() {
        let hit = |service: Option<&str>| OutputHit {
            seq: 1,
            seed: "11".into(),
            verdict: "violation",
            class: "violation",
            group: "failed",
            service: service.map(|_| 1),
            stream: "stdout",
            line: 2,
            matches: 1,
            path: String::new(),
            guest: OutputHitText {
                service: service.map(str::to_owned),
                before: String::new(),
                matched: "lost".into(),
                after: String::new(),
                before_cut: false,
                after_cut: false,
                context_before: Vec::new(),
                context_after: Vec::new(),
            },
        };
        let named = text(|out| write_hit(&hit(Some("db")), out));
        assert!(named.starts_with("failed  seed 11  trial 1  service db  stdout line 2\n"));
        let plain = text(|out| write_hit(&hit(None), out));
        assert!(plain.starts_with("failed  seed 11  trial 1  stdout line 2\n"));

        let trial = OutputTrial {
            seq: 1,
            seed: "11".into(),
            verdict: "pass",
            class: "pass",
            group: "passed",
            text: "present",
            why: None,
            lines: 1,
            first: Some(OutputPlace {
                service: Some(1),
                guest: Some(OutputPlaceText {
                    service: "db".into(),
                }),
                stream: "stderr",
                line: 4,
                path: String::new(),
            }),
        };
        let said = text(|out| write_trial(&trial, out));
        assert!(
            said.ends_with("has it: 1 line, first at service db  stderr line 4\n"),
            "{said}"
        );
        assert_eq!(
            reason(Some("lost")),
            "part of its output was lost before it was recorded"
        );
    }
}
