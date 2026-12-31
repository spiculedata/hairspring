//! What a backend says during a run (a short line, and the id of the input it runs) is kept with the run's events, within
//! bounds, and changes nothing about the result.
use hairspring_core::bundle::Bundle;
use hairspring_engine::backend::{Backend, Progress, RunRequest};
use hairspring_engine::config::{Budget, Config, TargetKind, TargetSpec};
use hairspring_engine::demos::default_registry;
use hairspring_engine::engine::Engine;
use hairspring_engine::report::{ReplayOutcome, RunOutcome};
use hairspring_engine::EngineError;
use hairspring_service::{Service, ServiceConfig, StartRun};
use hairspring_store::{RunState, SqliteStore};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

const ID: &str = "ab8ad84e25a2";

/// Reports what it is given before its only trial, which passes.
struct SaysFirst(Vec<Progress>);

impl Backend for SaysFirst {
    fn id(&self) -> &'static str {
        "wasm"
    }
    fn supports(&self, kind: &TargetKind) -> bool {
        matches!(kind, TargetKind::Wasm { .. })
    }
    fn run(
        &self,
        _: &TargetSpec,
        _: &RunRequest,
        _: Budget,
        progress: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<RunOutcome, EngineError> {
        for p in &self.0 {
            assert!(progress(p.clone()), "nobody asked for a stop");
        }
        Ok(RunOutcome::passed(1, 1, 1))
    }
    fn replay(&self, _: &TargetSpec, _: &Bundle) -> Result<ReplayOutcome, EngineError> {
        Err(EngineError::Replay("unsupported".into()))
    }
}

fn says(message: &str, input_id: Option<&str>) -> Progress {
    Progress {
        steps: 0,
        trials: 0,
        message: message.into(),
        input_id: input_id.map(String::from),
    }
}

/// The payloads of the progress events of a run whose backend reported `said`, all well within one interval.
fn stored(said: Vec<Progress>) -> Vec<Value> {
    let registry = Arc::new(default_registry());
    let config = Config::parse("[target.t]\nkind = \"wasm\"\nmodule = \"x.wasm\"\n")
        .unwrap()
        .with_registry_defaults(&registry);
    let engine = Engine::new(registry, config).with_backend(Arc::new(SaysFirst(said)));
    let svc =
        Service::new(Arc::new(SqliteStore::open_in_memory().unwrap())).with_config(ServiceConfig {
            progress_event_interval: Duration::from_secs(600),
            ..ServiceConfig::default()
        });
    let request = StartRun {
        target: "t".into(),
        seed: Some(1),
        budget: None,
    };
    let run = svc.run_sync(&engine, &request).unwrap().run;
    assert_eq!(
        (run.state, run.trials, run.error),
        (RunState::Passed, 1, None),
        "a report never changes the result"
    );
    svc.events(&run.id, 0, 1000)
        .unwrap()
        .iter()
        .filter(|e| e.kind == "progress")
        .map(|e| serde_json::from_str(&e.payload_json).unwrap())
        .collect()
}

#[test]
fn the_input_id_is_kept_though_another_report_was_stored_a_moment_before() {
    let events = stored(vec![
        says("building the image", None),
        says("starting", Some(ID)),
    ]);
    assert_eq!(events.len(), 2, "{events:?}");
    assert!(events[0].get("input_id").is_none(), "{events:?}");
    assert_eq!(events[1]["input_id"], ID);
    assert_eq!(events[1]["message"], "starting");
}

#[test]
fn only_the_first_input_id_is_let_past_the_limit_on_stored_reports() {
    let many = (0..50)
        .map(|n| says("starting", Some(&format!("id-{n}"))))
        .collect();
    let events = stored(many);
    assert_eq!(events.len(), 1, "{events:?}");
    let first = std::iter::once(says("building", None));
    let events = stored(
        first
            .chain((0..50).map(|n| says("starting", Some(&format!("id-{n}")))))
            .collect(),
    );
    assert_eq!(events.len(), 2, "{events:?}");
}

#[test]
fn an_input_id_that_is_not_a_short_plain_word_is_left_out_and_its_message_kept() {
    let too_long = "a".repeat(65);
    for bad in ["", "a b", "a\nb", "a\u{202E}b", "<b>x</b>", "é", &too_long] {
        let events = stored(vec![says("starting", Some(bad))]);
        assert_eq!(events.len(), 1, "{bad:?}");
        assert!(events[0].get("input_id").is_none(), "{bad:?}: {events:?}");
        assert_eq!(events[0]["message"], "starting");
    }
    let longest = "a".repeat(64);
    for good in [ID, "sha256:0a.b_c-D", &longest] {
        assert_eq!(
            stored(vec![says("starting", Some(good))])[0]["input_id"],
            good
        );
    }
}

#[test]
fn an_input_id_that_was_left_out_does_not_use_up_the_place_of_a_good_one() {
    let events = stored(vec![
        says("starting", Some("not plain")),
        says("starting", Some(ID)),
    ]);
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(events[1]["input_id"], ID);
}

/// A run that a worker gives up as often as it may, after 50 reports with an id of its own at each attempt.
#[test]
fn each_attempt_has_its_own_input_id_stored_and_giving_up_does_not_lift_the_limit() {
    let registry = Arc::new(default_registry());
    let engine = Engine::new(registry.clone(), Config::from_registry(&registry));
    let svc =
        Service::new(Arc::new(SqliteStore::open_in_memory().unwrap())).with_config(ServiceConfig {
            progress_event_interval: Duration::from_secs(600),
            ..ServiceConfig::default()
        });
    let request = StartRun {
        target: "lock-lease".into(),
        seed: Some(1),
        budget: None,
    };
    let run = svc.start_run(&engine, &request).unwrap();
    let (worker, _) = svc.register_remote_worker("remote", "{}").unwrap();
    let mut attempts = 0;
    while let Some(job) = svc.lease(&worker.id).unwrap() {
        attempts += 1;
        let report = |p: Progress| svc.report_job_progress(&job.job_id, &worker.id, &p);
        report(says("building", None)).unwrap();
        for n in 0..50 {
            report(says("starting", Some(&format!("id-{attempts}-{n}")))).unwrap();
        }
        svc.fail(&job.job_id, &worker.id, "stopped").unwrap();
    }
    assert_eq!(attempts, hairspring_store::MAX_JOB_ATTEMPTS);
    let progress: Vec<Value> = svc
        .events(&run.id, 0, 1000)
        .unwrap()
        .iter()
        .filter(|e| e.kind == "progress")
        .map(|e| serde_json::from_str(&e.payload_json).unwrap())
        .collect();
    let ids: Vec<&str> = progress
        .iter()
        .filter_map(|p| p["input_id"].as_str())
        .collect();
    assert_eq!(ids, ["id-1-0", "id-2-0", "id-3-0"]);
    assert_eq!(progress.len(), 4, "one report and the ids: {progress:?}");
}
