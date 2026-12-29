//! A seed whose trial the run's own limit cut short did not run: it is not counted as run, and a sweep over a range the
//! user named that was cut that way with no failure is inconclusive (exit 3), never passed.
#![cfg(unix)]
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const FAKE_HERMIT: &str = "#!/bin/sh\n[ \"$1\" = \"--version\" ] && { echo 'fake-hermit 0.0'; exit 0; }\nshift\nseed=0\nwhile [ \"$1\" != \"--\" ]; do case \"$1\" in --sched-seed=*) seed=${1#--sched-seed=};; esac; shift; done\nshift\nFAKE_SCHED_SEED=$seed exec \"$@\"\n";

/// Seeds from `SLOW_FROM` up wait far longer than any budget here; the rest end at once.
const GUEST_SLOW_FROM_3: &str = "[ \"$FAKE_SCHED_SEED\" -ge 3 ] && sleep 60\nexit 0\n";
/// Only seed 3 waits; the others, including later ones, end at once.
const GUEST_SLOW_3_ONLY: &str = "[ \"$FAKE_SCHED_SEED\" -eq 3 ] && sleep 60\nexit 0\n";
/// Seed 2 prints the violation marker and then never ends.
const GUEST_MARKS_THEN_HANGS: &str = "[ \"$FAKE_SCHED_SEED\" -eq 2 ] && { echo 'HAIRSPRING_VIOLATION: broken'; sleep 60; }\nexit 0\n";

fn project(name: &str, guest: &str, parallelism: u32) -> (PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!(
        "hairspring-sweep-cut-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let hermit = dir.join("fake-hermit");
    std::fs::write(&hermit, FAKE_HERMIT).unwrap();
    std::fs::set_permissions(&hermit, std::fs::Permissions::from_mode(0o755)).unwrap();
    let project = format!(
        "[target.svc]\nkind = \"process\"\ncommand = [\"/bin/sh\", \"guest.sh\"]\nparallelism = {parallelism}\ntrial_timeout_secs = 3\n[target.svc.budget]\nmax_trials = 20\n"
    );
    std::fs::write(dir.join("hairspring.toml"), project).unwrap();
    std::fs::write(dir.join("guest.sh"), guest).unwrap();
    (dir, hermit)
}

fn run(dir: &Path, hermit: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hairspring"))
        .args(args)
        .current_dir(dir)
        .env("HAIRSPRING_HERMIT", hermit)
        .output()
        .expect("binary runs")
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn said(o: &Output) -> String {
    format!("{}{}", out(o), String::from_utf8_lossy(&o.stderr))
}

fn coverage(o: &Output) -> serde_json::Value {
    let v: serde_json::Value =
        serde_json::from_str(&out(o)).unwrap_or_else(|e| panic!("{e}: {}", said(o)));
    v[0]["outcome"]["coverage"].clone()
}

#[test]
fn a_seed_cut_by_the_run_wall_limit_is_not_run_and_the_range_is_inconclusive() {
    let (dir, hermit) = project("wall", GUEST_SLOW_FROM_3, 1);
    let o = run(
        &dir,
        &hermit,
        &[
            "test",
            "svc",
            "--sweep",
            "--seeds",
            "1..4",
            "--budget-secs",
            "2",
            "--format",
            "json",
        ],
    );
    assert_eq!(o.status.code(), Some(3), "{}", said(&o));
    let c = coverage(&o);
    assert_eq!(
        (&c["seeds_requested"], &c["seeds_run"]),
        (&3.into(), &2.into()),
        "{c}"
    );
    assert_eq!(c["next_seed"], "3", "{c}");
    assert_eq!(c["ended_because"], "time_or_step_limit", "{c}");
}

#[test]
fn a_longer_range_goes_on_from_the_cut_seed_not_the_one_after_it() {
    let (dir, hermit) = project("wall-long", GUEST_SLOW_FROM_3, 1);
    let o = run(
        &dir,
        &hermit,
        &[
            "test",
            "svc",
            "--sweep",
            "--seeds",
            "1..10",
            "--budget-secs",
            "2",
            "--format",
            "json",
        ],
    );
    assert_eq!(o.status.code(), Some(3), "{}", said(&o));
    assert_eq!(coverage(&o)["next_seed"], "3");
    assert!(said(&o).contains("--seeds 3..10"), "{}", said(&o));
}

#[test]
fn trials_side_by_side_that_end_out_of_order_count_only_the_seeds_that_ran() {
    // Seed 3 is cut by the wall limit while seed 4, started with it, ends by itself.
    let (dir, hermit) = project("parallel", GUEST_SLOW_3_ONLY, 4);
    let o = run(
        &dir,
        &hermit,
        &[
            "test",
            "svc",
            "--sweep",
            "--seeds",
            "1..5",
            "--budget-secs",
            "2",
            "--format",
            "json",
        ],
    );
    assert_eq!(o.status.code(), Some(3), "{}", said(&o));
    let c = coverage(&o);
    assert_eq!(
        (&c["seeds_requested"], &c["seeds_run"]),
        (&4.into(), &3.into()),
        "{c}"
    );
    assert_eq!(c["next_seed"], "3", "{c}");
}

#[test]
fn the_same_cut_with_no_named_range_is_still_passed_with_the_line() {
    let (dir, hermit) = project("unnamed", GUEST_SLOW_FROM_3, 1);
    let o = run(
        &dir,
        &hermit,
        &[
            "test",
            "svc",
            "--sweep",
            "--seed",
            "1",
            "--budget-secs",
            "2",
        ],
    );
    assert_eq!(o.status.code(), Some(0), "{}", said(&o));
    assert!(out(&o).contains("PASSED"), "{}", out(&o));
    assert!(out(&o).contains("seeds ran"), "{}", out(&o));
}

#[test]
fn a_trial_the_run_killed_is_cut_whatever_it_had_printed_so_no_violation_and_no_bundle() {
    // The report of a killed process decides nothing (docs/guest-protocol.md). With 2 s of run and a 3 s trial limit,
    // the run's clock kills seed 2.
    let (dir, hermit) = project("marker-cut", GUEST_MARKS_THEN_HANGS, 1);
    let o = run(
        &dir,
        &hermit,
        &[
            "test",
            "svc",
            "--sweep",
            "--seeds",
            "1..5",
            "--budget-secs",
            "2",
            "--format",
            "json",
        ],
    );
    assert_eq!(o.status.code(), Some(3), "{}", said(&o));
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    assert_eq!(v[0]["outcome"]["status"], "inconclusive", "{v}");
    assert!(v[0]["outcome"]["failure"].is_null(), "{v}");
    assert_eq!(v[0]["outcome"]["coverage"]["next_seed"], "2", "{v}");
    assert!(
        !dir.join(".hairspring/bundles").exists()
            || std::fs::read_dir(dir.join(".hairspring/bundles"))
                .unwrap()
                .next()
                .is_none()
    );
}

#[test]
fn the_same_program_given_time_to_reach_its_own_limit_is_judged_as_it_is_on_main() {
    // 20 s of run and a 3 s trial limit: seed 2 runs to its own time-out, which is inconclusive (not a violation, since
    // hang_is_violation is off), and the sweep says PASSED with the inconclusive trial counted. This is not changed here.
    let (dir, hermit) = project("marker-own", GUEST_MARKS_THEN_HANGS, 1);
    let o = run(
        &dir,
        &hermit,
        &[
            "test",
            "svc",
            "--sweep",
            "--seeds",
            "1..4",
            "--budget-secs",
            "20",
        ],
    );
    assert_eq!(o.status.code(), Some(0), "{}", said(&o));
    assert!(out(&o).contains("PASSED"), "{}", out(&o));
    assert!(out(&o).contains("1 inconclusive"), "{}", out(&o));
}

#[test]
fn a_cut_seed_with_later_seeds_that_ran_names_no_range_with_a_hole_in_it() {
    let (dir, hermit) = project("hole", GUEST_SLOW_3_ONLY, 4);
    let o = run(
        &dir,
        &hermit,
        &[
            "test",
            "svc",
            "--sweep",
            "--seeds",
            "1..5",
            "--budget-secs",
            "2",
        ],
    );
    assert_eq!(o.status.code(), Some(3), "{}", said(&o));
    let line = out(&o)
        .lines()
        .find(|l| l.contains("seeds ran"))
        .expect("the line")
        .to_string();
    assert!(line.contains("3 of 4 seeds ran because"), "{line}");
    assert!(
        !line.contains("(1..") && !line.contains("were not run"),
        "{line}"
    );
    assert!(
        line.contains("the lowest seed that did not run is 3"),
        "{line}"
    );
    assert!(line.contains("--seeds 3..5"), "{line}");
}
