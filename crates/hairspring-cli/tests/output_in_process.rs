//! The output of trials that run inside the command itself (a WebAssembly module, a model) is stored and can be searched.
use std::path::{Path, PathBuf};
use std::process::Command;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "hairspring-cli-in-process-{name}-{}-{}",
        std::process::id(),
        hairspring_store::now_ms()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn hairspring(dir: &Path, args: &[&str]) -> (Option<i32>, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_hairspring"))
        .args(args)
        .current_dir(dir)
        .env_remove("HAIRSPRING_DATABASE_URL")
        .output()
        .expect("binary runs");
    let both = [o.stdout, o.stderr].concat();
    (o.status.code(), String::from_utf8_lossy(&both).into_owned())
}

/// The id of the only run that is stored.
fn run_id(dir: &Path) -> String {
    let (_, runs) = hairspring(dir, &["results", "--limit", "1"]);
    let id = runs.split_whitespace().next();
    id.unwrap_or_else(|| panic!("no run: {runs}")).to_owned()
}

/// Says what it chose and fails when that is 1.
const MODULE: &str = r#"(module
  (import "hairspring" "choose" (func $choose (param i32) (result i32)))
  (import "hairspring" "log" (func $log (param i32 i32)))
  (memory (export "memory") 1)
  (data (i32.const 0) "picked plumpicked pear")
  (func (export "run") (result i32) (local $c i32)
    (local.set $c (call $choose (i32.const 2)))
    (call $log (i32.mul (local.get $c) (i32.const 11)) (i32.const 11))
    (local.get $c)))"#;

#[test]
fn the_log_of_a_module_tells_failing_seeds_from_passing_ones() {
    let dir = scratch("wasm");
    std::fs::write(dir.join("m.wat"), MODULE).unwrap();
    std::fs::write(
        dir.join("hairspring.toml"),
        "[target.m]\nkind = \"wasm\"\nmodule = \"m.wat\"\nparallelism = 3\n",
    )
    .unwrap();
    let (code, text) = hairspring(
        &dir,
        &["test", "m", "--sweep", "--trials", "20", "--seed", "1"],
    );
    assert_eq!(code, Some(1), "{text}");
    let run = run_id(&dir);
    let (code, found) = hairspring(&dir, &["search-output", &run, "picked pear"]);
    assert_eq!(code, Some(0), "{found}");
    let rows = |group: &str| -> Vec<u64> {
        let line = found
            .lines()
            .find(|l| l.starts_with(&format!("  {group} ")));
        let numbers = line.unwrap_or_else(|| panic!("{found}")).split_whitespace();
        numbers.skip(1).map(|n| n.parse().unwrap()).collect()
    };
    // Trials of this backend count in no rate, so the passing ones are listed as "other".
    let (failed, passed) = (rows("failed"), rows("other"));
    assert!(failed[0] > 0 && failed[1..] == [0, 0], "{found}");
    assert!(passed[1] > 0 && passed[0] == 0 && passed[2] == 0, "{found}");
    let (_, bugs) = hairspring(&dir, &["bugs", &run]);
    assert!(
        bugs.contains("picked pear"),
        "a line that no passing trial printed: {bugs}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_steps_of_a_failing_walk_can_be_searched() {
    let dir = scratch("sim");
    let sweep = [
        "test",
        "lock-lease",
        "--sweep",
        "--trials",
        "3",
        "--seed",
        "7",
    ];
    let (code, text) = hairspring(&dir, &sweep);
    assert_eq!(code, Some(1), "{text}");
    let (code, found) = hairspring(&dir, &["search-output", &run_id(&dir), "step 0: "]);
    assert_eq!(code, Some(0), "{found}");
    assert!(found.contains("trial 0  stdout line 1"), "{found}");
    std::fs::remove_dir_all(&dir).ok();
}
