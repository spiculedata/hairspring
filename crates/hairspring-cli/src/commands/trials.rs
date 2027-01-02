//! `hairspring trials`: a stored run's trials in judging order, with the filters of `GET /api/runs/{id}/trials`.
use crate::cli::VerdictArg;
use crate::commands::search_output::verdict;
use crate::ctx::{CmdResult, Ctx};
use clap::Args;
use hairspring_service::ndjson::Listing;
use hairspring_service::view::TrialRow;
use hairspring_service::{displayable, Service, TrialQuery, MAX_PAGE};
use serde_json::{Map, Value};
use std::io::Write;

#[derive(Args)]
#[command(
    after_help = "All filters must match. A property is named by its index, which `hairspring show RUN --json` lists as `idx`. What a trial wrote is shown by `hairspring output`.\n\nExit codes:\n  0 listed, also when no trial fits\n  2 error"
)]
pub struct TrialsArgs {
    /// A run id (run_...).
    pub id: String,
    /// Only trials with this verdict.
    #[arg(long, value_enum)]
    pub verdict: Option<VerdictArg>,
    /// Only trials in which the property with this index failed.
    #[arg(long, value_name = "INDEX")]
    pub fails: Option<u32>,
    /// Only trials that reached the property with this index.
    #[arg(long, value_name = "INDEX")]
    pub hits: Option<u32>,
    /// Only usable trials that did not reach the property with this index.
    #[arg(long, value_name = "INDEX")]
    pub misses: Option<u32>,
    /// Only trials that are degraded, or that are not.
    #[arg(long)]
    pub degraded: Option<bool>,
    /// Only trials that were perturbed by what they report, or that were not.
    #[arg(long)]
    pub perturbing: Option<bool>,
    /// Only trials with this schedule fingerprint (16 to 64 hex digits).
    #[arg(long, value_name = "FINGERPRINT")]
    pub fp: Option<String>,
    /// Only the trial that ran this seed.
    #[arg(long)]
    pub seed: Option<u64>,
    /// Most trials to print.
    #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..))]
    pub limit: u32,
    /// Print NDJSON: one line per trial, the objects of the HTTP API, then a control line.
    #[arg(long)]
    pub json: bool,
}

/// The filters as the service takes them. It decides what each may be.
fn query(a: &TrialsArgs) -> TrialQuery {
    let text = |v: Option<u32>| v.map(|n| n.to_string());
    TrialQuery {
        verdict: a.verdict.map(|v| verdict(v).to_owned()),
        fails: text(a.fails),
        hits: text(a.hits),
        misses: text(a.misses),
        degraded: a.degraded.map(|b| b.to_string()),
        perturbing: a.perturbing.map(|b| b.to_string()),
        fp: a.fp.clone(),
        seed: a.seed.map(|s| s.to_string()),
        cursor: None,
        limit: None,
    }
}

/// Up to `limit` trials over as many pages as that takes, and where the list goes on when there are more.
pub(super) fn first_trials(
    svc: &Service,
    id: &str,
    q: &TrialQuery,
    limit: u32,
) -> CmdResult<(Vec<TrialRow>, Option<String>)> {
    let mut rows: Vec<TrialRow> = Vec::new();
    let mut cursor = None;
    loop {
        let left = limit.saturating_sub(rows.len() as u32);
        let page = svc
            .trial_page(
                id,
                &TrialQuery {
                    cursor,
                    limit: Some(left.min(MAX_PAGE)),
                    ..q.clone()
                },
            )?
            .ok_or_else(|| format!("no stored run `{}`", displayable(id)))?;
        rows.extend(page.trials);
        cursor = page.next_cursor;
        if cursor.is_none() || rows.len() as u32 >= limit {
            return Ok((rows, cursor));
        }
    }
}

fn write_row(t: &TrialRow, out: &mut dyn Write) -> CmdResult<()> {
    let ids: Vec<String> = t.guest.failing_ids.iter().map(|i| displayable(i)).collect();
    let more = (t.failing_count as usize).saturating_sub(ids.len());
    let failed = match (ids.is_empty(), more) {
        (true, _) => String::new(),
        (_, 0) => format!("  failed: {}", ids.join(", ")),
        (_, n) => format!("  failed: {} and {n} more", ids.join(", ")),
    };
    let reason = displayable(&t.guest.reason);
    let gap = if reason.is_empty() { "" } else { "  " };
    let kept = if t.has_output { "  (output kept)" } else { "" };
    writeln!(
        out,
        "{:<12}  seed {}  trial {}{gap}{reason}{failed}{kept}",
        t.class, t.seed, t.seq
    )?;
    Ok(())
}

pub fn run(ctx: &Ctx, args: &TrialsArgs, out: &mut dyn Write) -> CmdResult<i32> {
    let (rows, more) = first_trials(&ctx.service()?, &args.id, &query(args), args.limit)?;
    if args.json {
        let items = rows.iter().map(serde_json::to_value);
        let listing = Listing {
            items: items.collect::<Result<Vec<Value>, _>>()?,
            next: more,
            page: Map::new(),
        };
        write!(out, "{}", listing.encode())?;
        return Ok(crate::EXIT_OK);
    }
    for t in &rows {
        write_row(t, out)?;
    }
    if rows.is_empty() {
        writeln!(out, "no stored trial fits")?;
    }
    if more.is_some() {
        let n = rows.len();
        writeln!(
            out,
            "there may be more trials: these are the first {n} (--limit)"
        )?;
    }
    Ok(crate::EXIT_OK)
}
