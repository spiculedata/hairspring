//! A program that is saved once it says `ready`, through the backend against the fake VM programs: what the image holds, how the
//! prepare and the trials are started, what is said when the program never gets that far, and the warning for a seed that was
//! never handed over. A target that does not ask for the mode runs exactly as before.
mod common;
use common::{quick, tiny_bounds, user_spec, Rig, AMPLE_SECS, HANG_SECS};
use hairspring_core::bundle::Bundle;
use hairspring_dhyve::host::Timings;
use hairspring_dhyve::DhyveBackend;
use hairspring_engine::backend::{Backend, Progress, RunRequest};
use hairspring_engine::config::{Budget, CheckpointAt, TargetKind, TargetSpec};
use hairspring_engine::report::{RunOutcome, RunStatus};
use hairspring_engine::trial_log::ReportedVerdict;
use std::time::{Duration, Instant};

/// What an image built with ready mode holds: the launcher's and `init`'s own text.
const READY_BASE: &[u8] = b"busybox HS_SEED_READ init HS_READY_FILE end";
/// The fake's checkpoint is taken at this branch count (395000), and the budget is the default.
const CHECKPOINT_COUNT: u64 = 395_000;
const BUDGET: u64 = 4_000_000_000;

fn ready_rig(name: &str) -> Rig {
    let rig = Rig::new(name);
    std::fs::write(rig.root.join("img/initrd"), READY_BASE).unwrap();
    rig
}

fn ready_spec(rig: &Rig, ready_timeout_secs: Option<u16>) -> TargetSpec {
    let mut spec = user_spec(rig, AMPLE_SECS);
    if let TargetKind::Process {
        checkpoint_at,
        ready_timeout_secs: timeout,
        ..
    } = &mut spec.kind
    {
        *checkpoint_at = Some(CheckpointAt::Ready);
        *timeout = ready_timeout_secs.and_then(std::num::NonZeroU16::new);
    }
    spec
}

fn run_with(
    rig: &Rig,
    spec: &TargetSpec,
    request: RunRequest,
    trials: u64,
    progress: &mut dyn FnMut(Progress) -> bool,
) -> RunOutcome {
    DhyveBackend::with_settings(rig.host.clone(), quick(), tiny_bounds())
        .run(
            spec,
            &request,
            Budget {
                max_trials: trials,
                ..Budget::default()
            },
            progress,
        )
        .unwrap()
}

fn run(rig: &Rig, spec: &TargetSpec, trials: u64) -> RunOutcome {
    run_with(rig, spec, RunRequest::new("demo", 100), trials, &mut |_| {
        true
    })
}

fn limit_of(words: &[String]) -> Option<u64> {
    words
        .iter()
        .find_map(|w| w.strip_prefix("deterministic.max_branches="))
        .map(|v| v.parse().unwrap())
}

#[test]
fn a_ready_target_is_saved_at_ready_with_its_budget_counted_from_there() {
    let rig = ready_rig("rb-start");
    rig.modes(&["user"]);
    let out = run(&rig, &ready_spec(&rig, None), 2);
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    assert_eq!(out.trials, 2);
    let image = rig.user_image();
    assert!(
        image.iter().any(|l| l == "hs/ready: pipe\\x0a"),
        "the image asks for the mode: {image:?}"
    );
    let starts = rig.start_words();
    assert_eq!(limit_of(&starts[0]), None, "the prepare has no limit");
    for words in &starts[1..] {
        assert_eq!(
            limit_of(words),
            Some(CHECKPOINT_COUNT + BUDGET),
            "{words:?}"
        );
    }
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
}

#[test]
fn the_prepare_is_given_the_time_the_target_names_and_not_the_default() {
    let rig = ready_rig("rb-timeout");
    rig.modes(&["user never_ready"]);
    rig.put_pre_ready(&["O listening on 8080", "E warming up"]);
    // The default is far above the bound below, which is how a run that waited for it is told apart.
    let timings = Timings {
        prepare_cap: Duration::from_secs(120),
        ..quick()
    };
    let began = Instant::now();
    let out = DhyveBackend::with_settings(rig.host.clone(), timings, tiny_bounds())
        .run(
            &ready_spec(&rig, Some(4)),
            &RunRequest::new("demo", 100),
            Budget::default(),
            &mut |_| true,
        )
        .unwrap();
    assert_eq!(out.status, RunStatus::Error);
    assert_eq!(out.trials, 0);
    assert!(
        began.elapsed() < Duration::from_secs(60),
        "{:?}",
        began.elapsed()
    );
    let text = out.error.unwrap();
    assert!(text.contains("within 4 seconds"), "{text}");
    assert!(text.contains("`ready_timeout_secs`"), "{text}");
    assert!(
        text.contains("listening on 8080") && text.contains("warming up"),
        "{text}"
    );
    assert_eq!(rig.starts().len(), 1, "no trial was started");
}

#[test]
fn a_program_that_waits_until_the_vms_log_is_full_is_told_so_and_not_only_that_a_bound_was_reached()
{
    let rig = ready_rig("rb-log-full");
    rig.modes(&["user never_ready log_fills"]);
    rig.put_pre_ready(&["O waiting for the price list on port 8080"]);
    let out = run(&rig, &ready_spec(&rig, Some(100)), 2);
    assert_eq!(out.status, RunStatus::Error);
    assert_eq!((out.trials, rig.starts().len()), (0, 1));
    assert!(out.failure.is_none());
    let text = out.error.unwrap();
    assert!(
        text.contains("did not say `ready` within ") && text.contains(" seconds, "),
        "{text}"
    );
    assert!(text.contains("`ready_timeout_secs`"), "{text}");
    assert!(text.contains("100") && text.contains("more room"), "{text}");
    assert!(text.contains("print less"), "{text}");
    assert!(
        text.contains("waiting for the price list on port 8080"),
        "{text}"
    );
    assert!(text.chars().count() <= 500, "{text}");
}

#[test]
fn a_ready_said_while_the_vm_is_being_ended_is_too_late_and_does_not_hide_why_it_was_ended() {
    for (name, modes, secs, why) in [
        (
            "rb-late-time",
            "user never_ready late_ready",
            4,
            "within 4 seconds",
        ),
        (
            "rb-late-log",
            "user never_ready log_fills late_ready",
            100,
            "log was full",
        ),
    ] {
        let rig = ready_rig(name);
        rig.modes(&[modes]);
        let out = run(&rig, &ready_spec(&rig, Some(secs)), 2);
        assert_eq!((out.status, out.trials), (RunStatus::Error, 0));
        let text = out.error.unwrap();
        assert!(
            text.contains("did not say `ready`") && text.contains(why),
            "{text}"
        );
    }
}

#[test]
fn a_program_that_prints_too_much_before_ready_is_told_to_print_less() {
    let rig = ready_rig("rb-console-full");
    rig.modes(&["user never_ready console_fills"]);
    let out = run(&rig, &ready_spec(&rig, None), 2);
    assert_eq!(out.status, RunStatus::Error);
    assert_eq!(out.trials, 0);
    let text = out.error.unwrap();
    assert!(text.contains("did not say `ready` within "), "{text}");
    assert!(text.contains("print less"), "{text}");
    assert!(!text.contains("printed nothing"), "{text}");
    // The console's bound does not grow with the time, so more time is no advice here.
    assert!(!text.contains("more room"), "{text}");
}

#[test]
fn the_vms_log_has_room_for_the_time_the_program_may_take_to_say_ready() {
    // This start writes as much as the one above that ends a wait of 100 seconds, and here the program has the default 900.
    let rig = ready_rig("rb-log-room");
    rig.modes(&["user slow_start_log", "user", "user"]);
    let out = run(&rig, &ready_spec(&rig, None), 2);
    assert_eq!(
        (out.status, out.trials),
        (RunStatus::Passed, 2),
        "{:?}",
        out.error
    );
}

#[test]
fn a_trial_in_ready_mode_keeps_the_ordinary_bound_of_its_log() {
    // `log_overrun` passes one trial's bound, and would fit the six that the prepare is given here.
    let rig = ready_rig("rb-trial-bound");
    rig.modes(&["user", "log_overrun"]);
    let mut spec = ready_spec(&rig, None);
    if let TargetKind::Process {
        trial_timeout_secs, ..
    } = &mut spec.kind
    {
        *trial_timeout_secs = Some(60);
    }
    let out = run(&rig, &spec, 1);
    assert_eq!(out.status, RunStatus::Error);
    let text = out.error.unwrap();
    assert!(text.contains("log size bound reached"), "{text}");
}

#[test]
fn a_trial_whose_fence_line_is_logged_after_the_stop_line_is_judged_like_any_other() {
    let rig = ready_rig("rb-late-fence");
    rig.modes(&["user", "late_fence", "late_fence exit=3"]);
    let request = RunRequest::new("demo", 10).with_mode(hairspring_engine::mode::RunMode::Sweep);
    let out = run_with(&rig, &ready_spec(&rig, None), request, 2, &mut |_| true);
    assert_eq!(
        out.trial_log[0].verdict,
        ReportedVerdict::Pass,
        "{:?}",
        out.trial_log[0]
    );
    assert_eq!(
        out.trial_log[1].verdict,
        ReportedVerdict::Violation,
        "{:?}",
        out.trial_log[1]
    );
}

#[test]
fn every_launch_failure_before_ready_is_an_error_with_no_trials_and_never_a_finding() {
    for (stage, n, says) in [
        ("ended-before-ready", 3, "exit status 3"),
        ("ended-at-ready", 0, "exit status 0"),
        ("oom-before-ready", 0, "memory_mib"),
        ("seed-before-ready", 0, "only after writing `ready`"),
        ("ready-word", 22, "exactly `ready`"),
        ("ready-twice", 0, "once"),
    ] {
        let rig = ready_rig(&format!("rb-fail-{stage}"));
        rig.modes(&[&format!("user ready_fail={stage} ready_fail_n={n}")]);
        rig.put_pre_ready(&["O server starting", "E bind: address in use"]);
        let out = run(&rig, &ready_spec(&rig, None), 3);
        assert_eq!(out.status, RunStatus::Error, "{stage}");
        assert!(out.failure.is_none(), "{stage}");
        assert_eq!((out.trials, rig.starts().len()), (0, 1), "{stage}");
        let text = out.error.unwrap();
        assert!(text.contains(says), "{stage}: {text}");
        assert!(text.contains("bind: address in use"), "{stage}: {text}");
        assert!(text.chars().count() <= 500, "{stage}: {text}");
    }
}

#[test]
fn an_image_from_before_ready_mode_is_refused_before_any_vm_starts() {
    let rig = Rig::new("rb-old");
    rig.modes(&["user"]);
    let out = run(&rig, &ready_spec(&rig, None), 2);
    assert_eq!(out.status, RunStatus::Error);
    assert_eq!(out.trials, 0);
    let text = out.error.unwrap();
    assert!(text.contains("get_guest_image.sh"), "{text}");
    assert!(text.contains("checkpoint_at = \"start\""), "{text}");
    assert!(rig.starts().is_empty(), "no VM was started");
    assert!(rig.user_image().is_empty());
}

#[test]
fn a_pass_whose_seed_was_never_handed_over_says_so_beside_the_pass() {
    let rig = ready_rig("rb-warn-pass");
    rig.modes(&["user", "seed_read=0"]);
    let out = run(&rig, &ready_spec(&rig, None), 3);
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    assert_eq!(out.warnings.len(), 1, "{:?}", out.warnings);
    assert!(
        out.warnings[0].starts_with("In 3 of 3 trials"),
        "{:?}",
        out.warnings
    );
    assert!(out.warnings[0].contains("/dev/hs/seed"));
}

#[test]
fn a_finding_whose_seed_was_never_handed_over_stays_a_finding_with_the_warning_beside_it() {
    let rig = ready_rig("rb-warn-finding");
    rig.modes(&["user", "exit=3 no_seed_read_line"]);
    let out = run(&rig, &ready_spec(&rig, None), 5);
    assert_eq!(out.status, RunStatus::Failed, "{:?}", out.error);
    assert!(out.failure.is_some());
    assert!(
        out.warnings[0].starts_with("In 1 of 1 trials"),
        "{:?}",
        out.warnings
    );
    let json = serde_json::to_value(&out).unwrap();
    assert_eq!(json["status"], "failed");
    assert_eq!(json["warnings"].as_array().unwrap().len(), 1);
}

#[test]
fn a_seed_that_was_handed_over_gives_no_warning_and_a_trial_with_no_exit_report_counts_neither_way()
{
    let rig = ready_rig("rb-no-warn");
    rig.modes(&["user", "", "hang"]);
    let mut spec = ready_spec(&rig, None);
    if let TargetKind::Process {
        trial_timeout_secs, ..
    } = &mut spec.kind
    {
        *trial_timeout_secs = Some(HANG_SECS);
    }
    let out = run(&rig, &spec, 2);
    assert_eq!(out.trial_log[0].verdict, ReportedVerdict::Pass);
    assert_eq!(out.trial_log[1].verdict, ReportedVerdict::Inconclusive);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
}

#[test]
fn a_finding_carries_the_mode_in_its_bundle_and_in_the_input_id() {
    let rig = ready_rig("rb-bundle");
    rig.modes(&["user", "", "exit=3"]);
    let out = run(&rig, &ready_spec(&rig, None), 4);
    assert_eq!(out.status, RunStatus::Failed, "{:?}", out.error);
    let bundle = Bundle::decode(&out.failure.unwrap().bundle).unwrap();
    assert_eq!(bundle.params["checkpoint_at"], "ready");
    assert_eq!(bundle.params["branch_limit_from"], "checkpoint");
    let ordinary = ready_rig("rb-bundle-start");
    ordinary.modes(&["user", "", "exit=3"]);
    let plain = run(&ordinary, &user_spec(&ordinary, AMPLE_SECS), 4);
    let plain = Bundle::decode(&plain.failure.unwrap().bundle).unwrap();
    assert!(!plain.params.contains_key("checkpoint_at"));
    assert!(!plain.params.contains_key("branch_limit_from"));
    assert_ne!(bundle.params["input_id"], plain.params["input_id"]);
}

#[test]
fn a_sweep_in_ready_mode_runs_every_seed_from_one_save_and_keeps_the_warning() {
    let rig = ready_rig("rb-sweep");
    rig.modes(&["user", "exit_odd seed_read=0"]);
    let request = RunRequest::new("demo", 10).with_mode(hairspring_engine::mode::RunMode::Sweep);
    let out = run_with(&rig, &ready_spec(&rig, None), request, 6, &mut |_| true);
    assert_eq!(out.status, RunStatus::Failed, "{:?}", out.error);
    let sweep = out.sweep.clone().expect("a sweep summary");
    assert_eq!(sweep.trials, 6);
    assert_eq!(
        rig.starts().len(),
        7,
        "one prepare and one start for each seed"
    );
    assert!(
        out.warnings[0].starts_with("In 6 of 6 trials"),
        "{:?}",
        out.warnings
    );
}

#[test]
fn a_long_prepare_says_what_it_waits_for_and_a_stop_asked_for_meanwhile_ends_it() {
    let rig = ready_rig("rb-progress");
    rig.modes(&["user"]);
    let mut said: Vec<String> = Vec::new();
    let out = run_with(
        &rig,
        &ready_spec(&rig, None),
        RunRequest::new("demo", 100),
        1,
        &mut |p| {
            said.push(p.message);
            true
        },
    );
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    assert_eq!(
        said[..3],
        [
            "building the machine's image from the program's files",
            "getting the virtual machine ready (this takes minutes when it has to start from the beginning)",
            "waiting for the program to say `ready`: 0 s so far, up to 900 s"
        ]
    );
    let stopped = ready_rig("rb-progress-stop");
    stopped.modes(&["user never_ready"]);
    let out = run_with(
        &stopped,
        &ready_spec(&stopped, None),
        RunRequest::new("demo", 100),
        1,
        &mut |p| !p.message.starts_with("waiting for "),
    );
    assert_eq!(stopped.starts().len(), 1, "it was stopped in its prepare");
    assert_eq!(out.status, RunStatus::Error);
    assert_eq!(out.error.as_deref(), Some("cancelled"));
    assert_eq!(out.trials, 0);
}

#[test]
fn a_target_that_does_not_ask_for_ready_mode_runs_as_it_always_did() {
    let rig = Rig::new("rb-ordinary");
    rig.modes(&["user"]);
    let spec = user_spec(&rig, AMPLE_SECS);
    let mut said: Vec<String> = Vec::new();
    let out = run_with(&rig, &spec, RunRequest::new("demo", 100), 2, &mut |p| {
        said.push(p.message);
        true
    });
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    assert!(rig.user_image().iter().all(|l| !l.starts_with("hs/ready")));
    assert!(out.warnings.is_empty());
    assert!(!serde_json::to_string(&out).unwrap().contains("warnings"));
    assert!(
        said[2..].iter().all(|m| m.starts_with("trial ")),
        "{said:?}"
    );
    assert!(
        said.iter().all(|m| !m.contains("`ready`")),
        "there is no `ready` to wait for: {said:?}"
    );
    let starts = rig.start_words();
    assert_eq!(
        limit_of(&starts[0]),
        Some(BUDGET),
        "a limit from power-on, as before"
    );
    assert_eq!(limit_of(&starts[1]), Some(BUDGET));
}

#[test]
fn a_run_reports_once_before_its_first_trial_the_input_id_its_bundles_record() {
    for ready in [true, false] {
        let rig = ready_rig(&format!("rb-input-id-{ready}"));
        rig.modes(&["user", "exit=3"]);
        let spec = match ready {
            true => ready_spec(&rig, None),
            false => user_spec(&rig, AMPLE_SECS),
        };
        let mut said: Vec<Progress> = Vec::new();
        let request = RunRequest::new("demo", 100);
        let out = run_with(&rig, &spec, request, 1, &mut |p| {
            said.push(p);
            true
        });
        let bundle = Bundle::decode(&out.failure.expect("a finding").bundle).unwrap();
        let given: Vec<(usize, &String)> = said
            .iter()
            .enumerate()
            .filter_map(|(n, p)| p.input_id.as_ref().map(|id| (n, id)))
            .collect();
        assert_eq!(given.len(), 1, "{said:?}");
        let (at, id) = given[0];
        assert_eq!(id.len(), 12, "{id}");
        assert!(bundle.params["input_id"].starts_with(id.as_str()), "{id}");
        let first_trial = said.iter().position(|p| p.message.starts_with("trial "));
        assert!(at < first_trial.unwrap(), "{said:?}");
        assert!(said[..=at].iter().all(|p| (p.steps, p.trials) == (0, 0)));
    }
}

#[test]
fn a_stop_asked_for_before_the_machine_starts_is_a_cancelled_run_and_starts_no_machine() {
    for (name, sweep, stop_at) in [
        ("rb-stop-image", false, "building "),
        ("rb-stop-early", false, "getting "),
        ("rb-stop-image-sweep", true, "building "),
        ("rb-stop-early-sweep", true, "getting "),
    ] {
        let rig = ready_rig(name);
        rig.modes(&["user"]);
        let request = RunRequest::new("demo", 100);
        let request = match sweep {
            true => request.with_mode(hairspring_engine::mode::RunMode::Sweep),
            false => request,
        };
        let out = run_with(&rig, &ready_spec(&rig, None), request, 2, &mut |p| {
            !p.message.starts_with(stop_at)
        });
        assert_eq!((out.status, out.trials), (RunStatus::Error, 0), "{name}");
        assert_eq!(out.error.as_deref(), Some("cancelled"), "{name}");
        assert!(rig.starts().is_empty(), "{name}: no machine was started");
    }
}

#[test]
fn a_program_that_never_gets_ready_after_a_start_that_began_too_early_does_not_wait_out_its_time() {
    let rig = ready_rig("rb-early");
    rig.modes(&["user began_early never_ready", "user", "user"]);
    let began = std::time::Instant::now();
    let out = run(&rig, &ready_spec(&rig, Some(100)), 1);
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    assert_eq!(rig.start_words().len(), 3, "two prepares and one seed");
    assert!(began.elapsed() < std::time::Duration::from_secs(60));
}
