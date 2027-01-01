use super::*;
use crate::compose_judge::tests::shop;

fn log(items: &[&str]) -> ComposeLog {
    let lines: Vec<Vec<u8>> = items.iter().map(|l| l.as_bytes().to_vec()).collect();
    ComposeLog::of_start(&lines, 3)
}

fn failed(items: &[&str]) -> String {
    let error = start_failure(&log(items), &shop()).unwrap();
    assert_eq!(error.kind, InfraKind::Compose);
    error.to_string()
}

#[test]
fn a_service_that_never_became_healthy_is_named_with_its_check_and_its_last_output() {
    let said = failed(&[
        "O1 connecting to db",
        "E1 no route",
        "O0 fine",
        "H1 connection refused",
        "HS_SVC_FAIL 1 unhealthy 1",
        "HS_LAUNCH_FAIL service-unhealthy 1",
    ]);
    assert_eq!(
        said,
        "Service web never became healthy. No seed was run; this is not a finding. Its health check last ended with 1. The check said: \"connection refused\". The last output of web: connecting to db | no route"
    );
    let late = failed(&[
        "HS_SVC_FAIL 1 unhealthy 124",
        "HS_LAUNCH_FAIL service-unhealthy 124",
    ]);
    assert!(
        late.contains("took longer than it may") && late.ends_with("web printed nothing."),
        "{late}"
    );
}

#[test]
fn other_ends_of_the_start_say_what_happened_and_that_it_is_no_finding() {
    for (lines, says) in [
        (
            [
                "HS_SVC_FAIL 0 ended 137",
                "HS_LAUNCH_FAIL service-ended 137",
            ],
            "Service db ended with code 137 (signal 9) before",
        ),
        (
            ["HS_SVC_FAIL 0 oom 0", "HS_LAUNCH_FAIL oom-before-ready 0"],
            "Raise `memory_mib`",
        ),
        (
            ["HS_SVC_FAIL 2 exec 2", "HS_LAUNCH_FAIL service-setup 2"],
            "Service check could not be started: its program is not in its image",
        ),
        (
            ["HS_SVC_FAIL 1 bind 22", "HS_LAUNCH_FAIL service-setup 22"],
            "step bind failed with error 22",
        ),
        (
            [
                "HS_SVC_FAIL 0 setup-memory 12",
                "HS_LAUNCH_FAIL service-setup 12",
            ],
            "the first files of its volumes do not fit its memory limit",
        ),
        (
            [
                "HS_SVC_FAIL 0 etc-readonly 30",
                "HS_LAUNCH_FAIL service-setup 30",
            ],
            "its /etc cannot be written to",
        ),
        (
            [
                "HS_SVC_FAIL 0 run-readonly 30",
                "HS_LAUNCH_FAIL service-setup 30",
            ],
            "Make an empty folder `hairspring` part of what is mounted there",
        ),
        (
            ["", "HS_LAUNCH_FAIL plan-key 7"],
            "(stage plan-key, line 7)",
        ),
        (["", "HS_LAUNCH_FAIL network 95"], "stage network, error 95"),
        (["", "HS_LAUNCH_FAIL unpack 0"], "did not unpack all"),
        (
            ["", "HS_LAUNCH_FAIL faults-kernel 6002"],
            "needs Linux 6.7 or later for faults, and it has 6.2:",
        ),
        (
            ["", "HS_LAUNCH_FAIL faults-kernel 0"],
            "needs Linux 6.7 or later for faults: an older one",
        ),
        (
            ["", "HS_LAUNCH_FAIL faults-pipe 95"],
            "could not make `/dev/hs`",
        ),
        (
            ["", "HS_LAUNCH_FAIL oom-before-ready 0"],
            "ran out of memory",
        ),
        (
            ["", "HS_LAUNCH_FAIL something-new 1"],
            "stage something-new, error 1",
        ),
    ] {
        let said = failed(&lines);
        assert!(said.contains(says), "{lines:?}: {said}");
        assert!(said.contains(NO_SEED), "{said}");
        assert!(said.chars().count() <= 500, "{}", said.len());
    }
    assert!(start_failure(&log(&["HS_READY"]), &shop()).is_none());
}

#[test]
fn a_clock_that_cannot_go_back_says_which_fault_and_what_to_do() {
    let said = |items: &[&str]| trial_failure(&log(items), &shop()).unwrap();
    let text = said(&["HS_LAUNCH_FAIL faults-clock 4"]);
    assert!(
        text.contains("fault 4") && text.contains("Leave the kind `clock` out"),
        "{text}"
    );
    assert!(said(&["HS_LAUNCH_FAIL faults-ask 0"]).contains("the line `quiet` or `go`"));
    assert!(said(&["HS_LAUNCH_FAIL clock 22"]).contains("stage clock, error 22"));
}

#[test]
fn a_start_that_took_too_long_names_the_services_that_were_waited_for() {
    let log = log(&["HS_SVC 0 db", "HS_SVC_CHECK 0 2", "O0 recovering"]);
    let said = not_ready_in_time(900, &log, &shop()).to_string();
    assert!(
        said.starts_with("The services were not ready within 900 seconds"),
        "{said}"
    );
    assert!(
        said.contains("Still waiting for: db (health check: 2), web (not started)."),
        "{said}"
    );
    assert!(
        said.ends_with("The last output of db: recovering"),
        "{said}"
    );
    let full = not_ready_log_full(12, None, &shop()).to_string();
    assert!(
        full.contains("console log was full") && full.contains(NO_SEED),
        "{full}"
    );
}

#[test]
fn a_job_that_the_guest_says_it_waits_for_is_named() {
    let log = log(&[
        "HS_SVC 0 db",
        "HS_SVC_CHECK 0 0",
        "HS_SVC 1 web",
        "HS_SVC_WAIT 1",
        "HS_SVC_WAIT 1",
    ]);
    let mut project = shop();
    project.has_check = vec![true, false, false]; // web is a job that another service waits for
    let said = not_ready_in_time(300, &log, &project).to_string();
    assert!(said.contains("Still waiting for: web"), "{said}");
}

#[test]
fn a_one_shot_service_that_nobody_waits_for_is_told_what_to_do() {
    let said = failed(&["HS_SVC_FAIL 0 ended 0", "HS_LAUNCH_FAIL service-ended 0"]);
    assert!(said.contains("service_completed_successfully"), "{said}");
}
