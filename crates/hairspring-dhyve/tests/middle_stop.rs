//! A stop at a chosen branch count, against the fake VM: ask a restored VM for a stop, save it there, end it, and
//! restore the save with `kind=fence`. Experimental and off unless a session is made with `with_stop_saves`. The fake plays a
//! reading of the dhyve source: the stop is a STOPPED event at the count that was asked for.
mod common;
use common::Rig;
use hairspring_dhyve::chain_end::ChainEnd;
use hairspring_dhyve::fwcfg::Inputs;
use hairspring_dhyve::layout::StateLayout;
use hairspring_dhyve::middle_stop::{StopAt, MAX_STOPS, MAX_STOP_RUN};
use hairspring_dhyve::prepare::Prepared;
use hairspring_dhyve::session::{Ended, Session};
use hairspring_dhyve::wire::Kind;

const INPUTS: Inputs = Inputs::new(7, 0);
const TARGET: u64 = 1_395_000;
const LIMIT: u64 = 4_000_000_000;
const AT: StopAt = StopAt {
    slot: 1,
    run: 2,
    target: TARGET,
};

/// A session whose limit is counted from the save, as ready mode's is.
fn from_save(rig: &Rig) -> Session {
    rig.session()
        .with_shape(rig.host.shape.limited_from_checkpoint())
}

fn ready(name: &str, slice: &str) -> (Rig, Session, Prepared) {
    let rig = Rig::new(name);
    let session = from_save(&rig).with_stop_saves();
    rig.modes(&["", slice, ""]);
    let prepared = session.prepare(INPUTS).unwrap();
    (rig, session, prepared)
}

fn value<'a>(words: &'a [String], key: &str) -> Option<&'a str> {
    words
        .iter()
        .find_map(|w| w.strip_prefix(&format!("{key}=")))
}

#[test]
fn a_stop_is_asked_for_at_the_count_saved_there_and_restored_as_a_fence() {
    let (rig, session, prepared) = ready("sl-good", "fence_stop");
    let stop = session.stop_slice(&prepared, INPUTS, AT).unwrap();
    assert_eq!(stop.c2.keys.kind, Kind::Stopped);
    assert_eq!(stop.c2.keys.branch_count, TARGET);
    assert_eq!(stop.c2.keys.stop_seq, prepared.record.keys.stop_seq + 1);
    let dir = StateLayout::new(&rig.host.state_dir, false)
        .stop_checkpoint_dir(&prepared.stamp, 1)
        .unwrap();
    assert_eq!(stop.c2.dir, dir);
    let base = stop.as_base(&prepared);
    for run in [3, 4] {
        let trial = session
            .restore_stop_trial(&base, run, INPUTS, LIMIT)
            .unwrap();
        assert_eq!(trial.ended, Ended::Exited(Some(0)));
        assert!(trial.serial.unwrap().exit.is_some());
        assert_eq!(trial.control.resume_sent, 1);
    }
    let starts = rig.start_words();
    assert_eq!(starts.len(), 4, "a prepare, a slice and two restores");
    // Both places that arm the fence are given the same count, so their order cannot matter.
    assert_eq!(
        value(&starts[1], "dhyve.director.restore.kind"),
        Some("ready")
    );
    assert_eq!(
        value(&starts[1], "deterministic.max_branches"),
        Some("1395000")
    );
    for s in &starts[2..] {
        assert_eq!(value(s, "dhyve.director.restore.kind"), Some("fence"));
        assert_eq!(
            value(s, "dhyve.director.restore.branch_count"),
            Some("1395000")
        );
        // The limit of the uninterrupted run, not one counted again from the stop.
        assert_eq!(value(s, "deterministic.max_branches"), Some("4000000000"));
    }
    assert!(rig.vms().is_empty());
}

#[test]
fn a_reference_run_from_the_first_save_is_an_ordinary_ready_restore() {
    let (rig, session, prepared) = ready("sl-ref", "");
    let trial = session
        .restore_stop_trial(&prepared, 2, INPUTS, LIMIT)
        .unwrap();
    assert_eq!(trial.ended, Ended::Exited(Some(0)));
    let starts = rig.start_words();
    assert_eq!(
        value(&starts[1], "dhyve.director.restore.kind"),
        Some("ready")
    );
}

#[test]
fn a_vm_that_does_not_stop_as_asked_gives_no_save() {
    for (name, words, end) in [
        (
            "sl-seq",
            "fence_stop chain_wrong_seq",
            ChainEnd::SecondStopNotAsRequired,
        ),
        (
            "sl-held",
            "fence_stop chain_not_held",
            ChainEnd::SecondStopNotAsRequired,
        ),
        ("sl-kind", "chain_stop", ChainEnd::OtherInfra),
    ] {
        let (rig, session, prepared) = ready(name, words);
        let got = session.stop_slice(&prepared, INPUTS, AT).unwrap_err();
        assert_eq!(got.end, end, "{name}");
        assert!(rig.vms().is_empty(), "{name}");
    }
}

#[test]
fn a_stop_that_comes_while_the_log_is_still_read_is_not_lost() {
    let (_rig, session, prepared) = ready("sl-early", "fence_stop chain_early");
    let stop = session.stop_slice(&prepared, INPUTS, AT).unwrap();
    assert_eq!(stop.c2.keys.branch_count, TARGET);
}

#[test]
fn a_slot_a_run_or_a_count_that_cannot_be_is_refused_before_anything_starts() {
    let (rig, session, prepared) = ready("sl-bad", "fence_stop");
    let before = prepared.record.keys.branch_count;
    for at in [
        StopAt { slot: 0, ..AT },
        StopAt {
            slot: MAX_STOPS + 1,
            ..AT
        },
        StopAt { run: 1, ..AT },
        StopAt {
            run: MAX_STOP_RUN + 1,
            ..AT
        },
        StopAt {
            target: before,
            ..AT
        },
    ] {
        assert!(session.stop_slice(&prepared, INPUTS, at).is_err(), "{at:?}");
    }
    assert_eq!(rig.start_words().len(), 1);
}

#[test]
fn a_session_not_made_for_it_cannot_stop_at_a_count_or_restore_a_fence() {
    let (rig, made, prepared) = ready("sl-off", "fence_stop");
    let stop = made.stop_slice(&prepared, INPUTS, AT).unwrap();
    let plain = from_save(&rig);
    assert!(plain
        .stop_slice(
            &prepared,
            INPUTS,
            StopAt {
                slot: 2,
                run: 5,
                ..AT
            }
        )
        .is_err());
    let base = stop.as_base(&prepared);
    assert!(plain.restore_stop_trial(&base, 5, INPUTS, LIMIT).is_err());
    assert!(plain.restore_trial(&base, 5, INPUTS).is_err());
    assert_eq!(rig.start_words().len(), 2, "nothing more was started");
}

#[test]
fn each_slot_is_saved_into_once() {
    let (rig, session, prepared) = ready("sl-once", "fence_stop");
    session.stop_slice(&prepared, INPUTS, AT).unwrap();
    let again = session
        .stop_slice(&prepared, INPUTS, StopAt { run: 3, ..AT })
        .unwrap_err();
    assert_eq!(again.end, ChainEnd::ThirdSave);
    assert_eq!(rig.start_words().len(), 2);
}
