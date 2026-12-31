//! Failing trials of a stored run put together by what failed, and the lines that no passing trial printed.
mod common;
use common::*;
use hairspring_engine::trial_log::{ReportedVerdict, TrialReport};
use hairspring_props::AssertKind::Always;
use hairspring_service::{BugLimits, RunBugs, Service};

fn output(stdout: &str, stderr: &str) -> Option<String> {
    Some(serde_json::json!({ "stdout": stdout, "stderr": stderr }).to_string())
}

fn plain(seq: u64, verdict: ReportedVerdict, reason: &str, output: Option<String>) -> TrialReport {
    TrialReport {
        output,
        ..TrialReport::without_events(seq, 1 + seq, verdict, reason, 1)
    }
}

/// Stores `trials` as the rows of a running sweep.
fn stored(trials: &[TrialReport]) -> (Service, String) {
    let (svc, _, engine) = setup();
    let job = lease_sweep(&svc, &engine, &local(), trials.len() as u64);
    svc.ingest_trials(&job.job_id, &local(), trials).unwrap();
    (svc, job.run_id)
}

fn bugs(trials: &[TrialReport]) -> RunBugs {
    let (svc, run) = stored(trials);
    svc.run_bugs(&run, BugLimits::default()).unwrap().unwrap()
}

fn seeds(b: &RunBugs) -> Vec<Vec<&str>> {
    b.groups
        .iter()
        .map(|g| g.seeds.iter().map(String::as_str).collect())
        .collect()
}

use ReportedVerdict::{Inconclusive, Infra, Pass, Violation};

#[test]
fn an_unknown_run_has_no_answer_and_a_run_with_no_failure_has_no_group() {
    let (svc, run) = stored(&[plain(0, Pass, "", None)]);
    assert!(svc
        .run_bugs("run_0000000000000000", BugLimits::default())
        .unwrap()
        .is_none());
    let b = svc.run_bugs(&run, BugLimits::default()).unwrap().unwrap();
    assert!(b.groups.is_empty());
    assert_eq!((b.trials, b.failing.trials, b.passing.trials), (1, 0, 1));
    assert!(b.whole);
}

#[test]
fn failures_are_grouped_by_the_property_that_failed_while_the_run_goes_on() {
    let mut rec = Recorder::new();
    let trials: Vec<_> = (0..6u64)
        .map(|i| {
            let (a, b) = (u64::from(i == 1 || i == 4), u64::from(i == 3));
            let p = props_multi(&[
                ("a.id", Always, "m", 4 - a, a),
                ("b.id", Always, "m", 4 - b, b),
            ]);
            let verdict = if a + b > 0 { Violation } else { Pass };
            rec.trial(1 + i, &p, verdict, false)
        })
        .collect();
    let b = bugs(&trials);
    assert_eq!(seeds(&b), [vec!["2", "5"], vec!["4"]]);
    assert_eq!(b.groups[0].guest.failed, ["property a.id"]);
    assert_eq!((b.groups[0].trials, b.groups[0].first_seq), (2, 1));
    assert!(!b.finished, "the job is still leased");
}

#[test]
fn a_crash_is_told_apart_by_what_only_failing_trials_printed() {
    let crash = |seq, text: &str| plain(seq, Violation, "exit code 1", output("started 3\n", text));
    let b = bugs(&[
        plain(0, Pass, "", output("started 1\nERROR retry 1\n", "")),
        crash(1, "ERROR retry 4\nERROR stock is -1\n"),
        crash(2, "ERROR no such order 5\n"),
        crash(3, "ERROR stock is -7\n"),
    ]);
    assert_eq!(seeds(&b), [vec!["2", "4"], vec!["3"]]);
    let g = &b.groups[0];
    assert_eq!(g.guest.new_lines[0].text, "ERROR stock is -1");
    assert_eq!((g.guest.new_lines[0].trials, g.outputs_read), (2, 2));
    assert_eq!((b.passing.trials, b.passing.outputs_read), (1, 1));
}

#[test]
fn trials_with_no_answer_are_counted_and_never_grouped() {
    let b = bugs(&[
        plain(0, Inconclusive, "timed out", output("ERROR x\n", "")),
        plain(1, Infra, "host", None),
        plain(2, Violation, "boom", None),
    ]);
    assert_eq!((b.no_answer, b.failing.trials, b.groups.len()), (2, 1, 1));
    assert_eq!((b.failing.outputs_read, b.passing.outputs_read), (0, 0));
}

#[test]
fn a_line_cut_in_half_is_not_a_new_line() {
    // What a bounded capture keeps of a long stream: its two ends, and a note between them.
    let cut = |seq, verdict, reason: &str, head: &str, tail: &str| {
        let text = format!("{head}\n[... 900 bytes omitted ...]\n{tail}\n");
        plain(
            seq,
            verdict,
            reason,
            Some(
                serde_json::json!({ "stdout": text, "stderr": "", "stdout_omitted_bytes": 900 })
                    .to_string(),
            ),
        )
    };
    let b = bugs(&[
        plain(0, Pass, "", output("started\n", "")),
        cut(
            1,
            Violation,
            "boom",
            "started\nERROR hal",
            "f a line\nwhole new line",
        ),
        cut(2, Pass, "", "started", "x"),
    ]);
    let lines: Vec<_> = b.groups[0]
        .guest
        .new_lines
        .iter()
        .map(|l| l.text.as_str())
        .collect();
    assert_eq!(lines, ["whole new line"]);
    assert_eq!((b.failing.outputs_cut, b.passing.outputs_cut), (1, 1));
}

#[test]
fn a_limit_on_what_is_read_is_kept_to_and_said() {
    let long = "x y z\n".repeat(200);
    let trials: Vec<_> = (0..10)
        .map(|i| {
            plain(
                i,
                if i == 9 { Violation } else { Pass },
                "boom",
                output(&long, ""),
            )
        })
        .collect();
    let (svc, run) = stored(&trials);
    let limits = BugLimits {
        passing_bytes: 3000,
        failing_bytes: 3000,
    };
    let b = svc.run_bugs(&run, limits).unwrap().unwrap();
    assert!(!b.whole);
    assert!(b.passing.outputs_read < 9, "{}", b.passing.outputs_read);
    assert_eq!(b.groups.len(), 1, "a failure is counted whatever was read");
}

#[test]
fn guest_text_is_only_under_guest_and_is_fit_to_print() {
    let b = bugs(&[
        plain(0, Pass, "", output("ok\n", "")),
        plain(
            1,
            Violation,
            "HOSTILE one",
            output("HOSTILE \u{1b}[31mtwo\u{202e}\n", ""),
        ),
    ]);
    let mut v = serde_json::to_value(&b).unwrap();
    for g in v["groups"].as_array_mut().unwrap() {
        let guest = g
            .as_object_mut()
            .unwrap()
            .remove("guest")
            .unwrap()
            .to_string();
        assert!(
            guest.contains("HOSTILE") && !guest.contains("u001b") && !guest.contains('\u{202e}')
        );
    }
    assert!(!v.to_string().contains("HOSTILE"), "{v}");
}
