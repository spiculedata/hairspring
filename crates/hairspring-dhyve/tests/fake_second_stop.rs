//! What a plain restore (Restore mode, no chain) does when the VM stops a second time, through a session. These pin today's behaviour, the baseline chain mode must
//! not disturb: the Director closes the socket at the connect line, so a second READY meets a closed socket. A VM that ends by status 4 and one that ends by signal 13 are
//! both infrastructure errors, told apart by how the VM ended; neither is a finding.
//!
//! The VM's ending in that case is this crate's reading of dhyve source nobody has run (a failed event write is an abort
//! with status 4, and no SIGPIPE guard was found, so the process may die by the signal); the fake plays both readings.
mod common;
use common::Rig;
use hairspring_dhyve::error::InfraKind;
use hairspring_dhyve::fwcfg::Inputs;
use hairspring_dhyve::judge::{judge_trial, observe};
use hairspring_dhyve::prepare::Prepared;
use hairspring_dhyve::session::{Ended, Session};
use std::process::Command;
use std::time::Duration;

const INPUTS: Inputs = Inputs { seed: 7, job: 0 };
const CAP_SECS: u64 = 8;

fn ready(name: &str, mode: &str) -> (Rig, Session, Prepared) {
    let rig = Rig::new(name);
    let session = rig.session();
    let prepared = session.prepare(INPUTS).unwrap();
    rig.modes(&["", mode]);
    (rig, session, prepared)
}

fn processes_mentioning(text: &str) -> usize {
    let out = Command::new("/bin/ps")
        .args(["-ax", "-o", "command"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.contains(text))
        .count()
}

fn left_nothing(rig: &Rig) {
    assert!(rig.vms().is_empty(), "a VM is left: {:?}", rig.vms());
    assert!(rig.left("sock").is_empty(), "a socket is left");
}

#[test]
fn a_plain_restore_that_reaches_a_second_stop_is_stop_again_not_a_hang() {
    let (rig, session, prepared) = ready("ss-f6", "chain_stop");
    let started = std::time::Instant::now();
    let run = session.restore_trial(&prepared, 0, INPUTS).unwrap();
    assert!(
        observe(&run).resume_seen,
        "the resume was taken before the second stop"
    );
    let err = judge_trial(&run, CAP_SECS, false).unwrap_err();
    assert_eq!(err.kind, InfraKind::StoppedAgain, "{err}");
    assert!(
        started.elapsed() < Duration::from_secs(CAP_SECS),
        "not a hang"
    );
    left_nothing(&rig);
}

#[test]
fn a_second_stop_into_a_closed_socket_that_ends_with_status_4_is_named_and_classified() {
    let (rig, session, prepared) = ready("ss-f7", "second_exit4");
    let run = session.restore_trial(&prepared, 0, INPUTS).unwrap();
    assert_eq!(run.ended, Ended::Exited(Some(4)));
    let err = judge_trial(&run, CAP_SECS, false).unwrap_err();
    assert_eq!(err.kind, InfraKind::SerialMissing, "{err}");
    left_nothing(&rig);
}

#[test]
fn a_second_stop_into_a_closed_socket_that_ends_by_signal_13_is_named_and_leaves_nothing() {
    let (rig, session, prepared) = ready("ss-f8", "second_sigpipe");
    let run = session.restore_trial(&prepared, 0, INPUTS).unwrap();
    assert_eq!(
        run.ended,
        Ended::Exited(None),
        "ended by a signal, no status"
    );
    let err = judge_trial(&run, CAP_SECS, false).unwrap_err();
    assert_eq!(err.kind, InfraKind::SerialMissing, "{err}");
    assert_eq!(
        processes_mentioning(&rig.root.display().to_string()),
        0,
        "a process is left"
    );
    left_nothing(&rig);
}
