//! Searching the kept output of a run's trials: what a hit says, a stable order across pages, and above all that an
//! answer of "nothing" always comes with what was not read.
mod common;
use common::fixture::paths_containing;
use common::*;
use hairspring_engine::trial_log::{ReportedVerdict, TrialReport};
use hairspring_props::AssertKind;
use hairspring_service::{
    OutputHitsPage, OutputLimits, OutputQuery, OutputSeedsPage, Service, ServiceConfig,
    ServiceError, MAX_NEEDLE_CHARS,
};
use hairspring_store::{NewTrial, TrialBatch, TrialVerdict, MAX_KEPT_BYTES_PER_RUN};
use serde_json::{json, Value};
use std::time::Duration;

use ReportedVerdict::{Inconclusive, Pass, Violation};

/// A finished run with one trial per entry, seeds from 10 up. `None` is a trial that kept no output.
fn run_of(trials: &[(ReportedVerdict, Option<Value>)], config: ServiceConfig) -> (Service, String) {
    let (svc, _store, engine) = setup();
    let svc = svc.with_config(config);
    let job = lease_with_budget(&svc, &engine, &local(), trials.len() as u64);
    let mut recorder = Recorder::new();
    let reports: Vec<TrialReport> = trials
        .iter()
        .enumerate()
        .map(|(i, (verdict, output))| {
            let falses = u64::from(*verdict == Violation);
            let p = props("b.x", AssertKind::Always, 1, falses);
            let mut r = recorder.trial(10 + i as u64, &p, *verdict, *verdict == Inconclusive);
            r.output = output.as_ref().map(Value::to_string);
            r
        })
        .collect();
    svc.ingest_trials(&job.job_id, &local(), &reports).unwrap();
    finish(&svc, &job, &local(), passed(trials.len() as u64, Some(1)));
    (svc, job.run_id)
}

fn small(trials: &[(ReportedVerdict, Option<Value>)]) -> (Service, String) {
    run_of(trials, ServiceConfig::default())
}

fn out(stdout: &str, stderr: &str) -> Option<Value> {
    Some(json!({ "stdout": stdout, "stderr": stderr }))
}

fn q(text: &str) -> OutputQuery {
    OutputQuery {
        text: Some(text.into()),
        ..OutputQuery::default()
    }
}

fn hits(svc: &Service, run: &str, query: &OutputQuery) -> OutputHitsPage {
    svc.output_hits(run, query).unwrap().expect("a run")
}

fn seeds(svc: &Service, run: &str, query: &OutputQuery) -> OutputSeedsPage {
    svc.output_seeds(run, query).unwrap().expect("a run")
}

fn places(page: &OutputHitsPage) -> Vec<(u64, &'static str, u64)> {
    page.hits
        .iter()
        .map(|h| (h.seq, h.stream, h.line))
        .collect()
}

#[test]
fn a_hit_names_its_trial_its_line_and_where_to_open_it() {
    let (svc, run) = small(&[
        (Pass, out("start\nall good\n", "")),
        (Violation, out("start\nlost update here\nend\n", "")),
    ]);
    let page = hits(&svc, &run, &q("lost"));
    assert_eq!(page.hits.len(), 1);
    let h = &page.hits[0];
    assert_eq!((h.seq, h.seed.as_str()), (1, "11"));
    assert_eq!((h.verdict, h.group), ("violation", "failed"));
    assert_eq!((h.stream, h.line, h.matches), ("stdout", 2, 1));
    assert_eq!(h.path, format!("/runs/{run}/trials/1?stream=stdout&line=2"));
    assert_eq!(
        (
            h.guest.before.as_str(),
            h.guest.matched.as_str(),
            h.guest.after.as_str()
        ),
        ("", "lost", " update here")
    );
    let around = |l: &[hairspring_service::OutputContextLine]| -> Vec<(u64, String)> {
        l.iter().map(|c| (c.line, c.text.clone())).collect()
    };
    assert_eq!(
        around(&h.guest.context_before),
        vec![(1, "start".to_string())]
    );
    assert_eq!(around(&h.guest.context_after), vec![(3, "end".to_string())]);
    assert_eq!(page.next_cursor, None);
    assert_eq!(page.stopped, None);
    assert_eq!((page.read.trials, page.read.searched), (2, 2));
}

#[test]
fn text_is_matched_as_plain_text_and_case_only_when_it_is_asked_to_be_ignored() {
    let (svc, run) = small(&[(
        Pass,
        out("Error: a.b\nerror: axb\nSTRASSE \u{c9}t\u{e9}\n", ""),
    )]);
    assert_eq!(places(&hits(&svc, &run, &q("a.b"))), [(0, "stdout", 1)]);
    assert_eq!(places(&hits(&svc, &run, &q("error"))), [(0, "stdout", 2)]);
    let folded = |t: &str| OutputQuery {
        ignore_case: Some("true".into()),
        ..q(t)
    };
    assert_eq!(
        places(&hits(&svc, &run, &folded("ERROR"))),
        [(0, "stdout", 1), (0, "stdout", 2)]
    );
    let page = hits(&svc, &run, &folded("\u{e9}T\u{c9}"));
    assert_eq!(page.hits[0].guest.matched, "\u{c9}t\u{e9}");
    assert_eq!(page.hits[0].guest.before, "STRASSE ");
}

#[test]
fn hits_come_in_one_fixed_order_and_pages_neither_repeat_nor_drop_any() {
    let (svc, run) = small(&[
        (Pass, out("x\nx x\nno\nx\n", "x\n")),
        (Violation, None),
        (Pass, out("no\n", "x\nx\n")),
        (Pass, out("no\n", "")),
        (Violation, out("x\n", "")),
    ]);
    let whole = hits(&svc, &run, &q("x"));
    let expected = vec![
        (0, "stdout", 1),
        (0, "stdout", 2),
        (0, "stdout", 4),
        (0, "stderr", 1),
        (2, "stderr", 1),
        (2, "stderr", 2),
        (4, "stdout", 1),
    ];
    assert_eq!(places(&whole), expected);
    assert_eq!(whole.hits[1].matches, 2);
    for limit in 1..=8 {
        let (mut got, mut cursor) = (Vec::new(), None);
        let (mut trials, mut not_kept, mut pages) = (0, 0, 0);
        loop {
            let page = hits(
                &svc,
                &run,
                &OutputQuery {
                    limit: Some(limit),
                    cursor,
                    ..q("x")
                },
            );
            got.extend(places(&page));
            trials += page.read.trials;
            not_kept += page.read.not_kept;
            pages += 1;
            assert!(pages < 20, "paging ends");
            assert_eq!(page.stopped.is_some(), page.next_cursor.is_some());
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        assert_eq!(got, expected, "limit {limit}");
        assert_eq!(
            (trials, not_kept),
            (5, 1),
            "each trial counts once, limit {limit}"
        );
    }
}

#[test]
fn verdict_stream_and_seed_filters_leave_out_everything_else() {
    let (svc, run) = small(&[
        (Pass, out("x\n", "x\n")),
        (Violation, out("x\n", "x\n")),
        (Violation, None),
    ]);
    let failed = OutputQuery {
        verdict: Some("violation".into()),
        stream: Some("stderr".into()),
        ..q("x")
    };
    let page = hits(&svc, &run, &failed);
    assert_eq!(places(&page), [(1, "stderr", 1)]);
    assert_eq!((page.read.trials, page.read.not_kept), (2, 1));
    let one = OutputQuery {
        seed: Some("10".into()),
        ..q("x")
    };
    assert_eq!(
        places(&hits(&svc, &run, &one)),
        [(0, "stdout", 1), (0, "stderr", 1)]
    );
}

#[test]
fn nothing_matched_always_comes_with_what_could_not_be_read() {
    let mut cut = out("a\nb\n", "").unwrap();
    cut["stdout_omitted_bytes"] = json!(4096);
    let (svc, run) = small(&[
        (Pass, None),
        (Pass, out("a\n", "")),
        (Violation, Some(cut)),
        // Exactly what is left of a longer stream when only its last 64 KiB are kept; the record does not say so.
        (Pass, out(&"y".repeat(64 * 1024), "")),
        (Pass, Some(json!({ "stdout": "a\n" }))),
    ]);
    let page = hits(&svc, &run, &q("absent"));
    assert!(page.hits.is_empty());
    assert_eq!(page.read.trials, 5);
    assert_eq!(page.read.searched, 1);
    assert_eq!(page.read.searched_in_part, 3);
    assert_eq!(page.read.not_kept, 1);

    let s = seeds(&svc, &run, &q("absent"));
    let said: Vec<_> = s.trials.iter().map(|t| (t.text, t.why)).collect();
    assert_eq!(
        said,
        [
            ("unknown", Some("not_kept")),
            ("absent", None),
            ("unknown", Some("cut")),
            ("unknown", Some("cut")),
            ("unknown", Some("stream_missing")),
        ]
    );
    // A stream that is not searched cannot make the answer uncertain.
    let only = OutputQuery {
        stream: Some("stdout".into()),
        ..q("absent")
    };
    let s = seeds(&svc, &run, &only);
    assert_eq!(s.trials[4].text, "absent");
}

#[test]
fn a_trial_over_the_runs_allowance_and_one_that_cannot_be_read_are_told_apart() {
    let (svc, run) = run_of(
        &[(Pass, out("a\n", "")), (Pass, out(&"x".repeat(500), ""))],
        ServiceConfig {
            kept_bytes_per_run: 100,
            ..ServiceConfig::default()
        },
    );
    let page = hits(&svc, &run, &q("x"));
    assert!(page.hits.is_empty());
    assert_eq!((page.read.searched, page.read.over_allowance), (1, 1));
    let s = seeds(&svc, &run, &q("x"));
    assert_eq!(
        (s.trials[1].text, s.trials[1].why),
        ("unknown", Some("over_allowance"))
    );
}

#[test]
fn seeds_are_split_by_whether_they_have_the_text_and_how_they_ended() {
    let mut cut = out("x\n", "").unwrap();
    cut["stdout_omitted_bytes"] = json!(1);
    let (svc, run) = small(&[
        (Violation, out("x\nx\n", "x\n")),
        (Violation, Some(cut)),
        (Pass, out("no\n", "")),
        (Pass, None),
        (Inconclusive, out("no\n", "x\n")),
    ]);
    let page = seeds(&svc, &run, &q("x"));
    let got: Vec<_> = page
        .trials
        .iter()
        .map(|t| (t.seed.as_str(), t.group, t.text, t.lines))
        .collect();
    assert_eq!(
        got,
        [
            ("10", "failed", "present", 3),
            ("11", "failed", "present", 1),
            ("12", "passed", "absent", 0),
            ("13", "passed", "unknown", 0),
            ("14", "other", "present", 1),
        ]
    );
    let first = page.trials[4].first.as_ref().unwrap();
    assert_eq!((first.stream, first.line), ("stderr", 1));
    assert!(page.trials[2].first.is_none());
    assert_eq!((page.run.trials_run, page.run.trials_stored), (5, 5));
    assert!(page.run.finished);
}

#[test]
fn seed_pages_follow_on_from_each_other() {
    let trials: Vec<_> = (0..7).map(|_| (Pass, out("x\n", ""))).collect();
    let (svc, run) = small(&trials);
    let (mut got, mut cursor) = (Vec::new(), None);
    loop {
        let page = seeds(
            &svc,
            &run,
            &OutputQuery {
                limit: Some(3),
                cursor,
                ..q("x")
            },
        );
        got.extend(page.trials.iter().map(|t| t.seq));
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(got, (0..7).collect::<Vec<u64>>());
}

#[test]
fn a_search_that_reaches_its_limit_says_so_and_goes_on_from_there() {
    let trials: Vec<_> = (0..4)
        .map(|i| (Pass, out(&format!("filler {i}\n").repeat(50), "")))
        .collect();
    for (limits, reason) in [
        (
            OutputLimits {
                bytes: 1,
                ..OutputLimits::default()
            },
            "bytes",
        ),
        (
            OutputLimits {
                time: Duration::ZERO,
                ..OutputLimits::default()
            },
            "time",
        ),
    ] {
        let (svc, run) = run_of(
            &trials,
            ServiceConfig {
                output_search: limits,
                ..ServiceConfig::default()
            },
        );
        let first = hits(&svc, &run, &q("absent"));
        assert!(first.hits.is_empty());
        assert_eq!(first.stopped, Some(reason));
        let (mut cursor, mut trials_read, mut requests) = (first.next_cursor, 1, 1);
        assert!(
            cursor.is_some(),
            "an answer of nothing is not the last word"
        );
        while cursor.is_some() {
            let page = hits(
                &svc,
                &run,
                &OutputQuery {
                    cursor,
                    ..q("absent")
                },
            );
            trials_read += page.read.trials;
            cursor = page.next_cursor;
            requests += 1;
            assert!(requests < 10, "every request reads at least one trial");
        }
        assert_eq!(trials_read, 4);
        assert_eq!(seeds(&svc, &run, &q("absent")).stopped, Some(reason));
    }
}

#[test]
fn hostile_output_stays_under_guest_bounded_and_without_control_characters() {
    let bomb = "<script>alert(1)</script>\u{1b}[31m\u{202e}\u{7}";
    let line = format!("{}needle{}\r", bomb.repeat(400), bomb.repeat(400));
    let (svc, run) = small(&[(Violation, out(&format!("{line}\n{line}\n{line}\n"), ""))]);
    let page = hits(&svc, &run, &q("needle"));
    let h = &page.hits[1];
    assert!(h.guest.before_cut && h.guest.after_cut);
    assert!(h.guest.context_before[0].cut);
    let json = serde_json::to_value(&page).unwrap();
    let text = json.to_string();
    assert!(text.len() < 40_000, "{} bytes", text.len());
    for bad in ["\\u001b", "\u{1b}", "\u{202e}", "\\u0007", "\\r"] {
        assert!(!text.contains(bad), "{bad:?}");
    }
    assert!(text.contains("\\\\u{1B}"), "the escape is shown as text");
    for path in paths_containing(&json, "<script>") {
        assert!(path.contains(".guest"), "{path}");
    }
}

#[test]
fn an_answer_stays_small_whatever_the_output_is() {
    // Every character is one the answer has to spell out, on many short lines.
    let line = format!("{}\n", "\u{202e}".repeat(150));
    let (svc, run) = small(&[(Pass, out(&format!("a{line}").repeat(200), ""))]);
    let mut cursor = None;
    let mut total = 0;
    loop {
        let page = hits(
            &svc,
            &run,
            &OutputQuery {
                limit: Some(200),
                context: Some("5".into()),
                cursor,
                ..q("a")
            },
        );
        total += page.hits.len();
        assert!(serde_json::to_string(&page).unwrap().len() < 1024 * 1024);
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(total, 200);
}

#[test]
fn parameters_out_of_shape_are_refused_without_being_repeated() {
    let (svc, run) = small(&[(Pass, out("a\n", ""))]);
    let long = "n".repeat(MAX_NEEDLE_CHARS + 1);
    let with = |f: &dyn Fn(&mut OutputQuery)| {
        let mut query = q("a");
        f(&mut query);
        query
    };
    let bad = [
        (with(&|x| x.text = None), "`q`"),
        (with(&|x| x.text = Some(String::new())), "`q`"),
        (with(&|x| x.text = Some(long.clone())), "`q`"),
        (with(&|x| x.text = Some("a\nb".into())), "`q`"),
        (with(&|x| x.text = Some("a\u{1b}[31m".into())), "`q`"),
        (
            with(&|x| x.ignore_case = Some("yes".into())),
            "`ignore_case`",
        ),
        (with(&|x| x.verdict = Some("../etc".into())), "`verdict`"),
        (with(&|x| x.stream = Some("../../x".into())), "`stream`"),
        (with(&|x| x.seed = Some("-1".into())), "`seed`"),
        (with(&|x| x.context = Some("6".into())), "`context`"),
        (with(&|x| x.context = Some("-1".into())), "`context`"),
        (with(&|x| x.cursor = Some("1-66-3".into())), "`cursor`"),
        (with(&|x| x.cursor = Some("x".into())), "`cursor`"),
        (with(&|x| x.cursor = Some("1-0-1-0".into())), "`cursor`"),
    ];
    for (query, name) in bad {
        match svc.output_hits(&run, &query) {
            Err(ServiceError::InvalidRequest(m)) => {
                assert_eq!(m, format!("{name} is not valid"))
            }
            other => panic!("{query:?}: {other:?}"),
        }
    }
    assert!(svc.output_hits("run_none", &q("a")).unwrap().is_none());
    assert!(svc.output_seeds("run_none", &q("a")).unwrap().is_none());
}

#[test]
fn a_run_whose_backend_keeps_no_output_says_that_about_every_trial() {
    let (svc, run) = small(&[(Pass, None), (Violation, None)]);
    let page = hits(&svc, &run, &q("a"));
    assert_eq!((page.read.trials, page.read.not_kept), (2, 2));
    assert_eq!(page.read.searched + page.read.searched_in_part, 0);
}

#[test]
fn a_run_that_is_still_going_says_so() {
    let (svc, _store, engine) = setup();
    let job = lease_with_budget(&svc, &engine, &local(), 3);
    let page = hits(&svc, &job.run_id, &q("a"));
    assert!(!page.run.finished);
    assert_eq!(page.run.trials_stored, 0);
}

/// Puts one more trial straight into the store, past the checks on what a worker sends. The records of a guest with
/// several services are read here before every version of those checks lets them in.
fn store_past_the_checks(
    trials: &[(ReportedVerdict, Option<Value>)],
    record: &[u8],
) -> (Service, String, u64) {
    let (svc, store, engine) = setup();
    let seq = trials.len() as u64;
    let job = lease_with_budget(&svc, &engine, &local(), seq + 1);
    let mut recorder = Recorder::new();
    let reports: Vec<TrialReport> = (0..=seq)
        .map(|i| {
            let p = props("b.x", AssertKind::Always, 1, 0);
            let mut r = recorder.trial(10 + i, &p, Pass, false);
            r.output = trials
                .get(i as usize)
                .and_then(|t| t.1.clone())
                .map(|v| v.to_string());
            r
        })
        .collect();
    let (last, first) = reports.split_last().unwrap();
    svc.ingest_trials(&job.job_id, &local(), first).unwrap();
    let trial = NewTrial {
        seq,
        seed: last.seed,
        verdict: TrialVerdict::Pass,
        reason: String::new(),
        exit_code: Some(0),
        signal: None,
        timed_out: false,
        degraded: false,
        perturbing: false,
        report_missing: false,
        rated: true,
        claimable: true,
        behaviour_hash: None,
        schedule_fp: None,
        syscalls: 0,
        work_ops: 0,
        elapsed_ms: 1,
        max_idx: None,
        digest: last.digest.clone(),
        detail: None,
        output: Some(record.to_vec()),
        kept_dropped: false,
        on_digest_cap: None,
    };
    let batch = TrialBatch {
        catalog: Vec::new(),
        trials: vec![trial],
        kept_bytes_cap: MAX_KEPT_BYTES_PER_RUN,
        digest_bytes_cap: u64::MAX,
    };
    store
        .ingest_trials(&job.job_id, &local(), true, &batch, 1)
        .unwrap();
    finish(&svc, &job, &local(), passed(seq + 1, Some(1)));
    (svc, job.run_id, seq)
}

fn bytes(record: &Value) -> Vec<u8> {
    record.to_string().into_bytes()
}

fn with_services() -> Value {
    json!({
        "stdout": "lost here\n", "stderr": "",
        "services": [
            { "name": "db", "stdout": "ready\n", "stderr": "a\nlost there\n" },
            { "name": "web\u{1b}[31m", "stdout": "lost\nlost\n", "stderr": "" },
        ],
    })
}

#[test]
fn the_streams_of_every_service_are_searched_and_each_line_says_which_it_is_from() {
    let (svc, run, _) = store_past_the_checks(&[], &bytes(&with_services()));
    let page = hits(&svc, &run, &q("lost"));
    let said: Vec<_> = page
        .hits
        .iter()
        .map(|h| (h.service, h.guest.service.as_deref(), h.stream, h.line))
        .collect();
    assert_eq!(
        said,
        [
            (None, None, "stdout", 1),
            (Some(1), Some("db"), "stderr", 2),
            (Some(2), Some("web\\u{1B}[31m"), "stdout", 1),
            (Some(2), Some("web\\u{1B}[31m"), "stdout", 2),
        ]
    );
    assert_eq!(
        page.hits[1].path,
        format!("/runs/{run}/trials/0?stream=stderr&line=2&service=1")
    );
    let v = serde_json::to_value(&page).unwrap();
    assert!(v["hits"][0].get("service").is_none(), "as without services");
    assert!(v["hits"][0]["guest"].get("service").is_none());
    assert_eq!((page.read.searched, page.next_cursor), (1, None));

    let trial = &seeds(&svc, &run, &q("ready")).trials[0];
    let first = trial.first.as_ref().unwrap();
    assert_eq!((trial.text, first.service), ("present", Some(1)));
    assert_eq!(first.guest.as_ref().unwrap().service, "db");
}

#[test]
fn pages_of_one_line_go_through_the_services_once_and_in_order() {
    let (svc, run, _) =
        store_past_the_checks(&[(Pass, out("lost\n", "lost\n"))], &bytes(&with_services()));
    let mut query = q("lost");
    let whole = hits(&svc, &run, &query);
    query.limit = Some(1);
    let mut said = Vec::new();
    loop {
        let page = hits(&svc, &run, &query);
        said.extend(page.hits.iter().map(|h| h.path.clone()));
        query.cursor = page.next_cursor;
        if query.cursor.is_none() {
            break;
        }
    }
    let all: Vec<_> = whole.hits.iter().map(|h| h.path.clone()).collect();
    assert_eq!((said.len(), &said), (6, &all));
}

#[test]
fn output_lost_before_the_host_had_it_is_never_taken_for_absent() {
    let note = "[... some of this trial's output was lost, here or before ...]\n";
    let lost = json!({ "stdout": format!("a\n{note}"), "stderr": note, "incomplete": true });
    let in_service = json!({
        "stdout": "a\n", "stderr": "",
        "services": [{ "name": "db", "stdout": note, "stderr": note, "incomplete": true }],
    });
    for record in [lost, in_service] {
        let (svc, run, _) = store_past_the_checks(&[], &bytes(&record));
        // The words of the note itself are not the program's.
        for text in ["zzz", "was lost"] {
            let page = seeds(&svc, &run, &q(text));
            let t = &page.trials[0];
            assert_eq!((t.text, t.why, t.lines), ("unknown", Some("lost"), 0));
            assert_eq!((page.read.searched, page.read.searched_in_part), (0, 1));
            assert!(hits(&svc, &run, &q(text)).hits.is_empty());
        }
        assert_eq!(seeds(&svc, &run, &q("a")).trials[0].text, "present");
    }
}

#[test]
fn the_output_of_a_service_is_served_by_its_number() {
    let (svc, run, seq) = store_past_the_checks(&[], &bytes(&with_services()));
    let text = |service, stream| {
        svc.trial_service_output(&run, seq, service, stream)
            .unwrap()
    };
    assert_eq!(text(0, "stdout").as_deref(), Some("lost here\n"));
    assert_eq!(text(1, "stderr").as_deref(), Some("a\nlost there\n"));
    assert_eq!(text(2, "stderr").as_deref(), Some(""));
    assert_eq!(text(3, "stdout"), None);
    let d = svc.trial_detail(&run, seq).unwrap().unwrap();
    let said: Vec<_> = d
        .output_services
        .iter()
        .map(|s| (s.service, s.guest.name.as_str(), s.output_incomplete))
        .collect();
    assert_eq!(said, [(1, "db", false), (2, "web\u{1b}[31m", false)]);
}

#[test]
fn a_trial_without_the_new_keys_is_answered_without_them() {
    let (svc, run) = small(&[(Pass, out("a\n", ""))]);
    let v = serde_json::to_value(svc.trial_detail(&run, 0).unwrap().unwrap()).unwrap();
    assert!(v.get("output_services").is_none() && v.get("output_incomplete").is_none());
    let place = serde_json::to_value(&seeds(&svc, &run, &q("a")).trials[0].first).unwrap();
    assert_eq!(place.as_object().unwrap().len(), 3, "{place}");
}

#[test]
fn the_note_where_a_stream_was_cut_is_not_something_the_program_said() {
    let text = "a\n[... 5 bytes omitted ...]\nb\n[... 6 bytes omitted ...]\n";
    let mut cut = out(text, "").unwrap();
    cut["stdout_omitted_bytes"] = json!(5);
    let (svc, run) = small(&[(Pass, Some(cut)), (Pass, out(text, ""))]);
    let found = places(&hits(&svc, &run, &q("omitted")));
    assert_eq!(
        found,
        [(0, "stdout", 4), (1, "stdout", 2), (1, "stdout", 4)]
    );
    let page = seeds(&svc, &run, &q("5 bytes"));
    let said: Vec<_> = page.trials.iter().map(|t| (t.text, t.why)).collect();
    assert_eq!(said, [("unknown", Some("cut")), ("present", None)]);
}

#[test]
fn a_stored_record_that_cannot_be_read_is_not_told_as_one_that_was_never_kept() {
    for record in [&b"not json"[..], b"[]", b"\xff"] {
        let (svc, run, _) = store_past_the_checks(&[], record);
        let page = seeds(&svc, &run, &q("a"));
        assert_eq!(page.trials[0].why, Some("unreadable"));
        assert_eq!((page.read.unreadable, page.read.not_kept), (1, 0));
        assert_eq!(page.unread, Some("output_not_read"));
        assert_eq!(hits(&svc, &run, &q("a")).read.unreadable, 1);
    }
}

#[test]
fn a_run_that_ended_early_is_never_read_in_full() {
    for cancel in [false, true] {
        let (svc, _store, engine) = setup();
        let job = lease_with_budget(&svc, &engine, &local(), 1000);
        let mut recorder = Recorder::new();
        let p = props("b.x", AssertKind::Always, 1, 0);
        let mut r = recorder.trial(10, &p, Pass, false);
        r.output = out("a\n", "").map(|v| v.to_string());
        svc.ingest_trials(&job.job_id, &local(), &[r]).unwrap();
        if cancel {
            svc.cancel_run(&job.run_id).unwrap();
        } else {
            svc.fail(&job.job_id, &local(), "the host went away")
                .unwrap();
            while let Some(again) = svc.lease(&local()).unwrap() {
                svc.fail(&again.job_id, &local(), "the host went away")
                    .unwrap();
            }
        }
        let page = seeds(&svc, &job.run_id, &q("zzz"));
        let reason = if cancel {
            "cancelled"
        } else {
            "ended_in_error"
        };
        assert_eq!((page.run.finished, page.unread), (true, Some(reason)));
        assert_eq!(page.read.searched, page.read.trials);
    }
}

#[test]
fn a_tab_can_be_searched_for_as_it_is_and_as_an_answer_shows_it() {
    let (svc, run) = small(&[(Pass, out("end\ttab\n", ""))]);
    let shown = &hits(&svc, &run, &q("end")).hits[0].guest;
    let copied = format!("{}{}", shown.matched, shown.after);
    assert_eq!(copied, "end\\u{9}tab");
    for text in [copied.as_str(), "d\tt"] {
        assert_eq!(places(&hits(&svc, &run, &q(text))), [(0, "stdout", 1)]);
    }
}
