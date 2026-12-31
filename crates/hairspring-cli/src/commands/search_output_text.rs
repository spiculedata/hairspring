//! The text form of `hairspring search-output`. Guest text arrives from the service with its control characters spelled
//! out, so printing it does nothing to a terminal.
use super::search_output::{Found, Split};
use crate::ctx::CmdResult;
use hairspring_service::{OutputContextLine, OutputHit, OutputTrial};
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

fn write_hit(h: &OutputHit, out: &mut dyn Write) -> CmdResult<()> {
    let g = &h.guest;
    writeln!(
        out,
        "{}  seed {}  trial {}  {} line {}",
        h.group, h.seed, h.seq, h.stream, h.line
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
            format!(
                "has it: {} {lines}, first at {} line {}",
                t.lines, first.stream, first.line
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

fn write_gaps(found: &Found, out: &mut dyn Write) -> CmdResult<()> {
    let r = &found.read;
    let gaps = [
        (r.not_kept, "no output was kept"),
        (
            r.over_allowance,
            "output dropped, the run had used its allowance",
        ),
        (r.unreadable, "stored output that cannot be read"),
        (found.not_stored(), "ran, but not stored"),
    ];
    for (count, what) in gaps.into_iter().filter(|(n, _)| *n > 0) {
        writeln!(out, "  trials not read: {count} ({what})")?;
    }
    if r.searched_in_part > 0 {
        writeln!(
            out,
            "  trials read in part: {} (some of the output was cut or not kept)",
            r.searched_in_part
        )?;
    }
    if !found.run.finished {
        writeln!(out, "  the run has not finished, so more trials can follow")?;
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
    if found.read.trials == 0 {
        writeln!(out, "no stored trial fits, so nothing was searched")?;
    } else if none && found.read_everything() {
        writeln!(out, "no trial's output has the text")?;
    } else if none {
        writeln!(
            out,
            "no line that was read has the text; what was not read may have it"
        )?;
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
