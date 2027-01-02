//! WASM backend tests. Guests are written in WAT so no toolchain is needed.
use hairspring_core::bundle::Bundle;
use hairspring_engine::config::{Budget, Config, TargetKind, TargetSpec};
use hairspring_engine::engine::{Engine, RunRequest};
use hairspring_engine::erased::Registry;
use hairspring_engine::mode::RunMode;
use hairspring_engine::report::RunStatus;
use hairspring_engine::trial_log::ReportedVerdict;
use hairspring_engine::EngineError;
use hairspring_wasm::{CompiledModule, RunResult, VmConfig, WasmBackend, WasmSettings, WasmVm};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

/// Two "threads" each do read-then-write on a shared balance; `choose(2)` picks who steps next.
const LOST_UPDATE: &str = r#"
(module
  (import "hairspring" "choose" (func $choose (param i32) (result i32)))
  (import "hairspring" "fail" (func $fail (param i32 i32)))
  (memory (export "memory") 1)
  (data (i32.const 0) "lost update")
  (global $bal (mut i32) (i32.const 100))
  (global $atmp (mut i32) (i32.const 0))
  (global $btmp (mut i32) (i32.const 0))
  (global $apc (mut i32) (i32.const 0))
  (global $bpc (mut i32) (i32.const 0))
  (func $step_a
    (if (i32.eqz (global.get $apc))
      (then (global.set $atmp (global.get $bal)) (global.set $apc (i32.const 1)) (return)))
    (if (i32.eq (global.get $apc) (i32.const 1))
      (then (global.set $bal (i32.add (global.get $atmp) (i32.const 10))) (global.set $apc (i32.const 2)))))
  (func $step_b
    (if (i32.eqz (global.get $bpc))
      (then (global.set $btmp (global.get $bal)) (global.set $bpc (i32.const 1)) (return)))
    (if (i32.eq (global.get $bpc) (i32.const 1))
      (then (global.set $bal (i32.add (global.get $btmp) (i32.const 10))) (global.set $bpc (i32.const 2)))))
  (func (export "run") (result i32)
    (block $done
      (loop $l
        (br_if $done (i32.and (i32.eq (global.get $apc) (i32.const 2)) (i32.eq (global.get $bpc) (i32.const 2))))
        (if (i32.eq (call $choose (i32.const 2)) (i32.const 0)) (then (call $step_a)) (else (call $step_b)))
        (br $l)))
    (if (i32.ne (global.get $bal) (i32.const 120)) (then (call $fail (i32.const 0) (i32.const 11))))
    (i32.const 0)))
"#;

/// The fix: the read-modify-write is a single step.
const ATOMIC: &str = r#"
(module
  (import "hairspring" "choose" (func $choose (param i32) (result i32)))
  (import "hairspring" "fail" (func $fail (param i32 i32)))
  (memory (export "memory") 1)
  (data (i32.const 0) "lost update")
  (global $bal (mut i32) (i32.const 100))
  (global $adone (mut i32) (i32.const 0))
  (global $bdone (mut i32) (i32.const 0))
  (func (export "run") (result i32)
    (block $done
      (loop $l
        (br_if $done (i32.and (global.get $adone) (global.get $bdone)))
        (if (i32.eq (call $choose (i32.const 2)) (i32.const 0))
          (then (if (i32.eqz (global.get $adone)) (then (global.set $bal (i32.add (global.get $bal) (i32.const 10))) (global.set $adone (i32.const 1)))))
          (else (if (i32.eqz (global.get $bdone)) (then (global.set $bal (i32.add (global.get $bal) (i32.const 10))) (global.set $bdone (i32.const 1))))))
        (br $l)))
    (if (i32.ne (global.get $bal) (i32.const 120)) (then (call $fail (i32.const 0) (i32.const 11))))
    (i32.const 0)))
"#;

const COUNTER: &str = r#"
(module
  (import "hairspring" "rand_u64" (func $rand (result i64)))
  (memory (export "memory") 1)
  (global $g (export "g") (mut i32) (i32.const 0))
  (func (export "bump") (result i32)
    (i32.store (i32.const 16) (i32.add (i32.load (i32.const 16)) (i32.const 1)))
    (global.set $g (i32.add (global.get $g) (i32.const 1)))
    (i32.load (i32.const 16)))
  (func (export "get") (result i32) (i32.load (i32.const 16)))
  (func (export "getg") (result i32) (global.get $g))
  (func (export "rnd") (result i64) (call $rand)))
"#;

fn cfg() -> VmConfig {
    VmConfig::default()
}

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "hairspring-wasm-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn engine_for(wat: &str, name: &str, budget: Budget) -> (Engine, PathBuf) {
    let dir = scratch(name);
    let path = dir.join("m.wat");
    std::fs::write(&path, wat).unwrap();
    engine_at(&path, budget).map(|e| (e, path)).unwrap()
}

fn engine_at(path: &std::path::Path, budget: Budget) -> Result<Engine, EngineError> {
    let spec = TargetSpec {
        name: "w".into(),
        description: String::new(),
        kind: TargetKind::Wasm {
            module: path.display().to_string(),
            parallelism: 1,
        },
        budget,
    };
    Ok(Engine::new(
        Arc::new(Registry::new()),
        Config {
            targets: BTreeMap::from([("w".to_string(), spec)]),
        },
    )
    .with_backend(Arc::new(WasmBackend::new(WasmSettings::default()))))
}

fn budget(trials: u64) -> Budget {
    Budget {
        max_steps: 1_000_000,
        max_trials: trials,
        wall_secs: 60,
    }
}

// ---- determinism ----
#[test]
fn the_same_seed_gives_identical_runs_and_different_seeds_differ() {
    let run = |seed| {
        let mut vm = WasmVm::new(LOST_UPDATE.as_bytes(), seed, vec![], cfg()).unwrap();
        let r = vm.run();
        (r, vm.choices().to_vec(), vm.trace_hash())
    };
    assert_eq!(run(7), run(7));
    let hashes: std::collections::HashSet<_> = (1..30).map(|s| run(s).2).collect();
    assert!(
        hashes.len() > 5,
        "seeds explore different schedules: {}",
        hashes.len()
    );
}

#[test]
fn golden_trace_hash_is_identical_on_every_platform() {
    // Recorded on macOS arm64 and verified on Linux x86-64: WASM execution does not depend on the host.
    let mut vm = WasmVm::new(LOST_UPDATE.as_bytes(), 7, vec![], cfg()).unwrap();
    let r = vm.run();
    assert_eq!(
        vm.trace_hash(),
        "27e9fbab3f294016",
        "result {r:?}, choices {:?}",
        vm.choices()
    );
}

// ---- finding, shrinking, replaying ----
#[test]
fn finds_the_lost_update_shrinks_it_and_replays_it() {
    let (e, _p) = engine_for(LOST_UPDATE, "find", budget(200));
    let out = e.run(&RunRequest::new("w", 1), &mut |_| true).unwrap();
    assert_eq!(out.status, RunStatus::Failed, "{out:?}");
    let f = out.failure.unwrap();
    assert_eq!(f.backend, "wasm");
    assert!(f.message.contains("lost update"), "{}", f.message);
    assert!(
        f.shrunk_len <= f.original_len && f.shrunk_len >= 2,
        "{} -> {}",
        f.original_len,
        f.shrunk_len
    );
    assert!(f.steps.iter().any(|s| s.label.contains("choose(2)")));
    let b = Bundle::decode(&f.bundle).unwrap();
    assert_eq!((b.backend.as_str(), b.target.as_str()), ("wasm", "w"));
    assert!(b.params.contains_key("module_hash"));
    let r = e.replay(&b).unwrap();
    assert!(r.reproduced);
    assert_eq!(r.steps, f.steps, "replay reproduces the identical trace");
}

#[test]
fn the_shrunk_trace_is_minimal_for_the_lost_update() {
    let (e, _p) = engine_for(LOST_UPDATE, "min", budget(300));
    let f = e
        .run(&RunRequest::new("w", 1), &mut |_| true)
        .unwrap()
        .failure
        .unwrap();
    let b = Bundle::decode(&f.bundle).unwrap();
    // Minimal: A reads, B reads, B writes; replay then defaults the remaining decisions to 0 (A writes last),
    // which overwrites B's update. Three explicit decisions are enough and two are not (those hang instead).
    assert_eq!(b.path.len(), 3, "path {:?}", b.path);
}

#[test]
fn the_atomic_version_passes_every_seed() {
    let (e, _p) = engine_for(ATOMIC, "atomic", budget(150));
    let out = e.run(&RunRequest::new("w", 1), &mut |_| true).unwrap();
    assert_eq!(out.status, RunStatus::Passed, "{out:?}");
    assert_eq!(out.trials, 150);
}

#[test]
fn doctor_confirms_the_host_is_deterministic() {
    let (e, _p) = engine_for(LOST_UPDATE, "doctor", budget(1));
    assert!(e.doctor("w", 10, 0).unwrap().ok);
}

// ---- failure modes of the guest ----
#[test]
fn an_infinite_loop_is_reported_as_a_hang_within_the_fuel_budget() {
    let wat = r#"(module (memory (export "memory") 1) (func (export "run") (result i32) (loop $l (br $l)) (i32.const 0)))"#;
    let (e, _p) = engine_for(
        wat,
        "hang",
        Budget {
            max_steps: 100_000,
            max_trials: 3,
            wall_secs: 30,
        },
    );
    let started = std::time::Instant::now();
    let out = e.run(&RunRequest::new("w", 1), &mut |_| true).unwrap();
    assert_eq!(out.status, RunStatus::Failed);
    assert!(
        out.failure
            .unwrap()
            .message
            .to_lowercase()
            .contains("instructions"),
        "mentions the budget"
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}

#[test]
fn traps_and_nonzero_exits_are_violations() {
    let trap =
        r#"(module (memory (export "memory") 1) (func (export "run") (result i32) unreachable))"#;
    let (e, _p) = engine_for(trap, "trap", budget(2));
    let f = e
        .run(&RunRequest::new("w", 1), &mut |_| true)
        .unwrap()
        .failure
        .unwrap();
    assert!(f.message.to_lowercase().contains("trap"), "{}", f.message);
    let exit =
        r#"(module (memory (export "memory") 1) (func (export "run") (result i32) (i32.const 3)))"#;
    let (e, _p) = engine_for(exit, "exit", budget(2));
    assert!(e
        .run(&RunRequest::new("w", 1), &mut |_| true)
        .unwrap()
        .failure
        .unwrap()
        .message
        .contains("exit code 3"));
}

#[test]
fn guests_cannot_grow_memory_past_the_limit() {
    let wat = r#"(module (memory (export "memory") 1)
      (func (export "run") (result i32)
        (if (result i32) (i32.eq (memory.grow (i32.const 4000)) (i32.const -1)) (then (i32.const 0)) (else (i32.const 1)))))"#;
    let (e, _p) = engine_for(wat, "mem", budget(1));
    assert_eq!(
        e.run(&RunRequest::new("w", 1), &mut |_| true)
            .unwrap()
            .status,
        RunStatus::Passed,
        "growth to 250 MiB must be denied"
    );
}

// ---- snapshot / fork ----
#[test]
fn snapshot_restore_and_fork_reproduce_state_exactly() {
    let mut vm = WasmVm::new(COUNTER.as_bytes(), 5, vec![], cfg()).unwrap();
    for _ in 0..3 {
        vm.call_i32("bump").unwrap();
    }
    let snap = vm.snapshot().unwrap();
    let r_first = vm.call_i64("rnd").unwrap();
    vm.call_i32("bump").unwrap();
    vm.call_i32("bump").unwrap();
    assert_eq!(vm.call_i32("get").unwrap(), 5);

    vm.restore(&snap).unwrap();
    assert_eq!(vm.call_i32("get").unwrap(), 3, "linear memory restored");
    assert_eq!(
        vm.call_i32("getg").unwrap(),
        3,
        "exported mutable globals restored"
    );
    assert_eq!(
        vm.call_i64("rnd").unwrap(),
        r_first,
        "host RNG state restored: the future repeats"
    );

    let mut forked = vm.fork(&snap).unwrap();
    assert_eq!(forked.call_i32("get").unwrap(), 3);
    forked.call_i32("bump").unwrap();
    assert_eq!(forked.call_i32("get").unwrap(), 4);
    assert_ne!(
        vm.call_i32("get").unwrap(),
        4,
        "the fork is independent of the original"
    );
}

// ---- inputs are validated ----
#[test]
fn bad_modules_are_clear_errors() {
    let (e, p) = engine_for("(module", "bad", budget(1));
    assert_eq!(
        e.run(&RunRequest::new("w", 1), &mut |_| true)
            .unwrap()
            .status,
        RunStatus::Error
    );
    let missing = engine_at(&p.with_file_name("nope.wasm"), budget(1)).unwrap();
    let out = missing
        .run(&RunRequest::new("w", 1), &mut |_| true)
        .unwrap();
    assert_eq!(out.status, RunStatus::Error);
    assert!(out.error.unwrap().contains("nope.wasm"));
    let unknown_import = r#"(module (import "env" "mystery" (func)) (memory (export "memory") 1) (func (export "run") (result i32) (i32.const 0)))"#;
    let (e, _p) = engine_for(unknown_import, "imp", budget(1));
    let msg = e
        .run(&RunRequest::new("w", 1), &mut |_| true)
        .unwrap()
        .error
        .unwrap();
    assert!(
        msg.contains("mystery") || msg.to_lowercase().contains("import"),
        "{msg}"
    );
    let no_run = r#"(module (memory (export "memory") 1))"#;
    let (e, _p) = engine_for(no_run, "norun", budget(1));
    assert!(e
        .run(&RunRequest::new("w", 1), &mut |_| true)
        .unwrap()
        .error
        .unwrap()
        .contains("run"));
}

#[test]
fn an_oversized_module_is_rejected_before_compiling() {
    let dir = scratch("big");
    let p = dir.join("big.wasm");
    std::fs::write(&p, vec![0u8; 17 * 1024 * 1024]).unwrap();
    let out = engine_at(&p, budget(1))
        .unwrap()
        .run(&RunRequest::new("w", 1), &mut |_| true)
        .unwrap();
    assert_eq!(out.status, RunStatus::Error);
    assert!(out.error.unwrap().contains("too large"));
}

#[test]
fn replay_refuses_a_bundle_recorded_against_a_different_module() {
    let (e, p) = engine_for(LOST_UPDATE, "swap", budget(200));
    let f = e
        .run(&RunRequest::new("w", 1), &mut |_| true)
        .unwrap()
        .failure
        .unwrap();
    std::fs::write(&p, ATOMIC).unwrap(); // the program changed since the bundle was recorded
    let err = e.replay(&Bundle::decode(&f.bundle).unwrap()).unwrap_err();
    assert!(
        matches!(err, EngineError::InvalidBundle(m) if m.contains("module")),
        "must not silently replay against another program"
    );
}

#[test]
fn exploration_can_be_cancelled() {
    let (e, _p) = engine_for(ATOMIC, "cancel", budget(10_000));
    let mut n = 0;
    let out = e
        .run(&RunRequest::new("w", 1), &mut |_| {
            n += 1;
            n < 4
        })
        .unwrap();
    assert_eq!(out.error.as_deref(), Some("cancelled"));
}

#[test]
fn the_vm_reports_run_results_directly() {
    let mut vm = WasmVm::new(LOST_UPDATE.as_bytes(), 1, vec![0, 1, 0, 1], cfg()).unwrap();
    // forced choices A,B,A,B = both read then both write: the classic lost update
    assert!(matches!(vm.run(), RunResult::Violation(m) if m.contains("lost update")));
}

// ---- review findings ----
const RAND_BUG: &str = r#"
(module
  (import "hairspring" "choose" (func $choose (param i32) (result i32)))
  (import "hairspring" "rand_u64" (func $rand (result i64)))
  (import "hairspring" "fail" (func $fail (param i32 i32)))
  (memory (export "memory") 1)
  (data (i32.const 0) "rand bug")
  (func (export "run") (result i32)
    (drop (call $choose (i32.const 2)))
    (if (i64.eqz (i64.rem_u (call $rand) (i64.const 3))) (then (call $fail (i32.const 0) (i32.const 8))))
    (i32.const 0)))
"#;

#[test]
fn failures_that_depend_on_seeded_randomness_shrink_and_replay() {
    let (e, _p) = engine_for(RAND_BUG, "rand", budget(200));
    let f = e
        .run(&RunRequest::new("w", 1), &mut |_| true)
        .unwrap()
        .failure
        .expect("a seed with rand % 3 == 0 exists");
    assert!(
        f.message.contains("rand bug"),
        "the report names the real failure, not `exit code 0`: {}",
        f.message
    );
    let b = Bundle::decode(&f.bundle).unwrap();
    assert_eq!(
        b.path.len(),
        0,
        "the irrelevant decision is shrunk away (the failure comes from the seed's random stream)"
    );
    let r = e.replay(&b).unwrap();
    assert!(
        r.reproduced,
        "replay uses the recorded seed, so the random stream is identical: {:?}",
        r.steps
    );
}

#[test]
fn replay_only_counts_the_same_failure_as_reproduced() {
    let (e, _p) = engine_for(LOST_UPDATE, "key", budget(200));
    let f = e
        .run(&RunRequest::new("w", 1), &mut |_| true)
        .unwrap()
        .failure
        .unwrap();
    let b = Bundle::decode(&f.bundle).unwrap();
    assert!(b.params.contains_key("failure_key"));
    let other = b.clone().with_param("failure_key", "exit:9");
    let r = e.replay(&other).unwrap();
    assert!(
        !r.reproduced,
        "a different failure than the one recorded is not a reproduction"
    );
    assert!(
        r.steps
            .iter()
            .any(|s| s.label.contains("different failure")),
        "{:?}",
        r.steps
    );
}

#[test]
fn forks_and_restores_are_faithful_including_forced_choices_and_fuel() {
    let forced = VmConfig {
        forced_only: true,
        ..cfg()
    };
    let mut vm = WasmVm::new(LOST_UPDATE.as_bytes(), 0, vec![0, 1, 1], forced).unwrap();
    let snap = vm.snapshot().unwrap();
    let fuel_at_snapshot = vm.fuel_remaining();
    let first = vm.run();
    assert!(
        vm.fuel_remaining() < fuel_at_snapshot,
        "running consumed fuel"
    );
    let mut forked = vm.fork(&snap).unwrap();
    assert_eq!(
        forked.fuel_remaining(),
        fuel_at_snapshot,
        "a fork starts with the fuel it had at the snapshot"
    );
    assert_eq!(
        forked.run(),
        first,
        "a fork keeps the forced decision list: the same future"
    );
    assert_eq!(
        forked.choices(),
        vec![0, 1, 1, 0, 0, 0]
            .into_iter()
            .take(forked.choices().len())
            .collect::<Vec<u64>>()
    );
    vm.restore(&snap).unwrap();
    assert_eq!(
        vm.fuel_remaining(),
        fuel_at_snapshot,
        "restore resets fuel too"
    );
}

#[test]
fn runaway_decision_counts_are_bounded() {
    let wat = r#"(module (import "hairspring" "choose" (func $c (param i32) (result i32))) (memory (export "memory") 1)
      (func (export "run") (result i32) (loop $l (drop (call $c (i32.const 2))) (br $l)) (i32.const 0)))"#;
    let dir = scratch("choices");
    let p = dir.join("m.wat");
    std::fs::write(&p, wat).unwrap();
    let e = engine_at(
        &p,
        Budget {
            max_steps: 40_000_000,
            max_trials: 1,
            wall_secs: 60,
        },
    )
    .unwrap();
    let out = e.run(&RunRequest::new("w", 1), &mut |_| true).unwrap();
    assert_eq!(out.status, RunStatus::Failed);
    assert!(
        out.failure.unwrap().message.contains("decisions"),
        "memory for the decision log is bounded"
    );
}

#[test]
fn a_guest_cannot_exhaust_host_memory_by_growing_a_table() {
    // One instruction used to allocate ~17 GB; tables are now capped and the grow simply fails. The delta is above
    // the cap and below the fuel budget, so the guest sees the refusal (-1) and finishes.
    let wat = r#"(module (memory (export "memory") 1) (table 1 funcref)
      (func (export "run") (result i32)
        (if (result i32) (i32.eq (table.grow (ref.null func) (i32.const 50000)) (i32.const -1)) (then (i32.const 0)) (else (i32.const 1)))))"#;
    let (e, _p) = engine_for(wat, "table", budget(1));
    let started = std::time::Instant::now();
    assert_eq!(
        e.run(&RunRequest::new("w", 1), &mut |_| true)
            .unwrap()
            .status,
        RunStatus::Passed,
        "growth must be denied, not performed"
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

#[test]
fn a_huge_table_grow_is_stopped_by_fuel_before_any_memory_is_used() {
    // wasmtime 48 charges fuel for the whole requested size before it tries the grow (49 charged only a grow that
    // succeeded), so a request of 2^31 elements runs out of fuel instead of returning -1. Either way nothing is
    // allocated and the run ends at once.
    let wat = r#"(module (memory (export "memory") 1) (table 1 funcref)
      (func (export "run") (result i32)
        (if (result i32) (i32.eq (table.grow (ref.null func) (i32.const 0x7fffffff)) (i32.const -1)) (then (i32.const 0)) (else (i32.const 1)))))"#;
    let (e, _p) = engine_for(wat, "table-huge", budget(1));
    let started = std::time::Instant::now();
    assert_eq!(
        e.run(&RunRequest::new("w", 1), &mut |_| true)
            .unwrap()
            .status,
        RunStatus::Failed,
        "the request must stop on fuel"
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

#[test]
fn the_wall_clock_watchdog_stops_a_guest_that_fuel_would_never_stop() {
    // With effectively unlimited fuel only the real-time watchdog can end this loop.
    let wat = r#"(module (memory (export "memory") 1) (func (export "run") (result i32) (loop $l (br $l)) (i32.const 0)))"#;
    let mut vm = WasmVm::new(
        wat.as_bytes(),
        1,
        vec![],
        VmConfig {
            fuel: 1 << 50,
            ..VmConfig::default()
        },
    )
    .unwrap();
    let started = std::time::Instant::now();
    let result = vm.run_with_wall(std::time::Duration::from_millis(300));
    assert_eq!(result, RunResult::TimedOut);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
    // and a guest that finishes in time is untouched by the watchdog
    let mut ok = WasmVm::new(ATOMIC.as_bytes(), 3, vec![], cfg()).unwrap();
    assert!(matches!(
        ok.run_with_wall(std::time::Duration::from_secs(5)),
        RunResult::Exit(0)
    ));
}

#[test]
fn replay_clamps_the_fuel_a_bundle_asks_for() {
    let wat = r#"(module (memory (export "memory") 1) (func (export "run") (result i32) (loop $l (br $l)) (i32.const 0)))"#;
    let (e, p) = engine_for(
        wat,
        "fuelclamp",
        Budget {
            max_steps: 100_000,
            max_trials: 1,
            wall_secs: 30,
        },
    );
    let hash = {
        let bytes = std::fs::read(&p).unwrap();
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in bytes {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
        format!("{h:016x}")
    };
    let b = Bundle::new(1, "x", vec![])
        .with_target("w")
        .with_backend("wasm")
        .with_param("module_hash", hash)
        .with_param("fuel", u64::MAX.to_string());
    let started = std::time::Instant::now();
    let r = e.replay(&b).unwrap();
    assert!(
        r.reproduced,
        "an endless loop still fails, just not forever"
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(60),
        "a hostile fuel value must not pin a CPU: {:?}",
        started.elapsed()
    );
}

// ---- sweep mode ----
fn sweep(wat: &str, name: &str, trials: u64) -> hairspring_engine::report::RunOutcome {
    let (e, _p) = engine_for(wat, name, budget(trials));
    let req = RunRequest::new("w", 1).with_mode(RunMode::Sweep);
    hairspring_engine::judged::checked(|sink| e.run(&req.with_judged_sink(sink), &mut |_| true))
}

/// Whether the lost-update module fails at `seed`, worked out on the VM without the engine.
fn lost_update_fails_at(seed: u64) -> bool {
    let mut vm = WasmVm::new(LOST_UPDATE.as_bytes(), seed, vec![], cfg()).unwrap();
    !matches!(vm.run(), RunResult::Exit(0))
}

#[test]
fn a_sweep_runs_every_seed_and_stores_a_row_for_each_one() {
    let out = sweep(LOST_UPDATE, "sweep-rows", 30);
    assert_eq!(out.trials, 30, "{out:?}");
    assert_eq!(out.trial_log.len(), 30);
    let expected: Vec<bool> = (1..=30).map(lost_update_fails_at).collect();
    assert!(
        expected.contains(&true) && expected.contains(&false),
        "the fixture must both fail and pass over these seeds"
    );
    for (i, row) in out.trial_log.iter().enumerate() {
        assert_eq!((row.seq, row.seed), (i as u64, 1 + i as u64));
        let want = if expected[i] {
            ReportedVerdict::Violation
        } else {
            ReportedVerdict::Pass
        };
        assert_eq!(row.verdict, want, "seed {}", row.seed);
    }
    let summary = out.sweep.unwrap();
    let failing = expected.iter().filter(|f| **f).count() as u64;
    assert_eq!(
        (summary.violations, summary.passes),
        (failing, 30 - failing)
    );
}

#[test]
fn a_sweep_reports_the_lowest_failing_seed_and_its_bundle_replays() {
    let (e, _p) = engine_for(LOST_UPDATE, "sweep-lowest", budget(30));
    let out = e
        .run(
            &RunRequest::new("w", 1).with_mode(RunMode::Sweep),
            &mut |_| true,
        )
        .unwrap();
    assert_eq!(out.status, RunStatus::Failed);
    assert!(!out.stopped_at_first_failure);
    let lowest = (1..=30).find(|s| lost_update_fails_at(*s)).unwrap();
    let f = out.failure.unwrap();
    let b = Bundle::decode(&f.bundle).unwrap();
    assert_eq!(b.seed, lowest);
    assert!(e.replay(&b).unwrap().reproduced);
}

#[test]
fn a_sweep_of_a_correct_module_passes_all_its_trials() {
    let out = sweep(ATOMIC, "sweep-atomic", 40);
    assert_eq!(out.status, RunStatus::Passed, "{out:?}");
    let summary = out.sweep.unwrap();
    assert_eq!(
        (summary.trials, summary.passes, summary.violations),
        (40, 40, 0)
    );
}

#[test]
fn a_sweep_can_be_cancelled_between_trials() {
    let (e, _p) = engine_for(ATOMIC, "sweep-cancel", budget(50));
    let mut calls = 0;
    let out = e
        .run(
            &RunRequest::new("w", 1).with_mode(RunMode::Sweep),
            &mut |_| {
                calls += 1;
                calls < 4
            },
        )
        .unwrap();
    assert_eq!(out.error.as_deref(), Some("cancelled"));
    assert_eq!((out.trials, out.trial_log.len()), (4, 4));
}

#[test]
fn search_mode_is_unchanged_and_stores_no_trial_rows() {
    let (e, _p) = engine_for(LOST_UPDATE, "sweep-search", budget(30));
    let out = e.run(&RunRequest::new("w", 1), &mut |_| true).unwrap();
    assert!(out.stopped_at_first_failure);
    assert!(out.sweep.is_none() && out.trial_log.is_empty());
}

// ---- a trial the run's wall clock cut short did not run its seed ----
#[test]
fn a_trial_cut_by_the_run_wall_clock_is_recorded_as_cut_and_one_that_ran_out_of_its_own_fuel_is_not(
) {
    use hairspring_engine::backend::Backend;
    let wat = r#"(module (memory (export "memory") 1) (func (export "run") (result i32) (loop $l (br $l)) (i32.const 0)))"#;
    let dir = scratch("sweep-cut");
    let path = dir.join("m.wat");
    std::fs::write(&path, wat).unwrap();
    let spec = TargetSpec {
        name: "w".into(),
        description: String::new(),
        kind: TargetKind::Wasm {
            module: path.display().to_string(),
            parallelism: 1,
        },
        budget: budget(3),
    };
    let backend = WasmBackend::new(WasmSettings::default());
    let req = RunRequest::new("w", 1).with_mode(RunMode::Sweep);
    // Plenty of fuel and one second of wall clock: only the run's clock can end the first trial.
    let cut = backend
        .run(
            &spec,
            &req,
            Budget {
                max_steps: 1 << 50,
                max_trials: 3,
                wall_secs: 1,
            },
            &mut |_| true,
        )
        .unwrap();
    assert_eq!(cut.trial_log.len(), 1);
    assert_eq!(cut.trial_log[0].verdict, ReportedVerdict::Cut, "{cut:?}");
    // A small fuel allowance is the trial's own limit: it ran, whatever it was judged to be.
    let own = backend
        .run(
            &spec,
            &req,
            Budget {
                max_steps: 20_000,
                max_trials: 2,
                wall_secs: 30,
            },
            &mut |_| true,
        )
        .unwrap();
    assert!(
        own.trial_log
            .iter()
            .all(|t| t.verdict != ReportedVerdict::Cut),
        "{own:?}"
    );
}

// ---- what a trial prints is kept ----
/// Logs what it chose, then `n` lines of `len` bytes, and fails when it chose 1.
fn chatty(n: u32, len: u32) -> String {
    format!(
        r#"(module
  (import "hairspring" "choose" (func $choose (param i32) (result i32)))
  (import "hairspring" "log" (func $log (param i32 i32)))
  (memory (export "memory") 1)
  (data (i32.const 0) "chose 0chose 1the last line")
  (func (export "run") (result i32) (local $c i32) (local $i i32)
    (local.set $c (call $choose (i32.const 2)))
    (call $log (i32.mul (local.get $c) (i32.const 7)) (i32.const 7))
    (memory.fill (i32.const 1000) (i32.const 120) (i32.const {len}))
    (block $done (loop $l
      (br_if $done (i32.eq (local.get $i) (i32.const {n})))
      (call $log (i32.const 1000) (i32.const {len}))
      (local.set $i (i32.add (local.get $i) (i32.const 1)))
      (br $l)))
    (call $log (i32.const 14) (i32.const 13))
    (local.get $c)))"#
    )
}

/// The record that a trial kept, as it is stored.
fn kept(row: &hairspring_engine::trial_log::TrialReport) -> &str {
    row.output.as_deref().expect("output was kept")
}

#[test]
fn a_sweep_keeps_the_log_lines_of_failing_trials_and_of_the_first_passing_ones() {
    let out = sweep(&chatty(0, 1), "kept", 150);
    for row in &out.trial_log {
        let failed = row.verdict == ReportedVerdict::Violation;
        if !failed && row.seq >= 32 && row.seed != 100 {
            assert_eq!(row.output, None, "seed {}", row.seed);
            continue;
        }
        let want = format!(
            r#"{{"stderr":"","stdout":"chose {}\nthe last line\n"}}"#,
            u8::from(failed)
        );
        assert_eq!(kept(row), want, "seed {}", row.seed);
        assert!(!row.kept_dropped);
    }
    let same = sweep(&chatty(0, 1), "kept-again", 150);
    let outputs = |o: &hairspring_engine::report::RunOutcome| -> Vec<_> {
        o.trial_log.iter().map(|r| r.output.clone()).collect()
    };
    assert_eq!(outputs(&out), outputs(&same));
}

#[test]
fn a_loud_module_keeps_its_first_and_last_lines_and_says_how_much_is_missing() {
    let out = sweep(&chatty(2000, 999), "kept-loud", 1);
    let record = kept(&out.trial_log[0]);
    assert!(record.contains(r#""stdout":"chose "#), "{record}");
    let printed = 8 + 2000 * 1000 + 14;
    let end = format!(
        r#"x\nthe last line\n","stdout_omitted_bytes":{}}}"#,
        printed - 64 * 1024
    );
    assert!(record.ends_with(&end), "no more is said");
}

#[test]
fn a_log_line_that_is_too_long_is_cut_and_the_record_says_that_output_was_lost() {
    let out = sweep(&chatty(1, 5000), "kept-long-line", 1);
    let record = kept(&out.trial_log[0]);
    assert!(record.contains(r#""incomplete":true"#), "{record}");
    let long = |n: usize| record.contains(&"x".repeat(n));
    assert!(long(1024) && !long(1025));
}

#[test]
fn a_run_keeps_no_more_output_than_its_allowance_and_marks_the_trials_that_lost_theirs() {
    // Every trial fails and prints the most that one keeps.
    let always = chatty(200, 1000).replace("(local.get $c)))", "(i32.const 3)))");
    let out = sweep(&always, "kept-allowance", 1100);
    let held: usize = out
        .trial_log
        .iter()
        .filter_map(|r| r.output.as_ref())
        .map(String::len)
        .sum();
    assert!(
        held <= 64 * 1024 * 1024 && held > 60 * 1024 * 1024,
        "{held}"
    );
    let last = out.trial_log.last().unwrap();
    assert!(last.output.is_none() && last.kept_dropped);
}

// ---- several trials at once ----
/// An outcome but for its clock, and what the run said on its way, with `parallelism` trials at once.
fn with_width(
    wat: &str,
    parallelism: u32,
    trials: u64,
    mode: RunMode,
) -> (hairspring_engine::report::RunOutcome, Vec<String>) {
    let path = scratch("width").join("m.wat");
    std::fs::write(&path, wat).unwrap();
    let text = format!(
        "[target.w]\nkind = \"wasm\"\nmodule = '{}'\nparallelism = {parallelism}\n",
        path.display()
    );
    let engine = Engine::new(Arc::new(Registry::new()), Config::parse(&text).unwrap())
        .with_backend(Arc::new(WasmBackend::new(WasmSettings::default())));
    let req = RunRequest::new("w", 1)
        .with_budget(budget(trials))
        .with_mode(mode);
    let mut said = Vec::new();
    let mut note = |p: hairspring_engine::backend::Progress| {
        said.push(p.message);
        true
    };
    let mut out = match mode {
        RunMode::Sweep => hairspring_engine::judged::checked(|sink| {
            engine.run(&req.with_judged_sink(sink), &mut note)
        }),
        // Only a sweep hands over what it has judged.
        RunMode::Search => engine.run(&req, &mut note).unwrap(),
    };
    out.elapsed_ms = 0;
    for row in &mut out.trial_log {
        row.elapsed_ms = 0;
    }
    (out, said)
}

#[test]
fn several_trials_at_once_give_what_one_at_a_time_gives_in_the_same_order() {
    let chatty = chatty(3, 50);
    for (name, wat) in [
        ("lost update", LOST_UPDATE),
        ("atomic", ATOMIC),
        ("chatty", &chatty),
    ] {
        for mode in [RunMode::Sweep, RunMode::Search] {
            let one = with_width(wat, 1, 150, mode);
            for width in [4, 16] {
                assert_eq!(
                    with_width(wat, width, 150, mode),
                    one,
                    "{name} {mode:?} {width}"
                );
            }
        }
    }
}

#[test]
fn a_run_of_several_at_once_can_be_cancelled_and_ends_at_its_wall_clock() {
    use hairspring_engine::backend::Backend;
    let wat = r#"(module (memory (export "memory") 1) (func (export "run") (result i32) (loop $l (br $l)) (i32.const 0)))"#;
    let path = scratch("width-cut").join("m.wat");
    std::fs::write(&path, wat).unwrap();
    let text = format!(
        "[target.w]\nkind = \"wasm\"\nmodule = '{}'\nparallelism = 4\n",
        path.display()
    );
    let config = Config::parse(&text).unwrap();
    let spec = config.targets["w"].clone();
    let backend = WasmBackend::new(WasmSettings::default());
    let run = |max_steps, wall_secs| {
        let budget = Budget {
            max_steps,
            max_trials: 50,
            wall_secs,
        };
        let req = RunRequest::new("w", 1).with_mode(RunMode::Sweep);
        // The backend itself: the engine would lower such a step budget.
        backend
            .run(&spec, &req, budget, &mut |p| p.trials < 4)
            .unwrap()
    };
    // Only the run's clock can end these, and the first one it cuts ends the run.
    let cut = run(1 << 50, 1);
    assert_eq!(cut.trial_log.len(), 1);
    assert_eq!(cut.trial_log[0].verdict, ReportedVerdict::Cut);
    let cancelled = run(20_000, 60);
    assert_eq!(cancelled.error.as_deref(), Some("cancelled"));
    assert_eq!(cancelled.trial_log.len(), 4);
}

#[test]
fn the_wall_clock_of_one_trial_does_not_stop_another_of_the_same_module() {
    let wat = r#"(module (memory (export "memory") 1) (func (export "run") (result i32) (loop $l (br $l)) (i32.const 0)))"#;
    let module = CompiledModule::compile(wat.as_bytes()).unwrap();
    let endless = VmConfig {
        fuel: 1 << 50,
        ..cfg()
    };
    let took = |millis: u64| {
        let mut vm = module.instantiate(1, vec![], endless.clone()).unwrap();
        let started = std::time::Instant::now();
        let end = vm.run_with_wall(std::time::Duration::from_millis(millis));
        assert_eq!(end, RunResult::TimedOut);
        started.elapsed().as_millis() as u64
    };
    std::thread::scope(|s| {
        let long = s.spawn(|| took(900));
        assert!(took(100) >= 100);
        assert!(long.join().unwrap() >= 900);
    });
}
