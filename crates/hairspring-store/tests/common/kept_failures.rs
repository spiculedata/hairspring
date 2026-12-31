//! Failures stored while their run goes on.
use super::{failure_for, new_run, result};
use hairspring_store::*;
use std::sync::Arc;

pub fn run_all_kept_failures(make: &dyn Fn() -> Arc<dyn Store>) {
    a_failure_is_readable_at_once_and_not_stored_twice(&*make());
    only_the_lease_holder_of_an_open_run_may_store_one(&*make());
    a_later_attempt_adds_to_what_an_earlier_one_found(&*make());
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
