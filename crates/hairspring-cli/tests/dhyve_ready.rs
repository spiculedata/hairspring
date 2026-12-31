//! `hairspring test` on a dhyve target saved at `ready`, through the real command line against the stand-in VM programs:
//! what is said while it waits, and that the warning about a seed the program never picked up reaches the result that is
//! printed (text and JSON), which is read back from the store. Build the stand-ins first with
//! `cargo build -p hairspring-dhyve --features fake-vmm --bin dhyve-fake-vmm`, or name them in `HAIRSPRING_TEST_FAKE_VMM`.
#![cfg(all(unix, feature = "dhyve-fake"))]
mod common;
use common::dhyve::{text, Rig};

const SWEEP: [&str; 6] = ["test", "t", "--sweep", "--seeds", "1..4", "--format"];

fn run(rig: &Rig, format: &str) -> std::process::Output {
    let mut args = SWEEP.to_vec();
    args.push(format);
    rig.command(&args).output().unwrap()
}

#[test]
fn the_warning_is_in_the_json_result_the_command_prints() {
    let rig = Rig::new("json", &["user", "seed_read=0"]);
    let o = run(&rig, "json");
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let v: serde_json::Value =
        serde_json::from_slice(&o.stdout).expect("standard output is JSON only");
    let warnings = v[0]["outcome"]["warnings"]
        .as_array()
        .expect("warnings are in the result");
    assert_eq!(warnings.len(), 1, "{v}");
    let w = warnings[0].as_str().unwrap();
    assert!(w.contains("never picked up its seed"), "{w}");
    assert!(w.contains("/dev/hs/seed"), "{w}");
    assert!(!w.contains("no effect"), "{w}");
}

#[test]
fn the_warning_is_in_the_text_result_and_stays_beside_a_finding() {
    let rig = Rig::new("text", &["user", "exit_odd seed_read=0"]);
    let o = run(&rig, "text");
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    let said = String::from_utf8_lossy(&o.stdout).to_string();
    assert!(said.contains("warning: "), "{said}");
    assert!(said.contains("never picked up its seed"), "{said}");
    assert!(said.to_lowercase().contains("fail"), "{said}");
}

#[test]
fn a_program_that_took_its_seed_has_no_warning() {
    let rig = Rig::new("none", &["user"]);
    let o = run(&rig, "json");
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert!(v[0]["outcome"].get("warnings").is_none(), "{v}");
}

#[test]
fn the_wait_for_ready_is_said_on_standard_error_and_not_in_json() {
    let rig = Rig::new("wait", &["user"]);
    let o = run(&rig, "json");
    let (out, err) = (
        String::from_utf8_lossy(&o.stdout).to_string(),
        String::from_utf8_lossy(&o.stderr).to_string(),
    );
    assert!(
        err.contains("waiting for the program to say `ready`"),
        "{err}"
    );
    assert!(err.contains("s so far, up to 900 s"), "{err}");
    assert!(
        err.contains("start-up runs once and is the same for every seed"),
        "{err}"
    );
    assert!(!out.contains("waiting for"), "{out}");
    serde_json::from_str::<serde_json::Value>(&out).expect("standard output stays JSON");
}

#[test]
fn a_program_that_never_says_ready_ends_with_an_error_that_names_the_key() {
    let rig = Rig::new("never", &["user never_ready"]);
    std::fs::write(
        rig.root.join("hairspring.toml"),
        "[target.t]\nkind = \"process\"\nbackend = \"dhyve\"\ncommand = [\"/bin/app\"]\nrootfs = \"rootfs\"\ncheckpoint_at = \"ready\"\nready_timeout_secs = 2\n",
    )
    .unwrap();
    let o = run(&rig, "json");
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert!(text(&o).contains("ready_timeout_secs"), "{}", text(&o));
}

#[test]
fn the_lines_of_a_failed_program_are_told_apart_in_one_line() {
    let rig = Rig::new(
        "tail",
        &["user ready_fail=ended-before-ready ready_fail_n=3"],
    );
    std::fs::write(
        rig.root.join("fake/pre_ready_events"),
        "O server starting\nE bind: address in use\n",
    )
    .unwrap();
    let o = run(&rig, "text");
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    let said = text(&o);
    assert!(
        said.contains("The end of its output: server starting | bind: address in use"),
        "{said}"
    );
}

#[test]
fn a_java_stack_trace_in_the_error_keeps_the_exceptions_message() {
    let rig = Rig::new(
        "trace",
        &["user ready_fail=ended-before-ready ready_fail_n=1"],
    );
    let mut events = String::from(
        "E Exception in thread \"main\" java.lang.IllegalStateException: the price list is damaged\n",
    );
    for i in 1..=18 {
        events.push_str(&format!(
            "E \tat com.example.prices.Loader.step{i}(Loader.java:{i})\n"
        ));
    }
    events.push_str("E Caused by: java.io.IOException: unexpected end of file\nE \t... 3 more\n");
    std::fs::write(rig.root.join("fake/pre_ready_events"), events).unwrap();
    let o = run(&rig, "text");
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    let said = text(&o);
    assert!(said.contains("the price list is damaged"), "{said}");
    assert!(said.contains("unexpected end of file"), "{said}");
    assert!(!said.contains("step9("), "{said}");
}
