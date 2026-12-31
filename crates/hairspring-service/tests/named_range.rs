//! The state stored for a sweep whose caller named how many seeds to run: ending before the last seed with no failure is
//! `inconclusive` in the store itself, so every reader (lists, filters, the API, the UI, `show`) sees the same verdict.
mod common;
use common::*;
use hairspring_engine::config::Budget;
use hairspring_engine::mode::RunMode;
use hairspring_engine::report::{FailureReport, RunOutcome, RunStatus};
use hairspring_engine::sweep::{assemble, SweepEnd};
use hairspring_engine::trial_log::ReportedVerdict::{self, Cut, Infra, Pass, Violation};
use hairspring_engine::trial_log::TrialReport;
use hairspring_service::StartRun;
use hairspring_store::{NewRun, RunState};

const WORKER: &str = "local-1";
const ASKED: u64 = 4;

fn request() -> StartRun {
    StartRun {
        target: "lock-lease".into(),
        seed: Some(1),
        budget: Some(Budget {
            max_steps: 1000,
            max_trials: ASKED,
            wall_secs: 30,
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

/// What a worker of this version reports for `verdicts`, its trial records inside.
fn report(verdicts: &[ReportedVerdict]) -> RunOutcome {
    assemble(SweepEnd {
        steps_executed: verdicts.len() as u64,
        rows: rows(verdicts),
        failure: verdicts.contains(&Violation).then(failure),
        elapsed_ms: 5,
    })
}

/// The state stored for a run that a worker finished with `outcome`, and the status it reads back with.
fn finished(mode: RunMode, named: bool, outcome: &RunOutcome) -> (RunState, RunStatus) {
    let (svc, store, engine) = setup();
    let run = svc.start_run_in(&engine, &request(), mode, named).unwrap();
    let job = svc.lease(WORKER).unwrap().expect("a job");
    svc.complete(&job.job_id, WORKER, outcome).unwrap();
    (
        store.get_run(&run.id).unwrap().unwrap().state,
        svc.outcome(&run.id).unwrap().unwrap().status,
    )
}

const INCONCLUSIVE: (RunState, RunStatus) = (RunState::Inconclusive, RunStatus::Inconclusive);
const PASSED: (RunState, RunStatus) = (RunState::Passed, RunStatus::Passed);

#[test]
fn a_named_sweep_that_stops_before_its_last_seed_is_stored_as_inconclusive() {
    let short = report(&[Pass, Pass]);
    assert_eq!(finished(RunMode::Sweep, true, &short), INCONCLUSIVE);
    assert_eq!(finished(RunMode::Sweep, false, &short), PASSED);
}

#[test]
fn a_seed_the_run_cut_short_did_not_run_though_its_row_is_there() {
    let cut = report(&[Pass, Pass, Pass, Cut]);
    assert_eq!(finished(RunMode::Sweep, true, &cut), INCONCLUSIVE);
    assert_eq!(finished(RunMode::Sweep, false, &cut), PASSED);
}

#[test]
fn a_named_sweep_that_ran_every_seed_is_still_passed() {
    let whole = report(&[Pass, Pass, Pass, Pass]);
    assert_eq!(finished(RunMode::Sweep, true, &whole), PASSED);
}

#[test]
fn a_named_sweep_with_a_failure_stays_failed_however_early_it_ended() {
    let failed = report(&[Pass, Violation]);
    assert_eq!(
        finished(RunMode::Sweep, true, &failed),
        (RunState::Failed, RunStatus::Failed)
    );
}

#[test]
fn a_named_sweep_in_which_every_seed_was_cut_is_inconclusive_and_an_unnamed_one_an_error() {
    let none_ran = report(&[Cut, Cut]);
    assert_eq!(finished(RunMode::Sweep, true, &none_ran), INCONCLUSIVE);
    assert_eq!(
        finished(RunMode::Sweep, false, &none_ran),
        (RunState::Error, RunStatus::Error)
    );
}

#[test]
fn a_named_sweep_that_ended_in_an_error_of_its_own_stays_an_error() {
    let broken = RunOutcome::error("the host failed").with_trial_log(rows(&[Pass, Cut]));
    assert_eq!(
        finished(RunMode::Sweep, true, &broken),
        (RunState::Error, RunStatus::Error)
    );
}

#[test]
fn a_worker_that_sends_no_rows_is_read_by_its_own_count_of_trials() {
    assert_eq!(
        finished(RunMode::Sweep, true, &RunOutcome::passed(2, 2, 5)),
        INCONCLUSIVE
    );
    assert_eq!(
        finished(RunMode::Sweep, true, &RunOutcome::passed(4, ASKED, 5)),
        PASSED
    );
}

#[test]
fn a_search_is_not_held_to_the_trial_count_its_caller_named() {
    assert_eq!(
        finished(RunMode::Search, true, &RunOutcome::passed(2, 2, 5)),
        PASSED
    );
    // Rows lost on the way do not bring a search under the rule for sweeps either.
    let lost = RunOutcome {
        trials_reported: Some(2),
        ..RunOutcome::passed(2, 2, 5)
    };
    assert_eq!(finished(RunMode::Search, true, &lost), PASSED);
}

#[test]
fn a_cancelled_named_sweep_stays_cancelled_when_its_worker_reports_afterwards() {
    let (svc, store, engine) = setup();
    let run = svc
        .start_run_in(&engine, &request(), RunMode::Sweep, true)
        .unwrap();
    let job = svc.lease(WORKER).unwrap().expect("a job");
    assert!(svc.cancel_run(&run.id).unwrap());
    // Whether the late report is accepted or refused is not the point here: the state must not move.
    let _ = svc.complete(&job.job_id, WORKER, &RunOutcome::passed(2, 2, 5));
    assert_eq!(
        store.get_run(&run.id).unwrap().unwrap().state,
        RunState::Cancelled
    );
}

#[test]
fn a_job_stored_by_an_older_server_does_not_say_the_trials_were_named_and_passes_as_before() {
    let (svc, store, _engine) = setup();
    let payload = r#"{"target":"lock-lease","seed":1,"budget":{"max_steps":1000,"max_trials":4,"wall_secs":30},"mode":"sweep"}"#;
    let run = store
        .create_run(
            &NewRun {
                target: "lock-lease".into(),
                backend: "sim".into(),
                seed: 1,
                config_json: payload.into(),
            },
            1,
        )
        .unwrap();
    store.enqueue_job(&run.id, "run", payload, 1).unwrap();
    let job = svc.lease(WORKER).unwrap().expect("a job");
    svc.complete(&job.job_id, WORKER, &report(&[Pass, Pass]))
        .unwrap();
    assert_eq!(
        store.get_run(&run.id).unwrap().unwrap().state,
        RunState::Passed
    );
}

#[test]
fn a_named_sweep_already_stored_as_passed_keeps_that_state_and_still_reads_as_inconclusive() {
    let (svc, store, engine) = setup();
    let run = svc
        .start_run_in(&engine, &request(), RunMode::Sweep, true)
        .unwrap();
    // As a server from before this rule finished it.
    store
        .finish_run(&run.id, RunState::Passed, 2, 2, None, 9)
        .unwrap();
    let status = svc.outcome(&run.id).unwrap().unwrap().status;
    assert_eq!(status, RunStatus::Inconclusive);
    assert_eq!(
        store.get_run(&run.id).unwrap().unwrap().state,
        RunState::Passed
    );
}

/// A named sweep in which one seed was cut and the host failed on two, of which only the first `held` rows arrive.
fn host_failed_on_two(held: usize) -> (RunState, RunStatus) {
    let (svc, store, engine) = setup();
    let run = svc
        .start_run_in(&engine, &request(), RunMode::Sweep, true)
        .unwrap();
    let job = svc.lease(WORKER).unwrap().expect("a job");
    let judged = report(&[Cut, Infra, Infra]);
    svc.ingest_trials(&job.job_id, WORKER, &judged.trial_log[..held])
        .unwrap();
    let claim = RunOutcome {
        trial_log: Vec::new(),
        trials_reported: Some(3),
        ..judged
    };
    svc.complete(&job.job_id, WORKER, &claim).unwrap();
    (
        store.get_run(&run.id).unwrap().unwrap().state,
        svc.outcome(&run.id).unwrap().unwrap().status,
    )
}

#[test]
fn a_named_sweep_the_host_failed_on_stays_an_error_when_only_the_row_of_a_cut_seed_arrives() {
    const ERROR: (RunState, RunStatus) = (RunState::Error, RunStatus::Error);
    assert_eq!(host_failed_on_two(3), ERROR, "every row held");
    assert_eq!(host_failed_on_two(1), ERROR, "two rows lost on the way");
}
