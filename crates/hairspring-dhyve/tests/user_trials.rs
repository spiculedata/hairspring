//! How one trial of a user's program is judged, against the fake VM programs: the exit report, the framed output, and the
//! launcher's own marks.
mod common;
use common::{quick, Rig};
use hairspring_dhyve::error::InfraKind;
use hairspring_dhyve::fwcfg::Inputs;
use hairspring_dhyve::host::Timings;
use hairspring_dhyve::user_judge::judge_user_trial;
use hairspring_engine::verdict::Verdict;
use std::time::Duration;

const INPUTS: Inputs = Inputs::new(7, 1);

const HELLO: &str = r#"E HAIRSPRING_EVENT {"v":1,"kind":"hello","sdk":"c","sdk_version":"0.1.0","proc":"p1","catalog_hash":"abc","signal_handlers":false}"#;
const CATALOG: &str = r#"E HAIRSPRING_EVENT {"v":1,"kind":"catalog","proc":"p1","id":"a.b","type":"always","must_hit":true,"msg":"m","loc":{"file":"f.c","line":1,"func":"f"}}"#;
const END: &str = r#"E HAIRSPRING_EVENT {"v":1,"kind":"end","proc":"p1","reason":"exit","status":0,"sites":1,"evals":1,"dropped":0,"threads":0}"#;

/// Judges the one trial of a run whose restore start is told `words` and whose program printed `lines`.
fn judged(
    tag: &str,
    words: &str,
    lines: &[&str],
) -> Result<Verdict, hairspring_dhyve::error::InfraError> {
    let rig = Rig::new(tag);
    rig.modes(&["user", words]);
    rig.events(lines);
    // A short cap only where the case waits for it (a program that hangs); everywhere else the VM ends by itself, and a loaded
    // machine must not turn a slow start into a time-out.
    let trial_cap = if words.contains("hang") || words.contains("no_exit") || words.contains("stop")
    {
        Duration::from_millis(900)
    } else {
        quick().trial_cap
    };
    let session = rig.session_with(Timings {
        trial_cap,
        ..quick()
    });
    let prepared = session.prepare(INPUTS).unwrap();
    let run = session.restore_trial(&prepared, 0, INPUTS).unwrap();
    judge_user_trial(&run, 1).map(|j| j.verdict)
}

#[test]
fn a_program_that_prints_and_exits_cleanly_passes() {
    assert_eq!(
        judged("u-pass", "", &["O hello", "E warning"]),
        Ok(Verdict::Pass)
    );
}

#[test]
fn an_exit_code_is_a_finding_and_130_stays_an_exit_code() {
    assert_eq!(
        judged("u-exit3", "exit=3", &[]),
        Ok(Verdict::Violation("exit code 3".into()))
    );
    assert_eq!(
        judged("u-exit130", "exit=130", &[]),
        Ok(Verdict::Violation("exit code 130".into())),
        "129 to 192 is an exit code when the launcher says it is"
    );
}

#[test]
fn a_signal_is_a_finding() {
    assert_eq!(
        judged("u-sig9", "signal=9", &[]),
        Ok(Verdict::Violation("terminated by signal 9".into()))
    );
}

#[test]
fn a_launch_failure_is_an_error_of_the_target_and_never_a_finding() {
    let verdict = judged("u-launch", "no_exit", &["HS_LAUNCH_FAIL exec 8"]).unwrap();
    let Verdict::Infra(text) = verdict else {
        panic!("not an error: {verdict:?}");
    };
    assert_eq!(
        text,
        "the program could not be started in the guest (stage exec, error 8)"
    );
}

#[test]
fn a_program_that_prints_a_launch_failure_line_of_its_own_is_not_taken_for_one() {
    assert_eq!(
        judged(
            "u-forged",
            "",
            &["O HS_LAUNCH_FAIL exec 2", "E HS_OOM", "O HS_CUT"]
        ),
        Ok(Verdict::Pass)
    );
}

#[test]
fn output_that_was_cut_is_inconclusive_when_the_program_exited_cleanly_and_a_finding_when_it_did_not(
) {
    assert!(matches!(
        judged("u-cut0", "", &["O some", "HS_CUT"]),
        Ok(Verdict::Inconclusive(_))
    ));
    assert_eq!(
        judged("u-cut3", "exit=3", &["O some", "HS_CUT"]),
        Ok(Verdict::Violation("exit code 3".into()))
    );
}

#[test]
fn an_out_of_memory_kill_is_inconclusive_and_says_so() {
    assert_eq!(
        judged("u-oom", "signal=9", &["HS_OOM"]),
        Ok(Verdict::Inconclusive("the guest ran out of memory".into()))
    );
    assert_eq!(
        judged("u-kill", "signal=9", &[]),
        Ok(Verdict::Violation("terminated by signal 9".into())),
        "a SIGKILL with no sign of memory pressure is a finding"
    );
}

#[test]
fn using_up_the_branch_limit_is_inconclusive_and_not_an_error() {
    assert_eq!(
        judged("u-limit", "limit_log", &[]),
        Ok(Verdict::Inconclusive(
            "the program used its instruction budget".into()
        ))
    );
}

#[test]
fn only_the_whole_end_of_the_fence_is_the_branch_limit_and_every_other_end_without_an_exit_report_is_an_error(
) {
    // The log is cut at the fence exit, a guest halts and logs the same hashes after another exit, or the VM says more after
    // the hashes: none of them is shown to be the program using its branch limit.
    for mode in ["limit_cut", "halt_end", "limit_noise"] {
        let err = judged(&format!("u-{mode}"), mode, &[]).unwrap_err();
        assert_eq!(err.kind, InfraKind::NoExitStatus, "{mode}");
    }
}

const BUDGET: &str = "the program used its instruction budget";

#[test]
fn both_endings_the_source_allows_for_the_fence_are_the_branch_limit() {
    // The write of the fence event fails: the VM says so on its standard error and ends by 4, or dies by SIGPIPE.
    for mode in ["limit_exit4", "limit_log"] {
        assert_eq!(
            judged(&format!("u-{mode}"), mode, &[]),
            Ok(Verdict::Inconclusive(BUDGET.into())),
            "{mode}"
        );
    }
}

#[test]
fn an_exit_line_written_by_the_program_does_not_turn_the_branch_limit_into_a_pass() {
    // The program writes a raw exit report to the console and then spins until the fence fires.
    for mode in ["limit_log", "limit_exit4"] {
        assert_eq!(
            judged(&format!("u-fake-{mode}"), mode, &["HS_EXIT 0 0"]),
            Ok(Verdict::Inconclusive(BUDGET.into())),
            "{mode}"
        );
    }
    // The same through the guest's own exit path: the report is out, then the VM ends at the fence.
    assert_eq!(
        judged("u-exit-spin", "exit_then_spin", &[]),
        Ok(Verdict::Inconclusive(BUDGET.into()))
    );
}

#[test]
fn an_exit_report_with_an_end_that_does_not_agree_with_it_is_not_a_pass() {
    // A halt that logs the hashes after another exit, and a guest exit call with another status than the report.
    for mode in ["exit_halt", "exit_status_differs"] {
        let err = judged(&format!("u-{mode}"), mode, &[]).unwrap_err();
        assert_eq!(err.kind, InfraKind::ExitReportMismatch, "{mode}");
        assert_eq!(
            err.to_string(),
            "the program's exit report does not match how the VM ended"
        );
    }
    // With no report at all the old text stays.
    let err = judged("u-no-report", "no_exit", &[]).unwrap_err();
    assert_eq!(err.kind, InfraKind::NoExitStatus);
    assert_eq!(
        err.to_string(),
        "the VM ended without reporting an exit status"
    );
}

const FINDING: &str = "E HAIRSPRING_VIOLATION: broken";

#[test]
fn a_finding_before_an_end_of_the_vm_that_is_not_normal_is_an_error_and_not_a_finding() {
    for (words, kind) in [
        ("exit_halt", InfraKind::ExitReportMismatch),
        ("vm_status=1", InfraKind::ExitReportMismatch),
        ("exit=3 vm_status=4", InfraKind::ExitReportMismatch),
        ("no_exit", InfraKind::NoExitStatus),
        ("halt_end", InfraKind::NoExitStatus),
        ("limit_cut", InfraKind::NoExitStatus),
        ("limit_noise", InfraKind::NoExitStatus),
        ("wrong_stop", InfraKind::WrongStop),
        ("wrong_stop_quiet", InfraKind::WrongStop),
    ] {
        let tag = format!("u-odd-{}", words.replace(['=', ' '], "-"));
        let answer = judged(&tag, words, &[FINDING]);
        assert_eq!(answer.map_err(|e| e.kind), Err(kind), "{words}");
    }
}

#[test]
fn a_finding_before_a_normal_end_of_the_vm_is_still_a_finding() {
    for words in [
        "",
        "exit=3",
        "signal=9",
        "limit_log",
        "limit_exit4",
        "exit_status_differs",
    ] {
        let tag = format!("u-normal-{}", words.replace('=', "-"));
        let verdict = judged(&tag, words, &[FINDING]).unwrap();
        assert!(
            matches!(verdict, Verdict::Violation(_)),
            "{words}: {verdict:?}"
        );
    }
}

#[test]
fn a_vm_that_did_not_stop_where_it_was_told_to_is_named_with_its_two_counts() {
    let text = |words| {
        judged(&format!("u-{words}"), words, &[])
            .unwrap_err()
            .to_string()
    };
    let said = "the machine did not stop at the count it was told to; this trial gives no answer";
    assert_eq!(
        text("wrong_stop"),
        format!("{said} (told 1000, stopped at 1007)")
    );
    assert_eq!(text("wrong_stop_quiet"), said);
}

#[test]
fn a_program_that_could_not_be_started_keeps_its_own_error_whatever_the_end_of_the_vm() {
    let verdict = judged(
        "u-launch-odd",
        "halt_end",
        &["HS_LAUNCH_FAIL exec 8", FINDING],
    )
    .unwrap();
    assert!(matches!(verdict, Verdict::Infra(_)), "{verdict:?}");
}

#[test]
fn a_real_exit_call_agrees_with_every_kind_of_report() {
    assert_eq!(judged("u-ok0", "", &[]), Ok(Verdict::Pass));
    assert_eq!(
        judged("u-ok1", "exit=1", &[]),
        Ok(Verdict::Violation("exit code 1".into()))
    );
    assert_eq!(
        judged("u-ok9", "signal=9", &[]),
        Ok(Verdict::Violation("terminated by signal 9".into()))
    );
}

#[test]
fn a_stop_logged_after_the_resume_is_an_error_and_never_taken_for_the_branch_limit() {
    let err = judged("u-stop-logged", "stop_logged", &[]).unwrap_err();
    assert_eq!(err.kind, InfraKind::StoppedAgain);
}

#[test]
fn a_finding_in_the_output_of_a_trial_that_used_its_branch_limit_still_wins() {
    let verdict = judged(
        "u-limit-finding",
        "limit_log",
        &["E HAIRSPRING_VIOLATION: broken"],
    )
    .unwrap();
    assert!(matches!(verdict, Verdict::Violation(_)), "{verdict:?}");
    // A marker written straight to the console is not trusted as the program's, and it is not hidden either.
    let err = judged(
        "u-limit-raw",
        "limit_log",
        &["HAIRSPRING_VIOLATION: broken"],
    )
    .unwrap_err();
    assert_eq!(err.kind, InfraKind::NoExitStatus);
}

#[test]
fn a_stop_that_is_not_the_branch_limit_is_still_an_error_of_the_host() {
    let err = judged("u-stop1", "stop_then_exit", &[]).unwrap_err();
    assert_eq!(err.kind, InfraKind::StoppedAgain);
}

#[test]
fn an_exit_line_the_program_printed_and_then_a_hang_is_a_hang_and_not_a_pass() {
    let verdict = judged("u-fake-exit", "events_hang", &["O HS_EXIT 0 0"]).unwrap();
    assert!(matches!(verdict, Verdict::Hang(_)), "{verdict:?}");
}

#[test]
fn a_program_with_no_exit_report_that_did_not_hang_is_an_error_of_the_host() {
    let err = judged("u-noexit", "no_exit", &["O only output"]).unwrap_err();
    assert_eq!(err.kind, InfraKind::NoExitStatus);
}

#[test]
fn an_escaped_ready_mark_decodes_back_and_reaches_the_marker_reader() {
    assert_eq!(
        judged(
            "u-ready",
            "",
            &[r"E HAIRSPRING_VIOLATION: HS\x5fREADY boom"]
        ),
        Ok(Verdict::Violation("HS_READY boom".into()))
    );
}

#[test]
fn a_violation_marker_on_standard_output_is_a_finding() {
    assert_eq!(
        judged("u-marker", "", &["O HAIRSPRING_VIOLATION: bad state"]),
        Ok(Verdict::Violation("bad state".into()))
    );
}

fn failing_assert_padded_to(len: usize) -> String {
    let head = r#"HAIRSPRING_EVENT {"v":1,"kind":"assert","proc":"p1","id":"a.b","hits":1,"trues":0,"falses":1,"first_false":{"thread":"t","ord":1,"vals":[0,0,0,0]}"#;
    let pad = " ".repeat(len - head.len() - 1);
    format!("{head}{pad}}}")
}

fn framed(line: &str, size: usize) -> Vec<String> {
    let parts: Vec<&str> = line
        .as_bytes()
        .chunks(size)
        .map(|c| std::str::from_utf8(c).unwrap())
        .collect();
    let last = parts.len() - 1;
    parts
        .iter()
        .enumerate()
        .map(|(i, p)| format!("{} {p}", if i == last { "E" } else { "E+" }))
        .collect()
}

#[test]
fn a_4096_byte_failing_event_line_on_standard_error_survives_framing_and_is_a_finding() {
    let event = failing_assert_padded_to(4096);
    assert_eq!(event.len(), 4096);
    let frames = framed(&event, 2000);
    assert_eq!(frames.len(), 3);
    let mut lines: Vec<&str> = vec![HELLO, CATALOG];
    lines.extend(frames.iter().map(String::as_str));
    lines.push(END);
    let verdict = judged("u-event", "", &lines).unwrap();
    assert!(matches!(verdict, Verdict::Violation(_)), "{verdict:?}");
}

#[test]
fn the_same_event_split_differently_gives_the_same_verdict() {
    let event = failing_assert_padded_to(4096);
    let whole = framed(&event, 4096);
    let mut lines: Vec<&str> = vec![HELLO, CATALOG];
    lines.extend(whole.iter().map(String::as_str));
    lines.push(END);
    let verdict = judged("u-event-whole", "", &lines).unwrap();
    assert!(matches!(verdict, Verdict::Violation(_)), "{verdict:?}");
}

#[test]
fn output_that_could_not_be_read_back_is_inconclusive_on_a_clean_exit() {
    assert!(matches!(
        judged("u-badframe", "", &[r"O bad \q escape"]),
        Ok(Verdict::Inconclusive(_))
    ));
}

#[test]
fn an_exit_report_the_program_wrote_to_the_console_itself_and_then_a_hang_is_not_a_pass() {
    // Not framed: the program opened the console through /proc/1/fd/1.
    let verdict = judged("u-forged-raw", "events_hang", &["HS_EXIT 0 0"]).unwrap();
    assert!(matches!(verdict, Verdict::Hang(_)), "{verdict:?}");
}

#[test]
fn two_unframed_exit_reports_are_inconclusive_and_never_a_pass() {
    let verdict = judged("u-two-exits", "", &["HS_EXIT 0 0"]).unwrap();
    assert!(matches!(verdict, Verdict::Inconclusive(_)), "{verdict:?}");
}

#[test]
fn a_line_nothing_in_the_guest_writes_keeps_a_clean_exit_from_passing() {
    let verdict = judged("u-stray", "", &["Kernel panic - not syncing"]).unwrap();
    assert!(matches!(verdict, Verdict::Inconclusive(_)), "{verdict:?}");
}

/// The launcher's failure line ends a prepare early, and only a prepare: in a trial the wait runs on to the VM's end or the
/// cap, and the judge reads the whole log.
#[test]
fn a_trial_is_not_stopped_at_the_launch_failure_line() {
    let rig = Rig::new("u-launch-wait");
    rig.modes(&["user", "no_exit events_hang"]);
    rig.events(&["HS_LAUNCH_FAIL exec 8"]);
    let session = rig.session_with(Timings {
        trial_cap: Duration::from_millis(900),
        ..quick()
    });
    let prepared = session.prepare(INPUTS).unwrap();
    let run = session.restore_trial(&prepared, 0, INPUTS).unwrap();
    assert_eq!(run.ended, hairspring_dhyve::session::Ended::Cap);
}

/// A target that is not a user's program has no launcher: the line means nothing to the prepare's wait.
#[test]
fn a_prepare_that_is_not_for_a_users_program_is_not_stopped_at_the_launch_failure_line() {
    let rig = Rig::new("u-launch-plain");
    rig.modes(&["launch_fail launch_hang"]);
    let cap = Duration::from_millis(1500);
    let session = rig.session_with(Timings {
        prepare_cap: cap,
        ..quick()
    });
    let started = std::time::Instant::now();
    assert!(session.prepare(INPUTS).is_err());
    assert!(started.elapsed() >= cap, "took {:?}", started.elapsed());
}
