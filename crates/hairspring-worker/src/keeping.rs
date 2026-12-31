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

#[cfg(test)]
mod tests {
    use super::*;
    use hairspring_engine::judged::JudgedSink;
    use hairspring_engine::trial_log::ReportedVerdict;
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// The server fails once and then takes what it is sent. No further trial comes.
    #[test]
    fn records_are_sent_again_without_another_trial() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let cfg =
            crate::WorkerConfig::new(format!("http://{}", listener.local_addr().unwrap()), "w");
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut got = Vec::new();
                let mut part = [0u8; 4096];
                loop {
                    let n = stream.read(&mut part).unwrap_or(0);
                    got.extend_from_slice(&part[..n]);
                    if n == 0 || String::from_utf8_lossy(&got).trim_end().ends_with('}') {
                        break;
                    }
                }
                let line = match count.fetch_add(1, Ordering::SeqCst) {
                    0 => "503 Service Unavailable",
                    _ => "200 OK",
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {line}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
                );
            }
        });
        let Ok(api) = Api::new(&cfg) else {
            panic!("a client")
        };
        let buffer = Arc::new(JudgedBuffer::default());
        JudgedSink::new(&buffer).trial(&TrialReport::without_events(
            0,
            1,
            ReportedVerdict::Violation,
            "",
            1,
        ));
        let taken = std::thread::scope(|s| {
            let sender = s.spawn(|| send_judged(&api, "/x", ("w", "s"), &buffer));
            let until = Instant::now() + Duration::from_secs(20);
            while asked.load(Ordering::SeqCst) < 2 && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
            let before_the_end = asked.load(Ordering::SeqCst);
            buffer.close();
            (before_the_end, sender.join().unwrap())
        });
        assert_eq!(taken, (2, 1));
    }
}
