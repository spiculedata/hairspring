//! A remote worker that was out of touch for longer than its lease, so that its run was given to another.
mod endless;

use endless::*;
use hairspring_store::{now_ms, RunState};
use std::sync::atomic::Ordering;

#[test]
fn a_remote_worker_whose_run_was_given_to_another_stops_it() {
    let (store, backend) = (memory(), Endless::default());
    let srv = serve(config(0), &store, &Endless::default());
    let (stop, worker) = remote_worker(&srv, &backend);
    let run = start_run(&srv, 300);
    until("the run started", || {
        backend.given_secs.load(Ordering::SeqCst) > 0
    });
    let later = now_ms() + 3_600_000;
    let taken = store.lease_run_job(&run, "second", 7200, later).unwrap();
    let job = taken.expect("the lease had run out");
    until("the first worker stopped", || {
        backend.ended.load(Ordering::SeqCst)
    });
    stop.store(true, Ordering::SeqCst);
    worker.join().unwrap();
    assert_eq!(state(&store, &run), RunState::Running);
    let job = store.get_job(&job.id).unwrap().unwrap();
    assert_eq!(job.lease_owner.as_deref(), Some("second"));
}
