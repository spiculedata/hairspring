//! A run of one seed that leaves its target's faults out: how it is stored, what its worker is told, and that it is in no rate.
mod common;
use common::{finish, local, passed, props_multi, setup, Recorder};
use hairspring_core::bundle::Bundle;
use hairspring_core::faults::Level;
use hairspring_engine::backend::{Backend, Progress, RunRequest};
use hairspring_engine::config::{Budget, Config, TargetKind, TargetSpec};
use hairspring_engine::demos::default_registry;
use hairspring_engine::engine::Engine;
use hairspring_engine::fault_config::FaultChoice;
use hairspring_engine::report::{ReplayOutcome, RunOutcome};
use hairspring_engine::trial_log::{ReportedVerdict, TrialReport};
use hairspring_engine::EngineError;
use hairspring_props::AssertKind;
use hairspring_service::{BugLimits, StartRun};
use hairspring_store::RunState;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

const TARGETS: &str = r#"
[target.shop]
kind = "compose"
backend = "dhyve"
pack = "shop.hspack"
[target.shop.faults]
level = "high"
kinds = ["cut", "restart"]
[target.calm]
kind = "compose"
backend = "dhyve"
pack = "shop.hspack"
"#;

fn engine() -> Engine {
    Engine::new(
        Arc::new(default_registry()),
        Config::parse(TARGETS).unwrap(),
    )
}

#[test]
fn it_is_a_search_of_one_seed_that_is_stored_as_what_it_is() {
    let (svc, _store, _) = setup();
    let run = svc
        .start_without_faults(&engine(), "shop", 41, None)
        .unwrap();
    let stored: serde_json::Value = serde_json::from_str(&run.config_json).unwrap();
    assert_eq!(stored["without_faults"], true);
    assert_eq!(
        (&stored["seed"], &stored["mode"]),
        (&41.into(), &"search".into())
    );
    assert_eq!(stored["budget"]["max_trials"], 1);
    assert_eq!(stored["faults"]["level"], "high");
    let job = svc.lease(&local()).unwrap().expect("a job");
    assert!(job.without_faults, "a remote worker is told");
    for (target, says) in [
        ("calm", "no faults switched on"),
        ("nobody", "unknown target"),
    ] {
        let e = svc.start_without_faults(&engine(), target, 41, None);
        assert!(e.unwrap_err().to_string().contains(says), "{target}");
    }
}

#[test]
fn the_command_for_a_seed_runs_it_as_its_run_did() {
    let again = |engine: &Engine, without: bool| {
        let (svc, _store, _) = setup();
        let run = match without {
            true => svc.start_without_faults(engine, "shop", 41, None),
            false => svc.start_run(engine, &shop_from(41)),
        };
        let run = run.unwrap();
        let job = svc.lease(&local()).unwrap().expect("a job");
        let failed =
            TrialReport::without_events(0, 41, ReportedVerdict::Violation, "paid twice", 5);
        svc.ingest_trials(&job.job_id, &local(), &[failed]).unwrap();
        // The server reads the run later, with the target as it is in its config.
        let bugs = svc.run_bugs(&self::engine(), &run.id, BugLimits::default());
        let mut bugs = bugs.unwrap().unwrap();
        assert_eq!(bugs.no_command, None);
        bugs.groups.remove(0).run_again.expect("a command")
    };
    let low = FaultChoice {
        level: Some(Level::Low),
        kinds: None,
    };
    let chosen = engine().with_faults("shop", &low).unwrap();
    for (engine, without, want) in [
        (&engine(), false, "--sweep --seeds 41..42"),
        (&engine(), true, "--seed 41 --without-faults"),
        (
            &chosen,
            false,
            "--sweep --seeds 41..42 --faults low --fault-kinds restart,cut",
        ),
    ] {
        assert_eq!(
            again(engine, without),
            format!("hairspring test shop {want}")
        );
    }
}

fn shop_from(seed: u64) -> StartRun {
    StartRun {
        target: "shop".into(),
        seed: Some(seed),
        budget: None,
    }
}

#[test]
fn its_trial_counts_in_no_rate_whatever_the_worker_says() {
    let props = props_multi(&[("a.b", AssertKind::Always, "m", 3, 0)]);
    let counted = Recorder::new().trial(41, &props, ReportedVerdict::Pass, false);
    let plain = TrialReport::without_events(0, 41, ReportedVerdict::Pass, "", 5);
    for (report, refused, ends_as) in [
        // Its only trial was refused, so the run tested nothing.
        (counted, 1, RunState::Error),
        (plain, 0, RunState::Passed),
    ] {
        let (svc, store, _) = setup();
        let run = svc
            .start_without_faults(&engine(), "shop", 41, None)
            .unwrap();
        let job = svc.lease(&local()).unwrap().expect("a job");
        let got = svc.ingest_trials(&job.job_id, &local(), &[report]).unwrap();
        assert_eq!((got.inserted, got.refused), (1, refused));
        finish(&svc, &job, &local(), passed(1, Some(1)));
        let trial = svc.trial_detail(&run.id, 0).unwrap().unwrap().trial;
        assert!(!trial.rated && !trial.claimable);
        let why = trial.guest.reason.contains("counts in no rate");
        assert_eq!(why, refused == 1, "{}", trial.guest.reason);
        let detail = svc.get_run(&run.id).unwrap().unwrap();
        assert!(detail.sweep.is_none());
        let state = store.get_run(&run.id).unwrap().unwrap().state;
        assert_eq!(state, ends_as);
    }
}

#[test]
fn a_target_says_which_kinds_of_fault_its_runs_have() {
    let (svc, _store, _) = setup();
    let targets = serde_json::to_value(svc.list_targets(&engine())).unwrap();
    let of = |name: &str| {
        let mut all = targets.as_array().unwrap().iter();
        all.find(|t| t["name"] == name).unwrap().clone()
    };
    assert_eq!(of("shop")["faults"], serde_json::json!(["restart", "cut"]));
    assert!(of("calm").get("faults").is_none());
}

/// Keeps what each run was asked about its faults.
#[derive(Default)]
struct Asked(Mutex<Vec<bool>>);

impl Backend for Asked {
    fn id(&self) -> &'static str {
        "dhyve"
    }
    fn supports(&self, kind: &TargetKind) -> bool {
        matches!(kind, TargetKind::Compose { .. })
    }
    fn run(
        &self,
        _: &TargetSpec,
        req: &RunRequest,
        _: Budget,
        _: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<RunOutcome, EngineError> {
        self.0.lock().unwrap().push(req.without_faults);
        Ok(RunOutcome::passed(1, 1, 1))
    }
    fn replay(&self, _: &TargetSpec, _: &Bundle) -> Result<ReplayOutcome, EngineError> {
        Err(EngineError::Replay("unsupported".into()))
    }
}

/// If this got lost on the way the run would have its faults, and its result would be said to be one without.
#[test]
fn the_backend_of_this_process_is_told() {
    let (svc, _store, _) = setup();
    let asked = Arc::new(Asked::default());
    let engine = engine().with_backend(asked.clone());
    let stop = AtomicBool::new(false);
    svc.run_sync_without_faults(&engine, "shop", 41, None, &stop)
        .unwrap();
    let with = StartRun {
        target: "shop".into(),
        seed: Some(41),
        budget: None,
    };
    svc.run_sync(&engine, &with).unwrap();
    assert_eq!(*asked.0.lock().unwrap(), [true, false]);
}
