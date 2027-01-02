//! Trials run several at a time and judged one at a time, in the order of their numbers.
use std::any::Any;
use std::collections::BTreeMap;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::{Condvar, Mutex, MutexGuard};

/// Finished trials wait for the ones before them. No trial is started that is this many widths ahead of the one judged next, so
/// what waits is bounded.
const WIDTHS_AHEAD: u64 = 2;

type Ended<T> = Result<T, Box<dyn Any + Send>>;

struct Line<T> {
    /// The next trial to start, and the next to judge.
    next: u64,
    judging: u64,
    ended: BTreeMap<u64, Ended<T>>,
    stopped: bool,
}

struct Shared<T> {
    line: Mutex<Line<T>>,
    changed: Condvar,
}

impl<T> Shared<T> {
    fn lock(&self) -> MutexGuard<'_, Line<T>> {
        self.line.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait<'a>(&self, line: MutexGuard<'a, Line<T>>) -> MutexGuard<'a, Line<T>> {
        self.changed.wait(line).unwrap_or_else(|e| e.into_inner())
    }

    /// The number of a trial to start, once there is room for one; `None` when there is nothing more to start.
    fn start(&self, count: u64, ahead: u64) -> Option<u64> {
        let mut line = self.lock();
        loop {
            if line.stopped || line.next >= count {
                return None;
            }
            if line.next - line.judging < ahead {
                line.next += 1;
                return Some(line.next - 1);
            }
            line = self.wait(line);
        }
    }

    fn end(&self, number: u64, ended: Ended<T>) {
        self.lock().ended.insert(number, ended);
        self.changed.notify_all();
    }

    fn take(&self, number: u64) -> Ended<T> {
        let mut line = self.lock();
        loop {
            if let Some(ended) = line.ended.remove(&number) {
                line.judging = number + 1;
                self.changed.notify_all();
                return ended;
            }
            line = self.wait(line);
        }
    }
}

/// Lets the threads end, also when judging panicked.
struct StopAtEnd<'a, T>(&'a Shared<T>);

impl<T> Drop for StopAtEnd<'_, T> {
    fn drop(&mut self) {
        self.0.lock().stopped = true;
        self.0.changed.notify_all();
    }
}

/// Runs trials 0 to `count` with `run`, at most `width` at once, and gives each to `judge` in the order of their numbers, on the
/// calling thread, until it says `false`. Trials that were started after the last one judged are dropped. With a width of 1 each trial
/// is judged before the next one starts. A trial that panics does so for the caller when its turn comes.
pub fn in_order<T: Send>(
    width: u32,
    count: u64,
    run: impl Fn(u64) -> T + Sync,
    mut judge: impl FnMut(u64, T) -> bool,
) {
    if width <= 1 || count <= 1 {
        let _ = (0..count).all(|number| judge(number, run(number)));
        return;
    }
    let shared = Shared {
        line: Mutex::new(Line {
            next: 0,
            judging: 0,
            ended: BTreeMap::new(),
            stopped: false,
        }),
        changed: Condvar::new(),
    };
    let ahead = u64::from(width) * WIDTHS_AHEAD;
    let work = || {
        while let Some(number) = shared.start(count, ahead) {
            shared.end(number, catch_unwind(AssertUnwindSafe(|| run(number))));
        }
    };
    std::thread::scope(|s| {
        let _stop = StopAtEnd(&shared);
        for _ in 0..u64::from(width).min(count) {
            s.spawn(work);
        }
        for number in 0..count {
            let ended = shared.take(number).unwrap_or_else(|p| resume_unwind(p));
            if !judge(number, ended) {
                break;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
    use std::sync::Barrier;
    use std::time::Duration;

    fn judged(width: u32, count: u64, run: impl Fn(u64) -> u64 + Sync) -> Vec<(u64, u64)> {
        let mut seen = Vec::new();
        in_order(width, count, run, |n, t| {
            seen.push((n, t));
            true
        });
        seen
    }

    #[test]
    fn trials_are_judged_in_order_whatever_order_they_end_in() {
        let slow_first = |n: u64| {
            std::thread::sleep(Duration::from_millis(if n.is_multiple_of(4) {
                15
            } else {
                0
            }));
            n * n
        };
        let want: Vec<(u64, u64)> = (0..40).map(|n| (n, n * n)).collect();
        for width in [1, 2, 4, 16, 64] {
            assert_eq!(judged(width, 40, slow_first), want, "{width} at once");
        }
        assert!(judged(4, 0, slow_first).is_empty());
    }

    #[test]
    fn as_many_run_at_once_as_were_asked_for() {
        // Each waits until four are running, so fewer would never end.
        let four = Barrier::new(4);
        let run = |n| {
            four.wait();
            n
        };
        assert_eq!(judged(4, 8, run).len(), 8);
    }

    #[test]
    fn with_one_at_a_time_nothing_is_started_after_the_last_one_judged() {
        let started = AtomicU64::new(0);
        let run = |_| started.fetch_add(1, SeqCst);
        in_order(1, 100, run, |n, _| n < 4);
        assert_eq!(started.load(SeqCst), 5);
    }

    #[test]
    fn a_slow_judge_is_not_run_away_from() {
        let started = AtomicU64::new(0);
        let run = |_| started.fetch_add(1, SeqCst);
        in_order(3, 1000, run, |n, _| {
            std::thread::sleep(Duration::from_millis(5));
            assert!(started.load(SeqCst) <= n + 1 + 3 * WIDTHS_AHEAD);
            n < 20
        });
        assert!(started.load(SeqCst) <= 21 + 3 * WIDTHS_AHEAD);
    }

    #[test]
    fn a_trial_that_panics_does_so_in_its_turn_and_a_judge_that_panics_leaves_no_thread_waiting() {
        let mut seen = Vec::new();
        let run = |n: u64| {
            assert!(n != 3, "trial 3");
            n
        };
        let judge = |n, _| {
            seen.push(n);
            true
        };
        let end = catch_unwind(AssertUnwindSafe(|| in_order(4, 50, run, judge)));
        assert!(end.is_err());
        assert_eq!(seen, [0, 1, 2]);
        let judge = |_, _| -> bool { panic!("the judge") };
        assert!(catch_unwind(|| in_order(4, 50, |n| n, judge)).is_err());
    }
}
