//! `hairspring branch` through the real command line against the stand-in VM programs, with the local store. Build the
//! stand-ins first (see dhyve_ready.rs).
#![cfg(all(unix, feature = "dhyve-fake"))]
mod common;
use common::dhyve::{text, Rig};

const CONFIG: &str = "[target.t]\nkind = \"process\"\nbackend = \"dhyve\"\ncommand = [\"/bin/app\"]\nrootfs = \"rootfs\"\ntrial_timeout_secs = 3\ncheckpoint_at = \"ready\"\n";
const PROGRAM: &str =
    "200 O started {seed}\n4000 O half way {seed}\n9000 O late {seed}\n20000 exit\n";

fn rig(name: &str, points: bool) -> Rig {
    let rig = Rig::new(name, &["user timeline"]);
    let on = if points { "branch_points = true\n" } else { "" };
    std::fs::write(rig.root.join("hairspring.toml"), format!("{CONFIG}{on}")).unwrap();
    std::fs::write(
        rig.root.join("img/initrd"),
        b"busybox HS_SEED_READ init HS_READY_FILE HS_BRANCH end",
    )
    .unwrap();
    std::fs::write(rig.root.join("fake/timeline"), PROGRAM).unwrap();
    std::fs::write(rig.root.join("fake/ctl"), "module=next\n").unwrap();
    rig
}

/// Runs seeds 101 to 104 and gives the id of the run.
fn parent(rig: &Rig) -> String {
    let args = ["test", "t", "--sweep", "--seeds", "101..105"];
    let o = rig.command(&args).output().unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let o = rig.command(&["results"]).output().unwrap();
    let said = text(&o);
    let id = said.split_whitespace().find(|w| w.starts_with("run_"));
    id.unwrap_or_else(|| panic!("{said}")).to_string()
}

fn branch(rig: &Rig, run: &str, more: &[&str]) -> (Option<i32>, String) {
    let args = [&["branch", run, "--trial", "1"], more].concat();
    let o = rig.command(&args).output().unwrap();
    (o.status.code(), text(&o))
}

#[test]
fn a_branch_is_run_stored_and_shown_and_leaves_no_save_behind() {
    let rig = rig("branch", true);
    let run = parent(&rig);
    let (code, lines) = branch(&rig, &run, &["--list-lines"]);
    assert_eq!(code, Some(0), "{lines}");
    let half = lines.lines().find(|l| l.contains("half way 102")).unwrap();
    let count = half.split_whitespace().next().unwrap();

    let by_line = [
        "--after-line",
        "half way",
        "--seeds",
        "3",
        "--first-seed",
        "500",
    ];
    let (code, said) = branch(&rig, &run, &by_line);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("(seeds 500..503)"), "{said}");
    let from = format!("branch of {run} trial 1 (seed 102), at {count} branches after the save, right after the output line `half way 102`");
    assert!(said.contains(&from), "{from}\n{said}");
    let child = said.split("as run_").nth(1).unwrap();
    let child = format!("run_{}", child.split_whitespace().next().unwrap());
    let shown = text(&rig.command(&["show", &child]).output().unwrap());
    assert!(shown.contains(&from), "{shown}");

    let (code, two) = branch(&rig, &child, &["--at", "3000", "--seeds", "2"]);
    assert_eq!(code, Some(0), "{two}");
    assert!(
        two.contains(&format!("at {count} + 3000 branches")),
        "{two}"
    );

    let left = std::fs::read_dir(rig.root.join("st")).unwrap();
    for entry in left.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let inside = std::fs::read_dir(entry.path()).map_or(0, |d| d.count());
        assert!(!name.starts_with("ckpt") || inside == 0, "{name} is left");
    }
}

#[test]
fn the_command_says_when_the_devices_differ_and_when_the_repeat_is_another_trial() {
    let rig = rig("branch-differs", true);
    let run = parent(&rig);
    let starts = |words: &str| {
        let _ = std::fs::remove_file(rig.root.join("fake/bhyve.count"));
        std::fs::write(
            rig.root.join("fake/modes"),
            format!("user timeline\n{words}\n"),
        )
        .unwrap();
    };
    let asked = ["--at", "5000", "--seeds", "2", "--first-seed", "500"];
    starts("timeline drift_devices");
    let (code, said) = branch(&rig, &run, &asked);
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.contains("devices were not in the same state"),
        "{said}"
    );
    let child = said.split("as run_").nth(1).unwrap();
    let child = format!("run_{}", child.split_whitespace().next().unwrap());
    let shown = text(&rig.command(&["show", &child]).output().unwrap());
    assert!(
        shown.contains("devices were not in the same state"),
        "{shown}"
    );
    let other = PROGRAM.replace("O late", "O  ate");
    std::fs::write(rig.root.join("fake/timeline"), other).unwrap();
    starts("timeline");
    let (code, said) = branch(&rig, &run, &asked);
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("is not the stored trial"), "{said}");
}

#[test]
fn a_seed_that_fails_from_the_point_gives_the_exit_code_of_a_violation() {
    let rig = rig("branch-violation", true);
    let run = parent(&rig);
    let _ = std::fs::remove_file(rig.root.join("fake/bhyve.count"));
    std::fs::write(
        rig.root.join("fake/modes"),
        "user timeline\ntimeline exit_odd\n",
    )
    .unwrap();
    // Trial 1 has seed 102, which passes; of the new seeds 501 fails.
    let asked = ["--at", "5000", "--seeds", "2", "--first-seed", "500"];
    let (code, said) = branch(&rig, &run, &asked);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("501"), "{said}");
}

#[test]
fn a_finding_of_a_run_with_branch_points_and_one_of_a_branch_are_checked_again() {
    let rig = rig("branch-replay", true);
    let modes = "user timeline\ntimeline exit_odd\n";
    std::fs::write(rig.root.join("fake/modes"), modes).unwrap();
    let again = || {
        let _ = std::fs::remove_file(rig.root.join("fake/bhyve.count"));
    };
    let run = |args: &[&str]| {
        let o = rig.command(args).output().unwrap();
        (o.status.code(), text(&o))
    };
    let (code, said) = run(&["test", "t", "--sweep", "--seeds", "101..103"]);
    assert_eq!(code, Some(1), "{said}");
    let bundles = || -> Vec<String> {
        let dir = std::fs::read_dir(rig.root.join(".hairspring/bundles")).unwrap();
        let mut all: Vec<_> = dir
            .flatten()
            .map(|e| e.path().display().to_string())
            .collect();
        all.sort();
        all
    };
    let own = bundles();
    assert_eq!(own.len(), 1, "{own:?}");
    again();
    let (code, said) = run(&["replay", &own[0]]);
    assert_eq!(code, Some(1), "{said}");
    let (_, listed) = run(&["results"]);
    let id = listed
        .split_whitespace()
        .find(|w| w.starts_with("run_"))
        .unwrap();
    again();
    let (code, said) = run(&["confirm", id, "--strict-verify"]);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("finding: verified"), "{said}");

    again();
    let asked = ["--at", "5000", "--seeds", "2", "--first-seed", "500"];
    let (code, said) = branch(&rig, id, &asked);
    assert_eq!(code, Some(1), "{said}");
    let of_branch = bundles().into_iter().find(|b| !own.contains(b)).unwrap();
    for how in ["replay", "confirm"] {
        again();
        let (code, said) = run(&[how, &of_branch]);
        assert_eq!(code, Some(1), "{how}: {said}");
    }
    // The program goes another way now: that shows nothing, and the exit code says so.
    let other = PROGRAM.replace("O late", "O  ate");
    std::fs::write(rig.root.join("fake/timeline"), other).unwrap();
    again();
    let (code, said) = run(&["replay", &of_branch]);
    assert_eq!(code, Some(3), "{said}");
    assert!(
        said.contains("inconclusive: the seed was not run")
            && said.contains("is not the stored trial"),
        "{said}"
    );
    // A bundle of an older version does not hold the way.
    let text = std::fs::read_to_string(&of_branch).unwrap();
    let old = text.lines().filter(|l| !l.starts_with("param.branch_way="));
    let old: String = old.map(|l| format!("{l}\n")).collect();
    assert_ne!(text, old);
    let path = rig.root.join("old.hairspring");
    std::fs::write(&path, old).unwrap();
    let path = path.display().to_string();
    for how in ["replay", "confirm"] {
        let (code, said) = run(&[how, &path]);
        assert_eq!(code, Some(2), "{said}");
        assert!(
            said.contains("is from an older version") && said.contains("nothing was run"),
            "{said}"
        );
    }
}

#[test]
fn a_branch_runs_its_seeds_one_at_a_time_where_several_at_once_are_asked_for() {
    let rig = rig("branch-three", true);
    for (name, value) in [
        ("hw.pagesize", "4096"),
        ("vm.stats.vm.v_free_count", "16777216"),
        ("vm.stats.vm.v_inactive_count", "0"),
    ] {
        std::fs::write(rig.root.join(format!("fake/sysctl-{name}")), value).unwrap();
    }
    let run = parent(&rig);
    let o = rig
        .command(&[
            "branch", &run, "--trial", "1", "--at", "5000", "--seeds", "4",
        ])
        .env("HAIRSPRING_DHYVE_SEEDS_AT_ONCE", "3")
        .output()
        .unwrap();
    let said = text(&o);
    assert_eq!(o.status.code(), Some(0), "{said}");
    assert!(
        said.contains("the seeds of a branch run one at a time"),
        "{said}"
    );
}

#[test]
fn what_cannot_be_branched_is_refused_with_the_reason() {
    let off = rig("branch-off", false);
    let run = parent(&off);
    let (code, said) = branch(&off, &run, &["--at", "100"]);
    assert_eq!(code, Some(2));
    assert!(
        said.contains("does not have `branch_points = true`"),
        "{said}"
    );
    let (code, said) = branch(&off, &run, &[]);
    assert_eq!(code, Some(2));
    assert!(
        said.contains("--at") && said.contains("--after-line"),
        "{said}"
    );
}
