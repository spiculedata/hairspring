//! Running other seeds from a chosen moment of a finished trial, through the backend against the fake VM programs. The fake's
//! `timeline` guest writes a line at a branch count and holds its seed in the memory that a save copies, so a run that went on
//! from a save can be told from one that did not.
mod common;
use common::{quick, tiny_bounds, user_spec, Rig};
use hairspring_core::bundle::Bundle;
use hairspring_dhyve::DhyveBackend;
use hairspring_engine::ask::{Ask, What};
use hairspring_engine::backend::{Backend, Progress, ReplayOptions, RunRequest};
use hairspring_engine::branch::{BranchRequest, BranchStep, PointAt};
use hairspring_engine::config::{Budget, CheckpointAt, TargetKind, TargetSpec};
use hairspring_engine::confirm::ConfirmRequest;
use hairspring_engine::mode::RunMode;
use hairspring_engine::report::{RunOutcome, RunStatus};
use hairspring_engine::trial_log::ReportedVerdict;

const IMAGE: &[u8] = b"busybox HS_SEED_READ init HS_READY_FILE HS_BRANCH end";
/// The program: a line at the start, one half way, one late, and its end.
const PROGRAM: &str = "\
200 O started {seed}
4000 O half way {seed}
9000 O late {seed}
20000 exit
";
const PARENT_SEED: u64 = 102;

fn rig(name: &str) -> Rig {
    let rig = Rig::new(name);
    std::fs::write(rig.root.join("img/initrd"), IMAGE).unwrap();
    std::fs::write(rig.fake.join("timeline"), PROGRAM).unwrap();
    rig.ctl(&["cpu_entry=long"]);
    rig.modes(&["user timeline"]);
    rig
}

fn spec(rig: &Rig) -> TargetSpec {
    let mut spec = user_spec(rig, 5);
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

fn run_saying(
    rig: &Rig,
    spec: &TargetSpec,
    request: RunRequest,
    seeds: u64,
    progress: &mut dyn FnMut(Progress) -> bool,
) -> RunOutcome {
    DhyveBackend::with_settings(rig.host.clone(), quick(), tiny_bounds())
        .run(
            spec,
            &request.with_mode(RunMode::Sweep),
            Budget {
                max_trials: seeds,
                ..Budget::default()
            },
            progress,
        )
        .unwrap()
}

fn run(rig: &Rig, spec: &TargetSpec, request: RunRequest, seeds: u64) -> RunOutcome {
    run_saying(rig, spec, request, seeds, &mut |_| true)
}

/// The first run, seeds 101 to 103, and a request to branch from its second trial.
fn parent(rig: &Rig, spec: &TargetSpec) -> (RunOutcome, BranchRequest) {
    let out = run(rig, spec, RunRequest::new("demo", 101), 3);
    assert_ne!(out.status, RunStatus::Error, "{:?}", out.error);
    let trial = &out.trial_log[1];
    assert_eq!(trial.seed, PARENT_SEED);
    let request = BranchRequest {
        run_id: "run_a".into(),
        trial: 1,
        run_seed: 101,
        input_id: out.saved_point.as_ref().unwrap().input_id.clone(),
        save_count: out.saved_point.as_ref().unwrap().save_count,
        steps: vec![BranchStep {
            seed: PARENT_SEED,
            at: PointAt::Branches(5000),
            verdict: trial.verdict,
            reason: trial.reason.clone(),
            behaviour: trial.behaviour_hash.clone(),
        }],
        check_only: false,
        ask: None,
    };
    (out, request)
}

fn after_line(text: &str) -> PointAt {
    PointAt::AfterLine {
        text: text.into(),
        occurrence: 1,
    }
}

/// Every following start gets these words, the prepare as well.
fn from_now(rig: &Rig, starts: &[&str]) {
    let _ = std::fs::remove_file(rig.fake.join("bhyve.count"));
    rig.modes(starts);
}

fn error_of(out: &RunOutcome) -> String {
    assert_eq!(out.status, RunStatus::Error, "{out:?}");
    assert!(out.trial_log.is_empty(), "no seed may be counted: {out:?}");
    assert!(
        out.saved_point.as_ref().is_none_or(|s| s.branch.is_none()),
        "a refused branch has no receipt"
    );
    out.error.clone().unwrap()
}

const LIMIT: &str = "deterministic.max_branches";

/// What each of `starts` was given for `key`.
fn given_for(starts: &[Vec<String>], key: &str) -> Vec<String> {
    let value = |w: &Vec<String>| {
        w.iter()
            .find_map(|x| x.strip_prefix(&format!("{key}=")).map(String::from))
    };
    starts.iter().map(|w| value(w).unwrap()).collect()
}

/// The folders of single runs that are still there, by name.
fn run_folders(rig: &Rig) -> Vec<String> {
    let entries = |dir: std::path::PathBuf| std::fs::read_dir(dir).into_iter().flatten().flatten();
    entries(rig.host.state_dir.join("runs"))
        .flat_map(|stamp| entries(stamp.path()))
        .map(|e| e.path().display().to_string())
        .collect()
}

fn nothing_left(rig: &Rig) {
    assert!(rig.vms().is_empty(), "{:?}", rig.vms());
    for ext in ["kern", "meta", "cpio"] {
        assert!(rig.left(ext).is_empty(), "{:?}", rig.left(ext));
    }
}

#[test]
fn other_seeds_run_from_the_point_after_the_trial_was_repeated_and_checked() {
    let rig = rig("bp-good");
    let spec = spec(&rig);
    let (_, request) = parent(&rig, &spec);
    let before = rig.trials().len();
    from_now(&rig, &["user timeline", "timeline exit_odd"]);
    let mut said = Vec::new();
    let out = run_saying(
        &rig,
        &spec,
        RunRequest::new("demo", 200).with_branch(request.clone()),
        4,
        &mut |p| {
            said.push(p.message);
            true
        },
    );
    assert_eq!(out.status, RunStatus::Failed, "{:?}", out.error);
    let verdicts: Vec<_> = out.trial_log.iter().map(|t| (t.seed, t.verdict)).collect();
    use ReportedVerdict::{Pass, Violation};
    assert_eq!(
        verdicts,
        [(200, Pass), (201, Violation), (202, Pass), (203, Violation)]
    );
    let saved = out.saved_point.clone().unwrap();
    assert!(saved.answers(&request), "{saved:?}");
    let receipt = saved.branch.unwrap();
    assert_eq!(
        (receipt.steps[0].seed, receipt.steps[0].branches),
        (PARENT_SEED, 5000)
    );
    assert_eq!(receipt.line.as_deref(), Some("half way 102"));
    assert!(receipt.same_devices);
    // The trial, its stop and its second half, then the seeds, which all start at the point.
    let starts: Vec<String> = rig.trials()[before..].to_vec();
    let from: Vec<&str> = starts
        .iter()
        .map(|l| l.split(" name=").next().unwrap())
        .collect();
    assert_eq!(
        from,
        [
            "seed=102 from=395000 look=0",
            "seed=102 from=395000 look=0",
            "seed=102 from=400000 look=0",
            "seed=200 from=400000 look=1",
            "seed=201 from=400000 look=1",
            "seed=202 from=400000 look=1",
            "seed=203 from=400000 look=1",
        ]
    );
    assert!(said.iter().any(|m| m.contains("repeating the trial")));
    let bundle = &out.failure.unwrap().bundle;
    let bundle = Bundle::decode(bundle).unwrap();
    assert_eq!(bundle.params["branch_of"], "run_a/1");
    nothing_left(&rig);
}

#[test]
fn a_seed_from_the_point_is_judged_on_the_whole_output_and_keeps_the_limit_of_the_first_trial() {
    let rig = rig("bp-limit");
    let spec = spec(&rig);
    let (_, request) = parent(&rig, &spec);
    let before = rig.start_words().len();
    let out = run(
        &rig,
        &spec,
        RunRequest::new("demo", 200).with_branch(request),
        2,
    );
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    let starts = &rig.start_words()[before + 1..];
    assert_eq!(
        given_for(starts, LIMIT),
        [
            "4000395000",
            "400000",
            "4000395000",
            "4000395000",
            "4000395000"
        ]
    );
    let kinds = given_for(starts, "dhyve.director.restore.kind");
    assert_eq!(kinds, ["ready", "ready", "fence", "fence", "fence"]);
}

#[test]
fn a_point_can_be_an_output_line_and_the_lines_can_be_listed_first() {
    let rig = rig("bp-line");
    let spec = spec(&rig);
    let (_, mut request) = parent(&rig, &spec);
    request.check_only = true;
    let starts = rig.start_words().len();
    let out = run(
        &rig,
        &spec,
        RunRequest::new("demo", 0).with_branch(request.clone()),
        1,
    );
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    assert_eq!(
        rig.start_words().len(),
        starts + 2,
        "a prepare and one trial"
    );
    let lines: Vec<_> = out
        .saved_point
        .unwrap()
        .lines
        .into_iter()
        .map(|l| (l.branches, l.text))
        .collect();
    assert_eq!(
        lines,
        [
            (201, "started 102".to_string()),
            (4001, "half way 102".to_string()),
            (9001, "late 102".to_string())
        ]
    );
    request.check_only = false;
    request.steps[0].at = after_line("half way");
    let out = run(
        &rig,
        &spec,
        RunRequest::new("demo", 200).with_branch(request.clone()),
        1,
    );
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    let saved = out.saved_point.unwrap();
    assert!(saved.answers(&request));
    let receipt = saved.branch.unwrap();
    assert_eq!(receipt.steps[0].branches, 4001);
    assert_eq!(receipt.line.as_deref(), Some("half way 102"));
    nothing_left(&rig);
}

#[test]
fn a_branch_of_a_branch_goes_through_both_points() {
    let rig = rig("bp-two");
    let spec = spec(&rig);
    let (_, first) = parent(&rig, &spec);
    let one = run(
        &rig,
        &spec,
        RunRequest::new("demo", 200).with_branch(first.clone()),
        2,
    );
    assert_eq!(one.status, RunStatus::Passed, "{:?}", one.error);
    let mut second = first;
    second.run_id = "run_b".into();
    second.steps.push(BranchStep {
        seed: 201,
        at: after_line("late 201"),
        verdict: one.trial_log[1].verdict,
        reason: one.trial_log[1].reason.clone(),
        behaviour: one.trial_log[1].behaviour_hash.clone(),
    });
    let before = rig.trials().len();
    let out = run(
        &rig,
        &spec,
        RunRequest::new("demo", 300).with_branch(second.clone()),
        2,
    );
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    let saved = out.saved_point.unwrap();
    assert!(saved.answers(&second), "{saved:?}");
    let steps: Vec<_> = saved
        .branch
        .unwrap()
        .steps
        .iter()
        .map(|s| (s.seed, s.branches))
        .collect();
    // The second count starts at the first point.
    assert_eq!(steps, [(102, 5000), (201, 4001)]);
    let from: Vec<String> = rig.trials()[before..]
        .iter()
        .map(|l| l.split(" name=").next().unwrap().to_string())
        .collect();
    assert_eq!(
        from,
        [
            "seed=102 from=395000 look=0",
            "seed=102 from=395000 look=0",
            "seed=102 from=400000 look=0",
            "seed=201 from=400000 look=1",
            "seed=201 from=400000 look=1",
            "seed=201 from=404001 look=1",
            "seed=300 from=404001 look=2",
            "seed=301 from=404001 look=2",
        ]
    );
    nothing_left(&rig);
}

#[test]
fn a_point_inside_a_line_joins_the_two_halves() {
    let rig = rig("bp-half");
    let spec = spec(&rig);
    let (_, mut request) = parent(&rig, &spec);
    // `O half way 102` ends at 4000 and is fifteen bytes long.
    request.steps[0].at = PointAt::Branches(3994);
    let out = run(
        &rig,
        &spec,
        RunRequest::new("demo", 200).with_branch(request),
        1,
    );
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    let line = out.saved_point.unwrap().branch.unwrap().line;
    assert_eq!(line.as_deref(), Some("started 102"));
}

#[test]
fn nothing_runs_from_a_trial_that_is_not_the_same_again() {
    let cases = [
        ("bp-dout", 2, "timeline drift_line", "its output differs"),
        ("bp-dmem", 2, "timeline drift_mem", "memory at the end"),
        ("bp-dreg", 2, "timeline drift_regs", "registers at the end"),
        (
            "bp-dend",
            2,
            "timeline drift_end",
            "branch count at the end",
        ),
    ];
    for (name, at, words, says) in cases {
        let rig = rig(name);
        let spec = spec(&rig);
        let (_, request) = parent(&rig, &spec);
        let mut starts = vec!["user timeline", "timeline", "timeline"];
        starts.truncate(at + 1);
        starts.push(words);
        from_now(&rig, &starts);
        let count = rig.start_words().len();
        let out = run(
            &rig,
            &spec,
            RunRequest::new("demo", 200).with_branch(request),
            2,
        );
        let text = error_of(&out);
        assert!(text.contains(says), "{name}: {text}");
        assert!(text.contains("did not go on"), "{name}: {text}");
        assert_eq!(rig.start_words().len(), count + 4, "{name}: no seed ran");
        nothing_left(&rig);
    }
}

#[test]
fn devices_that_differ_are_said_and_do_not_refuse_the_branch() {
    let rig = rig("bp-dev");
    let spec = spec(&rig);
    let (_, request) = parent(&rig, &spec);
    from_now(&rig, &["user timeline", "timeline drift_devices"]);
    let out = run(
        &rig,
        &spec,
        RunRequest::new("demo", 200).with_branch(request),
        1,
    );
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    assert!(
        !out.saved_point
            .as_ref()
            .unwrap()
            .branch
            .as_ref()
            .unwrap()
            .same_devices
    );
    assert!(
        out.warnings.iter().any(|w| w.contains("devices")),
        "{:?}",
        out.warnings
    );
}

/// The repeat is checked against what the first run stored, not only against its own second half.
#[test]
fn a_repeat_that_ends_the_same_way_with_another_behaviour_refuses_the_branch() {
    let other_line = PROGRAM.replace("O late {seed}", "O  ate {seed}");
    let other_end = PROGRAM.replace("20000 exit", "20001 exit");
    for (name, program, words, says) in [
        ("bp-rout", other_line.as_str(), "timeline", "output"),
        (
            "bp-rend",
            other_end.as_str(),
            "timeline",
            "branch count at the end",
        ),
        (
            "bp-rreg",
            PROGRAM,
            "timeline first_drift_regs",
            "registers at the end",
        ),
        (
            "bp-rmem",
            PROGRAM,
            "timeline first_drift_mem",
            "memory at the end",
        ),
    ] {
        let rig = rig(name);
        let spec = spec(&rig);
        let (_, request) = parent(&rig, &spec);
        std::fs::write(rig.fake.join("timeline"), program).unwrap();
        for check_only in [false, true] {
            from_now(&rig, &["user timeline", words]);
            let starts = rig.start_words().len();
            let mut request = request.clone();
            request.check_only = check_only;
            let asked = RunRequest::new("demo", 200).with_branch(request);
            let text = error_of(&run(&rig, &spec, asked, 2));
            assert!(text.contains("is not the stored trial"), "{name}: {text}");
            assert!(text.contains(says), "{name}: {text}");
            assert_eq!(
                rig.start_words().len(),
                starts + 2,
                "{name}: a prepare and the repeat"
            );
        }
        nothing_left(&rig);
    }
}

#[test]
fn a_save_at_another_count_is_refused_before_the_trial_is_repeated() {
    let rig = rig("bp-count");
    let spec = spec(&rig);
    let (_, request) = parent(&rig, &spec);
    from_now(&rig, &["user timeline count=395007", "timeline"]);
    let starts = rig.start_words().len();
    let asked = RunRequest::new("demo", 200).with_branch(request);
    let text = error_of(&run(&rig, &spec, asked, 2));
    assert!(text.contains("395000 then, 395007 now"), "{text}");
    assert_eq!(rig.start_words().len(), starts + 1, "only the prepare");
}

#[test]
fn only_a_target_with_branch_points_stores_how_its_trials_behaved() {
    let rig = rig("bp-record");
    let mut spec = spec(&rig);
    let stored = |spec: &TargetSpec| {
        let out = run(&rig, spec, RunRequest::new("demo", 101), 2);
        out.trial_log
            .into_iter()
            .map(|t| t.behaviour_hash)
            .collect::<Vec<_>>()
    };
    let on = stored(&spec);
    assert!(
        on.iter().all(|h| h.as_ref().is_some_and(|h| h.len() == 64)),
        "{on:?}"
    );
    assert_ne!(on[0], on[1]);
    assert_eq!(on, stored(&spec));
    if let TargetKind::Process { branch_points, .. } = &mut spec.kind {
        *branch_points = false;
    }
    assert_eq!(stored(&spec), [None, None]);
}

#[test]
fn a_restore_that_fails_on_the_way_leaves_no_files_of_its_run() {
    let rig = rig("bp-norest");
    let spec = spec(&rig);
    let (_, request) = parent(&rig, &spec);
    for before in ["repeating the trial", "checking that the trial goes on"] {
        // The save is changed under the run right before it is restored, so the restore ends before a VM starts.
        let mut spoil = |p: Progress| {
            if p.message.contains(before) {
                for save in rig.left("kern") {
                    let mut bytes = std::fs::read(&save).unwrap();
                    bytes.push(0);
                    std::fs::write(&save, bytes).unwrap();
                }
            }
            true
        };
        let asked = RunRequest::new("demo", 200).with_branch(request.clone());
        let text = error_of(&run_saying(&rig, &spec, asked, 2, &mut spoil));
        assert!(text.contains("checkpoint"), "{text}");
        nothing_left(&rig);
        let left = run_folders(&rig);
        assert!(left.is_empty(), "{before}: {left:?}");
    }
}

#[test]
fn a_stored_result_that_does_not_come_again_refuses_the_branch() {
    let rig = rig("bp-stored");
    let spec = spec(&rig);
    let (_, mut request) = parent(&rig, &spec);
    request.steps[0].verdict = ReportedVerdict::Violation;
    request.steps[0].reason = "exit code 1".into();
    let out = run(
        &rig,
        &spec,
        RunRequest::new("demo", 200).with_branch(request),
        2,
    );
    let text = error_of(&out);
    assert!(
        text.contains("did not give the stored result again"),
        "{text}"
    );
    assert!(
        text.contains("`violation` (exit code 1)") && text.contains("now `pass`"),
        "{text}"
    );
}

#[test]
fn a_seed_the_launcher_did_not_take_is_an_error_of_that_seed_and_never_a_pass() {
    for (name, words, says) in [
        ("bp-nol", "timeline no_branch_line", "did not say"),
        ("bp-wrl", "timeline wrong_branch_line", "another seed"),
        ("bp-twl", "timeline two_branch_lines", "more than once"),
    ] {
        let rig = rig(name);
        let spec = spec(&rig);
        let (_, request) = parent(&rig, &spec);
        from_now(&rig, &["user timeline", words]);
        let out = run(
            &rig,
            &spec,
            RunRequest::new("demo", 200).with_branch(request),
            2,
        );
        assert_eq!(out.status, RunStatus::Error, "{name}: {out:?}");
        for t in &out.trial_log {
            assert_eq!(t.verdict, ReportedVerdict::Infra, "{name}");
            assert!(t.reason.contains(says), "{name}: {}", t.reason);
        }
        assert_eq!(out.trial_log.len(), 2, "{name}");
    }
}

const WRONG_STOP: &str = "did not stop at the count it was told to";

#[test]
fn a_seed_from_the_point_whose_vm_did_not_stop_where_it_was_told_to_is_run_once_more_from_the_point(
) {
    let rig = rig("bp-wrong-seed");
    let spec = spec(&rig);
    let (_, request) = parent(&rig, &spec);
    let before = rig.trials().len();
    // The prepare, the three runs of the check, then the seeds.
    let good = "timeline exit_odd";
    let mut starts = vec!["user timeline"];
    starts.extend([good; 4]);
    starts.extend(["timeline exit_odd wrong_stop", good]);
    from_now(&rig, &starts);
    let asked = RunRequest::new("demo", 200).with_branch(request);
    let out = run(&rig, &spec, asked, 3);
    use ReportedVerdict::{Pass, Violation};
    let verdicts: Vec<_> = out.trial_log.iter().map(|t| (t.seed, t.verdict)).collect();
    assert_eq!(verdicts, [(200, Pass), (201, Violation), (202, Pass)]);
    let trials = rig.trials()[before + 3..].to_vec();
    let from: Vec<&str> = trials
        .iter()
        .map(|l| l.split(" name=").next().unwrap())
        .collect();
    assert_eq!(
        from,
        [
            "seed=200 from=400000 look=1",
            "seed=201 from=400000 look=1",
            "seed=201 from=400000 look=1",
            "seed=202 from=400000 look=1",
        ]
    );
    let mut names: Vec<&str> = trials
        .iter()
        .map(|l| l.split(" name=").nth(1).unwrap())
        .collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), 4, "each start has a name of its own");
    let words = rig.start_words();
    let seeds = given_for(&words[words.len() - 4..], LIMIT);
    assert_eq!(seeds, ["4000395000"; 4], "the limit of the first trial");
    nothing_left(&rig);
}

#[test]
fn a_seed_from_the_point_whose_vm_did_so_twice_is_an_error_of_that_seed() {
    let rig = rig("bp-wrong-twice");
    let spec = spec(&rig);
    let (_, request) = parent(&rig, &spec);
    let bad = "timeline exit_odd wrong_stop";
    let starts = ["user timeline", "timeline", "timeline", "timeline", bad];
    from_now(&rig, &starts);
    let asked = RunRequest::new("demo", 201).with_branch(request);
    let out = run(&rig, &spec, asked, 1);
    assert_eq!(out.trial_log.len(), 1);
    assert_eq!(out.trial_log[0].verdict, ReportedVerdict::Infra);
    assert!(out.trial_log[0].reason.contains(WRONG_STOP), "{out:?}");
    assert!(out.failure.is_none());
}

#[test]
fn nothing_runs_from_the_point_when_a_run_of_the_check_did_not_stop_where_it_was_told_to() {
    // The repeat, and the run on from the save: each is otherwise as it should be.
    for (name, good) in [("bp-wrong-repeat", 0), ("bp-wrong-control", 2)] {
        let rig = rig(name);
        let spec = spec(&rig);
        let (_, request) = parent(&rig, &spec);
        let mut starts = vec!["user timeline"];
        starts.extend(vec!["timeline"; good]);
        starts.push("timeline wrong_stop");
        from_now(&rig, &starts);
        let count = rig.start_words().len();
        let asked = RunRequest::new("demo", 200).with_branch(request);
        let text = error_of(&run(&rig, &spec, asked, 2));
        assert!(text.contains(WRONG_STOP), "{name}: {text}");
        assert_eq!(rig.start_words().len(), count + 2 + good, "{name}: no seed");
        nothing_left(&rig);
    }
}

#[test]
fn a_module_that_cannot_save_at_a_chosen_moment_is_refused_and_the_lines_can_still_be_listed() {
    let rig = rig("bp-module");
    rig.ctl(&[]);
    let spec = spec(&rig);
    let (_, mut request) = parent(&rig, &spec);
    let starts = rig.start_words().len();
    let out = run(
        &rig,
        &spec,
        RunRequest::new("demo", 200).with_branch(request.clone()),
        2,
    );
    let text = error_of(&out);
    assert!(
        text.contains("VM module is not one this version can use"),
        "{text}"
    );
    assert_eq!(rig.start_words().len(), starts + 1, "only the prepare");
    request.check_only = true;
    let out = run(
        &rig,
        &spec,
        RunRequest::new("demo", 0).with_branch(request),
        1,
    );
    assert_eq!(out.saved_point.unwrap().lines.len(), 3);
}

#[test]
fn another_input_or_a_point_that_cannot_be_is_refused() {
    let rig = rig("bp-refuse");
    let spec = spec(&rig);
    let (_, request) = parent(&rig, &spec);
    let refused = |change: &dyn Fn(&mut BranchRequest), first: u64, says: &str| {
        let mut r = request.clone();
        change(&mut r);
        let out = run(
            &rig,
            &spec,
            RunRequest::new("demo", first).with_branch(r),
            2,
        );
        let text = error_of(&out);
        assert!(text.contains(says), "{text}");
    };
    refused(
        &|r| r.input_id = "0123456789ab".into(),
        200,
        "the input is not the one",
    );
    refused(&|_| (), 101, "must not include 102");
    refused(
        &|r| r.steps[0].at = PointAt::Branches(3),
        200,
        "before the program has its seed",
    );
    refused(
        &|r| r.steps[0].at = PointAt::Branches(20_000),
        200,
        "not before the end",
    );
    refused(
        &|r| r.steps[0].at = after_line("no such"),
        200,
        "prints 0 lines",
    );
    // The short form of an input id, which is all an older run stated, is enough.
    let mut short = request.clone();
    short.input_id.truncate(12);
    let out = run(
        &rig,
        &spec,
        RunRequest::new("demo", 200).with_branch(short),
        1,
    );
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
}

#[test]
fn a_stop_asked_for_on_the_way_ends_the_run_and_leaves_nothing() {
    let rig = rig("bp-cancel");
    let spec = spec(&rig);
    let (_, request) = parent(&rig, &spec);
    let out = run_saying(
        &rig,
        &spec,
        RunRequest::new("demo", 200).with_branch(request),
        2,
        &mut |p| !p.message.contains("stopping the trial"),
    );
    assert_eq!(error_of(&out), "cancelled");
    nothing_left(&rig);
}

#[test]
fn a_kept_save_serves_a_branch_and_is_left_as_it_was() {
    let mut rig = rig("bp-kept");
    rig.host.keep_saves = 1;
    std::fs::write(rig.root.join("vmm.ko"), b"module").unwrap();
    let module = format!("kld_path={}", rig.root.join("vmm.ko").display());
    rig.ctl(&["cpu_entry=long", &module]);
    for (name, value) in [
        ("hw.model", "A CPU"),
        ("kern.osrelease", "15.2"),
        ("kern.boottime", "{ sec = 1 }"),
    ] {
        std::fs::write(rig.fake.join(format!("sysctl-{name}")), value).unwrap();
    }
    let spec = spec(&rig);
    let (_, request) = parent(&rig, &spec);
    let kept = rig.left("kern");
    assert_eq!(kept.len(), 1);
    let bytes = std::fs::read(&kept[0]).unwrap();
    let starts = rig.start_words().len();
    let out = run(
        &rig,
        &spec,
        RunRequest::new("demo", 200).with_branch(request),
        2,
    );
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    assert_eq!(rig.start_words().len(), starts + 5, "nothing is prepared");
    assert_eq!(rig.left("kern"), kept, "only the kept save is left");
    assert_eq!(std::fs::read(&kept[0]).unwrap(), bytes);
}

#[test]
fn a_target_without_the_setting_has_the_same_image_and_says_nothing_of_a_point() {
    let rig = rig("bp-off");
    let mut spec = spec(&rig);
    let on = run(&rig, &spec, RunRequest::new("demo", 1), 1);
    let with = rig.user_image();
    assert!(with.iter().any(|l| l == "hs/branch: seed\\x0a"), "{with:?}");
    if let TargetKind::Process { branch_points, .. } = &mut spec.kind {
        *branch_points = false;
    }
    let _ = std::fs::remove_file(rig.fake.join("user_image.log"));
    from_now(&rig, &["user timeline"]);
    let off = run(&rig, &spec, RunRequest::new("demo", 1), 1);
    let without = rig.user_image();
    assert!(
        !without.iter().any(|l| l.contains("hs/branch")),
        "{without:?}"
    );
    assert_eq!(off.saved_point, None);
    assert!(!serde_json::to_string(&off).unwrap().contains("saved_point"));
    let saved = on.saved_point.unwrap();
    assert_eq!((saved.input_id.len(), saved.save_count), (64, 395_000));
    assert_eq!(saved.branch, None);
}

#[test]
fn a_program_that_is_saved_at_its_start_can_be_branched_from_too() {
    let rig = rig("bp-start");
    let mut spec = spec(&rig);
    if let TargetKind::Process { checkpoint_at, .. } = &mut spec.kind {
        *checkpoint_at = None;
    }
    let (_, request) = parent(&rig, &spec);
    let out = run(
        &rig,
        &spec,
        RunRequest::new("demo", 200).with_branch(request.clone()),
        2,
    );
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    assert!(out.saved_point.unwrap().answers(&request));
}

#[test]
fn an_image_whose_launcher_does_not_look_again_is_refused_before_any_start() {
    let rig = rig("bp-old");
    std::fs::write(
        rig.root.join("img/initrd"),
        b"busybox HS_SEED_READ init HS_READY_FILE end",
    )
    .unwrap();
    let out = run(&rig, &spec(&rig), RunRequest::new("demo", 1), 1);
    let text = out.error.unwrap();
    assert!(text.contains("build_image.sh --branch-points"), "{text}");
    assert!(rig.start_words().is_empty());
}

fn replay(rig: &Rig, spec: &TargetSpec, bundle: &Bundle) -> Result<bool, String> {
    // The rig's host does not say what module it has, which is a changed environment.
    let options = ReplayOptions {
        allow_environment_change: true,
    };
    DhyveBackend::with_settings(rig.host.clone(), quick(), tiny_bounds())
        .replay_with(spec, bundle, options)
        .map(|out| out.reproduced)
        .map_err(|e| e.to_string())
}

/// The input files a VM was given, without its name.
fn given(line: &str) -> String {
    line.split(" name=").next().unwrap().to_string()
}

#[test]
fn a_finding_of_a_branch_is_not_replayed_or_confirmed_from_the_usual_start() {
    let rig = rig("bp-no-replay");
    let spec = spec(&rig);
    let (_, request) = parent(&rig, &spec);
    from_now(&rig, &["user timeline", "timeline exit_odd"]);
    let out = run(
        &rig,
        &spec,
        RunRequest::new("demo", 200).with_branch(request),
        2,
    );
    let bundle = Bundle::decode(&out.failure.unwrap().bundle).unwrap();
    assert_eq!(bundle.params["branch_of"], "run_a/1");
    // The machine was made ready for the run that was branched from, whose first seed is 101, and the finding's own seed is 201.
    assert_eq!(bundle.params["prepare_seed"], "101");
    assert_eq!(bundle.seed, 201);
    let before = rig.start_words().len();
    let text = replay(&rig, &spec, &bundle).unwrap_err();
    assert!(text.contains("chosen moment"), "{text}");
    let text = DhyveBackend::with_settings(rig.host.clone(), quick(), tiny_bounds())
        .confirm(
            &spec,
            None,
            &bundle,
            &ConfirmRequest::default(),
            &mut |_| true,
        )
        .unwrap_err()
        .to_string();
    assert!(text.contains("chosen moment"), "{text}");
    assert_eq!(rig.start_words().len(), before, "nothing was started");
}

#[test]
fn a_replay_of_a_target_with_branch_points_gives_the_guest_what_the_trial_had() {
    let rig = rig("bp-replay");
    let spec = spec(&rig);
    from_now(&rig, &["user timeline", "timeline exit_odd"]);
    let out = run(&rig, &spec, RunRequest::new("demo", 101), 1);
    assert_eq!(out.status, RunStatus::Failed, "{:?}", out.error);
    let first = given(rig.trials().last().unwrap());
    assert!(first.contains("look=0"), "{first}");
    from_now(&rig, &["user timeline", "timeline exit_odd"]);
    let bundle = Bundle::decode(&out.failure.unwrap().bundle).unwrap();
    assert_eq!(replay(&rig, &spec, &bundle), Ok(true));
    assert_eq!(given(rig.trials().last().unwrap()), first);
    // The run's prepare and trial, then the replay's: the guest of each has the number to look at.
    let starts = rig.start_words();
    let looks = |w: &Vec<String>| w.iter().any(|x| x.contains("opt/hs/look"));
    assert_eq!(starts.len(), 4);
    assert!(starts.iter().all(looks), "{starts:?}");
    nothing_left(&rig);
}

#[test]
fn a_confirmation_of_a_target_with_branch_points_gives_every_guest_what_the_runs_had() {
    let rig = rig("bp-confirm");
    let spec = spec(&rig);
    from_now(&rig, &["user timeline", "timeline exit_odd"]);
    let out = run(&rig, &spec, RunRequest::new("demo", 101), 1);
    assert_eq!(out.status, RunStatus::Failed, "{:?}", out.error);
    // Of each start: the seed and the job it read, and the names of the input files it was given.
    let read = |rig: &Rig| -> Vec<(String, Vec<String>)> {
        let names = |w: &Vec<String>| -> Vec<String> {
            let files = w.iter().filter(|x| x.contains("opt/hs/"));
            files.map(|x| x.split(',').next().unwrap().into()).collect()
        };
        let numbers = rig.starts().into_iter();
        let numbers = numbers.map(|l| l.split_once(' ').unwrap().1.to_string());
        numbers.zip(rig.start_words().iter().map(names)).collect()
    };
    let of_run = read(&rig);
    assert_eq!(of_run.len(), 2, "a prepare and a trial: {of_run:?}");
    let looks =
        |(_, files): &(String, Vec<String>)| files.iter().any(|f| f.contains("opt/hs/look"));
    assert!(of_run.iter().all(looks), "{of_run:?}");
    let first = given(rig.trials().last().unwrap());
    assert!(first.contains("look=0"), "{first}");
    from_now(&rig, &["user timeline", "timeline exit_odd"]);
    let bundle = Bundle::decode(&out.failure.unwrap().bundle).unwrap();
    // The rig's host does not say what module it has, which is a changed environment.
    let request = ConfirmRequest {
        allow_environment_change: true,
        ..ConfirmRequest::default()
    };
    let checks = DhyveBackend::with_settings(rig.host.clone(), quick(), tiny_bounds())
        .confirm(&spec, None, &bundle, &request, &mut |_| true)
        .unwrap();
    // The confirmation prepares once, runs the seed three times and replays it once.
    let starts = &read(&rig)[2..];
    assert_eq!(starts.len(), 5, "{starts:?}\n{checks:#?}");
    assert_eq!(starts[0], of_run[0], "the prepare");
    assert!(starts[1..].iter().all(|s| *s == of_run[1]), "{starts:?}");
    let trials = rig.trials();
    assert_eq!(trials.len(), 5, "{trials:?}");
    assert!(trials.iter().all(|t| given(t) == first), "{trials:?}");
    nothing_left(&rig);
}

/// What the stand-in host says of its memory: enough for three VMs.
fn enough_memory(rig: &Rig) {
    for (name, value) in [
        ("hw.pagesize", "4096"),
        ("vm.stats.vm.v_free_count", "8388608"),
        ("vm.stats.vm.v_inactive_count", "0"),
    ] {
        std::fs::write(rig.fake.join(format!("sysctl-{name}")), value).unwrap();
    }
}

#[test]
fn a_trial_that_ran_beside_others_can_be_branched_from_and_the_seeds_of_the_branch_run_one_by_one()
{
    let mut rig = rig("bp-several");
    let spec = spec(&rig);
    let alone: Vec<_> = parent(&rig, &spec)
        .0
        .trial_log
        .into_iter()
        .map(|t| (t.seed, t.behaviour_hash))
        .collect();
    enough_memory(&rig);
    rig.host.seeds_at_once = 3;
    from_now(&rig, &["user timeline"]);
    let (together, request) = parent(&rig, &spec);
    let together: Vec<_> = together
        .trial_log
        .into_iter()
        .map(|t| (t.seed, t.behaviour_hash))
        .collect();
    assert!(together.iter().all(|(_, b)| b.is_some()), "{together:?}");
    assert_eq!(together, alone);
    let before = rig.trials().len();
    let out = run(
        &rig,
        &spec,
        RunRequest::new("demo", 200).with_branch(request.clone()),
        3,
    );
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    assert!(out.saved_point.unwrap().answers(&request));
    let from: Vec<String> = rig.trials()[before..].iter().map(|l| given(l)).collect();
    assert_eq!(
        from[3..],
        [
            "seed=200 from=400000 look=1",
            "seed=201 from=400000 look=1",
            "seed=202 from=400000 look=1",
        ]
    );
    nothing_left(&rig);
}

const ASK_IMAGE: &[u8] = b"busybox HS_SEED_READ init HS_READY_FILE HS_BRANCH HS_ASK_END end";

fn asked(what: What) -> Option<Ask> {
    Some(Ask {
        what,
        service: None,
        time_ms: 5000,
        limit: 4096,
    })
}

#[test]
fn a_command_runs_once_from_the_checked_point_and_is_no_trial() {
    let rig = rig("bp-ask");
    std::fs::write(rig.root.join("img/initrd"), ASK_IMAGE).unwrap();
    let spec = spec(&rig);
    let (_, mut request) = parent(&rig, &spec);
    request.ask = asked(What::Run(vec!["ls".into(), "/a b".into()]));
    std::fs::write(
        rig.fake.join("ask_answer"),
        "A one\nB two\nHS_ASK_END 3 0 8 0 0\n",
    )
    .unwrap();
    let starts = rig.start_words().len();
    let ask = RunRequest::new("demo", 0).with_branch(request.clone());
    // The seed of the trial is among the seeds of this request: none is run, so that is no reason to refuse.
    let out = run(&rig, &spec, ask, 200);
    assert_eq!(out.status, RunStatus::Passed, "{:?}", out.error);
    assert_eq!((out.trials, out.trial_log.len()), (0, 0));
    assert!(out.failure.is_none() && out.sweep.is_none());
    assert_eq!(
        rig.start_words().len(),
        starts + 5,
        "a prepare, the repeat, the stop, the run on from it and the command"
    );
    let point = out.saved_point.unwrap();
    assert!(point.answers(&request));
    let answer = point.answer.unwrap();
    let texts: Vec<_> = answer.lines.iter().map(|l| l.text.as_slice()).collect();
    assert_eq!(texts, [b"one", b"two"]);
    let wanted = "hs-ask 1\nrun\narg ls\narg /a%20b\ntime 5000\noutput 4096\nend\n";
    let got = std::fs::read_to_string(rig.fake.join("asks.log")).unwrap();
    assert_eq!(got.trim_end(), wanted.trim_end(), "one machine got it");
    let last = rig.trials().pop().unwrap();
    assert!(
        last.contains("seed=102") && last.contains("look=1"),
        "{last}"
    );
    nothing_left(&rig);
    assert!(run_folders(&rig).is_empty(), "{:?}", run_folders(&rig));
}

#[test]
fn a_command_without_a_usable_answer_is_an_error() {
    let rig = rig("bp-ask-bad");
    std::fs::write(rig.root.join("img/initrd"), ASK_IMAGE).unwrap();
    let spec = spec(&rig);
    let (_, mut request) = parent(&rig, &spec);
    request.ask = asked(What::Copy("/a".into()));
    for (says, part) in [
        ("F Zg==\n", "before there was a whole answer"),
        (
            "F Zg==\nHS_ASK_END 0 0 2 0 0\n",
            "1 bytes of the file arrived",
        ),
        (
            "HS_BRANCH 9\nHS_ASK_END 0 0 0 0 0\n",
            "did not say that it saw",
        ),
    ] {
        std::fs::write(rig.fake.join("ask_answer"), says).unwrap();
        let ask = RunRequest::new("demo", 0).with_branch(request.clone());
        let out = run(&rig, &spec, ask, 1);
        assert_eq!(out.status, RunStatus::Error);
        let text = out.error.unwrap();
        assert!(text.contains(part), "{text}");
        assert!(out.saved_point.unwrap().answer.is_none());
        nothing_left(&rig);
    }
    // The checks come first: when the repeat is another trial, the command is not run.
    let asks = std::fs::read(rig.fake.join("asks.log")).unwrap();
    std::fs::write(
        rig.fake.join("timeline"),
        PROGRAM.replace("O late", "O  ate"),
    )
    .unwrap();
    let ask = RunRequest::new("demo", 0).with_branch(request);
    let text = error_of(&run(&rig, &spec, ask, 1));
    assert!(text.starts_with("the command was not run: "), "{text}");
    assert_eq!(std::fs::read(rig.fake.join("asks.log")).unwrap(), asks);
}

#[test]
fn an_answer_is_not_used_when_the_save_changed_or_the_console_is_cut() {
    let rig = rig("bp-ask-guards");
    std::fs::write(rig.root.join("img/initrd"), ASK_IMAGE).unwrap();
    let spec = spec(&rig);
    let (_, mut request) = parent(&rig, &spec);
    request.ask = asked(What::Run(vec!["ls".into()]));
    let good = "A one\nHS_ASK_END 0 0 4 0 0\n";
    let put = |says: &str| std::fs::write(rig.fake.join("ask_answer"), says).unwrap();
    let ask = || RunRequest::new("demo", 0).with_branch(request.clone());

    // The save the run started from, not the one at the point: the machine of the command starts, and its answer is good.
    put(good);
    let first = std::cell::RefCell::new(Vec::new());
    let mut spoil = |p: Progress| {
        if p.message.contains("repeating the trial") {
            *first.borrow_mut() = rig.left("kern");
        }
        if p.message.contains("running the command") {
            assert!(!first.borrow().is_empty());
            for save in first.borrow().iter() {
                let mut bytes = std::fs::read(save).unwrap();
                bytes.push(0);
                std::fs::write(save, bytes).unwrap();
            }
        }
        true
    };
    let out = run_saying(&rig, &spec, ask(), 1, &mut spoil);
    assert!(out.saved_point.as_ref().is_none_or(|p| p.answer.is_none()));
    assert_eq!(out.status, RunStatus::Error);
    let text = out.error.unwrap();
    assert!(text.contains("changed while the command ran"), "{text}");

    // What is past the limit of the log could be a second end.
    // One line, or the run log could reach its own limit first.
    let more = "x".repeat(tiny_bounds().uart_log_bytes as usize);
    put(&format!("{good}O {more}\n"));
    let out = run(&rig, &spec, ask(), 1);
    assert!(out.saved_point.as_ref().is_none_or(|p| p.answer.is_none()));
    assert_eq!(out.status, RunStatus::Error);
    let text = out.error.unwrap();
    assert!(text.contains("before there was a whole answer"), "{text}");
    let asks = std::fs::read_to_string(rig.fake.join("asks.log")).unwrap();
    assert_eq!(asks.matches("hs-ask 1").count(), 2, "both machines ran");
    nothing_left(&rig);
}

#[test]
fn an_answer_of_a_machine_that_did_not_end_as_it_should_is_not_used() {
    let rig = rig("bp-ask-hang");
    std::fs::write(rig.root.join("img/initrd"), ASK_IMAGE).unwrap();
    let spec = spec(&rig);
    let (_, mut request) = parent(&rig, &spec);
    request.ask = asked(What::Run(vec!["ls".into()]));
    std::fs::write(rig.fake.join("ask_answer"), "HS_ASK_END 0 0 0 0 0\n").unwrap();
    // The last word means something only to the machine with the request. Without one the same answer is good.
    let cut_off = "before there was a whole answer";
    for (word, refused) in [
        ("", None),
        ("ask_hang", Some(cut_off)),
        ("ask_killed", Some(cut_off)),
        (
            "ask_wrong_stop",
            Some("did not stop at the count it was told to"),
        ),
    ] {
        rig.modes(&[&format!("user timeline {word}")]);
        let ask = RunRequest::new("demo", 0).with_branch(request.clone());
        let out = run(&rig, &spec, ask, 1);
        let answered = out.saved_point.as_ref().is_some_and(|p| p.answer.is_some());
        assert_eq!(answered, refused.is_none(), "{word}: {:?}", out.error);
        if let Some(why) = refused {
            let text = out.error.unwrap();
            assert!(text.contains(why), "{word}: {text}");
        }
        nothing_left(&rig);
    }
}

#[test]
fn an_image_that_knows_no_commands_is_refused_before_any_vm_starts() {
    let rig = rig("bp-ask-old");
    let spec = spec(&rig);
    let (_, mut request) = parent(&rig, &spec);
    request.ask = asked(What::Run(vec!["ls".into()]));
    let starts = rig.start_words().len();
    let ask = RunRequest::new("demo", 0).with_branch(request.clone());
    let text = error_of(&run(&rig, &spec, ask, 1));
    assert!(text.contains("cannot run a command"), "{text}");
    assert_eq!(rig.start_words().len(), starts);

    std::fs::write(rig.root.join("img/initrd"), ASK_IMAGE).unwrap();
    request.ask.as_mut().unwrap().service = Some("db".into());
    let ask = RunRequest::new("demo", 0).with_branch(request);
    let text = error_of(&run(&rig, &spec, ask, 1));
    assert!(text.contains("one program and has no services"), "{text}");
    assert_eq!(rig.start_words().len(), starts);
}
