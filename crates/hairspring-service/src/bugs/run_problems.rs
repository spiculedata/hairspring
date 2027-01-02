//! What one run adds to the list of its target's problems: each thing its trials failed with, and the stored failures that show it.
//!
//! A way of failing of one run is what failed together in it. Over many runs the same property fails now alone and now with
//! others, so the list goes by each thing that failed, and a trial in which two properties failed counts for both.
use super::signs::problem_of;
use super::view::{shown, sign_text};
use crate::confirm_claims::seed_of;
use crate::{Result, Service};
use hairspring_core::bundle::Bundle;
use hairspring_core::point::address::BackendKind;
use hairspring_engine::triage::{
    ways, FailedTrial, FailingLines, PassingLines, Printed, Sign, Way,
};
use hairspring_store::{FailureRecord, RunProblem, RunRecord};
use std::cmp::Reverse;
use std::collections::BTreeMap;

/// Most problems kept of one run: those with the most trials.
const MAX_RUN_PROBLEMS: usize = 200;

#[derive(Debug, Clone, Default)]
pub(super) struct RunProblems {
    pub kept: Vec<RunProblem>,
    pub left_out: u64,
}

type ById = BTreeMap<String, RunProblem>;

fn name(sign: &Sign, told_apart: bool) -> String {
    match sign.exit() {
        Some(reason) if !told_apart => shown(reason),
        _ => sign_text(sign),
    }
}

fn entry<'a>(all: &'a mut ById, sign: &Sign) -> &'a mut RunProblem {
    let (id, told_apart) = problem_of(sign);
    all.entry(id.clone()).or_insert_with(|| RunProblem {
        problem: id,
        name: name(sign, told_apart),
        told_apart,
        trials: 0,
        first_seq: None,
        failures: Vec::new(),
    })
}

fn of_trials(ways: &[Way], failed: &[FailedTrial]) -> ById {
    let mut all = ById::new();
    for way in ways {
        let first = way.members.iter().map(|i| failed[*i].seq).min();
        for sign in &way.signs {
            let p = entry(&mut all, sign);
            p.trials += way.members.len() as u64;
            p.first_seq = p.first_seq.into_iter().chain(first).min();
        }
    }
    all
}

/// What a failure's message says of the program. The Hermit backend writes the seed before it and a count of reruns after it, as
/// in `property violated at sched-seed 3 (WHAT); ...`; no other backend does, so there such a text is the program's own.
fn what_failed<'a>(message: &'a str, backend: &str) -> &'a str {
    let framed = || {
        let leads = ["property violated", "deadlock"];
        let rest = leads.iter().find_map(|l| message.strip_prefix(l))?;
        let (seed, rest) = rest.strip_prefix(" at sched-seed ")?.split_once(" (")?;
        let (what, _) = rest.rsplit_once("); reproduced ")?;
        seed.bytes().all(|b| b.is_ascii_digit()).then_some(what)
    };
    let writes_it = backend == BackendKind::Hermit.as_str();
    writes_it.then(framed).flatten().unwrap_or(message)
}

/// A failure that no stored trial shows, by its message alone.
fn by_message(failure: &FailureRecord, backend: &str) -> Vec<Way> {
    let only = FailedTrial {
        seq: 0,
        seed: 0,
        properties: Vec::new(),
        reason: what_failed(&failure.message, backend).to_owned(),
        printed: Printed::Missing,
        output_cut: false,
    };
    ways(&[only], &FailingLines::default(), &PassingLines::default())
}

impl Service {
    pub(super) fn problems_of(
        &self,
        run: &RunRecord,
        ways: &[Way],
        failed: &[FailedTrial],
    ) -> Result<RunProblems> {
        let mut all = of_trials(ways, failed);
        for failure in self.store.list_failures(&run.id)? {
            let seed = match failed.is_empty() {
                true => None,
                false => self.seed_of_bundle(&failure.bundle_hash)?,
            };
            let shows = |w: &&Way| w.members.iter().any(|i| Some(failed[*i].seed) == seed);
            let mut of: Vec<&Way> = ways.iter().filter(shows).collect();
            let alone = match of.is_empty() {
                true => by_message(&failure, &run.backend),
                false => Vec::new(),
            };
            of.extend(&alone);
            for sign in of.iter().flat_map(|w| &w.signs) {
                let p = entry(&mut all, sign);
                if !p.failures.contains(&failure.id) {
                    p.failures.push(failure.id.clone());
                }
            }
        }
        let mut kept: Vec<RunProblem> = all.into_values().collect();
        kept.sort_by_key(|p| Reverse(p.trials));
        let left_out = kept.len().saturating_sub(MAX_RUN_PROBLEMS) as u64;
        kept.truncate(MAX_RUN_PROBLEMS);
        Ok(RunProblems { kept, left_out })
    }

    /// The seed of a stored failure. None when its bundle is gone or cannot be read.
    fn seed_of_bundle(&self, hash: &str) -> Result<Option<u64>> {
        let bundle = self.get_bundle(hash)?;
        let bundle = bundle.and_then(|text| Bundle::decode(&text).ok());
        Ok(bundle.map(|b| seed_of(&b)))
    }
}
