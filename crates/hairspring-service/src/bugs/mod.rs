//! A run's failures put together by what failed. Experimental.
//!
//! It reads the rows and the output a run has stored so far, so it works for every backend and while the run goes on, as far
//! as rows are stored by then. It changes nothing: no verdict, no stored failure.
//!
//! What it can tell depends on what was kept. Most passing trials keep no output, and a passing trial of a `sim` target never
//! does, so the answer always says how many outputs were read. A line called new is one that no passing trial **that was read** printed.
mod again;
mod alike;
mod earlier;
mod earlier_view;
mod filled;
mod kept;
mod output;
mod problems;
mod problems_view;
mod run_problems;
mod seeds;
mod signs;
mod view;
mod watch;

use crate::view::GUEST_NOTE;
use crate::{Result, Service};
use hairspring_engine::engine::Engine;
use hairspring_store::RunState;
use std::time::Duration;

pub use again::Again;
use again::RunAsked;
pub(crate) use alike::is_apart;
pub use earlier::{EarlierLimits, NOT_EARLIER};
pub use earlier_view::{
    Alike, EarlierGuest, EarlierRunView, EarlierRuns, EarlierWays, FirstRun, NotSeen, NotSeenGuest,
    WayMark,
};
pub use problems_view::{
    ExampleFailure, Problem, ProblemExample, ProblemExamples, ProblemGuest, ProblemPage,
    ProblemQuery, ProblemRuns, SeenIn,
};
pub use view::{
    BugGroup, BugLine, GuestBug, OutputsRead, RunBugs, MAX_GROUP_SEEDS, MAX_GROUP_SIGNS,
};
pub use watch::BugWatch;

/// How much one answer may read, and for how long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BugLimits {
    pub passing_bytes: u64,
    pub failing_bytes: u64,
    /// After this long no more trials are read, and the answer is about those that were.
    pub time: Duration,
}

impl Default for BugLimits {
    fn default() -> Self {
        const EACH: u64 = 32 * 1024 * 1024;
        BugLimits {
            passing_bytes: EACH,
            failing_bytes: EACH,
            time: Duration::from_secs(10),
        }
    }
}

impl Service {
    /// The failures a run has stored so far, by what failed. `None` for an unknown run. `engine` knows the run's target as it is
    /// now, which decides the command that runs a seed again.
    pub fn run_bugs(
        &self,
        engine: &Engine,
        run_id: &str,
        limits: BugLimits,
    ) -> Result<Option<RunBugs>> {
        let Some(run) = self.store.get_run(run_id)? else {
            return Ok(None);
        };
        let mut watch = BugWatch::new(limits);
        watch.follow(self, run_id)?;
        // A search on a simulation, and a worker that sent no rows, leave a failure and no trial.
        let failures_without_trials = match watch.trials() {
            0 => self.store.list_failures(run_id)?.len() as u64,
            _ => 0,
        };
        let finished = run.state.is_terminal();
        let mut limits = watch.limits_reached();
        if finished && run.ingest_incomplete {
            limits.push("trials_not_sent");
        }
        let now = engine.config().targets.get(&run.target);
        let again = Again::of(now, &RunAsked::read(&run.config_json));
        let (ways, groups) = watch.groups(&run.target, &again);
        let nothing_to_show = run.state == RunState::Failed && watch.failing().trials == 0;
        Ok(Some(RunBugs {
            run_id: run.id,
            target: run.target,
            state: run.state.as_str(),
            finished,
            trials: watch.trials(),
            no_answer: watch.no_answer(),
            failures_without_trials,
            whole: limits.is_empty() && !nothing_to_show,
            limits,
            passing: watch.passing().clone(),
            failing: watch.failing().clone(),
            can_compare: watch.can_compare(),
            ways,
            groups,
            no_command: again.no_command(),
            guest_note: GUEST_NOTE,
        }))
    }
}
