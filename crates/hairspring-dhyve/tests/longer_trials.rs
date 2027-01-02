//! Trials of more than 100 seconds, which the operator of the machine has to allow (`HAIRSPRING_DHYVE_MAX_TRIAL_SECS`), and a stop
//! that is heard while a trial runs. Through the backend against the fake VM programs.
mod common;
use common::{quick, tiny_bounds, user_spec, Rig, AMPLE_SECS};
use hairspring_core::bundle::Bundle;
use hairspring_dhyve::host::{Timings, ENV_MAX_TRIAL_SECS};
use hairspring_dhyve::logs::Bounds;
use hairspring_dhyve::DhyveBackend;
use hairspring_engine::ask::{Ask, What};
use hairspring_engine::backend::{Backend, Progress, ReplayOptions, RunRequest};
use hairspring_engine::branch::{BranchRequest, BranchStep, PointAt};
use hairspring_engine::config::{Budget, CheckpointAt, TargetKind, TargetSpec};
use hairspring_engine::confirm::{CheckKind, CheckStatus, ConfirmRequest};
use hairspring_engine::mode::RunMode;
use hairspring_engine::report::{RunOutcome, RunStatus};
use hairspring_engine::trial_log::ReportedVerdict::{Inconclusive, Pass, Violation};
use std::time::{Duration, Instant};

/// The limit of a trial whose guest never ends, in a test that stops it. Reaching it is a failure of the test.
const LONG: u64 = 90;
/// What a stopped trial must stay well under, on a loaded machine too.
const SOON: Duration = Duration::from_secs(45);
const SO_FAR: &str = " s so far";

/// A rig on a host that is wholly known, so that a finding can be replayed.
fn rig(name: &str, words: &[&str]) -> Rig {
    let rig = Rig::new(name);
    std::fs::write(rig.root.join("vmm.ko"), b"module").unwrap();
    rig.ctl(&[&format!("kld_path={}", rig.root.join("vmm.ko").display())]);
    for (name, value) in [
        ("hw.model", "A CPU"),
        ("kern.osrelease", "15.2"),
        ("kern.boottime", "{ sec = 1 }"),
    ] {
        sysctl(&rig, name, value);
    }
    rig.modes(words);
    rig
}

fn sysctl(rig: &Rig, name: &str, value: &str) {
    std::fs::write(rig.fake.join(format!("sysctl-{name}")), value).unwrap();
}

/// Asked often enough for a test to stop a trial in its middle.
fn listening() -> Timings {
    Timings {
        listen_every: Duration::from_millis(200),
        ..quick()
    }
}

fn backend(rig: &Rig) -> DhyveBackend {
    DhyveBackend::with_settings(rig.host.clone(), listening(), tiny_bounds())
}

fn run_as(
    rig: &Rig,
    spec: &TargetSpec,
    request: RunRequest,
    trials: u64,
    progress: &mut dyn FnMut(Progress) -> bool,
) -> RunOutcome {
    let budget = Budget {
        max_trials: trials,
        wall_secs: 600,
        ..Budget::default()
    };
    backend(rig).run(spec, &request, budget, progress).unwrap()
}

fn sweep(rig: &Rig, spec: &TargetSpec, trials: u64) -> RunOutcome {
    let request = RunRequest::new("demo", 100).with_mode(RunMode::Sweep);
    run_as(rig, spec, request, trials, &mut |_| true)
}

fn found(rig: &Rig, spec: &TargetSpec) -> Bundle {
    let out = sweep(rig, spec, 1);
    assert_eq!(out.status, RunStatus::Failed, "{:?}", out.error);
    rig.forget_calls();
    Bundle::decode(&out.failure.unwrap().bundle).unwrap()
}

fn nothing_left(rig: &Rig) {
    assert!(rig.vm_nodes().is_empty(), "{:?}", rig.vm_nodes());
    for ext in ["kern", "meta", "sock"] {
        assert!(rig.left(ext).is_empty(), "{:?}", rig.left(ext));
    }
}

fn names_both_limits(text: &str, asked: &str, allowed: &str) {
    for part in [asked, allowed, "600", ENV_MAX_TRIAL_SECS] {
        assert!(text.contains(part), "no {part} in: {text}");
    }
}

#[test]
fn a_target_that_asks_for_more_than_the_machine_allows_is_refused_before_any_vm() {
    let mut rig = rig("lt-refuse", &["user exit=3"]);
    for (allowed, asked) in [(100, 101), (300, 301)] {
        rig.host.max_trial_secs = allowed;
        let out = sweep(&rig, &user_spec(&rig, asked), 1);
        assert_eq!(out.status, RunStatus::Error);
        names_both_limits(
            &out.error.unwrap(),
            &asked.to_string(),
            &allowed.to_string(),
        );
        assert!(rig.starts().is_empty(), "no VM may start");
    }
}

#[test]
fn where_it_is_allowed_a_trial_gets_its_longer_limit_and_a_target_that_names_none_does_not() {
    let mut rig = rig("lt-allow", &["user exit=3"]);
    rig.host.max_trial_secs = 300;
    let bundle = found(&rig, &user_spec(&rig, 300));
    assert_eq!(bundle.params["trial_timeout_secs"], "300");
    let mut spec = user_spec(&rig, 1);
    if let TargetKind::Process {
        trial_timeout_secs, ..
    } = &mut spec.kind
    {
        *trial_timeout_secs = None;
    }
    let bundle = found(&rig, &spec);
    assert_eq!(bundle.params["trial_timeout_secs"], "100");
}

#[test]
fn the_free_space_a_trial_needs_grows_with_its_limit() {
    let mut rig = rig("lt-room", &["user"]);
    rig.host.max_trial_secs = 600;
    const MIB: u64 = 1024;
    let bounds = Bounds {
        run_log_bytes: 256 * 1024 * 1024,
        ..tiny_bounds()
    };
    // The prepare needs the guest's memory twice and one log. A trial needs its log: one of 256 MiB for 100 s, four for 600 s.
    for (secs, free, fits) in [
        (100, 1000 * MIB, true),
        (600, 1000 * MIB, false),
        (600, 1100 * MIB, true),
    ] {
        std::fs::write(rig.fake.join("free-kib"), free.to_string()).unwrap();
        rig.forget_calls();
        let b = DhyveBackend::with_settings(rig.host.clone(), listening(), bounds);
        let request = RunRequest::new("demo", 100).with_mode(RunMode::Sweep);
        let budget = Budget {
            max_trials: 1,
            ..Budget::default()
        };
        let spec = user_spec(&rig, secs);
        let out = b.run(&spec, &request, budget, &mut |_| true).unwrap();
        if fits {
            assert_eq!(out.status, RunStatus::Passed, "{secs}: {:?}", out.error);
        } else {
            let error = out.error.unwrap();
            assert!(error.contains(&format!("{free} KiB free")), "{error}");
            assert_eq!(rig.starts().len(), 1, "the prepare's");
        }
        nothing_left(&rig);
    }
}

#[test]
fn a_finding_made_with_a_longer_limit_than_the_machine_allows_is_refused_and_never_cut_short() {
    let mut rig = rig("lt-recorded", &["user exit=3"]);
    rig.host.max_trial_secs = 300;
    let bundle = found(&rig, &user_spec(&rig, 300));
    // The target asks for less now, so that only the bundle is in the way.
    let spec = user_spec(&rig, AMPLE_SECS);
    rig.host.max_trial_secs = 100;
    let options = ReplayOptions::default();
    let refused = backend(&rig).replay_with(&spec, &bundle, options);
    names_both_limits(&refused.unwrap_err().to_string(), "300", "100");
    let request = ConfirmRequest::default();
    let refused = backend(&rig).confirm(&spec, None, &bundle, &request, &mut |_| true);
    names_both_limits(&refused.unwrap_err().to_string(), "300", "100");
    assert!(rig.starts().is_empty(), "no VM may start");
    rig.host.max_trial_secs = 300;
    let options = ReplayOptions::default();
    let out = backend(&rig).replay_with(&spec, &bundle, options).unwrap();
    assert!(out.reproduced, "{out:?}");
}

/// Stops a run once it has said that `what` still goes on, and checks that it ended soon after. Everything else may take as long as
/// it likes on a busy machine, and says so too.
fn stopped<T>(
    what: &str,
    go: impl FnOnce(&mut dyn FnMut(Progress) -> bool) -> T,
) -> (T, Vec<String>) {
    let mut asked = None;
    let mut said = Vec::new();
    let out = go(&mut |p| {
        if p.message.contains(what) && p.message.ends_with(SO_FAR) {
            asked.get_or_insert_with(Instant::now);
        }
        said.push(p.message);
        asked.is_none()
    });
    let asked = asked.unwrap_or_else(|| panic!("nothing said `{what}`: {said:?}"));
    assert!(asked.elapsed() < SOON, "{:?}", asked.elapsed());
    (out, said)
}

#[test]
fn a_stop_is_heard_while_a_trial_runs_and_its_seed_has_no_answer() {
    for mode in [RunMode::Sweep, RunMode::Search] {
        let rig = rig("lt-stop", &["user", "user", "user hang"]);
        let request = RunRequest::new("demo", 100).with_mode(mode);
        let spec = user_spec(&rig, LONG);
        let (out, said) = stopped("trial 2: ", |p| run_as(&rig, &spec, request, 5, p));
        assert_eq!(out.error.as_deref(), Some("cancelled"));
        assert!(said.last().unwrap().starts_with("trial 2: "), "{said:?}");
        if mode == RunMode::Sweep {
            let rows: Vec<_> = out.trial_log.iter().map(|t| (t.seed, t.verdict)).collect();
            assert_eq!(rows, [(100, Pass), (101, Inconclusive)]);
            assert!(out.trial_log[1].reason.contains("asked to stop"));
            assert_eq!(out.inconclusive, 1);
        }
        assert_eq!(rig.starts().len(), 3, "the prepare and two trials");
        nothing_left(&rig);
    }
}

#[test]
fn a_stop_ends_every_seed_of_a_group_and_keeps_what_had_ended() {
    let mut rig = rig("lt-group", &["user"]);
    rig.host.seeds_at_once = 3;
    for (name, value) in [
        ("hw.pagesize", "4096"),
        ("vm.stats.vm.v_free_count", "8000000"),
        ("vm.stats.vm.v_inactive_count", "0"),
    ] {
        sysctl(&rig, name, value);
    }
    for (seed, words) in [("100", "hang"), ("101", "exit=1"), ("102", "hang")] {
        std::fs::write(rig.fake.join(format!("words.{seed}")), words).unwrap();
    }
    let request = RunRequest::new("demo", 100).with_mode(RunMode::Sweep);
    let spec = user_spec(&rig, LONG);
    // The second seed is given the time to end.
    let mut left = 50;
    let (out, _) = stopped("trial 1: ", |stop| {
        run_as(&rig, &spec, request, 9, &mut |p| {
            left -= i32::from(p.message.contains(SO_FAR));
            left > 0 || stop(p)
        })
    });
    assert_eq!(out.error.as_deref(), Some("cancelled"));
    let rows: Vec<_> = out.trial_log.iter().map(|t| (t.seed, t.verdict)).collect();
    assert_eq!(
        rows,
        [(100, Inconclusive), (101, Violation), (102, Inconclusive)]
    );
    assert_eq!(rig.starts().len(), 4, "no seed is run again alone");
    nothing_left(&rig);
}

#[test]
fn a_stop_is_heard_in_a_second_go_too() {
    let rig = rig("lt-second", &["user", "user wrong_stop", "user hang"]);
    let request = RunRequest::new("demo", 100).with_mode(RunMode::Sweep);
    let spec = user_spec(&rig, LONG);
    let mut is_second = false;
    let (out, _) = stopped("trial 1: ", |stop| {
        run_as(&rig, &spec, request, 5, &mut |p| {
            is_second |= p.message.contains("once more");
            !is_second || stop(p)
        })
    });
    assert_eq!(out.error.as_deref(), Some("cancelled"));
    let rows: Vec<_> = out.trial_log.iter().map(|t| (t.seed, t.verdict)).collect();
    assert_eq!(rows, [(100, Inconclusive)]);
    assert_eq!(rig.starts().len(), 3);
}

#[test]
fn a_seed_that_was_stopped_is_not_held_against_a_kept_save() {
    let mut rig = rig("lt-kept", &["user", "user hang"]);
    rig.host.keep_saves = 1;
    let b = backend(&rig);
    let request = RunRequest::new("demo", 100).with_mode(RunMode::Sweep);
    let spec = user_spec(&rig, LONG);
    stopped("trial 1: ", |p| {
        b.run(&spec, &request, Budget::default(), p).unwrap()
    });
    let said = b.notices().join("\n");
    assert!(
        !said.contains("gave an answer from the kept save"),
        "{said}"
    );
    assert_eq!(rig.left("kern").len(), 1, "the save is still there");
}

#[test]
fn a_stop_is_heard_while_a_confirmation_or_a_replay_runs_its_seed() {
    let rig = rig("lt-confirm", &["user exit=3"]);
    let spec = user_spec(&rig, LONG);
    let bundle = found(&rig, &spec);
    rig.modes(&["user", "user hang"]);
    let request = ConfirmRequest {
        strict_verify: true,
        ..ConfirmRequest::default()
    };
    let (checks, _) = stopped("running the seed: ", |p| {
        let checks = backend(&rig).confirm(&spec, None, &bundle, &request, p);
        checks.unwrap()
    });
    let rerun = &checks[0];
    assert_eq!(rerun.kind, CheckKind::SameSeedRerun);
    assert_eq!(rerun.status, CheckStatus::Skipped, "{rerun:?}");
    assert_eq!(rerun.detail["skipped"], "cancelled");
    for check in &checks[1..] {
        assert_eq!(check.status, CheckStatus::Skipped, "{check:?}");
    }
    assert_eq!(rig.starts().len(), 2);
    nothing_left(&rig);
    rig.forget_calls();
    let options = ReplayOptions::default();
    let (out, _) = stopped("running the seed: ", |p| {
        backend(&rig).replay_watched(&spec, &bundle, options, p)
    });
    let error = out.unwrap_err().to_string();
    assert!(error.contains("cancelled"), "{error}");
    nothing_left(&rig);
}

/// A rig and a target for a branch, and the request to branch from its second trial.
fn with_points(name: &str) -> (Rig, TargetSpec, BranchRequest) {
    let rig = rig(name, &["user timeline"]);
    let image = b"busybox HS_SEED_READ init HS_READY_FILE HS_BRANCH HS_ASK_END end";
    std::fs::write(rig.root.join("img/initrd"), image).unwrap();
    std::fs::write(
        rig.fake.join("timeline"),
        "200 O started {seed}\n4000 O half way {seed}\n20000 exit\n",
    )
    .unwrap();
    rig.ctl(&["module=next"]);
    let mut spec = user_spec(&rig, LONG);
    if let TargetKind::Process {
        checkpoint_at,
        branch_points,
        ..
    } = &mut spec.kind
    {
        *checkpoint_at = Some(CheckpointAt::Ready);
        *branch_points = true;
    }
    let out = sweep(&rig, &spec, 2);
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    let (trial, point) = (&out.trial_log[1], out.saved_point.unwrap());
    let request = BranchRequest {
        run_id: "run_a".into(),
        trial: 1,
        run_seed: 100,
        input_id: point.input_id,
        save_count: point.save_count,
        steps: vec![BranchStep {
            seed: trial.seed,
            at: PointAt::Branches(5000),
            verdict: trial.verdict,
            reason: trial.reason.clone(),
            behaviour: trial.behaviour_hash.clone(),
        }],
        check_only: false,
        ask: None,
    };
    rig.forget_calls();
    (rig, spec, request)
}

#[test]
fn a_stop_is_heard_on_the_way_to_a_moment_and_while_a_command_runs_there() {
    let (rig, spec, request) = with_points("lt-branch");
    rig.modes(&["user timeline", "user hang"]);
    let ask = RunRequest::new("demo", 200)
        .with_mode(RunMode::Sweep)
        .with_branch(request.clone());
    let (out, said) = stopped("repeating the trial: ", |p| run_as(&rig, &spec, ask, 2, p));
    assert_eq!(out.error.as_deref(), Some("cancelled"));
    assert!(
        said.last().unwrap().contains("repeating the trial: "),
        "{said:?}"
    );
    assert_eq!(rig.starts().len(), 2);
    nothing_left(&rig);

    rig.forget_calls();
    rig.modes(&["user timeline ask_hang"]);
    let request = BranchRequest {
        ask: Some(Ask {
            what: What::Run(vec!["/bin/ls".into()]),
            service: None,
            time_ms: 1000,
            limit: 1024,
        }),
        ..request
    };
    let ask = RunRequest::new("demo", 200)
        .with_mode(RunMode::Sweep)
        .with_branch(request);
    let (out, said) = stopped("running the command from the point: ", |p| {
        run_as(&rig, &spec, ask, 1, p)
    });
    assert_eq!(out.error.as_deref(), Some("cancelled"), "{said:?}");
    let doing = "running the command from the point: ";
    assert!(said.last().unwrap().contains(doing), "{said:?}");
    nothing_left(&rig);
}

#[test]
fn the_listing_says_what_this_machine_allows() {
    let mut rig = rig("lt-limits", &["user"]);
    assert_eq!(backend(&rig).limits().max_trial_seconds, Some(100));
    rig.host.max_trial_secs = 450;
    assert_eq!(backend(&rig).limits().max_trial_seconds, Some(450));
}
