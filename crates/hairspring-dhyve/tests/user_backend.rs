//! A run of a user's program through the backend, against the fake VM programs: the image it builds, what it refuses
//! before any VM starts, and how it ends.
mod common;
use common::{quick, tiny_bounds, user_spec, Rig, AMPLE_SECS, HANG_CAP, HANG_SECS};
use hairspring_core::bundle::Bundle;
use hairspring_core::environment::sha256_file;
use hairspring_dhyve::host::Timings;
use hairspring_dhyve::vmname::Stamp;
use hairspring_dhyve::DhyveBackend;
use hairspring_engine::backend::{Backend, RunRequest};
use hairspring_engine::config::{Budget, TargetKind};
use hairspring_engine::report::{RunOutcome, RunStatus};
use hairspring_engine::trial_log::ReportedVerdict;

const BANNED: [&str; 8] = [
    "deterministic",
    "reproduced",
    "proves",
    "dhyve.director",
    "because",
    "due to",
    "caused",
    "triggered",
];

fn run_with(
    rig: &Rig,
    trials: u64,
    timings: Timings,
    spec: hairspring_engine::config::TargetSpec,
) -> RunOutcome {
    DhyveBackend::with_settings(rig.host.clone(), timings, tiny_bounds())
        .run(
            &spec,
            &RunRequest::new("demo", 100),
            Budget {
                max_trials: trials,
                ..Budget::default()
            },
            &mut |_| true,
        )
        .unwrap()
}

fn run(rig: &Rig, trials: u64) -> RunOutcome {
    run_with(rig, trials, quick(), user_spec(rig, AMPLE_SECS))
}

fn plain(text: &str) {
    for word in BANNED {
        assert!(!text.contains(word), "`{word}` in `{text}`");
    }
}

fn images_left(rig: &Rig) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(rig.host.state_dir.join("images"))
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default()
}

#[test]
fn the_image_holds_what_the_target_says_and_is_gone_when_the_run_ends() {
    let rig = Rig::new("ub-image");
    rig.modes(&["user"]);
    let out = run(&rig, 2);
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    assert_eq!(out.trials, 2);
    let lines = rig.user_image();
    let has = |want: &str| lines.iter().any(|l| l == want);
    assert!(has("hs/argv: /bin/app\\0--x\\0"), "{lines:?}");
    assert!(has("hs/cwd: /work\\0"), "{lines:?}");
    let env = lines.iter().find(|l| l.starts_with("hs/env: ")).unwrap();
    assert!(
        env.contains("K=v\\0") && env.contains("HAIRSPRING_PROC=p1\\0"),
        "{env}"
    );
    assert!(
        env.contains("HOME=/\\0") && !env.contains("HAIRSPRING_SEED"),
        "{env}"
    );
    for name in [
        "hs/root/bin/app",
        "hs/root/etc/conf",
        "hs/root/proc",
        "hs/root/tmp",
    ] {
        assert!(
            lines.iter().any(|l| l.starts_with(&format!("{name} "))),
            "{name}: {lines:?}"
        );
    }
    assert!(images_left(&rig).is_empty(), "the image is removed");
}

#[test]
fn the_vm_is_started_with_the_built_image_in_place_of_the_base_and_the_start_checks_accept_it() {
    let rig = Rig::new("ub-args");
    rig.modes(&["user"]);
    let out = run(&rig, 1);
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    let first = &rig.start_words()[0];
    let initrd = first
        .iter()
        .find(|a| a.starts_with("linux.initrd="))
        .unwrap();
    assert!(
        initrd.starts_with("linux.initrd=ROOT/st/images/"),
        "{initrd}"
    );
    assert!(initrd.ends_with(".cpio"), "{initrd}");
}

#[test]
fn a_finding_records_the_hashes_of_the_base_the_kernel_and_the_built_image() {
    let rig = Rig::new("ub-bundle");
    rig.modes(&["user", "", "exit=3"]);
    let out = run(&rig, 4);
    assert_eq!(out.status, RunStatus::Failed, "{:?}", out.error);
    let bundle = Bundle::decode(&out.failure.unwrap().bundle).unwrap();
    let base = sha256_file(&rig.root.join("img/initrd")).unwrap();
    let kernel = sha256_file(&rig.root.join("img/kernel")).unwrap();
    assert_eq!(bundle.params["base_initrd_sha256"], base);
    assert_eq!(bundle.params["kernel_sha256"], kernel);
    assert_eq!(bundle.params["image_sha256"].len(), 64);
    assert_ne!(bundle.params["image_sha256"], base);
    assert_eq!(
        bundle.params["archive_encoding"],
        hairspring_dhyve::gzip::ENCODING,
        "the format and level of the archive are in the bundle"
    );
    assert!(
        bundle.params["vm_args_sha256"].len() == 64,
        "the kernel command line, with the root size for the unpack, is in the id's parts"
    );
    assert!(bundle.params.contains_key("checkpoint_sha256"));
}

#[test]
fn a_base_image_that_is_not_a_user_guest_is_refused_at_the_prepare() {
    let rig = Rig::new("ub-wrong");
    rig.modes(&[""]);
    let out = run(&rig, 2);
    assert_eq!(out.status, RunStatus::Error);
    assert_eq!(out.trials, 0);
    let text = out.error.unwrap();
    assert!(
        text.starts_with("the guest image does not run user programs"),
        "{text}"
    );
    plain(&text);
    assert!(images_left(&rig).is_empty());
}

#[test]
fn a_program_the_guest_cannot_start_is_told_at_the_prepare_with_no_trial_run() {
    let rig = Rig::new("ub-launch-prepare");
    rig.modes(&["launch_fail"]);
    let out = run(&rig, 2);
    assert_eq!(out.status, RunStatus::Error);
    assert!(out.failure.is_none());
    let text = out.error.unwrap();
    assert_eq!(
        text,
        "the program could not be started in the guest (stage check, error 2)"
    );
    assert_eq!(rig.starts().len(), 1, "no restore was started");
}

#[test]
fn a_launch_failure_in_a_trial_is_a_run_error_and_not_a_finding() {
    let rig = Rig::new("ub-launch-trial");
    rig.modes(&["user", "no_exit"]);
    rig.events(&["HS_LAUNCH_FAIL exec 8"]);
    let out = run(&rig, 3);
    assert_eq!(out.status, RunStatus::Error);
    assert!(out.failure.is_none());
    assert!(out.error.unwrap().contains("stage exec, error 8"));
    assert_eq!(out.trial_log[0].verdict, ReportedVerdict::Infra);
}

#[test]
fn using_up_the_branch_limit_ends_that_trial_as_inconclusive_and_the_next_trial_still_runs() {
    let rig = Rig::new("ub-limit");
    rig.modes(&["user", "limit_log", ""]);
    // Neither trial hangs, so the cap is only a backstop: the default, not a short one a loaded machine could pass.
    let out = run_with(&rig, 2, quick(), user_spec(&rig, AMPLE_SECS));
    assert_eq!(out.status, RunStatus::Inconclusive, "{:?}", out.error);
    assert_eq!(out.no_answer.map(|n| (n.ran, n.unusable)), Some((2, 1)));
    assert_eq!((out.trials, out.inconclusive), (2, 1));
    assert_eq!(out.trial_log[0].verdict, ReportedVerdict::Unusable);
    assert_eq!(
        out.trial_log[0].reason,
        "the program used its instruction budget"
    );
    assert_eq!(out.trial_log[1].verdict, ReportedVerdict::Pass);
}

#[test]
fn a_cpu_that_cannot_trap_the_random_number_instruction_ends_the_run_before_any_trial() {
    let rig = Rig::new("ub-rdrand");
    rig.modes(&["user rdrand_warning"]);
    let out = run(&rig, 2);
    assert_eq!(out.status, RunStatus::Error);
    let text = out.error.unwrap();
    assert!(
        text.starts_with("the CPU cannot trap the random-number instruction"),
        "{text}"
    );
    plain(&text);
    assert_eq!(rig.starts().len(), 1);
}

#[test]
fn a_root_filesystem_that_cannot_be_used_is_refused_before_any_vm_starts() {
    let rig = Rig::new("ub-badroot");
    rig.modes(&["user"]);
    let mut spec = user_spec(&rig, AMPLE_SECS);
    if let TargetKind::Process { rootfs, .. } = &mut spec.kind {
        *rootfs = Some(rig.root.join("missing").display().to_string());
    }
    let out = run_with(&rig, 1, quick(), spec);
    assert_eq!(out.status, RunStatus::Error);
    let text = out.error.unwrap();
    assert!(
        text.starts_with("the program's root filesystem cannot be used"),
        "{text}"
    );
    assert!(
        rig.calls().is_empty(),
        "nothing was started: {:?}",
        rig.calls()
    );
    assert!(images_left(&rig).is_empty());
}

#[test]
fn a_command_with_a_nul_byte_is_refused_before_any_vm_starts() {
    let rig = Rig::new("ub-nul");
    let mut spec = user_spec(&rig, AMPLE_SECS);
    if let TargetKind::Process { command, .. } = &mut spec.kind {
        command.push("a\0b".into());
    }
    let out = run_with(&rig, 1, quick(), spec);
    assert_eq!(out.status, RunStatus::Error);
    assert!(out.error.unwrap().contains("NUL"));
    assert!(rig.calls().is_empty());
}

#[test]
fn an_image_left_by_an_earlier_run_is_refused_and_left_alone() {
    let mut rig = Rig::new("ub-leftover");
    let stamp = "20261201T0540Z";
    rig.host.session_stamp = Some(Stamp::parse(stamp).unwrap());
    let dir = rig.host.state_dir.join("images");
    std::fs::create_dir_all(&dir).unwrap();
    let old = dir.join(format!("{stamp}.cpio"));
    std::fs::write(&old, b"old").unwrap();
    rig.modes(&["user"]);
    let out = run(&rig, 1);
    assert_eq!(out.status, RunStatus::Error);
    assert!(out.error.unwrap().contains("earlier run"));
    assert_eq!(std::fs::read(&old).unwrap(), b"old");
    assert!(rig.calls().is_empty());
}

#[test]
fn a_run_with_a_slow_prepare_and_the_default_wall_budget_still_runs_its_trials() {
    let rig = Rig::new("ub-slow");
    rig.modes(&["user slow_start=1500", "user"]);
    let timings = Timings {
        connect_wait: common::TEST_CONNECT_WAIT,
        ..quick()
    };
    let out = DhyveBackend::with_settings(rig.host.clone(), timings, tiny_bounds())
        .run(
            &user_spec(&rig, AMPLE_SECS),
            &RunRequest::new("demo", 100),
            Budget {
                wall_secs: 1,
                max_trials: 2,
                ..Budget::default()
            },
            &mut |_| true,
        )
        .unwrap();
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    assert!(out.trials >= 1);
}

#[test]
fn a_guest_that_does_not_say_which_features_it_has_is_refused_at_the_prepare() {
    let rig = Rig::new("ub-noimage");
    rig.modes(&["user no_image_line"]);
    let out = run(&rig, 1);
    assert_eq!(out.status, RunStatus::Error);
    let text = out.error.unwrap();
    assert!(
        text.starts_with("the guest image does not run user programs"),
        "{text}"
    );
    assert!(text.contains("does not say which features"), "{text}");
    assert_eq!(rig.starts().len(), 1);
}

#[test]
fn a_kernel_that_could_not_unpack_the_archive_ends_the_run_before_any_trial() {
    let rig = Rig::new("ub-unpack");
    rig.modes(&["user unpack_fail"]);
    let out = run(&rig, 2);
    assert_eq!(out.status, RunStatus::Error);
    assert_eq!(out.trials, 0);
    let text = out.error.unwrap();
    assert!(
        text.starts_with("the program's root filesystem cannot be used"),
        "{text}"
    );
    assert!(text.contains("could not unpack"), "{text}");
    assert_eq!(rig.starts().len(), 1);
}

#[test]
fn a_launch_failure_for_a_tree_that_did_not_unpack_whole_is_an_error_and_never_a_finding() {
    // The guest's own recount, `HS_LAUNCH_FAIL unpack 0`, at the prepare: the run is an error before any trial.
    let rig = Rig::new("ub-unpack-count");
    rig.modes(&["launch_fail_unpack"]);
    let out = run(&rig, 2);
    assert_eq!(out.status, RunStatus::Error);
    assert!(out.failure.is_none());
    assert_eq!(
        out.error.unwrap(),
        "the program could not be started in the guest (stage unpack, error 0)"
    );
}

#[test]
fn a_failing_run_records_which_features_the_image_has_and_which_a_test_build_switched_off() {
    let rig = Rig::new("ub-features");
    rig.modes(&["user img_features=1a img_off=rng,phase", "exit=3"]);
    let out = run(&rig, 2);
    assert_eq!(out.status, RunStatus::Failed, "{:?}", out.error);
    let bundle = Bundle::decode(&out.failure.unwrap().bundle).unwrap();
    assert_eq!(bundle.params["image_features"], "1a");
    assert_eq!(bundle.params["image_launch_off"], "rng,phase");
    let rig = Rig::new("ub-features-normal");
    rig.modes(&["user img_features=both", "exit=3"]);
    let bundle = Bundle::decode(&run(&rig, 2).failure.unwrap().bundle).unwrap();
    assert_eq!(bundle.params["image_features"], "both");
    assert_eq!(bundle.params["image_launch_off"], "-");
}

#[test]
fn the_notices_are_the_ones_that_match_the_image() {
    use hairspring_dhyve::{NOTICE_1A, NOTICE_BOTH, NOTICE_PREEMPT};
    assert!(NOTICE_1A.starts_with("Experimental. Seeds do not directly choose thread switches"));
    assert!(NOTICE_1A.contains("HAIRSPRING_SEED"));
    assert!(NOTICE_PREEMPT.contains("preempts threads at seeded points"));
    assert!(NOTICE_BOTH.contains("the seed chooses") && NOTICE_BOTH.contains("one guest core"));
    assert!(hairspring_dhyve::RDRAND_NOTICE.contains("RDRAND"));
}

/// The guest prints its failure line and the VM goes on running: the prepare must not wait for its whole cap.
#[test]
fn a_launch_failure_line_ends_the_prepare_even_when_the_vm_does_not_exit() {
    let rig = Rig::new("ub-launch-hang");
    rig.modes(&["launch_fail launch_hang"]);
    let started = std::time::Instant::now();
    let out = run(&rig, 2);
    assert_eq!(out.status, RunStatus::Error);
    assert_eq!(
        out.error.unwrap(),
        "the program could not be started in the guest (stage check, error 2)"
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "took {:?}, against a cap of 20 s",
        started.elapsed()
    );
    assert!(rig.vm_nodes().is_empty(), "the VM was destroyed");
}

/// A finding names the input it was made with, as one id and the parts the id was made from, and the checkpoint's branch
/// count beside it. The same program with other permissions is another input.
#[test]
fn a_finding_carries_the_input_id_and_a_change_of_permissions_changes_it() {
    let ids: Vec<(String, String, String)> = [0o755, 0o555]
        .iter()
        .map(|mode| {
            use std::os::unix::fs::PermissionsExt;
            let rig = Rig::new("ub-input");
            rig.modes(&["user", "", "exit=3"]);
            std::fs::set_permissions(
                rig.rootfs().join("bin/app"),
                std::fs::Permissions::from_mode(*mode),
            )
            .unwrap();
            let out = run(&rig, 4);
            assert_eq!(out.status, RunStatus::Failed, "{:?}", out.error);
            let bundle = Bundle::decode(&out.failure.unwrap().bundle).unwrap();
            let p = &bundle.params;
            assert_eq!(p["input_id"].len(), 64);
            assert_eq!(p["vm_memory"], "256M");
            assert_eq!(p["branch_limit"], "4000000000");
            assert!(p["checkpoint_branch_count"].parse::<u64>().is_ok());
            (
                p["input_id"].clone(),
                p["image_sha256"].clone(),
                p["kernel_sha256"].clone(),
            )
        })
        .collect();
    assert_ne!(ids[0].0, ids[1].0, "the id follows the permissions");
    assert_ne!(ids[0].1, ids[1].1);
}

/// The run says its input at the start, on standard error and in the backend's notices: one line with twelve digits that
/// are the first twelve of the id in the finding's bundle.
#[test]
fn the_start_of_a_run_says_the_input_and_it_is_the_one_in_the_finding() {
    let rig = Rig::new("ub-startline");
    rig.modes(&["user", "", "exit=3"]);
    let backend =
        hairspring_dhyve::DhyveBackend::with_settings(rig.host.clone(), quick(), tiny_bounds());
    let spec = user_spec(&rig, AMPLE_SECS);
    let out = hairspring_engine::backend::Backend::run(
        &backend,
        &spec,
        &hairspring_engine::backend::RunRequest::new("demo", 4),
        Default::default(),
        &mut |_| true,
    )
    .unwrap();
    let bundle = Bundle::decode(&out.failure.unwrap().bundle).unwrap();
    let said = backend.notices();
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said[1].starts_with("dhyve room: about "), "{said:?}");
    assert!(said[1].contains("no space left on device"), "{said:?}");
    let id = &bundle.params["input_id"];
    assert!(
        said[0].starts_with(&format!("dhyve input {}:", &id[..12])),
        "{said:?}"
    );
    // The parts and what is beside the id are in the bundle, and the checkpoint is not among the parts.
    for key in [
        "vmm_module_sha256",
        "vm_args_sha256",
        "hairspring_build",
        "cpu_model",
        "os_release",
        "lib_manifest_sha256",
    ] {
        assert!(bundle.params.contains_key(key), "{key}");
    }
}

// ---- a sweep: many seeds from one prepare

fn sweep_request(first: u64) -> RunRequest {
    RunRequest::new("demo", first).with_mode(hairspring_engine::mode::RunMode::Sweep)
}

/// 1 for the report before a trial, 0 for one of the run's set-up.
fn trial_reports(p: &hairspring_engine::backend::Progress) -> u32 {
    u32::from(p.message.starts_with("trial "))
}

fn sweep_with(
    rig: &Rig,
    first: u64,
    trials: u64,
    progress: &mut dyn FnMut(hairspring_engine::backend::Progress) -> bool,
) -> RunOutcome {
    let timings = Timings {
        trial_cap: HANG_CAP,
        ..quick()
    };
    sweep_timed(rig, timings, first, trials, progress)
}

fn sweep_timed(
    rig: &Rig,
    timings: Timings,
    first: u64,
    trials: u64,
    progress: &mut dyn FnMut(hairspring_engine::backend::Progress) -> bool,
) -> RunOutcome {
    hairspring_engine::judged::checked(|sink| {
        DhyveBackend::with_settings(rig.host.clone(), timings, tiny_bounds()).run(
            &user_spec(rig, HANG_SECS),
            &sweep_request(first).with_judged_sink(sink),
            Budget {
                max_trials: trials,
                ..Budget::default()
            },
            progress,
        )
    })
}

/// Odd seeds exit 1 (a finding) and seed 14 does not end (a hang): the result depends on the seed alone.
const SWEEP_MODES: [&str; 2] = ["user", "user exit_odd hang_seed=14"];

fn bundle_seed(failure: &hairspring_engine::report::FailureReport) -> u64 {
    Bundle::decode(&failure.bundle).unwrap().seed
}

#[test]
fn a_sweep_runs_every_seed_from_one_prepare_and_goes_on_after_a_finding() {
    let rig = Rig::new("ub-sweep");
    rig.modes(&SWEEP_MODES);
    let out = sweep_with(&rig, 10, 10, &mut |_| true);
    assert_eq!(out.status, RunStatus::Failed, "{:?}", out.error);
    let s = out.sweep.clone().expect("a sweep summary");
    // 5 findings (11 13 15 17 19), 1 hang (14), 4 passes (10 12 16 18): the counts add up to the seeds run.
    assert_eq!(
        (s.trials, s.passes, s.violations, s.inconclusive),
        (10, 4, 5, 1)
    );
    assert_eq!((s.unusable, s.infra), (0, 0));
    assert!(s.is_consistent());
    assert_eq!(s.first_failing_seeds, vec![11, 13, 15, 17, 19]);
    assert_eq!(bundle_seed(&out.failure.unwrap()), 11);
    let more: Vec<u64> = out.more_failures.iter().map(bundle_seed).collect();
    assert_eq!(more, vec![13, 15, 17, 19]);
    // One prepare for the whole sweep: the VM was started once to prepare and once for each trial.
    assert_eq!(rig.starts().len(), 11);
}

#[test]
fn a_hang_in_one_seed_is_counted_as_a_hang_and_never_as_a_pass() {
    let rig = Rig::new("ub-sweep-hang");
    rig.modes(&["user", "user hang_seed=12"]);
    let out = sweep_with(&rig, 10, 4, &mut |_| true);
    assert_eq!(out.status, RunStatus::Inconclusive, "{:?}", out.error);
    let s = out.sweep.unwrap();
    assert_eq!(
        (s.trials, s.passes, s.inconclusive, s.violations),
        (4, 3, 1, 0)
    );
    let hung: Vec<_> = out
        .trial_log
        .iter()
        .filter(|t| t.verdict == ReportedVerdict::Inconclusive)
        .map(|t| t.seed)
        .collect();
    assert_eq!(hung, vec![12]);
}

#[test]
fn a_seed_that_hangs_to_its_own_limit_ran_and_no_seed_of_the_fake_vm_is_recorded_as_cut() {
    // The VM backend does not shorten a trial to what is left of the run's clock, so a trial the VM program does not
    // end is cut by the trial's own limit: its seed ran, and it is inconclusive. Nothing here is a cut seed.
    let rig = Rig::new("ub-sweep-own-limit");
    rig.modes(&["user", "user hang_seed=12"]);
    let out = sweep_with(&rig, 10, 4, &mut |_| true);
    assert!(out
        .trial_log
        .iter()
        .all(|t| t.verdict != ReportedVerdict::Cut));
    let hung: Vec<_> = out
        .trial_log
        .iter()
        .filter(|t| t.verdict == ReportedVerdict::Inconclusive)
        .map(|t| t.seed)
        .collect();
    assert_eq!(hung, vec![12]);
    let coverage = hairspring_engine::coverage::SeedCoverage::with_cuts(
        10,
        4,
        out.trial_log.len() as u64,
        0,
        None,
        hairspring_engine::coverage::EndedBecause::Complete,
    );
    assert!(coverage.is_complete(), "{coverage:?}");
}

#[test]
fn an_error_in_one_seed_is_counted_as_an_error_and_the_sweep_goes_on() {
    let rig = Rig::new("ub-sweep-error");
    // The first trial has no exit report (an error of that seed); the next ones are clean.
    rig.modes(&["user", "user no_exit", "user", "user"]);
    let out = sweep_with(&rig, 10, 3, &mut |_| true);
    let s = out.sweep.unwrap();
    assert_eq!((s.trials, s.infra, s.passes), (3, 1, 2), "{:?}", out.error);
    assert_eq!(out.trial_log[0].verdict, ReportedVerdict::Infra);
    assert!(s.is_consistent());
}

#[test]
fn a_sweep_in_which_every_seed_errors_names_the_first_error() {
    let rig = Rig::new("ub-sweep-allerr");
    rig.modes(&["user", "user no_exit"]);
    let out = sweep_with(&rig, 10, 2, &mut |_| true);
    assert_eq!(out.status, RunStatus::Error);
    let text = out.error.unwrap();
    assert!(text.contains("nothing was tested"), "{text}");
    assert!(text.contains("the first error: "), "{text}");
    let s = out.sweep.unwrap();
    assert_eq!((s.trials, s.infra, s.passes), (2, 2, 0));
}

#[test]
fn a_seed_gives_the_same_result_alone_and_in_a_sweep() {
    let rig = Rig::new("ub-sweep-alone");
    rig.modes(&SWEEP_MODES);
    let swept = sweep_with(&rig, 10, 10, &mut |_| true);
    for t in &swept.trial_log {
        let alone_rig = Rig::new(&format!("ub-alone-{}", t.seed));
        alone_rig.modes(&SWEEP_MODES);
        let one = DhyveBackend::with_settings(
            alone_rig.host.clone(),
            Timings {
                trial_cap: HANG_CAP,
                ..quick()
            },
            tiny_bounds(),
        )
        .run(
            &user_spec(&alone_rig, HANG_SECS),
            &RunRequest::new("demo", t.seed),
            Budget {
                max_trials: 1,
                ..Budget::default()
            },
            &mut |_| true,
        )
        .unwrap();
        let alone_verdict = one
            .trial_log
            .first()
            .map(|r| r.verdict)
            .unwrap_or(ReportedVerdict::Infra);
        // A trial that hangs alone is the run's error (nothing was tested), with its trial row all the same.
        assert_eq!(alone_verdict, t.verdict, "seed {}", t.seed);
        assert_eq!(one.trial_log[0].reason, t.reason, "seed {}", t.seed);
    }
}

#[test]
fn a_sweep_that_is_cancelled_keeps_what_it_judged_and_says_it_was_cancelled() {
    let rig = Rig::new("ub-sweep-cancel");
    rig.modes(&SWEEP_MODES);
    let mut calls = 0;
    let out = sweep_with(&rig, 10, 10, &mut |p| {
        calls += trial_reports(&p);
        calls <= 3
    });
    // The finding of seed 11 is kept with the cancel.
    assert_eq!(out.status, RunStatus::Failed);
    assert_eq!(out.error.as_deref(), Some("cancelled"));
    assert_eq!(bundle_seed(out.failure.as_ref().unwrap()), 11);
    assert_eq!(out.trial_log.len(), 3);
    let s = out.sweep.unwrap();
    assert_eq!(s.trials, 3);
    assert!(s.is_consistent());
}

/// The module part of the id is the file the loaded module came from, by the path `kldstat -v` gives, and not the stock
/// module of a module folder: another loaded file is another id.
#[test]
fn the_id_holds_the_hash_of_the_loaded_module_file_whatever_else_is_in_a_module_folder() {
    let ids: Vec<(String, String)> = ["ours", "theirs"]
        .iter()
        .map(|body| {
            let rig = Rig::new("ub-module");
            rig.modes(&["user", "", "exit=3"]);
            let loaded = rig.root.join("loaded-vmm.ko");
            std::fs::write(&loaded, body).unwrap();
            // The stock module is the same in both runs.
            std::fs::create_dir_all(rig.root.join("boot")).unwrap();
            std::fs::write(rig.root.join("boot/vmm.ko"), "stock").unwrap();
            rig.ctl(&[&format!("kld_path={}", loaded.display())]);
            let out = run(&rig, 4);
            let bundle = Bundle::decode(&out.failure.unwrap().bundle).unwrap();
            (
                bundle.params["vmm_module_sha256"].clone(),
                bundle.params["input_id"].clone(),
            )
        })
        .collect();
    assert_eq!(
        ids[0].0,
        hairspring_core::point::encoding::sha256_hex(b"ours")
    );
    assert_eq!(
        ids[1].0,
        hairspring_core::point::encoding::sha256_hex(b"theirs")
    );
    assert_ne!(ids[0].1, ids[1].1);
}

/// The build the backend was given is the build in the input: without one it is the backend's own version, which says so.
#[test]
fn the_build_the_backend_is_given_is_the_one_in_the_finding() {
    let builds: Vec<String> = [Some("abc1234 2026-12-28"), None]
        .iter()
        .map(|build| {
            let rig = Rig::new("ub-build");
            rig.modes(&["user", "", "exit=3"]);
            let mut backend = hairspring_dhyve::DhyveBackend::with_settings(
                rig.host.clone(),
                quick(),
                tiny_bounds(),
            );
            if let Some(build) = build {
                backend = backend.with_build(build);
            }
            let out = Backend::run(
                &backend,
                &user_spec(&rig, AMPLE_SECS),
                &RunRequest::new("demo", 4),
                Default::default(),
                &mut |_| true,
            )
            .unwrap();
            Bundle::decode(&out.failure.unwrap().bundle).unwrap().params["hairspring_build"].clone()
        })
        .collect();
    assert_eq!(builds[0], "abc1234 2026-12-28");
    assert!(builds[1].starts_with("dhyve-"), "{}", builds[1]);
}

#[test]
fn a_sweep_that_ends_on_host_errors_keeps_every_finding_and_the_counts() {
    let rig = Rig::new("ub-sweep-early");
    rig.modes(&[
        "user",
        "user exit=1",
        "user exit=1",
        "user no_exit",
        "user no_exit",
        "user no_exit",
    ]);
    let out = sweep_timed(&rig, quick(), 10, 10, &mut |_| true);
    assert_eq!(out.status, RunStatus::Failed, "{:?}", out.error);
    let text = out.error.clone().unwrap();
    assert!(
        text.contains("3 trials in a row failed in the host"),
        "{text}"
    );
    assert_eq!(bundle_seed(out.failure.as_ref().unwrap()), 10);
    let more: Vec<u64> = out.more_failures.iter().map(bundle_seed).collect();
    assert_eq!(more, vec![11]);
    let s = out.sweep.unwrap();
    assert_eq!((s.trials, s.violations, s.infra, s.passes), (5, 2, 3, 0));
    assert!(s.is_consistent());
}

#[test]
fn one_finding_and_then_a_cancel_keeps_the_finding_and_its_bundle() {
    let rig = Rig::new("ub-sweep-cancel-finding");
    rig.modes(&["user", "user exit=1", "user"]);
    let mut calls = 0;
    let out = sweep_with(&rig, 10, 10, &mut |p| {
        calls += trial_reports(&p);
        calls <= 2
    });
    assert!(out.failure.is_some());
    assert_eq!(bundle_seed(out.failure.as_ref().unwrap()), 10);
    assert_eq!(out.error.as_deref(), Some("cancelled"));
    assert_eq!(out.sweep.unwrap().trials, 2);
}

#[test]
fn a_run_of_host_errors_that_is_broken_by_a_pass_does_not_end_the_sweep() {
    let rig = Rig::new("ub-sweep-streak");
    rig.modes(&[
        "user",
        "user no_exit",
        "user no_exit",
        "user",
        "user no_exit",
        "user no_exit",
        "user",
    ]);
    let out = sweep_with(&rig, 10, 6, &mut |_| true);
    let s = out.sweep.unwrap();
    assert_eq!((s.trials, s.infra, s.passes), (6, 4, 2), "{:?}", out.error);
    assert!(out.error.is_none() || !out.error.unwrap().contains("in a row"));
}

#[test]
fn a_restore_that_fails_counts_its_seed() {
    let rig = Rig::new("ub-sweep-restore");
    rig.modes(&["user", "user"]);
    let ckpt = rig.host.state_dir.join("ckpt");
    let mut calls = 0;
    // The checkpoint is taken away after the first trial: the second restore cannot start.
    let out = sweep_with(&rig, 10, 5, &mut |p| {
        calls += trial_reports(&p);
        if calls == 2 {
            let _ = std::fs::remove_dir_all(&ckpt);
        }
        true
    });
    let s = out.sweep.clone().expect("the sweep keeps its counts");
    assert_eq!((s.trials, s.passes, s.infra), (2, 1, 1), "{:?}", out.error);
    assert_eq!(out.trial_log[1].seed, 11);
    assert_eq!(out.trial_log[1].verdict, ReportedVerdict::Infra);
    assert!(s.is_consistent());
}

// ---- findings are handed over as they are judged

fn sweep_with_sink(
    rig: &Rig,
    first: u64,
    trials: u64,
    sink: hairspring_engine::backend::FindingSink,
    progress: &mut dyn FnMut(hairspring_engine::backend::Progress) -> bool,
) -> RunOutcome {
    let timings = Timings {
        trial_cap: HANG_CAP,
        ..quick()
    };
    DhyveBackend::with_settings(rig.host.clone(), timings, tiny_bounds())
        .run(
            &user_spec(rig, HANG_SECS),
            &sweep_request(first).with_finding_sink(sink),
            Budget {
                max_trials: trials,
                ..Budget::default()
            },
            progress,
        )
        .unwrap()
}

type Kept = std::sync::Arc<std::sync::Mutex<Vec<(u64, usize)>>>;

/// A sink that notes each finding's seed and how many VMs had been started when it arrived.
fn noting_sink(
    rig: &Rig,
    refuse_seed: Option<u64>,
) -> (hairspring_engine::backend::FindingSink, Kept) {
    let kept: Kept = Default::default();
    let starts_file = rig.fake.join("starts.log");
    let seen = kept.clone();
    let sink = hairspring_engine::backend::FindingSink::new(move |f| {
        let seed = Bundle::decode(&f.bundle).map_err(|e| e.to_string())?.seed;
        let started = std::fs::read_to_string(&starts_file)
            .unwrap_or_default()
            .lines()
            .count();
        if refuse_seed == Some(seed) {
            return Err("the disk is full".to_string());
        }
        seen.lock().unwrap().push((seed, started));
        Ok(())
    });
    (sink, kept)
}

#[test]
fn each_finding_is_handed_over_before_the_next_seed_starts() {
    let rig = Rig::new("ub-sink");
    rig.modes(&SWEEP_MODES);
    let (sink, kept) = noting_sink(&rig, None);
    let out = sweep_with_sink(&rig, 10, 6, sink, &mut |_| true);
    assert_eq!(out.status, RunStatus::Failed, "{:?}", out.error);
    // The prepare is the first start; seed 11 is the second trial (3 starts), 13 the fourth (5), 15 the sixth (7).
    assert_eq!(*kept.lock().unwrap(), vec![(11, 3), (13, 5), (15, 7)]);
}

#[test]
fn a_panic_in_a_later_trial_leaves_the_findings_before_it_with_their_sink() {
    let rig = Rig::new("ub-sink-panic");
    rig.modes(&SWEEP_MODES);
    let (sink, kept) = noting_sink(&rig, None);
    let mut calls = 0;
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        sweep_with_sink(&rig, 10, 10, sink, &mut |p| {
            calls += trial_reports(&p);
            assert!(calls < 6, "a bug in a later trial");
            true
        })
    }));
    assert!(caught.is_err(), "the panic did not get out");
    let seeds: Vec<u64> = kept.lock().unwrap().iter().map(|k| k.0).collect();
    assert_eq!(seeds, vec![11, 13]);
}

#[test]
fn a_finding_that_cannot_be_kept_ends_the_run_at_once_and_says_so() {
    let rig = Rig::new("ub-sink-refuses");
    rig.modes(&SWEEP_MODES);
    let (sink, kept) = noting_sink(&rig, Some(13));
    let out = sweep_with_sink(&rig, 10, 10, sink, &mut |_| true);
    let error = out.error.clone().expect("an error is said");
    assert!(
        error.contains("seed 13") && error.contains("the disk is full"),
        "{error}"
    );
    // Nothing started after the seed whose finding was refused (the prepare, then seeds 10 to 13).
    assert_eq!(rig.starts().len(), 5);
    // What was judged is kept, and the finding that could not be written is still in the result.
    assert_eq!(kept.lock().unwrap().len(), 1);
    assert_eq!(out.sweep.as_ref().map(|s| s.trials), Some(4));
    let seeds: Vec<u64> = out
        .failure
        .iter()
        .chain(&out.more_failures)
        .map(bundle_seed)
        .collect();
    assert_eq!(seeds, vec![11, 13]);
}

fn with_vm_keys(
    mut spec: hairspring_engine::config::TargetSpec,
    memory: Option<u32>,
    limit: Option<u64>,
) -> hairspring_engine::config::TargetSpec {
    if let TargetKind::Process {
        memory_mib,
        branch_limit,
        ..
    } = &mut spec.kind
    {
        *memory_mib = memory;
        *branch_limit = limit;
    }
    spec
}

#[test]
fn a_target_with_a_memory_and_a_branch_limit_starts_every_vm_with_them_and_the_finding_says_so() {
    let rig = Rig::new("ub-shape");
    rig.modes(&["user", "", "exit=3"]);
    let spec = with_vm_keys(user_spec(&rig, AMPLE_SECS), Some(1024), Some(3_000_000_000));
    let out = run_with(&rig, 4, quick(), spec);
    assert_eq!(out.status, RunStatus::Failed, "{:?}", out.error);
    let starts = rig.start_words();
    assert!(starts.len() >= 2, "{starts:?}");
    for words in &starts {
        let at = words.iter().position(|w| w == "-m").unwrap();
        assert_eq!(words[at + 1], "1024M", "{words:?}");
        assert!(
            words
                .iter()
                .any(|w| w == "deterministic.max_branches=3000000000"),
            "{words:?}"
        );
    }
    let bundle = Bundle::decode(&out.failure.unwrap().bundle).unwrap();
    assert_eq!(bundle.params["vm_memory"], "1024M");
    assert_eq!(bundle.params["branch_limit"], "3000000000");
}

#[test]
fn a_target_with_no_vm_keys_starts_the_vm_as_it_always_did() {
    let rig = Rig::new("ub-default-shape");
    rig.modes(&["user"]);
    let out = run(&rig, 1);
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    for words in rig.start_words() {
        let at = words.iter().position(|w| w == "-m").unwrap();
        assert_eq!(words[at + 1], "256M");
        assert!(words
            .iter()
            .any(|w| w == "deterministic.max_branches=4000000000"));
    }
}

#[test]
fn a_tree_too_big_for_the_memory_is_refused_before_any_vm_starts_with_the_memory_that_would_fit() {
    let rig = Rig::new("ub-toobig");
    rig.modes(&["user"]);
    let big = std::fs::File::create(rig.rootfs().join("big")).unwrap();
    big.set_len(130 * 1024 * 1024).unwrap();
    let out = run_with(&rig, 1, quick(), user_spec(&rig, AMPLE_SECS));
    assert_eq!(out.status, RunStatus::Error, "{out:?}");
    let text = out.error.unwrap();
    assert!(text.contains("`memory_mib` = 256"), "{text}");
    assert!(text.contains("a `memory_mib` of at least 384"), "{text}");
    assert!(rig.start_words().is_empty(), "a VM was started");
    assert!(images_left(&rig).is_empty());
    // With the memory it names, the same tree is accepted.
    let rig = Rig::new("ub-fits");
    rig.modes(&["user"]);
    let big = std::fs::File::create(rig.rootfs().join("big")).unwrap();
    big.set_len(130 * 1024 * 1024).unwrap();
    let spec = with_vm_keys(user_spec(&rig, AMPLE_SECS), Some(384), None);
    let out = run_with(&rig, 1, quick(), spec);
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
}

/// `len` bytes that do not compress (a splitmix64 stream).
fn noise(len: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut out = Vec::with_capacity(len + 8);
    while out.len() < len {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        out.extend_from_slice(&(z ^ (z >> 31)).to_le_bytes());
    }
    out.truncate(len);
    out
}

#[test]
fn files_that_fit_the_share_but_do_not_compress_are_refused_for_the_target_s_own_memory_before_any_vm_starts(
) {
    // 90 MiB is inside the 96 MiB share at 256 MiB, but the archive is as big, and 90 + 90 + the reserve is over 256.
    let rig = Rig::new("ub-noise");
    rig.modes(&["user"]);
    std::fs::write(rig.rootfs().join("noise"), noise(90 * 1024 * 1024)).unwrap();
    let out = run_with(&rig, 1, quick(), user_spec(&rig, AMPLE_SECS));
    assert_eq!(out.status, RunStatus::Error, "{out:?}");
    let text = out.error.unwrap();
    assert!(text.contains("`memory_mib` = 256"), "{text}");
    assert!(text.contains("`memory_mib` = 320 would do"), "{text}");
    assert!(rig.start_words().is_empty(), "a VM was started");
    assert!(images_left(&rig).is_empty());
}

/// Every file named `name` under `dir`.
fn find_named(dir: &std::path::Path, name: &str, found: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            find_named(&path, name, found);
        } else if path.file_name().is_some_and(|n| n == name) {
            found.push(path);
        }
    }
}

#[test]
fn a_trial_that_does_not_pass_leaves_no_copy_of_the_guests_memory_behind() {
    let rig = Rig::new("ub-statemem");
    rig.modes(&["user", "", "exit=3"]);
    let out = run(&rig, 4);
    assert_eq!(out.status, RunStatus::Failed, "{:?}", out.error);
    let mut found = Vec::new();
    find_named(&rig.host.state_dir, "state_mem.bin", &mut found);
    assert!(found.is_empty(), "left behind: {found:?}");
}

fn starts(rig: &Rig) -> usize {
    rig.start_words().len()
}

const WRONG_STOP: &str =
    "the machine did not stop at the count it was told to; this trial gives no answer (told 1000, stopped at 1007)";

#[test]
fn a_seed_whose_vm_did_not_stop_where_it_was_told_to_is_run_once_more_and_only_that_counts() {
    let rig = Rig::new("ub-wrong-once");
    rig.modes(&["user", "user", "user wrong_stop", "user exit=3", "user"]);
    rig.events(&["O HAIRSPRING_VIOLATION: from the first go"]);
    let backend = DhyveBackend::with_settings(rig.host.clone(), quick(), tiny_bounds());
    let budget = Budget {
        max_trials: 3,
        ..Budget::default()
    };
    let out = backend
        .run(
            &user_spec(&rig, AMPLE_SECS),
            &sweep_request(100),
            budget,
            &mut |_| true,
        )
        .unwrap();
    assert_eq!(out.trials, 3, "{:?}", out.error);
    assert_eq!(
        starts(&rig),
        5,
        "the prepare, three seeds, and one once more"
    );
    let seeds: Vec<u64> = out.trial_log.iter().map(|r| r.seed).collect();
    assert_eq!(seeds, [100, 101, 102]);
    assert!(out
        .trial_log
        .iter()
        .all(|r| r.verdict == ReportedVerdict::Violation));
    let said = backend.notices().join("\n");
    assert!(
        said.contains(&format!("seed 101: {WRONG_STOP}. It is run once more")),
        "{said}"
    );
}

#[test]
fn a_seed_whose_vm_did_so_twice_has_no_answer() {
    let rig = Rig::new("ub-wrong-twice");
    rig.modes(&["user", "user wrong_stop", "user wrong_stop", "user"]);
    rig.events(&["O HAIRSPRING_VIOLATION: not to be used"]);
    let out = run(&rig, 1);
    assert_eq!(out.status, RunStatus::Error);
    assert_eq!(out.error.as_deref(), Some(WRONG_STOP));
    assert!(out.failure.is_none());
    assert_eq!(starts(&rig), 3, "no third go");
}

#[test]
fn a_session_with_a_stamp_of_its_own_has_no_name_for_a_second_go() {
    let mut rig = Rig::new("ub-wrong-stamp");
    rig.host.session_stamp = Some(Stamp::from_counter(77));
    rig.modes(&["user", "user wrong_stop", "user"]);
    let out = run(&rig, 1);
    assert_eq!(out.error.as_deref(), Some(WRONG_STOP));
    assert_eq!(starts(&rig), 2);
}

#[test]
fn a_prepare_whose_vm_did_not_stop_where_it_was_told_to_says_so() {
    let rig = Rig::new("ub-wrong-prepare");
    rig.modes(&["user shutdown_exit=6"]);
    let out = run(&rig, 1);
    let said = "the machine did not stop at the count it was told to; this trial gives no answer";
    assert_eq!(out.error.as_deref(), Some(said));
    assert_eq!(out.trials, 0);
}
