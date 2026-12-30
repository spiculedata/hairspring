//! A prepare writes the guest's memory to a file and keeps a checkpoint as big again, so it asks for twice the memory (and
//! the image and the logs) before it starts a VM. Checked with a limit set so that once the memory would fit and twice does not.
mod common;
use common::{quick, Rig};
use hairspring_dhyve::error::InfraKind;
use hairspring_dhyve::fwcfg::Inputs;
use hairspring_dhyve::logs::{parse_free_kib, Bounds};
use hairspring_dhyve::session::Session;
use hairspring_dhyve::shape::VmShape;

const MIB: u64 = 1024 * 1024;

fn free_bytes(dir: &std::path::Path) -> u64 {
    let out = std::process::Command::new("df")
        .arg("-Pk")
        .arg(dir)
        .output()
        .unwrap();
    parse_free_kib(&String::from_utf8_lossy(&out.stdout)).unwrap() * 1024
}

#[test]
fn a_prepare_that_would_fit_one_copy_of_the_memory_but_not_two_is_refused_before_any_vm() {
    let rig = Rig::new("space-two");
    std::fs::create_dir_all(&rig.host.state_dir).unwrap();
    let shape = VmShape::new(1024, 4_000_000_000).unwrap();
    let free = free_bytes(&rig.host.state_dir);
    let memory = shape.memory_bytes();
    // One copy of the memory fits with 8 MiB to spare; the second does not.
    let log = free
        .checked_sub(memory + 8 * MIB + 16 * MIB)
        .expect("this machine has less free space than one guest memory");
    let bounds = Bounds {
        run_log_bytes: log,
        uart_log_bytes: 16 * MIB,
        min_free_kib: 1,
    };
    let session = Session::new(rig.host.clone(), quick(), bounds).with_shape(shape);
    let err = session.prepare(Inputs::new(7, 0)).unwrap_err();
    assert_eq!(err.kind, InfraKind::LowSpace, "{err}");
    assert!(
        rig.vm_nodes().is_empty(),
        "a VM was started before the check"
    );
}

#[test]
fn a_prepare_that_waits_for_ready_asks_for_room_for_its_larger_log() {
    let rig = Rig::new("space-ready");
    std::fs::create_dir_all(&rig.host.state_dir).unwrap();
    // A third of the free space: one log fits, and the six of a wait of 900 seconds do not.
    let bounds = Bounds {
        run_log_bytes: free_bytes(&rig.host.state_dir) / 3,
        uart_log_bytes: MIB,
        min_free_kib: 1,
    };
    let session = Session::new(rig.host.clone(), quick(), bounds);
    let err = session
        .with_ready(900)
        .prepare(Inputs::new(7, 0))
        .unwrap_err();
    assert_eq!(err.kind, InfraKind::LowSpace, "{err}");
    assert!(rig.vm_nodes().is_empty());
    session.prepare(Inputs::new(7, 0)).unwrap();
}
