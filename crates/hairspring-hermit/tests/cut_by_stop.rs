//! A stop that reaches the trial in progress as well as the program that runs it (a service manager may signal every process
//! of a service) ends the run as cancelled; the killed trial is no finding. A program that ends by such a signal
//! while nobody asks to stop is judged as ever.
#![cfg(unix)]
mod common;
use common::{engine, scratch, Opts, PASSTHROUGH};
use hairspring_engine::engine::RunRequest;
use hairspring_engine::judged::{JudgedBuffer, JudgedSink};
use hairspring_engine::mode::RunMode;
use hairspring_engine::report::{RunOutcome, RunStatus};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MODES: [RunMode; 2] = [RunMode::Search, RunMode::Sweep];

/// Runs two trials that each end by `signal`; the caller asks to stop `stop_after` the run began. Also how many trials and
/// findings were handed over on the way.
fn run(mode: RunMode, signal: &str, stop_after: Option<Duration>) -> (RunOutcome, usize) {
    let guest = format!("kill -{signal} $$; sleep 5");
    let opts = Opts {
        trials: 2,
        ..Opts::default()
    };
    let e = engine(&scratch("cut"), PASSTHROUGH, &guest, opts, &[]);
    let judged = Arc::new(JudgedBuffer::default());
    let req = RunRequest::new("svc", 1)
        .with_mode(mode)
        .with_judged_sink(JudgedSink::new(&judged));
    let began = Instant::now();
    let out = e
        .run(&req, &mut |_| {
            stop_after.is_none_or(|t| began.elapsed() < t)
        })
        .unwrap();
    judged.close();
    let handed_over = std::iter::from_fn(|| judged.next(Instant::now(), Duration::ZERO, None))
        .flatten()
        .count();
    (out, handed_over)
}

#[test]
fn a_trial_killed_by_the_stop_is_not_judged() {
    for mode in MODES {
        // Not HUP or INT: a shell that inherits them as ignored, as under nohup or in a background job, lives on.
        let (out, handed_over) = run(mode, "TERM", Some(Duration::ZERO));
        assert_eq!(out.error.as_deref(), Some("cancelled"), "{out:?}");
        assert!(out.failure.is_none() && out.trial_log.is_empty(), "{out:?}");
        assert_eq!(handed_over, 0);
    }
}

#[test]
fn a_program_that_ends_by_such_a_signal_on_its_own_is_still_a_finding() {
    for mode in MODES {
        let (out, _) = run(mode, "TERM", None);
        assert_eq!(out.status, RunStatus::Failed, "{out:?}");
        assert!(out.failure.is_some());
    }
}
