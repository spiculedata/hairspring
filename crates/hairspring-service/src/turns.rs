//! Turns on this machine, between the runs of the dhyve backend and the experiments of one [`Service`](crate::Service) and its clones.
//!
//! Both need the machine for themselves. The backend's own lock keeps them apart as well, but who waits too long for that lock ends as
//! an error, and a sweep would stop before its time. Another process on the machine is not known here.
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// How often a run that waits asks whether it is still wanted.
const ASK_AGAIN: Duration = Duration::from_millis(250);

#[derive(Default)]
struct Now {
    /// The runs that go or wait for an experiment to end.
    runs: usize,
    experiment: bool,
}

#[derive(Default)]
pub(crate) struct Turns {
    now: Mutex<Now>,
    changed: Condvar,
}

impl Turns {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Waits until no experiment runs. `None` when `wanted` says no first.
    pub(crate) fn run(self: &Arc<Turns>, wanted: &dyn Fn() -> bool) -> Option<RunTurn> {
        let mut now = self.now();
        now.runs += 1;
        // Dropped after `now` when this returns early, so its own look at the lock does not wait for itself.
        let turn = RunTurn(self.clone());
        while now.experiment {
            let waited = self.changed.wait_timeout(now, ASK_AGAIN);
            drop(waited.unwrap_or_else(|e| e.into_inner()));
            // Asked without the lock: it reads the store.
            if !wanted() {
                return None;
            }
            now = self.now();
        }
        drop(now);
        Some(turn)
    }

    /// Waits for nothing: `None` when a run goes or waits, or another experiment runs.
    pub(crate) fn experiment(self: &Arc<Turns>) -> Option<ExperimentTurn> {
        let mut now = self.now();
        if now.experiment || now.runs > 0 {
            return None;
        }
        now.experiment = true;
        Some(ExperimentTurn(self.clone()))
    }
}

pub(crate) struct RunTurn(Arc<Turns>);

impl Drop for RunTurn {
    fn drop(&mut self) {
        self.0.now().runs -= 1;
    }
}

pub(crate) struct ExperimentTurn(Arc<Turns>);

impl Drop for ExperimentTurn {
    fn drop(&mut self) {
        self.0.now().experiment = false;
        self.0.changed.notify_all();
    }
}
