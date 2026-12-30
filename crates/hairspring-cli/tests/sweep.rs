//! `hairspring test --sweep`: the whole trial budget runs past every failure, and the report states a rate.
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "hairspring-cli-sweep-{name}-{}-{}",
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

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

/// A sweep of the demo that fails at every seed from 7, with room in its step budget for every trial.
const FAILING: &[&str] = &[
    "test",
    "lock-lease",
    "--sweep",
    "--budget-steps",
    "50000000",
];

fn with<'a>(base: &[&'a str], more: &[&'a str]) -> Vec<&'a str> {
    base.iter().chain(more).copied().collect()
}

#[test]
fn a_sweep_runs_the_whole_trial_budget_past_its_failures_and_exits_1() {
    let d = scratch("fail");
    let o = hairspring(&d, &with(FAILING, &["--trials", "5", "--seed", "7"]));
    assert_eq!(o.status.code(), Some(1), "{}{}", out(&o), err(&o));
    let s = out(&o);
    assert!(s.contains("FAILED") && s.contains("lock-lease"), "{s}");
    assert!(s.contains("  sweep: 5 trials:"), "{s}");
    assert!(s.contains("  failing seeds: 7, 8"), "{s}");
    assert!(s.contains("Wilson 95% interval"), "{s}");
    assert!(!s.contains("first hit"), "{s}");
    let bundles = std::fs::read_dir(d.join(".hairspring/bundles"))
        .unwrap()
        .count();
    assert_eq!(bundles, 1, "one bundle, for the lowest failing seed");
}

#[test]
fn a_sweep_of_a_correct_target_exits_0_and_states_an_upper_bound_not_a_bare_rate() {
    let d = scratch("pass");
    let o = hairspring(
        &d,
        &[
            "test",
            "pubsub-atomic",
            "--sweep",
            "--trials",
            "3",
            "--seed",
            "1",
            "--budget-steps",
            "1000000",
        ],
    );
    assert_eq!(o.status.code(), Some(0), "{}{}", out(&o), err(&o));
    let s = out(&o);
    assert!(s.contains("PASSED"), "{s}");
    assert!(s.contains("  sweep: 3 trials: 3 pass, 0 violation"), "{s}");
    assert!(
        s.contains("  hits: 0/3 rated trials, exact one-sided 95% upper bound"),
        "{s}"
    );
}

#[test]
fn a_seed_range_names_the_trials_and_the_seeds_they_run() {
    let d = scratch("range");
    let o = hairspring(&d, &with(FAILING, &["--seeds", "7..10"]));
    assert_eq!(o.status.code(), Some(1), "{}{}", out(&o), err(&o));
    let s = out(&o);
    assert!(s.contains("sweeping lock-lease (seeds 7..10)"), "{s}");
    assert!(s.contains("  sweep: 3 trials:"), "{s}");
    assert!(s.contains("  failing seeds: 7, 8, 9\n"), "{s}");
}

#[test]
fn a_sweep_reports_where_it_ended_when_its_step_budget_cut_it_short() {
    let d = scratch("short");
    let o = hairspring(
        &d,
        &[
            "test",
            "pubsub-atomic",
            "--sweep",
            "--trials",
            "10",
            "--budget-steps",
            "150000",
        ],
    );
    // The user named 10 trials and 1 ran, with no failure: not a pass, and the exit status is the inconclusive one.
    assert_eq!(o.status.code(), Some(3), "{}{}", out(&o), err(&o));
    let s = out(&o);
    assert!(s.contains("INCONCLUSIVE"), "{s}");
    assert!(!s.contains("PASSED"), "{s}");
    assert!(
        s.contains("note: ended after 2 of 10 trials, before its trial budget"),
        "{s}"
    );
}

#[test]
fn a_sweep_that_ran_every_trial_has_no_budget_note() {
    let d = scratch("full");
    let o = hairspring(&d, &with(FAILING, &["--trials", "3", "--seed", "7"]));
    assert!(!out(&o).contains("note: ended after"), "{}", out(&o));
}

#[test]
fn the_json_outcome_carries_the_sweep_summary_with_seeds_as_strings() {
    let d = scratch("json");
    let o = hairspring(
        &d,
        &with(
            FAILING,
            &["--trials", "4", "--seed", "7", "--format", "json"],
        ),
    );
    let v: serde_json::Value = serde_json::from_str(&out(&o)).expect("json output parses");
    let sweep = &v[0]["outcome"]["sweep"];
    assert_eq!(sweep["trials"], 4, "{v}");
    assert_eq!(sweep["first_failing_seeds"][0], "7");
    assert_eq!(v[0]["outcome"]["stopped_at_first_failure"], false);
}

#[test]
fn without_sweep_a_run_stops_at_its_first_failure_and_has_no_sweep_section() {
    let d = scratch("search");
    let o = hairspring(&d, &["test", "lock-lease", "--seed", "7"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(!out(&o).contains("sweep:"), "{}", out(&o));
}

#[test]
fn trials_and_seeds_are_refused_without_sweep() {
    let d = scratch("needs-sweep");
    for args in [
        &["test", "lock-lease", "--trials", "5"][..],
        &["test", "lock-lease", "--seeds", "1..5"][..],
    ] {
        let o = hairspring(&d, args);
        assert_eq!(o.status.code(), Some(2), "{args:?}");
        assert!(err(&o).contains("--sweep"), "{}", err(&o));
    }
}

#[test]
fn a_sweep_whose_seeds_would_run_past_the_largest_seed_is_refused() {
    let d = scratch("wrap");
    let o = hairspring(
        &d,
        &with(
            FAILING,
            &["--trials", "3", "--seed", "18446744073709551615"],
        ),
    );
    assert_eq!(o.status.code(), Some(2), "{}{}", out(&o), err(&o));
    assert!(err(&o).contains("largest seed"), "{}", err(&o));
    assert!(out(&o).is_empty(), "nothing ran");
    let ok = hairspring(
        &d,
        &with(
            FAILING,
            &["--trials", "3", "--seed", "18446744073709551613"],
        ),
    );
    assert_eq!(ok.status.code(), Some(1), "{}{}", out(&ok), err(&ok));
    assert!(
        out(&ok).contains("seeds 18446744073709551613..18446744073709551616"),
        "{}",
        out(&ok)
    );
}

#[test]
fn a_bad_seed_range_or_trial_count_is_refused_before_anything_runs() {
    let d = scratch("bad-range");
    let bad: [&[&str]; 8] = [
        &["--seeds", "10..7"],
        &["--seeds", "7..7"],
        &["--seeds", "abc"],
        &["--seeds", "1..10002"],
        &["--seeds", "1..5", "--seed", "3"],
        &["--seeds", "1..5", "--trials", "2"],
        &["--trials", "0"],
        &["--trials", "10001"],
    ];
    for extra in bad {
        let o = hairspring(&d, &with(&["test", "lock-lease", "--sweep"], extra));
        assert_eq!(
            o.status.code(),
            Some(2),
            "{extra:?}: {}{}",
            out(&o),
            err(&o)
        );
        assert!(out(&o).is_empty(), "nothing ran: {extra:?}");
    }
}

// ---- a sweep that stopped before its seeds were run says so, in every format ----------------------------------------

/// The demo sweep that its step budget cuts to 1 of 10 trials (seeds 5..15 asked for, 5 run).
fn short_sweep<'a>(more: &[&'a str]) -> Vec<&'a str> {
    let mut args = vec![
        "test",
        "pubsub-atomic",
        "--sweep",
        "--seeds",
        "5..15",
        "--budget-steps",
        "150000",
    ];
    args.extend_from_slice(more);
    args
}

#[test]
fn the_json_of_a_sweep_cut_short_says_how_many_seeds_ran_why_and_where_to_go_on() {
    let d = scratch("cov-json");
    let o = hairspring(&d, &short_sweep(&["--format", "json"]));
    let v: serde_json::Value = serde_json::from_str(&out(&o)).expect("json output parses");
    let c = &v[0]["outcome"]["coverage"];
    assert_eq!(c["seeds_requested"], 10, "{v}");
    assert_eq!(c["seeds_run"], 1, "{v}");
    assert_eq!(c["first_seed"], "5", "{v}");
    assert_eq!(c["next_seed"], "6", "{v}");
    assert_eq!(c["ended_because"], "time_or_step_limit", "{v}");
    // Nothing that was there is renamed. The range was named, so the status is not "passed".
    // `trials` counts every judged row, the cut one too; `seeds_run` counts only the seeds that ran.
    assert_eq!(v[0]["outcome"]["trials"], 2);
    assert_eq!(v[0]["outcome"]["status"], "inconclusive");
}

#[test]
fn a_sweep_cut_short_says_so_in_one_line_on_standard_error_when_the_output_is_json() {
    let d = scratch("cov-err");
    let o = hairspring(&d, &short_sweep(&["--format", "json"]));
    let e = err(&o);
    assert!(
        e.contains("1 of 10 seeds ran (5..6)") && e.contains("seeds 6..15 were not run"),
        "{e}"
    );
    assert!(e.contains("--seeds 6..15"), "{e}");
    assert_eq!(
        e.lines().filter(|l| l.contains("seeds ran")).count(),
        1,
        "{e}"
    );
}

#[test]
fn a_sweep_cut_short_says_so_in_the_text_output_too() {
    let d = scratch("cov-text");
    let o = hairspring(&d, &short_sweep(&[]));
    let s = out(&o);
    assert!(
        s.contains("1 of 10 seeds ran (5..6)") && s.contains("seeds 6..15 were not run"),
        "{s}"
    );
    assert!(s.contains("not a result for the seeds 5..15"), "{s}");
}

#[test]
fn a_sweep_that_ran_every_seed_has_no_coverage_line_and_a_complete_record() {
    let d = scratch("cov-full");
    let o = hairspring(
        &d,
        &with(
            FAILING,
            &["--trials", "3", "--seed", "7", "--format", "json"],
        ),
    );
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    let c = &v[0]["outcome"]["coverage"];
    assert_eq!(
        (&c["seeds_requested"], &c["seeds_run"]),
        (&3.into(), &3.into()),
        "{v}"
    );
    assert_eq!(c["ended_because"], "complete");
    assert!(c["next_seed"].is_null(), "{v}");
    assert!(!err(&o).contains("seeds ran"), "{}", err(&o));
}

#[test]
fn a_run_that_is_not_a_sweep_has_no_coverage() {
    let d = scratch("cov-search");
    let o = hairspring(
        &d,
        &["test", "lock-lease", "--seed", "7", "--format", "json"],
    );
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    assert!(v[0]["outcome"].get("coverage").is_none(), "{v}");
}

#[test]
fn a_named_seed_range_cut_short_with_no_failure_exits_3_and_is_never_called_passed() {
    let d = scratch("cov-exit");
    let o = hairspring(&d, &short_sweep(&["--format", "json"]));
    assert_eq!(o.status.code(), Some(3), "{}{}", out(&o), err(&o));
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    assert_eq!(v[0]["outcome"]["status"], "inconclusive", "{v}");
    assert_eq!(v[0]["outcome"]["coverage"]["range_named"], true, "{v}");
}

#[test]
fn a_named_trial_count_cut_short_with_no_failure_exits_3_too() {
    let d = scratch("cov-exit-trials");
    let o = hairspring(
        &d,
        &[
            "test",
            "pubsub-atomic",
            "--sweep",
            "--trials",
            "10",
            "--budget-steps",
            "150000",
        ],
    );
    assert_eq!(o.status.code(), Some(3), "{}{}", out(&o), err(&o));
}

#[test]
fn a_sweep_with_no_named_range_that_the_budget_cut_short_still_exits_0_and_says_passed() {
    let d = scratch("cov-unnamed");
    let o = hairspring(
        &d,
        &[
            "test",
            "pubsub-atomic",
            "--sweep",
            "--budget-steps",
            "150000",
        ],
    );
    assert_eq!(o.status.code(), Some(0), "{}{}", out(&o), err(&o));
    let s = out(&o);
    assert!(s.contains("PASSED"), "{s}");
    assert!(
        s.contains("seeds ran"),
        "the coverage line is still printed: {s}"
    );
}

#[test]
fn a_failure_found_in_a_cut_short_named_range_still_exits_1() {
    let d = scratch("cov-fail");
    let o = hairspring(
        &d,
        &with(FAILING, &["--seeds", "7..40", "--budget-secs", "1"]),
    );
    // Whether or not the wall clock cut it, a failure keeps exit 1.
    assert_eq!(o.status.code(), Some(1), "{}{}", out(&o), err(&o));
}

#[test]
fn a_seed_that_got_only_what_was_left_of_the_step_budget_did_not_run() {
    // Seed 5 has a whole round of 100,000 steps; seed 6 is left one step, so it did not run.
    let d = scratch("cov-steps-left");
    let o = hairspring(
        &d,
        &[
            "test",
            "pubsub-atomic",
            "--sweep",
            "--seeds",
            "5..7",
            "--budget-steps",
            "100001",
            "--format",
            "json",
        ],
    );
    assert_eq!(o.status.code(), Some(3), "{}{}", out(&o), err(&o));
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    let c = &v[0]["outcome"]["coverage"];
    assert_eq!(
        (&c["seeds_requested"], &c["seeds_run"]),
        (&2.into(), &1.into()),
        "{v}"
    );
    assert_eq!(c["next_seed"], "6", "{v}");
    assert_eq!(v[0]["outcome"]["status"], "inconclusive", "{v}");
}

#[test]
fn show_reads_a_stored_cut_short_range_as_the_command_that_ran_it_did() {
    use hairspring_store::{SqliteStore, Store};
    let d = scratch("cov-show");
    let args = short_sweep(&[]);
    let ran = hairspring(&d, &args);
    assert_eq!(ran.status.code(), Some(3), "{}{}", out(&ran), err(&ran));
    let store = SqliteStore::open(&d.join(".hairspring/hairspring.db")).unwrap();
    let run = store.list_runs(1).unwrap().remove(0);
    assert_eq!(
        run.state.as_str(),
        "inconclusive",
        "the stored state agrees with the exit code"
    );
    let shown = hairspring(&d, &["show", &run.id]);
    let s = out(&shown);
    assert!(s.contains("INCONCLUSIVE"), "{s}");
    assert!(!s.contains("PASSED"), "{s}");
    assert!(s.contains("1 of 10 seeds ran (5..6)"), "{s}");
}

#[test]
fn a_named_range_in_which_every_seed_was_cut_is_inconclusive_not_an_error() {
    // Under a whole round of steps every round is cut, so no seed ran.
    let d = scratch("cov-none-ran");
    let o = hairspring(
        &d,
        &[
            "test",
            "pubsub-atomic",
            "--sweep",
            "--seeds",
            "5..7",
            "--budget-steps",
            "50000",
            "--format",
            "json",
        ],
    );
    assert_eq!(o.status.code(), Some(3), "{}{}", out(&o), err(&o));
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    assert_eq!(v[0]["outcome"]["status"], "inconclusive", "{v}");
    assert_eq!(v[0]["outcome"]["coverage"]["seeds_run"], 0, "{v}");
    assert_eq!(v[0]["outcome"]["coverage"]["next_seed"], "5", "{v}");
}

#[test]
fn the_same_sweep_with_no_named_range_stays_an_error_because_nothing_was_tested() {
    // The existing rule: a sweep with no rated trial tested nothing. Only a named range reads as inconclusive.
    let d = scratch("cov-none-ran-unnamed");
    let o = hairspring(
        &d,
        &[
            "test",
            "pubsub-atomic",
            "--sweep",
            "--seed",
            "5",
            "--budget-steps",
            "50000",
        ],
    );
    assert_eq!(o.status.code(), Some(2), "{}{}", out(&o), err(&o));
    assert!(out(&o).contains("nothing was tested"), "{}", out(&o));
}
