//! `replay` and `confirm` of a finding of this backend, through the backend against the fake VM programs: what each check runs,
//! what it says when something is not as recorded, and what is refused before any VM starts.
mod common;
use common::{quick, tiny_bounds, user_spec, Rig, AMPLE_SECS, HANG_SECS};
use hairspring_core::bundle::Bundle;
use hairspring_core::environment::is_known_field;
use hairspring_dhyve::vmname::Stamp;
use hairspring_dhyve::DhyveBackend;
use hairspring_engine::backend::{Backend, Progress, ReplayOptions, RunRequest};
use hairspring_engine::config::{Budget, CheckpointAt, TargetKind, TargetSpec};
use hairspring_engine::confirm::{
    environment_pinned, finding_status, CheckKind, CheckResult, CheckStatus, ConfirmRequest,
    FindingStatus,
};
use hairspring_engine::report::{ReplayOutcome, RunStatus};
use hairspring_engine::EngineError;

/// A start whose program ends with status 3, which is a finding, and one that is clean.
const FAILS: &str = "user exit=3";
const CLEAN: &str = "user";
const NOT_THE_START: &str = "The new start is not the recorded one";

/// A rig whose whole input is known, as on a machine that is set up: the module's file, the CPU and the release.
fn known(name: &str) -> Rig {
    let rig = Rig::new(name);
    std::fs::write(rig.root.join("vmm.ko"), b"module").unwrap();
    ctl(&rig, &[]);
    for (name, value) in [
        ("hw.model", "A CPU"),
        ("kern.osrelease", "15.2"),
        ("kern.boottime", "{ sec = 1 }"),
    ] {
        sysctl_says(&rig, name, value);
    }
    rig.modes(&[FAILS]);
    rig
}

fn sysctl_says(rig: &Rig, name: &str, value: &str) {
    std::fs::write(rig.fake.join(format!("sysctl-{name}")), value).unwrap();
}

fn ctl(rig: &Rig, more: &[&str]) {
    let path = format!("kld_path={}", rig.root.join("vmm.ko").display());
    let mut lines = vec![path.as_str()];
    lines.extend(more);
    rig.ctl(&lines);
}

fn backend(rig: &Rig) -> DhyveBackend {
    DhyveBackend::with_settings(rig.host.clone(), quick(), tiny_bounds()).with_build("build one")
}

/// The bundle of a run that failed at seed 100. The starts are then counted from nothing again.
fn found(rig: &Rig, spec: &TargetSpec) -> Bundle {
    let out = backend(rig)
        .run(
            spec,
            &RunRequest::new("demo", 100),
            Budget::default(),
            &mut |_| true,
        )
        .unwrap();
    assert_eq!(out.status, RunStatus::Failed, "{:?}", out.error);
    rig.forget_calls();
    Bundle::decode(&out.failure.unwrap().bundle).unwrap()
}

fn starts(rig: &Rig) -> usize {
    rig.starts().len()
}

/// How many of the starts were prepares: the first name of a stamp.
fn prepares(rig: &Rig) -> usize {
    rig.starts().iter().filter(|l| l.contains("_r01 ")).count()
}

fn confirm_on(
    b: &DhyveBackend,
    spec: &TargetSpec,
    control: Option<&TargetSpec>,
    bundle: &Bundle,
    req: ConfirmRequest,
) -> Result<Vec<CheckResult>, EngineError> {
    b.confirm(spec, control, bundle, &req, &mut |_| true)
}

fn confirm(rig: &Rig, spec: &TargetSpec, bundle: &Bundle, req: ConfirmRequest) -> Vec<CheckResult> {
    confirm_on(&backend(rig), spec, None, bundle, req).unwrap()
}

fn strict() -> ConfirmRequest {
    ConfirmRequest {
        strict_verify: true,
        ..ConfirmRequest::default()
    }
}

fn of(checks: &[CheckResult], kind: CheckKind) -> &CheckResult {
    checks
        .iter()
        .find(|c| c.kind == kind)
        .unwrap_or_else(|| panic!("no {kind:?} in {checks:#?}"))
}

fn said(check: &CheckResult) -> String {
    format!("{:?}", check.detail)
}

fn replay(rig: &Rig, spec: &TargetSpec, bundle: &Bundle, allow: bool) -> ReplayOutcome {
    try_replay(&backend(rig), spec, bundle, allow).unwrap()
}

fn try_replay(
    b: &DhyveBackend,
    spec: &TargetSpec,
    bundle: &Bundle,
    allow: bool,
) -> Result<ReplayOutcome, EngineError> {
    let options = ReplayOptions {
        allow_environment_change: allow,
    };
    b.replay_with(spec, bundle, options)
}

fn without(bundle: &Bundle, names: &[&str]) -> Bundle {
    let mut old = bundle.clone();
    for name in names {
        assert!(old.params.remove(*name).is_some(), "{name} was not there");
    }
    old
}

/// What a bundle holds since it can be replayed.
const NEW_FIELDS: [&str; 10] = [
    "failure_kind",
    "failure_sha256",
    "exit_code",
    "final_regs",
    "final_mem",
    "final_devices",
    "final_branches",
    "output_sha256",
    "prepare_seed",
    "trial_timeout_secs",
];

#[test]
fn a_findings_bundle_holds_how_it_ended_and_its_input_id_is_the_one_it_was() {
    let rig = known("cf-bundle");
    rig.modes(&[CLEAN, "user exit=3 branches=1000"]);
    let bundle = found(&rig, &user_spec(&rig, AMPLE_SECS));
    let get = |name: &str| bundle.params.get(name).map(String::as_str);
    assert_eq!(get("failure_kind"), Some("violation"));
    assert_eq!(get("failure_sha256").map(str::len), Some(64));
    assert_eq!(get("exit_code"), Some("3"));
    assert_eq!(get("signal"), None);
    assert_eq!(get("final_regs"), Some("0x10b8a092f329ec41"));
    assert_eq!(get("final_mem"), Some("0x10b8a092f329ec41"));
    // The branches of the checkpoint and those after it.
    assert_eq!(get("final_branches"), Some("396000"));
    assert_eq!(get("output_sha256").map(str::len), Some(64));
    assert_eq!(get("prepare_seed"), Some("100"));
    assert_eq!(get("trial_timeout_secs"), Some(&*AMPLE_SECS.to_string()));
    // None of it is a part of the input.
    assert!(!NEW_FIELDS.contains(&"input_id") && get("input_id").map(str::len) == Some(64));
}

#[test]
fn a_replay_prepares_afresh_and_runs_the_seed_once_more() {
    let rig = known("cf-replay");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    let out = replay(&rig, &spec, &bundle, false);
    assert!(out.reproduced && out.ran, "{out:?}");
    assert!(
        !out.environment_changed && out.inconclusive.is_none(),
        "{out:?}"
    );
    assert_eq!((prepares(&rig), starts(&rig)), (1, 2));
    assert!(rig.starts()[1].contains("seed=100 "), "{:?}", rig.starts());
    assert!(rig.left("kern").is_empty(), "the checkpoint is gone");
    assert!(rig.vm_nodes().is_empty());
}

#[test]
fn a_replay_of_a_seed_from_the_middle_of_a_sweep_prepares_with_the_seed_the_run_prepared_with() {
    let rig = known("cf-sweep");
    rig.modes(&["user exit_odd"]);
    let spec = user_spec(&rig, AMPLE_SECS);
    let mut req = RunRequest::new("demo", 100);
    req.mode = hairspring_engine::mode::RunMode::Sweep;
    let budget = Budget {
        max_trials: 4,
        ..Budget::default()
    };
    let out = backend(&rig)
        .run(&spec, &req, budget, &mut |_| true)
        .unwrap();
    let last = Bundle::decode(&out.more_failures.last().unwrap().bundle).unwrap();
    assert_eq!(last.seed, 103);
    rig.forget_calls();
    assert!(replay(&rig, &spec, &last, false).reproduced);
    assert!(rig.starts()[0].contains("seed=100 "), "{:?}", rig.starts());
    assert!(rig.starts()[1].contains("seed=103 "), "{:?}", rig.starts());
}

#[test]
fn a_replay_never_uses_or_replaces_a_kept_save() {
    let mut rig = known("cf-replay-kept");
    rig.host.keep_saves = 2;
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    let kept = std::fs::read_dir(rig.host.state_dir.join("kept"))
        .unwrap()
        .flatten()
        .next()
        .unwrap()
        .path();
    let before = std::fs::metadata(kept.join("boot"))
        .unwrap()
        .modified()
        .unwrap();
    assert!(replay(&rig, &spec, &bundle, false).reproduced);
    assert_eq!(prepares(&rig), 1);
    let after = std::fs::metadata(kept.join("boot"))
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(before, after);
}

#[test]
fn a_seed_that_no_longer_fails_from_the_same_start_is_a_miss() {
    let rig = known("cf-miss");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    rig.modes(&[CLEAN]);
    let out = replay(&rig, &spec, &bundle, false);
    assert!(!out.reproduced && out.ran && !out.environment_changed);
    assert_eq!(out.inconclusive, None);
    rig.forget_calls();
    let checks = confirm(&rig, &spec, &bundle, ConfirmRequest::default());
    assert_eq!(finding_status(&checks), FindingStatus::NotReproducible);
    assert!(said(of(&checks, CheckKind::BundleReplay)).contains("did not fail"));
}

/// A program that still fails is not fixed, and is not the finding either.
#[test]
fn another_failure_than_the_recorded_one_has_an_answer_of_its_own() {
    let rig = known("cf-other");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    rig.modes(&["user exit=4"]);
    let out = replay(&rig, &spec, &bundle, false);
    assert!(!out.reproduced && out.ran, "{out:?}");
    let other = out.other_failure.as_deref().unwrap_or_default();
    assert!(other.contains("failed in another way"), "{out:?}");
    assert!(
        out.inconclusive.is_some(),
        "for a client that knows no other_failure"
    );
    rig.forget_calls();
    let checks = confirm(&rig, &spec, &bundle, ConfirmRequest::default());
    for check in &checks {
        assert_eq!(check.status, CheckStatus::Inconclusive, "{check:?}");
        assert_eq!((check.counts.passed, check.counts.failed), (0, 0));
        assert!(check.detail["other_failure"].contains("not the recorded one"));
    }
    assert_eq!(finding_status(&checks), FindingStatus::Candidate);
}

/// One rerun does not fail and others fail in another way: the seed is not fixed, so the finding is not gone either.
#[test]
fn another_failure_among_the_reruns_outranks_one_that_did_not_fail() {
    let rig = known("cf-other-and-miss");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    rig.modes(&[CLEAN, "user exit=4", CLEAN, "user exit=4"]);
    let checks = confirm(&rig, &spec, &bundle, ConfirmRequest::default());
    let rerun = of(&checks, CheckKind::SameSeedRerun);
    assert_eq!(rerun.status, CheckStatus::Inconclusive, "{rerun:?}");
    assert_eq!((rerun.counts.failed, rerun.counts.inconclusive), (1, 2));
    assert!(rerun.detail.contains_key("other_failure") && rerun.detail.contains_key("mismatch"));
    assert_eq!(finding_status(&checks), FindingStatus::Candidate);

    // The same when it is the replay that fails in another way, after reruns that did not fail.
    rig.forget_calls();
    rig.modes(&[CLEAN, CLEAN, CLEAN, CLEAN, "user exit=4"]);
    let checks = confirm(&rig, &spec, &bundle, ConfirmRequest::default());
    assert_eq!(
        of(&checks, CheckKind::SameSeedRerun).status,
        CheckStatus::Fail
    );
    assert_eq!(
        of(&checks, CheckKind::BundleReplay).status,
        CheckStatus::Inconclusive
    );
    assert_eq!(finding_status(&checks), FindingStatus::Candidate);
}

#[test]
fn a_seed_that_gives_no_answer_shows_nothing() {
    let rig = known("cf-hang");
    // The replay takes the limit that the finding was recorded with.
    let spec = user_spec(&rig, HANG_SECS);
    let bundle = found(&rig, &spec);
    rig.modes(&[CLEAN, "user hang"]);
    let out = replay(&rig, &spec, &bundle, false);
    assert!(!out.reproduced, "{out:?}");
    assert!(out.inconclusive.is_some(), "{out:?}");
}

const WRONG: &str = "user wrong_stop";
/// What is said of a second go. The sweep says the same.
const ONCE_MORE: &str = "seed 100: the machine did not stop at the count it was told to; this trial gives no answer (told 1000, stopped at 1007). It is run once more, and only that counts";

#[test]
fn a_replay_gives_a_machine_that_did_not_stop_where_it_was_told_to_one_second_go_and_says_so() {
    let rig = known("cf-wrong-replay");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    rig.modes(&[CLEAN, WRONG, FAILS]);
    let b = backend(&rig);
    let out = try_replay(&b, &spec, &bundle, false).unwrap();
    assert!(out.reproduced && out.inconclusive.is_none(), "{out:?}");
    assert_eq!(out.warnings, [ONCE_MORE], "the answer states it");
    assert!(b.notices().iter().any(|l| l == ONCE_MORE));
    let started = rig.starts();
    assert_eq!(started.len(), 3, "{started:?}");
    assert!(started[2].contains("seed=100 "), "{started:?}");

    // The second go is the one that counts, also when it does not fail.
    rig.forget_calls();
    rig.modes(&[CLEAN, WRONG, CLEAN]);
    let out = replay(&rig, &spec, &bundle, false);
    assert!(!out.reproduced && out.inconclusive.is_none(), "{out:?}");
    assert_eq!(out.warnings, [ONCE_MORE]);
}

#[test]
fn a_second_wrong_stop_gives_no_answer_and_there_is_no_third_go() {
    let rig = known("cf-wrong-twice");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    rig.modes(&[CLEAN, WRONG, WRONG, FAILS]);
    let out = replay(&rig, &spec, &bundle, false);
    assert!(!out.reproduced && out.other_failure.is_none(), "{out:?}");
    let why = out.inconclusive.unwrap();
    assert!(why.contains("did not stop at the count"), "{why}");
    assert!(why.ends_with("You can simply run it again"), "{why}");
    assert_eq!(out.warnings, [ONCE_MORE]);
    assert_eq!(starts(&rig), 3, "the prepare and two goes");

    rig.forget_calls();
    rig.modes(&[CLEAN, FAILS, WRONG, WRONG, FAILS, FAILS]);
    let checks = confirm(&rig, &spec, &bundle, ConfirmRequest::default());
    let rerun = of(&checks, CheckKind::SameSeedRerun);
    assert_eq!(rerun.status, CheckStatus::Inconclusive, "{rerun:#?}");
    assert_eq!((rerun.counts.passed, rerun.counts.inconclusive), (2, 1));
    let why = &rerun.detail["inconclusive"];
    assert!(why.contains("You can simply run it again"), "{why}");
    assert_eq!(rerun.detail["second_go"], ONCE_MORE);
    assert_eq!(starts(&rig), 6);
}

#[test]
fn every_check_of_a_confirmation_has_the_second_go_and_its_record_says_so() {
    let rig = known("cf-wrong-confirm");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    rig.modes(&[
        CLEAN, FAILS, WRONG, FAILS, WRONG, FAILS, // the prepare and three reruns
        WRONG, FAILS, // the replay
        CLEAN, CLEAN, WRONG, CLEAN, CLEAN, // the control's prepare and its three runs
    ]);
    let control = fixed(&rig);
    let req = ConfirmRequest {
        strict_verify: true,
        ..with_control()
    };
    let checks = confirm_on(&backend(&rig), &spec, Some(&control), &bundle, req).unwrap();
    assert!(
        checks.iter().all(|c| c.status == CheckStatus::Pass),
        "{checks:#?}"
    );
    assert_eq!(starts(&rig), 13);
    let rerun = of(&checks, CheckKind::SameSeedRerun);
    assert_eq!(rerun.counts.passed, 3, "a second go is no run of its own");
    assert_eq!(rerun.detail["second_go"], ONCE_MORE);
    assert_eq!(rerun.detail["second_goes"], "2");
    for kind in [CheckKind::BundleReplay, CheckKind::FixedControl] {
        assert_eq!(of(&checks, kind).detail["second_go"], ONCE_MORE);
        assert_eq!(of(&checks, kind).detail["second_goes"], "1");
    }
    assert!(!of(&checks, CheckKind::StrictVerify)
        .detail
        .contains_key("second_go"));
}

#[test]
fn a_strict_verify_that_makes_a_start_of_its_own_has_the_second_go_too() {
    let rig = known("cf-wrong-strict");
    let spec = user_spec(&rig, AMPLE_SECS);
    let old = without(&found(&rig, &spec), &NEW_FIELDS);
    // The prepare, three reruns and the replay; then the second prepare and its run.
    rig.modes(&[CLEAN, FAILS, FAILS, FAILS, FAILS, CLEAN, WRONG, FAILS]);
    let checks = confirm(&rig, &spec, &old, strict());
    let verify = of(&checks, CheckKind::StrictVerify);
    assert_eq!(verify.status, CheckStatus::Pass, "{verify:#?}");
    assert_eq!(verify.detail["second_go"], ONCE_MORE);

    rig.forget_calls();
    rig.modes(&[CLEAN, FAILS, FAILS, FAILS, FAILS, CLEAN, WRONG, WRONG]);
    let checks = confirm(&rig, &spec, &old, strict());
    let verify = of(&checks, CheckKind::StrictVerify);
    assert_eq!(verify.status, CheckStatus::Inconclusive, "{verify:#?}");
    assert_eq!(verify.detail["second_go"], ONCE_MORE);
}

#[test]
fn both_goes_have_the_same_branch_limit_and_count_in_the_time() {
    let mut rig = known("cf-wrong-limits");
    rig.host.max_trial_secs = 2 * AMPLE_SECS;
    let spec = user_spec(&rig, 2 * AMPLE_SECS);
    let bundle = found(&rig, &spec);
    rig.modes(&[CLEAN, WRONG, FAILS]);
    replay(&rig, &spec, &bundle, false);
    let limits: Vec<String> = rig
        .start_words()
        .iter()
        .skip(1)
        .map(|words| {
            let limit = |w: &&String| w.contains("deterministic.max_branches=");
            words.iter().find(limit).unwrap().clone()
        })
        .collect();
    assert_eq!(limits.len(), 2);
    assert_eq!(limits[0], limits[1]);

    // The first go uses up the time of the whole confirmation: there is no second. The time counts from before the machine is made
    // ready, so a slow machine may have used it up before the first go: that shows nothing, and more time is given. The guest
    // always works for longer than the whole time.
    let rerun = [1, 4, 16, 64]
        .into_iter()
        .map(|secs| a_first_go_longer_than(secs, &rig, &spec, &bundle))
        .find(|rerun| rerun.status != CheckStatus::Skipped)
        .expect("the machine was not ready within 64 s");
    assert_eq!(rerun.status, CheckStatus::Inconclusive, "{rerun:#?}");
    assert!(!rerun.detail.contains_key("second_go"), "{rerun:#?}");
    assert_eq!(starts(&rig), 2);
    let why = &rerun.detail["inconclusive"];
    assert!(why.contains("did not stop at the count"), "{why}");
}

/// The rerun of a confirmation that may take `secs`, whose first go takes longer and does not stop where it was told to.
fn a_first_go_longer_than(secs: u64, rig: &Rig, spec: &TargetSpec, bundle: &Bundle) -> CheckResult {
    let first = format!("user guest_ms={} wrong_stop", secs * 1000 + 200);
    rig.forget_calls();
    rig.modes(&[CLEAN, &first, FAILS]);
    let req = ConfirmRequest {
        wall_secs: Some(secs),
        ..ConfirmRequest::default()
    };
    let checks = confirm(rig, spec, bundle, req);
    let rerun = of(&checks, CheckKind::SameSeedRerun);
    if rerun.status == CheckStatus::Skipped {
        assert!(said(rerun).contains("wall budget"), "{rerun:#?}");
    }
    rerun.clone()
}

#[test]
fn a_stop_or_a_fixed_session_name_leaves_no_second_go() {
    let mut rig = known("cf-wrong-stop");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    rig.modes(&[CLEAN, WRONG, FAILS]);
    let mut asked = false;
    let checks = backend(&rig)
        .confirm(
            &spec,
            None,
            &bundle,
            &ConfirmRequest::default(),
            &mut |p: Progress| {
                asked |= p.message.contains("once more");
                !p.message.contains("once more")
            },
        )
        .unwrap();
    assert!(asked, "the caller is asked before the second go");
    assert_eq!(starts(&rig), 2);
    let rerun = of(&checks, CheckKind::SameSeedRerun);
    assert_eq!(rerun.detail["stopped"], "cancelled");
    assert!(!rerun.detail.contains_key("second_go"), "{rerun:#?}");

    rig.forget_calls();
    rig.host.session_stamp = Some(Stamp::parse("20261201T0540Z").unwrap());
    let out = replay(&rig, &spec, &bundle, false);
    assert!(out.inconclusive.is_some() && out.warnings.is_empty());
    assert_eq!(starts(&rig), 2);
}

#[test]
fn a_confirmation_whose_every_run_stopped_at_a_wrong_count_leaves_the_findings_own_save() {
    let mut rig = known("cf-wrong-kept");
    rig.host.keep_saves = 2;
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    // Three reruns of two goes each from the kept save, then the replay.
    rig.modes(&[WRONG, WRONG, WRONG, WRONG, WRONG, WRONG, CLEAN, FAILS]);
    let b = backend(&rig);
    let checks = confirm_on(&b, &spec, None, &bundle, ConfirmRequest::default()).unwrap();
    let rerun = of(&checks, CheckKind::SameSeedRerun);
    assert_eq!(rerun.counts.inconclusive, 3, "{rerun:#?}");
    assert!(
        !b.notices().iter().any(|l| l.contains("removed")),
        "{:?}",
        b.notices()
    );
    rig.forget_calls();
    rig.modes(&[FAILS, FAILS, FAILS, CLEAN, FAILS]);
    let checks = confirm(&rig, &spec, &bundle, ConfirmRequest::default());
    let rerun = of(&checks, CheckKind::SameSeedRerun);
    assert_eq!(rerun.detail["save"], "recorded", "{rerun:#?}");
    assert_eq!(finding_status(&checks), FindingStatus::Confirmed);
}

#[test]
fn a_confirmation_reruns_from_one_fresh_start_and_replays_from_it() {
    let rig = known("cf-default");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    let checks = confirm(&rig, &spec, &bundle, ConfirmRequest::default());
    let kinds: Vec<_> = checks.iter().map(|c| c.kind).collect();
    assert_eq!(kinds, [CheckKind::SameSeedRerun, CheckKind::BundleReplay]);
    assert!(
        checks.iter().all(|c| c.status == CheckStatus::Pass),
        "{checks:#?}"
    );
    assert_eq!(finding_status(&checks), FindingStatus::Confirmed);
    assert!(environment_pinned(&checks), "{checks:#?}");
    for check in &checks {
        assert_eq!(check.environment["host.cpu_model"], "A CPU");
        assert!(check.environment.keys().all(|name| is_known_field(name)));
        assert_eq!(check.detail["input_id"].len(), 64);
    }
    let rerun = of(&checks, CheckKind::SameSeedRerun);
    assert_eq!(rerun.counts.passed, 3);
    assert_eq!(rerun.detail["save"], "fresh");
    assert_eq!(rerun.detail["prepare"], "same");
    assert_eq!(
        (prepares(&rig), starts(&rig)),
        (1, 5),
        "one start, 3 reruns, 1 replay"
    );
    let mut names = rig.starts();
    names
        .iter_mut()
        .for_each(|l| *l = l.split(' ').next().unwrap().to_string());
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 5, "no VM name is used twice");
    assert!(rig.left("kern").is_empty() && rig.vm_nodes().is_empty());
}

#[test]
fn the_reruns_start_from_the_findings_own_save_when_it_was_kept() {
    let mut rig = known("cf-kept");
    rig.host.keep_saves = 2;
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    let checks = confirm(&rig, &spec, &bundle, ConfirmRequest::default());
    assert_eq!(
        finding_status(&checks),
        FindingStatus::Confirmed,
        "{checks:#?}"
    );
    assert_eq!(
        of(&checks, CheckKind::SameSeedRerun).detail["save"],
        "recorded"
    );
    let started = rig.starts();
    assert_eq!(started.len(), 5, "{started:?}");
    let fresh = started.iter().position(|l| l.contains("_r01 "));
    assert_eq!(
        fresh,
        Some(3),
        "3 reruns, then the fresh prepare, then its seed: {started:?}"
    );
}

#[test]
fn a_kept_save_that_is_not_the_findings_own_is_not_called_it() {
    let mut rig = known("cf-kept-other");
    rig.host.keep_saves = 2;
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    let hashes = bundle.params["checkpoint_sha256"].clone();
    let other = bundle.clone().with_param(
        "checkpoint_sha256",
        hashes.replace(
            &hashes[..4],
            if hashes.starts_with("0000") {
                "1111"
            } else {
                "0000"
            },
        ),
    );
    let checks = confirm(&rig, &spec, &other, ConfirmRequest::default());
    assert_eq!(
        of(&checks, CheckKind::SameSeedRerun).detail["save"],
        "fresh"
    );
}

#[test]
fn a_strict_verify_starts_no_more_vms_and_passes_when_every_end_is_the_recorded_one() {
    let rig = known("cf-strict");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    let checks = confirm(&rig, &spec, &bundle, strict());
    assert_eq!(
        finding_status(&checks),
        FindingStatus::Verified,
        "{checks:#?}"
    );
    assert_eq!((prepares(&rig), starts(&rig)), (1, 5));
    // The store takes hashes without the `0x` of the log.
    let kept = &of(&checks, CheckKind::StrictVerify).artefacts;
    assert_eq!(kept.len(), 2);
    assert!(kept
        .iter()
        .all(|a| a.bytes().all(|b| b.is_ascii_hexdigit())));
}

#[test]
fn a_strict_verify_fails_on_registers_memory_branches_and_output_and_only_notes_devices() {
    for (word, named) in [
        ("final_regs=00000000000000aa", "registers"),
        ("final_mem=00000000000000aa", "memory"),
        ("branches=7", "branches"),
    ] {
        let rig = known("cf-strict-differs");
        let spec = user_spec(&rig, AMPLE_SECS);
        let bundle = found(&rig, &spec);
        let odd = format!("{FAILS} {word}");
        rig.modes(&[FAILS, FAILS, &odd, FAILS]);
        let checks = confirm(&rig, &spec, &bundle, strict());
        let check = of(&checks, CheckKind::StrictVerify);
        assert_eq!(check.status, CheckStatus::Fail, "{word}: {check:?}");
        assert!(check.detail["differs"].contains(named), "{word}: {check:?}");
        assert_eq!(finding_status(&checks), FindingStatus::Confirmed);
    }
    let rig = known("cf-strict-devices");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    rig.modes(&[
        FAILS,
        FAILS,
        "user exit=3 final_devices=00000000000000aa",
        FAILS,
    ]);
    let checks = confirm(&rig, &spec, &bundle, strict());
    let check = of(&checks, CheckKind::StrictVerify);
    assert_eq!(check.status, CheckStatus::Pass, "{check:?}");
    assert!(check.detail["devices"].contains("differ"), "{check:?}");

    let rig = known("cf-strict-output");
    let spec = user_spec(&rig, AMPLE_SECS);
    rig.events(&["O one"]);
    let bundle = found(&rig, &spec);
    rig.events(&["O two"]);
    let checks = confirm(&rig, &spec, &bundle, strict());
    let check = of(&checks, CheckKind::StrictVerify);
    assert_eq!(check.status, CheckStatus::Fail, "{check:?}");
    assert!(check.detail["differs"].contains("output"), "{check:?}");
}

#[test]
fn a_new_start_that_is_not_the_recorded_one_and_still_fails_is_said_and_is_not_verified() {
    let rig = known("cf-start-hit");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    ctl(&rig, &["checkpoint=memory_differs"]);
    let checks = confirm(&rig, &spec, &bundle, strict());
    let check = of(&checks, CheckKind::BundleReplay);
    assert_eq!(check.status, CheckStatus::Pass, "{check:?}");
    assert_eq!(check.detail["prepare"], "differs");
    let text = said(check);
    assert!(
        text.contains(NOT_THE_START) && text.contains("fails the same way from it"),
        "{text}"
    );
    assert_eq!(
        of(&checks, CheckKind::StrictVerify).status,
        CheckStatus::Fail
    );
    rig.forget_calls();
    let out = replay(&rig, &spec, &bundle, false);
    assert!(out.reproduced);
    assert!(
        out.warnings.iter().any(|w| w.contains(NOT_THE_START)),
        "{out:?}"
    );
}

#[test]
fn a_new_start_that_is_not_the_recorded_one_and_does_not_fail_shows_nothing() {
    let rig = known("cf-start-miss");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    ctl(&rig, &["checkpoint=memory_differs"]);
    rig.modes(&[CLEAN]);
    let checks = confirm(&rig, &spec, &bundle, ConfirmRequest::default());
    for check in &checks {
        assert_eq!(check.status, CheckStatus::Inconclusive, "{check:?}");
        let text = said(check);
        assert!(text.contains(NOT_THE_START), "{text}");
        assert!(
            text.contains("does not show that the finding was wrong or is fixed"),
            "{text}"
        );
    }
    assert_eq!(finding_status(&checks), FindingStatus::Candidate);
    rig.forget_calls();
    let out = replay(&rig, &spec, &bundle, false);
    assert!(!out.reproduced);
    assert!(
        out.inconclusive
            .as_ref()
            .is_some_and(|t| t.contains(NOT_THE_START)),
        "{out:?}"
    );
}

/// The control: the same machine and another program.
fn fixed(rig: &Rig) -> TargetSpec {
    let mut spec = user_spec(rig, AMPLE_SECS);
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
fn the_control_has_a_start_of_its_own_and_is_clean_at_the_seed_as_often_as_the_reruns() {
    let rig = known("cf-control");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    rig.modes(&[FAILS, FAILS, FAILS, FAILS, FAILS, CLEAN]);
    let checks = confirm_on(
        &backend(&rig),
        &spec,
        Some(&fixed(&rig)),
        &bundle,
        with_control(),
    )
    .unwrap();
    let control = of(&checks, CheckKind::FixedControl);
    assert_eq!(control.status, CheckStatus::Pass, "{control:?}");
    assert_eq!(control.counts.passed, 3);
    assert_eq!(control.detail["control_target"], "fixed");
    assert!(control.detail["note"].contains("does not fail at this seed"));
    assert_eq!((prepares(&rig), starts(&rig)), (2, 9));
    assert_eq!(finding_status(&checks), FindingStatus::Confirmed);
}

#[test]
fn a_control_that_fails_is_said_and_one_with_other_settings_is_not_run() {
    let rig = known("cf-control-bad");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    let b = backend(&rig);
    let checks = confirm_on(&b, &spec, Some(&fixed(&rig)), &bundle, with_control()).unwrap();
    assert_eq!(finding_status(&checks), FindingStatus::ControlFailed);
    rig.forget_calls();
    let mut other = fixed(&rig);
    if let TargetKind::Process { memory_mib, .. } = &mut other.kind {
        *memory_mib = Some(512);
    }
    let checks = confirm_on(&b, &spec, Some(&other), &bundle, with_control()).unwrap();
    let control = of(&checks, CheckKind::FixedControl);
    assert_eq!(control.status, CheckStatus::Inconclusive, "{control:?}");
    assert!(
        control.detail["inconclusive"].contains("not a control"),
        "{control:?}"
    );
    assert_eq!(prepares(&rig), 1, "the control was not started");
}

#[test]
fn the_same_program_with_another_value_of_branch_points_is_not_run_as_the_control() {
    let rig = known("cf-control-points");
    std::fs::write(
        &rig.host.initrd,
        b"HS_SEED_READ HS_READY_FILE HS_BRANCH end",
    )
    .unwrap();
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    // Were it run as the control, it would pass.
    rig.modes(&[CLEAN, FAILS, FAILS, FAILS, FAILS, CLEAN]);
    let mut other = spec.clone();
    other.name = "fixed".into();
    if let TargetKind::Process { branch_points, .. } = &mut other.kind {
        *branch_points = true;
    }
    let checks = confirm_on(&backend(&rig), &spec, Some(&other), &bundle, with_control()).unwrap();
    let control = of(&checks, CheckKind::FixedControl);
    assert_eq!(control.status, CheckStatus::Inconclusive, "{control:?}");
    let why = &control.detail["inconclusive"];
    assert!(
        why.contains("`branch_points`") && why.contains("not a control"),
        "{why}"
    );
    assert_eq!(prepares(&rig), 1, "the control was not started");
}

#[test]
fn a_changed_program_is_refused_before_any_vm_whatever_is_allowed() {
    let rig = known("cf-changed");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    std::fs::write(rig.root.join("rootfs/bin/extra"), b"new").unwrap();
    for allow in [false, true] {
        let b = backend(&rig);
        let req = ConfirmRequest {
            allow_environment_change: allow,
            ..ConfirmRequest::default()
        };
        for text in [
            try_replay(&b, &spec, &bundle, allow)
                .unwrap_err()
                .to_string(),
            confirm_on(&b, &spec, None, &bundle, req)
                .unwrap_err()
                .to_string(),
        ] {
            assert!(text.contains("the program's files"), "{text}");
            assert!(text.contains("--control"), "{text}");
        }
    }
    assert_eq!(starts(&rig), 0);
}

#[test]
fn every_part_of_the_program_and_its_machine_is_refused_when_it_changed() {
    type Change = fn(&Rig, &mut TargetSpec);
    fn process(spec: &mut TargetSpec, f: impl FnOnce(&mut TargetKind)) {
        f(&mut spec.kind);
    }
    let changes: [(&str, Change); 6] = [
        ("command", |_, s| {
            process(s, |k| {
                if let TargetKind::Process { command, .. } = k {
                    command.push("--more".into());
                }
            })
        }),
        ("environment", |_, s| {
            process(s, |k| {
                if let TargetKind::Process { env, .. } = k {
                    env.insert("K".into(), "w".into());
                }
            })
        }),
        ("memory", |_, s| {
            process(s, |k| {
                if let TargetKind::Process { memory_mib, .. } = k {
                    *memory_mib = Some(512);
                }
            })
        }),
        ("branch limit", |_, s| {
            process(s, |k| {
                if let TargetKind::Process { branch_limit, .. } = k {
                    *branch_limit = Some(3_000_000_000);
                }
            })
        }),
        ("saved at", |rig, s| {
            std::fs::write(&rig.host.initrd, b"HS_SEED_READ HS_READY_FILE").unwrap();
            process(s, |k| {
                if let TargetKind::Process { checkpoint_at, .. } = k {
                    *checkpoint_at = Some(CheckpointAt::Ready);
                }
            })
        }),
        ("guest kernel", |rig, _| {
            std::fs::write(&rig.host.kernel, b"another").unwrap();
        }),
    ];
    for (named, change) in changes {
        let rig = known("cf-parts");
        let mut spec = user_spec(&rig, AMPLE_SECS);
        let bundle = found(&rig, &spec);
        change(&rig, &mut spec);
        let text = try_replay(&backend(&rig), &spec, &bundle, true)
            .unwrap_err()
            .to_string();
        assert!(text.contains(named), "{named}: {text}");
        assert_eq!(starts(&rig), 0, "{named}");
    }
}

#[test]
fn a_changed_host_is_refused_and_runs_when_it_is_allowed() {
    type Change = fn(&Rig);
    let changes: [(&str, Change); 4] = [
        ("CPU", |r| sysctl_says(r, "hw.model", "Another CPU")),
        ("release", |r| sysctl_says(r, "kern.osrelease", "16.0")),
        ("module", |r| {
            std::fs::write(r.root.join("vmm.ko"), b"another").unwrap();
        }),
        ("library", |r| {
            std::fs::write(r.host.lib_dir.join("libnew.so"), b"new").unwrap();
        }),
    ];
    for (named, change) in changes {
        let rig = known("cf-host");
        let spec = user_spec(&rig, AMPLE_SECS);
        let bundle = found(&rig, &spec);
        change(&rig);
        let b = backend(&rig);
        let refused = try_replay(&b, &spec, &bundle, false).unwrap_err();
        assert!(
            matches!(refused, EngineError::EnvironmentMismatch(_)),
            "{refused}"
        );
        assert!(refused.to_string().contains(named), "{named}: {refused}");
        assert!(refused.to_string().contains("--allow-environment-change"));
        assert!(matches!(
            confirm_on(&b, &spec, None, &bundle, ConfirmRequest::default()),
            Err(EngineError::EnvironmentMismatch(_))
        ));
        assert_eq!(starts(&rig), 0, "{named}");
        let out = replay(&rig, &spec, &bundle, true);
        assert!(
            out.reproduced && out.environment_changed,
            "{named}: {out:?}"
        );
        assert!(out.warnings.iter().any(|w| w.contains(named)), "{out:?}");
        rig.forget_calls();
        rig.modes(&[CLEAN]);
        let req = ConfirmRequest {
            allow_environment_change: true,
            ..ConfirmRequest::default()
        };
        let checks = confirm(&rig, &spec, &bundle, req);
        assert!(!environment_pinned(&checks));
        for check in &checks {
            assert_eq!(
                check.status,
                CheckStatus::Inconclusive,
                "{named}: {check:?}"
            );
            assert_eq!(check.detail["environment_changed"], "true");
            assert!(said(check).contains("environment differs"), "{check:?}");
        }
    }
}

#[test]
fn another_build_of_hairspring_is_a_changed_host() {
    let rig = known("cf-build");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    let newer = DhyveBackend::with_settings(rig.host.clone(), quick(), tiny_bounds())
        .with_build("build two");
    let text = try_replay(&newer, &spec, &bundle, false)
        .unwrap_err()
        .to_string();
    assert!(text.contains("the build of Hairspring changed"), "{text}");
    assert!(try_replay(&newer, &spec, &bundle, true).unwrap().reproduced);
}

#[test]
fn a_host_that_was_not_wholly_known_is_not_pinned() {
    let rig = known("cf-unknown");
    rig.ctl(&["x=1"]);
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    let checks = confirm(&rig, &spec, &bundle, ConfirmRequest::default());
    assert_eq!(
        finding_status(&checks),
        FindingStatus::Confirmed,
        "{checks:#?}"
    );
    assert!(!environment_pinned(&checks));
    rig.forget_calls();
    rig.modes(&[CLEAN]);
    let checks = confirm(&rig, &spec, &bundle, ConfirmRequest::default());
    assert_eq!(
        finding_status(&checks),
        FindingStatus::Candidate,
        "{checks:#?}"
    );
}

#[test]
fn an_older_bundle_is_replayed_and_what_it_does_not_hold_is_said() {
    let rig = known("cf-old");
    let spec = user_spec(&rig, AMPLE_SECS);
    let old = without(&found(&rig, &spec), &NEW_FIELDS);
    let out = replay(&rig, &spec, &old, false);
    assert!(out.reproduced, "{out:?}");
    assert!(out.warnings.iter().any(|w| w.contains("older")), "{out:?}");
    rig.forget_calls();
    let checks = confirm(&rig, &spec, &old, strict());
    assert_eq!(
        finding_status(&checks),
        FindingStatus::Verified,
        "{checks:#?}"
    );
    assert!(said(of(&checks, CheckKind::BundleReplay)).contains("older"));
    assert_eq!(
        prepares(&rig),
        2,
        "the strict verify has a second fresh prepare"
    );
}

#[test]
fn a_bundle_that_does_not_name_its_input_is_refused() {
    let rig = known("cf-no-input");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = without(&found(&rig, &spec), &["input_id"]);
    let text = try_replay(&backend(&rig), &spec, &bundle, true)
        .unwrap_err()
        .to_string();
    assert!(text.contains("does not say what it ran"), "{text}");
    assert_eq!(starts(&rig), 0);
}

#[test]
fn a_prepare_that_fails_is_an_error_of_the_host_and_never_a_miss() {
    let rig = known("cf-no-prepare");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    rig.modes(&["user drop_before_ready"]);
    assert!(try_replay(&backend(&rig), &spec, &bundle, false).is_err());
    rig.forget_calls();
    let checks = confirm(&rig, &spec, &bundle, strict());
    assert!(
        checks.iter().all(|c| c.status == CheckStatus::Inconclusive),
        "{checks:#?}"
    );
    assert_eq!(prepares(&rig), 1, "it is not tried again for each check");
    assert!(rig.vm_nodes().is_empty() && rig.left("kern").is_empty());
}

/// A prepare can last minutes, so a stop must be heard in it, not only after it.
#[test]
fn a_stop_in_a_prepare_ends_it_at_once_and_leaves_nothing_behind() {
    let rig = known("cf-stop-prepare");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    rig.modes(&["user no_ready"]);
    rig.forget_calls();
    let mut stop_in_the_prepare = |p: Progress| !p.message.contains(" s so far");
    let checks = backend(&rig)
        .confirm(&spec, None, &bundle, &strict(), &mut stop_in_the_prepare)
        .unwrap();
    for check in &checks {
        assert_eq!(check.status, CheckStatus::Skipped, "{check:?}");
        assert_eq!(check.detail["skipped"], "cancelled", "{check:?}");
    }
    assert_eq!(starts(&rig), 1, "nothing is started after the prepare");
    assert!(rig.vm_nodes().is_empty() && rig.left("kern").is_empty());
}

/// A prepare tells its caller something every few seconds, so a stop can come after the last word and before the first seed.
#[test]
fn a_stop_at_the_end_of_a_prepare_starts_no_seed() {
    let rig = known("cf-stop-ready");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    let mut stop_when_ready = |p: Progress| !p.message.contains("is ready");
    let checks = backend(&rig)
        .confirm(&spec, None, &bundle, &strict(), &mut stop_when_ready)
        .unwrap();
    assert!(checks.iter().all(|c| c.status == CheckStatus::Skipped));
    assert_eq!(starts(&rig), 1, "the prepare and nothing more");
    assert!(rig.vm_nodes().is_empty() && rig.left("kern").is_empty());
}

#[test]
fn a_stop_leaves_the_rest_skipped_and_nothing_behind() {
    let rig = known("cf-stop");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    let mut seen = 0;
    let mut stop_in_the_reruns = |p: Progress| {
        seen += u32::from(p.message.starts_with("rerun"));
        seen < 2
    };
    let checks = backend(&rig)
        .confirm(&spec, None, &bundle, &strict(), &mut stop_in_the_reruns)
        .unwrap();
    let rerun = of(&checks, CheckKind::SameSeedRerun);
    assert_eq!(rerun.status, CheckStatus::Inconclusive, "{rerun:?}");
    assert_eq!(rerun.detail["stopped"], "cancelled");
    for kind in [CheckKind::BundleReplay, CheckKind::StrictVerify] {
        assert_eq!(of(&checks, kind).status, CheckStatus::Skipped);
    }
    assert!(rig.vm_nodes().is_empty() && rig.left("kern").is_empty());
}

#[test]
fn a_stop_before_the_first_vm_starts_none() {
    let rig = known("cf-stop-early");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    let checks = backend(&rig)
        .confirm(&spec, None, &bundle, &strict(), &mut |_| false)
        .unwrap();
    assert_eq!(checks.len(), 3);
    assert!(
        checks.iter().all(|c| c.status == CheckStatus::Skipped),
        "{checks:#?}"
    );
    assert_eq!(starts(&rig), 0);
}

#[test]
fn a_used_up_wall_budget_skips_what_did_not_fit() {
    let rig = known("cf-wall");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    rig.modes(&["user slow_start=1200", FAILS]);
    let req = ConfirmRequest {
        wall_secs: Some(1),
        ..ConfirmRequest::default()
    };
    let checks = confirm(&rig, &spec, &bundle, req);
    assert!(
        checks.iter().all(|c| c.status == CheckStatus::Skipped),
        "{checks:#?}"
    );
    assert!(said(&checks[0]).contains("wall budget"), "{:?}", checks[0]);
    assert!(rig.left("kern").is_empty());
}

#[test]
fn a_program_saved_once_it_is_ready_is_replayed_the_same_way() {
    let rig = known("cf-ready");
    std::fs::write(&rig.host.initrd, b"HS_SEED_READ HS_READY_FILE").unwrap();
    let mut spec = user_spec(&rig, AMPLE_SECS);
    if let TargetKind::Process { checkpoint_at, .. } = &mut spec.kind {
        *checkpoint_at = Some(CheckpointAt::Ready);
    }
    let bundle = found(&rig, &spec);
    let checks = confirm(&rig, &spec, &bundle, strict());
    assert_eq!(
        finding_status(&checks),
        FindingStatus::Verified,
        "{checks:#?}"
    );
}

#[test]
fn it_says_that_it_can_and_how_long_a_confirmation_may_take() {
    let info = DhyveBackend::new().info();
    assert!(info.capabilities.replay && info.capabilities.confirm);
    assert!(info.capabilities.strict_verify);
    assert_eq!(info.limits.default_confirm_seconds, Some(1_800));
    assert_eq!(info.limits.max_confirm_seconds, Some(7_200));
}

#[test]
fn a_kept_save_that_the_reruns_used_is_still_there_after_them() {
    let mut rig = known("cf-kept-stays");
    rig.host.keep_saves = 2;
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    confirm(&rig, &spec, &bundle, ConfirmRequest::default());
    rig.forget_calls();
    let again = confirm(&rig, &spec, &bundle, ConfirmRequest::default());
    assert_eq!(
        of(&again, CheckKind::SameSeedRerun).detail["save"],
        "recorded"
    );
}

/// Each new field gone on its own: such a bundle is not an older one, and nothing says how its run ended.
#[test]
fn a_bundle_that_lacks_a_part_of_how_it_ended_is_damaged_and_refused() {
    let rig = known("cf-damaged");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    let mut damaged: Vec<(&str, Bundle)> = NEW_FIELDS
        .iter()
        .filter(|name| **name != "exit_code")
        .map(|name| (*name, without(&bundle, &[name])))
        .collect();
    for (name, value) in [
        ("prepare_seed", "x"),
        ("trial_timeout_secs", ""),
        ("failure_kind", "pass"),
    ] {
        let mut changed = bundle.clone();
        changed.params.insert(name.into(), value.into());
        damaged.push((name, changed));
    }
    for (name, bad) in damaged {
        for e in [
            try_replay(&backend(&rig), &spec, &bad, true).unwrap_err(),
            confirm_on(&backend(&rig), &spec, None, &bad, strict()).unwrap_err(),
        ] {
            assert!(matches!(e, EngineError::InvalidRequest(_)), "{name}: {e}");
            let text = e.to_string();
            assert!(text.contains("damaged") && text.contains(name), "{text}");
        }
    }
    assert_eq!(starts(&rig), 0);
}

#[test]
fn the_reruns_of_an_older_bundle_are_compared_with_the_first_of_them() {
    let rig = known("cf-older-differ");
    let spec = user_spec(&rig, AMPLE_SECS);
    let old = without(&found(&rig, &spec), &NEW_FIELDS);
    rig.modes(&[
        CLEAN,
        "user exit=3",
        "user exit=4",
        "user exit=5",
        "user exit=6",
    ]);
    let checks = confirm(&rig, &spec, &old, ConfirmRequest::default());
    let rerun = of(&checks, CheckKind::SameSeedRerun);
    assert_eq!(rerun.status, CheckStatus::Inconclusive, "{rerun:?}");
    assert_eq!((rerun.counts.passed, rerun.counts.inconclusive), (1, 2));
    assert!(said(rerun).contains("first rerun"), "{rerun:?}");
    let replayed = of(&checks, CheckKind::BundleReplay);
    assert_eq!(replayed.status, CheckStatus::Inconclusive, "{replayed:?}");
    assert_eq!(finding_status(&checks), FindingStatus::Candidate);
}

#[test]
fn a_control_that_is_the_same_program_is_no_control_and_starts_nothing() {
    let rig = known("cf-same-control");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    let mut same = spec.clone();
    same.name = "fixed".into();
    let checks = confirm_on(&backend(&rig), &spec, Some(&same), &bundle, with_control()).unwrap();
    let control = of(&checks, CheckKind::FixedControl);
    assert_eq!(control.status, CheckStatus::Inconclusive, "{control:?}");
    assert!(said(control).contains("the same program"), "{control:?}");
    assert_eq!((prepares(&rig), starts(&rig)), (1, 5));
}

/// `spec` started in another directory than the target.
fn moved(mut spec: TargetSpec) -> TargetSpec {
    spec.name = "fixed".into();
    if let TargetKind::Process { cwd, .. } = &mut spec.kind {
        *cwd = Some("/elsewhere".into());
    }
    spec
}

#[test]
fn a_control_that_differs_only_in_its_directory_is_the_same_program_and_starts_nothing() {
    let rig = known("cf-same-cwd");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    // Were it run as the control, it would pass.
    rig.modes(&[CLEAN, FAILS, FAILS, FAILS, FAILS, CLEAN]);
    let same = moved(spec.clone());
    let checks = confirm_on(&backend(&rig), &spec, Some(&same), &bundle, with_control()).unwrap();
    let control = of(&checks, CheckKind::FixedControl);
    assert_eq!(control.status, CheckStatus::Inconclusive, "{control:?}");
    let why = said(control);
    assert!(
        why.contains("the same program") && why.contains("full path in `command`"),
        "{why}"
    );
    assert_eq!((prepares(&rig), starts(&rig)), (1, 5));
}

#[test]
fn a_fixed_program_in_another_directory_is_run_as_the_control() {
    let rig = known("cf-fixed-cwd");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    rig.modes(&[CLEAN, FAILS, FAILS, FAILS, FAILS, CLEAN]);
    let fixed = moved(fixed(&rig));
    let checks = confirm_on(&backend(&rig), &spec, Some(&fixed), &bundle, with_control()).unwrap();
    let control = of(&checks, CheckKind::FixedControl);
    assert_eq!(control.status, CheckStatus::Pass, "{control:?}");
    assert_eq!((prepares(&rig), starts(&rig)), (2, 9));
}

#[test]
fn a_control_with_a_fixed_session_name_is_refused_before_anything_starts() {
    let rig = known("cf-stamp");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    let mut host = rig.host.clone();
    host.session_stamp = Some(Stamp::parse("20261201T0540Z").unwrap());
    let b = DhyveBackend::with_settings(host, quick(), tiny_bounds()).with_build("build one");
    let e = confirm_on(&b, &spec, Some(&fixed(&rig)), &bundle, with_control()).unwrap_err();
    assert!(e.to_string().contains("HAIRSPRING_DHYVE_STAMP"), "{e}");
    assert_eq!(starts(&rig), 0);
}

#[test]
fn a_bundle_without_the_hash_of_its_save_is_not_said_to_have_another_start() {
    let rig = known("cf-no-hash");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = without(&found(&rig, &spec), &["checkpoint_sha256"]);
    let checks = confirm(&rig, &spec, &bundle, strict());
    let rerun = of(&checks, CheckKind::SameSeedRerun);
    assert_eq!(rerun.status, CheckStatus::Pass, "{rerun:?}");
    assert_eq!(rerun.detail["prepare"], "not known");
    assert!(
        !format!("{checks:?}").contains(NOT_THE_START),
        "{checks:#?}"
    );
    let strict = of(&checks, CheckKind::StrictVerify);
    assert_eq!(strict.status, CheckStatus::Inconclusive, "{strict:?}");
    rig.modes(&[CLEAN]);
    let out = replay(&rig, &spec, &bundle, false);
    let why = out.inconclusive.as_deref().unwrap_or_default();
    assert!(why.contains("not known"), "{out:?}");
}

/// The service takes no failed check that counts no failed run.
#[test]
fn a_strict_verify_that_fails_counts_one_failure() {
    let rig = known("cf-strict-count");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    let count = |checks: &[CheckResult]| {
        let c = of(checks, CheckKind::StrictVerify);
        (c.status, c.counts.passed, c.counts.failed)
    };
    let checks = confirm(&rig, &spec, &bundle, strict());
    assert_eq!(count(&checks), (CheckStatus::Pass, 1, 0));
    ctl(&rig, &["checkpoint=memory_differs"]);
    let checks = confirm(&rig, &spec, &bundle, strict());
    assert_eq!(count(&checks), (CheckStatus::Fail, 0, 1));
}

#[test]
fn what_a_bundle_says_of_its_host_is_cut_and_cleaned_before_it_is_shown() {
    let rig = known("cf-long-host");
    let spec = user_spec(&rig, AMPLE_SECS);
    let mut bundle = found(&rig, &spec);
    let long = format!("\u{1b}[31m{}\n", "x".repeat(100_000));
    bundle.params.insert("cpu_model".into(), long.clone());
    bundle.params.insert("os_release".into(), long);
    let refused = try_replay(&backend(&rig), &spec, &bundle, false).unwrap_err();
    let warned = replay(&rig, &spec, &bundle, true).warnings.join(" ");
    for text in [refused.to_string(), warned] {
        assert!(text.contains("the CPU is"), "{text:.200}");
        assert!(text.len() < 1_500, "{} bytes", text.len());
        assert!(!text.contains(char::is_control), "{text:?}");
    }
}

/// `spec` saved at `ready`, with a guest image that can do it.
fn at_ready(rig: &Rig, mut spec: TargetSpec) -> TargetSpec {
    std::fs::write(
        rig.root.join("img/initrd"),
        b"busybox HS_SEED_READ init HS_READY_FILE end",
    )
    .unwrap();
    if let TargetKind::Process { checkpoint_at, .. } = &mut spec.kind {
        *checkpoint_at = Some(CheckpointAt::Ready);
    }
    spec
}

/// Saved at `ready`, a program that never opens the seed's file runs one way for every seed: that it does not fail says nothing.
#[test]
fn a_control_saved_at_ready_that_never_took_its_seed_shows_nothing() {
    let rig = known("cf-ready-control");
    let (spec, control) = (
        at_ready(&rig, user_spec(&rig, AMPLE_SECS)),
        at_ready(&rig, fixed(&rig)),
    );
    let bundle = found(&rig, &spec);
    for (seed_line, status) in [
        ("seed_read=0", CheckStatus::Inconclusive),
        ("no_seed_read_line", CheckStatus::Inconclusive),
        ("seed_read=1", CheckStatus::Pass),
    ] {
        rig.forget_calls();
        let clean = format!("user {seed_line}");
        rig.modes(&[FAILS, FAILS, FAILS, FAILS, FAILS, &clean]);
        let checks = confirm_on(
            &backend(&rig),
            &spec,
            Some(&control),
            &bundle,
            with_control(),
        )
        .unwrap();
        let control = of(&checks, CheckKind::FixedControl);
        assert_eq!(control.status, status, "{seed_line}: {control:?}");
        assert_eq!(
            said(control).contains("never picked up its seed"),
            status != CheckStatus::Pass,
            "{control:?}"
        );
    }
}

/// The names of a save's files and of the copy of the guest's memory, wherever they are in the state directory. The small files
/// of a failed prepare, its logs and registers, are kept to look at.
fn save_files(rig: &Rig) -> Vec<String> {
    ["boot", "boot.kern", "boot.meta", "state_mem.bin"]
        .iter()
        .flat_map(|name| rig.left_named(name).into_iter().map(|_| name.to_string()))
        .collect()
}

/// A callback that says stop at a prepare's first tick, but only once `file` is there: the machine goes on meanwhile.
fn stop_once_there<'a>(
    rig: &'a Rig,
    file: &'a str,
    seen: &'a mut bool,
) -> impl FnMut(Progress) -> bool + 'a {
    move |p: Progress| {
        if !p.message.contains(" s so far") {
            return true;
        }
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !save_files(rig).iter().any(|f| f == file) && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        *seen |= save_files(rig).iter().any(|f| f == file);
        false
    }
}

/// The files of a save are as large as the guest's memory, so a stop while they are written must not leave them.
#[test]
fn a_stop_while_the_save_is_written_leaves_no_file_of_it() {
    let rig = known("cf-stop-save");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    for file in ["boot", "boot.kern", "boot.meta", "state_mem.bin"] {
        let mut seen = false;
        let checks = {
            let mut stop = stop_once_there(&rig, file, &mut seen);
            backend(&rig)
                .confirm(&spec, None, &bundle, &strict(), &mut stop)
                .unwrap()
        };
        assert!(seen, "the stop came after {file} was there");
        assert!(
            checks.iter().all(|c| c.status == CheckStatus::Skipped),
            "{file}: {checks:?}"
        );
        assert_eq!(
            save_files(&rig),
            Vec::<String>::new(),
            "a stop once {file} was there"
        );
        assert!(rig.vm_nodes().is_empty());
    }
}

/// The same for an ordinary run of a program that is saved at `ready`.
#[test]
fn a_run_stopped_while_the_save_is_written_leaves_no_file_of_it() {
    let rig = known("cf-stop-run-save");
    let spec = at_ready(&rig, user_spec(&rig, AMPLE_SECS));
    for file in ["boot", "boot.kern", "boot.meta", "state_mem.bin"] {
        let mut seen = false;
        let out = {
            let mut stop = stop_once_there(&rig, file, &mut seen);
            backend(&rig)
                .run(
                    &spec,
                    &RunRequest::new("demo", 100),
                    Budget::default(),
                    &mut stop,
                )
                .unwrap()
        };
        assert!(seen, "the stop came after {file} was there");
        assert_eq!(out.error.as_deref(), Some("cancelled"));
        assert_eq!(
            save_files(&rig),
            Vec::<String>::new(),
            "a stop once {file} was there"
        );
    }
}

/// A prepare that fails after its save was written leaves none of it, and nothing that was there before is touched.
#[test]
fn a_prepare_that_fails_after_the_save_removes_only_what_it_made() {
    let rig = known("cf-fail-save");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    let other = rig.host.state_dir.join("ckpt/another-run");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("boot.kern"), b"another run's").unwrap();
    rig.modes(&["user shutdown_exit=9"]);
    let checks = confirm(&rig, &spec, &bundle, ConfirmRequest::default());
    assert!(
        checks.iter().all(|c| c.status == CheckStatus::Inconclusive),
        "{checks:#?}"
    );
    assert_eq!(save_files(&rig), ["boot.kern"], "the other run's only");
    assert_eq!(
        std::fs::read(other.join("boot.kern")).unwrap(),
        b"another run's"
    );
}

/// The same for a file that was already in the folder this prepare saves into: it is not this prepare's to remove.
#[test]
fn a_prepare_that_fails_leaves_a_file_that_was_in_its_own_folder_before() {
    let rig = known("cf-fail-own-folder");
    let spec = user_spec(&rig, AMPLE_SECS);
    let bundle = found(&rig, &spec);
    let counter = || {
        let text = std::fs::read_to_string(rig.host.state_dir.join("stamp-counter")).unwrap();
        text.trim().parse::<u64>().unwrap()
    };
    // Which of the next numbers the prepare takes is not this test's business, so each of them has the file.
    let before = counter();
    let own: Vec<_> = (before + 1..before + 20)
        .map(|n| {
            let stamp = Stamp::from_counter(n);
            let dir = rig.host.state_dir.join("ckpt").join(stamp.as_str());
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("boot.meta"), b"there before").unwrap();
            dir.join("boot.meta")
        })
        .collect();
    rig.modes(&["user shutdown_exit=9"]);
    let checks = confirm(&rig, &spec, &bundle, ConfirmRequest::default());
    assert!(
        checks.iter().all(|c| c.status == CheckStatus::Inconclusive),
        "{checks:#?}"
    );
    assert!((before + 1..before + 20).contains(&counter()));
    for file in &own {
        assert!(file.is_file(), "{} was there before", file.display());
    }
    assert_eq!(save_files(&rig).len(), own.len(), "and no other is left");
}
