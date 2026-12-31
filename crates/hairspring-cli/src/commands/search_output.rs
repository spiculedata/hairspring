//! `hairspring search-output`: what a run's trials wrote, searched to the end of the run.
//!
//! The service answers in bounded pages; this follows them all, so its summary is about the whole run. The answer is
//! printed only when all of it is there.
use super::search_output_text;
use crate::cli::{SearchOutputArgs, StreamArg, VerdictArg};
use crate::ctx::{CmdResult, Ctx};
use hairspring_service::ndjson::Listing;
use hairspring_service::{
    OutputHit, OutputQuery, OutputRead, OutputRun, OutputTrial, Service, MAX_OUTPUT_HITS,
    MAX_OUTPUT_TRIALS,
};
use serde_json::{json, Map, Value};
use std::io::Write;

/// How many trials of one group have the text, lack it, or cannot be told.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Split {
    pub present: u64,
    pub absent: u64,
    pub unknown: u64,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Splits {
    pub failed: Split,
    pub passed: Split,
    pub other: Split,
}

/// The whole search, over every page.
pub(super) struct Found {
    pub run_id: String,
    pub run: OutputRun,
    pub read: OutputRead,
    pub trials: Vec<OutputTrial>,
    pub hits: Vec<OutputHit>,
    /// Where the list of lines goes on, when `--limit` ended it.
    pub more: Option<String>,
}

impl Split {
    fn json(self) -> Value {
        json!({ "present": self.present, "absent": self.absent, "unknown": self.unknown })
    }
}

impl Found {
    pub(super) fn splits(&self) -> Splits {
        self.trials.iter().fold(Splits::default(), |mut all, t| {
            let split = match t.group {
                "failed" => &mut all.failed,
                "passed" => &mut all.passed,
                _ => &mut all.other,
            };
            match t.text {
                "present" => split.present += 1,
                "absent" => split.absent += 1,
                _ => split.unknown += 1,
            }
            all
        })
    }

    /// Trials the run says it ran that have no stored row.
    pub(super) fn not_stored(&self) -> u64 {
        self.run.trials_run.saturating_sub(self.run.trials_stored)
    }

    /// Whether the search had trials to read and read every one of them whole, in a run that has finished.
    pub(super) fn read_everything(&self) -> bool {
        self.read.trials > 0
            && self.run.finished
            && self.not_stored() == 0
            && self.read.searched == self.read.trials
    }

    fn exit_code(&self) -> i32 {
        let present = self.trials.iter().any(|t| t.text == "present");
        if present || self.read_everything() {
            crate::EXIT_OK
        } else {
            crate::EXIT_INCONCLUSIVE
        }
    }
}

fn verdict(v: VerdictArg) -> &'static str {
    match v {
        VerdictArg::Pass => "pass",
        VerdictArg::Violation => "violation",
        VerdictArg::Inconclusive => "inconclusive",
        VerdictArg::Cut => "cut",
        VerdictArg::Unusable => "unusable",
        VerdictArg::Infra => "infra",
    }
}

fn stream(s: StreamArg) -> &'static str {
    match s {
        StreamArg::Stdout => "stdout",
        StreamArg::Stderr => "stderr",
    }
}

fn query(a: &SearchOutputArgs) -> OutputQuery {
    OutputQuery {
        text: Some(a.text.clone()),
        ignore_case: Some(a.ignore_case.to_string()),
        verdict: a.verdict.map(|v| verdict(v).to_owned()),
        stream: a.stream.map(|s| stream(s).to_owned()),
        seed: a.seed.map(|s| s.to_string()),
        context: Some(a.context.to_string()),
        cursor: None,
        limit: None,
    }
}

fn no_run(id: &str) -> String {
    format!("no stored run `{id}`")
}

/// Every trial, page by page. A page always gets further than the one before it, so this ends.
fn all_trials(svc: &Service, id: &str, q: &OutputQuery) -> CmdResult<Found> {
    let (mut read, mut trials, mut cursor) = (OutputRead::default(), Vec::new(), None);
    loop {
        let page = svc
            .output_seeds(
                id,
                &OutputQuery {
                    cursor,
                    limit: Some(MAX_OUTPUT_TRIALS),
                    ..q.clone()
                },
            )?
            .ok_or_else(|| no_run(id))?;
        read = read.plus(&page.read);
        trials.extend(page.trials);
        cursor = page.next_cursor;
        if cursor.is_none() {
            return Ok(Found {
                run_id: page.run_id,
                run: page.run,
                read,
                trials,
                hits: Vec::new(),
                more: None,
            });
        }
    }
}

/// Up to `limit` lines, and where the list goes on when there are more.
fn first_lines(
    svc: &Service,
    id: &str,
    q: &OutputQuery,
    limit: u32,
) -> CmdResult<(Vec<OutputHit>, Option<String>)> {
    let mut hits = Vec::new();
    let mut cursor = None;
    loop {
        let left = limit.saturating_sub(hits.len() as u32);
        let page = svc
            .output_hits(
                id,
                &OutputQuery {
                    cursor,
                    limit: Some(left.min(MAX_OUTPUT_HITS)),
                    ..q.clone()
                },
            )?
            .ok_or_else(|| no_run(id))?;
        hits.extend(page.hits);
        cursor = page.next_cursor;
        if cursor.is_none() || hits.len() as u32 >= limit {
            return Ok((hits, cursor));
        }
    }
}

/// `value` with the `_kind` that tells the lines of one answer apart.
fn tagged(value: Value, kind: &str) -> CmdResult<Value> {
    match value {
        Value::Object(mut fields) => {
            fields.insert("_kind".to_owned(), kind.into());
            Ok(Value::Object(fields))
        }
        _ => Err("a search result did not serialise as an object".into()),
    }
}

fn summary(found: &Found) -> CmdResult<Value> {
    let s = found.splits();
    let fields = json!({
        "run_id": found.run_id,
        "run": serde_json::to_value(&found.run)?,
        "read": serde_json::to_value(&found.read)?,
        "trials": {
            "failed": s.failed.json(), "passed": s.passed.json(), "other": s.other.json(),
        },
        "read_everything": found.read_everything(),
    });
    tagged(fields, "search")
}

fn write_json(found: &Found, seeds: bool, out: &mut dyn Write) -> CmdResult<()> {
    let mut items = vec![summary(found)?];
    if seeds {
        for t in &found.trials {
            items.push(tagged(serde_json::to_value(t)?, "trial")?);
        }
    }
    for h in &found.hits {
        items.push(tagged(serde_json::to_value(h)?, "line")?);
    }
    let listing = Listing {
        items,
        next: found.more.clone(),
        page: Map::new(),
    };
    write!(out, "{}", listing.encode())?;
    Ok(())
}

pub fn run(ctx: &Ctx, args: &SearchOutputArgs, out: &mut dyn Write) -> CmdResult<i32> {
    let svc = ctx.service()?;
    let q = query(args);
    let mut found = all_trials(&svc, &args.id, &q)?;
    if !args.seeds {
        (found.hits, found.more) = first_lines(&svc, &args.id, &q, args.limit)?;
    }
    if args.json {
        write_json(&found, args.seeds, out)?;
    } else {
        search_output_text::write(&found, args.seeds, out)?;
    }
    Ok(found.exit_code())
}
