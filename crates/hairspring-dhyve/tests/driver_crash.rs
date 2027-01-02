//! The crash-point driver, in process against the fake VM programs: one prepare, three slices that each save into a
//! directory of their own, and six restores of those checkpoints in the order `123123`, each given its point as its fw_cfg
//! `trigger`. Nothing here is evidence about a real box: the second stop, the saves and the guest's exit codes are readings
//! the fake plays.
mod common;
use common::Rig;
use hairspring_dhyve::chain::ChainTimings;
use hairspring_dhyve::driver::{records_dir, steps_log};
use hairspring_dhyve::driver_crash::{run_crash_session, CrashPlan, CrashSummary, CRASH_LITERAL};
use hairspring_dhyve::error::InfraKind;
use hairspring_dhyve::fwcfg::Inputs;
use hairspring_dhyve::session::Session;
use hairspring_dhyve::vmname::Stamp;
use serde_json::Value;
use std::time::Duration;

const STAMP: &str = "20261201T0540Z";

fn crash_session(rig: &Rig) -> Session {
    crash_session_with(rig, common::quick())
}

fn crash_session_with(rig: &Rig, timings: hairspring_dhyve::host::Timings) -> Session {
    let mut host = rig.host.clone();
    host.session_stamp = Some(Stamp::parse(STAMP).unwrap());
    Session::new(host, timings, common::tiny_bounds())
        .with_one_prepare()
        .with_keep_all()
}

/// The fake's starts: the prepare, three slices, six restores.
fn modes(rig: &Rig, slices: [&str; 3], restores: [&str; 6]) {
    let mut lines = vec![""];
    lines.extend(slices);
    lines.extend(restores);
    rig.modes(&lines);
}

fn good(rig: &Rig) {
    modes(rig, ["chain_stop"; 3], [""; 6]);
}

fn record(session: &Session, name: &str) -> Value {
    let path = records_dir(session).join(format!("{name}.json"));
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn steps(session: &Session) -> String {
    std::fs::read_to_string(steps_log(&records_dir(session))).unwrap()
}

fn state(rig: &Rig) -> std::path::PathBuf {
    rig.host.state_dir.clone()
}

fn run_fixed(name: &str, slices: [&str; 3], restores: [&str; 6]) -> (Rig, Session, CrashSummary) {
    let rig = Rig::new(name);
    modes(&rig, slices, restores);
    let words: Vec<&str> = slices.iter().chain(restores.iter()).copied().collect();
    let session = crash_session_with(&rig, common::quick_for(&words));
    let summary = run_crash_session(&session, &CrashPlan::new(1007));
    (rig, session, summary)
}

#[test]
fn the_whole_crash_point_sequence_runs_on_the_fake_in_ten_starts() {
    let rig = Rig::new("dk-e2e");
    good(&rig);
    let session = crash_session(&rig);
    let summary = run_crash_session(&session, &CrashPlan::new(1007));
    assert!(summary.clean(), "{}", summary.to_json());
    assert_eq!(summary.end, "DONE");
    // six restores fill three groups of two, all counted.
    assert_eq!(summary.points.len(), 3);
    for group in &summary.points {
        assert_eq!((group.count, group.counted), (2, 2));
    }
    // the restores are r05 to r10, and each was counted under that name.
    let expected: Vec<String> = (5..=10)
        .map(|n| format!("vmvx_{STAMP}_XB_r{n:02}"))
        .collect();
    assert_eq!(summary.names, expected);
    let slice_names: Vec<String> = summary.slices.iter().map(|s| s.clone().unwrap()).collect();
    assert_eq!(
        slice_names,
        (2..=4)
            .map(|n| format!("vmvx_{STAMP}_XB_r{n:02}"))
            .collect::<Vec<_>>()
    );
    let calls = rig.calls();
    let starts = calls.iter().filter(|c| c.starts_with("bhyve ")).count();
    let destroys = calls.iter().filter(|c| c.contains("--destroy")).count();
    let saves = calls.iter().filter(|c| c.contains("--checkpoint")).count();
    assert_eq!(starts, 10, "a prepare, three slices and six restores");
    assert!(destroys <= 20, "{destroys} destroys");
    assert_eq!(saves, 4, "the prepare's save and one for each slice");
    assert_eq!(rig.vms(), Vec::<String>::new());
    // slice 2 did not end the session, and each point has a directory of its own holding its three files.
    for k in 1..=3 {
        let dir = state(&rig).join(format!("ckpt-p{k}"));
        for f in ["boot", "boot.kern", "boot.meta"] {
            assert!(dir.join(f).is_file(), "{k} {f}");
        }
    }
    // Which checkpoint each start read: the slices read c1, the restores read c(p1), c(p2), c(p3), c(p1), c(p2), c(p3).
    let words = rig.start_words();
    let restore_paths: Vec<String> = words
        .iter()
        .filter_map(|w| w.iter().position(|a| a == "-r").map(|i| w[i + 1].clone()))
        .collect();
    assert_eq!(restore_paths.len(), 9);
    assert!(restore_paths[..3].iter().all(|p| p.ends_with("/ckpt/boot")));
    for (i, k) in [1, 2, 3, 1, 2, 3].iter().enumerate() {
        assert!(
            restore_paths[3 + i].ends_with(&format!("/ckpt-p{k}/boot")),
            "slot {}: {}",
            i + 1,
            restore_paths[3 + i]
        );
    }
}

#[test]
fn each_run_gets_the_trigger_of_its_point_and_the_prepare_gets_none() {
    let rig = Rig::new("dk-trig");
    good(&rig);
    let session = crash_session(&rig);
    let summary = run_crash_session(&session, &CrashPlan::new(1007));
    assert!(summary.clean(), "{}", summary.to_json());
    let trigger_of = |run: u32| {
        std::fs::read_to_string(state(&rig).join(format!("runs/{STAMP}/r{run:02}/fwcfg/trigger")))
            .unwrap()
    };
    let want = |n: u32| format!("{n:020}");
    assert_eq!(trigger_of(1), want(0));
    for slice in 1..=3 {
        assert_eq!(trigger_of(slice + 1), want(slice), "slice {slice}");
    }
    for (slot, point) in [1, 2, 3, 1, 2, 3].iter().enumerate() {
        assert_eq!(
            trigger_of(5 + slot as u32),
            want(*point),
            "slot {}",
            slot + 1
        );
    }
    // What each guest read, as the fake logs it: seed, job, plan, override, trigger, runner.
    let triggers: Vec<String> = rig
        .inputs()
        .iter()
        .map(|l| l.split_whitespace().nth(4).unwrap().to_string())
        .collect();
    assert_eq!(triggers, [1, 2, 3, 1, 2, 3].map(want));
    // The seed and the job are the plan's in every run.
    assert!(rig
        .inputs()
        .iter()
        .all(|l| l.starts_with("00000000000000001007 00000000000000000002 ")));
    // the prepare's record carries the trigger file's sha, which is the value-0 file's.
    let prepare = record(&session, "prepare");
    assert!(prepare["fwcfg_sha256"]["trigger"]
        .as_str()
        .unwrap()
        .starts_with("a7d351f3"));
}

#[test]
fn the_slice_records_are_three_files_and_a_second_write_is_an_error() {
    let rig = Rig::new("dk-rec");
    good(&rig);
    let session = crash_session(&rig);
    let summary = run_crash_session(&session, &CrashPlan::new(1007));
    assert!(summary.clean(), "{}", summary.to_json());
    for k in 1..=3 {
        let rec = record(&session, &format!("chain-p{k}"));
        assert_eq!(rec["point"], k);
        assert_eq!(rec["trigger"], k);
        assert_eq!(rec["job"], 2);
        assert_eq!(rec["cp_sha256"].as_array().unwrap().len(), 3);
        assert_ne!(rec["c1_sha256"], rec["cp_sha256"]);
    }
    let json: Value = serde_json::from_str(&summary.to_json()).unwrap();
    assert_eq!(json["slices"].as_array().unwrap().len(), 3);
    assert_eq!(json["points"].as_array().unwrap().len(), 3);
}

#[test]
fn the_steps_log_names_the_slice_in_its_start_and_done_rows() {
    let rig = Rig::new("dk-steps");
    good(&rig);
    let session = crash_session(&rig);
    let summary = run_crash_session(&session, &CrashPlan::new(1007));
    assert!(summary.clean(), "{}", summary.to_json());
    let log = steps(&session);
    for k in 1..=3 {
        assert!(
            log.contains(&format!("SLICE\tstart\t-\t-\tk={k}\n")),
            "{k}\n{log}"
        );
        assert!(
            log.contains(&format!(
                "SLICE\tdone\t-\t-\tk={k} name=vmvx_{STAMP}_XB_r{:02}",
                k + 1
            )),
            "{k}\n{log}"
        );
    }
}

#[test]
fn a_plan_that_is_not_the_one_plan_starts_nothing_and_writes_nothing() {
    // A wrong literal, a seventh slot, job 3, a fourth point and zero slices.
    let plans: Vec<(&str, CrashPlan)> = vec![
        (
            "literal",
            CrashPlan {
                literal: "123132".into(),
                ..CrashPlan::new(1)
            },
        ),
        (
            "seventh slot",
            CrashPlan {
                literal: "1231231".into(),
                ..CrashPlan::new(1)
            },
        ),
        (
            "job 3",
            CrashPlan {
                job: 3,
                ..CrashPlan::new(1)
            },
        ),
        (
            "fourth point",
            CrashPlan {
                literal: "123124".into(),
                ..CrashPlan::new(1)
            },
        ),
        (
            "zero slices",
            CrashPlan {
                slices: 0,
                ..CrashPlan::new(1)
            },
        ),
        (
            "four slices",
            CrashPlan {
                slices: 4,
                ..CrashPlan::new(1)
            },
        ),
        (
            "empty",
            CrashPlan {
                literal: String::new(),
                ..CrashPlan::new(1)
            },
        ),
    ];
    for (what, plan) in plans {
        let rig = Rig::new("dk-plan");
        good(&rig);
        let session = crash_session(&rig);
        assert!(plan.check().is_err(), "{what}");
        let summary = run_crash_session(&session, &plan);
        assert_eq!(summary.end, "END:PLAN", "{what}");
        assert!(rig.calls().is_empty(), "{what}: a command ran");
        assert!(
            !records_dir(&session).exists(),
            "{what}: a record was written"
        );
        assert!(!summary.clean());
    }
    assert!(CrashPlan::new(1).check().is_ok());
    assert_eq!(CRASH_LITERAL, "123123");
}

#[test]
fn a_slice_finding_a_checkpoint_in_its_directory_ends_reprepare_and_no_later_slice_runs() {
    let rig = Rig::new("dk-dir2");
    good(&rig);
    let session = crash_session(&rig);
    let dir = state(&rig).join("ckpt-p2");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("boot.meta"), b"old").unwrap();
    let summary = run_crash_session(&session, &CrashPlan::new(1007));
    assert_eq!(summary.end, "END:REPREPARE");
    assert_eq!(summary.slices.len(), 2);
    assert!(summary.slices[0].is_ok() && summary.slices[1].is_err());
    assert_eq!(std::fs::read(dir.join("boot.meta")).unwrap(), b"old");
    assert!(!state(&rig).join("ckpt-p3").join("boot").exists());
    let starts = rig
        .calls()
        .iter()
        .filter(|c| c.starts_with("bhyve "))
        .count();
    assert_eq!(starts, 2, "the prepare and slice 1 only");
}

#[test]
fn slice_faults_end_with_their_code_and_a_label_carrying_k() {
    // Only the case that waits for a stop that never comes gets a short limit; the others are given the product's own, because a
    // good stop can come late on a slow machine and must not be taken for a missing one.
    let quick = ChainTimings {
        cap: Duration::from_secs(8),
        second_stop: Duration::from_secs(2),
        ..ChainTimings::default()
    };
    let generous = ChainTimings::default();
    let cases: [(&str, [&str; 3], &str, &str); 3] = [
        (
            "dk-wrong",
            ["chain_stop", "chain_wrong_seq", "chain_stop"],
            "END:CHAIN-FAIL",
            "CHAIN-INFRA:second stop not as required k=2",
        ),
        (
            "dk-drop",
            ["chain_stop", "chain_stop", "chain_drop"],
            "END:CHAIN-FAIL",
            "CHAIN-INFRA:socket ended k=3",
        ),
        (
            "dk-nostop",
            ["chain_never", "chain_stop", "chain_stop"],
            "END:CHAIN-FAIL",
            "CHAIN-INFRA:no second stop k=1",
        ),
    ];
    for (name, slices, code, label) in cases {
        let rig = Rig::new(name);
        modes(&rig, slices, [""; 6]);
        let timings = if name == "dk-nostop" { quick } else { generous };
        let session = crash_session(&rig).with_chain_timings(timings);
        let summary = run_crash_session(&session, &CrashPlan::new(1007));
        assert_eq!(summary.end, code, "{name}");
        assert_eq!(
            summary.slices.last().unwrap().clone().unwrap_err(),
            label,
            "{name}"
        );
        assert!(
            steps(&session).contains(&format!("error={}", label.replace(' ', "_"))),
            "{name}"
        );
        assert!(rig.vms().is_empty(), "{name}: a VM is left");
    }
}

#[test]
fn cp_gates_and_a_changed_checkpoint_use_the_cp_codes() {
    let rig = Rig::new("dk-size");
    good(&rig);
    rig.ctl(&["checkpoint_c2=size_differs"]);
    let session = crash_session(&rig);
    let summary = run_crash_session(&session, &CrashPlan::new(1007));
    assert_eq!(summary.end, "END:CP-CHECK");
    assert_eq!(summary.slices[0].clone().unwrap_err(), "CP-FAIL:size k=1");
    let rig = Rig::new("dk-mem");
    good(&rig);
    rig.ctl(&["checkpoint_c2=memsize_differs"]);
    let session = crash_session(&rig);
    let summary = run_crash_session(&session, &CrashPlan::new(1007));
    assert_eq!(
        (
            summary.end.as_str(),
            summary.slices[0].clone().unwrap_err().as_str()
        ),
        ("END:CP-CHECK", "CP-FAIL:memsize k=1")
    );
}

#[test]
fn cpj_a_change_to_cp2_found_before_a_restore_of_point_3_ends_cp_changed_with_k_2() {
    // The restore of c(p2) at slot 2 appends to its own checkpoint; the check before slot 3 (point 3) sees it.
    let (rig, session, summary) = run_fixed(
        "dk-cpj",
        ["chain_stop"; 3],
        ["", "tamper_ckpt", "", "", "", ""],
    );
    assert_eq!(summary.end, "END:CP-CHANGED");
    assert!(
        steps(&session).contains("error=CP-FAIL:sha_k=2"),
        "{}",
        steps(&session)
    );
    let starts = rig
        .calls()
        .iter()
        .filter(|c| c.starts_with("bhyve "))
        .count();
    assert_eq!(
        starts,
        10 - 4,
        "no restore started after the change was found: P, 3 slices and 2 restores"
    );
}

#[test]
fn a_changed_c1_in_slice_3_ends_ckpt_changed_with_k_3() {
    // The slice's own start over c1 changes it, which the slice reports after it ended.
    let (_rig, session, summary) = run_fixed(
        "dk-c1-slice",
        ["chain_stop", "chain_stop", "chain_stop tamper_ckpt"],
        [""; 6],
    );
    assert_eq!(summary.end, "END:CKPT-CHANGED");
    assert_eq!(
        summary.slices[2].clone().unwrap_err(),
        "CHAIN-INFRA:c1 changed k=3"
    );
    assert!(
        steps(&session).contains("k=3_error=CHAIN-INFRA:c1_changed_k=3")
            || steps(&session).contains("error=CHAIN-INFRA:c1_changed_k=3")
    );
}

#[test]
fn a_changed_c1_found_before_a_restore_ends_ckpt_changed_with_no_label() {
    // The restore at slot 1 changes c1's file; the check before slot 2 finds it, and no restore starts after.
    let (rig, session, summary) = run_fixed(
        "dk-c1-restore",
        ["chain_stop"; 3],
        ["tamper_c1", "", "", "", "", ""],
    );
    assert_eq!(summary.end, "END:CKPT-CHANGED");
    assert!(summary.slices.iter().all(Result::is_ok), "no slice label");
    let log = steps(&session);
    let row = log
        .lines()
        .find(|l| l.contains("TRIAL\tdone\tp2r2"))
        .expect("the row of the slot that was not started");
    assert!(row.ends_with("error=c1_changed"), "{row}");
    assert!(!log.contains("CHAIN-INFRA:c1"), "{log}");
    assert!(!log.contains("CP-FAIL"), "{log}");
    let starts = rig
        .calls()
        .iter()
        .filter(|c| c.starts_with("bhyve "))
        .count();
    assert_eq!(starts, 5, "P, three slices and the first restore");
}

/// The first restore (slot 1, run r05) and the rest, as the fake plays them.
fn slot1(word: &str) -> CrashSummary {
    let name = format!("dk-fno-{}", word.replace([' ', '='], "_"));
    run_fixed(&name, ["chain_stop"; 3], [word, "", "", "", "", ""]).2
}

#[test]
fn a_clean_exit_7_at_slot_1_goes_on_is_recorded_not_counted_and_the_run_is_clean() {
    let summary = slot1("exit=7");
    assert_eq!(summary.end, "DONE", "{}", summary.to_json());
    let first = &summary.points[0];
    assert_eq!(first.count, 2, "both restores of point 1 are recorded");
    assert_eq!(first.counted, 1, "the exit 7 is not counted as a pass");
    assert_ne!(first.verdicts[0], "pass");
    assert_eq!(first.verdicts[1], "pass");
    assert!(first.errors.is_empty());
    // no infrastructure error, the session ran to DONE: the driver's status is 0.
    assert!(summary.clean(), "{}", summary.to_json());
    assert_eq!(summary.names.len(), 6);
}

#[test]
fn everything_but_a_clean_exit_7_at_slot_1_ends_first_not_ok() {
    // NoConnect, ResumeNotTaken (a stale stop), exit 7 with the wrong seed printed, exit 2, exit 3, StoppedAgain, SerialMissing,
    // a log bound breached.
    for word in [
        "no_connect",
        "stale_stop",
        "wrong_seed_line exit=7",
        "exit=2",
        "exit=3",
        "limit_open",
        "no_uart",
        "log_overrun",
        "no_exit",
        "exit=7 exit_past_log_bound",
    ] {
        let summary = slot1(word);
        assert_eq!(
            summary.end,
            "END:FIRST-NOT-OK",
            "{word}: {}",
            summary.to_json()
        );
        assert!(!summary.clean(), "{word}");
        let attempted: u32 = summary.points.iter().map(|g| g.count).sum();
        assert_eq!(attempted, 1, "{word}: nothing runs after slot 1");
    }
}

#[test]
fn a_hang_at_slot_1_ends_first_not_ok() {
    let summary = slot1("hang");
    assert_eq!(summary.end, "END:FIRST-NOT-OK");
}

#[test]
fn exit_7_at_slot_2_goes_on_exactly_as_it_always_did() {
    let (_rig, _session, summary) =
        run_fixed("dk-fno6", ["chain_stop"; 3], ["", "exit=7", "", "", "", ""]);
    assert_eq!(summary.end, "DONE");
    assert!(summary.clean());
    assert_eq!(summary.points[1].counted, 1);
}

#[test]
fn an_infrastructure_fault_at_slots_2_to_6_with_no_end_code_runs_on_and_the_driver_status_is_1() {
    // the session runs to DONE and is not clean, so the binary exits 1.
    for slot in 1..6 {
        let mut restores = [""; 6];
        restores[slot] = "no_connect";
        let (_rig, _session, summary) =
            run_fixed(&format!("dk-infra{slot}"), ["chain_stop"; 3], restores);
        assert_eq!(summary.end, "DONE", "slot {}", slot + 1);
        assert!(!summary.clean(), "slot {}", slot + 1);
        let errors: usize = summary.points.iter().map(|g| g.errors.len()).sum();
        assert_eq!(errors, 1, "slot {}", slot + 1);
        // the error is counted in its point's group.
        assert_eq!(summary.points[[0, 1, 2, 0, 1, 2][slot]].errors.len(), 1);
    }
}

#[test]
fn a_save_the_allow_list_refuses_in_a_slice_ends_reprepare_and_a_fifth_save_is_never_given() {
    // a second save by the same slice, with its directory emptied so that only the
    // budget refuses it, is a refused save.
    let rig = Rig::new("dk-fifth");
    modes(&rig, ["chain_stop"; 3], [""; 6]);
    let session = crash_session(&rig).with_crash_saves();
    let inputs = Inputs::new(1007, 2);
    let prepared = session.prepare(inputs).unwrap();
    let slice = session
        .crash_slice(&prepared, inputs.with_trigger(1), 1)
        .unwrap();
    for f in ["boot", "boot.kern", "boot.meta"] {
        std::fs::remove_file(slice.c2.dir.join(f)).unwrap();
    }
    rig.modes(&["", "chain_stop", "chain_stop"]);
    let again = session
        .crash_slice(&prepared, inputs.with_trigger(1), 1)
        .unwrap_err();
    assert_eq!(
        again
            .end
            .code_in(hairspring_dhyve::chain_end::EndMode::Crash),
        "END:REPREPARE"
    );
    assert_eq!(
        again
            .end
            .label_in(hairspring_dhyve::chain_end::EndMode::Crash, 1),
        None
    );
    // The other slices still have their own saves.
    assert!(session
        .crash_slice(&prepared, inputs.with_trigger(2), 2)
        .is_ok());
    assert!(session
        .crash_slice(&prepared, inputs.with_trigger(3), 3)
        .is_ok());
}

#[test]
fn a_restore_may_not_take_the_name_of_the_prepare_or_a_slice_or_one_past_the_tenth() {
    let rig = Rig::new("dk-names");
    good(&rig);
    let session = crash_session(&rig).with_crash_saves();
    let inputs = Inputs::new(1007, 2);
    let prepared = session.prepare(inputs).unwrap();
    let before = rig.calls().len();
    // First run 4: ordinals 1 to 6 are runs 5 to 10; run 4 (a slice) and run 11 are not restores.
    for (first_run, ordinal) in [
        (4, 0),
        (0, 1),
        (1, 1),
        (1, 3),
        (2, 0),
        (4, 7),
        (3, 1),
        (5, 1),
        (99, 1),
    ] {
        let err = session
            .restore_trial_from(&prepared, first_run, ordinal, inputs)
            .unwrap_err();
        assert_eq!(err.kind, InfraKind::Settings, "{first_run} {ordinal}");
    }
    assert_eq!(rig.calls().len(), before, "nothing was run");
}

#[test]
fn the_eleventh_start_of_a_crash_session_is_refused_and_ends_argv_refused() {
    // Ten starts are the prepare and nine restores (here of c1 again, under the restore names); the eleventh is refused.
    let rig = Rig::new("dk-refused");
    rig.modes(&[""; 11]);
    let session = crash_session(&rig).with_crash_saves();
    let inputs = Inputs::new(1007, 2);
    let prepared = session.prepare(inputs).unwrap();
    for i in 0..9 {
        let run = session
            .restore_trial_from(&prepared, 4, 1 + (i % 6), inputs)
            .unwrap_or_else(|e| panic!("start {}: {e}", i + 2));
        session.clean_trial(&run, false);
    }
    let starts = rig
        .calls()
        .iter()
        .filter(|c| c.starts_with("bhyve "))
        .count();
    assert_eq!(starts, 10);
    let err = session
        .restore_trial_from(&prepared, 4, 1, inputs)
        .unwrap_err();
    assert_eq!(err.kind, InfraKind::Refused);
    assert_eq!(
        hairspring_dhyve::driver_crash::restore_end_code(&err),
        Some("END:ARGV-REFUSED")
    );
    assert_eq!(
        rig.calls()
            .iter()
            .filter(|c| c.starts_with("bhyve "))
            .count(),
        10,
        "the eleventh did not start"
    );
}

#[test]
fn trig_a_chained_slice_may_carry_its_own_trigger_but_not_another_job() {
    let rig = Rig::new("dk-chain-trig");
    rig.modes(&["", "chain_stop"]);
    let session = crash_session(&rig).with_chain_saves();
    let inputs = Inputs::new(1007, 2);
    let prepared = session.prepare(inputs).unwrap();
    assert!(session
        .chain_slice(&prepared, inputs.with_trigger(2))
        .is_ok());
    let rig2 = Rig::new("dk-chain-job");
    rig2.modes(&["", "chain_stop"]);
    let session2 = crash_session(&rig2).with_chain_saves();
    let prepared2 = session2.prepare(inputs).unwrap();
    assert!(session2
        .chain_slice(&prepared2, Inputs::new(1007, 3))
        .is_err());
}

#[test]
fn the_start_rule_charges_575_seconds_before_each_slice_and_six_restores_fit() {
    // The plan's figures as arithmetic (the rule itself is pinned in the driver module).
    use hairspring_dhyve::driver_crash::{START_BOUND_S, WCAP_S};
    let plan = CrashPlan::new(1);
    assert_eq!(plan.slice_worst, Duration::from_secs(575));
    assert_eq!(plan.run_worst, Duration::from_secs(95));
    assert_eq!((WCAP_S, START_BOUND_S), (2_595, 2_895));
    let prefix = 120 + 35 + plan.prepare_worst.as_secs();
    assert_eq!(prefix, 600);
    let slices_end = prefix + 3 * plan.slice_worst.as_secs();
    assert_eq!(slices_end, 2_325);
    let sixth = slices_end + 5 * plan.run_worst.as_secs();
    assert_eq!(sixth, 2_800);
    assert_eq!(sixth + plan.run_worst.as_secs(), START_BOUND_S);
    // Slice 3 starts after the prepare and two slices: allowed at a cap of 2,025 and refused at 2,024.
    let third_start = prefix + 2 * plan.slice_worst.as_secs();
    let fits = |wcap: u64| third_start + plan.slice_worst.as_secs() <= wcap + 300;
    assert!(fits(2_025) && !fits(2_024));
}

#[test]
fn the_driver_binary_runs_the_crash_plan_and_exits_by_the_summary() {
    // The fixed plan takes no counts; a clean session exits 0, an infrastructure fault after slot 1 exits 1, and a bad command
    // line exits 2 before anything starts.
    let rig = Rig::new("dk-bin");
    good(&rig);
    let out = common::drive_binary(&rig, &["--crash", "--seed", "1007"]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let s: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(s["end"], "DONE");
    assert_eq!(s["slices"].as_array().unwrap().len(), 3);
    assert_eq!(s["points"].as_array().unwrap().len(), 3);
    assert_eq!(s["names"].as_array().unwrap().len(), 6);
    assert_eq!(s["fake_vmm"], true);
}

#[test]
fn the_driver_binary_exits_1_for_an_infrastructure_fault_after_slot_1() {
    let rig = Rig::new("dk-bin-rc1");
    modes(&rig, ["chain_stop"; 3], ["", "stale_stop", "", "", "", ""]);
    let out = common::drive_binary(&rig, &["--crash"]);
    assert_eq!(out.status.code(), Some(1));
    let s: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(s["end"], "DONE");
}

#[test]
fn the_driver_binary_refuses_a_bad_crash_command_line_before_anything_starts() {
    for args in [
        vec!["--crash", "--control", "1", "--other", "1"],
        vec!["--crash", "--job", "3"],
        vec!["--crash", "--chain"],
        vec!["--crash", "--bogus", "1"],
    ] {
        let rig = Rig::new("dk-bin-bad");
        assert_eq!(
            common::drive_binary(&rig, &args).status.code(),
            Some(2),
            "{args:?}"
        );
        assert!(rig.calls().is_empty(), "{args:?}: a command ran");
    }
}

#[test]
fn a_slice_record_that_already_exists_is_kept_and_makes_the_session_unclean() {
    let rig = Rig::new("dk-stale");
    good(&rig);
    let session = crash_session(&rig);
    let records = records_dir(&session);
    std::fs::create_dir_all(&records).unwrap();
    std::fs::write(records.join("chain-p1.json"), b"{\"old\":true}").unwrap();
    let summary = run_crash_session(&session, &CrashPlan::new(1007));
    assert_eq!(summary.end, "DONE");
    assert!(!summary.clean(), "{}", summary.to_json());
    assert_eq!(summary.record_errors.len(), 1);
    assert_eq!(
        std::fs::read(records.join("chain-p1.json")).unwrap(),
        b"{\"old\":true}"
    );
    // The other two slices' records were written.
    assert!(records.join("chain-p2.json").is_file() && records.join("chain-p3.json").is_file());
    let json: Value = serde_json::from_str(&summary.to_json()).unwrap();
    assert_eq!(json["record_errors"].as_array().unwrap().len(), 1);
}

#[test]
fn a_judge_error_at_slot_2_runs_on_to_done_and_is_not_clean() {
    for word in ["no_exit", "no_uart"] {
        let (rig, session, summary) = run_fixed(
            &format!("dk-fno14-{word}"),
            ["chain_stop"; 3],
            ["", word, "", "", "", ""],
        );
        assert_eq!(summary.end, "DONE", "{word}");
        assert!(!summary.clean(), "{word}");
        assert_eq!(summary.points[1].errors.len(), 1, "{word}");
        assert_eq!(
            summary.names.len(),
            6,
            "{word}: the run ended, so it has a name"
        );
        // The run was a trial that ended and was judged: it has its own record.
        assert!(records_dir(&session)
            .join(format!("{}.json", summary.names[1]))
            .is_file());
        assert_eq!(rig.vms(), Vec::<String>::new());
    }
}

#[test]
fn exit_7_with_a_run_log_past_its_bound_is_a_reported_exit_7_that_is_not_the_exemption() {
    // The VM is gone a moment after its write, so a watcher that polls in that moment ends it as a breach instead; that is a
    // different shape, so up to five tries are made for the one meant.
    let mut hit = false;
    for attempt in 0..5 {
        let (_rig, session, summary) = run_fixed(
            &format!("dk-fno11-{attempt}"),
            ["chain_stop"; 3],
            ["exit=7 exit_past_log_bound", "", "", "", "", ""],
        );
        assert_eq!(summary.end, "END:FIRST-NOT-OK", "{}", summary.to_json());
        let rec = record(&session, &summary.names[0]);
        // A run that was ended as a breach in that moment has the same exit and bound, and a verdict of infra: not the shape
        // meant, so it is another try, not a failure.
        if rec["hs_exit"]["code"] == 7
            && rec["run_log_bytes"].as_u64().unwrap() > 256 * 1024
            && rec["verdict"] != "infra"
        {
            hit = true;
            break;
        }
    }
    assert!(hit, "never got an exit 7 beside a run log past its bound");
}

#[test]
fn a_third_slice_that_cannot_end_before_the_deadline_is_not_started_and_ends_wcap() {
    // Each slice's VM start is held back for four seconds; the deadline leaves room for one second of worst case before it, so
    // the third slice cannot start, and the second can if everything else before it took less than four seconds.
    let rig = Rig::new("dk-wcap3");
    modes(&rig, ["chain_stop slow_start=4000"; 3], [""; 6]);
    let mut host = rig.host.clone();
    host.session_stamp = Some(Stamp::parse(STAMP).unwrap());
    let timings = hairspring_dhyve::host::Timings {
        connect_wait: common::TEST_CONNECT_WAIT,
        ..common::quick()
    };
    let session = Session::new(host, timings, common::tiny_bounds())
        .with_one_prepare()
        .with_keep_all();
    let mut plan = CrashPlan::new(1007);
    plan.prepare_worst = Duration::ZERO;
    plan.slice_worst = Duration::from_secs(1);
    plan.deadline = Some(std::time::Instant::now() + Duration::from_secs(9));
    let summary = run_crash_session(&session, &plan);
    assert_eq!(summary.end, "END:WCAP", "{}", summary.to_json());
    assert_eq!(summary.slices.len(), 3);
    assert!(summary.slices[0].is_ok() && summary.slices[1].is_ok());
    assert!(summary.slices[2].is_err());
    let starts = rig
        .calls()
        .iter()
        .filter(|c| c.starts_with("bhyve "))
        .count();
    assert_eq!(starts, 3, "the prepare and two slices; no restore");
    assert!(!summary.clean());
}
