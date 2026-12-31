use super::*;
use crate::docker::Request;
use serde_json::Value;
use std::sync::atomic::Ordering;

#[test]
fn a_pack_that_cannot_be_finished_leaves_nothing_under_its_name() {
    let work = Work::new(&std::env::temp_dir()).unwrap();
    let request = Request {
        files: Vec::new(),
        profiles: Vec::new(),
        env_files: Vec::new(),
    };
    let output = work.path("out");
    let order = Order {
        request: &request,
        project: &Value::Null,
        test: "check",
        output: &output,
        notices: Vec::new(),
    };
    let stop = AtomicBool::new(false);
    let mut packer = Packer {
        order: &order,
        work: &work,
        stop: &stop,
        parts: Vec::new(),
    };
    packer
        .add_bytes("plan.txt".into(), "plan", b"text")
        .unwrap();
    stop.store(true, Ordering::SeqCst);
    assert!(packer.write("{}").unwrap_err().contains("interrupted"));
    assert!(!output.exists());
    stop.store(false, Ordering::SeqCst);
    std::fs::remove_file(work.path("pack")).unwrap();
    // Somebody else was faster.
    std::fs::write(&output, "theirs").unwrap();
    assert!(packer.write("{}").unwrap_err().contains("is there now"));
    assert_eq!(std::fs::read(&output).unwrap(), b"theirs");
    std::fs::remove_file(work.path("pack")).unwrap();
    std::fs::remove_file(&output).unwrap();
    packer.write("{}").unwrap();
    assert!(output.exists());
}

#[test]
fn a_secret_of_1_mib_is_taken_and_one_byte_more_is_not() {
    let work = Work::new(&std::env::temp_dir()).unwrap();
    let path = work.path("pw");
    for (size, is_taken) in [(MAX_SECRET_BYTES, true), (MAX_SECRET_BYTES + 1, false)] {
        std::fs::write(&path, vec![b'x'; size as usize]).unwrap();
        assert_eq!(
            read_secret(&path).map(|b| b.len() as u64).ok(),
            is_taken.then_some(size)
        );
    }
    assert!(read_secret(&path).unwrap_err().contains("over 1 MiB"));
}
