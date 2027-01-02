use super::*;
use crate::serial::parse;
use hairspring_engine::crash_checks::CrashChecks;

/// The project of `TestPack::shop`.
pub(crate) fn shop() -> Project {
    Project {
        names: ["db", "web", "check"].map(String::from).to_vec(),
        test: 2,
        has_check: vec![true, true, false],
        is_job: vec![false; 3],
        pack_sha256: "ab".into(),
        base_sha256: "cd".into(),
        faults: None,
        has_init: vec![false; 3],
        checks: CrashChecks::default(),
        networks: vec!["back".into()],
    }
}

fn judged_at(body: &str, is_over_time: bool, end: LogEnd) -> Result<Judged, InfraError> {
    let text = format!("HS_JOB 1 rc=0\nHS_SVC 2 check\nHS_EVENT 1 5 start 2 -\n{body}");
    shop().judge_log(&parse(text.as_bytes(), false), is_over_time, end, 30, 0)
}

fn verdict(body: &str) -> Verdict {
    judged_at(body, false, LogEnd::Unchecked).unwrap().verdict
}

fn finding(verdict: Verdict) -> String {
    match verdict {
        Verdict::Violation(text) => text,
        other => panic!("{other:?}"),
    }
}

fn unclear(verdict: Verdict) -> String {
    match verdict {
        Verdict::Inconclusive(text) => text,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_test_that_ends_with_0_while_every_service_runs_is_a_pass() {
    assert_eq!(verdict("O0 busy\nO2 ok\nHS_EXIT 0 0\n"), Verdict::Pass);
    let end = |status| judged_at("HS_EXIT 0 0\n", false, LogEnd::Exit(status));
    assert_eq!(end(0).unwrap().verdict, Verdict::Pass);
    assert_eq!(end(1).unwrap_err().kind, InfraKind::ExitReportMismatch);
}

#[test]
fn a_test_that_fails_is_a_finding_with_its_last_words() {
    let said = finding(verdict(
        "O2 paying\nE2 order 17 was paid twice\nO0 noise\nHS_EXIT 1 0\n",
    ));
    assert_eq!(
        said,
        "service check ended with code 1: \"order 17 was paid twice\""
    );
    let killed = finding(verdict("HS_EXIT 0 11\n"));
    assert_eq!(
        killed,
        "service check was ended by signal 11; it printed nothing"
    );
}

#[test]
fn a_service_that_ends_is_a_finding_whatever_its_code_and_whatever_the_test_says() {
    for (code, says) in [
        ("0", "code 0"),
        ("1", "code 1"),
        ("137", "code 137 (signal 9)"),
    ] {
        let said = finding(verdict(&format!(
            "O0 bye\nHS_SVC_END 0 {code}\nHS_EXIT 0 0\n"
        )));
        assert_eq!(
            said,
            format!("service db ended with {says} while the test was running: \"bye\"")
        );
    }
    let both = finding(verdict("HS_SVC_END 0 1\nO2 lost it\nHS_EXIT 3 0\n"));
    assert!(
        both.contains("service db ended") && both.contains("service check ended with code 3"),
        "{both}"
    );
}

#[test]
fn a_service_that_ends_is_a_finding_when_the_test_then_waits_for_ever() {
    let body = "E0 panic\nHS_SVC_END 0 2\n";
    for (over_time, end) in [(true, LogEnd::Unchecked), (false, LogEnd::BranchLimit)] {
        let judged = judged_at(body, over_time, end).unwrap();
        let said = finding(judged.verdict);
        assert_eq!(
            said,
            "service db ended with code 2 while the test was running: \"panic\""
        );
        assert_eq!(judged.exit_code, None);
    }
}

#[test]
fn a_service_that_others_wait_for_to_complete_may_end_with_0_and_with_nothing_else() {
    let mut project = shop();
    project.is_job[0] = true;
    let verdict = |body: &str| {
        let text = format!("HS_JOB 1 rc=0\nHS_SVC 2 check\n{body}HS_EXIT 0 0\n");
        let serial = parse(text.as_bytes(), false);
        let judged = project.judge_log(&serial, false, LogEnd::Unchecked, 30, 0);
        judged.unwrap().verdict
    };
    assert_eq!(verdict("HS_SVC_END 0 0\n"), Verdict::Pass);
    assert!(finding(verdict("HS_SVC_END 0 3\n")).starts_with("service db ended with code 3"));
    assert!(finding(verdict("HS_SVC_END 1 0\n")).starts_with("service web ended with code 0"));
}

#[test]
fn which_services_do_one_job_is_read_from_the_plan() {
    let text = "hs-plan 1\nservice 0 job service\nimage 0\narg a\ncwd /\nuser 0 0\nhostname job\n\
        service 1 web service\nimage 0\narg a\ncwd /\nuser 0 0\nhostname web\n\
        service 2 check test\nimage 0\narg a\ncwd /\nuser 0 0\nhostname check\nafter 0 completed\nafter 1 started\nend\n";
    let plan = hairspring_pack::plan::Plan::parse(text).unwrap();
    assert_eq!(jobs(&plan.services), [true, false, false]);
}

#[test]
fn too_little_memory_in_the_guest_says_nothing_about_the_project() {
    let body = "HS_SVC_OOM 1 guest\nHS_SVC_END 1 137\nHS_OOM\nHS_EXIT 1 0\n";
    let said = unclear(verdict(body));
    assert!(
        said.contains("ran out of memory") && said.contains("web") && said.contains("`memory_mib`"),
        "{said}"
    );
    assert!(unclear(verdict("HS_OOM\nHS_EXIT 0 0\n")).contains("ran out of memory"));
    // It is told as soon as it is seen, and counts more than a service's own limit, whichever comes first.
    for two in [
        "HS_OOM\nHS_SVC_OOM 0 limit 0 100\nHS_SVC_END 0 137\nHS_EXIT 1 0\n",
        "HS_SVC_OOM 0 limit 0 100\nHS_SVC_END 0 137\nHS_OOM\nHS_EXIT 1 0\n",
    ] {
        assert!(unclear(verdict(two)).contains("`memory_mib`"), "{two}");
        let late = judged_at(two, true, LogEnd::Unchecked).unwrap();
        unclear(late.verdict);
    }
}

#[test]
fn a_service_that_met_its_own_limit_is_a_finding_that_says_so_once() {
    let said = finding(verdict(
        "HS_SVC_OOM 0 limit 10 100\nHS_SVC_END 0 137\nHS_EXIT 0 0\n",
    ));
    assert!(
        said.starts_with("service db used all the memory it may have"),
        "{said}"
    );
    assert!(!said.contains("while the test was running"), "{said}");
    finding(verdict("HS_SVC_OOM 2 limit 0 100\nHS_EXIT 0 0\n"));
}

#[test]
fn a_service_whose_files_took_a_part_of_its_limit_says_nothing_about_the_project() {
    let mib = 1u64 << 20;
    let end = "HS_SVC_END 0 137\nHS_EXIT 1 0\n";
    let body = format!("HS_SVC_OOM 0 limit {} {}\n{end}", 30 * mib, 64 * mib);
    let said = unclear(verdict(&body));
    for part in [
        "service db",
        "limit of 64 MiB",
        "files took 30 MiB",
        "`mem_limit`",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
    // It stays so in whichever order two kills are told, and over the time too.
    for two in [
        format!("HS_SVC_OOM 0 limit 0 100\nHS_SVC_OOM 0 limit 11 100\n{end}"),
        format!("HS_SVC_OOM 0 limit 11 100\nHS_SVC_OOM 0 limit 0 100\n{end}"),
    ] {
        unclear(verdict(&two));
        unclear(judged_at(&two, true, LogEnd::Unchecked).unwrap().verdict);
    }
}

#[test]
fn what_any_service_reports_as_broken_is_a_finding() {
    let said = finding(verdict(
        "O1 HAIRSPRING_VIOLATION: stock below zero\nHS_EXIT 0 0\n",
    ));
    assert_eq!(said, "service web: stock below zero");
    let limit = judged_at("O1 HAIRSPRING_VIOLATION: x\n", false, LogEnd::BranchLimit);
    finding(limit.unwrap().verdict);
    // Of a trial that did not finish it is said, and is not proven.
    let late = judged_at("O1 HAIRSPRING_VIOLATION: x\n", true, LogEnd::Unchecked);
    assert!(matches!(late.unwrap().verdict, Verdict::Hang(text) if text.contains("UNPROVEN")));
}

#[test]
fn no_branches_and_no_time_left_are_no_finding() {
    let limit = judged_at("O2 still\n", false, LogEnd::BranchLimit).unwrap();
    assert!(unclear(limit.verdict).contains("`branch_limit`"));
    // Whoever wrote that exit report, the VM did not end by it.
    let forged = judged_at("HS_EXIT 0 0\n", false, LogEnd::BranchLimit).unwrap();
    unclear(forged.verdict);
    let time = judged_at("HS_EXIT 0 0\n", true, LogEnd::Unchecked).unwrap();
    assert!(matches!(time.verdict, Verdict::Hang(_)));
}

#[test]
fn a_trial_with_something_missing_is_never_a_pass() {
    for (body, says) in [
        ("HS_CUT 1\nHS_EXIT 0 0\n", "service web wrote more output"),
        ("O2+ half\nHS_EXIT 0 0\n", "could not be read back"),
        ("kernel: BUG\nHS_EXIT 0 0\n", "does not write"),
        ("HS_EXIT 0 0\nHS_EXIT 0 0\n", "more than one exit report"),
    ] {
        let said = unclear(verdict(body));
        assert!(said.contains(says), "{body}: {said}");
    }
    let no_exit = judged_at("O2 a\n", false, LogEnd::Unchecked);
    assert_eq!(no_exit.unwrap_err().kind, InfraKind::NoExitStatus);
}

#[test]
fn a_cut_log_of_another_service_does_not_cost_the_answer_when_its_reports_are_whole() {
    let cut = "O1 a\nHS_CUT 1 1000000005\n";
    assert_eq!(
        verdict(&format!("{cut}O2 ok\nHS_EXIT 0 0\n")),
        Verdict::Pass
    );
    let event = r#"O1 HAIRSPRING_EVENT {"v":1}"#;
    for (body, says) in [
        (
            "HS_CUT 1 7\nO1 HAIRSPRING_VIOLATION: paid twice\nHS_EXIT 0 0\n",
            "service web: paid twice",
        ),
        (
            "HS_CUT 1 7\nHS_SVC_END 1 139\nHS_EVENT 2 9 end 1 139\nHS_EXIT 0 0\n",
            "service web ended with code 139",
        ),
        (
            "HS_CUT 1 7\nHS_SVC_OOM 1 limit 1 100\nHS_EXIT 0 0\n",
            "service web used all the memory",
        ),
        (
            "HS_CUT 1 7\nHS_EXIT 3 0\n",
            "service check ended with code 3",
        ),
        (
            "HS_CUT 2 7\nHS_EXIT 3 0\n",
            "service check ended with code 3",
        ),
    ] {
        let said = finding(verdict(body));
        assert!(said.contains(says), "{body}: {said}");
    }
    for (body, says) in [
        (
            "HS_CUT 2 7\nHS_EXIT 0 0\n".to_string(),
            "service check wrote more output",
        ),
        (
            "HS_CUT 1\nHS_EXIT 0 0\n".to_string(),
            "service web wrote more output",
        ),
        (
            "HS_CUT 1 7\nHS_LOST 1\nHS_EXIT 0 0\n".to_string(),
            "a report of service web",
        ),
        (
            "HS_LOST 2\nHS_CUT 2 7\nHS_EXIT 0 0\n".to_string(),
            "a report of service check",
        ),
        (
            format!("HS_CUT 1 7\n{event}\nHS_EXIT 0 0\n"),
            "events of service web",
        ),
        (
            "HS_CUT 1 7\nO1+ half\nHS_EXIT 0 0\n".to_string(),
            "could not be read back",
        ),
        (
            "HS_CUT 1 7\nHS_OOM\nHS_EXIT 0 0\n".to_string(),
            "ran out of memory",
        ),
    ] {
        let said = unclear(verdict(&body));
        assert!(said.contains(says), "{body}: {said}");
    }
    let no_exit = judged_at("HS_CUT 1 7\n", false, LogEnd::Unchecked);
    assert_eq!(no_exit.unwrap_err().kind, InfraKind::NoExitStatus);
    let late = judged_at("HS_CUT 1 7\n", true, LogEnd::Unchecked).unwrap();
    assert!(matches!(late.verdict, Verdict::Hang(_)));
    unclear(
        judged_at("HS_CUT 1 7\n", false, LogEnd::BranchLimit)
            .unwrap()
            .verdict,
    );
}

#[test]
fn a_bundle_says_whose_log_was_cut_and_from_when() {
    let body = "O1 the last that was kept\nHS_CUT 1 1500000005\nHS_SVC_END 1 1\nHS_EVENT 2 1600000005 end 1 1\nHS_CUT 0\nHS_EXIT 0 0\n";
    let text = format!("HS_JOB 1 rc=0\nHS_SVC 2 check\nHS_EVENT 1 5 start 2 -\n{body}");
    let judged = judged_at(body, false, LogEnd::Exit(0)).unwrap();
    let params = shop().bundle_params(Some(&parse(text.as_bytes(), false)), 0, &judged);
    let of = |key: &str| {
        params
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(
        of("service_output_cut.web"),
        Some("from 1.500 s of the test on, except reports")
    );
    assert_eq!(
        of("service_output_cut.db"),
        Some("from a moment that is not known, and no reports were kept after it")
    );
    assert_eq!(of("service_output_cut.check"), None);
    let said = finding(judged.verdict);
    assert!(
        said.contains("running: \"the last that was kept\" (its output was cut)"),
        "{said}"
    );
}

#[test]
fn a_finding_never_says_that_reports_were_kept_when_one_was_lost() {
    let body = "HS_CUT 1 1500000005\nHS_LOST 1\nHS_EXIT 3 0\n";
    let text = format!("HS_JOB 1 rc=0\nHS_SVC 2 check\nHS_EVENT 1 5 start 2 -\n{body}");
    let judged = judged_at(body, false, LogEnd::Unchecked).unwrap();
    let params = shop().bundle_params(Some(&parse(text.as_bytes(), false)), 0, &judged);
    finding(judged.verdict);
    let said = params.iter().find(|(k, _)| k == "service_output_cut.web");
    assert_eq!(
        said.unwrap().1,
        "from 1.500 s of the test on, and some of its reports after that were lost too"
    );
}

#[test]
fn a_test_that_could_not_be_started_is_an_error_and_not_a_finding() {
    let body = "HS_SVC_FAIL 2 exec 8\nHS_LAUNCH_FAIL service-setup 8\n";
    let judged = judged_at(body, false, LogEnd::Unchecked).unwrap();
    assert!(!judged.started);
    assert!(
        matches!(judged.verdict, Verdict::Infra(text) if text.contains("service check could not be started"))
    );
}

#[test]
fn a_bundle_has_the_end_and_the_last_output_of_every_service() {
    let body = "O0 one\nE0 two\nHS_SVC_END 0 1\nHS_EXIT 4 0\n";
    let serial = parse(format!("HS_JOB 1 rc=0\n{body}").as_bytes(), false);
    let judged = judged_at(body, false, LogEnd::Exit(4)).unwrap();
    let params = shop().bundle_params(Some(&serial), 0, &judged);
    let pairs: Vec<(&str, &str)> = params
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    assert_eq!(
        pairs,
        [
            ("service_end.db", "code 1"),
            ("service_output.db", "one | two"),
            ("service_end.web", "still running"),
            ("service_end.check", "code 4"),
        ]
    );
    let long: String = (0..100)
        .map(|i| format!("O0 {i} {}\n", "x".repeat(500)))
        .collect();
    let serial = parse(long.as_bytes(), false);
    let params = shop().bundle_params(Some(&serial), 0, &judged);
    let output = &params
        .iter()
        .find(|(k, _)| k == "service_output.db")
        .unwrap()
        .1;
    assert!(
        output.starts_with("90 ") && output.chars().count() < 2100,
        "{}",
        output.len()
    );
}

#[test]
fn a_bundle_says_of_the_test_only_what_the_judge_believed() {
    let both = "HS_SVC_END 0 1\nHS_EXIT 0 0\n";
    let killed = "HS_SVC_END 0 1\nHS_EXIT 0 9\n";
    for (body, is_over_time, end, says) in [
        (both, false, LogEnd::Exit(0), "code 0"),
        (killed, false, LogEnd::Exit(137), "signal 9"),
        (both, false, LogEnd::Exit(1), "not known"),
        (both, false, LogEnd::BranchLimit, "not known"),
        (both, true, LogEnd::Unchecked, "not known"),
        ("HS_SVC_END 0 1\n", true, LogEnd::Unchecked, "still running"),
        (
            "HS_SVC_END 0 1\n",
            false,
            LogEnd::BranchLimit,
            "still running",
        ),
    ] {
        let judged = judged_at(body, is_over_time, end).unwrap();
        assert!(
            matches!(judged.verdict, Verdict::Violation(_)),
            "{judged:?}"
        );
        let serial = parse(format!("HS_JOB 1 rc=0\n{body}").as_bytes(), false);
        let params = shop().bundle_params(Some(&serial), 0, &judged);
        let end_of = |key: &str| params.iter().find(|(k, _)| k == key).unwrap().1.as_str();
        assert_eq!(end_of("service_end.check"), says, "{body} {end:?}");
        assert_eq!(end_of("service_end.db"), "code 1");
    }
}

fn verdict_of(console: &str) -> Option<Verdict> {
    let serial = parse(console.as_bytes(), false);
    let judged = shop().judge_log(&serial, false, LogEnd::Exit(0), 30, 0);
    judged.ok().map(|j| j.verdict)
}

#[test]
fn a_console_that_says_otherwise_or_is_not_whole_is_never_a_pass() {
    for (what, trial) in [
        ("a second ready line after an end", "HS_READY\nHS_JOB 1 rc=0\nHS_SVC 2 check\nHS_SVC_END 0 1\nHS_EVENT 1 5 end 0 1\nHS_READY\n"),
        ("one after a broken rule", "HS_READY\nHS_JOB 1 rc=0\nHS_SVC 2 check\nO1 HAIRSPRING_VIOLATION: x\nHS_READY\n"),
        ("one after memory ran out", "HS_READY\nHS_JOB 1 rc=0\nHS_SVC 2 check\nHS_OOM\nHS_READY\n"),
        ("one after nothing", "HS_READY\nHS_JOB 1 rc=0\nHS_SVC 2 check\nHS_READY\n"),
        ("an end event without its line", "HS_JOB 1 rc=0\nHS_SVC 2 check\nHS_EVENT 1 5 start 2 -\nHS_EVENT 2 6 end 0 1\n"),
        ("a gap in the events", "HS_JOB 1 rc=0\nHS_SVC 2 check\nHS_EVENT 1 5 start 2 -\nHS_EVENT 3 6 healthy 0 -\n"),
        ("no first event", "HS_JOB 1 rc=0\nHS_SVC 2 check\nHS_EVENT 2 6 healthy 0 -\n"),
        ("an event twice", "HS_JOB 1 rc=0\nHS_SVC 2 check\nHS_EVENT 1 5 start 2 -\nHS_EVENT 1 5 start 2 -\n"),
        ("events that go back in time", "HS_JOB 1 rc=0\nHS_SVC 2 check\nHS_EVENT 1 5 start 2 -\nHS_EVENT 2 4 healthy 0 -\n"),
        ("an event whose parts do not go together", "HS_JOB 1 rc=0\nHS_SVC 2 check\nHS_EVENT 1 5 start 2 -\nHS_EVENT 2 6 start 0 on:1\n"),
        ("an event of an unknown kind", "HS_JOB 1 rc=0\nHS_SVC 2 check\nHS_EVENT 1 5 start 2 -\nHS_EVENT 2 6 dance 0 -\n"),
        ("a start of a service that had ended", "HS_JOB 1 rc=0\nHS_SVC 2 check\nHS_EVENT 1 5 start 2 -\nHS_SVC_END 0 0\nHS_EVENT 2 6 end 0 0\nHS_EVENT 3 7 start 0 off:1\n"),
        ("a test that never started", "HS_JOB 1 rc=0\n"),
        ("no job line", "HS_READY\nHS_SVC 2 check\nHS_EVENT 1 5 start 2 -\n"),
        ("no job line and a stray one", "HS_READY\nHS_SVC 2 check\nkernel: BUG\n"),
        ("a plan that the guest refused", "HS_JOB 1 rc=0\nHS_SVC 2 check\nHS_LAUNCH_FAIL plan-value 7\n"),
        ("a failed service without the line after it", "HS_JOB 1 rc=0\nHS_SVC 2 check\nHS_SVC_FAIL 0 cable 5\n"),
    ] {
        let verdict = verdict_of(&format!("{trial}HS_EXIT 0 0\n"));
        assert!(verdict.is_some() && verdict != Some(Verdict::Pass), "{what}: {verdict:?}");
    }
}

#[test]
fn an_honest_trial_is_a_pass() {
    for trial in [
        "HS_READY\nHS_JOB 1 rc=0\nHS_SVC 2 check\nHS_EVENT 1 5 start 2 -\nO2 ok\n",
        // What the guest writes when the time for faults begins and ends.
        "HS_JOB 1 rc=0\nHS_SVC 2 check\nHS_EVENT 1 5 start 2 -\nHS_EVENT 2 6 go - -\nHS_EVENT 3 7 over - -\n",
        "HS_SVC 0 db\nHS_SVC_END 0 0\nHS_SVC 1 web\nHS_READY\nHS_JOB 1 rc=0\nHS_SVC 2 check\n",
    ] {
        let verdict = verdict_of(&format!("{trial}HS_EXIT 0 0\n"));
        assert_eq!(verdict, Some(Verdict::Pass), "{trial}");
    }
}
