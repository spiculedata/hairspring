//! What is kept of a run's ways of failing for the runs after it: worked out when somebody first asks, and only once for a run
//! that has ended, because none of the rows behind it can change then.
use super::alike::is_branch;
use super::run_problems::RunProblems;
use super::seeds::SeedRanges;
use super::signs::{all_signs, way_id, KeptSign, RULES};
use super::view::names;
use super::watch::{has_answer, lost_report};
use super::{BugLimits, BugWatch, MAX_GROUP_SEEDS};
use crate::scan::Flow;
use crate::{Result, Service};
use hairspring_engine::triage::{FailedTrial, Way, MAX_GROUPS};
use hairspring_store::{NewRunWays, RunRecord, RunState, TrialVerdict, MAX_TRIES};
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// Most signs of one way that are compared one by one. A way with more failed as many properties in the same trials.
const MAX_WAY_SIGNS: usize = 100;
/// Most signs kept of a run: above the most properties and the most trials that one may have together.
const MAX_RUN_SIGNS: usize = 50_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct KeptWay {
    pub way: String,
    /// The names of the first signs, as `RunBugs` gives them. Text from the program under test.
    pub failed: Vec<String>,
    pub failed_in_all: u64,
    pub trials: u64,
    pub first_seq: u64,
    pub seeds: Vec<u64>,
    /// In the order of `failed`.
    pub signs: Vec<KeptSign>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct KeptWays {
    /// Trial rows looked at.
    pub trials: u64,
    /// Of `trials`, those that do not say how their seed ends.
    pub no_answer: u64,
    /// Everything was looked at, and nothing is known to be missing.
    pub whole: bool,
    /// Some trial may have failed a property that nobody was told of.
    pub reports_lost: bool,
    /// There was no time to look at all of it. Another look can do better.
    pub out_of_time: bool,
    pub ran: SeedRanges,
    pub answered: SeedRanges,
    pub failed: SeedRanges,
    /// How many ways of failing there are; `groups` has the largest.
    pub ways: u64,
    pub groups: Vec<KeptWay>,
}

/// A run as it is compared with others.
pub(super) struct Looked {
    pub ways: KeptWays,
    pub signs: BTreeSet<String>,
    /// For the list of problems. Empty when it was kept before.
    pub problems: RunProblems,
    /// The store has it, or would if the run had ended.
    pub kept: bool,
    /// The store had a look at it that ran out of time, and counts it among the incomplete ones.
    pub had_row: bool,
}

/// Each is said once: every request would say it again.
static NO_RIGHTS_SAID: AtomicBool = AtomicBool::new(false);
static NOT_KEPT_SAID: AtomicBool = AtomicBool::new(false);

const NO_RIGHTS: &str = "how earlier runs failed cannot be kept in this database, so only the newest are looked at for each \
    request; the PostgreSQL role needs SELECT, INSERT and DELETE on run_ways, \
    run_way_signs, run_problems and run_problem_failures";

fn say_once(said: &AtomicBool, text: &str) {
    if !said.swap(true, Ordering::Relaxed) {
        eprintln!("hairspring: {text}");
    }
}

fn kept_way(way: &Way, failed: &[FailedTrial]) -> KeptWay {
    let signs = way.signs.iter().take(MAX_WAY_SIGNS);
    let seeds = way.members.iter().take(MAX_GROUP_SEEDS);
    KeptWay {
        way: way_id(way),
        failed: names(way),
        failed_in_all: way.signs.len() as u64,
        trials: way.members.len() as u64,
        first_seq: failed[way.members[0]].seq,
        seeds: seeds.map(|i| failed[*i].seed).collect(),
        signs: signs.map(KeptSign::of).collect(),
    }
}

/// The ways with the most trials, in the order of the first trial of each: the same that `RunBugs` shows.
fn largest(ways: &[Way]) -> Vec<&Way> {
    let mut by_size: Vec<usize> = (0..ways.len()).collect();
    by_size.sort_by_key(|i| Reverse(ways[*i].members.len()));
    by_size.truncate(MAX_GROUPS);
    by_size.sort_unstable();
    by_size.into_iter().map(|i| &ways[i]).collect()
}

impl Service {
    /// The run as it is compared with others: as it was kept, else worked out now and kept if the run has ended. One that time
    /// ran out for too often is not read again.
    pub(super) fn looked_at(&self, run: &RunRecord, limits: BugLimits) -> Result<Looked> {
        let Some((before, tries)) = self.kept_ways(&run.id)? else {
            let mut looked = self.look_at(run, limits)?;
            if run.state.is_terminal() {
                looked.kept = self.keep(run, &looked);
            }
            return Ok(looked);
        };
        if tries == 0 || tries >= MAX_TRIES {
            return self.with_signs(run, before);
        }
        let mut looked = self.look_at(run, limits)?;
        if looked.ways.out_of_time && before.trials >= looked.ways.trials {
            // The older one saw as much. It is kept once more, which counts this try.
            looked = self.with_signs(run, before)?;
            let (kept, left_out) = self.store.run_problems(&run.id, RULES)?;
            looked.problems = RunProblems { kept, left_out };
        }
        looked.had_row = true;
        looked.kept = self.keep(run, &looked);
        Ok(looked)
    }

    /// What is kept of the run, and how often time ran out for it.
    fn kept_ways(&self, run_id: &str) -> Result<Option<(KeptWays, u32)>> {
        let kept = self.store.get_run_ways(run_id, RULES)?;
        // Text that cannot be read is worked out again, for each request when the new look runs out of time: the store keeps
        // the row it has.
        Ok(kept.and_then(|k| Some((serde_json::from_str(&k.summary_json).ok()?, k.tries))))
    }

    fn with_signs(&self, run: &RunRecord, ways: KeptWays) -> Result<Looked> {
        Ok(Looked {
            ways,
            signs: self.store.run_way_signs(&run.id, RULES)?,
            problems: RunProblems::default(),
            kept: true,
            had_row: false,
        })
    }

    /// Whether the store has it now. Without, this answer still goes by what was looked at.
    fn keep(&self, run: &RunRecord, looked: &Looked) -> bool {
        let Ok(summary_json) = serde_json::to_string(&looked.ways) else {
            return false;
        };
        let new = NewRunWays {
            run_id: run.id.clone(),
            rules: RULES,
            whole: looked.ways.whole,
            answered: !looked.ways.answered.is_empty(),
            reports_lost: looked.ways.reports_lost,
            out_of_time: looked.ways.out_of_time,
            summary_json,
            signs: looked.signs.clone(),
            problems: looked.problems.kept.clone(),
            problems_left_out: looked.problems.left_out,
            from_branch: is_branch(&run.config_json),
        };
        if let Ok(false) = self.store.keeps_run_ways() {
            say_once(&NO_RIGHTS_SAID, NO_RIGHTS);
            return false;
        }
        let kept = self.store.put_run_ways(&new);
        if let Err(e) = &kept {
            let text = format!(
                "how {} failed could not be kept, and is looked at again when asked for: {e}",
                run.id
            );
            say_once(&NOT_KEPT_SAID, &text);
        }
        kept.is_ok()
    }

    /// Something of what the run did is known to be missing from what is stored.
    fn lost_something(&self, run: &RunRecord, failing: u64) -> Result<bool> {
        let cut_short = matches!(run.state, RunState::Cancelled | RunState::Error);
        Ok(run.ingest_incomplete
            || cut_short
            // A search on a simulation stores only its failure.
            || (run.state == RunState::Failed && failing == 0)
            || self.store.list_failures(&run.id)?.len() as u64 > failing
            || self.dropped_a_failing_trial(&run.id)?)
    }

    fn look_at(&self, run: &RunRecord, limits: BugLimits) -> Result<Looked> {
        let violations = self
            .store
            .count_trials_with(&run.id, TrialVerdict::Violation)?;
        if run.state.is_terminal() && violations == 0 {
            return self.look_at_passing(run, limits);
        }
        let mut watch = BugWatch::new(limits);
        watch.follow(self, &run.id)?;
        let (ways, failed) = watch.all_ways();
        let signs = all_signs(&ways, &watch.exits(), watch.reports_lost());
        let missing = ["trials", "properties", "failing_lines"];
        let all_read = !watch.limits_reached().iter().any(|l| missing.contains(l));
        let [ran, answered, failed_seeds] = watch.seeds().map(Clone::clone);
        let whole = all_read
            && signs.len() <= MAX_RUN_SIGNS
            && !self.lost_something(run, watch.failing().trials)?;
        Ok(Looked {
            problems: self.problems_of(run, &ways, failed)?,
            ways: KeptWays {
                trials: watch.trials(),
                no_answer: watch.trials() - watch.answers(),
                whole,
                reports_lost: watch.reports_lost(),
                out_of_time: !watch.at_end(),
                ran,
                answered,
                failed: failed_seeds,
                ways: ways.len() as u64,
                groups: largest(&ways)
                    .into_iter()
                    .map(|w| kept_way(w, failed))
                    .collect(),
            },
            signs: signs.into_iter().take(MAX_RUN_SIGNS).collect(),
            kept: true,
            had_row: false,
        })
    }

    /// A run with no failing trial: no output or digest is read, which makes looking at many of them quick.
    fn look_at_passing(&self, run: &RunRecord, limits: BugLimits) -> Result<Looked> {
        let began = Instant::now();
        let mut ways = KeptWays::default();
        let end = self.scan_strip_rows(&run.id, None, |t| {
            ways.trials += 1;
            if t.verdict != TrialVerdict::Cut {
                ways.ran.add(t.seed);
            }
            match has_answer(t.verdict, t.degraded, t.report_missing) {
                true => ways.answered.add(t.seed),
                false => ways.no_answer += 1,
            }
            ways.reports_lost |= lost_report(t.verdict, t.degraded, t.report_missing);
            Ok(match began.elapsed() < limits.time {
                true => Flow::Continue,
                false => Flow::Stop,
            })
        })?;
        ways.out_of_time = !end.exhausted;
        ways.whole = end.exhausted && !self.lost_something(run, 0)?;
        let signs = all_signs(&[], &BTreeMap::new(), ways.reports_lost);
        Ok(Looked {
            problems: self.problems_of(run, &[], &[])?,
            ways,
            signs,
            kept: true,
            had_row: false,
        })
    }
}
