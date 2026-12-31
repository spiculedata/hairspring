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

fn counted(n: u64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn trials(n: u64) -> String {
    counted(n, "trial", "trials")
}

fn write_text(b: &RunBugs, out: &mut dyn Write) -> CmdResult<()> {
    writeln!(out, "run {} of {} ({})", b.run_id, b.target, b.state)?;
    if !b.finished {
        writeln!(out, "  not finished: these are the trials stored so far")?;
    }
    if b.groups.is_empty() {
        writeln!(out, "  no trial failed ({} looked at)", trials(b.trials))?;
    } else {
        writeln!(
            out,
            "  {} in {} ({} looked at)",
            counted(b.groups.len() as u64, "way of failing", "ways of failing"),
            counted(b.failing.trials, "failing trial", "failing trials"),
            trials(b.trials)
        )?;
        writeln!(out, "  {}", compared(&b.passing))?;
    }
    if b.no_answer > 0 {
        writeln!(
            out,
            "  not shown here: {} that gave no answer",
            trials(b.no_answer)
        )?;
    }
    if !b.whole {
        writeln!(
            out,
            "  a limit was reached: not every trial or output was read, so a line may be called new wrongly"
        )?;
    }
    for (i, g) in b.groups.iter().enumerate() {
        writeln!(out)?;
        write_group(i + 1, g, b, out)?;
    }
    if !b.groups.is_empty() {
        writeln!(
            out,
            "\nA group failed in the same way. That is not proof of one bug."
        )?;
    }
    Ok(())
}

/// What a line called new was compared with.
fn compared(passing: &OutputsRead) -> String {
    if passing.outputs_read == 0 {
        return "no passing trial kept its output, so no line can be called new".to_string();
    }
    let cut = match passing.outputs_cut {
        0 => String::new(),
        n => format!(", {n} of them with a part missing"),
    };
    format!(
        "new lines: compared with the output of {} of {}{cut}",
        passing.outputs_read,
        counted(passing.trials, "passing trial", "passing trials")
    )
}

fn write_group(number: usize, g: &BugGroup, b: &RunBugs, out: &mut dyn Write) -> CmdResult<()> {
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
    writeln!(out, "   for example: {}", g.guest.example)?;
    if !g.guest.new_lines.is_empty() {
        writeln!(out, "   lines that no passing trial printed:")?;
        for line in &g.guest.new_lines {
            writeln!(
                out,
                "     {} of {}: {}",
                line.trials, g.outputs_read, line.text
            )?;
        }
    }
    if let Some(first) = g.seeds.first().and_then(|s| s.parse::<u64>().ok()) {
        if let Some(end) = first.checked_add(1) {
            writeln!(
                out,
                "   run the first again: hairspring test {} --sweep --seeds {first}..{end}",
                b.target
            )?;
        }
    }
    Ok(())
}
