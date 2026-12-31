//! `hairspring bugs`: a stored run's failures, each way of failing shown once.
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "hairspring-cli-bugs-{name}-{}-{}",
        std::process::id(),
        hairspring_store::now_ms()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn hairspring(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hairspring"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("binary runs")
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

/// Sweeps `target` over five seeds and gives the id of the stored run.
fn swept(dir: &Path, target: &str) -> String {
    let sweep = [
        "test",
        target,
        "--sweep",
        "--trials",
        "5",
        "--seed",
        "7",
        "--budget-steps",
        "50000000",
    ];
    hairspring(dir, &sweep);
    let listed = out(&hairspring(dir, &["results"]));
    listed.split_whitespace().next().expect("a run").to_string()
}

#[test]
fn five_failing_seeds_that_fail_alike_are_shown_once_with_the_command_that_repeats_the_first() {
    let d = scratch("one");
    let run = swept(&d, "lock-lease");
    let o = hairspring(&d, &["bugs", &run]);
    let s = out(&o);
    assert_eq!(o.status.code(), Some(0), "{s}");
    assert!(
        s.contains("1 way of failing in 5 failing trials (5 trials looked at)"),
        "{s}"
    );
    assert!(s.contains("1. 5 trials, seeds 7, 8, 9, 10, 11"), "{s}");
    assert!(
        s.contains("hairspring test lock-lease --sweep --seeds 7..8"),
        "{s}"
    );
    assert!(
        s.contains("no output of a passing trial could be read"),
        "{s}"
    );
    assert!(s.contains("not proof"), "{s}");
    let again = hairspring(&d, &["test", "lock-lease", "--sweep", "--seeds", "7..8"]);
    assert_eq!(
        again.status.code(),
        Some(1),
        "the command it names fails again"
    );
}

#[test]
fn a_run_with_no_failure_says_so_and_does_not_say_there_are_no_bugs() {
    let d = scratch("none");
    let run = swept(&d, "pubsub-atomic");
    let o = hairspring(&d, &["bugs", &run]);
    let s = out(&o);
    assert_eq!(o.status.code(), Some(0), "{s}");
    assert!(s.contains("no trial failed"), "{s}");
}

#[test]
fn a_failed_run_that_stored_no_trials_is_not_called_one_with_no_failure() {
    let d = scratch("search");
    let o = hairspring(&d, &["test", "lock-lease", "--seed", "7"]);
    assert_eq!(o.status.code(), Some(1));
    let listed = out(&hairspring(&d, &["results"]));
    let run = listed.split_whitespace().next().expect("a run").to_string();
    let s = out(&hairspring(&d, &["bugs", &run]));
    assert!(!s.contains("no trial failed"), "{s}");
    assert!(s.contains("stored no trials"), "{s}");
    assert!(
        s.contains(&format!("1 stored failure: see hairspring show {run}")),
        "{s}"
    );
}

#[test]
fn json_is_one_document_with_guest_text_apart() {
    let d = scratch("json");
    let run = swept(&d, "lock-lease");
    let o = hairspring(&d, &["bugs", &run, "--json"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["groups"][0]["trials"], 5);
    assert_eq!(v["groups"][0]["seeds"][0], "7");
    assert!(v["groups"][0]["guest"]["failed"][0].is_string());
}

#[test]
fn an_unknown_run_is_an_error() {
    let d = scratch("unknown");
    let o = hairspring(&d, &["bugs", "run_0000000000000000"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("no stored run"));
}
