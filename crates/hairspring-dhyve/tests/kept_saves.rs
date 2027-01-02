//! A save kept for the next run of the same input, through the backend against the fake VM programs: when it is used again, when
//! it is not, what is said, and how many are kept. Without the setting nothing is kept, as before.
mod common;
use common::{quick, tiny_bounds, user_spec, Rig, AMPLE_SECS, HANG_SECS};
use hairspring_dhyve::DhyveBackend;
use hairspring_engine::backend::{Backend, RunRequest};
use hairspring_engine::config::{Budget, CheckpointAt, TargetKind, TargetSpec};
use hairspring_engine::report::{RunOutcome, RunStatus};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn keeping(name: &str, saves: u32) -> Rig {
    let mut rig = Rig::new(name);
    rig.host.keep_saves = saves;
    rig.modes(&["user"; 12]);
    std::fs::write(rig.root.join("vmm.ko"), b"module").unwrap();
    host_says(&rig, &[]);
    for (name, value) in [
        ("hw.model", "A CPU"),
        ("kern.osrelease", "15.2"),
        ("kern.boottime", "{ sec = 1 }"),
    ] {
        sysctl_says(&rig, name, value);
    }
    rig
}

fn sysctl_says(rig: &Rig, name: &str, value: &str) {
    std::fs::write(rig.fake.join(format!("sysctl-{name}")), value).unwrap();
}

/// What the stand-in host answers: the module's file, so that the whole input is known, and `more`.
fn host_says(rig: &Rig, more: &[&str]) {
    let path = format!("kld_path={}", rig.root.join("vmm.ko").display());
    let mut lines = vec![path.as_str()];
    lines.extend(more);
    rig.ctl(&lines);
}

fn run(rig: &Rig, spec: &TargetSpec, seed: u64) -> (RunOutcome, Vec<String>) {
    let backend = DhyveBackend::with_settings(rig.host.clone(), quick(), tiny_bounds());
    let budget = Budget {
        max_trials: 2,
        ..Budget::default()
    };
    let out = backend
        .run(spec, &RunRequest::new("demo", seed), budget, &mut |_| true)
        .unwrap();
    (out, backend.notices())
}

fn passed(rig: &Rig, spec: &TargetSpec, seed: u64) -> Vec<String> {
    let (out, notices) = run(rig, spec, seed);
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    assert_eq!(out.trials, 2);
    notices
}

/// How many of the starts so far were prepares: a restore is given the checkpoint to start from.
fn prepares(rig: &Rig) -> usize {
    rig.starts().iter().filter(|l| l.contains("_r01 ")).count()
}

fn kept(rig: &Rig) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(rig.host.state_dir.join("kept")) else {
        return Vec::new();
    };
    entries.flatten().map(|e| e.path()).collect()
}

#[test]
fn without_the_setting_every_run_prepares_and_nothing_is_kept() {
    let rig = keeping("ks-off", 0);
    let spec = user_spec(&rig, AMPLE_SECS);
    passed(&rig, &spec, 100);
    passed(&rig, &spec, 100);
    assert_eq!(prepares(&rig), 2);
    assert!(kept(&rig).is_empty());
    assert!(rig.left("kern").is_empty(), "the checkpoints are gone");
}

#[test]
fn a_second_run_of_the_same_input_starts_from_the_kept_save_whatever_its_seeds() {
    let rig = keeping("ks-again", 2);
    let spec = user_spec(&rig, AMPLE_SECS);
    passed(&rig, &spec, 100);
    let notices = passed(&rig, &spec, 500);
    assert_eq!(prepares(&rig), 1, "{:?}", rig.starts());
    assert!(
        notices
            .iter()
            .any(|l| l.contains("kept from an earlier run")),
        "{notices:?}"
    );
    let starts = rig.starts();
    assert_eq!(starts.len(), 5, "{starts:?}");
    assert!(starts[0].contains("seed=0 "), "the prepare's: {starts:?}");
    assert!(starts[3].contains("seed=500 "), "{starts:?}");
    let mut names: Vec<_> = starts.iter().map(|l| l.split(' ').next()).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 5, "no VM name is used twice: {starts:?}");
}

#[test]
fn a_changed_program_is_prepared_anew() {
    let rig = keeping("ks-changed", 2);
    let spec = user_spec(&rig, AMPLE_SECS);
    passed(&rig, &spec, 100);
    std::fs::write(rig.root.join("rootfs/bin/extra"), b"new").unwrap();
    passed(&rig, &spec, 100);
    assert_eq!(prepares(&rig), 2);
    assert_eq!(kept(&rig).len(), 2);
}

#[test]
fn a_damaged_save_is_never_used_and_is_replaced() {
    for name in ["boot", "boot.kern", "boot.meta", "record"] {
        let rig = keeping("ks-damaged", 2);
        let spec = user_spec(&rig, AMPLE_SECS);
        passed(&rig, &spec, 100);
        let path = kept(&rig)[0].join(name);
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[0] ^= 1;
        std::fs::write(&path, bytes).unwrap();
        let notices = passed(&rig, &spec, 100);
        assert_eq!(prepares(&rig), 2, "{name}");
        assert!(
            notices.iter().any(|l| l.contains("was not used")),
            "{name}: {notices:?}"
        );
        passed(&rig, &spec, 100);
        assert_eq!(prepares(&rig), 2, "{name}: the new save is used");
        assert_eq!(kept(&rig).len(), 1);
    }
}

#[test]
fn a_save_from_before_starts_were_checked_is_made_anew_once_and_then_used() {
    let rig = keeping("ks-unchecked", 2);
    let spec = user_spec(&rig, AMPLE_SECS);
    passed(&rig, &spec, 100);
    // As the version before wrote it: whole, with a checksum that is right.
    let path = kept(&rig)[0].join("record");
    let record = std::fs::read_to_string(&path).unwrap();
    let (body, _) = record.trim_end().rsplit_once('\n').unwrap();
    let old = format!("{body}\n").replace("kept v2", "kept v1");
    let sum = hairspring_core::point::encoding::sha256_hex(old.as_bytes());
    std::fs::write(&path, format!("{old}{sum}\n")).unwrap();
    let notices = passed(&rig, &spec, 100);
    let why = "was not used: it was made before the start of a save was checked; preparing again";
    let said = notices.iter().filter(|l| l.contains(why)).count();
    assert_eq!(said, 1, "{notices:?}");
    assert_eq!(prepares(&rig), 2);
    let notices = passed(&rig, &spec, 100);
    assert_eq!(prepares(&rig), 2, "the new save is used: {notices:?}");
    assert_eq!(kept(&rig).len(), 1);
}

#[test]
fn no_more_than_the_number_asked_for_are_kept_and_the_one_used_longest_ago_goes() {
    let rig = keeping("ks-limit", 1);
    let spec = user_spec(&rig, AMPLE_SECS);
    passed(&rig, &spec, 100);
    let first = kept(&rig);
    std::fs::write(rig.root.join("rootfs/bin/extra"), b"new").unwrap();
    passed(&rig, &spec, 100);
    let second = kept(&rig);
    assert_eq!(second.len(), 1);
    assert_ne!(first, second);
}

#[test]
fn a_prepare_that_failed_leaves_no_save() {
    let rig = keeping("ks-failed", 2);
    rig.modes(&["user no_connect"]);
    let backend = DhyveBackend::with_settings(
        rig.host.clone(),
        common::quick_for(&["no_connect"]),
        tiny_bounds(),
    );
    let out = backend
        .run(
            &user_spec(&rig, AMPLE_SECS),
            &RunRequest::new("demo", 100),
            Budget::default(),
            &mut |_| true,
        )
        .unwrap();
    assert_eq!(out.status, RunStatus::Error);
    assert!(kept(&rig).is_empty());
}

#[test]
fn a_failing_seed_found_from_a_kept_save_says_so_in_its_bundle() {
    let rig = keeping("ks-bundle", 2);
    let spec = user_spec(&rig, AMPLE_SECS);
    passed(&rig, &spec, 100);
    rig.events(&["O HAIRSPRING_VIOLATION: planted"]);
    let (out, _) = run(&rig, &spec, 100);
    assert_eq!(prepares(&rig), 1);
    assert_eq!(out.status, RunStatus::Failed, "{:?}", out.error);
    let bundle = hairspring_core::bundle::Bundle::decode(&out.failure.unwrap().bundle).unwrap();
    assert_eq!(bundle.params.get("checkpoint_kept").unwrap(), "reused");
}

#[test]
fn a_session_with_its_own_stamp_keeps_nothing() {
    let mut rig = keeping("ks-stamp", 2);
    rig.host.session_stamp =
        Some(hairspring_dhyve::vmname::Stamp::parse(common::DRIVER_STAMP).unwrap());
    let notices = passed(&rig, &user_spec(&rig, AMPLE_SECS), 100);
    assert!(kept(&rig).is_empty());
    assert!(
        notices.iter().any(|l| l.contains("HAIRSPRING_DHYVE_STAMP")),
        "{notices:?}"
    );
}

#[test]
fn an_input_with_an_unknown_part_is_neither_kept_nor_looked_up() {
    let rig = keeping("ks-unknown", 2);
    rig.ctl(&["x=1"]);
    let spec = user_spec(&rig, AMPLE_SECS);
    passed(&rig, &spec, 100);
    let notices = passed(&rig, &spec, 100);
    assert_eq!(prepares(&rig), 2);
    assert!(kept(&rig).is_empty());
    assert!(
        notices.iter().any(|l| l.contains("`vmm_module_sha256`")),
        "{notices:?}"
    );
}

#[test]
fn a_module_that_was_loaded_again_is_another_host_and_the_save_is_not_used() {
    let rig = keeping("ks-module", 2);
    let spec = user_spec(&rig, AMPLE_SECS);
    passed(&rig, &spec, 100);
    host_says(&rig, &["kld_line= 9 1 0xffffffff83000000 4b000 vmm.ko"]);
    let notices = passed(&rig, &spec, 100);
    assert_eq!(prepares(&rig), 2);
    assert!(
        notices.iter().any(|l| l.contains("the module or the host")),
        "{notices:?}"
    );
}

#[test]
fn a_kept_save_outlives_a_run_that_was_cancelled() {
    let rig = keeping("ks-cancel", 2);
    let spec = user_spec(&rig, AMPLE_SECS);
    let backend = DhyveBackend::with_settings(rig.host.clone(), quick(), tiny_bounds());
    let out = backend
        .run(
            &spec,
            &RunRequest::new("demo", 100),
            Budget::default(),
            &mut |p| !p.message.starts_with("trial"),
        )
        .unwrap();
    assert_eq!(out.status, RunStatus::Error);
    passed(&rig, &spec, 100);
    assert_eq!(prepares(&rig), 1);
}

/// The built image of the run in progress.
fn image_of(rig: &Rig) -> std::path::PathBuf {
    let dir = rig.host.state_dir.join("images");
    let mut found = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path());
    found.next().unwrap()
}

#[test]
fn an_input_that_changed_while_the_run_prepared_is_not_kept_under_the_id_it_had() {
    a_file_that_changes_during_the_prepare("ks-swap", |rig| rig.host.kernel.clone());
}

#[test]
fn an_image_that_changed_while_the_run_prepared_is_not_kept_under_the_id_it_had() {
    a_file_that_changes_during_the_prepare("ks-swap-image", image_of);
}

fn a_file_that_changes_during_the_prepare(name: &str, file: fn(&Rig) -> std::path::PathBuf) {
    let rig = keeping(name, 2);
    rig.events(&["O HAIRSPRING_VIOLATION: planted"]);
    let spec = user_spec(&rig, AMPLE_SECS);
    let backend = DhyveBackend::with_settings(rig.host.clone(), quick(), tiny_bounds());
    let out = std::thread::scope(|scope| {
        let watcher = scope.spawn(|| {
            let until = Instant::now() + Duration::from_secs(20);
            while !backend
                .notices()
                .iter()
                .any(|l| l.starts_with("dhyve input"))
            {
                assert!(Instant::now() < until, "the run never named its input");
                std::thread::yield_now();
            }
            std::fs::write(file(&rig), b"another file").unwrap();
        });
        let out = backend
            .run(
                &spec,
                &RunRequest::new("demo", 100),
                Budget {
                    max_trials: 2,
                    ..Budget::default()
                },
                &mut |_| true,
            )
            .unwrap();
        watcher.join().unwrap();
        out
    });
    assert_eq!(out.status, RunStatus::Failed, "{:?}", out.error);
    assert!(kept(&rig).is_empty(), "{:?}", backend.notices());
    let bundle = hairspring_core::bundle::Bundle::decode(&out.failure.unwrap().bundle).unwrap();
    assert_eq!(
        bundle.params.get("checkpoint_kept"),
        None,
        "nothing was kept, and the bundle does not say so"
    );
}

#[test]
fn a_save_that_no_seed_could_be_restored_from_is_not_kept() {
    let rig = keeping("ks-unrestorable", 2);
    rig.modes(&["user", "user rip_mismatch", "user", "user", "user"]);
    let spec = user_spec(&rig, AMPLE_SECS);
    let (out, notices) = run(&rig, &spec, 100);
    assert_eq!(out.status, RunStatus::Error);
    assert!(kept(&rig).is_empty());
    assert!(notices.iter().any(|l| l.contains("removed")), "{notices:?}");
    passed(&rig, &spec, 100);
    assert_eq!(prepares(&rig), 2, "the next run prepares again");
}

#[test]
fn a_kept_save_that_stops_being_restorable_is_removed_but_one_that_gave_a_verdict_stays() {
    let rig = keeping("ks-later", 2);
    rig.modes(&[
        "user",
        "user",
        "user", // a good run
        "user",
        "user rip_mismatch", // one verdict, then a host error
        "user rip_mismatch", // no verdict at all
    ]);
    let spec = user_spec(&rig, AMPLE_SECS);
    passed(&rig, &spec, 100);
    assert_eq!(run(&rig, &spec, 100).0.status, RunStatus::Error);
    assert_eq!(kept(&rig).len(), 1, "a seed was judged from it");
    assert_eq!(run(&rig, &spec, 100).0.status, RunStatus::Error);
    assert!(kept(&rig).is_empty());
    assert_eq!(prepares(&rig), 1);
}

#[test]
fn a_save_made_on_another_host_core_is_not_used_and_is_replaced() {
    let mut rig = keeping("ks-core", 2);
    let spec = user_spec(&rig, AMPLE_SECS);
    passed(&rig, &spec, 100);
    rig.host.core = 3;
    let notices = passed(&rig, &spec, 100);
    assert_eq!(prepares(&rig), 2);
    assert!(
        notices
            .iter()
            .any(|l| l.contains("the host is not the one")),
        "{notices:?}"
    );
    passed(&rig, &spec, 100);
    assert_eq!(prepares(&rig), 2, "the new save is used on its own core");
    assert_eq!(kept(&rig).len(), 1, "the core is not in the input id");
}

#[test]
fn a_host_that_differs_or_cannot_be_named_does_not_use_the_save() {
    for name in ["hw.model", "kern.osrelease", "kern.boottime"] {
        let rig = keeping("ks-host", 2);
        let spec = user_spec(&rig, AMPLE_SECS);
        passed(&rig, &spec, 100);
        sysctl_says(&rig, name, "another");
        passed(&rig, &spec, 100);
        assert_eq!(prepares(&rig), 2, "{name} changed");
        std::fs::remove_file(rig.fake.join(format!("sysctl-{name}"))).unwrap();
        let notices = passed(&rig, &spec, 100);
        assert_eq!(prepares(&rig), 3, "{name} is not known");
        assert!(
            notices.iter().any(|l| l.contains("is not known")),
            "{name}: {notices:?}"
        );
    }
}

#[test]
fn a_ready_program_is_kept_too_and_a_long_sweep_from_its_save_uses_no_name_twice() {
    let rig = keeping("ks-ready", 2);
    std::fs::write(
        rig.root.join("img/initrd"),
        b"busybox HS_SEED_READ init HS_READY_FILE end",
    )
    .unwrap();
    rig.modes(&["user"; 120]);
    let mut spec = user_spec(&rig, AMPLE_SECS);
    if let TargetKind::Process { checkpoint_at, .. } = &mut spec.kind {
        *checkpoint_at = Some(CheckpointAt::Ready);
    }
    passed(&rig, &spec, 100);
    let backend = DhyveBackend::with_settings(rig.host.clone(), quick(), tiny_bounds());
    let budget = Budget {
        max_trials: 101,
        wall_secs: 600,
        ..Budget::default()
    };
    let out = backend
        .run(&spec, &RunRequest::new("demo", 500), budget, &mut |_| true)
        .unwrap();
    assert_eq!((out.status, out.trials), (RunStatus::Passed, 101));
    // Only a prepare is given seed 0. (Past r99 each trial is the r01 of a stamp of its own.)
    let zero = rig
        .starts()
        .iter()
        .filter(|l| l.contains(" seed=0 "))
        .count();
    assert_eq!(zero, 1, "one prepare for both runs");
    let mut names: Vec<_> = rig.starts();
    let all = names.len();
    names
        .iter_mut()
        .for_each(|l| *l = l.split(' ').next().unwrap().to_string());
    names.sort();
    names.dedup();
    assert_eq!(names.len(), all);
}

#[test]
fn a_host_error_before_a_restore_starts_does_not_cost_a_good_save() {
    let rig = keeping("ks-refused", 2);
    let spec = user_spec(&rig, AMPLE_SECS);
    passed(&rig, &spec, 100);
    let open_to_all = |yes: bool| {
        let mode = if yes { 0o777 } else { 0o700 };
        std::fs::set_permissions(&rig.host.run_dir, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    let backend = DhyveBackend::with_settings(rig.host.clone(), quick(), tiny_bounds());
    let out = backend
        .run(
            &spec,
            &RunRequest::new("demo", 100),
            Budget::default(),
            &mut |_| {
                // Called right before the first seed: the backend then refuses to start a VM.
                open_to_all(true);
                true
            },
        )
        .unwrap();
    open_to_all(false);
    assert_eq!((out.status, rig.starts().len()), (RunStatus::Error, 3));
    assert_eq!(kept(&rig).len(), 1, "{:?}", backend.notices());
    passed(&rig, &spec, 100);
    assert_eq!(prepares(&rig), 1);
}

#[test]
fn a_run_that_got_no_result_from_a_kept_save_names_it_and_leaves_it() {
    let rig = keeping("ks-hang", 2);
    rig.modes(&["user", "user", "user", "user hang", "user hang"]);
    let spec = user_spec(&rig, HANG_SECS);
    passed(&rig, &spec, 100);
    let (out, notices) = run(&rig, &spec, 100);
    assert_eq!(out.status, RunStatus::Error);
    let dir = kept(&rig)[0].display().to_string();
    assert!(notices.iter().any(|l| l.contains(&dir)), "{notices:?}");
}

#[test]
fn a_run_whose_output_was_cut_says_so_and_does_not_speak_of_a_hang_or_of_deleting_the_save() {
    let rig = keeping("ks-cut", 2);
    let spec = user_spec(&rig, AMPLE_SECS);
    passed(&rig, &spec, 100);
    rig.events(&["HS_CUT"]);
    let (out, notices) = run(&rig, &spec, 100);
    assert_eq!(out.status, RunStatus::Error);
    let error = out.error.unwrap();
    assert!(error.contains("more output than was kept"), "{error}");
    assert!(!notices.iter().any(|l| l.contains("hang")), "{notices:?}");
    assert!(!notices.iter().any(|l| l.contains("delete")), "{notices:?}");
    assert_eq!(kept(&rig).len(), 1);
}

#[test]
fn a_run_whose_seeds_used_all_their_branches_still_gets_the_advice_about_a_hang() {
    let rig = keeping("ks-limit", 2);
    rig.modes(&["user", "user", "user", "user limit_log", "user limit_log"]);
    let spec = user_spec(&rig, AMPLE_SECS);
    passed(&rig, &spec, 100);
    let (out, notices) = run(&rig, &spec, 100);
    let error = out.error.unwrap();
    assert!(error.contains("instruction budget"), "{error}");
    assert!(notices.iter().any(|l| l.contains("hang")), "{notices:?}");
}

#[test]
fn a_save_is_left_when_the_output_of_one_seed_was_cut_and_another_met_a_host_error() {
    let rig = keeping("ks-cut-mixed", 2);
    rig.modes(&["user", "user", "user", "user", "user rip_mismatch"]);
    let spec = user_spec(&rig, AMPLE_SECS);
    passed(&rig, &spec, 100);
    rig.events(&["HS_CUT"]);
    let (out, notices) = run(&rig, &spec, 100);
    assert_eq!(out.status, RunStatus::Error);
    assert_eq!(rig.starts().len(), 5, "both seeds were started");
    assert_eq!(kept(&rig).len(), 1, "{notices:?}");
}

#[test]
fn a_save_is_left_when_one_seed_hung_and_another_met_a_host_error() {
    let rig = keeping("ks-mixed", 2);
    rig.modes(&["user", "user hang", "user rip_mismatch"]);
    let (out, notices) = run(&rig, &user_spec(&rig, HANG_SECS), 100);
    assert_eq!(out.status, RunStatus::Error);
    assert_eq!(rig.starts().len(), 3, "both seeds were started");
    let dir = kept(&rig)[0].display().to_string();
    assert!(notices.iter().any(|l| l.contains(&dir)), "{notices:?}");
}

#[test]
fn a_run_whose_every_machine_stopped_at_a_wrong_count_leaves_the_save() {
    let rig = keeping("ks-wrong", 2);
    let spec = user_spec(&rig, AMPLE_SECS);
    // The save is made, and both goes of the only seed judged from it stop at a wrong count.
    rig.modes(&[
        "user",
        "user wrong_stop",
        "user wrong_stop",
        "user wrong_stop",
        "user wrong_stop",
        "user",
        "user",
    ]);
    for from in ["the save this run made", "the save it found"] {
        let (out, notices) = run(&rig, &spec, 100);
        assert_eq!(out.status, RunStatus::Error);
        assert_eq!(kept(&rig).len(), 1, "{from}: {notices:?}");
        assert!(!notices.iter().any(|l| l.contains("removed")), "{from}");
        let dir = kept(&rig)[0].display().to_string();
        let named: Vec<_> = notices.iter().filter(|l| l.contains(&dir)).collect();
        assert_eq!(named.len(), 1, "{from}: {notices:?}");
        assert!(named[0].contains("did not stop at the count"), "{named:?}");
        assert!(!named[0].contains("hang"), "{named:?}");
    }
    passed(&rig, &spec, 100);
    // The save was good all along. (A second go has the first name of a stamp too, so `prepares` would count it.)
    assert_eq!(rig.starts().len(), 7, "one prepare, four goes, two passes");
}

#[test]
fn a_wrong_count_does_not_save_a_save_that_a_host_error_speaks_against() {
    let rig = keeping("ks-wrong-mixed", 2);
    rig.modes(&["user", "user wrong_stop", "user rip_mismatch"]);
    let (out, notices) = run(&rig, &user_spec(&rig, AMPLE_SECS), 100);
    assert_eq!(out.status, RunStatus::Error);
    assert!(kept(&rig).is_empty(), "{notices:?}");
}

#[test]
fn a_program_that_lacks_a_library_does_not_cost_the_save_it_ran_from() {
    let rig = keeping("ks-library", 2);
    rig.modes(&["user", "user exit=127"]);
    rig.events(&["E /bin/app: error while loading shared libraries: libx.so.1: cannot open shared object file: No such file or directory"]);
    let (out, notices) = run(&rig, &user_spec(&rig, AMPLE_SECS), 100);
    assert_eq!(out.status, RunStatus::Error);
    let text = out.error.unwrap();
    assert!(text.contains("shared library"), "{text}");
    assert_eq!(kept(&rig).len(), 1, "{notices:?}");
}

#[test]
fn a_save_that_could_not_start_the_program_is_not_kept() {
    let rig = keeping("ks-launch", 2);
    rig.modes(&["user", "user no_exit"]);
    rig.events(&["HS_LAUNCH_FAIL fwcfg 0"]);
    let (out, notices) = run(&rig, &user_spec(&rig, AMPLE_SECS), 100);
    assert_eq!(out.status, RunStatus::Error);
    let text = out.error.unwrap();
    assert!(text.contains("could not be started"), "{text}");
    assert_eq!(rig.starts().len(), 2, "it failed in the first seed");
    assert!(kept(&rig).is_empty(), "{notices:?}");
}
