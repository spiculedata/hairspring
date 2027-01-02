//! A worker on another machine whose server is away when its run of hours ends.
mod cut;
mod endless;

use cut::{connection, Switches};
use endless::*;
use hairspring_server::RunningServer;
use hairspring_store::{now_ms, RunState, Store};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

const MINUTE: i64 = 60_000;

/// A server without workers of its own, and one on another machine that began its run six hours ago.
struct Rig {
    store: Arc<dyn Store>,
    backend: Endless,
    switches: Switches,
    run: String,
    stop: Arc<AtomicBool>,
    worker: JoinHandle<()>,
    _srv: RunningServer,
}

fn rig() -> Rig {
    let (store, backend, switches) = (memory(), Endless::default(), Switches::default());
    let mut cfg = config(0);
    cfg.max_run_secs = 86_400;
    let srv = serve(cfg, &store, &Endless::default());
    let run = start_run(&srv, 80_000);
    store.mark_running(&run, now_ms() - 360 * MINUTE).unwrap();
    let through = connection(srv.addr(), &switches);
    let (stop, worker) = remote_worker_at(through, &backend, Duration::from_millis(50));
    until("the lease is a long one", || {
        let held = store.leased_jobs(now_ms() + 25 * MINUTE, 10).unwrap();
        held.iter().any(|l| l.run_id == run)
    });
    Rig {
        store,
        backend,
        switches,
        run,
        stop,
        worker,
        _srv: srv,
    }
}

impl Rig {
    fn lease_until(&self) -> i64 {
        let held = self.store.leased_jobs(0, 10).unwrap();
        held.iter()
            .find(|l| l.run_id == self.run)
            .map_or(0, |l| l.lease_until)
    }
    /// What an idle worker gets that asks `minutes` from now.
    fn is_given_to_another_in(&self, minutes: i64) -> bool {
        let now = now_ms() + minutes * MINUTE;
        self.store.lease_job("second", 120, now).unwrap().is_some()
    }
    fn end(self) {
        self.stop.store(true, Ordering::SeqCst);
        self.worker.join().unwrap();
    }
}

#[test]
fn a_server_that_is_away_for_five_minutes_as_the_run_ends_still_gets_its_result() {
    let r = rig();
    r.switches.away.store(true, Ordering::SeqCst);
    assert!(!r.is_given_to_another_in(5));
    r.backend.enough.store(true, Ordering::SeqCst);
    until("the run ended on the worker", || {
        r.backend.ended.load(Ordering::SeqCst)
    });
    assert!(!r.is_given_to_another_in(5));
    assert_eq!(state(&r.store, &r.run), RunState::Running);
    r.switches.away.store(false, Ordering::SeqCst);
    until("the result was taken", || {
        state(&r.store, &r.run).is_terminal()
    });
    assert_eq!(state(&r.store, &r.run), RunState::Passed);
    let events = r.store.list_events(&r.run, 0, 1000).unwrap();
    assert_eq!(events.iter().filter(|e| e.kind == "started").count(), 1);
    r.end();
}

#[test]
fn a_worker_renews_its_lease_until_its_result_is_taken() {
    let r = rig();
    r.switches.refuses_results.store(true, Ordering::SeqCst);
    r.backend.enough.store(true, Ordering::SeqCst);
    until("the result was offered", || {
        r.switches.results_refused.load(Ordering::SeqCst) > 0
    });
    let offered = r.lease_until();
    // More than one renewal that was on its way already.
    until("the lease was renewed since", || {
        r.lease_until() >= offered + 500
    });
    r.switches.refuses_results.store(false, Ordering::SeqCst);
    until("the result was taken", || {
        state(&r.store, &r.run) == RunState::Passed
    });
    r.end();
}
