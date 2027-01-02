//! Branch runs through the service: linking them to the trial they start from, what they are refused for, and what is made
//! of a worker's receipt. A stand-in backend plays the dhyve one; that one's own tests cover the machine side.
mod common;
use common::setup;
use hairspring_core::bundle::Bundle;
use hairspring_core::point::{saved_run_identity, SAVED_RUN_SCHEME};
use hairspring_engine::backend::{Backend, Progress, RunRequest};
use hairspring_engine::branch::{BranchReceipt, PointAt, ReachedStep, SavedPoint, MAX_BRANCH_RUNS};
use hairspring_engine::config::{Budget, Config, TargetKind, TargetSpec};
use hairspring_engine::engine::Engine;
use hairspring_engine::mode::RunMode;
use hairspring_engine::report::{ReplayOutcome, RunOutcome};
use hairspring_engine::trial_log::{ReportedVerdict, TrialReport};
use hairspring_engine::EngineError;
use hairspring_service::{
    Service, ServiceConfig, ServiceError, StartBranch, StartExperiment, StartRun,
};
use hairspring_store::{
    sha256_hex, BranchOutcome, CutKind, IdentityOutcome, NewBranch, NewRun, RunIdentity, RunRecord,
    RunState, Store,
};
use std::sync::Arc;

const ID: &str = "0123456789ab0123456789ab0123456789ab0123456789ab0123456789ab0123";
/// The count the stand-in finds for a point that is named by a line.
const LINE_AT: u64 = 777;

#[derive(Clone, Copy, PartialEq)]
enum Plays {
    Right,
    /// Runs plain seeds and says nothing of the branch, as a worker of an older version does.
    KnowsNoBranches,
    /// Says that the repeated trial was another one.
    Differs,
    /// Stores no record of how its trials behaved.
    KeepsNoRecord,
    /// Started its trials from a save at another count.
    OtherSave,
}

struct Machine(Plays);

fn receipt(req: &RunRequest) -> Option<BranchReceipt> {
    let asked = req.branch.as_ref()?;
    let reached = |at: &PointAt| match at {
        PointAt::Branches(n) => *n,
        PointAt::AfterLine { .. } => LINE_AT,
    };
    Some(BranchReceipt {
        run_id: asked.run_id.clone(),
        trial: asked.trial,
        checked: true,
        same_devices: true,
        steps: asked
            .steps
            .iter()
            .map(|s| ReachedStep {
                seed: s.seed,
                branches: reached(&s.at),
                behaviour: s.behaviour.clone().unwrap_or_default(),
            })
            .collect(),
        line: Some("ready\u{202e} now".into()),
    })
}

impl Backend for Machine {
    fn id(&self) -> &'static str {
        "dhyve"
    }
    fn supports(&self, kind: &TargetKind) -> bool {
        matches!(
            kind,
            TargetKind::Process { .. } | TargetKind::Compose { .. }
        )
    }
    fn takes_branches(&self) -> bool {
        true
    }
    fn run(
        &self,
        spec: &TargetSpec,
        req: &RunRequest,
        budget: Budget,
        progress: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<RunOutcome, EngineError> {
        progress(Progress {
            steps: 0,
            trials: 0,
            message: "prepared".into(),
            input_id: Some(ID[..12].into()),
        });
        if self.0 == Plays::Differs && req.branch.is_some() {
            return Ok(RunOutcome::error("trial 1 did not run the same way again"));
        }
        // An older worker's plain seeds of a branch fail, so that a count of them would be seen.
        let verdict = match self.0 == Plays::KnowsNoBranches && req.branch.is_some() {
            true => ReportedVerdict::Violation,
            false => ReportedVerdict::Pass,
        };
        let trial = |i| TrialReport {
            behaviour_hash: (self.0 != Plays::KeepsNoRecord).then(|| format!("b{}", req.seed + i)),
            ..TrialReport::without_events(i, req.seed + i, verdict, "", 1)
        };
        let says = spec.kind.branch_points() && self.0 != Plays::KnowsNoBranches;
        Ok(RunOutcome {
            trial_log: (0..budget.max_trials).map(trial).collect(),
            saved_point: says.then(|| SavedPoint {
                input_id: ID.into(),
                save_count: 395_000 + u64::from(self.0 == Plays::OtherSave),
                branch: receipt(req),
                lines: vec![],
                answer: None,
            }),
            ..RunOutcome::passed(0, budget.max_trials, 5)
        })
    }
    fn replay(&self, _: &TargetSpec, _: &Bundle) -> Result<ReplayOutcome, EngineError> {
        Err(EngineError::Replay("unsupported".into()))
    }
}

fn engine_that(plays: Plays, on: bool) -> Engine {
    let registry = Arc::new(hairspring_engine::demos::default_registry());
    let points = if on { "branch_points = true\n" } else { "" };
    let config = Config::parse(&format!(
        "[target.p]\nkind = \"process\"\nbackend = \"dhyve\"\nrootfs = \"rootfs\"\ncommand = [\"/p\"]\n{points}"
    ))
    .unwrap()
    .with_registry_defaults(&registry);
    Engine::new(registry, config).with_backend(Arc::new(Machine(plays)))
}

fn parent(svc: &Service, engine: &Engine) -> RunRecord {
    let req = StartRun {
        target: "p".into(),
        seed: Some(100),
        budget: Some(Budget {
            max_steps: 1000,
            max_trials: 5,
            wall_secs: 30,
        }),
    };
    let run = svc
        .run_sync_with_mode(engine, &req, RunMode::Sweep)
        .unwrap()
        .run;
    assert_eq!(run.state, RunState::Passed, "{:?}", run.error);
    run
}

fn ask(trial: u64, at: PointAt) -> StartBranch {
    StartBranch {
        trial,
        at,
        seeds: 10,
        first_seed: Some(500),
        wall_secs: None,
    }
}

fn after(occurrence: u32) -> PointAt {
    PointAt::AfterLine {
        text: "ready".into(),
        occurrence,
    }
}

/// Starts the branch and runs it to its end.
fn branch(svc: &Service, engine: &Engine, from: &str, req: &StartBranch) -> RunRecord {
    let run = svc.start_branch(engine, from, req, "test").unwrap();
    assert!(svc.execute_next(engine, "local-w").unwrap());
    svc.get_run(&run.id).unwrap().unwrap().run
}

/// Everything stored of a run that a reader can see.
fn all_of(svc: &Service, store: &Arc<dyn Store>, id: &str) -> String {
    let run = store.get_run(id).unwrap();
    let trials = store.list_trials(id, None, 500).unwrap();
    let events = store.list_events(id, 0, 1000).unwrap();
    let detail = serde_json::to_string(&svc.get_run(id).unwrap()).unwrap();
    format!("{run:?}{trials:?}{events:?}{detail}")
}

#[test]
fn a_branch_is_a_run_of_its_own_linked_to_the_trial_and_the_parent_does_not_change() {
    let (svc, store, _) = setup();
    let engine = engine_that(Plays::Right, true);
    let from = parent(&svc, &engine);
    let before = all_of(&svc, &store, &from.id);
    let run = branch(&svc, &engine, &from.id, &ask(3, PointAt::Branches(5000)));
    assert_eq!(run.state, RunState::Passed, "{:?}", run.error);
    assert_eq!((run.trials, run.seed), (10, 500));
    assert_eq!(all_of(&svc, &store, &from.id), before);

    let stored = store.get_tree_branch(&run.id).unwrap().unwrap();
    assert_eq!((stored.cut_kind, stored.cut_at), (CutKind::Branches, 5000));
    assert_eq!((&stored.tree_id, stored.source_node), (&from.id, 0));
    let node = store.get_tree_node(&from.id, 0).unwrap().unwrap();
    assert_eq!((&node.run_id, node.seq), (&from.id, 3));

    let points = svc.run_points(&engine, &from.id, None).unwrap().unwrap();
    assert!(points.available && points.branch_of.is_none(), "{points:?}");
    assert_eq!(points.input_id.as_deref(), Some(ID), "the whole id");
    assert_eq!(points.save_count, Some(395_000));
    let b = &points.branches[0];
    assert_eq!((&b.run_id, b.trial, b.level), (&run.id, 3, 1));
    assert_eq!((b.trial_seed.as_str(), b.branches), ("103", Some(5000)));
    assert_eq!(
        (b.checked, b.violations, b.seeds),
        (Some(true), Some(0), 10)
    );
    assert_eq!(b.point.as_deref(), Some(stored.point_hash.as_str()));
    assert_eq!(b.line.as_deref(), Some("ready  now"), "one plain line");
    let own = svc.run_points(&engine, &run.id, None).unwrap().unwrap();
    assert_eq!(own.branch_of.as_ref(), Some(b));
}

#[test]
fn the_list_of_failures_says_which_are_from_a_branch() {
    let (svc, store, _) = setup();
    let engine = engine_that(Plays::Right, true);
    let from = parent(&svc, &engine);
    let run = branch(&svc, &engine, &from.id, &ask(3, PointAt::Branches(5000)));
    for id in [&from.id, &run.id] {
        let failure = hairspring_store::NewFailure {
            run_id: id.clone(),
            target: run.target.clone(),
            message: "boom".into(),
            original_len: 0,
            shrunk_len: 0,
            bundle_hash: "0".repeat(64),
            steps_json: "[]".into(),
        };
        store.add_failure(&failure, 1).unwrap();
    }
    for status in [None, Some("candidate".to_string())] {
        let q = hairspring_service::FailureListQuery {
            status,
            ..Default::default()
        };
        let page = svc.failure_page(&q).unwrap();
        let of = |id: &str| {
            let f = page.failures.iter().find(|f| f.run_id == id).unwrap();
            f.branch.as_ref().map(|b| (b.run_id.clone(), b.trial))
        };
        assert_eq!(of(&run.id), Some((from.id.clone(), 3)));
        assert_eq!(of(&from.id), None);
    }
}

#[test]
fn a_point_named_by_a_line_gets_its_count_from_the_receipt() {
    let (svc, store, _) = setup();
    let engine = engine_that(Plays::Right, true);
    let from = parent(&svc, &engine);
    let named = branch(&svc, &engine, &from.id, &ask(0, after(2)));
    let counted = branch(&svc, &engine, &from.id, &ask(0, PointAt::Branches(LINE_AT)));
    assert_eq!(store.get_tree_branch(&named.id).unwrap().unwrap().cut_at, 0);
    let views = svc.run_points(&engine, &from.id, None).unwrap().unwrap();
    assert_eq!(views.branch_count, 2);
    let (new, old) = (&views.branches[0], &views.branches[1]);
    assert_eq!((&new.run_id, &old.run_id), (&counted.id, &named.id));
    assert_eq!((&old.at, old.branches), (&after(2), Some(LINE_AT)));
    assert_eq!(old.point, new.point, "the same point, however it was named");
    let one = svc.run_points(&engine, &from.id, Some(1)).unwrap().unwrap();
    assert_eq!((one.branches.len(), one.branch_count), (1, 2));
}

#[test]
fn a_branch_of_a_branch_carries_both_stops_and_a_third_level_is_refused() {
    let (svc, store, _) = setup();
    let engine = engine_that(Plays::Right, true);
    let from = parent(&svc, &engine);
    let one = branch(&svc, &engine, &from.id, &ask(2, after(1)));
    let second = StartBranch {
        first_seed: Some(900),
        ..ask(4, PointAt::Branches(60))
    };
    let two = branch(&svc, &engine, &one.id, &second);
    assert_eq!(two.state, RunState::Passed, "{:?}", two.error);
    let config: serde_json::Value = serde_json::from_str(&two.config_json).unwrap();
    let asked = &config["branch"];
    assert_eq!(asked["run_seed"], "100", "the seed of the run at the root");
    assert_eq!(
        (&asked["input_id"], &asked["save_count"]),
        (&ID.into(), &395_000.into())
    );
    assert_eq!(
        asked["steps"][0]["behaviour"], "b102",
        "what the trials stored"
    );
    assert_eq!(asked["steps"][1]["behaviour"], "b504");
    assert_eq!(asked["steps"][0]["at"]["branches"], LINE_AT, "{asked}");
    assert_eq!(asked["steps"][0]["seed"], "102");
    assert_eq!(asked["steps"][1]["seed"], "504");
    let link = store.get_tree_branch(&two.id).unwrap().unwrap();
    assert_eq!(link.tree_id, from.id, "one tree");
    let node = store.get_tree_node(&from.id, link.source_node).unwrap();
    let node = node.unwrap();
    assert_eq!((node.depth, node.cut_at), (1, LINE_AT));
    assert_eq!(node.cut_kind, CutKind::Branches);

    // The root lists its own branch only, and so does the first branch.
    let of = |id: &str| svc.run_points(&engine, id, None).unwrap().unwrap();
    assert_eq!(of(&from.id).branches.len(), 1);
    assert_eq!(of(&one.id).branches[0].level, 2);
    let last = of(&two.id);
    assert!(!last.available && last.why_not.unwrap().contains("2 levels"));
    let err = svc.start_branch(&engine, &two.id, &ask(0, PointAt::Branches(5)), "test");
    assert!(matches!(err, Err(ServiceError::InvalidRequest(m)) if m.contains("2 levels")));
}

#[test]
fn a_result_without_the_receipt_is_not_used() {
    let (svc, _, _) = setup();
    let from = parent(&svc, &engine_that(Plays::Right, true));
    let old = engine_that(Plays::KnowsNoBranches, true);
    let run = branch(&svc, &old, &from.id, &ask(1, PointAt::Branches(5000)));
    assert_eq!(run.state, RunState::Error);
    assert!(run.error.unwrap().contains("did not say that it repeated"));
    let view = svc.run_points(&old, &from.id, None).unwrap().unwrap();
    let of = &view.branches[0];
    assert_eq!((of.checked, of.trials), (Some(false), 10));
    assert_eq!(of.violations, None, "its seeds are not used as a result");

    // A run that says itself that the trial differed keeps its own words.
    let differs = engine_that(Plays::Differs, true);
    let run = branch(&svc, &differs, &from.id, &ask(1, PointAt::Branches(5001)));
    assert!(run
        .error
        .unwrap()
        .contains("did not run the same way again"));
}

#[test]
fn a_run_without_the_record_of_its_trials_or_of_its_save_is_refused_with_what_to_do() {
    let (svc, store, _) = setup();
    for (plays, part) in [
        (Plays::KeepsNoRecord, "no record of its output"),
        (Plays::KnowsNoBranches, "did not record its input"),
    ] {
        let engine = engine_that(plays, true);
        let from = parent(&svc, &engine);
        let runs = store.list_runs(100).unwrap().len();
        let err = svc.start_branch(&engine, &from.id, &ask(1, after(1)), "test");
        let text = err.unwrap_err().to_string();
        assert!(
            text.contains(part) && text.contains("Run it again"),
            "{text}"
        );
        assert!(svc.point_lines_request(&engine, &from.id, 1).is_err());
        // Without a stored save the page still has the id that the run stated while it was going.
        let points = svc.run_points(&engine, &from.id, None).unwrap().unwrap();
        let stated = match plays == Plays::KnowsNoBranches {
            true => &ID[..12],
            false => ID,
        };
        assert_eq!(points.input_id.as_deref(), Some(stated));
        assert_eq!(store.list_runs(100).unwrap().len(), runs);
    }
}

#[test]
fn a_result_from_a_save_at_another_count_is_not_used() {
    let (svc, _, _) = setup();
    let from = parent(&svc, &engine_that(Plays::Right, true));
    let other = engine_that(Plays::OtherSave, true);
    let run = branch(&svc, &other, &from.id, &ask(1, PointAt::Branches(5000)));
    assert_eq!(run.state, RunState::Error);
}

#[test]
fn nothing_is_stored_for_a_branch_that_is_refused() {
    let (svc, store, _) = setup();
    let engine = engine_that(Plays::Right, true);
    let from = parent(&svc, &engine);
    let runs = store.list_runs(100).unwrap().len();
    let refuse = |engine: &Engine, id: &str, req: StartBranch, part: &str| {
        let result = svc.start_branch(engine, id, &req, "test");
        let text = result.unwrap_err().to_string();
        assert!(text.contains(part), "{part}: {text}");
    };
    let base = || ask(0, PointAt::Branches(5000));
    refuse(&engine, "run_none", base(), "not found");
    refuse(&engine, &from.id, ask(5, after(1)), "not found: trial 5");
    let zero = ask(0, PointAt::Branches(0));
    refuse(&engine, &from.id, zero, "after the save");
    let off = engine_that(Plays::Right, false);
    refuse(&off, &from.id, base(), "branch_points = true");
    let many = StartBranch {
        seeds: 1001,
        ..base()
    };
    refuse(&engine, &from.id, many, "1 to 1000");
    let own = StartBranch {
        first_seed: Some(95),
        ..base()
    };
    refuse(&engine, &from.id, own, "must not include 100");
    assert_eq!(store.list_runs(100).unwrap().len(), runs);
    assert!(store.get_tree(&from.id).unwrap().is_none());
    let start = StartRun {
        target: "p".into(),
        seed: Some(1),
        budget: None,
    };
    let open = svc.start_run(&engine, &start).unwrap();
    refuse(&engine, &open.id, base(), "not finished");
}

#[test]
fn a_cancelled_branch_is_not_said_to_be_unchecked_and_cannot_be_branched_from() {
    let (svc, _, _) = setup();
    let engine = engine_that(Plays::Right, true);
    let from = parent(&svc, &engine);
    let at = ask(1, PointAt::Branches(500));
    let run = svc.start_branch(&engine, &from.id, &at, "test").unwrap();
    assert!(svc.cancel_run(&run.id).unwrap());
    let own = svc.run_points(&engine, &run.id, None).unwrap().unwrap();
    let view = own.branch_of.unwrap();
    assert_eq!((view.checked, view.violations), (None, None));
    assert!(!own.available && own.why_not.unwrap().contains("cancelled"));
}

#[test]
fn a_full_tree_refuses_without_storing_a_run_and_a_list_has_a_limit() {
    let (svc, store, _) = setup();
    let engine = engine_that(Plays::Right, true);
    let from = parent(&svc, &engine);
    let first = branch(&svc, &engine, &from.id, &ask(1, PointAt::Branches(500)));
    let link = store.get_tree_branch(&first.id).unwrap().unwrap();
    let identity = store.get_run_identity(&first.id).unwrap().unwrap();
    for n in 1..MAX_BRANCH_RUNS {
        let new = NewRun {
            target: "p".into(),
            backend: "dhyve".into(),
            seed: 500,
            config_json: first.config_json.clone(),
        };
        let run = store.create_run(&new, 1).unwrap();
        let own = RunIdentity {
            run_id: run.id.clone(),
            ..identity.clone()
        };
        store.put_run_identity(&own).unwrap();
        let next = NewBranch {
            run_id: run.id,
            tree_id: link.tree_id.clone(),
            source_node: link.source_node,
            cut_kind: link.cut_kind,
            cut_at: 500,
            point_hash: link.point_hash.clone(),
            command_hash: sha256_hex(&n.to_be_bytes()),
            command_json: link.command_json.clone(),
            seed_source: link.seed_source,
            created_by: "test".into(),
        };
        let added = store.add_tree_branch(&next, 1).unwrap();
        assert!(matches!(added, BranchOutcome::Added(_)), "{n}: {added:?}");
    }
    let runs = store.list_runs(2000).unwrap().len();
    let more = ask(1, PointAt::Branches(600));
    let err = svc.start_branch(&engine, &from.id, &more, "test");
    let text = err.unwrap_err().to_string();
    assert!(text.contains("already have 1000 branch runs"), "{text}");
    assert_eq!(store.list_runs(2000).unwrap().len(), runs);
    let all = svc.run_points(&engine, &from.id, Some(5000));
    let all = all.unwrap().unwrap();
    assert_eq!((all.branches.len(), all.branch_count), (200, 1000));
}

#[test]
fn a_run_whose_stored_identity_is_another_one_is_refused_without_storing_a_run() {
    let (svc, store, _) = setup();
    let engine = engine_that(Plays::Right, true);
    let from = parent(&svc, &engine);
    let text = saved_run_identity("p", &"cd".repeat(32));
    let other = RunIdentity {
        run_id: from.id.clone(),
        scheme: SAVED_RUN_SCHEME.into(),
        identity_hash: sha256_hex(text.as_bytes()),
        identity_text: text,
        complete: true,
        reporter_id: "w".into(),
        reporter_trusted: true,
    };
    let stored = store.put_run_identity(&other).unwrap();
    assert_eq!(stored, IdentityOutcome::Stored);
    let runs = store.list_runs(100).unwrap().len();
    let err = svc.start_branch(&engine, &from.id, &ask(1, after(1)), "test");
    assert!(err.unwrap_err().to_string().contains("a different one"));
    assert_eq!(store.list_runs(100).unwrap().len(), runs);
}

#[test]
fn without_the_setting_nothing_is_added_to_what_is_stored_or_sent() {
    let (svc, store, _) = setup();
    let engine = engine_that(Plays::Right, false);
    let run = parent(&svc, &engine);
    assert_eq!(
        run.config_json,
        r#"{"target":"p","seed":100,"budget":{"max_steps":1000,"max_trials":5,"wall_secs":30},"mode":"sweep"}"#
    );
    let events = store.list_events(&run.id, 0, 1000).unwrap();
    let finished = events.iter().find(|e| e.kind == "finished").unwrap();
    assert!(!finished.payload_json.contains("saved_point"));
    let points = svc.run_points(&engine, &run.id, None).unwrap().unwrap();
    assert!(!points.available && points.branches.is_empty());
    let shown = |on| serde_json::to_string(&svc.list_targets(&engine_that(Plays::Right, on)));
    assert!(!shown(false).unwrap().contains("branch_points"));
    assert!(shown(true).unwrap().contains("\"branch_points\":true"));
}

#[test]
fn a_branch_to_start_is_read_strictly() {
    let read = |text: &str| serde_json::from_str::<StartBranch>(text);
    let ok =
        read(r#"{"trial":7,"at":{"branches":500},"seeds":10,"first_seed":"18446744073709551615"}"#);
    assert_eq!(ok.unwrap().first_seed, Some(u64::MAX));
    let line = read(r#"{"trial":7,"at":{"after_line":{"text":"x","occurrence":1}},"seeds":10}"#);
    assert_eq!(line.unwrap().first_seed, None);
    for bad in [
        r#"{"trial":7,"at":{"branches":500},"seeds":10,"first_seed":18446744073709551615}"#,
        r#"{"trial":7,"at":{"branches":500},"seeds":10,"first_seed":"-1"}"#,
        r#"{"trial":7,"at":{"branches":500},"seeds":10,"more":1}"#,
        r#"{"trial":7,"at":{"steps":500},"seeds":10}"#,
    ] {
        assert!(read(bad).is_err(), "{bad}");
    }
}

#[test]
fn gc_removes_a_run_with_all_its_branches_or_not_at_all() {
    let (svc, store, _) = setup();
    let engine = engine_that(Plays::Right, true);
    let from = parent(&svc, &engine);
    let child = branch(&svc, &engine, &from.id, &ask(1, PointAt::Branches(500)));
    let later = i64::MAX / 2;
    for alone in [&from.id, &child.id] {
        let report = store
            .retention_delete(std::slice::from_ref(alone), later, false)
            .unwrap();
        assert_eq!(report.runs_deleted(), 0, "{alone}");
        assert!(store.get_run(alone).unwrap().is_some());
    }
    let both = [from.id.clone(), child.id.clone()];
    let report = store.retention_delete(&both, later, false).unwrap();
    assert_eq!(report.runs_deleted(), 2);
    assert!(store.get_run(&from.id).unwrap().is_none());
    assert!(store.get_run(&child.id).unwrap().is_none());
}

/// Both need the machine for themselves: a run beside an experiment could end before its time.
#[test]
fn an_experiment_waits_for_no_run_and_a_dhyve_run_waits_for_the_experiment() {
    let (svc, store, _) = setup();
    let engine = engine_that(Plays::Right, true);
    let from = parent(&svc, &engine);
    let start = StartExperiment {
        trial: 1,
        at: PointAt::Branches(5000),
        command: Some(vec!["ls".into()]),
        copy: None,
        service: None,
        time_ms: None,
        output_kib: None,
    };
    let queued = |target: &str| {
        let req = StartRun {
            target: target.into(),
            seed: Some(1),
            budget: Some(Budget {
                max_steps: 1000,
                max_trials: 1,
                wall_secs: 30,
            }),
        };
        svc.start_run(&engine, &req).unwrap().id
    };
    let state = |id: &str| store.get_run(id).unwrap().unwrap().state;

    let waiting = queued("p");
    let why = svc
        .begin_experiment(&engine, &from.id, &start, "test")
        .err()
        .expect("a dhyve run waits to start");
    assert!(
        why.to_string().contains("a run of the dhyve backend"),
        "{why}"
    );
    assert!(svc.experiments_of(&from.id).unwrap().is_empty());
    assert!(svc.execute_next(&engine, "w").unwrap());
    assert_eq!(state(&waiting), RunState::Passed);

    // A run of another backend is no reason, and is not held up.
    let other = queued("lock-lease");
    let begun = svc
        .begin_experiment(&engine, &from.id, &start, "test")
        .unwrap();
    assert!(svc.execute_next(&engine, "w").unwrap());
    assert!(state(&other).is_terminal());

    let (held, dropped) = (queued("p"), queued("p"));
    std::thread::scope(|s| {
        let work = |n: &'static str| {
            let (svc, engine) = (&svc, &engine);
            s.spawn(move || svc.execute_next(engine, n).unwrap())
        };
        let workers = [work("w1"), work("w2")];
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert!(!state(&held).is_terminal() && !state(&dropped).is_terminal());
        // One that is cancelled does not wait on.
        svc.cancel_run(&dropped).unwrap();
        let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !workers.iter().any(|w| w.is_finished()) {
            assert!(std::time::Instant::now() < end, "it still waits");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(!state(&held).is_terminal());
        drop(begun);
        for w in workers {
            assert!(w.join().unwrap());
        }
    });
    assert_eq!(state(&held), RunState::Passed);
    assert_eq!(state(&dropped), RunState::Cancelled);
}

/// On both stores: with `HAIRSPRING_TEST_PG_URL` this runs on PostgreSQL.
#[test]
fn a_run_that_waits_for_an_experiment_goes_back_to_the_queue_when_the_server_stops() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};
    let (svc, store, _) = setup();
    let engine = engine_that(Plays::Right, true);
    let from = parent(&svc, &engine);
    let start = StartExperiment {
        trial: 1,
        at: PointAt::Branches(5000),
        command: Some(vec!["ls".into()]),
        copy: None,
        service: None,
        time_ms: None,
        output_kib: None,
    };
    let begun = svc
        .begin_experiment(&engine, &from.id, &start, "test")
        .unwrap();
    let req = StartRun {
        target: "p".into(),
        seed: Some(1),
        budget: None,
    };
    let waiting = svc.start_run(&engine, &req).unwrap().id;
    let run = || store.get_run(&waiting).unwrap().unwrap();
    let stopping = AtomicBool::new(false);
    std::thread::scope(|s| {
        // Dropped when this fails, so that the worker does not wait for ever.
        let begun = begun;
        let worker = s.spawn(|| svc.execute_next_serving(&engine, "w1", &stopping).unwrap());
        let until = |what: &str, is: &dyn Fn() -> bool| {
            let end = Instant::now() + Duration::from_secs(20);
            while !is() {
                assert!(Instant::now() < end, "not in time: {what}");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        until("the worker has it", &|| run().state == RunState::Running);
        stopping.store(true, Ordering::SeqCst);
        until("the worker gives it back", &|| worker.is_finished());
        assert!(worker.join().unwrap());
        assert_eq!(store.queued_job_count().unwrap(), 1);
        assert!(!run().state.is_terminal() && run().trials == 0);
        drop(begun);
    });
    // Another worker has it at once. The flag alone ends no run that has nothing to wait for.
    assert!(svc.execute_next_serving(&engine, "w2", &stopping).unwrap());
    assert_eq!(run().state, RunState::Passed);
    assert_eq!(store.queued_job_count().unwrap(), 0);
}

/// The lease is shorter than the wait, so without a heartbeat another worker would take the run.
#[test]
fn a_run_cancelled_while_it_waits_for_an_experiment_keeps_its_lease_until_then_and_stores_nothing()
{
    use std::time::{Duration, Instant};
    let (svc, store, _) = setup();
    let cfg = ServiceConfig {
        // Renewed every third of it, so a busy machine may lose more than two seconds.
        lease_secs: 4,
        ..ServiceConfig::default()
    };
    let svc = svc.with_config(cfg);
    let engine = engine_that(Plays::Right, true);
    let from = parent(&svc, &engine);
    let start = StartExperiment {
        trial: 1,
        at: PointAt::Branches(5000),
        command: Some(vec!["ls".into()]),
        copy: None,
        service: None,
        time_ms: None,
        output_kib: None,
    };
    let begun = svc
        .begin_experiment(&engine, &from.id, &start, "test")
        .unwrap();
    let req = StartRun {
        target: "p".into(),
        seed: Some(1),
        budget: None,
    };
    let waiting = svc.start_run(&engine, &req).unwrap().id;
    let run = || store.get_run(&waiting).unwrap().unwrap();
    std::thread::scope(|s| {
        // Dropped when this fails, so that the worker does not wait for ever.
        let begun = begun;
        let worker = s.spawn(|| svc.execute_next(&engine, "w1").unwrap());
        let until = |what: &str, is: &dyn Fn() -> bool| {
            let end = Instant::now() + Duration::from_secs(20);
            while !is() {
                assert!(Instant::now() < end, "not in time: {what}");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        until("the worker has it", &|| run().state == RunState::Running);
        let waited = Instant::now();
        while waited.elapsed() < Duration::from_secs(6) {
            assert!(
                svc.lease("w2").unwrap().is_none(),
                "it was taken from the worker that waits with it"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        svc.cancel_run(&waiting).unwrap();
        // The experiment still runs.
        until("the worker lets it go", &|| worker.is_finished());
        assert!(worker.join().unwrap());
        drop(begun);
    });
    let run = run();
    assert_eq!(run.state, RunState::Cancelled);
    assert_eq!((run.trials, run.ingest_attempt), (0, 0), "{run:?}");
    assert!(store.list_trials(&waiting, None, 1).unwrap().is_empty());
    assert!(store.list_failures(&waiting).unwrap().is_empty());
    assert_eq!(store.queued_job_count().unwrap(), 0);
    assert!(!svc.execute_next(&engine, "w2").unwrap(), "it is over");
}

#[test]
fn a_trial_is_only_repeated_with_the_faults_it_had() {
    let (svc, store, _) = setup();
    let with = |faults: &str| {
        let text = format!(
            "[target.p]\nkind = \"compose\"\nbackend = \"dhyve\"\npack = \"p.hspack\"\nbranch_points = true\n{faults}"
        );
        let registry = Arc::new(hairspring_engine::demos::default_registry());
        Engine::new(registry, Config::parse(&text).unwrap())
            .with_backend(Arc::new(Machine(Plays::Right)))
    };
    let high = with("[target.p.faults]\nlevel = \"high\"\n");
    let from = parent(&svc, &high);
    let at = ask(1, PointAt::Branches(5000));
    let run = branch(&svc, &high, &from.id, &at);
    assert_eq!(run.state, RunState::Passed, "{:?}", run.error);
    // So can a trial of the branch, and the run says which faults it had.
    assert!(run.config_json.contains("\"faults\""));
    let second = StartBranch {
        first_seed: Some(900),
        ..ask(1, PointAt::Branches(5000))
    };
    branch(&svc, &high, &run.id, &second);

    let runs = store.list_runs(100).unwrap().len();
    let refused = |engine: &Engine, id: &str, part: &str| {
        let e = svc.start_branch(engine, id, &at, "test").unwrap_err();
        assert!(e.to_string().contains(part), "{e}");
        assert!(svc.point_lines_request(engine, id, 1).is_err());
        let points = svc.run_points(engine, id, None).unwrap().unwrap();
        assert!(serde_json::json!(points).to_string().contains(part));
    };
    for other in ["", "[target.p.faults]\nlevel = \"low\"\n"] {
        refused(&with(other), &from.id, "did not have the faults");
    }
    let control = svc
        .run_sync_without_faults(&high, "p", 100, None, &Default::default())
        .unwrap()
        .run;
    refused(&high, &control.id, "left the target's faults out");
    assert_eq!(store.list_runs(100).unwrap().len(), runs + 1);
}
