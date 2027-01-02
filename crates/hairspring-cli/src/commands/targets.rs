//! `hairspring targets`: what there is to run, and for a target that can have them whether moments and faults are on.
use crate::ctx::{CmdResult, Ctx};
use clap::Args;
use hairspring_service::ndjson::Listing;
use hairspring_service::{Service, TargetInfo};
use hairspring_store::SqliteStore;
use serde_json::json;
use std::io::Write;
use std::sync::Arc;

#[derive(Args)]
pub struct TargetsArgs {
    /// Print NDJSON: one line per target, the objects of `GET /api/targets`, then `{"_next":null}`.
    #[arg(long)]
    pub json: bool,
}

/// The targets come from the configuration and no stored run is asked for, so the results database is not opened.
fn listed(ctx: &Ctx) -> CmdResult<Vec<TargetInfo>> {
    let unused = Arc::new(SqliteStore::open_in_memory()?);
    Ok(Service::new(unused).list_targets(&ctx.engine))
}

pub fn run(ctx: &Ctx, args: &TargetsArgs, out: &mut dyn Write) -> CmdResult<i32> {
    let targets = listed(ctx)?;
    if args.json {
        let listing = Listing::from_json(json!({ "targets": targets }), "targets")
            .ok_or("cannot list the targets as NDJSON")?;
        write!(out, "{}", listing.encode())?;
        return Ok(crate::EXIT_OK);
    }
    for t in &targets {
        writeln!(out, "{:<24} {:<8} {}", t.name, t.kind, t.description)?;
        if let Some(text) = experimental(t) {
            writeln!(out, "  experimental: {text}")?;
        }
    }
    Ok(crate::EXIT_OK)
}

/// Whether what such a target can have is switched on, and the key that does it when not.
fn experimental(t: &TargetInfo) -> Option<String> {
    let can = t.capabilities?;
    let moments = can.snapshot_branch.then(|| {
        let is_on = t.dhyve.as_ref().is_some_and(|d| d.branch_points);
        match is_on {
            true => "starting from a moment is on".to_owned(),
            false => "starting from a moment is off (`branch_points`)".to_owned(),
        }
    });
    let faults = can.fault_injection.then(|| match t.faults.as_slice() {
        [] => "faults are off (`faults`)".to_owned(),
        kinds => format!("faults are on: {}", kinds.join(", ")),
    });
    let parts: Vec<String> = moments.into_iter().chain(faults).collect();
    (!parts.is_empty()).then(|| parts.join("; "))
}
