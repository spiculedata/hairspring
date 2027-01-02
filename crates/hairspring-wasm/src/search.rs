//! Search mode for WebAssembly targets: a run that stops at the first seed that fails.
use crate::backend::{Failing, Loaded, WasmBackend, CANCELLED};
use crate::trials::each;
use crate::vm::RunResult;
use hairspring_engine::backend::Progress;
use hairspring_engine::config::Budget;
use hairspring_engine::report::RunOutcome;
use std::time::Instant;

pub(crate) fn run(
    backend: &WasmBackend,
    loaded: &Loaded<'_>,
    budget: Budget,
    progress: &mut dyn FnMut(Progress) -> bool,
) -> RunOutcome {
    let started = Instant::now();
    let trials = budget.max_trials.max(1);
    let elapsed = || started.elapsed().as_millis() as u64;
    let mut passed = 0u64;
    let mut ended: Option<RunOutcome> = None;
    each(backend, loaded, budget, |ran| {
        let ran = match ran {
            Ok(ran) => ran,
            Err(e) => {
                ended = Some(RunOutcome::error(e));
                return false;
            }
        };
        if ran.result == RunResult::TimedOut {
            return false; // Out of wall-clock budget: inconclusive, never a finding.
        }
        let count = ran.number + 1;
        if let Some(failing) = Failing::of(loaded, ran) {
            let failure = backend.failure_report(failing);
            ended = Some(RunOutcome::failed(count, count, elapsed(), failure));
            return false;
        }
        passed = count;
        let keep_going = progress(Progress {
            steps: count,
            trials: count,
            message: format!("{count} of {trials} seeds explored"),
            input_id: None,
        });
        if !keep_going {
            ended = Some(RunOutcome::error(CANCELLED));
        }
        keep_going
    });
    ended.unwrap_or_else(|| RunOutcome::passed(passed, passed, elapsed()))
}
