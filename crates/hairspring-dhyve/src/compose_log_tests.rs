use super::*;

fn lines(items: &[&str]) -> Vec<Vec<u8>> {
    items.iter().map(|l| l.as_bytes().to_vec()).collect()
}

fn text(lines: &[Vec<u8>]) -> Vec<String> {
    let text = |l: &Vec<u8>| String::from_utf8_lossy(l).into_owned();
    lines.iter().map(text).collect()
}

#[test]
fn each_service_has_its_own_output_in_the_order_it_was_written() {
    let log = ComposeLog::of_trial(
        &lines(&[
            "HS_JOB 1 rc=0",
            "O0 a",
            "E2 oops",
            "O0+ long ",
            "E0 err",
            "O2 x\\x0ay",
            "O0 line",
            "O11 not a service",
        ]),
        3,
    );
    assert_eq!(text(&log.services[0].output), ["a", "err", "long line"]);
    assert_eq!(text(&log.services[2].output), ["oops", "x\ny"]);
    assert!(log.services[1].output.is_empty());
    assert!(log.has_stray, "a frame of a service that is not there");
    assert_eq!(log.malformed, 0);
}

#[test]
fn a_line_that_never_ends_and_a_bad_escape_are_counted() {
    let log = ComposeLog::of_trial(&lines(&["O0+ half", "E1 \\q"]), 2);
    assert_eq!(log.malformed, 2);
    assert_eq!(log.services[0].last_line().as_deref(), Some("half"));
}

#[test]
fn the_supervisors_lines_are_read_strictly_and_never_from_a_frame() {
    let read = |line: &str| ComposeLog::of_trial(&lines(&["HS_JOB 1 rc=0", line]), 2);
    let log = read("HS_SVC_END 1 137");
    assert_eq!((log.services[1].end, log.has_stray), (Some(137), false));
    assert_eq!(
        read("HS_SVC_OOM 0 limit 10 100").services[0].killed,
        Some(Killed::Limit)
    );
    assert_eq!(
        read("HS_SVC_OOM 0 limit 11 100").services[0].killed,
        Some(Killed::Files {
            files: 11,
            limit: 100
        })
    );
    assert_eq!(read("HS_SVC_OOM 0 guest").short_of_memory(), Some(vec![0]));
    assert_eq!(read("HS_OOM").short_of_memory(), Some(vec![]));
    assert_eq!(read("HS_CUT 1").services[1].cut, Some(Cut::Whole));
    let after = Cut::ExceptReports { vtime_ns: 77 };
    assert_eq!(read("HS_CUT 1 77").services[1].cut, Some(after));
    let both = lines(&["HS_JOB 1 rc=0", "HS_CUT 1", "HS_CUT 1 77"]);
    assert_eq!(
        ComposeLog::of_trial(&both, 2).services[1].cut,
        Some(Cut::Whole)
    );
    assert!(
        read("HS_LOST 1").services[1].lost_report && !read("HS_CUT 1 7").services[1].lost_report
    );
    for good in [
        "HS_SVC 1 check",
        "HS_EVENT 1 123 start 1 -",
        "HS_EXIT 0 0",
        "HS_EVENT 2 5 cut 0/1 -",
        "HS_EVENT 3 5 unhealthy 1 7",
        "HS_SVC_WAIT 1",
        "",
    ] {
        assert!(!read(good).has_stray, "{good}");
    }
    for bad in [
        "HS_SVC_END 2 0",
        "HS_SVC_END 1 -1",
        "HS_SVC_END 01 1",
        "HS_SVC_END 1 0 0",
        "HS_SVC_END 1",
        "HS_SVC_OOM 1 other",
        "HS_SVC_OOM 1 limit",
        "HS_SVC_OOM 1 limit 1 -1",
        "HS_SVC_WAIT 2",
        "HS_EVENT 1 1 cut 0/x -",
        "HS_EVENT 1 1 cut 2/0 -",
        "HS_CUT",
        "HS_CUT 1 x",
        "HS_CUT 1 -",
        "HS_CUT 2 7",
        "HS_CUT 1 7 8",
        "HS_LOST",
        "HS_LOST 2",
        "HS_LOST 1 7",
        "HS_EVENT x 1 a 0 -",
        "HS_EVENT 1 5 cut 0/1 - more",
        "HS_EVENT 1 5 dance 0 -",
        "HS_EVENT 1 5 cut 0 on:1",
        "HS_EVENT 1 5 start 0 on:1",
        "HS_JOB 1 rc=0",
        "HS_NEW",
        "kernel: hello",
    ] {
        let log = read(bad);
        assert!(log.has_stray, "{bad}");
        assert_eq!(log.services[1].end, None, "{bad}");
    }
    let framed = read("O0 HS_SVC_END 1 1");
    assert_eq!((framed.services[1].end, framed.has_stray), (None, false));
}

#[test]
fn only_what_comes_after_the_save_belongs_to_a_trial() {
    let console = lines(&[
        "boot",
        "HS_SVC 0 job",
        "O0 before",
        "HS_SVC_END 0 0",
        "HS_READY",
        "HS_JOB 1 rc=0",
        "O1 after",
        "HS_EXIT 0 0",
    ]);
    let trial = ComposeLog::of_trial(&console, 2);
    assert_eq!(trial.services[0], ServiceLog::default());
    assert_eq!((trial.exits, trial.has_stray), (1, false));
    let start = ComposeLog::of_start(&console, 2);
    assert_eq!(start.services[0].end, Some(0));
}

#[test]
fn a_start_that_failed_names_the_service_and_the_stage() {
    let log = ComposeLog::of_start(
        &lines(&[
            "HS_SVC 0 web",
            "O0 waiting",
            "HS_SVC_CHECK 0 7",
            "H0 cannot reach it",
            "HS_SVC_FAIL 0 unhealthy 7",
            "HS_LAUNCH_FAIL service-unhealthy 7",
        ]),
        1,
    );
    let failure = ServiceFailure {
        service: 0,
        what: "unhealthy".into(),
        number: 7,
    };
    assert_eq!(log.service_failure, Some(failure));
    assert_eq!(
        log.launch_failure,
        Some(("service-unhealthy".into(), "7".into()))
    );
    assert_eq!(text(&log.services[0].check_output), ["cannot reach it"]);
    assert_eq!(log.services[0].last_check, Some(7));
}

#[test]
fn the_log_of_events_alone_decides_which_kind_is_about_what() {
    use hairspring_core::faults::EventLog;
    for kind in EventKind::ALL.map(EventKind::as_str) {
        for (target, is_there) in [
            ("-", true),
            ("1", true),
            ("1/0", true),
            ("2", false),
            ("2/0", false),
        ] {
            for detail in ["-", "0", "on:1", "off:1", "skip:1", "at:5"] {
                let line = format!("HS_EVENT 1 5 {kind} {target} {detail}");
                let is_event = EventLog::default().read(line.as_bytes()).is_ok();
                let log = ComposeLog::of_trial(&lines(&["HS_JOB 1 rc=0", &line]), 2);
                assert_eq!(log.has_stray, !(is_event && is_there), "{line}");
            }
        }
    }
}
