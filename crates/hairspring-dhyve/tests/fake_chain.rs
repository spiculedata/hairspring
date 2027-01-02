//! The chained slice against the fake VM programs (the chain design): a restore of c1 that stops a second time, is
//! checkpointed into its own directory (c2) and shut down; and every way it can end otherwise, each one row of the END-code
//! table. The second stop at `stop_seq + 1`, and a save of a restored VM that completes, are this crate's readings of source
//! nobody has run; the fake plays them.
mod common;
use common::{quick, Rig};
use hairspring_dhyve::chain::ChainTimings;
use hairspring_dhyve::chain_end::ChainEnd;
use hairspring_dhyve::ckptmeta::restored_rip;
use hairspring_dhyve::director::ChainOutcome;
use hairspring_dhyve::fwcfg::Inputs;
use hairspring_dhyve::host::Timings;
use hairspring_dhyve::prepare::Prepared;
use hairspring_dhyve::session::Session;
use std::time::{Duration, Instant};

const INPUTS: Inputs = Inputs::new(1007, 2);
const FAKE_RIP2: u64 = 0xffff_ffff_8012_3456 + 0x40;

/// A chained session, its prepare done, and the fake told what the next starts do (`modes`: the slice first).
fn ready(name: &str, modes: &[&str]) -> (Rig, Session, Prepared) {
    ready_with(name, modes, quick(), ChainTimings::default())
}

fn ready_with(
    name: &str,
    modes: &[&str],
    timings: Timings,
    chain: ChainTimings,
) -> (Rig, Session, Prepared) {
    let rig = Rig::new(name);
    let session = rig
        .session_with(timings)
        .with_chain_saves()
        .with_chain_timings(chain);
    let prepared = session.prepare(INPUTS).unwrap();
    let mut lines = vec![""];
    lines.extend_from_slice(modes);
    rig.modes(&lines);
    (rig, session, prepared)
}

fn ends(name: &str, mode: &str) -> ChainEnd {
    let (rig, session, prepared) = ready(name, &[mode]);
    let err = session.chain_slice(&prepared, INPUTS).unwrap_err();
    assert!(
        rig.vms().is_empty(),
        "{mode}: a VM is left: {:?}",
        rig.vms()
    );
    assert!(rig.left("sock").is_empty(), "{mode}: a socket is left");
    err.end
}

#[test]
fn a_chained_slice_restores_c1_stops_again_checkpoints_c2_and_shuts_down() {
    let (rig, session, prepared) = ready("c-ok", &["chain_stop"]);
    let chained = session.chain_slice(&prepared, INPUTS).unwrap();
    assert_eq!(chained.c2.keys.stop_seq, 2);
    assert_eq!(chained.c2.rip, FAKE_RIP2);
    assert_eq!(chained.vm_exit, Some(0));
    assert_eq!(chained.report.chain, Some(ChainOutcome::ShutDown));
    assert_eq!(chained.report.ready, 2);
    assert!(rig.vms().is_empty(), "no VM left");
    // The host lock is free: a restore of c1 can take it.
    rig.modes(&["", "", ""]);
    session.restore_trial(&prepared, 5, INPUTS).unwrap();
    // The record's own reading of c2 agrees with what the checkpoint says.
    let meta = std::fs::read_to_string(chained.c2.dir.join("boot.meta")).unwrap();
    let kern = std::fs::read(chained.c2.dir.join("boot.kern")).unwrap();
    assert_eq!(restored_rip(&meta, &kern), Ok(FAKE_RIP2));
}

#[test]
fn c2_differs_from_c1_and_c1_is_unchanged_afterwards() {
    let (_rig, session, prepared) = ready("c-diff", &["chain_stop"]);
    let chained = session.chain_slice(&prepared, INPUTS).unwrap();
    for i in 0..3 {
        assert_ne!(chained.c2.hashes[i], prepared.record.hashes[i], "file {i}");
    }
    assert!(prepared.record.unchanged());
    assert!(chained.c2.unchanged());
    assert_eq!(chained.c1_sizes.boot, chained.c2_sizes.boot);
}

#[test]
fn the_c2_checkpoint_goes_to_its_own_directory() {
    let (rig, session, prepared) = ready("c-dir", &["chain_stop"]);
    let chained = session.chain_slice(&prepared, INPUTS).unwrap();
    assert_ne!(chained.c2.dir, prepared.record.dir);
    assert!(!chained.c2.dir.starts_with(&prepared.record.dir));
    assert!(chained.c2.dir.to_string_lossy().contains("ckpt-c2"));
    let saves: Vec<String> = rig
        .calls()
        .into_iter()
        .filter(|c| c.contains("--checkpoint"))
        .collect();
    assert_eq!(
        saves.len(),
        2,
        "the prepare's save and the slice's: {saves:?}"
    );
    assert!(saves[1].contains("ckpt-c2"), "{saves:?}");
    assert!(!saves[0].contains("ckpt-c2"), "{saves:?}");
}

#[test]
fn a_slice_whose_second_ready_comes_before_the_connect_line_is_still_taken() {
    let (_rig, session, prepared) = ready("c-early", &["chain_early"]);
    assert!(session.chain_slice(&prepared, INPUTS).is_ok());
}

#[test]
fn every_way_the_second_stop_can_go_wrong_ends_as_its_row_and_leaves_nothing() {
    assert_eq!(
        ends("c-wrong", "chain_wrong_seq"),
        ChainEnd::SecondStopNotAsRequired
    );
    assert_eq!(
        ends("c-held", "chain_not_held"),
        ChainEnd::SecondStopNotAsRequired
    );
    assert_eq!(ends("c-stopped", "chain_stopped"), ChainEnd::OtherInfra);
    assert_eq!(ends("c-drop", "chain_drop"), ChainEnd::SocketEnded);
    // A VM that never shows the resume was taken is no second-stop fault at all.
    assert_eq!(ends("c-notaken", "drop_after_resume"), ChainEnd::OtherInfra);
    assert_eq!(
        ends("c-exit", "chain_stop shutdown_exit=3"),
        ChainEnd::ShutdownFailed
    );
}

#[test]
fn a_vm_with_no_second_stop_by_its_deadline_ends_as_no_second_stop() {
    let chain = ChainTimings {
        cap: Duration::from_secs(8),
        second_stop: Duration::from_secs(2),
        ..ChainTimings::default()
    };
    let (rig, session, prepared) = ready_with("c-never", &["chain_never"], quick(), chain);
    let err = session.chain_slice(&prepared, INPUTS).unwrap_err();
    assert_eq!(err.end, ChainEnd::NoSecondStop);
    assert_eq!(err.end.code(), "END:CHAIN-FAIL");
    assert!(rig.vms().is_empty());
}

#[test]
fn a_slice_over_its_cap_is_killed_ended_as_chain_cap_and_returns_no_c2() {
    let chain = ChainTimings {
        cap: common::HANG_CAP,
        second_stop: Duration::from_secs(30),
        ..ChainTimings::default()
    };
    let (rig, session, prepared) = ready_with("c-cap", &["chain_never"], quick(), chain);
    let started = Instant::now();
    let err = session.chain_slice(&prepared, INPUTS).unwrap_err();
    assert_eq!(err.end, ChainEnd::CapReached);
    assert_eq!(err.end.code(), "END:CHAIN-CAP");
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "{:?}",
        started.elapsed()
    );
    assert!(rig.vms().is_empty(), "the VM was destroyed");
    assert!(rig.left("sock").is_empty());
    assert!(
        rig.calls()
            .iter()
            .filter(|c| c.contains("--checkpoint"))
            .count()
            == 1,
        "only the prepare saved"
    );
}

#[test]
fn a_cap_that_lands_while_r6_is_running_is_recorded_as_such_and_offers_no_c2() {
    // The save writes the memory file and then does not return: c2's files are partial when the cap lands.
    let timings = Timings {
        helper_cap: Duration::from_secs(6),
        ..quick()
    };
    let chain = ChainTimings {
        cap: Duration::from_secs(4),
        second_stop: Duration::from_secs(30),
        ..ChainTimings::default()
    };
    let (rig, session, prepared) = ready_with("c-capsave", &["chain_stop"], timings, chain);
    rig.ctl(&["checkpoint_c2=partial"]);
    let err = session.chain_slice(&prepared, INPUTS).unwrap_err();
    assert_eq!(err.end, ChainEnd::CapDuringSave);
    assert_eq!(err.end.label(), Some("CHAIN-INFRA:cap reached during R6"));
    assert_eq!(err.end.code(), "END:CHAIN-CAP");
    assert!(rig.vms().is_empty());
    // Partial files were left as they were: a boot file and nothing else.
    let c2 = rig.host.state_dir.join("ckpt-c2");
    let found: Vec<String> = walk(&c2);
    assert!(found.iter().any(|f| f.ends_with("/boot")), "{found:?}");
    assert!(!found.iter().any(|f| f.ends_with("boot.meta")), "{found:?}");
    // A second slice is refused: there is no save left, and the boot file is there. Nothing was offered to restore.
    rig.ctl(&[]);
    rig.modes(&["", "chain_stop"]);
    let again = session.chain_slice(&prepared, INPUTS).unwrap_err();
    assert_eq!(again.end, ChainEnd::ThirdSave);
    assert_eq!(again.end.code(), "END:REPREPARE");
}

fn walk(dir: &std::path::Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else {
                out.push(p.display().to_string());
            }
        }
    }
    out
}

#[test]
fn a_c2_checkpoint_that_fails_or_never_settles_is_a_save_failure() {
    let (rig, session, prepared) = ready("c-fail", &["chain_stop"]);
    rig.ctl(&["checkpoint_c2=fail"]);
    let err = session.chain_slice(&prepared, INPUTS).unwrap_err();
    assert_eq!(err.end, ChainEnd::SaveFailed);
    assert!(rig.vms().is_empty());
}

#[test]
fn a_c2_whose_memsize_size_or_module_differs_from_c1_ends_as_its_gate() {
    for (word, end) in [
        ("size_differs", ChainEnd::C2Size),
        ("memsize_differs", ChainEnd::C2Memsize),
        ("old_module", ChainEnd::C2Module),
    ] {
        let (rig, session, prepared) = ready(&format!("c-{word}"), &["chain_stop"]);
        rig.ctl(&[&format!("checkpoint_c2={word}")]);
        let err = session.chain_slice(&prepared, INPUTS).unwrap_err();
        assert_eq!(err.end, end, "{word}");
        assert_eq!(err.end.code(), "END:C2-CHECK", "{word}");
    }
}

#[test]
fn a_second_slice_is_refused_after_a_good_one_and_c2_is_not_overwritten() {
    let (rig, session, prepared) = ready("c-twice", &["chain_stop", "chain_stop"]);
    let first = session.chain_slice(&prepared, INPUTS).unwrap();
    let err = session.chain_slice(&prepared, INPUTS).unwrap_err();
    assert_eq!(err.end, ChainEnd::ThirdSave);
    assert!(first.c2.unchanged(), "c2 is as it was written");
    assert!(prepared.record.unchanged());
    assert!(rig.vms().is_empty());
}

#[test]
fn a_changed_c1_ends_the_slice_before_a_vm_starts() {
    let (rig, session, prepared) = ready("c-c1", &["chain_stop"]);
    std::fs::write(prepared.record.dir.join("boot"), b"changed").unwrap();
    let before = rig.calls().len();
    let err = session.chain_slice(&prepared, INPUTS).unwrap_err();
    assert_eq!(err.end, ChainEnd::C1ChangedInSlice);
    assert_eq!(err.end.code(), "END:CKPT-CHANGED");
    assert_eq!(rig.calls().len(), before, "nothing was started");
}

#[test]
fn the_slice_and_the_c2_restores_take_names_that_do_not_repeat() {
    let (rig, session, prepared) = ready("c-names", &["chain_stop"]);
    let chained = session.chain_slice(&prepared, INPUTS).unwrap();
    assert_eq!(chained.name.run_number(), 2);
    rig.modes(&["", "", "", ""]);
    let base = chained.as_base(&prepared);
    let one = session.restore_trial(&base, 1, INPUTS).unwrap();
    let two = session.restore_trial(&base, 2, INPUTS).unwrap();
    let names = [
        prepared.name.as_str(),
        chained.name.as_str(),
        one.name.as_str(),
        two.name.as_str(),
    ];
    let mut sorted = names.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), 4, "{names:?}");
    assert_eq!((one.name.run_number(), two.name.run_number()), (3, 4));
    assert!(rig.vms().is_empty());
}

#[test]
fn nothing_the_chain_errors_say_carries_a_banned_word_or_an_option_name() {
    let banned = ["dhyve", "bhyve", "--", "-o ", "sudo", "deterministic."];
    for end in [
        ChainEnd::CapReached,
        ChainEnd::CapDuringSave,
        ChainEnd::NoSecondStop,
        ChainEnd::SecondStopNotAsRequired,
        ChainEnd::SocketEnded,
        ChainEnd::SaveFailed,
        ChainEnd::FilesAbsent,
        ChainEnd::ShutdownFailed,
        ChainEnd::OtherInfra,
        ChainEnd::C1ChangedInSlice,
        ChainEnd::C2Size,
        ChainEnd::C2Memsize,
        ChainEnd::C2Module,
        ChainEnd::C2Changed,
    ] {
        let text = format!(
            "{}",
            hairspring_dhyve::chain::ChainError { end, fault: None }
        );
        for word in banned {
            assert!(!text.contains(word), "{end:?}: {text}");
        }
    }
}

#[test]
fn a_vm_that_does_not_go_after_the_shutdown_is_a_shutdown_failure_and_not_the_cap() {
    let timings = Timings {
        helper_cap: Duration::from_secs(4),
        ..quick()
    };
    let (rig, session, prepared) = ready_with(
        "c-stuck",
        &["chain_stop chain_stuck"],
        timings,
        ChainTimings::default(),
    );
    let err = session.chain_slice(&prepared, INPUTS).unwrap_err();
    assert_eq!(err.end, ChainEnd::ShutdownFailed);
    assert_eq!(err.end.code(), "END:CHAIN-FAIL");
    assert!(rig.vms().is_empty());
}

#[test]
fn the_second_stop_deadline_counts_from_the_vm_start_and_not_from_the_resume() {
    // The VM is slow to start (300 ms) and then late with its second stop (300 ms): 600 ms from the VM start, 300 from the resume.
    let chain = ChainTimings {
        cap: Duration::from_secs(8),
        second_stop: Duration::from_millis(450),
        ..ChainTimings::default()
    };
    let (rig, session, prepared) =
        ready_with("c-r4", &["slow_start=300 chain_late"], quick(), chain);
    let err = session.chain_slice(&prepared, INPUTS).unwrap_err();
    assert_eq!(err.end, ChainEnd::NoSecondStop);
    assert!(rig.vms().is_empty());
    // The same VM within the deadline from the start is taken.
    let chain = ChainTimings {
        second_stop: Duration::from_secs(5),
        ..chain
    };
    let (_rig, session, prepared) =
        ready_with("c-r4ok", &["slow_start=300 chain_late"], quick(), chain);
    assert!(session.chain_slice(&prepared, INPUTS).is_ok());
}

#[test]
fn the_save_and_the_wait_for_its_files_share_one_bound() {
    // The save does not return; its bound is the chain's save wait, not the helper bound (60 s here; the fake's save returns
    // after 20 s).
    let timings = Timings {
        helper_cap: Duration::from_secs(60),
        ..quick()
    };
    let chain = ChainTimings {
        save_wait: Duration::from_millis(400),
        ..ChainTimings::default()
    };
    let (rig, session, prepared) = ready_with("c-savewait", &["chain_stop"], timings, chain);
    rig.ctl(&["checkpoint_c2=hang"]);
    let started = Instant::now();
    let err = session.chain_slice(&prepared, INPUTS).unwrap_err();
    assert_eq!(err.end, ChainEnd::SaveFailed);
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
    assert!(rig.vms().is_empty());
}

#[test]
fn a_chain_directory_that_already_holds_a_file_refuses_the_slice_before_a_vm_starts() {
    let (rig, session, prepared) = ready("c-there", &["chain_stop"]);
    let c2 = rig.host.state_dir.join("ckpt-c2").join(common::FIRST_STAMP);
    std::fs::create_dir_all(&c2).unwrap();
    std::fs::write(c2.join("boot.meta"), b"old").unwrap();
    let before = rig.calls().len();
    let err = session.chain_slice(&prepared, INPUTS).unwrap_err();
    assert_eq!(err.end, ChainEnd::ThirdSave);
    assert_eq!(rig.calls().len(), before, "nothing was started or run");
}

fn slice_ends(name: &str, slice: &str, ctl: &[&str]) -> ChainEnd {
    let (rig, session, prepared) = ready(name, &[slice]);
    if !ctl.is_empty() {
        rig.ctl(ctl);
    }
    session.chain_slice(&prepared, INPUTS).unwrap_err().end
}

#[test]
fn c1_is_checked_before_c2s_module_in_every_order_of_fault() {
    // c1 changed and c2 of another module at once: c1 changed , END:CKPT-CHANGED.
    let both = slice_ends(
        "c-both",
        "chain_stop tamper_ckpt",
        &["checkpoint_c2=old_module"],
    );
    assert_eq!(both, ChainEnd::C1ChangedInSlice);
    assert_eq!(both.code(), "END:CKPT-CHANGED");
    // c1 changed only.
    assert_eq!(
        slice_ends("c-c1only", "chain_stop tamper_ckpt", &[]),
        ChainEnd::C1ChangedInSlice
    );
    // c1 changed and c2's pointer unreadable: still c1, whatever else c2 is.
    assert_eq!(
        slice_ends(
            "c-undec",
            "chain_stop tamper_ckpt",
            &["checkpoint_c2=undecodable"]
        ),
        ChainEnd::C1ChangedInSlice
    );
    // c2 of another module only.
    assert_eq!(
        slice_ends("c-modonly", "chain_stop", &["checkpoint_c2=old_module"]),
        ChainEnd::C2Module
    );
}

#[test]
fn the_c2_gates_are_checked_in_the_designs_order_size_then_memsize_then_module() {
    assert_eq!(
        slice_ends(
            "c-sizemod",
            "chain_stop",
            &["checkpoint_c2=size_differs_old_module"]
        ),
        ChainEnd::C2Size
    );
    assert_eq!(
        slice_ends(
            "c-memmod",
            "chain_stop",
            &["checkpoint_c2=memsize_differs_old_module"]
        ),
        ChainEnd::C2Memsize
    );
}

#[test]
fn a_slice_given_another_job_than_the_prepares_starts_nothing() {
    let (rig, session, prepared) = ready("c-job", &["chain_stop"]);
    let before = rig.calls().len();
    let other = Inputs {
        job: INPUTS.job + 1,
        ..INPUTS
    };
    let err = session.chain_slice(&prepared, other).unwrap_err();
    assert_eq!(err.end, ChainEnd::OtherInfra);
    assert_eq!(rig.calls().len(), before, "nothing was started or run");
    // The same job is taken, and both starts read it.
    session.chain_slice(&prepared, INPUTS).unwrap();
    let jobs: Vec<String> = rig.starts();
    assert_eq!(jobs.len(), 2, "{jobs:?}");
    assert!(jobs.iter().all(|l| l.ends_with("job=2")), "{jobs:?}");
}

#[test]
fn a_slice_whose_vm_did_not_stop_where_it_was_told_to_has_a_row_of_its_own() {
    let (_rig, session, prepared) = ready("c-wrong-stop", &["chain_stop shutdown_exit=6"]);
    let err = session.chain_slice(&prepared, INPUTS).unwrap_err();
    assert_eq!(err.end, ChainEnd::WrongStop);
    assert_eq!(
        err.to_string(),
        "the machine did not stop at the count it was told to; this trial gives no answer"
    );
}
