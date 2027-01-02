//! `hairspring failures`: stored failures across runs, newest first, with the filters of `GET /api/failures`.
use crate::ctx::{CmdResult, Ctx};
use crate::timefmt::format_utc;
use clap::Args;
use hairspring_service::ndjson::Listing;
use hairspring_service::{displayable, FailureListQuery, FailurePage, Service, MAX_LIST_PAGE};
use serde_json::Value;
use std::io::Write;

#[derive(Args)]
#[command(
    after_help = "All filters must match. --property looks in the newest runs only, unless --run names one; the output says when older ones were left out. To see the failing seeds of one run put together by what failed, use `hairspring bugs`.\n\nExit codes:\n  0 listed, also when no failure fits\n  2 error"
)]
pub struct FailuresArgs {
    /// Only the failures of this run (run_...).
    #[arg(long, value_name = "RUN")]
    pub run: Option<String>,
    /// Only failures of runs in which a property whose id begins with this was violated.
    #[arg(long, value_name = "PREFIX")]
    pub property: Option<String>,
    /// Only failures that their stored confirmation checks leave here.
    #[arg(long, value_parser = ["candidate", "rerun_repeated", "confirmed", "verified", "not_reproducible", "control_failed"])]
    pub status: Option<String>,
    /// Most failures to print.
    #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u32).range(1..))]
    pub limit: u32,
    /// Print NDJSON: one line per failure, the objects of the HTTP API, then a control line.
    #[arg(long)]
    pub json: bool,
}

/// Up to `limit` failures. A page can come back short, or empty, and still have more after it, so this goes on.
fn first_failures(svc: &Service, a: &FailuresArgs) -> CmdResult<FailurePage> {
    let ask = |cursor: Option<String>, left: u32| {
        svc.failure_page(&FailureListQuery {
            run: a.run.clone(),
            property: a.property.clone(),
            status: a.status.clone(),
            cursor,
            limit: Some(left.min(MAX_LIST_PAGE)),
        })
    };
    let mut all = ask(None, a.limit)?;
    loop {
        let left = a.limit.saturating_sub(all.failures.len() as u32);
        if left == 0 || all.next_cursor.is_none() {
            return Ok(all);
        }
        let page = ask(all.next_cursor.take(), left)?;
        all.failures.extend(page.failures);
        all.next_cursor = page.next_cursor;
    }
}

fn write_text(page: &FailurePage, out: &mut dyn Write) -> CmdResult<()> {
    for f in &page.failures {
        writeln!(
            out,
            "{}  {:<22} {}  {}  {}",
            f.id,
            displayable(&f.target),
            f.run_id,
            format_utc(f.created_at),
            displayable(&f.message)
        )?;
    }
    if page.failures.is_empty() {
        writeln!(out, "no stored failure fits")?;
    }
    if page.next_cursor.is_some() {
        let n = page.failures.len();
        writeln!(
            out,
            "there may be more failures: these are the first {n} (--limit)"
        )?;
    }
    if let Some(scope) = page.scope.filter(|s| s.cut_short) {
        let n = scope.recent_runs;
        writeln!(
            out,
            "only the newest {n} runs were looked at for --property"
        )?;
    }
    Ok(())
}

pub fn run(ctx: &Ctx, args: &FailuresArgs, out: &mut dyn Write) -> CmdResult<i32> {
    let page = first_failures(&ctx.service()?, args)?;
    if args.json {
        let value: Value = serde_json::to_value(&page)?;
        let listing =
            Listing::from_json(value, "failures").ok_or("cannot list the failures as NDJSON")?;
        write!(out, "{}", listing.encode())?;
    } else {
        write_text(&page, out)?;
    }
    Ok(crate::EXIT_OK)
}
