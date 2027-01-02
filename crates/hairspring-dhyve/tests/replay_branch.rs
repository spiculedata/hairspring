//! `replay` and `confirm` of a finding whose seed went on from a chosen moment of an earlier trial, through the backend against
//! the fake VM programs: the way to that moment is gone again and checked before the seed runs, and whatever is not as it was
//! gives no answer, never "fixed".
mod common;
use common::{quick, tiny_bounds, user_spec, Rig, AMPLE_SECS};
use hairspring_core::bundle::Bundle;
use hairspring_dhyve::DhyveBackend;
use hairspring_engine::backend::{Backend, ReplayOptions, RunRequest};
use hairspring_engine::branch::{BranchRequest, BranchStep, PointAt};
use hairspring_engine::config::{Budget, CheckpointAt, TargetKind, TargetSpec};
use hairspring_engine::confirm::{
    finding_status, CheckKind, CheckResult, CheckStatus, ConfirmRequest, FindingStatus,
};
use hairspring_engine::mode::RunMode;
use hairspring_engine::report::{ReplayOutcome, RunOutcome, RunStatus};
use hairspring_engine::trial_log::TrialReport;

const IMAGE: &[u8] = b"busybox HS_SEED_READ init HS_READY_FILE HS_BRANCH end";
const PROGRAM: &str = "\
200 O started {seed}
4000 O half way {seed}
9000 O late {seed}
20000 exit
";
/// A module that can save at a moment.
const MODULE: &str = "module=next";
/// A start of the guest, and one whose program fails at an odd seed.
const CLEAN: &str = "user timeline";
const ODD: &str = "user timeline exit_odd";

/// A rig on a host that is wholly known.
fn rig(name: &str) -> Rig {
    let rig = Rig::new(name);
    std::fs::write(rig.root.join("img/initrd"), IMAGE).unwrap();
    std::fs::write(rig.fake.join("timeline"), PROGRAM).unwrap();
    std::fs::write(rig.root.join("vmm.ko"), b"module").unwrap();
    let module = format!("kld_path={}", rig.root.join("vmm.ko").display());
    rig.ctl(&[MODULE, &module]);
    for (name, value) in [
        ("hw.model", "A CPU"),
        ("kern.osrelease", "15.2"),
        ("kern.boottime", "{ sec = 1 }"),
    ] {
        std::fs::write(rig.fake.join(format!("sysctl-{name}")), value).unwrap();
    }
    rig.modes(&[CLEAN]);
    rig
}

fn spec(rig: &Rig) -> TargetSpec {
    let mut spec = user_spec(rig, AMPLE_SECS);
    if let TargetKind::Process {
        checkpoint_at,
        branch_points,
        ..
    } = &mut spec.kind
    {
        *checkpoint_at = Some(CheckpointAt::Ready);
        *branch_points = true;
    }
    spec
}

fn backend(rig: &Rig) -> DhyveBackend {
    DhyveBackend::with_settings(rig.host.clone(), quick(), tiny_bounds()).with_build("build one")
}

/// Every following start gets these words; the last are those of all after it.
fn from_now(rig: &Rig, starts: &[&str]) {
    let _ = std::fs::remove_file(rig.fake.join("bhyve.count"));
    rig.modes(starts);
}

fn run(rig: &Rig, spec: &TargetSpec, request: RunRequest, seeds: u64) -> RunOutcome {
    let budget = Budget {
        max_trials: seeds,
        ..Budget::default()
    };
    let request = request.with_mode(RunMode::Sweep);
    backend(rig)
        .run(spec, &request, budget, &mut |_| true)
        .unwrap()
}

fn step(trial: &TrialReport, at: PointAt) -> BranchStep {
    BranchStep {
        seed: trial.seed,
        at,
        verdict: trial.verdict,
        reason: trial.reason.clone(),
        behaviour: trial.behaviour_hash.clone(),
    }
}

fn after(text: &str) -> PointAt {
    PointAt::AfterLine {
        text: text.into(),
        occurrence: 1,
    }
}

/// The request to branch from seed 102 of a run of seeds 101 to 103.
fn parent(rig: &Rig, spec: &TargetSpec, at: PointAt) -> BranchRequest {
    let out = run(rig, spec, RunRequest::new("demo", 101), 3);
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    let point = out.saved_point.unwrap();
    BranchRequest {
        run_id: "run_a".into(),
        trial: 1,
        run_seed: 101,
        input_id: point.input_id,
        save_count: point.save_count,
        steps: vec![step(&out.trial_log[1], at)],
        check_only: false,
        ask: None,
    }
}

/// The finding of seed `first` + 1 of a branch of two seeds, the second of which fails.
fn found_by(rig: &Rig, spec: &TargetSpec, request: BranchRequest, first: u64) -> Bundle {
    from_now(rig, &[CLEAN, ODD]);
    let out = run(
        rig,
        spec,
        RunRequest::new("demo", first).with_branch(request),
        2,
    );
    assert_eq!(out.status, RunStatus::Failed, "{:?}", out.error);
    let bundle = Bundle::decode(&out.failure.unwrap().bundle).unwrap();
    assert_eq!(bundle.seed, first + 1);
    rig.forget_calls();
    let _ = std::fs::remove_file(rig.fake.join("trials.log"));
    from_now(rig, &[CLEAN, ODD]);
    bundle
}

/// The finding of seed 201, which went on from seed 102 after 5,000 branches.
fn found(rig: &Rig, spec: &TargetSpec) -> Bundle {
    let request = parent(rig, spec, PointAt::Branches(5000));
    found_by(rig, spec, request, 200)
}

fn try_replay(
    rig: &Rig,
    spec: &TargetSpec,
    bundle: &Bundle,
    allow: bool,
) -> Result<ReplayOutcome, String> {
    let options = ReplayOptions {
        allow_environment_change: allow,
    };
    backend(rig)
        .replay_with(spec, bundle, options)
        .map_err(|e| e.to_string())
}

fn replay(rig: &Rig, spec: &TargetSpec, bundle: &Bundle) -> ReplayOutcome {
    try_replay(rig, spec, bundle, false).unwrap()
}

/// Why a replay shows nothing. It must not say that the seed failed or did not.
fn no_answer(out: &ReplayOutcome) -> &str {
    assert!(!out.reproduced && out.other_failure.is_none(), "{out:?}");
    out.inconclusive.as_deref().expect("no answer")
}

fn strict() -> ConfirmRequest {
    ConfirmRequest {
        strict_verify: true,
        ..ConfirmRequest::default()
    }
}

fn confirm(
    rig: &Rig,
    spec: &TargetSpec,
    control: Option<&TargetSpec>,
    bundle: &Bundle,
    req: ConfirmRequest,
) -> Vec<CheckResult> {
    backend(rig)
        .confirm(spec, control, bundle, &req, &mut |_| true)
        .unwrap()
}

fn of(checks: &[CheckResult], kind: CheckKind) -> &CheckResult {
    let found = checks.iter().find(|c| c.kind == kind);
    found.unwrap_or_else(|| panic!("no {kind:?} in {checks:#?}"))
}

fn why(check: &CheckResult) -> &str {
    assert_eq!(check.status, CheckStatus::Inconclusive, "{check:?}");
    &check.detail["inconclusive"]
}

/// What each machine that ran a seed began with, without its name.
fn ran(rig: &Rig) -> Vec<String> {
    let given = |l: &String| l.split(" name=").next().unwrap().to_string();
    rig.trials().iter().map(given).collect()
}

fn nothing_left(rig: &Rig) {
    assert!(rig.vms().is_empty(), "{:?}", rig.vms());
    for ext in ["kern", "meta", "cpio"] {
        assert!(rig.left(ext).is_empty(), "{:?}", rig.left(ext));
    }
}

/// The way to the point of [`found`]: the trial to its end, up to the point, and on from there.
const WAY: [&str; 3] = [
    "seed=102 from=395000 look=0",
    "seed=102 from=395000 look=0",
    "seed=102 from=400000 look=0",
];
const SEED: &str = "seed=201 from=400000 look=1";

#[test]
fn a_replay_goes_the_way_to_the_point_again_and_runs_the_seed_from_there() {
    let rig = rig("rb-replay");
    let spec = spec(&rig);
    let bundle = found(&rig, &spec);
    assert_eq!(bundle.params["branch_of"], "run_a/1");
    assert_eq!(bundle.params["branch_steps"], "102@5000");
    assert_eq!(bundle.params["prepare_seed"], "101");
    let out = replay(&rig, &spec, &bundle);
    assert!(out.reproduced, "{out:?}");
    assert_eq!(
        (&out.inconclusive, out.warnings.len()),
        (&None, 0),
        "{out:?}"
    );
    assert_eq!(ran(&rig), [&WAY[..], &[SEED]].concat());
    nothing_left(&rig);
}

#[test]
fn a_finding_two_moments_deep_is_replayed_through_both_as_they_were_named() {
    let rig = rig("rb-two");
    let spec = spec(&rig);
    let mut request = parent(&rig, &spec, after("half way"));
    let one = run(
        &rig,
        &spec,
        RunRequest::new("demo", 200).with_branch(request.clone()),
        2,
    );
    assert_eq!(one.status, RunStatus::Passed, "{:?}", one.error);
    request
        .steps
        .push(step(&one.trial_log[0], after("late 200")));
    let bundle = found_by(&rig, &spec, request.clone(), 300);
    let held: Vec<BranchStep> = serde_json::from_str(&bundle.params["branch_way"]).unwrap();
    assert_eq!(held, request.steps, "each moment as it was asked for");
    assert_eq!(bundle.params["branch_steps"], "102@4001,200@5000");
    let out = replay(&rig, &spec, &bundle);
    assert!(out.reproduced, "{out:?}");
    assert_eq!(
        ran(&rig),
        [
            "seed=102 from=395000 look=0",
            "seed=102 from=395000 look=0",
            "seed=102 from=399001 look=0",
            "seed=200 from=399001 look=1",
            "seed=200 from=399001 look=1",
            "seed=200 from=404001 look=1",
            "seed=301 from=404001 look=2",
        ]
    );
    nothing_left(&rig);
}

#[test]
fn a_seed_that_no_longer_fails_from_the_checked_point_is_a_miss() {
    let rig = rig("rb-miss");
    let spec = spec(&rig);
    let bundle = found(&rig, &spec);
    from_now(&rig, &[CLEAN]);
    let out = replay(&rig, &spec, &bundle);
    assert!(!out.reproduced);
    assert_eq!(out.inconclusive, None);
    assert_eq!(ran(&rig).last().unwrap(), SEED);
}

#[test]
fn a_way_that_is_not_the_recorded_one_shows_nothing_and_the_seed_is_not_run() {
    let rig = rig("rb-other-way");
    let spec = spec(&rig);
    let bundle = found(&rig, &spec);
    let other = |f: &dyn Fn(&mut Bundle)| {
        let mut bundle = bundle.clone();
        f(&mut bundle);
        bundle
    };
    let later_save = other(&|b| {
        b.params
            .insert("checkpoint_branch_count".into(), "395001".into());
    });
    let other_line = other(&|b| {
        let way = b.params.get_mut("branch_way").unwrap();
        *way = way.replace(
            r#"{"branches":5000}"#,
            r#"{"after_line":{"text":"half way","occurrence":1}}"#,
        );
        assert!(way.contains("half way"), "{way}");
    });
    let no_line = other(&|b| {
        let way = b.params.get_mut("branch_way").unwrap();
        *way = way.replace(
            r#"{"branches":5000}"#,
            r#"{"after_line":{"text":"nowhere","occurrence":1}}"#,
        );
    });
    for (bundle, says) in [
        (&later_save, "at another branch count"),
        (&other_line, "another moment"),
        (&no_line, "0 lines that hold that text"),
    ] {
        from_now(&rig, &[CLEAN, ODD]);
        let out = replay(&rig, &spec, bundle);
        let text = no_answer(&out);
        assert!(text.contains(says), "{text}");
        assert!(text.contains("the seed was not run"), "{text}");
        assert!(ran(&rig).iter().all(|l| l != SEED));
        nothing_left(&rig);
    }
    // The same program prints something else, as on another machine.
    let prints_other = PROGRAM.replace("O late", "O  ate");
    std::fs::write(rig.fake.join("timeline"), prints_other).unwrap();
    for starts in [[CLEAN, ODD], [CLEAN, CLEAN]] {
        from_now(&rig, &starts);
        let out = replay(&rig, &spec, &bundle);
        assert!(no_answer(&out).contains("is not the stored trial"));
    }
    let checks = confirm(&rig, &spec, None, &bundle, strict());
    for check in &checks {
        assert_eq!(check.status, CheckStatus::Inconclusive, "{check:?}");
    }
    assert!(why(&checks[0]).contains("is not the stored trial"));
    assert_eq!(finding_status(&checks), FindingStatus::Candidate);
    assert!(ran(&rig).iter().all(|l| l != SEED));
    nothing_left(&rig);
}

#[test]
fn a_guest_that_does_not_take_the_seed_at_the_point_shows_nothing() {
    for word in ["no_branch_line", "wrong_branch_line"] {
        let rig = rig(&format!("rb-{}", &word[..5]));
        let spec = spec(&rig);
        let bundle = found(&rig, &spec);
        from_now(
            &rig,
            &[CLEAN, CLEAN, CLEAN, CLEAN, &format!("{CLEAN} {word}")],
        );
        let out = replay(&rig, &spec, &bundle);
        assert!(no_answer(&out).contains("launcher"), "{out:?}");
    }
}

#[test]
fn a_bundle_from_before_the_way_was_recorded_is_refused_and_says_what_to_do() {
    let rig = rig("rb-old");
    let spec = spec(&rig);
    let bundle = found(&rig, &spec);
    let mut old = bundle.clone();
    old.params.remove("branch_way").unwrap();
    let refused = |bundle: &Bundle| {
        let replayed = try_replay(&rig, &spec, bundle, true).unwrap_err();
        let confirmed = backend(&rig)
            .confirm(&spec, None, bundle, &strict(), &mut |_| true)
            .unwrap_err()
            .to_string();
        assert_eq!(replayed, confirmed);
        assert!(replayed.contains("nothing was run"), "{replayed}");
        replayed
    };
    let text = refused(&old);
    assert!(
        text.contains("older version") && text.contains("run the branch again"),
        "{text}"
    );
    // One that has the way and was changed is damaged, and is not taken for an older one or for a finding of a usual run.
    type Change = fn(&mut Bundle);
    let changes: [Change; 9] = [
        |b| drop(b.params.remove("branch_of")),
        |b| drop(b.params.remove("branch_steps")),
        |b| drop(b.params.remove("checkpoint_branch_count")),
        |b| drop(b.params.insert("branch_of".into(), "run_a".into())),
        |b| drop(b.params.insert("branch_steps".into(), "102@5001".into())),
        |b| drop(b.params.insert("branch_steps".into(), "103@5000".into())),
        |b| drop(b.params.insert("branch_way".into(), "[]".into())),
        |b| drop(b.params.insert("branch_way".into(), "5000".into())),
        |b| b.seed = 102,
    ];
    for change in changes {
        let mut bundle = bundle.clone();
        change(&mut bundle);
        let text = refused(&bundle);
        assert!(text.contains("damaged"), "{text}");
    }
    assert!(rig.start_words().is_empty(), "nothing was started");
}

#[test]
fn a_confirmation_goes_the_way_once_for_each_start_and_verifies_the_end() {
    let rig = rig("rb-confirm");
    let spec = spec(&rig);
    let bundle = found(&rig, &spec);
    let checks = confirm(&rig, &spec, None, &bundle, strict());
    assert_eq!(
        finding_status(&checks),
        FindingStatus::Verified,
        "{checks:#?}"
    );
    assert_eq!(ran(&rig), [&WAY[..], &[SEED; 4]].concat());
    nothing_left(&rig);

    // A seed that does not fail from the checked point is a failed check, as for any finding.
    from_now(&rig, &[CLEAN]);
    let checks = confirm(&rig, &spec, None, &bundle, strict());
    let rerun = of(&checks, CheckKind::SameSeedRerun);
    assert_eq!(rerun.status, CheckStatus::Fail, "{rerun:?}");
}

#[test]
fn the_reruns_go_from_the_findings_own_save_and_leave_it_as_it_was() {
    let mut rig = rig("rb-kept");
    rig.host.keep_saves = 1;
    let spec = spec(&rig);
    let bundle = found(&rig, &spec);
    let kept = rig.left("kern");
    assert_eq!(kept.len(), 1);
    let bytes = std::fs::read(&kept[0]).unwrap();
    from_now(&rig, &[ODD]);
    let checks = confirm(&rig, &spec, None, &bundle, strict());
    assert_eq!(
        finding_status(&checks),
        FindingStatus::Verified,
        "{checks:#?}"
    );
    let rerun = of(&checks, CheckKind::SameSeedRerun);
    assert_eq!(rerun.detail["save"], "recorded");
    let twice = [&WAY[..], &[SEED; 3], &WAY, &[SEED]].concat();
    assert_eq!(ran(&rig), twice);
    assert_eq!(rig.left("kern"), kept);
    assert_eq!(std::fs::read(&kept[0]).unwrap(), bytes);
}

fn fixed(mut spec: TargetSpec) -> TargetSpec {
    spec.name = "fixed".into();
    if let TargetKind::Process { command, .. } = &mut spec.kind {
        command.push("--fixed".into());
    }
    spec
}

fn with_control() -> ConfirmRequest {
    ConfirmRequest {
        control: Some("fixed".into()),
        ..ConfirmRequest::default()
    }
}

#[test]
fn the_control_goes_to_its_own_point_and_runs_the_seed_from_there() {
    let rig = rig("rb-control");
    let spec = spec(&rig);
    let request = parent(&rig, &spec, after("half way"));
    let bundle = found_by(&rig, &spec, request, 200);
    let target = [CLEAN, ODD, ODD, ODD, ODD, ODD, ODD, ODD];
    let fixed = fixed(spec.clone());
    from_now(&rig, &[&target[..], &[CLEAN]].concat());
    let checks = confirm(&rig, &spec, Some(&fixed), &bundle, with_control());
    let control = of(&checks, CheckKind::FixedControl);
    assert_eq!(control.status, CheckStatus::Pass, "{control:?}");
    assert_eq!(control.counts.passed, 3);
    assert!(control.detail["point"].contains("output line with the same text"));
    assert_eq!(finding_status(&checks), FindingStatus::Confirmed);
    let seed = "seed=201 from=399001 look=1";
    assert_eq!(ran(&rig).iter().filter(|l| *l == seed).count(), 7);

    // The fixed program may end its first trial in another way.
    from_now(&rig, &[&target[..], &[CLEAN], &[ODD]].concat());
    let checks = confirm(&rig, &spec, Some(&fixed), &bundle, with_control());
    let control = of(&checks, CheckKind::FixedControl);
    assert_eq!(control.status, CheckStatus::Fail, "{control:?}");

    // One whose guest does not take the seed shows nothing.
    let deaf = "user timeline no_branch_line";
    from_now(
        &rig,
        &[&target[..], &[CLEAN, CLEAN, CLEAN, CLEAN, deaf]].concat(),
    );
    let checks = confirm(&rig, &spec, Some(&fixed), &bundle, with_control());
    let control = of(&checks, CheckKind::FixedControl);
    assert!(why(control).contains("launcher"), "{control:?}");

    // So does one that never prints the line.
    from_now(&rig, &[&target[..], &[CLEAN]].concat());
    let mut prepares = 0;
    let checks = backend(&rig)
        .confirm(&spec, Some(&fixed), &bundle, &with_control(), &mut |p| {
            prepares += u32::from(p.message.contains("ready from the beginning"));
            if prepares == 2 {
                let other = PROGRAM.replace("half way", "in half");
                std::fs::write(rig.fake.join("timeline"), other).unwrap();
            }
            true
        })
        .unwrap();
    let control = of(&checks, CheckKind::FixedControl);
    let text = why(control);
    assert!(text.contains("0 lines that hold that text"), "{text}");
    assert!(text.contains("the control"), "{text}");
    nothing_left(&rig);
}

#[test]
fn a_control_at_a_counted_moment_says_that_it_is_another_moment_of_that_program() {
    let rig = rig("rb-control-count");
    let spec = spec(&rig);
    let bundle = found(&rig, &spec);
    from_now(&rig, &[CLEAN, ODD, ODD, ODD, ODD, ODD, ODD, ODD, CLEAN]);
    let control = fixed(spec.clone());
    let checks = confirm(&rig, &spec, Some(&control), &bundle, with_control());
    let control = of(&checks, CheckKind::FixedControl);
    assert_eq!(control.status, CheckStatus::Pass, "{control:?}");
    let point = &control.detail["point"];
    assert!(
        point.contains("5000") && point.contains("another"),
        "{point}"
    );
}

#[test]
fn a_stop_on_the_way_ends_it_and_leaves_nothing_behind() {
    let rig = rig("rb-stop");
    let spec = spec(&rig);
    let bundle = found(&rig, &spec);
    let options = ReplayOptions::default();
    let stopped = backend(&rig)
        .replay_watched(&spec, &bundle, options, &mut |p| {
            !p.message.contains("stopping the trial")
        })
        .unwrap_err()
        .to_string();
    assert!(stopped.contains("cancelled"), "{stopped}");
    nothing_left(&rig);
    from_now(&rig, &[CLEAN, ODD]);
    let checks = backend(&rig)
        .confirm(&spec, None, &bundle, &strict(), &mut |p| {
            !p.message.contains("stopping the trial")
        })
        .unwrap();
    for check in &checks {
        assert_eq!(check.status, CheckStatus::Skipped, "{check:?}");
    }
    nothing_left(&rig);
}

#[test]
fn a_changed_host_is_never_a_fix_and_still_shows_the_failure() {
    let rig = rig("rb-host");
    let spec = spec(&rig);
    let bundle = found(&rig, &spec);
    std::fs::write(rig.fake.join("sysctl-kern.osrelease"), "15.3").unwrap();
    std::fs::write(rig.root.join("vmm.ko"), b"another").unwrap();
    assert!(try_replay(&rig, &spec, &bundle, false).is_err());
    let hit = try_replay(&rig, &spec, &bundle, true).unwrap();
    assert!(hit.reproduced && hit.environment_changed, "{hit:?}");
    from_now(&rig, &[CLEAN]);
    let miss = try_replay(&rig, &spec, &bundle, true).unwrap();
    assert!(miss.environment_changed);
    no_answer(&miss);
}

#[test]
fn the_seed_has_its_second_go_from_the_point() {
    let rig = rig("rb-again");
    let spec = spec(&rig);
    let bundle = found(&rig, &spec);
    let wrong = format!("{ODD} wrong_stop");
    from_now(&rig, &[CLEAN, ODD, ODD, ODD, &wrong, ODD]);
    let out = replay(&rig, &spec, &bundle);
    assert!(out.reproduced, "{out:?}");
    assert!(out.warnings[0].contains("run once more"), "{out:?}");
    assert_eq!(ran(&rig), [&WAY[..], &[SEED; 2]].concat());
}

/// The way from a start whose run on from the save at the point ends with other devices.
const OTHER_DEVICES: [&str; 4] = [CLEAN, ODD, ODD, "user timeline exit_odd drift_devices"];

#[test]
fn a_seed_that_does_not_fail_after_the_devices_differed_on_the_way_shows_nothing() {
    let rig = rig("rb-devices");
    let spec = spec(&rig);
    let bundle = found(&rig, &spec);
    assert_eq!(bundle.params["branch_devices"], "same");
    let said = "devices were not in the same state";

    // A failure counts as ever, and it is said.
    from_now(&rig, &[&OTHER_DEVICES[..], &[ODD]].concat());
    let hit = replay(&rig, &spec, &bundle);
    assert!(hit.reproduced && hit.warnings[0].contains(said), "{hit:?}");
    from_now(&rig, &[&OTHER_DEVICES[..], &[ODD]].concat());
    let checks = confirm(&rig, &spec, None, &bundle, strict());
    assert_eq!(finding_status(&checks), FindingStatus::Verified);
    for check in &checks {
        assert!(check.detail["point_devices"].contains(said), "{check:?}");
    }

    // That it does not fail shows nothing, whether they differed now or for the finding itself.
    let mut own = bundle.clone();
    own.params.insert("branch_devices".into(), "differ".into());
    let now = [&OTHER_DEVICES[..], &[CLEAN]].concat();
    for (bundle, starts) in [(&bundle, &now[..]), (&own, &[CLEAN])] {
        from_now(&rig, starts);
        let miss = replay(&rig, &spec, bundle);
        assert!(no_answer(&miss).contains(said), "{miss:?}");
        from_now(&rig, starts);
        let checks = confirm(&rig, &spec, None, bundle, ConfirmRequest::default());
        for check in &checks {
            assert!(why(check).contains(said), "{check:?}");
        }
        assert_eq!(finding_status(&checks), FindingStatus::Candidate);
    }

    // The control says it too.
    let target = [CLEAN, ODD, ODD, ODD, ODD, ODD, ODD, ODD];
    let drift = "user timeline drift_devices";
    from_now(
        &rig,
        &[&target[..], &[CLEAN, CLEAN, CLEAN, drift, CLEAN]].concat(),
    );
    let control = fixed(spec.clone());
    let checks = confirm(&rig, &spec, Some(&control), &bundle, with_control());
    let control = of(&checks, CheckKind::FixedControl);
    assert!(control.detail["point_devices"].contains(said));
}

#[test]
fn a_branch_whose_devices_differed_says_so_in_the_bundle() {
    let rig = rig("rb-devices-own");
    let spec = spec(&rig);
    let request = parent(&rig, &spec, PointAt::Branches(5000));
    from_now(&rig, &[&OTHER_DEVICES[..], &[ODD]].concat());
    let asked = RunRequest::new("demo", 200).with_branch(request);
    let out = run(&rig, &spec, asked, 2);
    let bundle = Bundle::decode(&out.failure.unwrap().bundle).unwrap();
    assert_eq!(bundle.params["branch_devices"], "differ");
}
