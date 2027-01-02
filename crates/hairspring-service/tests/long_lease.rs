//! How long a worker may be out of touch: on another machine longer, the longer its run has gone on. A server's own worker
//! keeps the ordinary lease, because it ends with its server.
mod common;

use common::*;
use hairspring_engine::backend::Progress;
use hairspring_props::AssertKind;
use hairspring_service::{LeasedJob, Service, StartRun};
use hairspring_store::{now_ms, Store};
use std::sync::Arc;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
/// How far a lease may be from the length it should have: the time the test itself takes.
const SLACK_MS: i64 = 20_000;

/// A worker and the secret it has when it is on another machine.
struct Worker {
    id: String,
    secret: Option<String>,
}

fn remote(svc: &Service) -> Worker {
    let (worker, secret) = svc.register_remote_worker("remote", "{}").unwrap();
    Worker {
        id: worker.id,
        secret: Some(secret),
    }
}

fn own(svc: &Service) -> Worker {
    let worker = svc.register_local_worker("embedded-0", "{}").unwrap();
    Worker {
        id: worker.id,
        secret: None,
    }
}

/// A run that `worker` began `ago` milliseconds ago.
fn begun(
    ago: i64,
    worker: impl Fn(&Service) -> Worker,
) -> (Service, Arc<dyn Store>, Worker, LeasedJob) {
    let (svc, store, engine) = setup();
    let worker = worker(&svc);
    let asked = StartRun {
        target: "lock-lease".into(),
        seed: Some(1),
        budget: None,
    };
    let run = svc.start_run(&engine, &asked).unwrap();
    store.mark_running(&run.id, now_ms() - ago).unwrap();
    let job = svc.lease(&worker.id).unwrap().unwrap();
    (svc, store, worker, job)
}

fn lease_until(store: &Arc<dyn Store>, job: &LeasedJob) -> i64 {
    let job = store.get_job(&job.job_id).unwrap().unwrap();
    job.lease_until.unwrap()
}

#[track_caller]
fn assert_held_for(store: &Arc<dyn Store>, job: &LeasedJob, secs: i64) {
    let left = lease_until(store, job) - now_ms();
    let off = left - secs * 1000;
    assert!(
        (-SLACK_MS..=1000).contains(&off),
        "held for {left} ms, not {secs} s"
    );
}

#[test]
fn a_worker_on_another_machine_holds_its_run_for_a_tenth_of_the_time_it_has_gone_on() {
    for (ago, secs) in [
        (0, 120),
        (10 * MINUTE, 120),
        (HOUR, 360),
        (5 * HOUR, 1800),
        (23 * HOUR, 1800),
    ] {
        let (svc, store, worker, job) = begun(ago, remote);
        assert!(svc.heartbeat(&job.job_id, &worker.id).unwrap());
        assert_held_for(&store, &job, secs);
    }
}

#[test]
fn every_sign_of_life_of_that_worker_renews_for_as_long() {
    let report = Progress {
        steps: 1,
        trials: 1,
        message: String::new(),
        input_id: None,
    };
    let (svc, store, worker, job) = begun(5 * HOUR, remote);
    svc.report_job_progress(&job.job_id, &worker.id, &report)
        .unwrap();
    assert_held_for(&store, &job, 1800);

    let (svc, store, worker, job) = begun(5 * HOUR, remote);
    let row = Recorder::new().pass(1, &props("a.id", AssertKind::Always, 4, 0));
    svc.ingest_trials_with_secret(&job.job_id, &worker.id, worker.secret.as_deref(), &[row])
        .unwrap();
    assert_held_for(&store, &job, 1800);
}

#[test]
fn a_worker_of_the_server_itself_keeps_two_minutes_after_five_hours() {
    let (svc, store, worker, job) = begun(5 * HOUR, own);
    assert!(worker.secret.is_none());
    assert!(svc.heartbeat(&job.job_id, &worker.id).unwrap());
    assert_held_for(&store, &job, 120);
    let row = Recorder::new().pass(1, &props("a.id", AssertKind::Always, 4, 0));
    svc.ingest_trials(&job.job_id, &worker.id, &[row]).unwrap();
    assert_held_for(&store, &job, 120);
}

#[test]
fn a_foreground_command_keeps_two_minutes_too() {
    let command = |_: &Service| Worker {
        id: local(),
        secret: None,
    };
    let (svc, store, worker, job) = begun(5 * HOUR, command);
    assert!(svc.heartbeat(&job.job_id, &worker.id).unwrap());
    assert_held_for(&store, &job, 120);
}

#[test]
fn the_run_is_given_away_when_that_time_is_over_and_not_before() {
    let (svc, store, worker, job) = begun(5 * HOUR, remote);
    svc.heartbeat(&job.job_id, &worker.id).unwrap();
    let until = lease_until(&store, &job);
    let taken_at = |now| store.lease_job("second", 120, now).unwrap();
    assert!(taken_at(until - 1000).is_none());
    assert_eq!(taken_at(until + 1000).unwrap().run_id, job.run_id);
    assert!(!svc.heartbeat(&job.job_id, &worker.id).unwrap());
}

#[test]
fn only_the_time_of_the_attempt_that_goes_on_counts() {
    let (svc, store, worker, first) = begun(5 * HOUR, remote);
    svc.heartbeat(&first.job_id, &worker.id).unwrap();
    svc.fail(&first.job_id, &worker.id, "interrupted by worker shutdown")
        .unwrap();
    let job = svc.lease(&worker.id).unwrap().unwrap();
    assert_eq!(job.run_id, first.run_id);
    svc.heartbeat(&job.job_id, &worker.id).unwrap();
    assert_held_for(&store, &job, 120);

    // The same for a server that has only what is stored, here an attempt of an hour.
    store
        .add_event(&job.run_id, "started", "{}", now_ms() - HOUR)
        .unwrap();
    let restarted = Service::new(store.clone());
    restarted.heartbeat(&job.job_id, &worker.id).unwrap();
    assert_held_for(&store, &job, 360);
}
