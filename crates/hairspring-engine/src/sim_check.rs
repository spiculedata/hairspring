//! The exhaustive check of a simulation target: every reachable state within stated limits, or an honest "nothing
//! concluded". See `hairspring_core::check` for the algorithm and what it can and cannot say.
use crate::engine::Engine;
use crate::erased::Erased;
use crate::report::{FailureReport, Step};
use crate::sim_backend::trace;
use crate::EngineError;
use hairspring_core::bundle::Bundle;
use hairspring_core::check::{check, CheckError, CheckResult, Limits, Verdict};
use hairspring_core::point::BackendKind;
use serde::Serialize;

const BUILD: &str = env!("CARGO_PKG_VERSION");
const MODEL_NOTE: &str = "This is about the model, not the real program.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    /// Every reachable state was visited and none violates.
    NoViolation,
    /// A violating state is reachable; the failure holds a shortest trace.
    Violation,
    /// A limit was reached; nothing is concluded.
    StateLimit,
    /// A limit was reached; nothing is concluded.
    DepthLimit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckReport {
    pub target: String,
    pub status: CheckStatus,
    pub max_states: usize,
    pub max_depth: usize,
    /// Distinct states kept, by exact state key (the violating state is counted when there is one).
    pub states: usize,
    /// Deepest level reached.
    pub depth: usize,
    pub transitions: u64,
    /// Whether every state also had its text compared, so a field missing from the key was looked for in the text as
    /// well as in the enabled actions. False means the key was only partly checked.
    pub key_checked_with_text: bool,
    /// The sentence to show a person: what was and was not established.
    pub summary: String,
    pub failure: Option<FailureReport>,
}

impl CheckReport {
    /// The report as plain text: the limits, the verdict, and for a violation the trace.
    pub fn to_text(&self) -> String {
        let mut out = format!(
            "hairspring check: {} (limits: max states {}, max depth {})\n{}\n",
            self.target, self.max_states, self.max_depth, self.summary
        );
        if let Some(f) = &self.failure {
            for s in &f.steps {
                out.push_str(&format!("  {:>3}. {}\n", s.index + 1, s.label));
            }
        }
        out
    }
}

fn summary(status: CheckStatus, r: &CheckResult, limits: &Limits, text_checked: bool) -> String {
    let counts = format!(
        "{} states as told apart by the model's state key, deepest level {}, {} transitions",
        r.states, r.depth, r.transitions
    );
    let partly = if text_checked {
        ""
    } else {
        " The key was only partly checked: the model gave no state text, or its text did not tell apart states with different keys, so a field missing from the key shows only if it changes the enabled actions."
    };
    match status {
        CheckStatus::NoViolation => format!(
            "NO VIOLATION within these limits: every reachable state was visited ({counts}). {MODEL_NOTE}{partly}"
        ),
        CheckStatus::Violation => {
            let past = if r.depth > limits.max_depth || r.states > limits.max_states {
                " The violating state is one step or one state past a limit: it was reached from the last state or level the limits allowed."
            } else {
                ""
            };
            format!(
                "VIOLATION within these limits: a shortest trace has {} steps ({counts}, the violating state included).{past} {MODEL_NOTE}",
                r.depth
            )
        }
        CheckStatus::StateLimit => format!(
            "NOTHING CONCLUDED within these limits: the state limit ({}) was reached with more states still to visit \
             ({counts}). This is not a pass; raise --max-states or bound the model. {MODEL_NOTE}",
            limits.max_states
        ),
        CheckStatus::DepthLimit => format!(
            "NOTHING CONCLUDED within these limits: the depth limit ({}) cut off states that were not visited \
             ({counts}). This is not a pass; raise --max-depth or bound the model. {MODEL_NOTE}",
            limits.max_depth
        ),
    }
}

fn failure(
    root: &Erased,
    target: &str,
    path: &[hairspring_core::ActionId],
) -> Result<FailureReport, EngineError> {
    let steps: Vec<Step> = trace(root, path)?;
    // Breadth-first made this path a shortest one, so it is not shrunk further.
    let bundle = Bundle::new(0, BUILD, path.to_vec())
        .with_target(target.to_string())
        .with_backend(BackendKind::Sim.as_str());
    Ok(FailureReport {
        target: target.to_string(),
        backend: BackendKind::Sim.as_str().to_string(),
        message: format!(
            "invariant violated; shortest trace has {} steps",
            path.len()
        ),
        original_len: path.len(),
        shrunk_len: path.len(),
        steps,
        bundle: bundle.encode(),
    })
}

/// Runs the check on `root`. A target that gives no state key is refused with an `InvalidRequest`.
pub fn check_root(root: &Erased, target: &str, limits: Limits) -> Result<CheckReport, EngineError> {
    let result = check(root, &limits).map_err(|e| match e {
        CheckError::NoStateKey => EngineError::InvalidRequest(
            "this target does not provide an exact state key (`Sim::state_key`), so it cannot be checked exhaustively"
                .to_string(),
        ),
        CheckError::NoStateBudget => {
            EngineError::InvalidRequest("the state limit must be at least 1".to_string())
        }
        CheckError::DuplicateActionId { id, depth } => EngineError::InvalidRequest(format!(
            "two actions enabled at once, at depth {depth}, share the action id {id:016x}; one of them could never be \
             explored or replayed, so nothing is concluded. Make `action_id` give each enabled action its own id"
        )),
        CheckError::UnstableEnabled { depth } => EngineError::InvalidRequest(format!(
            "`enabled` gave different actions for the same state at depth {depth}, so the model is not deterministic and nothing is concluded"
        )),
        CheckError::InexactKey {
            differs,
            first,
            second,
        } => EngineError::InvalidRequest(format!(
            "`state_key` is not exact: two states with the same key differ in their {differs}, so nothing is concluded. \
             First: {first}. Second: {second}. Add the field that tells them apart to the key"
        )),
    })?;
    let (status, failure) = match &result.verdict {
        Verdict::NoViolation => (CheckStatus::NoViolation, None),
        Verdict::StateLimit => (CheckStatus::StateLimit, None),
        Verdict::DepthLimit => (CheckStatus::DepthLimit, None),
        Verdict::Violation { path } => (CheckStatus::Violation, Some(failure(root, target, path)?)),
    };
    Ok(CheckReport {
        target: target.to_string(),
        status,
        max_states: limits.max_states,
        max_depth: limits.max_depth,
        states: result.states,
        depth: result.depth,
        transitions: result.transitions,
        key_checked_with_text: result.text_checked,
        summary: summary(status, &result, &limits, result.text_checked),
        failure,
    })
}

impl Engine {
    /// Checks the simulation target `target` exhaustively within `limits`.
    pub fn check(&self, target: &str, limits: Limits) -> Result<CheckReport, EngineError> {
        let spec = self
            .config()
            .targets
            .get(target)
            .ok_or_else(|| EngineError::UnknownTarget(target.to_string()))?;
        let crate::config::TargetKind::Sim { sim, .. } = &spec.kind else {
            return Err(EngineError::InvalidRequest(
                "`check` works on simulation targets only".to_string(),
            ));
        };
        // A panic in the model's own code, its factory included, must never look like a result: it is an error and
        // nothing is concluded.
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let root = self
                .registry()
                .instantiate(sim)
                .ok_or_else(|| EngineError::UnknownTarget(sim.clone()))?;
            check_root(&root, target, limits)
        }))
        .unwrap_or_else(|_| {
            Err(EngineError::Backend(
                "the model panicked while it was being checked, so nothing is concluded"
                    .to_string(),
            ))
        })
    }
}
