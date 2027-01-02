//! The ways a run failed beside those of the earlier runs of its target (experimental).
//!
//! It says what was seen and what was not. A way that was not seen is never called fixed: the seeds can be others, the program
//! can behave otherwise from run to run, and a failure can be rare.
//! Nor is a way called new or seen before unless the stored runs carry it: what they cannot tell is not known, and why is said.
use super::alike::{alike, is_apart};
use super::earlier_view::*;
use super::filled::Filled;
use super::kept::{KeptWay, Looked};
use super::seeds::SeedRanges;
use super::signs::{Has, REPORTS_MISSING};
use super::BugLimits;
use crate::view::GUEST_NOTE;
use crate::{Result, Service, ServiceError};
use hairspring_store::{EarlierRun, RunPlace, RunRecord, RunState};
use std::time::Duration;

/// Earlier runs read at a time while the one to compare with is looked for.
const PAGE: u32 = 50;
/// Most earlier runs that are passed over to find it.
const MAX_PASSED_OVER: u64 = 1000;

/// Why a run cannot be compared with.
pub const NOT_EARLIER: &str =
    "`with` must name a finished run of the same target that was created before this one";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EarlierLimits {
    /// After this long no further earlier run is looked at, and the answer counts those left.
    pub fill: Duration,
    /// How much of one of them may be read, and for how long.
    pub each: BugLimits,
}

impl Default for EarlierLimits {
    fn default() -> Self {
        EarlierLimits {
            fill: Duration::from_secs(2),
            each: BugLimits {
                time: Duration::from_secs(5),
                ..BugLimits::default()
            },
        }
    }
}

struct Compared {
    run: RunRecord,
    looked: Looked,
}

/// What several signs say together, and when that is not known, why.
fn together(
    has: &[Has],
    [all, some, none]: [&'static str; 3],
) -> (&'static str, Option<&'static str>) {
    let why = has.iter().find_map(|h| match h {
        Has::Unsure(why) => Some(*why),
        _ => None,
    });
    match (has.contains(&Has::Yes), has.contains(&Has::No), why) {
        (true, false, None) => (all, None),
        (true, true, _) => (some, None),
        (false, true, None) => (none, None),
        (_, _, why) => ("not_known", why),
    }
}

/// Each sign of a way, in a run or among several. `lack` is why what is not there may have been there all the same.
fn has_signs(way: &KeptWay, held: impl Fn(&str) -> bool, lack: Option<&'static str>) -> Vec<Has> {
    let has = way.signs.iter().map(|s| match (s.is_in(&held), lack) {
        (Has::No, Some(why)) => Has::Unsure(why),
        (has, _) => has,
    });
    let too_many = (way.failed_in_all > way.signs.len() as u64).then_some(Has::Unsure("too_many"));
    has.chain(too_many).collect()
}

/// Why a run may have failed in a way that it does not show.
fn lack_of(looked: &Looked, finished: bool) -> Option<&'static str> {
    match &looked.ways {
        _ if !finished => Some("going_on"),
        w if !w.whole => Some("in_part"),
        w if w.answered.is_empty() => Some("no_answer"),
        _ => None,
    }
}

fn in_run(way: &KeptWay, looked: &Looked, finished: bool) -> Vec<Has> {
    has_signs(way, |d| looked.signs.contains(d), lack_of(looked, finished))
}

fn names_without(way: &KeptWay, has: &[Has]) -> Vec<String> {
    let named = way.failed.iter().zip(has);
    named
        .filter(|(_, h)| **h == Has::No)
        .map(|(name, _)| name.clone())
        .collect()
}

fn side(run: &RunRecord, looked: &Looked) -> EarlierRunView {
    let w = &looked.ways;
    EarlierRunView {
        run_id: run.id.clone(),
        state: run.state.as_str(),
        created_at: run.created_at,
        trials: if w.trials == 0 { run.trials } else { w.trials },
        trials_stored: w.trials,
        no_answer: w.no_answer,
        ways: w.ways,
        ways_compared: w.groups.len() as u64,
        whole: w.whole,
    }
}

/// The first stored run with the way, or with any part of it.
fn first_seen(way: &KeptWay, seen: &str, filled: &Filled) -> Option<FirstRun> {
    if !matches!(seen, "before" | "part") {
        return None;
    }
    let of = |s: &Option<String>| filled.first.get(s.as_ref()?);
    let firsts: Vec<&RunPlace> = way.signs.iter().filter_map(|s| of(&s.same)).collect();
    let first = firsts.iter().min_by_key(|f| (f.created_at, f.order))?;
    Some(FirstRun {
        run_id: first.run_id.clone(),
        created_at: first.created_at,
        // When each part was first seen in one run, that run has all of it and no run before it has any.
        whole_way: seen == "before" && firsts.iter().all(|f| f.run_id == first.run_id),
    })
}

/// What the earlier runs say of a way.
fn mark(way: &KeptWay, filled: &Filled, compared: Option<&Compared>) -> WayMark {
    let complete = filled.can_tell(way);
    let lack = (complete == 0).then(|| filled.lack());
    let mut has = has_signs(way, |d| filled.first.contains_key(d), lack);
    if complete > 0 {
        // Other runs can tell of the property, and `complete` leaves out those that lost a report.
        let lost = has
            .iter_mut()
            .filter(|h| **h == Has::Unsure(REPORTS_MISSING));
        lost.for_each(|h| *h = Has::No);
    }
    let said = (filled.runs.runs > 0).then(|| together(&has, ["before", "part", "new"]));
    let (seen, why) = match said {
        Some(("new", _)) if complete < filled.runs.runs => (Some("not_before"), None),
        Some((seen, why)) => (Some(seen), why),
        None => (None, None),
    };
    WayMark {
        way: way.way.clone(),
        seen,
        why,
        complete,
        first_seen: seen.and_then(|seen| first_seen(way, seen, filled)),
        in_compared: compared
            .map(|c| together(&in_run(way, &c.looked, true), ["yes", "part", "no"]).0),
        guest: EarlierGuest {
            not_before: match seen {
                Some("part") => names_without(way, &has),
                _ => Vec::new(),
            },
        },
    }
}

/// How many of the seeds are among these. `None` when nobody can say.
fn among(seeds: &[u64], held: &SeedRanges) -> Option<u64> {
    let has: Option<Vec<bool>> = seeds.iter().map(|s| held.has(*s)).collect();
    Some(has?.into_iter().filter(|has| *has).count() as u64)
}

/// A way of the run compared with that this run does not have, or not all of it.
fn not_seen(way: &KeptWay, here: &Looked, finished: bool) -> Option<NotSeen> {
    let has = in_run(way, here, finished);
    let (standing, why) = together(&has, ["yes", "part", "no"]);
    if standing == "yes" {
        return None;
    }
    let stored = here.ways.trials > 0;
    Some(NotSeen {
        way: way.way.clone(),
        here: standing,
        why,
        trials: way.trials,
        first_seq: way.first_seq,
        seeds: way.seeds.iter().map(u64::to_string).collect(),
        failed_in_all: way.failed_in_all,
        seeds_ran_here: among(&way.seeds, &here.ways.answered).filter(|_| stored),
        seeds_failed_here: among(&way.seeds, &here.ways.failed).filter(|_| stored),
        guest: NotSeenGuest {
            failed: way.failed.clone(),
            not_here: match standing {
                "part" => names_without(way, &has),
                _ => Vec::new(),
            },
        },
    })
}

fn came_to_a_result(run: &EarlierRun) -> bool {
    !matches!(run.state, RunState::Cancelled | RunState::Error) && !is_apart(&run.config_json)
}

impl Service {
    /// The ways the run failed beside those of the earlier runs of its target, and of `with` in particular: one of them, or the
    /// newest that came to a result. `None` for an unknown run.
    pub fn earlier_ways(
        &self,
        run_id: &str,
        with: Option<&str>,
        limits: EarlierLimits,
    ) -> Result<Option<EarlierWays>> {
        let Some(run) = self.store.get_run(run_id)? else {
            return Ok(None);
        };
        let (id, passed_over) = match with {
            Some(id) if self.store.is_earlier_run(run_id, id)? => (Some(id.to_owned()), 0),
            Some(_) => return Err(ServiceError::InvalidRequest(NOT_EARLIER.into())),
            None => self.newest_with_a_result(run_id)?,
        };
        let here = self.looked_at(&run, BugLimits::default())?;
        let compared = match id {
            Some(id) => self.compared(&id)?,
            None => None,
        };
        let known = compared.as_ref().map(|c| (c.run.id.as_str(), &c.looked));
        let filled = self.fill_earlier(run_id, known, &here, limits)?;
        let groups = here.ways.groups.iter();
        let ways = groups.map(|w| mark(w, &filled, compared.as_ref()));
        let finished = run.state.is_terminal();
        let before = compared.iter().flat_map(|c| &c.looked.ways.groups);
        Ok(Some(EarlierWays {
            ways: ways.collect(),
            not_seen: before
                .filter_map(|w| not_seen(w, &here, finished))
                .collect(),
            alike: match &compared {
                Some(c) => alike(self, (&run, &here.ways), (&c.run, &c.looked.ways))?,
                None => Vec::new(),
            },
            run: side(&run, &here),
            compared: compared.as_ref().map(|c| side(&c.run, &c.looked)),
            chosen: with.is_some(),
            passed_over,
            earlier: filled.runs,
            finished,
            target: run.target,
            guest_note: GUEST_NOTE,
        }))
    }

    /// The newest earlier run that came to a result, and how many newer ones were passed over.
    fn newest_with_a_result(&self, run_id: &str) -> Result<(Option<String>, u64)> {
        let mut passed_over = 0;
        while passed_over < MAX_PASSED_OVER {
            let page = self.store.earlier_runs(run_id, passed_over, PAGE)?;
            if let Some(at) = page.iter().position(came_to_a_result) {
                return Ok((Some(page[at].id.clone()), passed_over + at as u64));
            }
            passed_over += page.len() as u64;
            if page.len() < PAGE as usize {
                break;
            }
        }
        Ok((None, passed_over))
    }

    fn compared(&self, id: &str) -> Result<Option<Compared>> {
        // It can have been removed since it was found.
        let Some(run) = self.store.get_run(id)? else {
            return Ok(None);
        };
        let looked = self.looked_at(&run, BugLimits::default())?;
        Ok(Some(Compared { run, looked }))
    }
}
