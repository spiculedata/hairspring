use crate::compose_judge::tests::shop;
use crate::compose_judge::Project;
use crate::runlog::LogEnd;
use crate::serial::parse;
use hairspring_engine::config::Config;
use hairspring_engine::verdict::Verdict;

const GO: &str = "E0 panic: boom\nE0\nE0 goroutine 7 [running]:\n";
const RUST: &str = "E1 thread 'w' panicked at src/w.rs:3:5:\nE1 no connection\n";

fn without(checks: &str) -> Project {
    let text = format!(
        "[target.a]\nkind = \"compose\"\nbackend = \"dhyve\"\npack = \"p\"\n[target.a.checks]\n{checks}\n"
    );
    let config = Config::parse(&text).unwrap();
    Project {
        checks: config.targets["a"].kind.checks(),
        ..shop()
    }
}

fn judged(project: &Project, body: &str, is_over_time: bool) -> Verdict {
    let text = format!("HS_JOB 1 rc=0\nHS_SVC 2 check\nHS_EVENT 1 5 start 2 -\n{body}");
    let serial = parse(text.as_bytes(), false);
    let judged = project.judge_log(&serial, is_over_time, LogEnd::Unchecked, 30, 0);
    judged.unwrap().verdict
}

fn ended(project: &Project, body: &str) -> Verdict {
    judged(project, &format!("{body}HS_EXIT 0 0\n"), false)
}

fn text(verdict: Verdict) -> String {
    match verdict {
        Verdict::Violation(text) => text,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_crash_of_a_service_that_goes_on_is_a_finding_although_the_test_passes() {
    assert_eq!(
        text(ended(&shop(), GO)),
        "service db printed a Go panic: \"panic: boom\""
    );
    let both = text(ended(&shop(), &format!("{RUST}{GO}")));
    assert_eq!(
        both,
        "service db printed a Go panic: \"panic: boom\"; service web printed a Rust panic: \"thread 'w' panicked at src/w.rs:3:5: no connection\""
    );
    // Only the first of each service is named.
    let twice = format!("{RUST}E1 ==3==ERROR: LeakSanitizer: detected memory leaks\n");
    assert!(!text(ended(&shop(), &twice)).contains("LeakSanitizer"));
}

#[test]
fn a_test_that_waits_for_the_crashed_service_for_ever_is_a_finding_too() {
    assert!(text(judged(&shop(), GO, true)).contains("printed a Go panic"));
    assert!(matches!(
        judged(&shop(), "O0 busy\n", true),
        Verdict::Hang(_)
    ));
}

/// Its text was a part of the finding before, so a finding that is stored already is still the same one.
#[test]
fn a_service_that_crashed_and_ended_is_said_once_and_as_before() {
    let body = format!("{GO}HS_SVC_END 0 2\n");
    assert_eq!(
        text(ended(&shop(), &body)),
        "service db ended with code 2 while the test was running: \"goroutine 7 [running]:\""
    );
    let serial = parse(
        format!("HS_JOB 1 rc=0\nHS_SVC 2 check\n{body}HS_EXIT 0 0\n").as_bytes(),
        false,
    );
    let shop = shop();
    let judged = shop
        .judge_log(&serial, false, LogEnd::Unchecked, 30, 0)
        .unwrap();
    let params = shop.bundle_params(Some(&serial), 0, &judged);
    let crash = ("service_crash.db".into(), "a Go panic: panic: boom".into());
    assert!(params.contains(&crash), "{params:?}");
}

/// An end that is no finding hides no crash.
#[test]
fn a_crash_counts_when_the_end_after_it_does_not() {
    let job = Project {
        is_job: vec![true, false, false],
        ..shop()
    };
    let body = format!("{GO}HS_SVC_END 0 0\n");
    assert!(text(ended(&job, &body)).contains("printed a Go panic"));
    let no_crash = without("crash = false");
    let aborted = "E0 db: a.c:12: main: Assertion `n > 0' failed.\nHS_SVC_END 0 134\n";
    assert!(text(ended(&no_crash, aborted)).contains("printed a failed assertion"));
}

#[test]
fn what_the_test_prints_is_for_the_test_to_judge() {
    let body = GO.replace("E0", "E2");
    assert_eq!(ended(&shop(), &body), Verdict::Pass);
}

#[test]
fn each_check_can_be_switched_off_and_the_others_stay() {
    let no_go = without("go_panic = false");
    assert_eq!(ended(&no_go, GO), Verdict::Pass);
    assert!(text(ended(&no_go, RUST)).contains("Rust panic"));
    assert!(no_go.checks_note().unwrap().contains(": go_panic."));
    assert_eq!(shop().checks_note(), None);

    let no_crash = without("crash = false");
    for signal in [4, 5, 6, 7, 8, 11, 31] {
        let body = format!("HS_SVC_END 0 {}\n", 128 + signal);
        assert!(text(ended(&shop(), &body)).contains("ended with code"));
        assert_eq!(ended(&no_crash, &body), Verdict::Pass, "{signal}");
    }
    // Any other end is one that no check was asked about.
    for code in ["0", "1", "137", "143"] {
        let said = text(ended(&no_crash, &format!("HS_SVC_END 0 {code}\n")));
        assert!(said.contains("service db ended"), "{said}");
    }

    let no_memory = without("memory = false");
    let killed = "HS_SVC_OOM 0 limit 10 100\n";
    for body in [killed.to_string(), format!("{killed}HS_SVC_END 0 137\n")] {
        assert!(text(ended(&shop(), &body)).contains("used all the memory"));
        assert_eq!(ended(&no_memory, &body), Verdict::Pass, "{body}");
    }
    // A kill for memory does not hide another end.
    let other = format!("{killed}HS_SVC_END 0 1\n");
    assert!(text(ended(&no_memory, &other)).contains("ended with code 1"));
}

#[test]
fn what_a_planned_kill_makes_a_service_say_is_no_finding() {
    let stop = "HS_EVENT 2 900 stop 0 on:1\nHS_SVC 0 db\nHS_EVENT 3 950 start 0 off:1\n";
    let with_init = Project {
        has_init: vec![true; 3],
        ..shop()
    };
    // The supervisor reads what is left of the output right before it says that the service was stopped.
    let last_words = format!("O1 busy\n{GO}{stop}");
    assert_eq!(ended(&with_init, &last_words), Verdict::Pass);
    // Without an init everything in a service is killed at once, and the dead say nothing: it was before the kill.
    assert!(text(ended(&shop(), &last_words)).contains("Go panic"));
    // With anything of another's in between it was said before the stop, and it counts.
    let earlier = format!("{GO}O1 busy\n{stop}");
    assert!(text(ended(&with_init, &earlier)).contains("Go panic"));
    let afterwards = format!("{stop}{GO}");
    assert!(text(ended(&with_init, &afterwards)).contains("Go panic"));
    // Another service's stop excuses nothing.
    let others = format!("{RUST}{stop}");
    assert!(text(ended(&with_init, &others)).contains("Rust panic"));
}

/// The guest itself was short of memory, or a program's output was not whole: as ever, what decides that comes first.
#[test]
fn a_guest_without_memory_says_nothing_whatever_was_printed() {
    let body = format!("{GO}HS_SVC_OOM 0 guest\nHS_OOM\n");
    assert!(matches!(ended(&shop(), &body), Verdict::Inconclusive(_)));
}
