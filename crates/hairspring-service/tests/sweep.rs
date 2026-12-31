//! Sweep runs through the service: the mode travels with the job, every trial is stored, the server decides for
//! itself how the run ended, and a worker's sweep data is bounded and checked.
mod common;
use common::*;
use hairspring_engine::config::{Budget, MAX_TRIALS_CAP};
use hairspring_engine::format::to_text;
use hairspring_engine::mode::RunMode;
use hairspring_engine::report::{FailureReport, RunOutcome};
use hairspring_engine::sweep::{SweepSummary, MAX_DIGEST_BYTES_IN_MEMORY, MAX_FIRST_FAILING_SEEDS};
use hairspring_engine::trial_log::{ReportedVerdict, TrialReport};
use hairspring_service::{RunCompletion, ServiceError, StartRun};

const WORKER: &str = "local-1";

fn lock_lease(trials: u64) -> StartRun {
    StartRun {
        target: "lock-lease".into(),
        seed: Some(7),
        budget: Some(Budget {
            max_steps: 10_000_000,
            max_trials: trials,
            wall_secs: 60,
        }),
    }
}

fn rows(verdicts: &[ReportedVerdict]) -> Vec<TrialReport> {
    verdicts
        .iter()
        .enumerate()
        .map(|(i, v)| TrialReport::without_events(i as u64, 1 + i as u64, *v, "", 1))
        .collect()
}

fn failure() -> FailureReport {
    FailureReport {
        target: "lock-lease".into(),
        backend: "sim".into(),
        message: "m".into(),
        original_len: 1,
        shrunk_len: 1,
        steps: vec![],
        bundle: hairspring_core::bundle::Bundle::new(1, "t", vec![])
            .with_target("lock-lease")
            .encode(),
    }
}

/// What a sweep worker reports when it judged `verdicts` and the lowest violation is `failure()`.
fn sweep_outcome(verdicts: &[ReportedVerdict]) -> RunOutcome {
    let log = rows(verdicts);
    let violated = verdicts.contains(&ReportedVerdict::Violation);
    hairspring_engine::sweep::assemble(hairspring_engine::sweep::SweepEnd {
        steps_executed: log.len() as u64,
        rows: log,
        failure: violated.then(failure),
        elapsed_ms: 5,
    })
}

use ReportedVerdict::{Infra, Pass, Violation};

#[test]
fn a_run_started_as_a_sweep_is_leased_as_one_and_a_default_run_as_a_search() {
    let (svc, _store, engine) = setup();
    assert_eq!(lease(&svc, &engine, WORKER).mode, RunMode::Search);
    assert_eq!(lease_sweep(&svc, &engine, WORKER, 3).mode, RunMode::Sweep);
}

#[test]
fn a_lease_from_a_server_that_sent_no_mode_reads_as_a_search() {
    let text = r#"{"job_id":"j","run_id":"r","target":"t","seed":1,"budget":null}"#;
    let job: hairspring_service::LeasedJob = serde_json::from_str(text).unwrap();
    assert_eq!(job.mode, RunMode::Search);
}

#[test]
fn a_sweep_run_stores_every_trial_and_a_default_run_stores_none_and_stops() {
    let (svc, store, engine) = setup();
    let sweep = svc
        .run_sync_with_mode(&engine, &lock_lease(6), RunMode::Sweep)
        .unwrap();
    assert_eq!(sweep.run.trials, 6);
    assert_eq!(store.count_trials(&sweep.run.id).unwrap(), 6);
    assert!(!sweep.run.stopped_at_first_failure);
    assert_eq!(
        svc.completion_for(&sweep.run).unwrap(),
        RunCompletion::Complete
    );

    let search = svc.run_sync(&engine, &lock_lease(6)).unwrap();
    assert!(search.run.stopped_at_first_failure);
    assert_eq!(store.count_trials(&search.run.id).unwrap(), 0);
}

#[test]
fn a_stored_sweep_reads_back_with_its_aggregate_and_the_report_shows_a_rate() {
    let (svc, _store, engine) = setup();
    let run = svc
        .run_sync_with_mode(&engine, &lock_lease(6), RunMode::Sweep)
        .unwrap()
        .run;
    let outcome = svc.outcome(&run.id).unwrap().unwrap();
    let summary = outcome
        .sweep
        .as_ref()
        .expect("a sweep reads back its summary");
    assert_eq!(summary.trials, 6);
    assert_eq!(summary.passes + summary.violations, 6);
    assert!(summary.violations > 0, "the fixture fails at these seeds");
    assert_eq!(
        summary.first_failing_seeds[0], 7,
        "seeds come back as stored"
    );
    let text = to_text("lock-lease", &outcome);
    assert!(text.contains("  sweep: 6 trials:"), "{text}");
    assert!(text.contains("Wilson 95% interval"), "{text}");
    assert!(!text.contains("first hit"), "{text}");
}

#[test]
fn a_search_run_reads_back_without_a_sweep_summary() {
    let (svc, _store, engine) = setup();
    let run = svc.run_sync(&engine, &lock_lease(6)).unwrap().run;
    assert!(svc.outcome(&run.id).unwrap().unwrap().sweep.is_none());
}

#[test]
fn the_server_decides_from_the_mode_whether_a_failed_run_stopped_at_its_first_failure() {
    let (svc, store, engine) = setup();
    let verdicts = [Pass, Violation, Pass];
    let sweep = lease_sweep(&svc, &engine, WORKER, 3);
    svc.ingest_trials(&sweep.job_id, WORKER, &rows(&verdicts))
        .unwrap();
    finish(&svc, &sweep, WORKER, sweep_outcome(&verdicts));
    assert!(
        !store
            .get_run(&sweep.run_id)
            .unwrap()
            .unwrap()
            .stopped_at_first_failure
    );

    let search = lease(&svc, &engine, WORKER);
    let reported = rows(&[Pass, Violation]);
    svc.ingest_trials(&search.job_id, WORKER, &reported)
        .unwrap();
    let outcome = RunOutcome {
        trials_reported: Some(2),
        ..RunOutcome::failed(2, 2, 5, failure())
    };
    finish(&svc, &search, WORKER, outcome);
    assert!(
        store
            .get_run(&search.run_id)
            .unwrap()
            .unwrap()
            .stopped_at_first_failure
    );
}

#[test]
fn a_failed_sweep_that_ran_fewer_trials_than_its_budget_without_a_limit_is_incomplete() {
    // What a worker that predates sweeps does with a sweep job: it stops at the first failure.
    let (svc, store, engine) = setup();
    let job = lease_sweep(&svc, &engine, WORKER, 10);
    let verdicts = [Pass, Pass, Violation];
    svc.ingest_trials(&job.job_id, WORKER, &rows(&verdicts))
        .unwrap();
    let outcome = RunOutcome {
        trials_reported: Some(3),
        ..RunOutcome::failed(3, 3, 5, failure())
    };
    finish(&svc, &job, WORKER, outcome);
    let run = store.get_run(&job.run_id).unwrap().unwrap();
    assert!(run.ingest_incomplete, "{run:?}");
    assert_eq!(svc.completion_for(&run).unwrap(), RunCompletion::EndedEarly);
}

#[test]
fn an_incomplete_sweep_is_reported_without_a_rate_and_has_no_summary() {
    let (svc, _store, engine) = setup();
    let job = lease_sweep(&svc, &engine, WORKER, 10);
    let verdicts = [Pass, Pass, Violation];
    svc.ingest_trials(&job.job_id, WORKER, &rows(&verdicts))
        .unwrap();
    let outcome = RunOutcome {
        trials_reported: Some(3),
        ..RunOutcome::failed(3, 3, 5, failure())
    };
    finish(&svc, &job, WORKER, outcome);
    let detail = svc.get_run(&job.run_id).unwrap().unwrap();
    assert!(
        detail.sweep.is_none(),
        "a first-hit count is not offered as a summary"
    );
    let stored = svc.outcome(&job.run_id).unwrap().unwrap();
    assert!(stored.sweep.is_none());
    let text = to_text("lock-lease", &stored);
    assert!(!text.contains("Wilson"), "{text}");
    assert!(!text.contains('%'), "no rate of any kind: {text}");
    assert!(!text.contains("sweep:"), "{text}");
}

#[test]
fn an_incomplete_sweep_that_passed_states_counts_only_not_a_rate() {
    let (svc, store, engine) = setup();
    let job = lease_sweep(&svc, &engine, WORKER, 10);
    svc.ingest_trials(&job.job_id, WORKER, &rows(&[Pass, Pass, Pass]))
        .unwrap();
    let outcome = RunOutcome {
        trials_reported: Some(3),
        ..RunOutcome::passed(3, 3, 5)
    };
    finish(&svc, &job, WORKER, outcome);
    assert!(
        store
            .get_run(&job.run_id)
            .unwrap()
            .unwrap()
            .ingest_incomplete
    );
    let stored = svc.outcome(&job.run_id).unwrap().unwrap();
    assert!(stored.rate_withheld && stored.sweep.is_none());
    let text = to_text("lock-lease", &stored);
    assert!(text.contains("counts only, not a rate"), "{text}");
    assert!(!text.contains("hits:") && !text.contains('%'), "{text}");
    assert!(!text.contains("upper bound"), "{text}");
}

#[test]
fn an_incomplete_sweep_that_failed_does_not_say_it_stopped_at_its_first_hit() {
    let (svc, _store, engine) = setup();
    let job = lease_sweep(&svc, &engine, WORKER, 10);
    svc.ingest_trials(&job.job_id, WORKER, &rows(&[Pass, Violation]))
        .unwrap();
    let outcome = RunOutcome {
        trials_reported: Some(2),
        ..RunOutcome::failed(2, 2, 5, failure())
    };
    finish(&svc, &job, WORKER, outcome);
    let text = to_text("lock-lease", &svc.outcome(&job.run_id).unwrap().unwrap());
    assert!(text.contains("counts only, not a rate"), "{text}");
    assert!(!text.contains("first hit"), "{text}");
}

/// A service whose digest allowance is one byte, so every trial's digest is replaced by a stand-in.
fn tiny_allowance() -> (
    hairspring_service::Service,
    std::sync::Arc<dyn hairspring_store::Store>,
    hairspring_engine::engine::Engine,
) {
    tiny_allowance_of(1)
}

/// A service whose per-run digest allowance is `bytes`. A trial row's digest is 4 bytes, so 5 holds one and replaces
/// the rest.
fn tiny_allowance_of(
    bytes: u64,
) -> (
    hairspring_service::Service,
    std::sync::Arc<dyn hairspring_store::Store>,
    hairspring_engine::engine::Engine,
) {
    let (svc, store, engine) = setup();
    let svc = svc.with_config(hairspring_service::ServiceConfig {
        digest_bytes_per_run: bytes,
        ..hairspring_service::ServiceConfig::default()
    });
    (svc, store, engine)
}

#[test]
fn a_sweep_that_ran_its_whole_budget_keeps_its_summary_when_only_its_digests_were_capped() {
    let (svc, store, engine) = tiny_allowance();
    let job = lease_sweep(&svc, &engine, WORKER, 4);
    let verdicts = [Pass, Violation, Pass, Pass];
    svc.ingest_trials(&job.job_id, WORKER, &rows(&verdicts))
        .unwrap();
    let mut outcome = sweep_outcome(&verdicts);
    outcome.trials_reported = Some(4);
    finish(&svc, &job, WORKER, outcome);
    let run = store.get_run(&job.run_id).unwrap().unwrap();
    assert!(
        run.ingest_incomplete,
        "the capped digests make the run incomplete"
    );
    assert_eq!(
        svc.completion_for(&run).unwrap(),
        RunCompletion::DigestAllowanceUsedUp
    );
    let detail = svc.get_run(&job.run_id).unwrap().unwrap();
    let summary = detail.sweep.expect("verdicts and seeds are all it reads");
    assert_eq!((summary.trials, summary.violations), (4, 1));
    let stored = svc.outcome(&job.run_id).unwrap().unwrap();
    assert!(!stored.rate_withheld);
    assert!(to_text("lock-lease", &stored).contains("Wilson 95% interval"));
}

#[test]
fn a_short_sweep_with_capped_digests_withholds_its_summary_and_rate_on_every_surface() {
    // The label says "digest allowance used up" (any stand-in does), but the run also stopped short of its budget
    // with no limit the server can verify, so what its rows hold depends on how it stopped.
    let (svc, store, engine) = tiny_allowance_of(5);
    let job = lease_sweep(&svc, &engine, WORKER, 10);
    svc.ingest_trials(&job.job_id, WORKER, &rows(&[Pass, Pass, Pass]))
        .unwrap();
    let outcome = RunOutcome {
        trials_reported: Some(3),
        ..RunOutcome::passed(3, 3, 5)
    };
    finish(&svc, &job, WORKER, outcome);
    let run = store.get_run(&job.run_id).unwrap().unwrap();
    assert_eq!(
        svc.completion_for(&run).unwrap(),
        RunCompletion::DigestAllowanceUsedUp,
        "the label is the allowance's, as for any run with a stand-in"
    );
    let detail = svc.get_run(&job.run_id).unwrap().unwrap();
    assert!(detail.sweep.is_none() && !detail.sweep_partial);
    // REST and MCP serve this value as it is.
    let json = serde_json::to_value(&detail).unwrap();
    assert!(json.get("sweep").is_none(), "{json}");
    let stored = svc.outcome(&job.run_id).unwrap().unwrap();
    assert!(stored.rate_withheld && stored.sweep.is_none());
    let text = to_text("lock-lease", &stored);
    assert!(text.contains("counts only, not a rate"), "{text}");
    assert!(!text.contains("hits:") && !text.contains('%'), "{text}");
    assert!(!text.contains("upper bound"), "{text}");
}

#[test]
fn a_worker_cannot_get_a_rate_for_a_short_sweep_by_over_claiming_its_trial_count() {
    // Three rows held, one digest capped, and a worker that says it ran all ten trials of its budget.
    let (svc, store, engine) = tiny_allowance_of(5);
    let job = lease_sweep(&svc, &engine, WORKER, 10);
    svc.ingest_trials(&job.job_id, WORKER, &rows(&[Pass, Pass, Pass]))
        .unwrap();
    let outcome = RunOutcome {
        trials_reported: Some(3),
        ..RunOutcome::passed(10, 10, 5)
    };
    finish(&svc, &job, WORKER, outcome);
    let run = store.get_run(&job.run_id).unwrap().unwrap();
    assert_eq!(run.trials, 10, "the stored figure is the worker's own");
    assert!(run.ingest_incomplete);
    assert_eq!(
        svc.completion_for(&run).unwrap(),
        RunCompletion::DigestAllowanceUsedUp
    );
    let detail = svc.get_run(&job.run_id).unwrap().unwrap();
    assert!(detail.sweep.is_none(), "{detail:?}");
    assert!(serde_json::to_value(&detail)
        .unwrap()
        .get("sweep")
        .is_none());
    let stored = svc.outcome(&job.run_id).unwrap().unwrap();
    assert!(stored.rate_withheld && stored.sweep.is_none());
    assert_eq!(
        stored.trials, 3,
        "the report counts the rows the server holds"
    );
    let text = to_text("lock-lease", &stored);
    assert!(
        text.contains("the server holds 3 of 10 trial rows"),
        "{text}"
    );
    assert!(text.contains("counts only, not a rate"), "{text}");
    assert!(!text.contains("hits:") && !text.contains('%'), "{text}");
}

#[test]
fn a_sweeps_report_counts_come_from_its_rows_not_from_its_workers_figures() {
    let (svc, _store, engine) = setup();
    let job = lease_sweep(&svc, &engine, WORKER, 10);
    svc.ingest_trials(&job.job_id, WORKER, &rows(&[Pass, Pass, Pass, Pass]))
        .unwrap();
    // A worker that claims ten trials, two of them inconclusive, though it holds four rows and none was.
    let outcome = RunOutcome {
        trials_reported: Some(4),
        ..RunOutcome::passed(10, 10, 5).with_inconclusive(2)
    };
    finish(&svc, &job, WORKER, outcome);
    let stored = svc.outcome(&job.run_id).unwrap().unwrap();
    assert!(stored.rate_withheld);
    assert_eq!((stored.trials, stored.inconclusive), (4, 0));
}

#[test]
fn a_sweep_that_ended_in_an_error_is_served_with_a_partial_marker() {
    let (svc, _store, engine) = setup();
    let job = lease_sweep(&svc, &engine, WORKER, 10);
    let log = rows(&[Pass, Violation]);
    svc.ingest_trials(&job.job_id, WORKER, &log).unwrap();
    let mut outcome = hairspring_engine::sweep::assemble_error(
        "cancelled",
        hairspring_engine::sweep::SweepEnd {
            steps_executed: 2,
            rows: log,
            failure: None,
            elapsed_ms: 1,
        },
    );
    outcome.trials_reported = Some(2);
    finish(&svc, &job, WORKER, outcome);
    let detail = svc.get_run(&job.run_id).unwrap().unwrap();
    assert!(detail.sweep.is_some());
    assert!(detail.sweep_partial);
    let json = serde_json::to_value(&detail).unwrap();
    assert_eq!(json["sweep_partial"], true);
}

#[test]
fn a_sweep_that_finished_is_not_marked_partial_and_a_search_has_no_marker() {
    let (svc, _store, engine) = setup();
    let sweep = svc
        .run_sync_with_mode(&engine, &lock_lease(3), RunMode::Sweep)
        .unwrap();
    assert!(!sweep.sweep_partial);
    assert!(serde_json::to_value(&sweep)
        .unwrap()
        .get("sweep_partial")
        .is_none());
}

#[test]
fn a_failed_sweep_cannot_skip_the_incomplete_mark_on_its_workers_word_about_steps() {
    let (svc, store, engine) = setup();
    let job = lease_sweep(&svc, &engine, WORKER, 10);
    let verdicts = [Pass, Violation];
    svc.ingest_trials(&job.job_id, WORKER, &rows(&verdicts))
        .unwrap();
    // The budget's step limit is 1000; the worker says it spent them all.
    let outcome = RunOutcome {
        trials_reported: Some(2),
        ..RunOutcome::failed(1000, 2, 5, failure())
    };
    finish(&svc, &job, WORKER, outcome);
    assert!(
        store
            .get_run(&job.run_id)
            .unwrap()
            .unwrap()
            .ingest_incomplete
    );
}

#[test]
fn a_finished_sweep_serves_its_summary_with_the_run_and_a_search_does_not() {
    let (svc, _store, engine) = setup();
    let sweep = svc
        .run_sync_with_mode(&engine, &lock_lease(5), RunMode::Sweep)
        .unwrap();
    let summary = sweep
        .sweep
        .as_ref()
        .expect("a sweep's detail carries its summary");
    assert_eq!(summary.trials, 5);
    let json = serde_json::to_value(&sweep).unwrap();
    assert_eq!(json["sweep"]["trials"], 5);
    assert_eq!(json["sweep"]["first_failing_seeds"][0], "7");
    let search = svc.run_sync(&engine, &lock_lease(5)).unwrap();
    assert!(search.sweep.is_none());
    assert!(serde_json::to_value(&search)
        .unwrap()
        .get("sweep")
        .is_none());
}

#[test]
fn a_sweep_that_is_still_running_serves_no_summary() {
    let (svc, _store, engine) = setup();
    let job = lease_sweep(&svc, &engine, WORKER, 3);
    svc.ingest_trials(&job.job_id, WORKER, &rows(&[Pass, Pass]))
        .unwrap();
    assert!(svc.get_run(&job.run_id).unwrap().unwrap().sweep.is_none());
}

#[test]
fn a_sweep_row_must_carry_the_seed_its_position_names() {
    let (svc, store, engine) = setup();
    let job = lease_sweep(&svc, &engine, WORKER, 3);
    // The run starts at seed 1, so trial 1 is seed 2: a worker cannot name another failing seed.
    for forged in [1u64, 99, u64::MAX] {
        let mut log = rows(&[Pass, Violation]);
        log[1].seed = forged;
        let err = svc.ingest_trials(&job.job_id, WORKER, &log).unwrap_err();
        assert!(
            matches!(err, ServiceError::InvalidRequest(_)),
            "{forged}: {err:?}"
        );
    }
    assert_eq!(store.count_trials(&job.run_id).unwrap(), 0);
    svc.ingest_trials(&job.job_id, WORKER, &rows(&[Pass, Violation]))
        .unwrap();
}

#[test]
fn a_sweep_seed_rule_wraps_at_the_top_of_the_seed_space() {
    let (svc, _store, engine) = setup();
    let req = StartRun {
        seed: Some(u64::MAX),
        ..lock_lease(3)
    };
    svc.start_run_with_mode(&engine, &req, RunMode::Sweep)
        .unwrap();
    let job = svc.lease(WORKER).unwrap().unwrap();
    let mut log = rows(&[Pass, Pass]);
    log[0].seed = u64::MAX;
    log[1].seed = 0;
    svc.ingest_trials(&job.job_id, WORKER, &log).unwrap();
}

#[test]
fn a_sweep_that_ran_every_trial_of_its_budget_is_complete() {
    let (svc, store, engine) = setup();
    let job = lease_sweep(&svc, &engine, WORKER, 4);
    let verdicts = [Pass, Violation, Pass, Pass];
    svc.ingest_trials(&job.job_id, WORKER, &rows(&verdicts))
        .unwrap();
    let mut outcome = sweep_outcome(&verdicts);
    outcome.trials_reported = Some(4);
    finish(&svc, &job, WORKER, outcome);
    let run = store.get_run(&job.run_id).unwrap().unwrap();
    assert!(!run.ingest_incomplete);
    assert_eq!(svc.completion_for(&run).unwrap(), RunCompletion::Complete);
}

#[test]
fn a_workers_own_sweep_summary_is_never_stored_or_trusted() {
    let (svc, _store, engine) = setup();
    let job = lease_sweep(&svc, &engine, WORKER, 2);
    svc.ingest_trials(&job.job_id, WORKER, &rows(&[Pass, Pass]))
        .unwrap();
    // Consistent with itself and with its trial count, but not with the rows the server holds.
    let claim = SweepSummary {
        trials: 2,
        violations: 2,
        first_failing_seeds: vec![1, 2],
        ..SweepSummary::default()
    };
    let outcome = RunOutcome {
        trials_reported: Some(2),
        ..RunOutcome::passed(2, 2, 5).with_sweep(claim)
    };
    finish(&svc, &job, WORKER, outcome);
    let stored = svc.outcome(&job.run_id).unwrap().unwrap();
    let summary = stored.sweep.unwrap();
    assert_eq!((summary.violations, summary.passes), (0, 2));
}

#[test]
fn an_inconsistent_or_oversize_sweep_summary_is_refused() {
    let (svc, _store, engine) = setup();
    let job = lease_sweep(&svc, &engine, WORKER, 5);
    let bad = [
        // The verdict counts do not add up to the trials.
        SweepSummary {
            trials: 5,
            passes: 1,
            ..SweepSummary::default()
        },
        // It does not match the outcome's own trial count.
        SweepSummary {
            trials: 4,
            passes: 4,
            ..SweepSummary::default()
        },
        // It names more failing seeds than a summary may.
        SweepSummary {
            trials: 5,
            violations: 5,
            first_failing_seeds: (0..=MAX_FIRST_FAILING_SEEDS as u64).collect(),
            ..SweepSummary::default()
        },
    ];
    for summary in bad {
        let outcome = RunOutcome::passed(5, 5, 5).with_sweep(summary);
        let err = svc.complete(&job.job_id, WORKER, &outcome).unwrap_err();
        assert!(matches!(err, ServiceError::InvalidRequest(_)), "{err:?}");
    }
}

#[test]
fn a_trial_record_past_the_runs_trial_budget_is_refused() {
    let (svc, store, engine) = setup();
    let job = lease_sweep(&svc, &engine, WORKER, 3);
    let log = rows(&[Pass, Pass, Pass, Pass]);
    let err = svc.ingest_trials(&job.job_id, WORKER, &log).unwrap_err();
    assert!(matches!(err, ServiceError::InvalidRequest(_)), "{err:?}");
    assert_eq!(
        store.count_trials(&job.run_id).unwrap(),
        0,
        "all or nothing"
    );
    svc.ingest_trials(&job.job_id, WORKER, &log[..3]).unwrap();
    assert_eq!(store.count_trials(&job.run_id).unwrap(), 3);
}

#[test]
fn a_trial_record_numbered_at_the_trial_cap_is_refused_even_for_a_budget_at_the_cap() {
    let (svc, _store, engine) = setup();
    let job = lease_sweep(&svc, &engine, WORKER, MAX_TRIALS_CAP);
    let mut log = rows(&[Pass]);
    log[0].seq = MAX_TRIALS_CAP;
    assert!(svc.ingest_trials(&job.job_id, WORKER, &log).is_err());
}

#[test]
fn every_verdict_a_sweep_can_produce_is_accepted_and_stored_with_its_verdict() {
    let (svc, store, engine) = setup();
    let job = lease_sweep(&svc, &engine, WORKER, 5);
    let verdicts = [
        Pass,
        Violation,
        ReportedVerdict::Inconclusive,
        ReportedVerdict::Unusable,
        Infra,
    ];
    svc.ingest_trials(&job.job_id, WORKER, &rows(&verdicts))
        .unwrap();
    let stored: Vec<_> = store
        .list_trials(&job.run_id, None, 10)
        .unwrap()
        .iter()
        .map(|t| t.verdict.as_str())
        .collect();
    assert_eq!(
        stored,
        vec!["pass", "violation", "inconclusive", "unusable", "infra"]
    );
}

#[test]
fn the_in_memory_digest_bound_of_a_sweep_is_the_servers_allowance() {
    assert_eq!(
        MAX_DIGEST_BYTES_IN_MEMORY,
        hairspring_store::MAX_DIGEST_BYTES_PER_RUN
    );
}

#[test]
fn a_sweep_is_stored_and_reported_as_a_sweep_and_a_search_as_a_search() {
    let (svc, store, engine) = setup();
    let sweep = svc
        .start_run_with_mode(&engine, &lock_lease(3), RunMode::Sweep)
        .unwrap();
    let search = svc.start_run(&engine, &lock_lease(3)).unwrap();
    assert_eq!(
        (sweep.mode.as_str(), search.mode.as_str()),
        ("sweep", "search")
    );
    let listed: Vec<(String, String)> = svc
        .list_runs(10)
        .unwrap()
        .into_iter()
        .map(|r| (r.id, r.mode))
        .collect();
    assert!(
        listed.contains(&(sweep.id.clone(), "sweep".to_string())),
        "{listed:?}"
    );
    assert!(
        listed.contains(&(search.id.clone(), "search".to_string())),
        "{listed:?}"
    );
    assert_eq!(svc.get_run(&sweep.id).unwrap().unwrap().run.mode, "sweep");
    assert_eq!(svc.get_run(&search.id).unwrap().unwrap().run.mode, "search");
    assert_eq!(store.get_run(&sweep.id).unwrap().unwrap().mode, "sweep");
}

// ---- what a sweep says about the seeds it was asked for ------------------------------------------------------------

#[test]
fn a_sweep_that_stopped_at_its_limit_says_how_many_seeds_ran_why_and_where_to_go_on() {
    let (svc, _store, engine) = setup();
    let job = lease_sweep(&svc, &engine, WORKER, 10);
    let verdicts = [Pass, Pass, Pass];
    svc.ingest_trials(&job.job_id, WORKER, &rows(&verdicts))
        .unwrap();
    let mut outcome = sweep_outcome(&verdicts);
    outcome.trials_reported = Some(3);
    // The worker used the step limit of the run (1000), which the server checks for itself.
    outcome.steps_executed = 1000;
    finish(&svc, &job, WORKER, outcome);
    let stored = svc.outcome(&job.run_id).unwrap().unwrap();
    // The fault: nothing in the outcome said that seven of the ten seeds were never run.
    assert_eq!(stored.status, hairspring_engine::report::RunStatus::Passed);
    let c = stored.coverage.expect("a sweep states its coverage");
    assert_eq!((c.seeds_requested, c.seeds_run, c.first_seed), (10, 3, 1));
    assert_eq!(c.next_seed, Some(4));
    assert_eq!(c.ended_because.as_str(), "time_or_step_limit");
    let json = serde_json::to_value(&stored).unwrap();
    assert_eq!(json["coverage"]["seeds_requested"], 10);
    assert_eq!(json["coverage"]["next_seed"], "4");
    assert_eq!(json["coverage"]["ended_because"], "time_or_step_limit");
}

#[test]
fn a_sweep_that_ran_every_seed_says_so_and_has_nowhere_to_go_on_from() {
    let (svc, _store, engine) = setup();
    let job = lease_sweep(&svc, &engine, WORKER, 4);
    let verdicts = [Pass, Violation, Pass, Pass];
    svc.ingest_trials(&job.job_id, WORKER, &rows(&verdicts))
        .unwrap();
    let mut outcome = sweep_outcome(&verdicts);
    outcome.trials_reported = Some(4);
    finish(&svc, &job, WORKER, outcome);
    let c = svc.outcome(&job.run_id).unwrap().unwrap().coverage.unwrap();
    assert_eq!((c.seeds_requested, c.seeds_run, c.next_seed), (4, 4, None));
    assert_eq!(c.ended_because.as_str(), "complete");
}

#[test]
fn a_sweep_whose_trial_rows_do_not_match_what_the_worker_ran_says_it_ended_early() {
    let (svc, _store, engine) = setup();
    let job = lease_sweep(&svc, &engine, WORKER, 10);
    svc.ingest_trials(&job.job_id, WORKER, &rows(&[Pass, Pass, Pass]))
        .unwrap();
    let outcome = RunOutcome {
        trials_reported: Some(3),
        ..RunOutcome::passed(3, 3, 5)
    };
    finish(&svc, &job, WORKER, outcome);
    let c = svc.outcome(&job.run_id).unwrap().unwrap().coverage.unwrap();
    assert_eq!((c.seeds_run, c.next_seed), (3, Some(4)));
    assert_eq!(c.ended_because.as_str(), "ended_early");
}

#[test]
fn a_search_run_has_no_seed_coverage() {
    let (svc, _store, engine) = setup();
    svc.start_run(&engine, &lock_lease(10)).unwrap();
    let job = svc.lease(WORKER).unwrap().expect("a job");
    finish(&svc, &job, WORKER, RunOutcome::passed(3, 3, 5));
    assert!(svc
        .outcome(&job.run_id)
        .unwrap()
        .unwrap()
        .coverage
        .is_none());
}

#[test]
fn a_run_is_held_to_the_wall_cap_of_the_engine_that_starts_it() {
    let (svc, store, engine) = setup();
    let ask = |engine: &hairspring_engine::engine::Engine| {
        let req = StartRun {
            target: "lock-lease".into(),
            seed: Some(1),
            budget: Some(Budget {
                max_steps: 1000,
                max_trials: 4,
                wall_secs: 1_800,
            }),
        };
        let run = svc
            .start_run_with_mode(engine, &req, RunMode::Sweep)
            .unwrap();
        store.get_run(&run.id).unwrap().unwrap().config_json
    };
    // The server and the MCP server start runs with an engine as it is built: 600 s.
    assert!(ask(&engine).contains(r#""wall_secs":600"#), "default cap");
    // A caller that built its engine to allow more (the command line, for a run on its own machine) gets what it asked for.
    let wider = engine.clone().with_wall_cap_secs(86_400);
    assert!(ask(&wider).contains(r#""wall_secs":1800"#), "wider cap");
}

#[test]
fn a_worker_may_report_an_inconclusive_sweep_but_its_own_seed_coverage_is_never_read() {
    let (svc, _store, engine) = setup();
    let job = lease_sweep(&svc, &engine, WORKER, 4);
    let outcome = RunOutcome {
        status: hairspring_engine::report::RunStatus::Inconclusive,
        coverage: Some(hairspring_engine::coverage::SeedCoverage::new(
            1,
            4,
            4,
            hairspring_engine::coverage::EndedBecause::Complete,
        )),
        ..RunOutcome::passed(1, 1, 5)
    };
    svc.complete(&job.job_id, WORKER, &outcome).unwrap();
    let stored = svc.outcome(&job.run_id).unwrap().unwrap();
    assert_eq!(
        stored.status,
        hairspring_engine::report::RunStatus::Inconclusive
    );
    assert_ne!(
        stored.coverage, outcome.coverage,
        "the server works its own out"
    );
}

// ---- seeds the run's own budget cut short did not run ----------------------------------------------------------------

use hairspring_engine::report::RunStatus;
use ReportedVerdict::Cut;

/// A finished sweep of `verdicts` (seeds 1, 2, ...), started as the command line starts one with `named` set.
fn finished_with(
    verdicts: &[ReportedVerdict],
    named: bool,
) -> hairspring_engine::report::RunOutcome {
    let (svc, _store, engine) = setup();
    let req = StartRun {
        target: "lock-lease".into(),
        seed: Some(1),
        budget: Some(Budget {
            max_steps: 1000,
            max_trials: verdicts.len() as u64,
            wall_secs: 30,
        }),
    };
    svc.start_run_in(&engine, &req, RunMode::Sweep, named)
        .unwrap();
    let job = svc.lease(WORKER).unwrap().expect("a job");
    svc.ingest_trials(&job.job_id, WORKER, &rows(verdicts))
        .unwrap();
    let mut outcome = sweep_outcome(verdicts);
    outcome.trials_reported = Some(verdicts.len() as u64);
    finish(&svc, &job, WORKER, outcome);
    svc.outcome(&job.run_id).unwrap().unwrap()
}

#[test]
fn a_seed_the_run_cut_short_is_not_counted_as_run_even_when_every_row_is_there() {
    // All four rows are stored, so the old count said the sweep was complete; seed 3 was cut.
    let out = finished_with(&[Pass, Pass, Cut, Pass], false);
    let c = out.coverage.unwrap();
    assert_eq!((c.seeds_requested, c.seeds_run), (4, 3), "{c:?}");
    assert_eq!(
        c.next_seed,
        Some(3),
        "the lowest seed that did not run, not the one after it"
    );
    assert_eq!(c.ended_because.as_str(), "time_or_step_limit");
    assert_eq!(out.status, RunStatus::Passed, "no range was named");
    assert!(
        c.line().unwrap().contains("go on with --seeds 3..5"),
        "{:?}",
        c.line()
    );
}

#[test]
fn a_named_range_with_a_cut_seed_and_no_failure_is_inconclusive_in_the_stored_run() {
    let out = finished_with(&[Pass, Pass, Cut, Pass], true);
    assert_eq!(out.status, RunStatus::Inconclusive);
    assert!(out.coverage.unwrap().range_named);
}

#[test]
fn a_cut_seed_does_not_hide_a_violation_the_sweep_found() {
    let out = finished_with(&[Pass, Violation, Cut, Pass], true);
    assert_eq!(out.status, RunStatus::Failed);
}

#[test]
fn a_cut_seed_counts_with_the_inconclusive_trials_so_the_counts_still_add_up() {
    let out = finished_with(&[Pass, Pass, Cut, Pass], false);
    let s = out.sweep.unwrap();
    assert_eq!((s.trials, s.passes, s.inconclusive), (4, 3, 1));
    assert!(s.is_consistent());
}

// ---- seeds that gave no answer are not a pass --------------------------------------------------------------------------

use hairspring_store::RunState;
use ReportedVerdict::{Inconclusive, Unusable};

/// A finished sweep of `rows`, reported by a worker whose outcome says `reported`, with the state the run was stored in.
fn finished_as_reported(
    rows: Vec<TrialReport>,
    reported: RunStatus,
) -> (hairspring_engine::report::RunOutcome, RunState) {
    let (svc, store, engine) = setup();
    let req = StartRun {
        target: "lock-lease".into(),
        seed: Some(1),
        budget: Some(Budget {
            max_steps: 1000,
            max_trials: rows.len() as u64,
            wall_secs: 30,
        }),
    };
    svc.start_run_in(&engine, &req, RunMode::Sweep, false)
        .unwrap();
    let job = svc.lease(WORKER).unwrap().expect("a job");
    svc.ingest_trials(&job.job_id, WORKER, &rows).unwrap();
    let violated = rows.iter().any(|r| r.verdict == Violation);
    let outcome = RunOutcome {
        status: reported,
        trials_reported: Some(rows.len() as u64),
        ..hairspring_engine::sweep::assemble(hairspring_engine::sweep::SweepEnd {
            steps_executed: rows.len() as u64,
            rows: rows.clone(),
            failure: violated.then(failure),
            elapsed_ms: 5,
        })
    };
    finish(&svc, &job, WORKER, outcome);
    let state = store.get_run(&job.run_id).unwrap().unwrap().state;
    (svc.outcome(&job.run_id).unwrap().unwrap(), state)
}

#[test]
fn a_seed_with_no_answer_of_any_kind_makes_the_stored_sweep_inconclusive_not_passed() {
    for undecided in [Inconclusive, Unusable, Infra] {
        let (out, state) = finished_as_reported(rows(&[Pass, undecided, Pass]), RunStatus::Passed);
        assert_eq!(out.status, RunStatus::Inconclusive, "{undecided:?}");
        assert_eq!(state, RunState::Inconclusive, "{undecided:?}");
        assert!(out.failure.is_none() && out.error.is_none());
        assert_eq!(out.sweep.unwrap().undecided(), 1);
    }
}

#[test]
fn a_worker_that_says_passed_is_not_believed_when_the_rows_hold_a_seed_with_no_answer() {
    // An older worker has no inconclusive status to report; the rows the server holds decide.
    let (out, _) = finished_as_reported(rows(&[Pass, Unusable]), RunStatus::Passed);
    assert_eq!(out.status, RunStatus::Inconclusive);
}

#[test]
fn a_sweep_in_which_every_seed_was_answered_is_still_stored_as_passed() {
    let (out, state) = finished_as_reported(rows(&[Pass, Pass, Pass]), RunStatus::Passed);
    assert_eq!((out.status, state), (RunStatus::Passed, RunState::Passed));
}

#[test]
fn a_seed_the_run_cut_short_is_not_one_that_gave_no_answer_in_the_stored_run() {
    let (out, state) = finished_as_reported(rows(&[Pass, Cut]), RunStatus::Passed);
    assert_eq!((out.status, state), (RunStatus::Passed, RunState::Passed));
    let (out, _) = finished_as_reported(rows(&[Pass, Cut, Inconclusive]), RunStatus::Passed);
    assert_eq!(out.status, RunStatus::Inconclusive);
}

#[test]
fn a_seed_that_ran_out_of_time_beside_others_keeps_the_stored_run_from_a_pass_whatever_the_worker_says(
) {
    // What the dhyve backend sends when one of several seeds at once was not run again alone, from a worker that says PASSED.
    let mut sent = rows(&[Pass, Inconclusive, Pass]);
    sent[1].reason = "it ran out of time beside other seeds, and the run's time was used up before it could run again alone".into();
    let (out, state) = finished_as_reported(sent.clone(), RunStatus::Passed);
    assert_eq!(
        (out.status, state),
        (RunStatus::Inconclusive, RunState::Inconclusive)
    );
    let coverage = out.coverage.unwrap();
    assert_eq!((coverage.seeds_run, coverage.next_seed), (3, None));
    // A search, with its rows held and with none of them.
    for held in [true, false] {
        let (svc, store, engine) = setup();
        let job = lease(&svc, &engine, WORKER);
        if held {
            svc.ingest_trials(&job.job_id, WORKER, &sent).unwrap();
        }
        let claim = RunOutcome {
            trials_reported: held.then_some(3),
            ..RunOutcome::passed(3, 3, 5).with_inconclusive(u64::from(!held))
        };
        svc.complete(&job.job_id, WORKER, &claim).unwrap();
        let state = store.get_run(&job.run_id).unwrap().unwrap().state;
        assert_eq!(state, RunState::Inconclusive, "rows held: {held}");
    }
}

#[test]
fn a_violation_beats_a_seed_with_no_answer_in_the_stored_run() {
    let (out, state) = finished_as_reported(rows(&[Violation, Unusable]), RunStatus::Failed);
    assert_eq!((out.status, state), (RunStatus::Failed, RunState::Failed));
}

#[test]
fn a_run_stored_as_passed_before_this_rule_keeps_the_status_it_was_saved_with() {
    let (svc, store, engine) = setup();
    let req = StartRun {
        target: "lock-lease".into(),
        seed: Some(1),
        budget: Some(Budget {
            max_steps: 1000,
            max_trials: 3,
            wall_secs: 30,
        }),
    };
    let run = svc
        .start_run_in(&engine, &req, RunMode::Sweep, false)
        .unwrap();
    let job = svc.lease(WORKER).unwrap().expect("a job");
    svc.ingest_trials(&job.job_id, WORKER, &rows(&[Pass, Unusable, Pass]))
        .unwrap();
    store
        .finish_run(&run.id, RunState::Passed, 3, 3, None, 9)
        .unwrap();
    let out = svc.outcome(&run.id).unwrap().unwrap();
    assert_eq!(
        out.status,
        RunStatus::Passed,
        "no migration: it was saved as passed"
    );
}

#[test]
fn a_timed_out_trial_that_printed_a_marker_is_counted_as_unproven_and_not_as_a_violation() {
    let mut log = rows(&[Pass, Inconclusive]);
    log[1].reason =
        "timed out after 3s; it had printed a violation marker (x), which is UNPROVEN".into();
    let (out, _) = finished_as_reported(log, RunStatus::Passed);
    assert_eq!(out.status, RunStatus::Inconclusive);
    let s = out.sweep.unwrap();
    assert_eq!((s.unproven, s.violations), (1, 0));
    assert!(out.failure.is_none());
}

#[test]
fn a_search_a_worker_reports_as_inconclusive_is_stored_and_read_back_as_inconclusive() {
    let (svc, store, engine) = setup();
    let job = lease(&svc, &engine, WORKER);
    let outcome = RunOutcome {
        status: RunStatus::Inconclusive,
        ..RunOutcome::passed(3, 3, 5).with_inconclusive(1)
    };
    svc.complete(&job.job_id, WORKER, &outcome).unwrap();
    assert_eq!(
        store.get_run(&job.run_id).unwrap().unwrap().state,
        RunState::Inconclusive
    );
    let out = svc.outcome(&job.run_id).unwrap().unwrap();
    assert_eq!(out.status, RunStatus::Inconclusive);
    assert!(
        to_text("t", &out).starts_with("INCONCLUSIVE"),
        "no pass is claimed"
    );
}

#[test]
fn a_worker_that_says_inconclusive_is_not_believed_when_every_row_was_answered() {
    let (out, state) = finished_as_reported(rows(&[Pass, Pass]), RunStatus::Inconclusive);
    assert_eq!((out.status, state), (RunStatus::Passed, RunState::Passed));
}

#[test]
fn a_worker_that_says_passed_is_not_believed_when_a_row_is_a_violation() {
    let (out, state) = finished_as_reported(rows(&[Pass, Violation]), RunStatus::Passed);
    assert_eq!((out.status, state), (RunStatus::Failed, RunState::Failed));
}

#[test]
fn an_inconclusive_report_that_carries_a_failure_is_refused() {
    let (svc, _store, engine) = setup();
    let job = lease(&svc, &engine, WORKER);
    let outcome = RunOutcome {
        status: RunStatus::Inconclusive,
        failure: Some(failure()),
        ..RunOutcome::passed(3, 3, 5).with_inconclusive(1)
    };
    assert!(svc.complete(&job.job_id, WORKER, &outcome).is_err());
}

#[test]
fn a_search_an_older_worker_reports_as_passed_with_a_trial_without_a_verdict_reads_as_inconclusive()
{
    let (svc, store, engine) = setup();
    let job = lease(&svc, &engine, WORKER);
    let outcome = RunOutcome::passed(3, 3, 5).with_inconclusive(1);
    svc.complete(&job.job_id, WORKER, &outcome).unwrap();
    assert_eq!(
        store.get_run(&job.run_id).unwrap().unwrap().state,
        RunState::Inconclusive
    );
    let out = svc.outcome(&job.run_id).unwrap().unwrap();
    assert_eq!(out.status, RunStatus::Inconclusive);
}

#[test]
fn a_search_with_every_trial_answered_is_stored_as_passed() {
    let (svc, store, engine) = setup();
    let job = lease(&svc, &engine, WORKER);
    svc.complete(&job.job_id, WORKER, &RunOutcome::passed(3, 3, 5))
        .unwrap();
    assert_eq!(
        store.get_run(&job.run_id).unwrap().unwrap().state,
        RunState::Passed
    );
}

fn sweep_job(
    trials: u64,
) -> (
    hairspring_service::Service,
    std::sync::Arc<dyn hairspring_store::Store>,
    hairspring_service::LeasedJob,
) {
    let (svc, store, engine) = setup();
    let req = StartRun {
        target: "lock-lease".into(),
        seed: Some(1),
        budget: Some(Budget {
            max_steps: 1000,
            max_trials: trials,
            wall_secs: 30,
        }),
    };
    svc.start_run_in(&engine, &req, RunMode::Sweep, false)
        .unwrap();
    let job = svc.lease(WORKER).unwrap().expect("a job");
    (svc, store, job)
}

#[test]
fn a_run_made_failed_from_its_rows_prints_failed_in_every_format_and_names_the_seed() {
    let mut log = rows(&[Pass, Violation, Violation]);
    log[1].reason = "lowest seed reason".into();
    log[2].reason = "later reason".into();
    let (svc, _store, job) = sweep_job(3);
    svc.ingest_trials(&job.job_id, WORKER, &log).unwrap();
    // The worker says it passed and sends no failure record.
    let claim = RunOutcome {
        trials_reported: Some(3),
        ..RunOutcome::passed(3, 3, 5)
    };
    svc.complete(&job.job_id, WORKER, &claim).unwrap();
    let out = svc.outcome(&job.run_id).unwrap().unwrap();
    assert_eq!(out.status, RunStatus::Failed);
    assert!(out.failure.is_none());
    let text = to_text("t", &out);
    assert!(text.starts_with("FAILED"), "{text}");
    assert!(
        text.contains("a trial was a violation, but the worker sent no failure record"),
        "{text}"
    );
    assert!(
        text.contains("lowest violating seed 2: see trial 1 of this run in the web UI or the API"),
        "{text}"
    );
    assert!(!text.contains("PASSED"), "{text}");
    let results = vec![("t".to_string(), out)];
    let junit = hairspring_engine::format::to_junit(&results);
    assert!(
        junit.contains("failures=\"1\"") && junit.contains("<failure message=\""),
        "{junit}"
    );
    assert!(junit.contains("lowest violating seed 2"), "{junit}");
    let sarif = hairspring_engine::format::to_sarif(&results);
    assert!(
        sarif.contains("hairspring/violation") && sarif.contains("lowest violating seed 2"),
        "{sarif}"
    );
}

#[test]
fn rows_the_server_lost_never_turn_an_inconclusive_run_into_a_pass() {
    // Two rows held, all answered, but the worker ran five trials and said one gave no answer.
    let (svc, store, job) = sweep_job(5);
    svc.ingest_trials(&job.job_id, WORKER, &rows(&[Pass, Pass]))
        .unwrap();
    let claim = RunOutcome {
        status: RunStatus::Inconclusive,
        trials_reported: Some(2),
        ..RunOutcome::passed(5, 5, 5).with_inconclusive(1)
    };
    svc.complete(&job.job_id, WORKER, &claim).unwrap();
    assert_eq!(
        store.get_run(&job.run_id).unwrap().unwrap().state,
        RunState::Inconclusive
    );
    let text = to_text("t", &svc.outcome(&job.run_id).unwrap().unwrap());
    assert!(text.starts_with("INCONCLUSIVE"), "{text}");
}

#[test]
fn a_search_that_rated_nothing_is_an_error_that_says_run() {
    let (svc, store, engine) = setup();
    let job = lease(&svc, &engine, WORKER);
    svc.ingest_trials(&job.job_id, WORKER, &rows(&[Inconclusive, Inconclusive]))
        .unwrap();
    let claim = RunOutcome {
        trials_reported: Some(2),
        ..RunOutcome::passed(2, 2, 5).with_inconclusive(2)
    };
    svc.complete(&job.job_id, WORKER, &claim).unwrap();
    assert_eq!(
        store.get_run(&job.run_id).unwrap().unwrap().state,
        RunState::Error
    );
    let out = svc.outcome(&job.run_id).unwrap().unwrap();
    let text = to_text("t", &out);
    assert!(
        text.starts_with("ERROR") && text.contains("no trial of the run was rated"),
        "{text}"
    );
}

/// The state of a run whose first attempt stored rows with these verdicts and was interrupted, and whose second sends no rows
/// and says it passed.
fn passed_after_an_attempt_that_left(verdicts: &[ReportedVerdict]) -> RunState {
    let (svc, store, job) = sweep_job(3);
    svc.ingest_trials(&job.job_id, WORKER, &rows(verdicts))
        .unwrap();
    svc.fail(&job.job_id, WORKER, "interrupted").unwrap();
    let again = svc.lease(WORKER).unwrap().expect("requeued");
    svc.complete(&again.job_id, WORKER, &RunOutcome::passed(3, 3, 5))
        .unwrap();
    store.get_run(&job.run_id).unwrap().unwrap().state
}

#[test]
fn of_the_rows_an_earlier_attempt_left_only_a_violation_decides_a_later_one() {
    assert_eq!(
        passed_after_an_attempt_that_left(&[Pass, Violation, Pass]),
        RunState::Failed,
        "a failure that was seen is not forgotten"
    );
    assert_eq!(
        passed_after_an_attempt_that_left(&[Pass, Inconclusive, Pass]),
        RunState::Passed,
        "a trial without an answer was run again"
    );
}

/// Attempt one ingests a row and fails; attempt two is finished by an in-process worker that hands over its trial log
/// and claims a pass. Returns the state stored.
fn retried_with_log(sweep: bool, log: Vec<TrialReport>) -> RunState {
    let (svc, store, engine) = setup();
    let req = StartRun {
        seed: Some(1),
        ..lock_lease(log.len() as u64)
    };
    let mode = if sweep {
        RunMode::Sweep
    } else {
        RunMode::Search
    };
    svc.start_run_in(&engine, &req, mode, false).unwrap();
    let job = svc.lease(WORKER).unwrap().expect("a job");
    svc.ingest_trials(&job.job_id, WORKER, &rows(&[Pass]))
        .unwrap();
    svc.fail(&job.job_id, WORKER, "interrupted").unwrap();
    let again = svc.lease(WORKER).unwrap().expect("requeued");
    let n = log.len() as u64;
    let claim = RunOutcome::passed(n, n, 5).with_trial_log(log);
    svc.complete(&again.job_id, WORKER, &claim).unwrap();
    store.get_run(&job.run_id).unwrap().unwrap().state
}

#[test]
fn the_rows_a_retried_in_process_run_hands_over_decide_it_and_are_not_stale() {
    assert_eq!(
        retried_with_log(true, rows(&[Pass, Violation])),
        RunState::Failed
    );
    assert_eq!(
        retried_with_log(true, rows(&[Pass, Inconclusive])),
        RunState::Inconclusive
    );
    assert_eq!(
        retried_with_log(false, rows(&[Pass, Inconclusive])),
        RunState::Inconclusive
    );
    assert_eq!(
        retried_with_log(false, rows(&[Pass, Pass])),
        RunState::Passed
    );
}

#[test]
fn a_run_that_holds_fewer_rows_than_were_reported_says_so_in_its_text() {
    let (svc, _store, job) = sweep_job(3);
    svc.ingest_trials(&job.job_id, WORKER, &rows(&[Pass, Pass]))
        .unwrap();
    let claim = RunOutcome {
        trials_reported: Some(2),
        ..RunOutcome::passed(3, 3, 5)
    };
    svc.complete(&job.job_id, WORKER, &claim).unwrap();
    let out = svc.outcome(&job.run_id).unwrap().unwrap();
    let text = to_text("t", &out);
    assert!(
        text.contains("the server holds 2 of 3 trial rows"),
        "{text}"
    );
}

#[test]
fn a_pass_of_no_trial_and_no_rows_is_an_error_not_a_pass() {
    // What a WebAssembly search whose first trial outlasts the run's time reports.
    let (svc, store, engine) = setup();
    let job = lease(&svc, &engine, WORKER);
    svc.complete(&job.job_id, WORKER, &RunOutcome::passed(0, 0, 5))
        .unwrap();
    assert_eq!(
        store.get_run(&job.run_id).unwrap().unwrap().state,
        RunState::Error
    );
    let text = to_text("t", &svc.outcome(&job.run_id).unwrap().unwrap());
    assert!(text.starts_with("ERROR"), "{text}");
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Search,
    Sweep,
    NamedSweep,
}

/// Runs one cell of the table: `held` of 3 trial rows reach the server, and the worker reports 3 trials.
fn cell(kind: Kind, held: usize, verdict: &str) -> (RunState, String) {
    let (svc, store, engine) = setup();
    let (mode, named) = match kind {
        Kind::Search => (RunMode::Search, false),
        Kind::Sweep => (RunMode::Sweep, false),
        Kind::NamedSweep => (RunMode::Sweep, true),
    };
    let req = StartRun {
        seed: Some(1),
        ..lock_lease(3)
    };
    svc.start_run_in(&engine, &req, mode, named).unwrap();
    let job = svc.lease(WORKER).unwrap().expect("a job");
    let verdicts: Vec<ReportedVerdict> = match verdict {
        "pass" => vec![Pass, Pass, Pass],
        "undecided" => vec![Pass, Pass, Inconclusive],
        _ => vec![Pass, Violation, Pass],
    };
    let log = rows(&verdicts);
    // Rows the server never receives are the last ones, which is where a lost batch is.
    let held_rows: Vec<TrialReport> = log.iter().take(held).cloned().collect();
    if !held_rows.is_empty() {
        svc.ingest_trials(&job.job_id, WORKER, &held_rows).unwrap();
    }
    let claim = match verdict {
        // The worker says it passed, though a row it sent is a violation.
        "pass" | "unreported" => RunOutcome::passed(3, 3, 5),
        "undecided" => RunOutcome {
            status: hairspring_engine::report::RunStatus::Inconclusive,
            ..RunOutcome::passed(3, 3, 5).with_inconclusive(1)
        },
        _ => RunOutcome::failed(3, 3, 5, failure()),
    };
    let claim = RunOutcome {
        trials_reported: Some(held as u64),
        ..claim
    };
    svc.complete(&job.job_id, WORKER, &claim).unwrap();
    let state = store.get_run(&job.run_id).unwrap().unwrap().state;
    let out = svc.outcome(&job.run_id).unwrap().unwrap();
    (state, to_text("t", &out))
}

#[test]
fn the_table_of_modes_rows_held_and_verdicts() {
    use RunState::{Failed, Inconclusive as Inc, Passed};
    // (kind, rows held of 3, verdict, stored state, first word of the text, whether the rows line is printed). A named
    // range that is short is stored and read back as inconclusive.
    let cases: [(Kind, usize, &str, RunState, &str, bool); 29] = [
        (Kind::Search, 3, "pass", Passed, "PASSED", false),
        (Kind::Search, 2, "pass", Passed, "PASSED", true),
        (Kind::Search, 0, "pass", Passed, "PASSED", true),
        (Kind::Search, 3, "undecided", Inc, "INCONCLUSIVE", false),
        (Kind::Search, 2, "undecided", Inc, "INCONCLUSIVE", true),
        (Kind::Search, 0, "undecided", Inc, "INCONCLUSIVE", true),
        (Kind::Search, 3, "violation", Failed, "FAILED", false),
        (Kind::Search, 2, "violation", Failed, "FAILED", true),
        (Kind::Search, 0, "violation", Failed, "FAILED", true),
        (Kind::Search, 2, "unreported", Failed, "FAILED", true),
        (Kind::Sweep, 2, "unreported", Failed, "FAILED", true),
        (Kind::Sweep, 3, "pass", Passed, "PASSED", false),
        (Kind::Sweep, 2, "pass", Passed, "PASSED", true),
        (Kind::Sweep, 0, "pass", Passed, "PASSED", true),
        (Kind::Sweep, 3, "undecided", Inc, "INCONCLUSIVE", false),
        (Kind::Sweep, 2, "undecided", Inc, "INCONCLUSIVE", true),
        (Kind::Sweep, 0, "undecided", Inc, "INCONCLUSIVE", true),
        (Kind::Sweep, 3, "violation", Failed, "FAILED", false),
        (Kind::Sweep, 2, "violation", Failed, "FAILED", true),
        (Kind::Sweep, 0, "violation", Failed, "FAILED", true),
        (Kind::NamedSweep, 3, "pass", Passed, "PASSED", false),
        (Kind::NamedSweep, 2, "pass", Inc, "INCONCLUSIVE", true),
        (Kind::NamedSweep, 0, "pass", Inc, "INCONCLUSIVE", true),
        (Kind::NamedSweep, 3, "undecided", Inc, "INCONCLUSIVE", false),
        (Kind::NamedSweep, 2, "undecided", Inc, "INCONCLUSIVE", true),
        (Kind::NamedSweep, 0, "undecided", Inc, "INCONCLUSIVE", true),
        (Kind::NamedSweep, 3, "violation", Failed, "FAILED", false),
        (Kind::NamedSweep, 2, "violation", Failed, "FAILED", true),
        (Kind::NamedSweep, 0, "violation", Failed, "FAILED", true),
    ];
    let mut report = String::new();
    let mut wrong = Vec::new();
    for (kind, held, verdict, want_state, want_word, want_rows) in cases {
        let (state, text) = cell(kind, held, verdict);
        let first = text.lines().next().unwrap_or("").to_string();
        let rows_line = text
            .lines()
            .find(|l| l.contains("trial rows"))
            .unwrap_or("-")
            .trim()
            .to_string();
        report.push_str(&format!(
            "{kind:?} held={held} {verdict}: {state:?} | {first} | {rows_line}\n"
        ));
        let ok = state == want_state
            && first.starts_with(want_word)
            && text.contains("trial rows") == want_rows
            && text.contains("not fully backed by stored trials") == want_rows
            && !text.contains("stopped before its trial budget")
            && !(want_rows && text.contains("without reaching a limit"));
        if !ok {
            wrong.push(format!("{kind:?} held={held} {verdict}"));
        }
    }
    println!("{report}");
    assert!(wrong.is_empty(), "{wrong:?}\n{report}");
}
