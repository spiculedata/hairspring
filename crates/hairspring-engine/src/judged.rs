//! Handing over what a run has judged while the run goes on, so that it is kept even if the run is stopped or crashes.
//!
//! A backend tells a [`JudgedSink`] about each trial once its row is final, in the order of the rows in its outcome, and
//! about each finding that will be in its outcome. The outcome still holds everything: the sink is a head start, never the
//! only copy, so a backend that calls no sink stays correct.
use crate::report::FailureReport;
use crate::trial_log::{ReportedVerdict, TrialReport};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// One thing a run has judged.
#[derive(Debug, Clone)]
pub enum Judged {
    Trial(Box<TrialReport>),
    Finding(Box<FailureReport>),
}

impl Judged {
    /// Whether it should be kept at once instead of with the next batch.
    fn urgent(&self) -> bool {
        match self {
            Judged::Trial(t) => t.verdict == ReportedVerdict::Violation,
            Judged::Finding(_) => true,
        }
    }
}

/// Where a backend hands over what it has judged. Calling it never blocks on a store or a network and never fails.
#[derive(Clone)]
pub struct JudgedSink(Arc<JudgedBuffer>);

impl std::fmt::Debug for JudgedSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("JudgedSink")
    }
}

impl JudgedSink {
    pub fn new(buffer: &Arc<JudgedBuffer>) -> JudgedSink {
        JudgedSink(Arc::clone(buffer))
    }
    /// Hands over a trial. Its row must not change afterwards.
    pub fn trial(&self, row: &TrialReport) {
        self.0.push(|| Judged::Trial(Box::new(row.clone())));
    }
    /// Hands over a finding, after the trial it belongs to.
    pub fn finding(&self, finding: &FailureReport) {
        self.0.push(|| Judged::Finding(Box::new(finding.clone())));
    }
}

#[derive(Default)]
struct Queue {
    items: Vec<Judged>,
    urgent: bool,
    closed: bool,
    /// Nobody will take anything any more, so nothing is held.
    given_up: bool,
}

/// What was handed over and not yet kept. One thread fills it through a [`JudgedSink`], another empties it.
#[derive(Default)]
pub struct JudgedBuffer {
    queue: Mutex<Queue>,
    changed: Condvar,
}

impl JudgedBuffer {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn push(&self, item: impl FnOnce() -> Judged) {
        let mut q = self.lock();
        if q.given_up {
            return;
        }
        let item = item();
        q.urgent |= item.urgent();
        q.items.push(item);
        self.changed.notify_all();
    }

    /// Says that the run has ended: [`JudgedBuffer::next`] gives what is left and then `None`.
    pub fn close(&self) {
        self.lock().closed = true;
        self.changed.notify_all();
    }

    pub fn is_closed(&self) -> bool {
        self.lock().closed
    }

    /// Drops what is held and whatever comes later.
    pub fn give_up(&self) {
        let mut q = self.lock();
        q.given_up = true;
        q.items = Vec::new();
        self.changed.notify_all();
    }

    /// Waits for something to keep and takes all of it, in order. A failing trial or a finding is given at once. Passing
    /// trials are given when `gap` has gone by since `last`, so that quick trials are kept in batches. `None` when the run
    /// has ended and nothing is left, or after [`JudgedBuffer::give_up`]. With `again`, it also returns after that long with
    /// nothing, for a caller that still holds what it could not keep.
    pub fn next(
        &self,
        last: Instant,
        gap: Duration,
        again: Option<Duration>,
    ) -> Option<Vec<Judged>> {
        let began = Instant::now();
        let mut q = self.lock();
        loop {
            let left = again.map(|a| a.saturating_sub(began.elapsed()));
            if q.given_up || (q.closed && q.items.is_empty()) {
                return None;
            }
            let wait = gap.saturating_sub(last.elapsed());
            if !q.items.is_empty() && (q.closed || q.urgent || wait.is_zero()) {
                q.urgent = false;
                return Some(std::mem::take(&mut q.items));
            }
            if left.is_some_and(|l| l.is_zero()) {
                return Some(Vec::new());
            }
            let wait = (!q.items.is_empty()).then_some(wait);
            q = match wait.into_iter().chain(left).min() {
                None => self.changed.wait(q).unwrap_or_else(|e| e.into_inner()),
                Some(wait) => {
                    self.changed
                        .wait_timeout(q, wait)
                        .unwrap_or_else(|e| e.into_inner())
                        .0
                }
            };
        }
    }
}

/// For tests of backends: runs `run` with a sink and checks that what was handed over is what the outcome holds, row for row
/// and finding for finding. An outcome that holds no rows is not checked for them, as a cancelled run may leave them out.
#[doc(hidden)]
pub fn checked<E: std::fmt::Debug>(
    run: impl FnOnce(JudgedSink) -> Result<crate::report::RunOutcome, E>,
) -> crate::report::RunOutcome {
    let buffer = Arc::new(JudgedBuffer::default());
    let outcome = run(JudgedSink::new(&buffer)).expect("the run gives an outcome");
    buffer.close();
    let (mut rows, mut bundles) = (Vec::new(), Vec::new());
    for item in buffer
        .next(Instant::now(), Duration::ZERO, None)
        .into_iter()
        .flatten()
    {
        match item {
            Judged::Trial(t) => rows.push(*t),
            Judged::Finding(f) => bundles.push(f.bundle),
        }
    }
    if !outcome.trial_log.is_empty() {
        assert_eq!(rows, outcome.trial_log, "the rows handed over");
    }
    let held = outcome.failure.iter().chain(&outcome.more_failures);
    let held: Vec<String> = held.map(|f| f.bundle.clone()).collect();
    assert_eq!(bundles, held, "the findings handed over");
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(3600);

    fn row(seq: u64, verdict: ReportedVerdict) -> TrialReport {
        TrialReport::without_events(seq, seq, verdict, "", 0)
    }

    fn seqs(items: Option<Vec<Judged>>) -> Vec<u64> {
        items
            .expect("something to keep")
            .iter()
            .map(|j| match j {
                Judged::Trial(t) => t.seq,
                Judged::Finding(_) => 999,
            })
            .collect()
    }

    fn pair() -> (Arc<JudgedBuffer>, JudgedSink) {
        let buffer = Arc::new(JudgedBuffer::default());
        let sink = JudgedSink::new(&buffer);
        (buffer, sink)
    }

    #[test]
    fn a_failing_trial_is_given_at_once_with_everything_before_it() {
        let (buffer, sink) = pair();
        sink.trial(&row(0, ReportedVerdict::Pass));
        sink.trial(&row(1, ReportedVerdict::Violation));
        assert_eq!(seqs(buffer.next(Instant::now(), LONG, None)), [0, 1]);
    }

    #[test]
    fn passing_trials_wait_for_the_gap_and_come_together() {
        let (buffer, sink) = pair();
        let (last, gap) = (Instant::now(), Duration::from_millis(60));
        sink.trial(&row(0, ReportedVerdict::Pass));
        sink.trial(&row(1, ReportedVerdict::Pass));
        assert_eq!(seqs(buffer.next(last, gap, None)), [0, 1]);
        assert!(last.elapsed() >= gap);
    }

    #[test]
    fn the_end_of_the_run_gives_what_is_left_and_then_nothing() {
        let (buffer, sink) = pair();
        sink.trial(&row(0, ReportedVerdict::Pass));
        buffer.close();
        assert_eq!(seqs(buffer.next(Instant::now(), LONG, None)), [0]);
        assert!(buffer.next(Instant::now(), LONG, None).is_none());
    }

    #[test]
    fn a_waiting_taker_is_woken_by_a_failing_trial_and_by_the_end() {
        let (buffer, sink) = pair();
        std::thread::scope(|s| {
            let taker = s.spawn(|| {
                let first = seqs(buffer.next(Instant::now(), LONG, None));
                (first, buffer.next(Instant::now(), LONG, None).is_none())
            });
            sink.trial(&row(4, ReportedVerdict::Violation));
            while !buffer.lock().items.is_empty() {
                std::thread::yield_now();
            }
            buffer.close();
            assert_eq!(taker.join().unwrap(), (vec![4], true));
        });
    }

    #[test]
    fn a_taker_that_still_holds_something_is_not_kept_waiting() {
        let (buffer, sink) = pair();
        let (began, again) = (Instant::now(), Some(Duration::from_millis(40)));
        assert_eq!(seqs(buffer.next(Instant::now(), LONG, again)), [0; 0]);
        sink.trial(&row(0, ReportedVerdict::Pass));
        assert_eq!(seqs(buffer.next(Instant::now(), LONG, again)), [0; 0]);
        assert!(began.elapsed() >= Duration::from_millis(80));
        buffer.close();
        assert_eq!(seqs(buffer.next(Instant::now(), LONG, again)), [0]);
    }

    #[test]
    fn nothing_is_held_after_giving_up() {
        let (buffer, sink) = pair();
        sink.trial(&row(0, ReportedVerdict::Pass));
        buffer.give_up();
        sink.trial(&row(1, ReportedVerdict::Violation));
        assert!(buffer.lock().items.is_empty());
        assert!(buffer.next(Instant::now(), LONG, None).is_none());
    }
}
