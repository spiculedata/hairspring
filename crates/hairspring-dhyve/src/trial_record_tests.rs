//! What a trial's record keeps, with the rates switched off (as shipped) and on.
use super::*;
use crate::runlog::LogEnd;
use crate::serial::parse;
use crate::user_judge::judge_user_log;
use hairspring_engine::kept_output::{
    CUT_AT_KEY, INCOMPLETE_KEY, INCOMPLETE_NOTE, OUTPUT_STREAM_BYTES,
};
use hairspring_engine::verdict::Verdict;
use serde_json::Value;

const HELLO: &str = r#"{"v":1,"kind":"hello","sdk":"c","sdk_version":"0.1.0","proc":"p1","catalog_hash":"x","signal_handlers":false}"#;
const END: &str = r#"{"v":1,"kind":"end","proc":"p1","reason":"exit","status":0,"sites":1,"evals":1,"dropped":0,"threads":0}"#;

/// The framed event lines of a program with one property, `kind` at `id`.
fn events(id: &str, kind: &str, trues: u64, falses: u64) -> String {
    let must_hit = kind != "unreachable";
    let catalog = format!(
        r#"{{"v":1,"kind":"catalog","proc":"p1","id":"{id}","type":"{kind}","must_hit":{must_hit}}}"#
    );
    let assert = format!(
        r#"{{"v":1,"kind":"assert","proc":"p1","id":"{id}","hits":{},"trues":{trues},"falses":{falses},"first_false":null,"first_true":null}}"#,
        trues + falses
    );
    let mut lines = vec![HELLO, &catalog];
    if trues + falses > 0 {
        lines.push(&assert);
    }
    lines.push(END);
    lines
        .iter()
        .map(|l| format!("E HAIRSPRING_EVENT {l}\n"))
        .collect()
}

fn judged(code: i32) -> Judged {
    Judged {
        verdict: Verdict::Pass,
        exit_code: Some(code),
        signal: None,
        started: true,
    }
}

fn row_of(
    records: &mut Records,
    seq: u64,
    seed: u64,
    verdict: ReportedVerdict,
    console: &str,
) -> TrialReport {
    let serial = parse(console.as_bytes(), false);
    let judged = judged(0);
    let evidence = Evidence {
        judged: &judged,
        serial: Some(&serial),
        framed: true,
        project: None,
    };
    records.row(seq, seed, verdict, "", 5, &evidence)
}

#[test]
fn a_compose_project_keeps_the_test_at_the_top_and_the_other_services_by_name() {
    let console = "HS_SVC 0 db\nO0 before the save\nHS_READY\nHS_JOB 1 rc=0\nHS_SVC 2 check\n\
        O0 a row\nE0+ a long\nE0  line\nO2 paid\nE2 slow\nO1 lost\nHS_CUT 1\nHS_SVC_END 0 1\nHS_EXIT 0 0\n";
    let mut project = crate::compose_judge::tests::shop();
    let serial = parse(console.as_bytes(), false);
    let evidence = Evidence {
        judged: &judged(0),
        serial: Some(&serial),
        framed: false,
        project: Some(&project),
    };
    let row = Records::default().row(0, 7, ReportedVerdict::Violation, "", 5, &evidence);
    let v = output(&row);
    assert_eq!(
        (&v["stdout"], &v["stderr"]),
        (&"paid\n".into(), &"slow\n".into())
    );
    assert!(v.get(INCOMPLETE_KEY).is_none());
    let services = v["services"].as_array().unwrap();
    assert_eq!(services.len(), 2);
    assert_eq!(
        services[0],
        serde_json::json!({"name": "db", "stdout": "a row\n", "stderr": "a long line\n"})
    );
    assert_eq!(services[1]["name"], "web");
    assert_eq!(
        v["ends"],
        serde_json::json!([{"name": "db", "code": 1}, {"name": "check", "code": 0}])
    );
    assert_eq!(services[1][INCOMPLETE_KEY], true);

    assert!(
        services[1].get(CUT_AT_KEY).is_none(),
        "an older guest does not say when"
    );
    let console =
        "HS_JOB 1 rc=0\nHS_SVC 2 check\nHS_EVENT 1 50 start 2 -\nO1 a\nHS_CUT 1 70\nHS_EXIT 0 0\n";
    let serial = parse(console.as_bytes(), false);
    let evidence = Evidence {
        serial: Some(&serial),
        ..evidence
    };
    // Of the passes that no other rule keeps, the first with a cut log are kept, so that a page can show it.
    let v = output(&Records::default().row(5000, 7, PASS, "", 5, &evidence));
    assert_eq!(
        (
            &v["services"][1][CUT_AT_KEY],
            &v["services"][1][INCOMPLETE_KEY]
        ),
        (&20.into(), &true.into())
    );
    assert!(v["services"][0].get(CUT_AT_KEY).is_none() && v.get(INCOMPLETE_KEY).is_none());

    project.is_job[1] = true;
    let ends = |console: &str| {
        let serial = parse(console.as_bytes(), false);
        let exit = serial.exit.unwrap();
        let judged = Judged {
            exit_code: exit.code,
            signal: exit.signal,
            ..judged(0)
        };
        let evidence = Evidence {
            judged: &judged,
            serial: Some(&serial),
            framed: false,
            project: Some(&project),
        };
        output(&Records::default().row(0, 7, PASS, "", 5, &evidence))["ends"].clone()
    };
    assert_eq!(
        ends("HS_JOB 1 rc=0\nHS_EXIT 0 9\n"),
        serde_json::json!([{"name": "web", "code": 0}, {"name": "check", "signal": 9}])
    );
    let broken = ends("HS_JOB 1 rc=0\nO0 half \\q\nHS_EXIT 0 0\n");
    assert!(broken.is_null(), "an end may be missing: {broken}");
    let absurd = ends("HS_JOB 1 rc=0\nHS_SVC_END 0 256\nHS_EXIT 0 0\n");
    assert!(absurd.is_null(), "no program ends with that: {absurd}");
}

#[test]
fn a_compose_project_keeps_in_which_order_output_and_events_came() {
    let project = crate::compose_judge::tests::shop();
    let order = |console: &str| {
        let serial = parse(console.as_bytes(), false);
        let evidence = Evidence {
            judged: &judged(0),
            serial: Some(&serial),
            framed: false,
            project: Some(&project),
        };
        let v = output(&Records::default().row(0, 7, PASS, "", 5, &evidence));
        let of_record = hairspring_engine::kept_order::of_record(&v);
        assert!(of_record.is_some(), "its own reader takes it: {v}");
        v["order"].clone()
    };
    // The test is the record's 0, db its 1 and web its 2. A long line stands where it ends, and an SDK event is not output.
    let console = "HS_SVC 0 db\nO0 before the save\nHS_READY\nO1 idle\nHS_JOB 1 rc=0\nHS_SVC 2 check\nHS_EVENT 1 50 start 2 -\n\
        O0+ a long\nO2 paid\nO0  line\nE2 HAIRSPRING_EVENT {}\nE2 slow\nHS_EVENT 2 60 stop 0 on:1\nHS_EVENT 3 70 start 0 off:1\nO0 up\nO0 again\nHS_EXIT 0 0\n";
    assert_eq!(
        order(console),
        serde_json::json!([4, 1, -1, 1, 0, 1, 2, 1, 1, 1, -1, 2, 2, 2])
    );
    // An event that is missing ends the list of events, here as in the record, and every line has its place still.
    let gap = "HS_JOB 1 rc=0\nHS_EVENT 1 50 start 2 -\nO0 a\nHS_EVENT 3 60 stop 0 on:1\nO1 b\nHS_EVENT 2 70 start 0 off:1\nO0 x\\x0ay\nHS_EXIT 0 0\n";
    assert_eq!(order(gap), serde_json::json!([-1, 1, 2, 1, 4, 1, 2, 2]));
}

#[test]
fn the_ends_never_say_more_than_the_judge_believed() {
    let project = crate::compose_judge::tests::shop();
    let test_ended = serde_json::json!([{"name": "check", "code": 3}]);
    let web_ended = serde_json::json!([{"name": "web", "code": 1}]);
    const START: &str = "HS_JOB 1 rc=0\nHS_SVC 2 check\n";
    for (what, trial, is_over_time, end, says) in [
        (
            "an exit that is believed",
            "HS_EXIT 3 0\n",
            false,
            LogEnd::Exit(3),
            test_ended,
        ),
        (
            "no time left and no exit",
            "HS_SVC_END 1 1\n",
            true,
            LogEnd::Unchecked,
            web_ended,
        ),
        (
            "no time left",
            "HS_EXIT 0 0\n",
            true,
            LogEnd::Unchecked,
            Value::Null,
        ),
        (
            "the VM ended in another way",
            "HS_SVC_END 0 1\nHS_EXIT 0 0\n",
            false,
            LogEnd::Exit(1),
            Value::Null,
        ),
        (
            "two exits",
            "HS_EXIT 0 0\nHS_EXIT 0 0\n",
            false,
            LogEnd::Exit(0),
            Value::Null,
        ),
        (
            "no branches left",
            "HS_EXIT 0 0\n",
            false,
            LogEnd::BranchLimit,
            Value::Null,
        ),
    ] {
        let serial = parse(format!("{START}{trial}").as_bytes(), false);
        let judged = project
            .judge_log(&serial, is_over_time, end, 30, 7)
            .unwrap();
        let evidence = Evidence {
            judged: &judged,
            serial: Some(&serial),
            framed: false,
            project: Some(&project),
        };
        let row = Records::default().row(0, 7, ReportedVerdict::Violation, "", 5, &evidence);
        assert_eq!(output(&row)["ends"], says, "{what}: {judged:?}");
    }
    for (what, console, is_cut) in [
        (
            "no job line",
            "HS_SVC 2 check\nHS_EXIT 0 0\n".to_string(),
            false,
        ),
        ("cut", format!("{START}HS_EXIT 0 0\n"), true),
        (
            "a gap in the events",
            format!("{START}HS_EVENT 2 5 healthy 0 -\nHS_EXIT 0 0\n"),
            false,
        ),
        (
            "two codes for one end",
            format!("{START}HS_SVC_END 0 1\nHS_EVENT 1 5 end 0 2\nHS_EXIT 0 0\n"),
            false,
        ),
    ] {
        let serial = parse(console.as_bytes(), is_cut);
        let evidence = Evidence {
            judged: &judged(0),
            serial: Some(&serial),
            framed: false,
            project: Some(&project),
        };
        let row = Records::default().row(0, 7, PASS, "", 5, &evidence);
        assert!(output(&row)["ends"].is_null(), "{what}");
    }
}

fn output(row: &TrialReport) -> Value {
    serde_json::from_str(row.output.as_ref().expect("output is kept")).unwrap()
}

fn digest(row: &TrialReport) -> TrialDigest {
    TrialDigest::decode(&row.digest).unwrap()
}

const PASS: ReportedVerdict = ReportedVerdict::Pass;

#[test]
fn a_record_holds_the_exit_the_two_streams_and_the_properties() {
    let console = format!(
        "HS_JOB 1 rc=0\nO one\\x09tab\nE oops\n{}O two\nHS_EXIT 0 0\n",
        events("a.id", "always", 3, 0)
    );
    let row = row_of(&mut Records::default(), 0, 7, PASS, &console);
    assert_eq!((row.exit_code, row.signal), (Some(0), None));
    let v = output(&row);
    assert_eq!(v["stdout"], "one\ttab\ntwo\n");
    assert_eq!(v["stderr"], "oops\n", "the event lines are not output");
    assert!(v.get(INCOMPLETE_KEY).is_none());
    let detail = TrialRecord::decode(row.detail.unwrap().as_bytes()).unwrap();
    assert_eq!(detail.props.properties[0].id, "a.id");
    assert_eq!(detail.props.properties[0].trues, 3);
}

#[test]
fn as_shipped_the_trial_counts_in_no_rate_and_its_digest_is_the_one_it_always_had() {
    let console = events("a.id", "always", 2, 1);
    let row = row_of(
        &mut Records::default(),
        0,
        7,
        ReportedVerdict::Violation,
        &console,
    );
    let before = TrialReport::without_events(0, 7, ReportedVerdict::Violation, "", 5);
    assert_eq!(row.digest, before.digest);
    assert!(digest(&row).flags.excluded && row.catalog.is_empty());
    assert!(row.detail.is_some(), "what failed is in the detail");
}

#[test]
fn a_program_without_an_sdk_has_output_and_no_detail() {
    for in_rates in [false, true] {
        let row = row_of(&mut Records::new(in_rates), 0, 7, PASS, "O hello\n");
        assert_eq!(output(&row)["stdout"], "hello\n");
        assert_eq!(row.detail, None);
        assert!(digest(&row).flags.excluded, "there is nothing to count");
    }
}

#[test]
fn switched_on_the_digests_and_the_catalogue_fold_to_the_runs_properties() {
    let mut records = Records::new(true);
    let good = events("a.id", "always", 3, 0);
    let bad = events("a.id", "always", 2, 1);
    let rows = vec![
        row_of(&mut records, 0, 7, PASS, &good),
        row_of(&mut records, 1, 8, ReportedVerdict::Violation, &bad),
        row_of(&mut records, 2, 9, PASS, &good),
    ];
    assert_eq!(rows[0].catalog.len(), 1);
    assert!(rows[1].catalog.is_empty(), "the id is known by then");
    assert!(rows.iter().all(|r| !digest(r).flags.excluded));
    let outcome = with_properties(RunOutcome::passed(3, 3, 1).with_trial_log(rows));
    assert_eq!(outcome.properties.len(), 1);
    assert_eq!(outcome.properties[0].id, "a.id");
    assert_eq!(outcome.properties[0].status, PropertyStatus::Violation);
    assert_eq!(outcome.property_run.unwrap().trials, 3);
}

#[test]
fn a_property_never_met_is_unmet_only_when_the_run_finished() {
    let never = events("rare", "sometimes", 0, 4);
    let status = |outcome: RunOutcome| {
        let rows = vec![row_of(&mut Records::new(true), 0, 7, PASS, &never)];
        with_properties(outcome.with_trial_log(rows)).properties[0].status
    };
    assert_eq!(status(RunOutcome::passed(1, 1, 1)), PropertyStatus::Unmet);
    assert_eq!(
        status(RunOutcome::error("stopped")),
        PropertyStatus::Unrated
    );
}

#[test]
fn switched_on_a_trial_that_gave_no_answer_is_not_rated() {
    let console = events("a.id", "always", 3, 0);
    let flags = |verdict| digest(&row_of(&mut Records::new(true), 0, 7, verdict, &console)).flags;
    assert!(flags(ReportedVerdict::Inconclusive).inconclusive);
    assert!(flags(ReportedVerdict::Unusable).degraded);
    assert!(flags(ReportedVerdict::Infra).excluded);
}

#[test]
fn an_outcome_whose_trials_count_nothing_is_left_as_it_was() {
    let rows = vec![row_of(
        &mut Records::default(),
        0,
        7,
        PASS,
        &events("a.id", "always", 3, 0),
    )];
    let outcome = with_properties(RunOutcome::passed(1, 1, 1).with_trial_log(rows));
    assert!(outcome.properties.is_empty() && outcome.property_run.is_none());
}

#[test]
fn output_that_was_lost_is_said_whatever_lost_it() {
    let records = &mut Records::default();
    let cut = "O a\nHS_CUT\nHS_EXIT 0 0\n";
    let bad_escape = "O a\\q\nHS_EXIT 0 0\n";
    let never_ended = "O+ a\n";
    for console in [cut, bad_escape, never_ended] {
        let v = output(&row_of(records, 0, 7, ReportedVerdict::Unusable, console));
        assert_eq!(v[INCOMPLETE_KEY], true, "{console}");
        assert!(v["stdout"].as_str().unwrap().contains(INCOMPLETE_NOTE));
    }
    let printed_by_the_program = "O HS_CUT\nHS_EXIT 0 0\n";
    let v = output(&row_of(records, 0, 7, PASS, printed_by_the_program));
    assert_eq!(v["stdout"], "HS_CUT\n");
    assert!(v.get(INCOMPLETE_KEY).is_none());
}

#[test]
fn the_most_a_guest_sends_keeps_its_first_and_last_lines() {
    let middle: String = (0..9000)
        .map(|i| format!("O line {i} {}\n", "x".repeat(50)))
        .collect();
    let console = format!("O FIRST\n{middle}O LAST: the reason it failed\nHS_EXIT 1 0\n");
    let row = row_of(
        &mut Records::default(),
        400,
        7,
        ReportedVerdict::Violation,
        &console,
    );
    let v = output(&row);
    let text = v["stdout"].as_str().unwrap();
    assert!(text.starts_with("FIRST\n") && text.ends_with("LAST: the reason it failed\n"));
    assert!(text.len() < OUTPUT_STREAM_BYTES + 100);
    assert!(v["stdout_omitted_bytes"].as_u64().unwrap() > 400_000);
}

#[test]
fn only_some_passing_trials_keep_their_output() {
    let records = &mut Records::default();
    let row = row_of(records, 32, 7, PASS, "O a\n");
    assert!(row.output.is_none() && row.detail.is_none());
    assert_eq!(row.exit_code, Some(0), "how it ended is always there");
    assert!(row_of(records, 32, 300, PASS, "O a\n").output.is_some());
}

#[test]
fn passes_with_a_cut_log_leave_the_runs_allowance_to_a_late_finding() {
    let project = crate::compose_judge::tests::shop();
    let noise = format!("O1 {}\n", "x".repeat(999)).repeat(16);
    let console = format!(
        "HS_JOB 1 rc=0\nHS_SVC 2 check\nHS_EVENT 1 50 start 2 -\n{noise}HS_CUT 1 70\nHS_EXIT 0 0\n"
    );
    let serial = parse(console.as_bytes(), false);
    let evidence = Evidence {
        judged: &judged(0),
        serial: Some(&serial),
        framed: false,
        project: Some(&project),
    };
    let mut records = Records::default();
    let mut row = |seq: u64, verdict| records.row(seq, 100 * seq + 7, verdict, "", 5, &evidence);
    let size = row(0, PASS).output.unwrap().len() as u64;
    let trials = MAX_KEPT_BYTES_IN_MEMORY / size + 100;
    let kept = (40..40 + trials).filter(|seq| row(*seq, PASS).output.is_some());
    assert_eq!(kept.count(), 5);
    let finding = row(trials + 40, ReportedVerdict::Violation);
    assert!(finding.output.is_some() && !finding.kept_dropped);
}

#[test]
fn past_the_runs_allowance_a_record_loses_its_output_and_nothing_else() {
    let mut records = Records {
        kept_bytes: MAX_KEPT_BYTES_IN_MEMORY,
        ..Records::default()
    };
    let row = row_of(&mut records, 0, 7, ReportedVerdict::Violation, "O a\n");
    assert!(row.output.is_none() && row.detail.is_none());
    assert_eq!(row.verdict, ReportedVerdict::Violation);
    assert!(row.kept_dropped, "it is said that there was something");
    let nothing_to_keep = row_of(&mut records, 40, 7, PASS, "O a\n");
    assert!(!nothing_to_keep.kept_dropped);
}

#[test]
fn a_console_without_frames_is_kept_as_it_is() {
    let console = format!("HS_JOB 1 rc=0\nHAIRSPRING_EVENT {HELLO}\nO not a frame\nHS_EXIT 0 0\n");
    let serial = parse(console.as_bytes(), true);
    let judged = judged(0);
    let evidence = Evidence {
        judged: &judged,
        serial: Some(&serial),
        framed: false,
        project: None,
    };
    let row = Records::default().row(0, 7, PASS, "", 5, &evidence);
    let v = output(&row);
    let want = format!("HS_JOB 1 rc=0\nO not a frame\nHS_EXIT 0 0\n{INCOMPLETE_NOTE}\n");
    assert_eq!(v["stdout"], want);
    assert_eq!(
        v[INCOMPLETE_KEY], true,
        "the console was longer than was read"
    );
}

#[test]
fn a_trial_with_no_console_has_its_verdict_only() {
    let judged = judged(0);
    let evidence = Evidence {
        judged: &judged,
        serial: None,
        framed: true,
        project: None,
    };
    let row = Records::default().row(0, 7, ReportedVerdict::Infra, "no", 5, &evidence);
    assert!(row.output.is_none() && row.detail.is_none());
    assert_eq!(row.reason, "no");
}

/// How each service stood when the test ended: a stop by a fault is no end, and neither is the time in which it was down.
#[test]
fn a_service_that_a_fault_stopped_and_started_has_no_end_of_its_own() {
    let project = crate::compose_judge::tests::shop();
    let ends = |events: &str| {
        let console =
            format!("HS_JOB 1 rc=0\nHS_SVC 2 check\nHS_EVENT 1 5 start 2 -\n{events}HS_EXIT 0 0\n");
        let (serial, judged) = (parse(console.as_bytes(), false), judged(0));
        let evidence = Evidence {
            judged: &judged,
            serial: Some(&serial),
            framed: true,
            project: Some(&project),
        };
        output(&Records::default().row(0, 7, PASS, "", 5, &evidence))["ends"].clone()
    };
    let test = serde_json::json!({"name": "check", "code": 0});
    let restart = "HS_EVENT 2 6 stop 0 on:1\nHS_EVENT 3 7 start 0 off:1\n";
    assert_eq!(ends(restart), serde_json::json!([test]));
    assert_eq!(
        ends("HS_EVENT 2 6 stop 0 on:1\n"),
        serde_json::json!([test]),
        "down when the test ended"
    );
    let later =
        format!("{restart}HS_SVC_END 0 3\nHS_EVENT 4 8 end 0 3\nHS_EVENT 5 9 stop 0 skip:2\n");
    let db = serde_json::json!({"name": "db", "code": 3});
    assert_eq!(
        ends(&later),
        serde_json::json!([db, test]),
        "it ended by itself after its restart"
    );
    let never = "HS_SVC_END 0 3\nHS_EVENT 2 6 end 0 3\nHS_EVENT 3 7 start 0 off:1\n";
    assert!(
        ends(never).is_null(),
        "no guest does this, so nothing is said"
    );
}

#[test]
fn what_every_trial_keeps_adds_up_to_the_runs_allowance() {
    let one = |records: &mut Records| row_of(records, 0, 7, PASS, "O a\n");
    let size = one(&mut Records::default()).output.unwrap().len() as u64;
    let mut records = Records {
        kept_bytes: MAX_KEPT_BYTES_IN_MEMORY - 2 * size,
        ..Records::default()
    };
    let dropped: Vec<bool> = (0..3).map(|_| one(&mut records).kept_dropped).collect();
    assert_eq!(dropped, [false, false, true]);
}

/// The row of a console as the judge reads it, with the way the VM ended.
fn judged_row(console: &str, truncated: bool, at_cap: bool, end: LogEnd) -> TrialReport {
    let serial = parse(console.as_bytes(), truncated);
    let judged = judge_user_log(&serial, at_cap, end, 10).unwrap_or(Judged {
        verdict: Verdict::Infra("no exit report".into()),
        exit_code: None,
        signal: None,
        started: false,
    });
    let evidence = Evidence {
        judged: &judged,
        serial: Some(&serial),
        framed: true,
        project: None,
    };
    Records::default().row(0, 7, ReportedVerdict::Inconclusive, "", 1, &evidence)
}

#[test]
fn a_trial_that_did_not_end_by_its_exit_report_may_have_lost_its_last_output() {
    const EXIT: &str = "HS_JOB 1 rc=0\nO first\nHS_EXIT 0 0\n";
    let cases = [
        (
            "the VM died in a frame",
            "HS_JOB 1 rc=0\nO first\nO the last wor",
            false,
            false,
            LogEnd::Other,
        ),
        (
            "the branch limit",
            "HS_JOB 1 rc=0\nO first\nO sec",
            false,
            false,
            LogEnd::BranchLimit,
        ),
        (
            "the time limit",
            "HS_JOB 1 rc=0\nO first\nO sec",
            false,
            true,
            LogEnd::Unchecked,
        ),
        (
            "no memory left",
            "HS_JOB 1 rc=0\nO first\nHS_OOM\n",
            false,
            false,
            LogEnd::Unchecked,
        ),
        (
            "a line that is not in a frame",
            "HS_JOB 1 rc=0\nO first\nraw text\nHS_EXIT 0 0\n",
            false,
            false,
            LogEnd::Exit(0),
        ),
        (
            "the console was too long",
            EXIT,
            true,
            false,
            LogEnd::Exit(0),
        ),
        (
            "a report the program wrote before its time ran out",
            EXIT,
            false,
            true,
            LogEnd::Other,
        ),
        (
            "a report the program wrote before the limit",
            EXIT,
            false,
            false,
            LogEnd::BranchLimit,
        ),
    ];
    for (name, console, truncated, at_cap, end) in cases {
        let v = output(&judged_row(console, truncated, at_cap, end));
        assert_eq!(v[INCOMPLETE_KEY], true, "{name}");
        assert!(
            v["stdout"]
                .as_str()
                .unwrap()
                .ends_with(&format!("{INCOMPLETE_NOTE}\n")),
            "{name}"
        );
    }
    let whole = output(&judged_row(EXIT, false, false, LogEnd::Exit(0)));
    assert_eq!(whole["stdout"], "first\n");
    assert!(whole.get(INCOMPLETE_KEY).is_none());
}

/// The launcher itself says whether the seed was read. That line is where it belongs, so nothing was lost.
#[test]
fn the_launchers_own_line_about_the_seed_is_not_lost_output() {
    for read in ["HS_SEED_READ 1", "HS_SEED_READ 0"] {
        let console = format!("HS_JOB 1 rc=0\nO first\n{read}\nHS_EXIT 0 0\n");
        let v = output(&judged_row(&console, false, false, LogEnd::Exit(0)));
        assert_eq!(v["stdout"], "first\n", "{read}");
        assert!(v.get(INCOMPLETE_KEY).is_none(), "{read}");
        // The launcher says it once: of two such lines one is the program's.
        let early = format!("HS_JOB 1 rc=0\n{read}\nO first\n{read}\nHS_EXIT 0 0\n");
        let v = output(&judged_row(&early, false, false, LogEnd::Exit(0)));
        assert_eq!(v[INCOMPLETE_KEY], true, "{read}");
    }
}

#[test]
fn the_guests_count_of_work_is_kept_up_to_what_a_server_takes() {
    let work = |ops: u64| {
        let line = format!(r#"{{"v":1,"kind":"work","proc":"p1","ops":{ops}}}"#);
        let console = format!(
            "E HAIRSPRING_EVENT {HELLO}\nE HAIRSPRING_EVENT {line}\nE HAIRSPRING_EVENT {END}\n"
        );
        row_of(&mut Records::default(), 0, 7, PASS, &console).work_ops
    };
    assert_eq!(work(12), 12);
    assert_eq!(work(u64::MAX), i64::MAX as u64);
}

#[test]
fn a_passing_trial_with_lost_events_keeps_its_detail_whatever_its_place() {
    let lost = END.replace("\"dropped\":0", "\"dropped\":3");
    let console = format!("E HAIRSPRING_EVENT {HELLO}\nE HAIRSPRING_EVENT {lost}\n");
    let row = row_of(&mut Records::default(), 400, 7, PASS, &console);
    assert!(row.detail.is_some() && row.output.is_some());
}
