//! How a VM is ended, whatever the way its process ended and whatever its destroys did. One function ends every VM: it
//! destroys, ends the process (bounded), destroys once more if the first destroy failed, decides from the facts whether the
//! VM is gone, removes our socket only if it is, and otherwise warns with the VM's name and the exact command. The warning
//! never changes the run's verdict and never hides it.
mod common;
use common::{quick, Rig};
use hairspring_dhyve::error::InfraKind;
use hairspring_dhyve::fwcfg::Inputs;
use hairspring_dhyve::host::Timings;
use hairspring_dhyve::signal::Terminator;
use std::time::Duration;

const INPUTS: Inputs = Inputs::new(7, 0);

/// How the VM's process ends.
#[derive(Clone, Copy, Debug)]
enum Process {
    /// It exits by itself (the normal order).
    Itself,
    /// It does not leave when destroyed, and goes on SIGTERM.
    Term,
    /// It ignores SIGTERM too, and goes on SIGKILL.
    Kill,
    /// It cannot be signalled (the terminator refuses), so it is still there when the waits end.
    WillNotDie,
}

/// What the destroys do. The end destroy is the second of a trial's, and the retry is the third.
#[derive(Clone, Copy, Debug)]
enum Destroy {
    Works,
    FailsOnce,
    FailsAlways,
}

struct Cell {
    ok: bool,
    kind: Option<InfraKind>,
    destroys: usize,
    warns: bool,
}

fn expected(process: Process, destroy: Destroy) -> Cell {
    use Destroy::*;
    use Process::*;
    let retried = !matches!(destroy, Works);
    let destroys = 2 + usize::from(retried);
    match (process, destroy) {
        (Itself, FailsAlways) => Cell {
            ok: true,
            kind: None,
            destroys,
            warns: true,
        },
        (Itself, _) => Cell {
            ok: true,
            kind: None,
            destroys,
            warns: false,
        },
        (Term | Kill, FailsAlways) => Cell {
            ok: false,
            kind: Some(InfraKind::VmDidNotExit),
            destroys,
            warns: true,
        },
        (Term | Kill, _) => Cell {
            ok: true,
            kind: None,
            destroys,
            warns: false,
        },
        (WillNotDie, _) => Cell {
            ok: false,
            kind: Some(InfraKind::VmDidNotExit),
            destroys,
            warns: true,
        },
    }
}

fn run_cell(process: Process, destroy: Destroy) {
    let tag = format!("{process:?}/{destroy:?}");
    let rig = Rig::new("end-vm");
    // The short cap is what the cells with a process that stays wait for; a process that exits by itself needs none.
    let trial_cap = if matches!(process, Process::Itself) {
        quick().trial_cap
    } else {
        Duration::from_millis(600)
    };
    let timings = Timings {
        trial_cap,
        ..quick()
    };
    let mut session = rig.session_with(timings);
    if matches!(process, Process::WillNotDie) {
        session = session.with_terminator(Terminator::AlwaysRefused);
    }
    let prepared = session.prepare(INPUTS).unwrap();
    let words = match process {
        Process::Itself => "",
        Process::Term => "hang ignore_destroy",
        Process::Kill | Process::WillNotDie => "hang ignore_destroy ignore_term",
    };
    rig.modes(&["", words]);
    let before = rig
        .calls()
        .iter()
        .filter(|c| c.contains("--destroy"))
        .count();
    // The trial's destroys are numbered from `before`: the one before the start, the one at the end, and the retry.
    let (end, retry) = (before + 2, before + 3);
    let line = match destroy {
        Destroy::Works => None,
        Destroy::FailsOnce => Some(format!("destroy_fail_from={end}\ndestroy_fail_to={end}")),
        Destroy::FailsAlways => Some(format!("destroy_fail_from={end}\ndestroy_fail_to={retry}")),
    };
    if let Some(line) = line {
        let lines: Vec<&str> = line.lines().collect();
        rig.ctl(&lines);
    }
    let result = session.restore_trial(&prepared, 0, INPUTS);
    let want = expected(process, destroy);
    assert_eq!(result.is_ok(), want.ok, "{tag}: {result:?}");
    if let Err(e) = &result {
        assert_eq!(Some(e.kind), want.kind, "{tag}: {e}");
    }
    let destroys = rig
        .calls()
        .iter()
        .filter(|c| c.contains("--destroy"))
        .count()
        - before;
    assert_eq!(destroys, want.destroys, "{tag}: {:?}", rig.calls());
    let warnings = session.warnings();
    assert_eq!(!warnings.is_empty(), want.warns, "{tag}: {warnings:?}");
    // Whether the VM is gone is what the kernel says, and the socket is removed exactly then.
    let gone = rig.vm_nodes().is_empty();
    let socket_left = !rig.sockets().is_empty();
    assert_eq!(
        socket_left, want.warns,
        "{tag}: the socket is left only with a warning"
    );
    if want.warns {
        let name = warnings[0].as_str();
        assert!(name.contains("vmvx_"), "{tag}: names the VM: {name}");
        assert!(
            name.contains("--destroy --vm=vmvx_"),
            "{tag}: gives the command: {name}"
        );
        assert!(name.contains("env -i LD_LIBRARY_PATH="), "{tag}: {name}");
        assert!(
            name.contains(&rig.host.run_dir.display().to_string()),
            "{tag}: {name}"
        );
    } else {
        assert!(
            gone,
            "{tag}: no warning, so the VM is gone: {:?}",
            rig.vm_nodes()
        );
    }
}

#[test]
fn the_process_ends_itself_and_the_destroy_works() {
    run_cell(Process::Itself, Destroy::Works);
}

#[test]
fn the_process_ends_itself_and_the_destroy_fails_once() {
    run_cell(Process::Itself, Destroy::FailsOnce);
}

#[test]
fn the_process_ends_itself_and_the_destroy_always_fails() {
    run_cell(Process::Itself, Destroy::FailsAlways);
}

#[test]
fn sigterm_ends_it_and_the_destroy_works() {
    run_cell(Process::Term, Destroy::Works);
}

#[test]
fn sigterm_ends_it_and_the_destroy_fails_once() {
    run_cell(Process::Term, Destroy::FailsOnce);
}

#[test]
fn sigterm_ends_it_and_the_destroy_always_fails() {
    run_cell(Process::Term, Destroy::FailsAlways);
}

#[test]
fn sigkill_ends_it_and_the_destroy_works() {
    run_cell(Process::Kill, Destroy::Works);
}

#[test]
fn sigkill_ends_it_and_the_destroy_fails_once() {
    run_cell(Process::Kill, Destroy::FailsOnce);
}

#[test]
fn sigkill_ends_it_and_the_destroy_always_fails() {
    run_cell(Process::Kill, Destroy::FailsAlways);
}

#[test]
fn a_process_that_will_not_die_is_an_error_with_a_warning_whatever_the_destroys_do() {
    run_cell(Process::WillNotDie, Destroy::Works);
    run_cell(Process::WillNotDie, Destroy::FailsOnce);
    run_cell(Process::WillNotDie, Destroy::FailsAlways);
}

/// The kernel's word decides too: a destroy that fails every time, for a VM that is no longer in `/dev/vmm`, leaves
/// nothing to warn about, and its socket is removed.
#[test]
fn a_vm_that_is_not_in_the_kernel_is_gone_whatever_its_destroys_said() {
    let rig = Rig::new("end-vm-absent");
    let timings = Timings {
        trial_cap: Duration::from_millis(600),
        ..quick()
    };
    let session = rig.session_with(timings);
    let prepared = session.prepare(INPUTS).unwrap();
    rig.modes(&["", "unregister_on_exit"]);
    let before = rig
        .calls()
        .iter()
        .filter(|c| c.contains("--destroy"))
        .count();
    rig.ctl(&[
        &format!("destroy_fail_from={}", before + 2),
        &format!("destroy_fail_to={}", before + 3),
    ]);
    let result = session.restore_trial(&prepared, 0, INPUTS);
    assert!(result.is_ok(), "{result:?}");
    assert!(session.warnings().is_empty(), "{:?}", session.warnings());
    assert!(rig.vm_nodes().is_empty(), "{:?}", rig.vm_nodes());
    assert!(rig.sockets().is_empty(), "{:?}", rig.sockets());
}
