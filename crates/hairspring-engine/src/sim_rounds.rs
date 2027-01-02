//! The trials of a `Sim` target, for both kinds of run: one exploration round at one seed each, several at once when the target asks.
//!
//! The rounds of a run share its step budget, so what one may spend depends on all before it. A round that runs beside others does
//! not know that yet: it gets what is left of what has been judged, which is never too little, and is run again with the right number
//! when its turn comes and that is smaller. That happens at the end of the step budget only.
use crate::config::Budget;
use crate::erased::Erased;
use crate::in_order::in_order;
use crate::sim_backend::ROUND_STEPS;
use hairspring_core::explore::{branching, Config as ExploreConfig, Failure};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub(crate) struct Round {
    pub number: u64,
    pub seed: u64,
    /// The steps it was given: fewer than [`ROUND_STEPS`] when the run's budget was nearly spent.
    pub max_steps: u64,
    pub found: Option<Failure>,
    pub elapsed_ms: u64,
}

impl Round {
    /// What it took from the run's step budget.
    pub fn steps(&self) -> u64 {
        self.found
            .as_ref()
            .map_or(self.max_steps, |f| f.steps_executed)
    }
}

/// Runs rounds from `first_seed` up, `width` at once, and gives them to `take` in order, until it says `false` or the budget is spent.
/// The first always runs.
pub(crate) fn rounds(
    root: &Erased,
    first_seed: u64,
    budget: Budget,
    width: u32,
    mut take: impl FnMut(Round) -> bool,
) {
    let started = Instant::now();
    let wall = Duration::from_secs(budget.wall_secs);
    // Of the rounds judged so far.
    let spent = AtomicU64::new(0);
    let allowed = |spent: u64| {
        let left = budget.max_steps.saturating_sub(spent);
        ROUND_STEPS.min(left).max(1)
    };
    let run = |number: u64| {
        let spent = spent.load(Ordering::SeqCst);
        let over = spent >= budget.max_steps || started.elapsed() >= wall;
        (number == 0 || !over).then(|| round(root, first_seed, number, allowed(spent)))
    };
    in_order(width, budget.max_trials.max(1), run, |number, ran| {
        let before = spent.load(Ordering::SeqCst);
        let Some(mut ran) = ran.filter(|_| number == 0 || before < budget.max_steps) else {
            return false;
        };
        if ran.max_steps != allowed(before) {
            ran = round(root, first_seed, number, allowed(before));
        }
        spent.store(before + ran.steps(), Ordering::SeqCst);
        take(ran)
    });
}

fn round(root: &Erased, first_seed: u64, number: u64, max_steps: u64) -> Round {
    let seed = first_seed.wrapping_add(number);
    let started = Instant::now();
    let config = ExploreConfig {
        seed,
        max_steps,
        ..ExploreConfig::default()
    };
    Round {
        number,
        seed,
        max_steps,
        found: branching(root, &config),
        elapsed_ms: started.elapsed().as_millis() as u64,
    }
}
