use super::confirm_text::{answers_text, NEEDED_FAULTS};
use super::json_out;
use crate::cli::{BundleCommand, ResultsArgs, ShowArgs};
use crate::ctx::{CmdResult, Ctx};
use crate::timefmt::format_utc;
use hairspring_engine::format::to_text;
use hairspring_service::{RunDetail, Service};
use std::io::Write;

pub fn results(ctx: &Ctx, args: &ResultsArgs, out: &mut dyn Write) -> CmdResult<i32> {
    let svc = ctx.service()?;
    if args.json {
        json_out::results(&svc, args.limit, out)?;
        return Ok(crate::EXIT_OK);
    }
    for r in svc.list_runs(args.limit)? {
        writeln!(
            out,
            "{}  {:<9} {:<22} {:>10} steps  {}",
            r.id,
            r.state.as_str(),
            r.target,
            r.steps,
            format_utc(r.created_at)
        )?;
    }
    Ok(crate::EXIT_OK)
}

pub fn show(ctx: &Ctx, args: &ShowArgs, out: &mut dyn Write) -> CmdResult<i32> {
    let svc = ctx.service()?;
    let detail = svc
        .get_run(&args.id)?
        .ok_or_else(|| format!("no stored run `{}`", args.id))?;
    if args.json {
        json_out::show(&svc, &detail, out)?;
        return Ok(crate::EXIT_OK);
    }
    let outcome = svc
        .outcome(&args.id)?
        .ok_or_else(|| format!("no stored run `{}`", args.id))?;
    write!(out, "{}", to_text(&detail.run.target, &outcome))?;
    // The same line `test` prints, from what the server stored, so a stored run reads as the run did.
    if let Some(line) = outcome.coverage.and_then(|c| c.line()) {
        writeln!(out, "  {line}")?;
    }
    write_property_labels(&detail, out)?;
    write_findings(&svc, &detail, out)?;
    writeln!(
        out,
        "run {} seed {} created {}",
        detail.run.id,
        detail.run.seed,
        format_utc(detail.run.created_at)
    )?;
    Ok(crate::EXIT_OK)
}

/// What a reader needs to weigh the property figures: whose data they are, whether all of it arrived, and whether the
/// run had a fixed budget.
fn write_property_labels(detail: &RunDetail, out: &mut dyn Write) -> CmdResult<()> {
    let Some(p) = &detail.properties else {
        return Ok(());
    };
    if p.unverified_worker_data {
        writeln!(out, "  unverified worker data: some trials came from a worker that is not trusted, so these figures are not claims")?;
    }
    if p.ingest_incomplete {
        writeln!(out, "  trial data incomplete: the trials stored do not match the trials the worker ran, so no must-hit claim is made")?;
    }
    if p.stopped_at_first_failure {
        writeln!(out, "  the run stopped at its first failure, so its trial count is not a fixed budget and these are not failure rates")?;
    }
    Ok(())
}

const NEEDED_FAULTS_KEYS: [&str; 8] = [
    "faults_left",
    "faults",
    "shows",
    "failed_otherwise",
    "inconclusive",
    "stopped",
    "no_answer",
    "faults_of_bundle",
];

/// Where each failure of the run stands, from its stored confirmation checks. A failure never confirmed says nothing.
fn write_findings(svc: &Service, detail: &RunDetail, out: &mut dyn Write) -> CmdResult<()> {
    for failure in &detail.failures {
        let Some(checks) = svc
            .failure_checks(&failure.id)?
            .filter(|c| !c.checks.is_empty())
        else {
            continue;
        };
        let pin = if checks.environment_pinned {
            ", environment pinned"
        } else {
            ""
        };
        writeln!(
            out,
            "  finding {}: {} ({} checks{pin})",
            failure.id,
            checks.finding,
            checks.checks.len()
        )?;
        if checks.latest_without_answer.is_some() {
            writeln!(
                out,
                "    the latest confirmation changed nothing: some or all of its checks were inconclusive"
            )?;
        }
        for check in &checks.checks {
            let c = &check.counts;
            let counts = if check.kind == NEEDED_FAULTS {
                answers_text(c.passed, c.inconclusive)
            } else {
                format!("{}/{}/{}", c.passed, c.failed, c.inconclusive)
            };
            writeln!(out, "    {} {} {counts}", check.kind, check.status)?;
            // The counts of this check do not say what it came to.
            for key in NEEDED_FAULTS_KEYS {
                let value = check.guest.detail.get(key);
                if let Some(value) = value.filter(|_| check.kind == NEEDED_FAULTS) {
                    writeln!(out, "      {key}: {value}")?;
                }
            }
        }
    }
    Ok(())
}

pub fn bundle(ctx: &Ctx, cmd: &BundleCommand, out: &mut dyn Write) -> CmdResult<i32> {
    let svc = ctx.service()?;
    let (hash, output) = match cmd {
        BundleCommand::Show { hash } => (hash, None),
        BundleCommand::Export { hash, output } => (hash, Some(output)),
    };
    let text = svc
        .get_bundle(hash)?
        .ok_or_else(|| format!("no stored bundle `{hash}`"))?;
    match output {
        None => write!(out, "{text}")?,
        Some(path) => {
            std::fs::write(path, &text)
                .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
            writeln!(out, "wrote {}", path.display())?;
        }
    }
    Ok(crate::EXIT_OK)
}
