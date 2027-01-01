//! Human, JUnit and SARIF renderings of run outcomes.
use crate::no_answer::{why_unusable, NoAnswer};
use crate::report::{RunOutcome, RunStatus};
use serde_json::json;

/// What a failed run says when it has no failure record: the server read a violation from the trial rows. The error text
/// of such a run already says so and names the seed; a run with none gets the plain sentence.
fn failed_without_record(outcome: &RunOutcome) -> String {
    outcome.error.clone().unwrap_or_else(|| {
        "a trial was a violation, but the worker sent no failure record".to_string()
    })
}

fn branch_line(b: &crate::branch::BranchReceipt) -> String {
    let counts: Vec<String> = b.steps.iter().map(|s| s.branches.to_string()).collect();
    let line = b.line.as_ref().map_or_else(String::new, |l| {
        format!(", right after the output line `{l}`")
    });
    format!(
        "  branch of {} trial {} (seed {}), at {} branches after the save{line}\n",
        b.run_id,
        b.trial,
        b.steps.last().map_or(0, |s| s.seed),
        counts.join(" + ")
    )
}

pub fn to_text(target: &str, outcome: &RunOutcome) -> String {
    let mut out = String::new();
    match (&outcome.status, &outcome.failure) {
        (RunStatus::Failed, Some(f)) => {
            out.push_str(&format!(
                "FAILED  {target} ({})\n  {}\n  steps ({}):\n",
                f.backend,
                f.message,
                f.steps.len()
            ));
            for s in &f.steps {
                out.push_str(&format!("    {:>3}. {}\n", s.index + 1, s.label));
            }
            out.push_str("  bundle:\n");
            for line in f.bundle.lines() {
                out.push_str(&format!("    {line}\n"));
            }
        }
        (RunStatus::Failed, None) => out.push_str(&format!(
            "FAILED  {target}: {}\n",
            failed_without_record(outcome)
        )),
        (RunStatus::Error, _) => out.push_str(&format!(
            "ERROR   {target}: {}\n",
            outcome.error.as_deref().unwrap_or("unknown error")
        )),
        (RunStatus::Inconclusive, _) => out.push_str(&format!(
            "INCONCLUSIVE  {target}  ({} steps, {} trials, {} ms): {}\n",
            outcome.steps_executed,
            outcome.trials,
            outcome.elapsed_ms,
            inconclusive_reason(outcome)
        )),
        _ => out.push_str(&format!(
            "PASSED  {target}  ({} steps, {} trials, {} ms)\n",
            outcome.steps_executed, outcome.trials, outcome.elapsed_ms
        )),
    }
    if let Some(b) = outcome.saved_point.as_ref().and_then(|p| p.branch.as_ref()) {
        out.push_str(&branch_line(b));
    }
    out.push_str(&crate::format_sweep::section(outcome));
    if let Some(r) = &outcome.rows_held {
        out.push_str(&format!(
            "  the server holds {} of {} trial rows, so this result is not fully backed by stored trials\n",
            r.held, r.reported
        ));
    }
    if outcome.sweep.is_none() {
        let counts = outcome.no_answer.iter().flat_map(|n| n.lines());
        for line in counts.chain(why_unusable(&outcome.trial_log)) {
            out.push_str(&format!("  {line}\n"));
        }
    }
    out.push_str(&crate::format_rate::section(outcome));
    out.push_str(&crate::format_props::sections(outcome));
    for warning in &outcome.warnings {
        out.push_str(&format!("  warning: {warning}\n"));
    }
    out
}

/// Why a sweep with no failure is not a pass: seeds that gave no answer, a range that was not finished, or both.
fn inconclusive_reason(outcome: &RunOutcome) -> String {
    let undecided = outcome
        .no_answer
        .or_else(|| outcome.sweep.as_ref().and_then(NoAnswer::from_summary))
        .map(|n| n.headline());
    let unfinished = outcome.coverage.is_some_and(|c| !c.is_complete());
    let missing = outcome.rows_held.is_some();
    match (undecided, unfinished) {
        (None, false) if missing => {
            "no failure was found, but the server does not hold every trial row".to_string()
        }
        (Some(text), false) if missing => {
            format!("{text}, and the server does not hold every trial row")
        }
        (Some(text), true) => format!("{text}, and not every seed asked for ran"),
        (Some(text), false) => text,
        (None, true) => "no failure was found, but not every seed asked for ran".to_string(),
        (None, false) => {
            "no failure was found, but one or more trials gave no answer, so this is not a pass"
                .to_string()
        }
    }
}

fn xml_escape(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '&' => "&amp;".to_string(),
            '<' => "&lt;".to_string(),
            '>' => "&gt;".to_string(),
            '"' => "&quot;".to_string(),
            '\'' => "&apos;".to_string(),
            // XML 1.0 forbids most control characters; drop them rather than emit invalid XML.
            c if (c as u32) < 0x20 && !matches!(c, '\n' | '\r' | '\t') => String::new(),
            c => c.to_string(),
        })
        .collect()
}

pub fn to_junit(results: &[(String, RunOutcome)]) -> String {
    let failures = results
        .iter()
        .filter(|(_, o)| o.status == RunStatus::Failed)
        .count();
    let errors = results
        .iter()
        .filter(|(_, o)| o.status == RunStatus::Error)
        .count();
    let skipped = results
        .iter()
        .filter(|(_, o)| o.status == RunStatus::Inconclusive)
        .count();
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str(&format!(
        "<testsuite name=\"hairspring\" tests=\"{}\" failures=\"{failures}\" errors=\"{errors}\" skipped=\"{skipped}\">\n",
        results.len()
    ));
    for (target, o) in results {
        let name = xml_escape(target);
        out.push_str(&format!(
            "  <testcase classname=\"hairspring\" name=\"{name}\" time=\"{:.3}\">\n",
            o.elapsed_ms as f64 / 1000.0
        ));
        match (&o.status, &o.failure) {
            (RunStatus::Failed, Some(f)) => {
                let body: String = f
                    .steps
                    .iter()
                    .map(|s| format!("{}. {}\n", s.index + 1, s.label))
                    .collect::<String>()
                    + &f.bundle;
                out.push_str(&format!(
                    "    <failure message=\"{}\">{}</failure>\n",
                    xml_escape(&f.message),
                    xml_escape(&body)
                ));
            }
            (RunStatus::Failed, None) => {
                out.push_str(&format!(
                    "    <failure message=\"{}\"/>\n",
                    xml_escape(&failed_without_record(o))
                ));
            }
            (RunStatus::Error, _) => {
                out.push_str(&format!(
                    "    <error message=\"{}\"/>\n",
                    xml_escape(o.error.as_deref().unwrap_or("error"))
                ));
            }
            (RunStatus::Inconclusive, _) => {
                out.push_str(&format!(
                    "    <skipped message=\"{}\"/>\n",
                    xml_escape(&inconclusive_reason(o))
                ));
            }
            _ => {}
        }
        out.push_str("  </testcase>\n");
    }
    out.push_str("</testsuite>\n");
    out
}

pub fn to_sarif(results: &[(String, RunOutcome)]) -> String {
    let items: Vec<_> = results
        .iter()
        .filter(|(_, o)| matches!(o.status, RunStatus::Failed | RunStatus::Error))
        .map(|(target, o)| {
            let (rule, text) = match (&o.status, &o.failure) {
                (RunStatus::Failed, Some(f)) => ("hairspring/violation", format!("{target}: {} ({} steps)", f.message, f.shrunk_len)),
                (RunStatus::Failed, None) => ("hairspring/violation", format!("{target}: {}", failed_without_record(o))),
                _ => ("hairspring/error", format!("{target}: {}", o.error.as_deref().unwrap_or("error"))),
            };
            json!({
                "ruleId": rule,
                "level": "error",
                "message": { "text": text },
                "locations": [{ "physicalLocation": { "artifactLocation": { "uri": "hairspring.toml" } } }]
            })
        })
        .collect();
    let doc = json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": { "driver": { "name": "hairspring", "rules": [
                { "id": "hairspring/violation", "shortDescription": { "text": "A property was violated" } },
                { "id": "hairspring/error", "shortDescription": { "text": "The run could not complete" } }
            ] } },
            "results": items
        }]
    });
    serde_json::to_string_pretty(&doc).expect("SARIF document serialises")
}
