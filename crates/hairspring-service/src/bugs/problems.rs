//! The problems of the targets: each thing that failed once, over all the finished runs (experimental).
//!
//! One row is not one bug: two bugs can fail in the same way, and one bug in two. The rows are worked out once for each run that
//! did not pass, by the requests that ask for the list, and each answer says how many runs are still to be looked at.
use super::filled::goes_on;
use super::problems_view::*;
use super::signs::{is_digest, RULES};
use super::EarlierLimits;
use crate::confirm_view::summary as finding_of;
use crate::list_pages::{origin_of, target_name, MAX_LIST_OFFSET};
use crate::query::{page_size, parse_cursor};
use crate::view::GUEST_NOTE;
use crate::{Result, Service, ServiceError};
use hairspring_engine::confirm::FindingStatus;
use hairspring_store::{ProblemRow, ProblemRun, RunPlace};
use std::collections::BTreeMap;
use std::time::Instant;

const DEFAULT_PAGE: u32 = 50;
const MAX_PAGE: u32 = 100;
/// Most runs looked at for one answer.
const MAX_FILL: u32 = 500;
/// Most checked failures of one problem whose checks are read for its state.
const MAX_STATES: u32 = 100;

/// How far a failure got. The two ends that say that it was not repeated, or not by what was blamed, are below a failure
/// that nobody checked.
fn rank(status: FindingStatus) -> u8 {
    match status {
        FindingStatus::NotReproducible => 0,
        FindingStatus::ControlFailed => 1,
        FindingStatus::Candidate => 2,
        FindingStatus::RerunRepeated => 3,
        FindingStatus::Confirmed => 4,
        FindingStatus::Verified => 5,
    }
}

/// The best state of the failures of a problem, and whether it rests on a part of them. `checked` has the states of those with
/// checks, the newest first, one more than are read when there are more. Of the failures beyond those nothing is known, not even
/// that one is unchecked.
fn best_of(checked: &[FindingStatus], failures: u64) -> (Option<FindingStatus>, bool) {
    let cut = checked.len() > MAX_STATES as usize;
    let unchecked = !cut && failures > checked.len() as u64;
    let read = checked.iter().take(MAX_STATES as usize).copied();
    let all = read.chain(unchecked.then_some(FindingStatus::Candidate));
    (all.max_by_key(|s| rank(*s)), cut)
}

fn seen_in(place: RunPlace) -> SeenIn {
    SeenIn {
        run_id: place.run_id,
        created_at: place.created_at,
    }
}

/// Where a page starts.
fn offset_of(cursor: Option<&str>) -> Result<u64> {
    match parse_cursor(cursor)?.unwrap_or(0) {
        n if n > MAX_LIST_OFFSET => {
            Err(ServiceError::InvalidRequest("`cursor` is not valid".into()))
        }
        n => Ok(n),
    }
}

/// Cuts the row that was asked for beyond the page, and says where the next page starts when it was there.
fn cut<T>(rows: &mut Vec<T>, offset: u64, limit: usize) -> Option<String> {
    let more = rows.len() > limit;
    rows.truncate(limit);
    let next = offset + limit as u64;
    (more && next <= MAX_LIST_OFFSET).then(|| next.to_string())
}

fn problem(row: ProblemRow, best: Option<FindingStatus>, states_cut: bool) -> Problem {
    Problem {
        first_seen: seen_in(row.first),
        last_seen: seen_in(row.last),
        target: row.target,
        problem: row.problem,
        told_apart: row.told_apart,
        runs: row.runs,
        trials: row.trials,
        runs_without_trials: row.runs_without_trials,
        runs_from_branch: row.runs_from_branch,
        failures: row.failures,
        best_state: best.map(FindingStatus::as_str),
        states_cut,
        guest: ProblemGuest { failed: row.name },
    }
}

type States = BTreeMap<String, FindingStatus>;

/// The failure with its state. Without a check it is a candidate.
fn example(id: String, states: &States) -> ExampleFailure {
    let state = states.get(&id).copied();
    ExampleFailure {
        state: state.unwrap_or(FindingStatus::Candidate).as_str(),
        id,
    }
}

impl Service {
    /// A page of the problems of one target, or of all. The first page looks at runs that nobody has looked at, until the time
    /// is up.
    pub fn problem_page(&self, q: &ProblemQuery, limits: EarlierLimits) -> Result<ProblemPage> {
        let target = q.target.as_deref().map(target_name).transpose()?;
        let target = target.as_deref();
        let offset = offset_of(q.cursor.as_deref())?;
        let limit = page_size(q.limit, DEFAULT_PAGE, MAX_PAGE);
        let can_keep = self.store.keeps_run_ways()?;
        let (kept, not_kept) = match can_keep && offset == 0 {
            true => self.look_at_runs(target, limits)?,
            false => (0, 0),
        };
        let mut rows = self
            .store
            .list_problems(target, RULES, offset, limit as u32 + 1)?;
        let next_cursor = cut(&mut rows, offset, limit);
        let count = self.store.count_problem_runs(target, RULES)?;
        Ok(ProblemPage {
            problems: self.with_states(rows)?,
            next_cursor,
            can_keep,
            looked_at: ProblemRuns {
                runs: count.runs,
                not_looked_at: count.not_looked_at,
                in_part: count.in_part,
                with_more: count.with_more,
                goes_on: can_keep && goes_on(count.not_looked_at, kept, not_kept),
            },
            guest_note: GUEST_NOTE,
        })
    }

    /// How many runs were looked at and kept, and how many could not be kept.
    fn look_at_runs(&self, target: Option<&str>, limits: EarlierLimits) -> Result<(usize, usize)> {
        let began = Instant::now();
        let (mut kept, mut not_kept) = (0, 0);
        for place in self.store.runs_without_problems(target, RULES, MAX_FILL)? {
            if began.elapsed() >= limits.fill {
                break;
            }
            let Some(run) = self.store.get_run(&place.run_id)? else {
                continue;
            };
            match self.looked_at(&run, limits.each)?.kept {
                true => kept += 1,
                false => not_kept += 1,
            }
        }
        Ok((kept, not_kept))
    }

    /// The state of each of these failures.
    fn states_of(&self, ids: &[String]) -> Result<States> {
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let mut out = States::new();
        for (id, checks) in self.store.list_checks_of_failures(&ids)? {
            let found = FindingStatus::parse(&finding_of(&checks)?.status);
            out.insert(id, found.unwrap_or(FindingStatus::Candidate));
        }
        Ok(out)
    }

    fn with_states(&self, rows: Vec<ProblemRow>) -> Result<Vec<Problem>> {
        let mut checked: Vec<Vec<String>> = Vec::with_capacity(rows.len());
        for r in &rows {
            let (target, problem) = (&r.target, &r.problem);
            let store = &self.store;
            checked.push(store.checked_failures_of_problem(
                target,
                problem,
                RULES,
                MAX_STATES + 1,
            )?);
        }
        let states = self.states_of(&checked.concat())?;
        let said = rows.into_iter().zip(checked).map(|(row, ids)| {
            let of = ids.iter().map(|id| states.get(id).copied());
            let of: Vec<_> = of.map(|s| s.unwrap_or(FindingStatus::Candidate)).collect();
            let (best, cut) = best_of(&of, row.failures);
            problem(row, best, cut)
        });
        Ok(said.collect())
    }

    /// The runs that have a problem, the newest first. None when no run that was looked at has it.
    pub fn problem_examples(
        &self,
        target: &str,
        problem: &str,
        cursor: Option<&str>,
        limit: Option<u32>,
    ) -> Result<Option<ProblemExamples>> {
        let target = target_name(target)?;
        let offset = offset_of(cursor)?;
        let limit = page_size(limit, DEFAULT_PAGE, MAX_PAGE);
        if !is_digest(problem) {
            return Ok(None);
        }
        let mut runs =
            self.store
                .problem_runs(&target, problem, RULES, offset, limit as u32 + 1)?;
        if runs.is_empty() && offset == 0 {
            return Ok(None);
        }
        let next_cursor = cut(&mut runs, offset, limit);
        Ok(Some(ProblemExamples {
            target,
            problem: problem.to_owned(),
            runs: self.examples(runs)?,
            next_cursor,
        }))
    }

    fn examples(&self, runs: Vec<ProblemRun>) -> Result<Vec<ProblemExample>> {
        let ids: Vec<&str> = runs.iter().map(|r| r.run.run_id.as_str()).collect();
        let configs = self.store.configs_of_runs(&ids)?;
        let failures: Vec<String> = runs.iter().flat_map(|r| r.failures.clone()).collect();
        let states = self.states_of(&failures)?;
        let said = runs.into_iter().map(|r| {
            let failures = r.failures.into_iter();
            ProblemExample {
                branch: configs.get(&r.run.run_id).and_then(|c| origin_of(c)),
                failures: failures.map(|id| example(id, &states)).collect(),
                run_id: r.run.run_id,
                created_at: r.run.created_at,
                state: r.state.as_str(),
                trials: r.trials,
                first_seq: r.first_seq,
            }
        });
        Ok(said.collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_nobody_checked_is_above_one_that_was_not_repeated() {
        use FindingStatus::*;
        let up = [
            NotReproducible,
            ControlFailed,
            Candidate,
            RerunRepeated,
            Confirmed,
            Verified,
        ];
        assert!(up.windows(2).all(|w| rank(w[0]) < rank(w[1])));
    }

    #[test]
    fn a_failure_is_called_unchecked_only_when_all_checked_ones_were_read() {
        use FindingStatus::*;
        assert_eq!(best_of(&[], 0), (None, false));
        assert_eq!(best_of(&[], 1), (Some(Candidate), false));
        assert_eq!(
            best_of(&[NotReproducible], 1),
            (Some(NotReproducible), false)
        );
        assert_eq!(best_of(&[NotReproducible], 2), (Some(Candidate), false));
        let many = vec![NotReproducible; MAX_STATES as usize + 1];
        assert_eq!(best_of(&many, 150), (Some(NotReproducible), true));
        // The one beyond those that are read is not.
        let mut last = many;
        *last.last_mut().unwrap() = Verified;
        assert_eq!(best_of(&last, 150), (Some(NotReproducible), true));
    }
}
