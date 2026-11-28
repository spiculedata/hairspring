//! The chain driver (the chain design), in process against the fake VM programs: prepare, c1, one restore to the
//! second stop, the save of c2, SHUTDOWN, ten controls of c2 and two branch restores with a changed seed file, twelve
//! starts after the slice, each end one row of the END-code table. Nothing here is evidence about a real box: the second
//! stop at `stop_seq + 1`, the save of a restored VM and the closed-socket endings are readings the fake plays.
mod common;
use common::Rig;
use hairspring_core::point::encoding::sha256_hex;
use hairspring_dhyve::chain::ChainTimings;
use hairspring_dhyve::driver::{records_dir, steps_log};
use hairspring_dhyve::driver_chain::{chain_order, run_chain_session, ChainPlan};
use hairspring_dhyve::session::Session;
use hairspring_dhyve::vmname::Stamp;
use serde_json::Value;
use std::time::{Duration, Instant};

const STAMP: &str = "20261201T0540Z";
const ORDER_SHA256: &str = "890bc9447102a9561972b8cc06bf9703ce2623a265f125f538221141688700f2";

fn chained_session(rig: &Rig) -> Session {
    let mut host = rig.host.clone();
    host.session_stamp = Some(Stamp::parse(STAMP).unwrap());
    Session::new(host, common::quick(), common::tiny_bounds())
        .with_one_prepare()
        .with_keep_all()
}

/// A plan smaller than the chain design's, for the tests that are not about the plan: the library runs it only when asked.
fn small(job: u64, control: u32, other: u32) -> ChainPlan {
    let mut p = ChainPlan::new(1007, job, control, other);
    p.allow_reduced = true;
    p
}

fn plan(job: u64) -> ChainPlan {
    ChainPlan::new(1007, job, 10, 2)
}

/// The fake's starts: the prepare, the slice (`chain_stop`), then the restores of c2.
fn chain_modes(rig: &Rig, slice: &str, restores: &[&str]) {
    let mut lines = vec!["", slice];
    lines.extend_from_slice(restores);
    if restores.is_empty() {
        lines.push("");
    }
    rig.modes(&lines);
}

fn record(rig: &Rig, session: &Session, name: &str) -> Value {
    let path = records_dir(session).join(format!("{name}.json"));
    let _ = rig;
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn the_chain_order_is_all_controls_then_the_branches() {
    assert_eq!(chain_order(10, 2), "CCCCCCCCCCSS");
    assert_eq!(chain_order(0, 0), "");
    assert_eq!(chain_order(1, 3), "CSSS");
    assert_eq!(
        sha256_hex(format!("{}\n", chain_order(10, 2)).as_bytes()),
        ORDER_SHA256
    );
}

#[test]
fn the_start_rule_sizes_the_slice_at_575_seconds_and_a_restore_at_95() {
    let p = plan(2);
    assert_eq!(p.slice_worst, Duration::from_secs(575));
    assert_eq!(p.run_worst, Duration::from_secs(95));
    assert_eq!((p.control_restores, p.other_seed_restores), (10, 2));
}

#[test]
fn the_whole_rung_one_sequence_runs_on_the_fake_in_twelve_starts_after_the_slice() {
    for job in [2, 3] {
        let rig = Rig::new(&format!("dc-e2e{job}"));
        chain_modes(&rig, "chain_stop", &[""]);
        let session = chained_session(&rig);
        let summary = run_chain_session(&session, &plan(job));
        assert!(summary.clean(), "{}", summary.to_json());
        assert_eq!(summary.end, "DONE");
        assert_eq!((summary.control.count, summary.control.counted), (10, 10));
        assert_eq!(
            (summary.other_seed.count, summary.other_seed.counted),
            (2, 2)
        );
        // The names: prepare r01, slice r02, restores r03 to r14, none repeated, all under 99.
        let expected: Vec<String> = (3..=14)
            .map(|n| format!("vmvx_{STAMP}_XB_r{n:02}"))
            .collect();
        assert_eq!(summary.names, expected);
        let calls = rig.calls();
        let starts = calls.iter().filter(|c| c.starts_with("bhyve ")).count();
        let destroys = calls.iter().filter(|c| c.contains("--destroy")).count();
        let saves = calls.iter().filter(|c| c.contains("--checkpoint")).count();
        assert_eq!(starts, 14, "a prepare, the slice and twelve restores");
        assert!(destroys <= 28, "{destroys} destroys");
        assert_eq!(saves, 2, "the prepare's save and the slice's, no third");
        // Which checkpoint each start read: the slice reads c1, the twelve restores read c2.
        let words = rig.start_words();
        let restore_paths: Vec<String> = words
            .iter()
            .filter_map(|w| w.iter().position(|a| a == "-r").map(|i| w[i + 1].clone()))
            .collect();
        assert_eq!(
            restore_paths.len(),
            13,
            "the slice and twelve restores have a -r"
        );
        assert!(
            !restore_paths[0].contains("ckpt-c2"),
            "the slice restores c1"
        );
        assert!(
            restore_paths[1..].iter().all(|p| p.contains("ckpt-c2")),
            "{restore_paths:?}"
        );
        // What each guest read: ten of the checkpointed seed, two of the changed one, every one the same job.
        let inputs = rig.inputs();
        assert_eq!(inputs.len(), 12, "{inputs:?}");
        for (i, line) in inputs.iter().enumerate() {
            // The files are fixed-width; the first two are the seed and the job.
            let mut fields = line.split_whitespace();
            let seed: u64 = fields.next().unwrap().parse().unwrap();
            let read_job: u64 = fields.next().unwrap().parse().unwrap();
            assert_eq!(
                (seed, read_job),
                (if i < 10 { 1007 } else { 1008 }, job),
                "{i}"
            );
        }
        // The prepare and the slice carried the same job as every restore: all fourteen starts read job `job`, and the
        // seed of the prepare and the slice is the checkpointed run's.
        let starts = rig.starts();
        assert_eq!(starts.len(), 14, "{starts:?}");
        for (i, line) in starts.iter().enumerate() {
            assert!(line.ends_with(&format!("job={job}")), "start {i}: {line}");
        }
        assert!(
            starts[0].contains("_r01 ") && starts[0].contains("seed=1007"),
            "{starts:?}"
        );
        assert!(
            starts[1].contains("_r02 ") && starts[1].contains("seed=1007"),
            "{starts:?}"
        );
        // And each was a restore of a second-generation checkpoint.
        assert!(
            rig.trials().iter().all(|t| t.contains("lineage=2")),
            "{:?}",
            rig.trials()
        );
        assert_eq!(rig.vms(), Vec::<String>::new());
    }
}

#[test]
fn the_chain_record_has_both_checkpoints_their_keys_the_cap_line_and_the_job() {
    let rig = Rig::new("dc-rec");
    chain_modes(&rig, "chain_stop", &[""]);
    let session = chained_session(&rig);
    let summary = run_chain_session(&session, &small(3, 2, 1));
    assert!(summary.clean(), "{}", summary.to_json());
    let chain = record(&rig, &session, "chain");
    assert_eq!(chain["job"], 3);
    assert_eq!(chain["c1_sha256"].as_array().unwrap().len(), 3);
    assert_eq!(chain["c2_sha256"].as_array().unwrap().len(), 3);
    assert_ne!(chain["c1_sha256"], chain["c2_sha256"]);
    assert_eq!(chain["c2_keys"]["stop_seq"], 2);
    assert!(chain["c2_restored_pointer"]
        .as_str()
        .unwrap()
        .starts_with("0x"));
    assert_eq!(chain["cap_line"], "slice_cap_s=200 second_stop_s=70");
    assert_eq!(chain["c1_sizes"]["boot"], chain["c2_sizes"]["boot"]);
    assert!(chain["c2_sizes"]["kern"].is_u64() && chain["c2_sizes"]["meta"].is_u64());
    let prepare = record(&rig, &session, "prepare");
    assert!(prepare["checkpoint_sha256"].is_array());
    let json: Value = serde_json::from_str(&summary.to_json()).unwrap();
    assert_eq!(json["chain"]["ok"], true);
}

fn ended_with(
    name: &str,
    slice: &str,
    restores: &[&str],
    ctl: &[&str],
    chain: ChainTimings,
) -> (Rig, String) {
    let rig = Rig::new(name);
    chain_modes(&rig, slice, restores);
    if !ctl.is_empty() {
        rig.ctl(ctl);
    }
    let session = chained_session(&rig).with_chain_timings(chain);
    let summary = run_chain_session(&session, &plan(2));
    (rig, summary.end)
}

#[test]
fn the_chain_codes_end_a_session_and_are_named_for_their_faults() {
    let quick_chain = ChainTimings {
        cap: Duration::from_secs(8),
        second_stop: Duration::from_millis(300),
        ..ChainTimings::default()
    };
    let normal = ChainTimings::default();
    let cases: [(&str, &str, &[&str], &str); 6] = [
        ("dc-wrong", "chain_wrong_seq", &[], "END:CHAIN-FAIL"),
        ("dc-nostop", "chain_never", &[], "END:CHAIN-FAIL"),
        (
            "dc-size",
            "chain_stop",
            &["checkpoint_c2=size_differs"],
            "END:C2-CHECK",
        ),
        (
            "dc-mem",
            "chain_stop",
            &["checkpoint_c2=memsize_differs"],
            "END:C2-CHECK",
        ),
        // c1 is touched by the slice's own start: c1 changed, not a c2 gate, though c2 is also a different size.
        ("dc-c1", "chain_stop tamper_ckpt", &[], "END:CKPT-CHANGED"),
        (
            "dc-save",
            "chain_stop",
            &["checkpoint_c2=fail"],
            "END:CHAIN-FAIL",
        ),
    ];
    for (name, slice, ctl, code) in cases {
        let (rig, end) = ended_with(
            name,
            slice,
            &[],
            ctl,
            if name == "dc-nostop" {
                quick_chain
            } else {
                normal
            },
        );
        assert_eq!(end, code, "{name}");
        assert!(rig.vms().is_empty(), "{name}: a VM is left");
        // No restore of c2 started after a slice that failed: the prepare and the slice only.
        let starts = rig
            .calls()
            .iter()
            .filter(|c| c.starts_with("bhyve "))
            .count();
        assert_eq!(starts, 2, "{name}");
    }
    let cap = ChainTimings {
        cap: Duration::from_millis(500),
        second_stop: Duration::from_secs(30),
        ..ChainTimings::default()
    };
    let (_, end) = ended_with("dc-cap", "chain_never", &[], &[], cap);
    assert_eq!(end, "END:CHAIN-CAP");
}

#[test]
fn nothing_starts_if_the_slice_cannot_end_before_the_deadline() {
    // The slice is sized at 575 seconds, not at the 95 of a restore: 100 seconds left is enough for a restore only.
    let rig = Rig::new("dc-wcap");
    chain_modes(&rig, "chain_stop", &[""]);
    let session = chained_session(&rig);
    let mut p = plan(2);
    p.prepare_worst = Duration::ZERO;
    p.deadline = Some(Instant::now() + Duration::from_secs(100));
    let summary = run_chain_session(&session, &p);
    assert_eq!(summary.end, "END:WCAP");
    let starts = rig
        .calls()
        .iter()
        .filter(|c| c.starts_with("bhyve "))
        .count();
    assert_eq!(starts, 1, "the prepare ran, the slice did not start");
    // With room for the slice but not for a restore, the slice runs and no restore starts.
    let rig = Rig::new("dc-wcap2");
    chain_modes(&rig, "chain_stop", &[""]);
    let session = chained_session(&rig);
    let mut p = plan(2);
    p.prepare_worst = Duration::ZERO;
    p.slice_worst = Duration::ZERO;
    p.deadline = Some(Instant::now() + Duration::from_secs(60));
    let summary = run_chain_session(&session, &p);
    assert_eq!(summary.end, "END:WCAP");
    let starts = rig
        .calls()
        .iter()
        .filter(|c| c.starts_with("bhyve "))
        .count();
    assert_eq!(starts, 2, "the slice ran, no restore started");
}

#[test]
fn a_c2_changed_after_it_was_taken_ends_the_session_before_the_next_restore() {
    // The first restore of c2 changes c2's own memory file as it starts; the next restore finds it.
    let (rig, end) = ended_with(
        "dc-c2chg",
        "chain_stop",
        &["tamper_ckpt", ""],
        &[],
        ChainTimings::default(),
    );
    assert_eq!(end, "END:C2-CHANGED");
    let starts = rig
        .calls()
        .iter()
        .filter(|c| c.starts_with("bhyve "))
        .count();
    assert_eq!(starts, 3, "the prepare, the slice and the first restore");
}

#[test]
fn the_second_r6_row_has_seven_fields_and_shows_the_c2_path_under_the_state_marker() {
    let rig = Rig::new("dc-steps");
    chain_modes(&rig, "chain_stop", &[""]);
    let session = chained_session(&rig);
    let summary = run_chain_session(&session, &small(2, 2, 1));
    assert!(summary.clean(), "{}", summary.to_json());
    let text = std::fs::read_to_string(steps_log(&records_dir(&session))).unwrap();
    let rows: Vec<Vec<&str>> = text.lines().map(|l| l.split('\t').collect()).collect();
    assert!(rows.iter().all(|r| r.len() == 7), "{rows:?}");
    let r6: Vec<&Vec<&str>> = rows.iter().filter(|r| r[2] == "R6").collect();
    assert_eq!(r6.len(), 2, "the prepare's save and the slice's");
    assert!(r6[1][6].contains("<W>/ckpt-c2/boot"), "{:?}", r6[1]);
    assert!(!r6[0][6].contains("ckpt-c2"), "{:?}", r6[0]);
    assert!(rows.iter().any(|r| r[2] == "SLICE" && r[3] == "done"));
    assert_eq!(rows.last().unwrap()[2..], ["END", "row", "-", "-", "DONE"]);
}

#[test]
fn a_session_that_is_launched_again_over_a_finished_one_ends_before_any_vm_starts() {
    // The budget is in memory, so a second launch has a fresh one; the checkpoint on disk is what stops it, before any VM starts.
    let rig = Rig::new("dc-relaunch");
    chain_modes(&rig, "chain_stop", &[""]);
    let first = run_chain_session(&chained_session(&rig), &small(2, 1, 0));
    assert!(first.clean(), "{}", first.to_json());
    let c1 = std::fs::read(rig.host.state_dir.join("ckpt/boot")).unwrap();
    rig.forget_calls();
    chain_modes(&rig, "chain_stop", &[""]);
    let again = run_chain_session(&chained_session(&rig), &small(2, 1, 0));
    assert!(!again.clean());
    assert_eq!(again.end, "END:REPREPARE");
    let starts = rig
        .calls()
        .iter()
        .filter(|c| c.starts_with("bhyve "))
        .count();
    assert_eq!(starts, 0, "no VM was started");
    assert_eq!(
        std::fs::read(rig.host.state_dir.join("ckpt/boot")).unwrap(),
        c1,
        "c1 was not overwritten"
    );
}

#[test]
fn a_plan_that_is_not_ten_and_two_or_a_job_other_than_two_or_three_starts_nothing() {
    for (job, control, other) in [
        (2, 11, 2),
        (2, 13, 0),
        (4, 10, 2),
        (1, 10, 2),
        (0, 1, 1),
        (2, 0, 0),
        (2, 2, 1),
        (2, 0, 12),
    ] {
        let rig = Rig::new(&format!("dc-plan{job}-{control}-{other}"));
        chain_modes(&rig, "chain_stop", &[""]);
        let summary = run_chain_session(
            &chained_session(&rig),
            &ChainPlan::new(1007, job, control, other),
        );
        assert_eq!(summary.end, "END:PLAN", "{job} {control} {other}");
        assert!(
            rig.calls().is_empty(),
            "{job} {control} {other}: something ran"
        );
    }
    // Ten and two is the plan, in either job.
    assert!(ChainPlan::new(1007, 2, 10, 2).check().is_ok());
    assert!(ChainPlan::new(1007, 3, 10, 2).check().is_ok());
    assert!(ChainPlan::new(1007, 3, 12, 0).check().is_err());
    // A reduced plan is for tests only: it still has a ceiling of twelve and cannot be empty.
    assert!(small(2, 2, 1).check().is_ok());
    assert!(small(2, 0, 0).check().is_err());
    assert!(small(2, 11, 2).check().is_err());
}

#[test]
fn the_driver_binary_runs_the_chain_and_prints_one_summary_with_a_chain_object() {
    let rig = Rig::new("dc-bin");
    chain_modes(&rig, "chain_stop", &[""]);
    let out = common::drive_binary(
        &rig,
        &["--chain", "--control", "10", "--other", "2", "--job", "3"],
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let s: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(s["end"], "DONE");
    assert_eq!(s["chain"]["ok"], true);
    assert_eq!(s["control"]["count"], 10);
    assert_eq!(s["other_seed"]["count"], 2);
    let text = String::from_utf8_lossy(&out.stdout);
    for word in ["deterministic", "reproduced"] {
        assert!(!text.contains(word), "{text}");
    }
    // A flag only the chain takes is refused without it.
    let plain = common::drive_binary(&rig, &["--control", "1", "--other", "1", "--job", "3"]);
    assert_eq!(plain.status.code(), Some(2));
    // The chain takes exactly ten and two restores, the job 2 or 3, and a deadline that fits.
    for args in [
        vec!["--chain", "--control", "11", "--other", "2"],
        vec!["--chain", "--control", "3", "--other", "1"],
        vec!["--chain", "--control", "0", "--other", "0"],
        vec![
            "--chain",
            "--control",
            "10",
            "--other",
            "2",
            "--deadline-secs",
            "18446744073709551615",
        ],
        vec!["--chain", "--control", "1", "--other", "1", "--job", "5"],
    ] {
        assert_eq!(
            common::drive_binary(&rig, &args).status.code(),
            Some(2),
            "{args:?}"
        );
    }
}

#[test]
fn c1_is_read_again_before_each_restore_of_c2_unless_the_check_is_off() {
    // The first restore of c2 appends to c1's memory file. By default the next restore is not started.
    let (rig, end) = ended_with(
        "dc-c1re",
        "chain_stop",
        &["tamper_c1", ""],
        &[],
        ChainTimings::default(),
    );
    assert_eq!(end, "END:CKPT-CHANGED");
    let starts = rig
        .calls()
        .iter()
        .filter(|c| c.starts_with("bhyve "))
        .count();
    assert_eq!(starts, 3, "the prepare, the slice and the first restore");
    // With the check off the change goes unlooked-for: the setting is what decides, not a hidden rule.
    let rig = Rig::new("dc-c1off");
    chain_modes(&rig, "chain_stop", &["tamper_c1", ""]);
    let mut p = plan(2);
    p.checks.recheck_c1_before_c2_restore = false;
    let summary = run_chain_session(&chained_session(&rig), &p);
    assert_eq!(summary.end, "DONE", "{}", summary.to_json());
}
