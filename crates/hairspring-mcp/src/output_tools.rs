//! Read tools for what a run's trials wrote and for its ways of failing, and the filters of the lists of runs and failures.
//!
//! They ask the service what the HTTP API asks it, under the same role. The rules of `read_tools` hold: text of the program under test
//! sits under `guest`, and every answer is bounded and says when it was cut.
use crate::read_tools::*;
use crate::tools::Failed;
use crate::validate::*;
use crate::{Caller, McpServer, OutputPlace};
use hairspring_engine::output_record::{MAX_SERVICES, STREAMS};
use hairspring_service::view::{OmittedBytes, TrialDetail, GUEST_NOTE};
use hairspring_service::{displayable, BugLimits, FailureListQuery, OutputQuery, RunListQuery};
use serde_json::{json, Value};

/// The `code` of a call refused because too many others read output.
const OUTPUT_BUSY_CODE: &str = "output_busy";
const DEFAULT_LINES: u64 = 200;
const MAX_LINES: u64 = 1000;
/// The longest part of a line that is shown, in characters.
const MAX_LINE_CHARS: usize = 1000;

fn cursor_schema() -> Value {
    json!({ "type": "string", "description": "next_cursor from the previous page, with the same filters" })
}

pub(crate) fn runs_schema() -> Value {
    obj(
        json!({
            "state": { "type": "string", "enum": ["queued", "running", "passed", "inconclusive", "failed", "error", "cancelled"] },
            "target": { "type": "string", "description": "Exact target name" },
            "mode": { "type": "string", "enum": ["search", "sweep"] },
            "cursor": cursor_schema(),
            "limit": limit_schema(MAX_LIMIT)
        }),
        &[],
    )
}

pub(crate) fn failures_schema() -> Value {
    obj(
        json!({
            "run_id": { "type": "string", "description": "Only this run's failures" },
            "property": { "type": "string", "description": "Prefix of a property id: failures of runs in which such a property was violated. Without run_id only the newest runs are looked at; `scope` says how many" },
            "status": { "type": "string", "enum": ["candidate", "rerun_repeated", "confirmed", "verified", "not_reproducible", "control_failed"], "description": "Where the stored confirmation checks leave the failure" },
            "cursor": cursor_schema(),
            "limit": limit_schema(MAX_LIMIT)
        }),
        &[],
    )
}

pub(crate) fn bugs_schema() -> Value {
    obj(json!({ "run_id": { "type": "string" } }), &["run_id"])
}

pub(crate) fn search_schema() -> Value {
    obj(
        json!({
            "run_id": { "type": "string" },
            "q": { "type": "string", "description": "The text to look for within one line: plain text, not a pattern (1 to 200 characters). Write control characters as answers show them, for example \\u{1B}" },
            "by": { "type": "string", "enum": ["line", "seed"], "description": "line (default): the matching lines. seed: for each trial whether it has the text" },
            "ignore_case": { "type": "boolean" },
            "verdict": { "type": "string", "enum": ["pass", "violation", "inconclusive", "cut", "unusable", "infra"] },
            "stream": { "type": "string", "enum": STREAMS },
            "seed": { "type": "string", "pattern": "^[0-9]{1,20}$", "description": "Only the trial that ran this seed, as a decimal string" },
            "context": { "type": "integer", "minimum": 0, "maximum": 5, "description": "Lines around a match (default 1); used by line only" },
            "cursor": cursor_schema(),
            "limit": limit_schema(MAX_LIMIT)
        }),
        &["run_id", "q"],
    )
}

pub(crate) fn trial_output_schema() -> Value {
    obj(
        json!({
            "run_id": { "type": "string" },
            "seq": { "type": "integer", "minimum": 0, "description": "The trial's number in the run" },
            "stream": { "type": "string", "enum": STREAMS, "description": "Default stdout" },
            "service": { "type": "integer", "minimum": 0, "maximum": MAX_SERVICES, "description": "For a trial that ran several services (experimental): the number from get_trial's output_services. 0 (default) is the test service, or the only program" },
            "from_line": { "type": "integer", "minimum": 1, "description": "First line, counted from 1 in the kept text (default 1)" },
            "limit": { "type": "integer", "minimum": 1, "maximum": MAX_LINES, "description": "Lines in the answer (default 200); fewer come when they would be too large" }
        }),
        &["run_id", "seq"],
    )
}

fn runs(server: &McpServer, args: &Value) -> Result<Value, Failed> {
    let query = RunListQuery {
        state: text(args, "state")?,
        target: text(args, "target")?,
        mode: text(args, "mode")?,
        cursor: text(args, "cursor")?,
        limit: None,
    };
    fit(page_limit(args, MAX_LIMIT)?, |l| {
        let page = server.service().run_page(&RunListQuery {
            limit: Some(l),
            ..query.clone()
        })?;
        to_value(Some(page), "run")
    })
}

fn failures(server: &McpServer, args: &Value) -> Result<Value, Failed> {
    let run = match args.get("run_id") {
        None | Some(Value::Null) => None,
        Some(_) => Some(run_arg(args)?.to_owned()),
    };
    let query = FailureListQuery {
        run,
        property: text(args, "property")?,
        status: text(args, "status")?,
        cursor: text(args, "cursor")?,
        limit: None,
    };
    fit(page_limit(args, MAX_LIMIT)?, |l| {
        let page = server.service().failure_page(&FailureListQuery {
            limit: Some(l),
            ..query.clone()
        })?;
        to_value(Some(page), "failure")
    })
}

fn place(caller: Caller) -> Result<OutputPlace, Failed> {
    (caller.output_place)().map_err(|why| Failed::Coded(OUTPUT_BUSY_CODE, why))
}

/// Takes out the group with the fewest trials, the latest of equals. The groups are in the order of their first trial, not by size.
fn drop_smallest(groups: &mut Vec<Value>) -> Option<Value> {
    let trials = |g: &Value| g["trials"].as_u64().unwrap_or(0);
    let (at, _) = groups
        .iter()
        .enumerate()
        .rev()
        .min_by_key(|(_, g)| trials(g))?;
    Some(groups.remove(at))
}

/// Without its smallest groups when they do not fit in one reply; `ways` still counts them all.
fn fit_groups(mut v: Value) -> Value {
    let mut omitted = 0;
    while reply_cost(&v) > MAX_REPLY_BYTES {
        let dropped = v["groups"].as_array_mut().and_then(drop_smallest);
        if dropped.is_none() {
            break;
        }
        omitted += 1;
        v["truncated"] = json!(true);
        v["groups_omitted"] = json!(omitted);
        v["truncated_note"] = json!("the ways of failing with the fewest trials were left out to keep the whole response under 64 KiB; GET /api/runs/{id}/bugs serves them");
    }
    v
}

fn bugs(server: &McpServer, args: &Value, caller: Caller) -> Result<Value, Failed> {
    let id = run_arg(args)?;
    let _place = place(caller)?;
    let found = server
        .service()
        .run_bugs(server.engine(), id, BugLimits::default())?;
    Ok(fit_groups(to_value(found, "run")?))
}

fn search(server: &McpServer, args: &Value, caller: Caller) -> Result<Value, Failed> {
    let id = run_arg(args)?;
    let by_seed = match opt_str(args, "by")? {
        None | Some("line") => false,
        Some("seed") => true,
        Some(_) => return Err(Failed::Params("`by` must be line or seed".into())),
    };
    let query = OutputQuery {
        text: Some(req_str(args, "q")?.to_owned()),
        ignore_case: opt_flag(args, "ignore_case")?,
        verdict: text(args, "verdict")?,
        stream: text(args, "stream")?,
        seed: text(args, "seed")?,
        context: opt_number(args, "context")?,
        cursor: text(args, "cursor")?,
        limit: None,
    };
    let limit = page_limit(args, MAX_LIMIT)?;
    let _place = place(caller)?;
    // A search ends once its page is full, so asking again for a smaller page reads no more than the time before.
    fit(limit, |l| {
        let q = OutputQuery {
            limit: Some(l),
            ..query.clone()
        };
        match by_seed {
            true => to_value(server.service().output_seeds(id, &q)?, "run"),
            false => to_value(server.service().output_hits(id, &q)?, "run"),
        }
    })
}

/// The name of a service of the trial, and what is missing from its output. `None` when the trial has no such service.
fn source(d: &TrialDetail, service: usize) -> Option<(Option<&str>, &OmittedBytes, bool)> {
    if service == 0 {
        return Some((None, &d.output_omitted_bytes, d.output_incomplete));
    }
    let s = d.output_services.iter().find(|s| s.service == service)?;
    let name = Some(s.guest.name.as_str());
    Some((name, &s.output_omitted_bytes, s.output_incomplete))
}

fn line(number: usize, text: &str) -> Value {
    let shown: String = text.chars().take(MAX_LINE_CHARS).collect();
    json!({ "line": number, "text": displayable(&shown), "cut": shown.len() < text.len() })
}

fn trial_output(server: &McpServer, args: &Value) -> Result<Value, Failed> {
    let id = run_arg(args)?;
    let seq = opt_u64(args, "seq")?.ok_or_else(|| {
        Failed::Params("`seq` is required and must be a non-negative integer".into())
    })?;
    let stream = opt_str(args, "stream")?.unwrap_or(STREAMS[0]);
    let service = opt_u64(args, "service")?
        .map_or(Ok(0), usize::try_from)
        .ok()
        .filter(|n| *n <= MAX_SERVICES)
        .ok_or_else(|| Failed::Params("`service` is out of range".into()))?;
    let from = usize::try_from(opt_u64(args, "from_line")?.unwrap_or(1))
        .ok()
        .filter(|n| *n > 0)
        .ok_or_else(|| Failed::Params("`from_line` counts from 1".into()))?;
    let limit = opt_u64(args, "limit")?
        .unwrap_or(DEFAULT_LINES)
        .clamp(1, MAX_LINES) as u32;

    let svc = server.service();
    let kept = svc.trial_service_output(id, seq, service, stream)?;
    let detail = svc
        .trial_detail(id, seq)?
        .ok_or_else(|| Failed::Tool("no such trial".into()))?;
    let (Some(kept), Some((name, omitted, incomplete))) = (kept, source(&detail, service)) else {
        return Err(Failed::Tool(
            "no output of that service and stream was kept for this trial".into(),
        ));
    };
    let mut lines: Vec<&str> = kept.split('\n').collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    let omitted = if stream == STREAMS[0] {
        omitted.stdout
    } else {
        omitted.stderr
    };
    fit(limit, |l| {
        let shown = lines.iter().enumerate().skip(from - 1).take(l as usize);
        let next = from.saturating_add(l as usize);
        Ok(json!({
            "run_id": id, "seq": seq, "seed": detail.trial.seed, "service": service, "stream": stream,
            "lines_total": lines.len(),
            "next_line": (next <= lines.len()).then_some(next),
            "omitted_bytes": omitted, "incomplete": incomplete,
            "guest": { "service": name, "lines": shown.map(|(i, t)| line(i + 1, t)).collect::<Vec<_>>() },
            "guest_note": GUEST_NOTE,
        }))
    })
}

/// Runs one of these tools. `None` when `name` is not one of them.
pub(crate) fn call(
    server: &McpServer,
    name: &str,
    args: &Value,
    caller: Caller,
) -> Option<Result<Value, Failed>> {
    Some(match name {
        "list_runs" => runs(server, args),
        "list_failures" => failures(server, args),
        "get_bugs" => bugs(server, args, caller),
        "search_output" => search(server, args, caller),
        "get_trial_output" => trial_output(server, args),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(first_seq: u64, trials: u64) -> Value {
        json!({ "first_seq": first_seq, "trials": trials, "guest": { "x": "x".repeat(9000) } })
    }

    #[test]
    fn the_ways_with_the_fewest_trials_are_left_out_and_the_others_keep_their_order() {
        // In the order of their first trial, so that the largest is the last.
        let mut groups: Vec<Value> = (0..8).map(|n| group(n, 2 + n % 2)).collect();
        groups.push(group(40, 900));
        let cut = fit_groups(json!({ "ways": 9, "groups": groups }));
        assert!(reply_cost(&cut) <= MAX_REPLY_BYTES);
        let first = |g: &Value| g["first_seq"].as_u64().unwrap();
        let left: Vec<u64> = cut["groups"]
            .as_array()
            .unwrap()
            .iter()
            .map(first)
            .collect();
        let omitted = cut["groups_omitted"].as_u64().unwrap() as usize;
        assert_eq!(left.len() + omitted, 9);
        // Those with 2 trials go first, and of them the latest.
        let mut expected = vec![0, 1, 2, 3, 4, 5, 6, 7, 40];
        for gone in [6, 4, 2, 0, 7, 5, 3, 1].into_iter().take(omitted) {
            expected.retain(|n| *n != gone);
        }
        assert_eq!(left, expected);
        assert_eq!(cut["truncated"], json!(true));
    }

    #[test]
    fn groups_that_fit_are_left_as_they_are() {
        let all = json!({ "ways": 1, "groups": [group(0, 1)] });
        assert_eq!(fit_groups(all.clone()), all);
    }
}
