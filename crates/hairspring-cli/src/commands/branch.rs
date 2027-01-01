//! `hairspring branch`: other seeds from a chosen moment of a stored trial (experimental).
use super::sweep_note;
use super::test::{bundle_sink, check_bundle_dir, note_kept_bundles, write_failure_bundles, Kept};
use crate::cli::BranchArgs;
use crate::ctx::{CmdResult, Ctx};
use hairspring_engine::backend::RunRequest;
use hairspring_engine::branch::PointAt;
use hairspring_engine::config::{LOCAL_WALL_SECS_CAP, MAX_WALL_SECS_CAP};
use hairspring_engine::format::to_text;
use hairspring_engine::report::RunStatus;
use hairspring_hermit::interrupt;
use hairspring_service::sanitize::public_text;
use hairspring_service::{Service, StartBranch};
use hairspring_store::RunState;
use std::io::Write;

pub(super) fn point(
    at: Option<u64>,
    after_line: Option<&String>,
    occurrence: u32,
) -> CmdResult<PointAt> {
    match (at, after_line) {
        (Some(n), None) => Ok(PointAt::Branches(n)),
        (None, Some(text)) => Ok(PointAt::AfterLine {
            text: text.clone(),
            occurrence,
        }),
        _ => Err("say where the point is with --at COUNT or --after-line TEXT".into()),
    }
}

pub fn run(
    ctx: &Ctx,
    args: &BranchArgs,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> CmdResult<i32> {
    let svc = ctx.service()?;
    if let Err(e) = interrupt::install_sigint_handler() {
        writeln!(err, "warning: cannot catch Ctrl-C ({e})")?;
    }
    if args.list_lines {
        return list_lines(ctx, args, &svc, out);
    }
    let at = point(args.at, args.after_line.as_ref(), args.occurrence)?;
    check_bundle_dir(&args.bundle_dir)?;
    let kept = Kept::default();
    let cap = args
        .budget_secs
        .unwrap_or(0)
        .clamp(MAX_WALL_SECS_CAP, LOCAL_WALL_SECS_CAP);
    let engine = ctx
        .engine
        .clone()
        .with_finding_sink(bundle_sink(&args.bundle_dir, &kept))
        .with_wall_cap_secs(cap);
    let request = StartBranch {
        trial: args.trial,
        at: at.clone(),
        seeds: args.seeds,
        first_seed: args.first_seed,
        wall_secs: args.budget_secs,
    };
    let run = svc.start_branch(&engine, &args.run, &request, "command line")?;
    writeln!(
        out,
        "hairspring: branching {} from {} trial {}, {at} (seeds {}..{}), as {}",
        run.target,
        args.run,
        args.trial,
        run.seed,
        u128::from(run.seed) + u128::from(args.seeds),
        run.id
    )?;
    let detail = svc.finish_run_until(&engine, &run.id, interrupt::flag())?;
    if interrupt::requested() && detail.run.state == RunState::Cancelled {
        note_kept_bundles(false, &kept, &[], "", err)?;
        writeln!(
            err,
            "hairspring: interrupted; run {} is cancelled, the trials already judged are kept",
            run.id
        )?;
        return Ok(crate::EXIT_INTERRUPTED);
    }
    let outcome = svc.outcome(&run.id)?.ok_or("run vanished")?;
    write!(out, "{}", to_text(&run.target, &outcome))?;
    // The seed of a finding means something only from the point, so no command to run it by itself is given.
    for path in write_failure_bundles(&args.bundle_dir, &run.target, &outcome)? {
        writeln!(out, "  bundle written: {}", path.display())?;
    }
    if outcome.status != RunStatus::Error && outcome.rows_held.is_none() {
        let completion = svc.completion_for(&detail.run)?;
        if let Some(note) = sweep_note::note(&completion, outcome.trials, args.seeds) {
            writeln!(out, "  {note}")?;
        }
    }
    Ok(crate::status_after_interrupt(
        match outcome.status {
            RunStatus::Passed => crate::EXIT_OK,
            RunStatus::Failed => crate::EXIT_VIOLATION,
            RunStatus::Error => crate::EXIT_ERROR,
            RunStatus::Inconclusive => crate::EXIT_INCONCLUSIVE,
        },
        interrupt::requested(),
    ))
}

fn list_lines(ctx: &Ctx, args: &BranchArgs, svc: &Service, out: &mut dyn Write) -> CmdResult<i32> {
    let (parent, request) = svc.point_lines_request(&ctx.engine, &args.run, args.trial)?;
    let request = RunRequest::new(parent.target, 0).with_branch(request);
    let outcome = ctx.engine.run(&request, &mut |_| !interrupt::requested())?;
    let Some(point) = outcome
        .saved_point
        .filter(|_| outcome.status != RunStatus::Error)
    else {
        let why = outcome
            .error
            .unwrap_or_else(|| "the backend listed nothing".into());
        return Err(why.into());
    };
    writeln!(
        out,
        "   --at COUNT  output line (the point is right after it)"
    )?;
    for line in &point.lines {
        writeln!(out, "{:>13}  {}", line.branches, public_text(&line.text))?;
    }
    Ok(crate::EXIT_OK)
}
