use crate::cli::BugsArgs;
use crate::ctx::{CmdResult, Ctx};
use hairspring_service::{BugGroup, BugLimits, OutputsRead, RunBugs};
use std::io::Write;

pub fn run(ctx: &Ctx, args: &BugsArgs, out: &mut dyn Write) -> CmdResult<i32> {
    let bugs = ctx
        .service()?
        .run_bugs(&args.id, BugLimits::default())?
        .ok_or_else(|| format!("no stored run `{}`", args.id))?;
    match args.json {
        true => writeln!(out, "{}", serde_json::to_string_pretty(&bugs)?)?,
        false => write_text(&bugs, out)?,
    }
    Ok(crate::EXIT_OK)
}

pub(super) fn counted(n: u64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

pub(super) fn trials(n: u64) -> String {
    counted(n, "trial", "trials")
}

fn write_text(b: &RunBugs, out: &mut dyn Write) -> CmdResult<()> {
    writeln!(out, "run {} of {} ({})", b.run_id, b.target, b.state)?;
    if !b.finished {
        writeln!(out, "  not finished: these are the trials stored so far")?;
    }
    write_counts(b, out)?;
    if b.no_answer > 0 {
        writeln!(
            out,
            "  not shown here: {} that gave no answer",
            trials(b.no_answer)
        )?;
    }
    for text in b.limits.iter().map(|l| limit_text(l)) {
        writeln!(out, "  a limit was reached: {text}")?;
    }
    write_groups(b.ways, &b.groups, &b.target, out)
}

fn write_counts(b: &RunBugs, out: &mut dyn Write) -> CmdResult<()> {
    if b.failing.trials > 0 {
        writeln!(
            out,
            "  {} in {} ({} looked at)",
            counted(b.ways, "way of failing", "ways of failing"),
            counted(b.failing.trials, "failing trial", "failing trials"),
            trials(b.trials)
        )?;
        return write_outputs(&b.passing, &b.failing, b.can_compare, out);
    }
    if b.trials > 0 {
        writeln!(out, "  no trial failed ({} looked at)", trials(b.trials))?;
        if b.state == "failed" {
            writeln!(
                out,
                "  but the run failed: see hairspring show {}",
                b.run_id
            )?;
        }
        return Ok(());
    }
    writeln!(
        out,
        "  this run has stored no trials, so there is nothing to put together"
    )?;
    if b.failures_without_trials > 0 {
        writeln!(
            out,
            "  it has {}: see hairspring show {}",
            counted(
                b.failures_without_trials,
                "stored failure",
                "stored failures"
            ),
            b.run_id
        )?;
    }
    Ok(())
}

fn limit_text(limit: &str) -> &'static str {
    match limit {
        "trials" => "not every trial was looked at",
        "passing_output" => {
            "not all output of passing trials was read, so a line may be called new wrongly"
        }
        "failing_output" => {
            "not all output of failing trials was read, so some cannot be told apart"
        }
        "passing_lines" => {
            "passing trials printed too many different lines to compare with, so no line is called new"
        }
        "failing_lines" => {
            "failing trials printed too many different lines; some were not looked at"
        }
        "properties" => "too many properties failed; some trials are only under their first",
        "trials_not_sent" => "the run holds fewer trials than its worker judged",
        _ => "something was not looked at",
    }
}

/// How much of what the trials printed was there to look at, and what a new line is compared with.
pub(super) fn write_outputs(
    passing: &OutputsRead,
    failing: &OutputsRead,
    can_compare: bool,
    out: &mut dyn Write,
) -> CmdResult<()> {
    writeln!(out, "  {}", read_text("failing", failing))?;
    writeln!(out, "  {}", read_text("passing", passing))?;
    if !can_compare {
        let why = match passing {
            p if p.outputs_read == 0 => "no output of a passing trial could be read",
            p if p.outputs_incomplete > 0 => "a passing trial lost output before it could be kept",
            _ => "passing trials printed too many different lines",
        };
        writeln!(
            out,
            "  {why}, so no line is called new, and trials that only ended with the same exit code are not told apart"
        )?;
    }
    Ok(())
}

fn read_text(kind: &str, o: &OutputsRead) -> String {
    let parts: Vec<String> = [
        (o.outputs_cut, "with a part missing"),
        (o.not_kept, "not kept"),
        (
            o.over_allowance,
            "not kept because the run had used up its room for output",
        ),
        (o.unreadable, "gone or not readable"),
        (o.not_read, "not read here"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, what)| format!("{n} {what}"))
    .collect();
    let rest = match parts.is_empty() {
        true => String::new(),
        false => format!(" ({})", parts.join(", ")),
    };
    format!(
        "output read of {} of {}{rest}",
        o.outputs_read,
        counted(
            o.trials,
            &format!("{kind} trial"),
            &format!("{kind} trials")
        )
    )
}

/// The ways of failing, the largest if there are many, and what they are no proof of.
pub(super) fn write_groups(
    ways: u64,
    groups: &[BugGroup],
    target: &str,
    out: &mut dyn Write,
) -> CmdResult<()> {
    if groups.is_empty() {
        return Ok(());
    }
    for (i, g) in groups.iter().enumerate() {
        writeln!(out)?;
        write_group(i + 1, g, target, out)?;
    }
    writeln!(out)?;
    if ways > groups.len() as u64 {
        writeln!(
            out,
            "Shown are the {} ways of failing with the most trials, of {ways}.",
            groups.len()
        )?;
    }
    writeln!(
        out,
        "A group failed in the same way. That is not proof of one bug."
    )?;
    Ok(())
}

fn write_group(number: usize, g: &BugGroup, target: &str, out: &mut dyn Write) -> CmdResult<()> {
    let more = match g.trials.saturating_sub(g.seeds.len() as u64) {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    let seeds = if g.trials == 1 { "seed" } else { "seeds" };
    writeln!(
        out,
        "{number}. {}, {seeds} {}{more}",
        trials(g.trials),
        g.seeds.join(", ")
    )?;
    for failed in g.guest.failed.iter().filter(|f| **f != g.guest.example) {
        writeln!(out, "   {failed}")?;
    }
    let unnamed = g.failed_in_all.saturating_sub(g.guest.failed.len() as u64);
    if unnamed > 0 {
        writeln!(out, "   and {unnamed} more that failed in the same trials")?;
    }
    writeln!(out, "   for example: {}", g.guest.example)?;
    write_new_lines(g, out)?;
    let first = g.seeds.first().and_then(|s| s.parse::<u64>().ok());
    if let Some((first, end)) = first.and_then(|f| Some((f, f.checked_add(1)?))) {
        writeln!(
            out,
            "   run the first again: hairspring test {target} --sweep --seeds {first}..{end}"
        )?;
    }
    Ok(())
}

fn write_new_lines(g: &BugGroup, out: &mut dyn Write) -> CmdResult<()> {
    if g.guest.new_lines.is_empty() {
        return Ok(());
    }
    writeln!(
        out,
        "   printed by this many of its {} outputs, and by none of the passing outputs read:",
        g.outputs_read
    )?;
    for line in &g.guest.new_lines {
        writeln!(
            out,
            "     {}: {}  (trial {}, {} line {})",
            line.trials, line.text, line.first_seq, line.stream, line.line
        )?;
    }
    Ok(())
}
