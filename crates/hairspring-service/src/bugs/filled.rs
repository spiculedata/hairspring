//! What all the earlier runs of a target say together: from what is kept of them, and from those that one request looks at.
use super::earlier_view::EarlierRuns;
use super::kept::{KeptWay, Looked};
use super::signs::{REPORTS_MISSING, RULES};
use super::EarlierLimits;
use crate::{Result, Service};
use hairspring_store::RunPlace;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

/// Most runs looked at for one answer.
const MAX_FILL: u32 = 500;

pub(super) struct Filled {
    pub runs: EarlierRuns,
    /// For each digest asked about that an earlier run has, the first such run.
    pub first: BTreeMap<String, RunPlace>,
    /// Of the complete runs, those that lost a report of their properties.
    reports_lost: u64,
}

impl Filled {
    /// The complete earlier runs that can tell whether they had the way: one that lost a report of its properties cannot, when the
    /// way is a property.
    pub fn can_tell(&self, way: &KeptWay) -> u64 {
        let property = way.signs.iter().any(|s| s.property);
        self.runs.complete - if property { self.reports_lost } else { 0 }
    }

    /// What no run shows, when there is no run that can tell: why nobody knows.
    pub fn lack(&self) -> &'static str {
        match &self.runs {
            r if r.complete > 0 => REPORTS_MISSING,
            r if r.not_looked_at > 0 => "runs_left",
            r if r.in_part > 0 => "in_part",
            _ => "no_answer",
        }
    }

    /// Counts a run that was looked at now and is not kept.
    fn add(&mut self, run: &RunPlace, looked: &Looked, asked: &BTreeSet<String>) {
        let counted = match looked.had_row {
            true => &mut self.runs.in_part,
            false => &mut self.runs.not_looked_at,
        };
        *counted = counted.saturating_sub(1);
        self.runs.in_part += u64::from(!looked.ways.whole);
        let complete = looked.ways.whole && !looked.ways.answered.is_empty();
        self.runs.complete += u64::from(complete);
        self.reports_lost += u64::from(complete && looked.ways.reports_lost);
        for sign in asked.intersection(&looked.signs) {
            let first = self
                .first
                .entry(sign.clone())
                .or_insert_with(|| run.clone());
            if (run.created_at, run.order) < (first.created_at, first.order) {
                *first = run.clone();
            }
        }
    }
}

/// The digests that decide whether the ways of a run were seen before.
fn asked_about(here: &Looked) -> BTreeSet<String> {
    let signs = here.ways.groups.iter().flat_map(|w| &w.signs);
    signs
        .flat_map(|s| s.same.iter().chain(&s.doubts))
        .cloned()
        .collect()
}

/// Whether asking again can look at more runs. Not when nothing of what was looked at could be kept: the same runs would be looked
/// at again and again.
pub(super) fn goes_on(left: u64, kept: usize, not_kept: usize) -> bool {
    left > 0 && (kept > 0 || not_kept == 0)
}

impl Service {
    /// Looks at earlier runs that nobody has looked at yet, newest first, until the time is up, and puts them together with
    /// those that were. `known` was looked at for this answer already.
    pub(super) fn fill_earlier(
        &self,
        run_id: &str,
        known: Option<(&str, &Looked)>,
        here: &Looked,
        limits: EarlierLimits,
    ) -> Result<Filled> {
        let asked = asked_about(here);
        let began = Instant::now();
        let mut not_kept: Vec<(RunPlace, Option<Looked>)> = Vec::new();
        let mut kept = 0;
        for place in self
            .store
            .earlier_runs_without_ways(run_id, RULES, MAX_FILL)?
        {
            if let Some((_, looked)) = known.filter(|(id, _)| *id == place.run_id) {
                if !looked.kept {
                    not_kept.push((place, None));
                }
                continue;
            }
            if began.elapsed() >= limits.fill {
                // The one that is known can be further on.
                continue;
            }
            let Some(run) = self.store.get_run(&place.run_id)? else {
                continue;
            };
            let mut looked = self.looked_at(&run, limits.each)?;
            if looked.kept {
                kept += 1;
            } else {
                looked.signs.retain(|s| asked.contains(s));
                not_kept.push((place, Some(looked)));
            }
        }
        let count = self.store.count_earlier_runs(run_id, RULES)?;
        let list: Vec<String> = asked.iter().cloned().collect();
        let mut filled = Filled {
            runs: EarlierRuns {
                runs: count.runs,
                not_looked_at: count.not_looked_at,
                in_part: count.in_part,
                complete: count.with_answers,
                goes_on: false,
            },
            reports_lost: count.reports_lost,
            first: self.store.first_runs_with_signs(run_id, RULES, &list)?,
        };
        for (place, looked) in &not_kept {
            if let Some(looked) = looked.as_ref().or(known.map(|(_, looked)| looked)) {
                filled.add(place, looked, &asked);
            }
        }
        let can_keep = self.store.keeps_run_ways()?;
        filled.runs.goes_on = can_keep && goes_on(filled.runs.not_looked_at, kept, not_kept.len());
        Ok(filled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asking_again_helps_unless_nothing_could_be_kept() {
        assert!(goes_on(3, 0, 0), "there was no time for any");
        assert!(goes_on(3, 2, 1), "one write failed");
        assert!(!goes_on(3, 0, 2), "every write failed");
        assert!(!goes_on(0, 2, 0));
    }
}
