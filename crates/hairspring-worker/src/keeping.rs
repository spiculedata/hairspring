//! Sending a run's per-trial records to the server while the run goes on, so that a server shows and keeps them even if the
//! run is cancelled or this worker dies. The run itself never waits for the server.
//!
//! What is sent here is a prefix of the records in the run's outcome; [`crate::deliver_trials`] sends the rest. The bundle of a
//! finding travels with the run's result, as before: until then the server has its trial, with the seed and the reason.
use crate::trials::request_batches;
use crate::{Api, CallError};
use hairspring_engine::judged::{Judged, JudgedBuffer};
use hairspring_engine::trial_log::TrialReport;
use serde_json::json;
use std::time::{Duration, Instant};

/// Passing trials are sent this long after the last ones, together. A failing trial is sent at once.
const GAP: Duration = Duration::from_secs(1);

/// Sends what `buffer` gives until the run has ended, and says how many records the server took. When the server cannot be
/// reached they are sent again after [`GAP`]; when it refuses, nothing more is sent here.
pub(crate) fn send_judged(
    api: &Api,
    path: &str,
    (worker_id, secret): (&str, &str),
    buffer: &JudgedBuffer,
) -> usize {
    let mut taken = 0;
    let mut waiting: Vec<TrialReport> = Vec::new();
    let mut last = Instant::now();
    while let Some(items) = buffer.next(last, GAP, (!waiting.is_empty()).then_some(GAP)) {
        waiting.extend(items.into_iter().filter_map(|i| match i {
            Judged::Trial(t) => Some(*t),
            Judged::Finding(_) => None,
        }));
        while !waiting.is_empty() {
            let size = request_batches(&waiting)[0].len();
            let body = json!({ "worker_id": worker_id, "worker_secret": secret, "trials": &waiting[..size] });
            match api.post(path, &body) {
                Ok(_) => {
                    waiting.drain(..size);
                    taken += size;
                }
                Err(e) if e.transient() => break,
                Err(e) => {
                    say_refused(&e);
                    buffer.give_up();
                    return taken;
                }
            }
        }
        last = Instant::now();
    }
    taken
}

fn say_refused(e: &CallError) {
    eprintln!("hairspring-worker: trial records are not sent while the run goes on: {e}");
}
