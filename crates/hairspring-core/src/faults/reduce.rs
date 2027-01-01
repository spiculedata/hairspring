//! Cutting a schedule down to the faults a finding needs.
use super::Schedule;
use std::collections::BTreeMap;

/// What came of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reduction {
    /// The whole schedule did not fail when it was run again, so there is nothing to cut down.
    DidNotFail,
    /// It fails with no fault at all: the faults are not what it depends on.
    FailsWithout { tries: usize },
    /// It fails with this schedule and passes with none. When `complete`, it passes with any one of these faults taken out;
    /// otherwise the tries ran out first.
    Needs {
        schedule: Schedule,
        tries: usize,
        complete: bool,
    },
}

/// The runs so far, by which faults they had (one bit for each place in the schedule; there are at most 32).
struct Runs<'a, F> {
    whole: &'a Schedule,
    fails: F,
    known: BTreeMap<u32, bool>,
    max: usize,
}

impl<F, E> Runs<'_, F>
where
    F: FnMut(&Schedule) -> Result<bool, E>,
{
    fn schedule(&self, mask: u32) -> Schedule {
        let kept: Vec<u8> = (0..u32::BITS)
            .zip(self.whole.faults())
            .filter(|(at, _)| mask >> at & 1 == 1)
            .map(|(_, f)| f.number)
            .collect();
        self.whole.keeping(|f| kept.contains(&f.number))
    }

    /// Whether the schedule with these faults fails, or `None` when no try is left.
    fn ask(&mut self, mask: u32) -> Result<Option<bool>, E> {
        if let Some(known) = self.known.get(&mask) {
            return Ok(Some(*known));
        }
        if self.known.len() >= self.max {
            return Ok(None);
        }
        let schedule = self.schedule(mask);
        let failed = (self.fails)(&schedule)?;
        self.known.insert(mask, failed);
        Ok(Some(failed))
    }
}

fn places(mask: u32) -> Vec<u32> {
    (0..u32::BITS).filter(|at| mask >> at & 1 == 1).collect()
}

/// Takes out ever smaller groups of faults for as long as the rest still `fails`. It never asks about one schedule twice, and
/// asks at most `max_tries` times (two at least: the whole schedule and none). A fault keeps its number and its moment. An
/// error of `fails`, a run that could not be judged, ends it.
pub fn reduce<E>(
    whole: &Schedule,
    max_tries: usize,
    fails: impl FnMut(&Schedule) -> Result<bool, E>,
) -> Result<Reduction, E> {
    let mut runs = Runs {
        whole,
        fails,
        known: BTreeMap::new(),
        max: max_tries.max(2),
    };
    let all = (0..whole.faults().len()).fold(0u32, |mask, at| mask | 1 << at);
    if runs.ask(all)? != Some(true) {
        return Ok(Reduction::DidNotFail);
    }
    if runs.ask(0)? == Some(true) {
        let tries = runs.known.len();
        return Ok(Reduction::FailsWithout { tries });
    }
    let mut current = all;
    let mut complete = true;
    let mut group = places(current).len().div_ceil(2);
    'smaller: while group > 0 {
        let mut removed = false;
        for chunk in places(current).chunks(group) {
            let rest = chunk.iter().fold(current, |mask, at| mask & !(1 << at));
            match runs.ask(rest)? {
                Some(true) => {
                    current = rest;
                    removed = true;
                }
                Some(false) => {}
                None => {
                    complete = false;
                    break 'smaller;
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
    Ok(Reduction::Needs {
        schedule: runs.schedule(current),
        tries: runs.known.len(),
        complete,
    })
}
