//! With several seeds at once each seed keeps its own output, and a finding's bundle holds the end of the trial that counts.
mod common;
use common::{quick, tiny_bounds, trial_secs, user_spec, Rig};
use hairspring_core::bundle::Bundle;
use hairspring_dhyve::DhyveBackend;
use hairspring_engine::backend::{Backend, FindingSink, RunRequest};
use hairspring_engine::config::Budget;
use hairspring_engine::mode::RunMode;
use hairspring_engine::report::RunOutcome;
use hairspring_engine::trial_log::ReportedVerdict::{Inconclusive, Infra, Pass, Violation};
use serde_json::Value;
use std::sync::{Arc, Mutex};

fn rig(name: &str) -> Rig {
    let rig = Rig::new(name);
    rig.modes(&["user", "user guest_ms=700"]);
    rig.events(&["O seed {seed} says hello", "E warning of {seed}"]);
    for (name, value) in [
        ("hw.pagesize", "4096"),
        ("vm.stats.vm.v_free_count", "16777216"),
        ("vm.stats.vm.v_inactive_count", "0"),
    ] {
        std::fs::write(rig.fake.join(format!("sysctl-{name}")), value).unwrap();
    }
    rig
}

fn words(rig: &Rig, seed: &str, text: &str) {
    std::fs::write(rig.fake.join(format!("words.{seed}")), text).unwrap();
}

fn go(
    rig: &mut Rig,
    at_once: u32,
    trials: u64,
    mode: RunMode,
    wall_secs: u64,
) -> (RunOutcome, Vec<String>) {
    rig.reset();
    rig.host.seeds_at_once = at_once;
    let handed: Arc<Mutex<Vec<String>>> = Arc::default();
    let into = handed.clone();
    let request = RunRequest::new("demo", 100)
        .with_mode(mode)
        .with_finding_sink(FindingSink::new(move |f| {
            into.lock().unwrap().push(f.bundle.clone());
            Ok(())
        }));
    let budget = Budget {
        max_trials: trials,
        wall_secs,
        ..Budget::default()
    };
    let mut out = DhyveBackend::with_settings(rig.host.clone(), quick(), tiny_bounds())
        .run(
            &user_spec(rig, trial_secs(rig)),
            &request,
            budget,
            &mut |_| true,
        )
        .unwrap();
    out.elapsed_ms = 0;
    out.trial_log.iter_mut().for_each(|r| r.elapsed_ms = 0);
    let handed = handed.lock().unwrap().clone();
    (out, handed)
}

fn bundles(out: &RunOutcome) -> Vec<Bundle> {
    out.failure
        .iter()
        .chain(&out.more_failures)
        .map(|f| Bundle::decode(&f.bundle).unwrap())
        .collect()
}

fn get<'a>(b: &'a Bundle, k: &str) -> Option<&'a str> {
    b.params.get(k).map(String::as_str)
}

fn own_output(out: &RunOutcome) {
    for row in &out.trial_log {
        let v: Value = serde_json::from_str(row.output.as_ref().expect("kept")).unwrap();
        let stdout = v["stdout"].as_str().unwrap();
        assert_eq!(stdout.matches("says hello").count(), 1, "{stdout}");
        assert!(
            stdout.starts_with(&format!("seed {} says hello\n", row.seed)),
            "{} {stdout}",
            row.seed
        );
        assert!(v["stderr"]
            .as_str()
            .unwrap()
            .starts_with(&format!("warning of {}\n", row.seed)));
    }
}

#[test]
fn a_sweep_stores_the_same_whole_rows_and_bundles_as_one_at_a_time() {
    let mut rig = rig("go-same");
    words(
        &rig,
        "101",
        "exit=3 final_regs=101 final_mem=1010 branches=1010",
    );
    words(
        &rig,
        "102",
        "signal=11 final_regs=102 final_mem=1020 branches=1020",
    );
    words(
        &rig,
        "104",
        "exit=1 final_regs=104 final_mem=1040 branches=1040",
    );
    words(&rig, "105", "no_exit");
    let (alone, handed) = go(&mut rig, 1, 7, RunMode::Sweep, 600);
    for n in [2, 3] {
        let (out, given) = go(&mut rig, n, 7, RunMode::Sweep, 600);
        own_output(&out);
        assert_eq!(out.trial_log, alone.trial_log, "{n}");
        assert_eq!(given, handed, "{n}");
        let found = bundles(&out);
        assert_eq!(
            found.iter().map(|b| b.seed).collect::<Vec<_>>(),
            [101, 102, 104]
        );
        for (b, (exit, signal)) in
            found
                .iter()
                .zip([(Some("3"), None), (None, Some("11")), (Some("1"), None)])
        {
            assert_eq!(
                (get(b, "exit_code"), get(b, "signal")),
                (exit, signal),
                "seed {}",
                b.seed
            );
            assert_eq!(get(b, "final_regs"), Some(&*format!("0x{}", b.seed)));
            assert_eq!(get(b, "final_mem"), Some(&*format!("0x{}0", b.seed)));
        }
        let outputs: std::collections::BTreeSet<_> = found
            .iter()
            .map(|b| get(b, "output_sha256").unwrap())
            .collect();
        assert_eq!(outputs.len(), 3, "each has the hash of its own output");
    }
}

#[test]
fn a_finding_run_again_alone_has_the_end_and_output_of_the_second_run() {
    let mut rig = rig("go-again");
    words(&rig, "101.core2", "events_hang final_mem=bad");
    words(&rig, "101.core1", "exit=3 final_mem=900d");
    words(&rig, "102", "exit=1 final_mem=102");
    let (out, _) = go(&mut rig, 3, 3, RunMode::Sweep, 600);
    assert_eq!(
        out.trial_log.iter().map(|r| r.verdict).collect::<Vec<_>>(),
        [Pass, Violation, Violation]
    );
    own_output(&out);
    let found = bundles(&out);
    assert_eq!(
        (get(&found[0], "exit_code"), get(&found[0], "final_mem")),
        (Some("3"), Some("0x900d"))
    );
    assert_eq!(
        (get(&found[1], "exit_code"), get(&found[1], "final_mem")),
        (Some("1"), Some("0x102"))
    );
}

#[test]
fn a_later_seed_that_fails_or_errs_or_is_dropped_changes_nothing_of_the_finding() {
    for later in [
        "exit=1 final_mem=bad",
        "no_exit",
        "events_hang",
        "no_connect",
    ] {
        let mut rig = rig("go-later");
        words(&rig, "101", "exit=3 final_mem=900d");
        words(&rig, "102", later);
        let (alone, _) = go(&mut rig, 1, 3, RunMode::Search, 600);
        let (search, _) = go(&mut rig, 3, 3, RunMode::Search, 600);
        assert_eq!(search.trial_log, alone.trial_log, "{later}");
        assert_eq!(search.trial_log.len(), 2, "{later}");
        assert_eq!(bundles(&search), bundles(&alone), "{later}");
        own_output(&search);
        // In a sweep whose time is used up the later one is not run again, and the finding stays as it was.
        let (sweep, handed) = go(&mut rig, 3, 3, RunMode::Sweep, 1);
        let first = &bundles(&sweep)[0];
        assert_eq!(
            (first.seed, get(first, "exit_code"), get(first, "final_mem")),
            (101, Some("3"), Some("0x900d")),
            "{later}"
        );
        assert_eq!(first, &Bundle::decode(&handed[0]).unwrap());
        assert_eq!(sweep.trial_log.len(), 3, "{later}");
        assert!(matches!(
            sweep.trial_log[2].verdict,
            Violation | Infra | Inconclusive
        ));
    }
}
