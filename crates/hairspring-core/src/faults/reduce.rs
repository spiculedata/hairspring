//! Cutting a schedule down to the faults a finding needs.
use super::Schedule;
use std::collections::BTreeMap;

/// What one run with a part of the schedule came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tried {
    /// The finding, again.
    Fails,
    /// Not the finding.
    Passes,
    /// The run could not be judged, so it says nothing of its faults.
    NoAnswer,
    /// Nothing was run, and nothing more is to be.
    Stop,
}

/// What came of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reduction {
    /// The whole schedule did not fail when it was run again, so there is nothing to cut down.
    DidNotFail,
    /// It is not known whether the whole schedule fails again.
    NotKnown,
    /// It fails with no fault at all: the faults are not what it depends on.
    FailsWithout { tries: usize },
    /// It fails with this schedule. When `complete`, it passes with none, and with any one of these faults taken out; otherwise the
    /// tries ran out first, or a run gave no answer.
    Needs {
        schedule: Schedule,
        tries: usize,
        complete: bool,
    },
}

/// The runs so far, by which faults they had (one bit for each place in the schedule; there are at most 32).
struct Runs<'a, F> {
    whole: &'a Schedule,
    run: F,
    known: BTreeMap<u32, Tried>,
    max: usize,
}

impl<F: FnMut(&Schedule) -> Tried> Runs<'_, F> {
    fn schedule(&self, mask: u32) -> Schedule {
        let kept: Vec<u8> = (0..u32::BITS)
            .zip(self.whole.faults())
            .filter(|(at, _)| mask >> at & 1 == 1)
            .map(|(_, f)| f.number)
            .collect();
        self.whole.keeping(|f| kept.contains(&f.number))
    }

    /// What the schedule with these faults comes to. No try left is as good as being told to stop.
    fn ask(&mut self, mask: u32) -> Tried {
        if let Some(known) = self.known.get(&mask) {
            return *known;
        }
        if self.known.len() >= self.max {
            return Tried::Stop;
        }
        let schedule = self.schedule(mask);
        let tried = (self.run)(&schedule);
        if tried != Tried::Stop {
            self.known.insert(mask, tried);
        }
        tried
    }
}

fn places(mask: u32) -> Vec<u32> {
    (0..u32::BITS).filter(|at| mask >> at & 1 == 1).collect()
}

/// Takes out ever smaller groups of faults for as long as the rest still fails. It never asks about one schedule twice, and asks
/// at most `max_tries` times (two at least: the whole schedule and none). A fault keeps its number and its moment. Faults are only
/// taken out by a run that failed without them.
pub fn reduce(
    whole: &Schedule,
    max_tries: usize,
    run: impl FnMut(&Schedule) -> Tried,
) -> Reduction {
    let mut runs = Runs {
        whole,
        run,
        known: BTreeMap::new(),
        max: max_tries.max(2),
    };
    let all = (0..whole.faults().len()).fold(0u32, |mask, at| mask | 1 << at);
    match runs.ask(all) {
        Tried::Fails => {}
        Tried::Passes => return Reduction::DidNotFail,
        Tried::NoAnswer | Tried::Stop => return Reduction::NotKnown,
    }
    let without = runs.ask(0);
    if without == Tried::Fails {
        let tries = runs.known.len();
        return Reduction::FailsWithout { tries };
    }
    let mut current = all;
    let mut is_stopped = without == Tried::Stop;
    let mut group = places(current).len().div_ceil(2);
    while group > 0 && !is_stopped {
        let mut removed = false;
        for chunk in places(current).chunks(group) {
            let rest = chunk.iter().fold(current, |mask, at| mask & !(1 << at));
            match runs.ask(rest) {
                Tried::Fails => {
                    current = rest;
                    removed = true;
                }
                Tried::Passes | Tried::NoAnswer => {}
                Tried::Stop => {
                    is_stopped = true;
                    break;
                }
            }
        }
        // Single faults are tried again until none can go: taking one out may have made another one needless.
        group = match group {
            1 if removed => 1,
            1 => 0,
            _ => group / 2,
        };
    }
    let passes = |mask: u32| runs.known.get(&mask) == Some(&Tried::Passes);
    let complete = passes(0)
        && places(current)
            .iter()
            .all(|at| passes(current & !(1 << at)));
    Reduction::Needs {
        schedule: runs.schedule(current),
        tries: runs.known.len(),
        complete,
    }
}
