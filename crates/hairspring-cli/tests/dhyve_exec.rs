//! `hairspring exec` and `hairspring copy` through the real command line against the stand-in VM programs, with the local store. Build
//! the stand-ins first (see dhyve_ready.rs).
#![cfg(all(unix, feature = "dhyve-fake"))]
mod common;
use common::dhyve::{text, Rig};
use std::os::unix::fs::PermissionsExt;

const CONFIG: &str = "[target.t]\nkind = \"process\"\nbackend = \"dhyve\"\ncommand = [\"/bin/app\"]\nrootfs = \"rootfs\"\ntrial_timeout_secs = 3\ncheckpoint_at = \"ready\"\nbranch_points = true\n";
const PROGRAM: &str = "200 O started {seed}\n4000 O half way {seed}\n20000 exit\n";
const LOG: &str = ".hairspring/exec.log";

/// A rig whose run has seeds 101 to 104, and the id of the run.
fn rig(name: &str) -> (Rig, String) {
    let rig = Rig::new(name, &["user timeline"]);
    let put = |path: &str, bytes: &str| std::fs::write(rig.root.join(path), bytes).unwrap();
    put("hairspring.toml", CONFIG);
    put(
        "img/initrd",
        "busybox HS_SEED_READ init HS_READY_FILE HS_BRANCH HS_ASK_END end",
    );
    put("fake/timeline", PROGRAM);
    put("fake/ctl", "cpu_entry=long\n");
    let args = ["test", "t", "--sweep", "--seeds", "101..105"];
    let o = rig.command(&args).output().unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let said = text(&rig.command(&["results"]).output().unwrap());
    let id = said.split_whitespace().find(|w| w.starts_with("run_"));
    let id = id.unwrap_or_else(|| panic!("{said}")).to_string();
    (rig, id)
}

/// One of the two commands with the switch on, after the guest was told what to answer.
fn use_it(rig: &Rig, answer: &str, args: &[&str]) -> (Option<i32>, String) {
    std::fs::write(rig.root.join("fake/ask_answer"), answer).unwrap();
    let mut c = rig.command(args);
    let o = c.env("HAIRSPRING_ALLOW_EXEC", "1").output().unwrap();
    (o.status.code(), text(&o))
}

fn exec<'a>(run: &'a str, command: &[&'a str]) -> Vec<&'a str> {
    let head = ["exec", run, "--trial", "1", "--at", "5000", "--"];
    [&head, command].concat()
}

fn copy<'a>(run: &'a str, more: &[&'a str]) -> Vec<&'a str> {
    [
        &["copy", run, "--trial", "1", "--after-line", "half way"],
        more,
    ]
    .concat()
}

fn starts(rig: &Rig) -> usize {
    let log = std::fs::read_to_string(rig.root.join("fake/starts.log")).unwrap();
    log.lines().count()
}

fn log(rig: &Rig) -> Vec<serde_json::Value> {
    std::fs::read_to_string(rig.root.join(LOG))
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn a_command_shows_its_output_as_an_experiment_and_stores_nothing() {
    let (rig, run) = rig("exec");
    let shown = |args: &[&str]| text(&rig.command(args).output().unwrap());
    let before = (shown(&["results"]), shown(&["show", &run]));
    let answer = "A name \\x1b[31m| id\nB careful\nHS_ASK_END 7 0 30 1 0\n";
    let (code, said) = use_it(&rig, answer, &exec(&run, &["psql", "-c", "select 1"]));
    assert_eq!(code, Some(0), "the command's own code is not ours: {said}");
    let head = format!("EXPERIMENT, not a test result: a copy of {run} trial 1 (seed 102), at 5000 branches after the save.");
    assert!(said.contains(&head), "{said}");
    assert!(
        said.contains("out | name ?[31m| id\nerr | careful\n"),
        "{said}"
    );
    assert!(
        said.contains("exit code: 7") && said.contains("is cut"),
        "{said}"
    );
    assert!(!said.contains('\u{1b}'));
    assert_eq!((shown(&["results"]), shown(&["show", &run])), before);

    let lines = log(&rig);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(lines[0]["event"], "start");
    assert_eq!(lines[0]["run"], run.as_str());
    assert_eq!(lines[0]["what"]["command"][2], "select 1");
    assert_eq!(
        (&lines[1]["event"], &lines[1]["code"]),
        (&"end".into(), &7.into())
    );
    let mode = std::fs::metadata(rig.root.join(LOG)).unwrap().permissions();
    assert_eq!(mode.mode() & 0o777, 0o600);

    let (code, said) = use_it(&rig, "HS_ASK_FAIL exec 2\n", &exec(&run, &["nothing"]));
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("no such program in the guest"), "{said}");
    assert_eq!(log(&rig)[3]["not_done"], "exec");
    let (_, said) = use_it(&rig, "HS_ASK_END 0 9 0 0 1\n", &exec(&run, &["sleep"]));
    assert!(said.contains("ended after its 5000 ms"), "{said}");
    let (_, said) = use_it(&rig, "HS_ASK_END 0 11 0 0 0\n", &exec(&run, &["crash"]));
    assert!(said.contains("ended by signal 11"), "{said}");
}

#[test]
fn without_the_switch_or_the_log_nothing_is_run() {
    let (rig, run) = rig("exec-off");
    let before = starts(&rig);
    for args in [exec(&run, &["ls"]), copy(&run, &["/a", "local"])] {
        for value in [None, Some("0"), Some("true")] {
            let mut c = rig.command(&args);
            c.env_remove("HAIRSPRING_ALLOW_EXEC");
            if let Some(value) = value {
                c.env("HAIRSPRING_ALLOW_EXEC", value);
            }
            let o = c.output().unwrap();
            assert_eq!(o.status.code(), Some(2));
            assert!(text(&o).contains("HAIRSPRING_ALLOW_EXEC=1"), "{}", text(&o));
        }
    }
    assert!(log(&rig).is_empty());
    std::fs::create_dir(rig.root.join(LOG)).unwrap();
    let (code, said) = use_it(&rig, "HS_ASK_END 0 0 0 0 0\n", &exec(&run, &["ls"]));
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("nothing was run"), "{said}");
    std::fs::remove_dir(rig.root.join(LOG)).unwrap();
    for (args, part) in [
        (vec!["exec", &run, "--trial", "1", "--", "ls"], "--at COUNT"),
        (
            vec!["exec", &run, "--trial", "9", "--at", "1", "--", "ls"],
            "trial 9",
        ),
        (
            vec!["exec", "run_no", "--trial", "1", "--at", "1", "--", "ls"],
            "run_no",
        ),
        (exec(&run, &[""]), "which command"),
        (copy(&run, &["etc/passwd", "local"]), "absolute"),
    ] {
        let (code, said) = use_it(&rig, "", &args);
        assert_eq!(code, Some(2), "{said}");
        assert!(said.contains(part), "{said}");
    }
    assert_eq!(starts(&rig), before, "no machine was started");
    assert!(log(&rig).is_empty());
}

#[test]
fn a_file_is_written_whole_to_the_one_place_that_was_named() {
    let (rig, run) = rig("exec-copy");
    let local = rig.root.join("local");
    let good = "F AP/+\nF Zg==\nHS_ASK_END 0 0 4 0 0\n";
    let args = copy(&run, &["/var/log/a b", "local"]);
    let (code, said) = use_it(&rig, good, &args);
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.contains("EXPERIMENT") && said.contains("wrote local (4 bytes"),
        "{said}"
    );
    assert_eq!(std::fs::read(&local).unwrap(), b"\x00\xff\xfef");
    let end = log(&rig).pop().unwrap();
    assert_eq!(end["file_sha256"].as_str().unwrap().len(), 64);

    let before = starts(&rig);
    let (code, said) = use_it(&rig, good, &args);
    assert_eq!(code, Some(2));
    assert!(said.contains("exists already"), "{said}");
    std::os::unix::fs::symlink("local", rig.root.join("link")).unwrap();
    let (code, said) = use_it(&rig, good, &copy(&run, &["--overwrite", "/a", "link"]));
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("not a regular file"), "{said}");
    assert_eq!(starts(&rig), before, "refused before a machine was started");

    let again = copy(&run, &["--overwrite", "/a", "local"]);
    let (code, said) = use_it(&rig, "F Zg==\nHS_ASK_FAIL size 27\n", &again);
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("larger than"), "{said}");
    assert_eq!(std::fs::read(&local).unwrap().len(), 4, "left as it was");
    let (code, said) = use_it(&rig, "F Zg==\nHS_ASK_END 0 0 1 0 0\n", &again);
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(std::fs::read(&local).unwrap(), b"f");
}
