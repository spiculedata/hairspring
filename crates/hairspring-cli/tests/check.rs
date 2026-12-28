//! `hairspring check`: exit codes, wording, the bundle it writes and the refusal of a target with no state key.
use hairspring_core::{ActionId, Sim};
use hairspring_engine::erased::Registry;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "hairspring-cli-check-{name}-{}-{}",
        std::process::id(),
        hairspring_store::now_ms()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn hairspring(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hairspring"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("binary runs")
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[test]
fn a_violation_exits_1_writes_a_bundle_and_replay_fails_on_it() {
    let d = scratch("violation");
    let o = hairspring(&d, &["check", "pubsub-buggy"]);
    assert_eq!(o.status.code(), Some(1), "{}", out(&o));
    let s = out(&o);
    assert!(s.contains("VIOLATION within these limits"), "{s}");
    assert!(s.contains("not the real program"), "{s}");
    let bundles: Vec<_> = std::fs::read_dir(d.join(".hairspring/bundles"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(bundles.len(), 1);
    let r = hairspring(&d, &["replay", bundles[0].to_str().unwrap()]);
    assert_eq!(r.status.code(), Some(1), "{}", out(&r));
    assert!(out(&r).contains("reproduced"), "{}", out(&r));
}

#[test]
fn a_completed_search_with_no_violation_exits_0_and_says_how_far_it_looked() {
    let d = scratch("closed");
    let o = hairspring(&d, &["check", "pubsub-atomic"]);
    assert_eq!(o.status.code(), Some(0), "{}", out(&o));
    let s = out(&o);
    assert!(s.contains("NO VIOLATION within these limits"), "{s}");
    assert!(s.contains("every reachable state was visited"), "{s}");
    assert!(
        s.contains("max states 1000000") && s.contains("max depth 1000"),
        "{s}"
    );
    assert!(!d.join(".hairspring/bundles").exists());
}

#[test]
fn a_limit_exits_3_and_concludes_nothing() {
    let d = scratch("limit");
    for (flag, value) in [("--max-states", "50"), ("--max-depth", "4")] {
        let o = hairspring(&d, &["check", "pubsub-atomic", flag, value]);
        assert_eq!(o.status.code(), Some(3), "{flag}: {}", out(&o));
        let s = out(&o);
        assert!(s.contains("NOTHING CONCLUDED within these limits"), "{s}");
        assert!(s.contains("not a pass"), "{s}");
    }
}

#[test]
fn json_output_carries_the_limits_counts_and_status() {
    let d = scratch("json");
    let o = hairspring(&d, &["check", "pubsub-atomic", "--format", "json"]);
    assert_eq!(o.status.code(), Some(0), "{}", out(&o));
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    assert_eq!(v["status"], "no_violation");
    assert_eq!(v["max_states"], 1_000_000);
    assert_eq!(v["max_depth"], 1000);
    assert!(v["states"].as_u64().unwrap() > 0 && v["depth"].as_u64().unwrap() > 0);
    assert!(v["failure"].is_null());
}

#[test]
fn an_unknown_target_and_a_zero_state_limit_exit_2() {
    let d = scratch("errors");
    assert_eq!(hairspring(&d, &["check", "nope"]).status.code(), Some(2));
    let o = hairspring(&d, &["check", "pubsub-atomic", "--max-states", "0"]);
    assert_eq!(o.status.code(), Some(2));
}

#[derive(Clone, Debug)]
struct Keyless;
impl Sim for Keyless {
    type Action = ();
    fn enabled(&self) -> Vec<()> {
        vec![]
    }
    fn action_id(_: &()) -> ActionId {
        0
    }
    fn apply(&self, _: ()) -> Self {
        Keyless
    }
    fn signature(&self) -> u64 {
        0
    }
    fn violated(&self) -> bool {
        false
    }
}

#[test]
fn a_target_without_a_state_key_exits_2_with_a_clear_message() {
    let registry = Registry::new_with("keyless", "no key", || Keyless);
    let (mut o, mut e) = (Vec::new(), Vec::new());
    let code = hairspring_cli::run(
        registry,
        [
            "hairspring",
            "--config",
            "/nonexistent/hairspring.toml",
            "check",
            "keyless",
        ],
        &mut o,
        &mut e,
    );
    assert_eq!(code, 2);
    let e = String::from_utf8(e).unwrap();
    assert!(e.contains("state_key"), "{e}");
}

#[test]
fn an_unwritable_bundle_directory_still_prints_the_violation_and_exits_2() {
    let d = scratch("unwritable");
    std::fs::write(d.join("blocker"), "a file, not a directory").unwrap();
    let blocked = d.join("blocker").join("bundles");
    let o = hairspring(
        &d,
        &[
            "check",
            "pubsub-buggy",
            "--bundle-dir",
            blocked.to_str().unwrap(),
        ],
    );
    // 2, not 1: a violation that could not be saved as a bundle is reported as an error, never as something softer.
    assert_eq!(o.status.code(), Some(2), "{}", out(&o));
    assert!(
        out(&o).contains("VIOLATION within these limits"),
        "{}",
        out(&o)
    );
    assert!(
        String::from_utf8_lossy(&o.stderr).contains("bundle"),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let j = hairspring(
        &d,
        &[
            "check",
            "pubsub-buggy",
            "--format",
            "json",
            "--bundle-dir",
            blocked.to_str().unwrap(),
        ],
    );
    assert_eq!(j.status.code(), Some(2));
    let v: serde_json::Value = serde_json::from_str(&out(&j)).unwrap();
    assert_eq!(v["status"], "violation");
    assert!(v["bundle_error"].is_string() && v["bundle_file"].is_null());
}

#[test]
fn a_model_that_panics_exits_2_not_0() {
    #[derive(Clone, Debug)]
    struct Panics(u8);
    impl Sim for Panics {
        type Action = ();
        fn enabled(&self) -> Vec<()> {
            vec![()]
        }
        fn action_id(_: &()) -> ActionId {
            1
        }
        fn apply(&self, _: ()) -> Self {
            assert!(self.0 < 2, "model bug");
            Panics(self.0 + 1)
        }
        fn signature(&self) -> u64 {
            0
        }
        fn violated(&self) -> bool {
            false
        }
        fn state_key(&self) -> Option<Vec<u8>> {
            Some(vec![self.0])
        }
    }
    let registry = Registry::new_with("panics", "p", || Panics(0));
    let (mut o, mut e) = (Vec::new(), Vec::new());
    let code = hairspring_cli::run(
        registry,
        [
            "hairspring",
            "--config",
            "/nonexistent/hairspring.toml",
            "check",
            "panics",
        ],
        &mut o,
        &mut e,
    );
    assert_eq!(code, 2);
    assert!(String::from_utf8(e).unwrap().contains("panicked"));
}

#[derive(Clone, Debug)]
struct ConstantText(u8);
impl Sim for ConstantText {
    type Action = ();
    fn enabled(&self) -> Vec<()> {
        if self.0 < 3 {
            vec![()]
        } else {
            vec![]
        }
    }
    fn action_id(_: &()) -> ActionId {
        1
    }
    fn apply(&self, _: ()) -> Self {
        ConstantText(self.0 + 1)
    }
    fn signature(&self) -> u64 {
        0
    }
    fn violated(&self) -> bool {
        false
    }
    fn state_key(&self) -> Option<Vec<u8>> {
        Some(vec![self.0])
    }
    fn state_text(&self) -> Option<String> {
        Some("same".to_string())
    }
}

#[test]
fn the_output_says_so_when_the_key_was_only_partly_checked() {
    let registry = Registry::new_with("flat", "f", || ConstantText(0));
    let (mut o, mut e) = (Vec::new(), Vec::new());
    let code = hairspring_cli::run(
        registry,
        [
            "hairspring",
            "--config",
            "/nonexistent/hairspring.toml",
            "check",
            "flat",
        ],
        &mut o,
        &mut e,
    );
    assert_eq!(code, 0);
    let o = String::from_utf8(o).unwrap();
    assert!(o.contains("only partly checked"), "{o}");
    // A built-in target gives text that tells its states apart, so the note is absent.
    let d = scratch("fully");
    assert!(!out(&hairspring(&d, &["check", "pubsub-atomic"])).contains("partly checked"));
}

#[test]
fn a_violation_past_a_limit_says_so_and_one_inside_the_limits_does_not() {
    let d = scratch("past");
    // lock-lease's shortest violation is 8 steps; level 7 is the last that is expanded.
    let o = hairspring(&d, &["check", "lock-lease", "--max-depth", "7"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(out(&o).contains("past a limit"), "{}", out(&o));
    let o = hairspring(&d, &["check", "lock-lease"]);
    assert!(!out(&o).contains("past a limit"), "{}", out(&o));
}
