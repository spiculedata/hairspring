//! Failures stored while their run goes on.
use super::tree_support::batch;
use super::{failure_for, new_run, result};
use hairspring_store::*;
use std::sync::Arc;

pub fn run_all_kept_failures(make: &dyn Fn() -> Arc<dyn Store>) {
    a_failure_is_readable_at_once_and_not_stored_twice(&*make());
    only_the_lease_holder_of_an_open_run_may_store_one(&*make());
    a_later_attempt_adds_to_what_an_earlier_one_found(&*make());
    a_failing_trial_is_noted_when_its_row_is_replaced(&*make());
    a_failing_trial_is_noted_when_a_later_attempt_ends_without_rows(&*make());
}

fn named(run: &str, message: &str) -> NewFailure {
    NewFailure {
        message: message.into(),
        ..failure_for(run)
    }
}

fn messages(s: &dyn Store, run: &str) -> Vec<String> {
    let all = s.list_failures(run).unwrap();
    all.into_iter().map(|f| f.message).collect()
}

fn leased(s: &dyn Store) -> (String, String) {
    let r = new_run(s, "t", 1);
    s.enqueue_job(&r.id, "run", "{}", 3).unwrap();
    let job = s.lease_job("w1", 60, 10).unwrap().unwrap();
    s.mark_running(&r.id, 10).unwrap();
    (r.id, job.id)
}

fn a_failure_is_readable_at_once_and_not_stored_twice(s: &dyn Store) {
    let (run, job) = leased(s);
    let first = named(&run, "first");
    let keep = || s.keep_failure(&job, "w1", &first, 20).unwrap();
    assert_eq!(keep(), KeepOutcome::Kept);
    assert_eq!(messages(s, &run), ["first"]);
    let id = s.list_failures(&run).unwrap()[0].id.clone();
    assert_eq!(keep(), KeepOutcome::AlreadyKept);
    let done = JobResult {
        more_failures: vec![named(&run, "second")],
        ..result(RunState::Failed, Some(first.clone()))
    };
    s.finish_job(&job, "w1", &done, 30).unwrap();
    assert_eq!(messages(s, &run), ["first", "second"]);
    assert_eq!(s.list_failures(&run).unwrap()[0].id, id, "its id stays");
}

fn only_the_lease_holder_of_an_open_run_may_store_one(s: &dyn Store) {
    let (run, job) = leased(s);
    let f = named("run_of_someone_else", "x");
    let keep = |job: &str, worker: &str| s.keep_failure(job, worker, &f, 20).unwrap();
    assert_eq!(keep(&job, "w2"), KeepOutcome::NotLeased);
    assert_eq!(keep("job_none", "w1"), KeepOutcome::NotLeased);
    assert_eq!(keep(&job, "w1"), KeepOutcome::Kept);
    assert_eq!(messages(s, &run), ["x"], "stored under the job's own run");
    assert!(s.cancel_run(&run, 25).unwrap());
    let late = s
        .keep_failure(&job, "w1", &named(&run, "late"), 26)
        .unwrap();
    assert_eq!(late, KeepOutcome::RunNotOpen);
    assert_eq!(messages(s, &run), ["x"], "a cancel keeps what was found");
}

fn a_later_attempt_adds_to_what_an_earlier_one_found(s: &dyn Store) {
    let (run, job) = leased(s);
    let keep = |worker: &str, m: &str| s.keep_failure(&job, worker, &named(&run, m), 20).unwrap();
    assert_eq!(keep("w1", "first"), KeepOutcome::Kept);
    assert!(s.fail_job(&job, "w1", "crash", 30).unwrap());
    let again = s.lease_job("w2", 60, i64::MAX / 4).unwrap().unwrap();
    assert_eq!(again.id, job);
    assert_eq!(keep("w1", "too late"), KeepOutcome::NotLeased);
    assert_eq!(keep("w2", "first"), KeepOutcome::AlreadyKept);
    assert_eq!(keep("w2", "second"), KeepOutcome::Kept);
    assert_eq!(messages(s, &run), ["first", "second"]);
}

fn dropped(s: &dyn Store, run: &str) -> Vec<serde_json::Value> {
    let events = s.list_events(run, 0, 100).unwrap();
    let dropped = events.iter().filter(|e| e.kind == FAILING_TRIAL_DROPPED);
    dropped
        .map(|e| serde_json::from_str(&e.payload_json).unwrap())
        .collect()
}

/// The first attempt stores `verdicts` and is lost; the job is leased again, by `w2`.
fn leased_again_after(s: &dyn Store, verdicts: &[TrialVerdict]) -> (String, String) {
    let (run, job) = leased(s);
    s.ingest_trials(&job, "w1", true, &batch(verdicts, 0), 20)
        .unwrap();
    assert!(s.fail_job(&job, "w1", "crash", 30).unwrap());
    s.lease_job("w2", 60, i64::MAX / 4).unwrap().unwrap();
    (run, job)
}

fn a_failing_trial_is_noted_when_its_row_is_replaced(s: &dyn Store) {
    use TrialVerdict::{Pass, Violation};
    let (run, job) = leased_again_after(s, &[Pass, Violation, Violation]);
    let seed = s.get_trial(&run, 1).unwrap().unwrap().seed;
    for first in [0, 1] {
        s.ingest_trials(&job, "w2", true, &batch(&[Pass], first), 40)
            .unwrap();
    }
    let noted = dropped(s, &run);
    assert_eq!(noted.len(), 1, "once, for the first failing trial");
    assert_eq!(noted[0]["trial"], 1);
    assert_eq!(noted[0]["seed"], seed);
    let (run, job) = leased_again_after(s, &[Pass, Pass]);
    s.ingest_trials(&job, "w2", true, &batch(&[Pass], 0), 40)
        .unwrap();
    assert!(dropped(s, &run).is_empty());
}

fn a_failing_trial_is_noted_when_a_later_attempt_ends_without_rows(s: &dyn Store) {
    let (run, job) = leased_again_after(s, &[TrialVerdict::Violation]);
    s.finish_job(&job, "w2", &result(RunState::Passed, None), 50)
        .unwrap();
    assert_eq!(s.count_trials(&run).unwrap(), 0);
    assert_eq!(dropped(s, &run).len(), 1);
}
