//! Validation and sanitising of results that come back from workers. A worker is a
//! separate (possibly remote, possibly compromised) process, and its text is later shown
//! to people and to AI agents, so every field is bounded and stripped of control characters.
use crate::{ServiceError, MAX_BUNDLE_BYTES};
use hairspring_core::bundle::Bundle;
use hairspring_engine::branch::{is_input_id, BranchReceipt, SavedPoint, MAX_BRANCH_LEVELS};
use hairspring_engine::report::{FailureReport, ReplayOutcome, RunOutcome, RunStatus, Step};
use hairspring_engine::sweep::MAX_FAILURE_ROWS;

pub const MAX_STEPS: usize = 1000;
pub const MAX_LABEL_CHARS: usize = 500;
pub const MAX_STATE_CHARS: usize = 4000;
pub const MAX_MESSAGE_CHARS: usize = 500;
pub const MAX_ACTION_ID_CHARS: usize = 64;
pub const MAX_WARNINGS: usize = 20;
/// An environment warning names every changed field, so it is longer than a step label.
pub const MAX_WARNING_CHARS: usize = 2000;

fn invalid(what: &str) -> ServiceError {
    ServiceError::InvalidRequest(what.to_string())
}

fn bounded(text: &str, max: usize, field: &str) -> Result<(), ServiceError> {
    if text.chars().count() > max {
        return Err(invalid(&format!("{field} exceeds {max} characters")));
    }
    Ok(())
}

/// Single-line text: every control character (including newlines) becomes a space.
fn single_line(text: &str) -> String {
    text.chars()
        .map(|c| {
            if hairspring_core::environment::is_unsafe_display_char(c) {
                ' '
            } else {
                c
            }
        })
        .collect()
}

/// Ends a [`public_text`] that was cut, so a reader can tell it is not the whole text.
pub const CUT_MARKER: &str = "...";

/// An error message that is safe to show a caller: one line, no control or bidirectional characters, and at most
/// [`MAX_MESSAGE_CHARS`] characters. A longer text is cut on a character boundary and ends in [`CUT_MARKER`].
pub fn public_text(text: &str) -> String {
    let line = single_line(text);
    if line.chars().count() <= MAX_MESSAGE_CHARS {
        return line;
    }
    let kept: String = line
        .chars()
        .take(MAX_MESSAGE_CHARS - CUT_MARKER.len())
        .collect();
    format!("{kept}{CUT_MARKER}")
}

/// The longest id of a run's input that is kept (see [`input_id`]).
pub const MAX_INPUT_ID_CHARS: usize = 64;

/// The id a backend gives the input of its run, if it is one short plain word: ASCII letters, digits and `-_.:`. Anything
/// else is left out, not refused: what a run says about itself never ends it.
pub fn input_id(text: &str) -> Option<&str> {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':');
    (!text.is_empty() && text.len() <= MAX_INPUT_ID_CHARS && text.chars().all(plain))
        .then_some(text)
}

/// Multi-line text: newlines and tabs survive, other control characters become spaces.
fn multi_line(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() && !matches!(c, '\n' | '\t') {
                ' '
            } else {
                c
            }
        })
        .collect()
}

/// Replay output comes from running target code, so it is cut to size and stripped of control characters
/// (rather than rejected) before anyone or any agent reads it.
pub fn replay_steps(out: ReplayOutcome) -> ReplayOutcome {
    let steps = out
        .steps
        .into_iter()
        .take(MAX_STEPS)
        .map(|s| Step {
            index: s.index,
            action_id: single_line(&s.action_id)
                .chars()
                .take(MAX_ACTION_ID_CHARS)
                .collect(),
            label: single_line(&s.label)
                .chars()
                .take(MAX_LABEL_CHARS)
                .collect(),
            state: multi_line(&s.state).chars().take(MAX_STATE_CHARS).collect(),
        })
        .collect();
    let warnings = out
        .warnings
        .iter()
        .take(MAX_WARNINGS)
        .map(|w| single_line(w).chars().take(MAX_WARNING_CHARS).collect())
        .collect();
    let line = |w: String| single_line(&w).chars().take(MAX_WARNING_CHARS).collect();
    ReplayOutcome {
        reproduced: out.reproduced,
        steps,
        warnings,
        environment_changed: out.environment_changed,
        ran: out.ran,
        inconclusive: out.inconclusive.map(line),
        other_failure: out.other_failure.map(line),
    }
}

fn clean_step(step: &Step) -> Result<Step, ServiceError> {
    bounded(&step.label, MAX_LABEL_CHARS, "step label")?;
    bounded(&step.state, MAX_STATE_CHARS, "step state")?;
    bounded(&step.action_id, MAX_ACTION_ID_CHARS, "step action id")?;
    Ok(Step {
        index: step.index,
        action_id: single_line(&step.action_id),
        label: single_line(&step.label),
        state: multi_line(&step.state),
    })
}

/// A failure handed over while its run goes on, cleaned as one in an outcome is.
pub(crate) fn failure(f: &FailureReport, run_target: &str) -> Result<FailureReport, ServiceError> {
    clean_failure(f, run_target)
}

fn clean_failure(f: &FailureReport, run_target: &str) -> Result<FailureReport, ServiceError> {
    if f.target != run_target {
        return Err(invalid("failure target does not match the run's target"));
    }
    if f.steps.len() > MAX_STEPS {
        return Err(invalid(&format!(
            "a failure may have at most {MAX_STEPS} steps"
        )));
    }
    if f.bundle.len() > MAX_BUNDLE_BYTES {
        return Err(invalid("bundle is too large"));
    }
    let bundle =
        Bundle::decode(&f.bundle).map_err(|e| invalid(&format!("bundle is not valid: {e}")))?;
    // A confirmation reruns the bundle's own target, so a failure stored under one target with another's bundle would
    // have its checks recorded against a target they never ran.
    if bundle.target != f.target {
        return Err(invalid(
            "failure bundle's target does not match the failure's target",
        ));
    }
    bounded(&f.message, MAX_MESSAGE_CHARS, "failure message")?;
    bounded(&f.backend, MAX_ACTION_ID_CHARS, "backend name")?;
    let steps = f
        .steps
        .iter()
        .map(clean_step)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(FailureReport {
        target: f.target.clone(),
        backend: single_line(&f.backend),
        message: single_line(&f.message),
        original_len: f.original_len,
        shrunk_len: f.shrunk_len,
        steps,
        bundle: f.bundle.clone(),
    })
}

fn seed_of(failure: &FailureReport) -> Result<u64, ServiceError> {
    Bundle::decode(&failure.bundle)
        .map(|b| crate::confirm_claims::seed_of(&b))
        .map_err(|e| invalid(&format!("bundle is not valid: {e}")))
}

/// Checks the further failures of a result (see [`RunOutcome::more_failures`]): there are none unless the run is a
/// sweep and has a first failure, their seeds rise strictly from the first failure's, and the bundles of all of them
/// fit in one request. An outcome with none always fits.
pub fn check_more_failures(outcome: &RunOutcome, is_sweep: bool) -> Result<(), ServiceError> {
    if outcome.more_failures.is_empty() {
        return Ok(());
    }
    let Some(first) = &outcome.failure else {
        return Err(invalid("further failures need a first failure"));
    };
    if !is_sweep {
        return Err(invalid("only a sweep reports further failures"));
    }
    let mut last = seed_of(first)?;
    for f in &outcome.more_failures {
        let seed = seed_of(f)?;
        if seed <= last {
            return Err(invalid(
                "further failures must have distinct seeds, rising after the first failure's",
            ));
        }
        last = seed;
    }
    let total: usize = outcome
        .failure
        .iter()
        .chain(&outcome.more_failures)
        .map(|f| f.bundle.len())
        .sum();
    if total > crate::MAX_RUN_BUNDLE_BYTES {
        return Err(invalid(&format!(
            "the bundles of one run's failures total more than {} bytes",
            crate::MAX_RUN_BUNDLE_BYTES
        )));
    }
    Ok(())
}

/// What a worker says of the save its seeds started from, or `None` when it is not in the form such a record has. The
/// lines of a repeated trial are never part of a stored result.
pub fn saved_point(point: &SavedPoint) -> Option<SavedPoint> {
    let whole_id = point.input_id.len() == MAX_INPUT_ID_CHARS && is_input_id(&point.input_id);
    let receipt_ok = point.branch.as_ref().is_none_or(|b| {
        input_id(&b.run_id).is_some()
            && (1..=MAX_BRANCH_LEVELS).contains(&b.steps.len())
            && b.steps.iter().all(|s| {
                s.behaviour.len() <= MAX_INPUT_ID_CHARS
                    && s.behaviour.bytes().all(|c| c.is_ascii_alphanumeric())
            })
    });
    (whole_id && receipt_ok).then(|| SavedPoint {
        branch: point.branch.as_ref().map(|b| BranchReceipt {
            line: b.line.as_deref().map(public_text),
            ..b.clone()
        }),
        lines: Vec::new(),
        answer: None,
        ..point.clone()
    })
}

/// Returns a bounded, sanitised copy of `outcome`, or an error if it breaks the limits.
pub fn outcome(outcome: &RunOutcome, run_target: &str) -> Result<RunOutcome, ServiceError> {
    if outcome.inconclusive > outcome.trials || outcome.distinct_schedules > outcome.trials {
        return Err(ServiceError::InvalidRequest(
            "inconclusive trials and distinct schedules cannot exceed the number of trials"
                .to_string(),
        ));
    }
    // A sweep's own summary is not read (the server counts the rows it holds), but a worker that sends one that
    // contradicts itself or its own trial count is sending data that cannot be right, so the result is refused.
    if let Some(s) = &outcome.sweep {
        if !s.is_consistent() || s.trials != outcome.trials {
            return Err(invalid(
                "the sweep summary contradicts itself or the number of trials",
            ));
        }
    }
    // No failure was found is what an inconclusive run says; a failure beside it contradicts it.
    if outcome.status == RunStatus::Inconclusive && outcome.failure.is_some() {
        return Err(invalid("an inconclusive run cannot carry a failure"));
    }
    if let Some(e) = &outcome.error {
        bounded(e, MAX_MESSAGE_CHARS, "error text")?;
    }
    if outcome.warnings.len() > MAX_WARNINGS {
        return Err(invalid(&format!(
            "a run may carry at most {MAX_WARNINGS} warnings"
        )));
    }
    for w in &outcome.warnings {
        bounded(w, MAX_WARNING_CHARS, "warning text")?;
    }
    let failure = outcome
        .failure
        .as_ref()
        .map(|f| clean_failure(f, run_target))
        .transpose()?;
    if outcome.more_failures.len() >= MAX_FAILURE_ROWS {
        return Err(invalid(&format!(
            "a run may report at most {MAX_FAILURE_ROWS} failures"
        )));
    }
    let more_failures = outcome
        .more_failures
        .iter()
        .map(|f| clean_failure(f, run_target))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(RunOutcome {
        error: outcome.error.as_deref().map(single_line),
        warnings: outcome.warnings.iter().map(|w| single_line(w)).collect(),
        failure,
        more_failures,
        // Derived from the status, as the stored flag is: a worker's own claim is not read.
        stopped_at_first_failure: outcome.status == RunStatus::Failed,
        // A worker's own property statistics are never read: the server folds the per-trial digests it stored.
        // Trial records arrive through their own checked path, not inside an outcome.
        trial_log: Vec::new(),
        // The server's own summary is counted from the stored rows when a run is read.
        sweep: None,
        // The server works the seed coverage out from the rows it holds, as it does the summary.
        coverage: None,
        saved_point: outcome.saved_point.as_ref().and_then(saved_point),
        ..outcome.clone().without_properties()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_text_is_unchanged_apart_from_unsafe_characters() {
        assert_eq!(
            public_text("unknown target `nope`"),
            "unknown target `nope`"
        );
        assert_eq!(public_text("a\nb\u{202E}c"), "a b c");
        let exact = "x".repeat(MAX_MESSAGE_CHARS);
        assert_eq!(public_text(&exact), exact);
    }

    #[test]
    fn a_saved_point_that_is_not_in_its_form_is_not_kept() {
        use hairspring_engine::branch::ReachedStep;
        let good = SavedPoint {
            input_id: "ab".repeat(32),
            save_count: 9,
            branch: Some(BranchReceipt {
                run_id: "run_0123".into(),
                trial: 0,
                checked: true,
                same_devices: true,
                steps: vec![ReachedStep {
                    seed: 1,
                    branches: 5,
                    behaviour: "b1".into(),
                }],
                line: Some("a\nb".into()),
            }),
            lines: vec![],
            answer: None,
        };
        let kept = saved_point(&good).unwrap();
        assert_eq!(kept.branch.unwrap().line.as_deref(), Some("a b"));
        let without = |change: fn(&mut BranchReceipt)| {
            let mut bad = good.clone();
            change(bad.branch.as_mut().unwrap());
            saved_point(&bad)
        };
        assert_eq!(without(|b| b.run_id = "run 1\u{202e}".into()), None);
        assert_eq!(without(|b| b.run_id = String::new()), None);
        assert_eq!(without(|b| b.steps.clear()), None);
        assert_eq!(without(|b| b.steps[0].behaviour = "b 1".into()), None);
        let short = SavedPoint {
            input_id: "abab".into(),
            ..good.clone()
        };
        assert_eq!(saved_point(&short), None);
    }

    #[test]
    fn long_text_is_cut_on_a_character_boundary_and_says_so() {
        // Multi-byte characters across the cut point must not be split.
        for long in [
            "x".repeat(5000),
            "é".repeat(5000),
            "𝄞".repeat(MAX_MESSAGE_CHARS + 1),
        ] {
            let cut = public_text(&long);
            assert_eq!(cut.chars().count(), MAX_MESSAGE_CHARS, "{cut}");
            assert!(cut.ends_with(CUT_MARKER), "{cut}");
            let first = long.chars().next().unwrap();
            assert!(cut.trim_end_matches(CUT_MARKER).chars().all(|c| c == first));
        }
    }

    #[test]
    fn cutting_twice_changes_nothing() {
        let once = public_text(&"y".repeat(5000));
        assert_eq!(public_text(&once), once);
    }

    #[test]
    fn warnings_of_an_outcome_are_bounded_and_kept_to_one_line() {
        let with = |warnings: Vec<String>| {
            outcome(&RunOutcome::passed(1, 1, 0).with_warnings(warnings), "t")
        };
        let clean = with(vec!["a\nb".to_string()]).unwrap();
        assert_eq!(clean.warnings, vec!["a b".to_string()]);
        assert!(with(vec!["w".to_string(); MAX_WARNINGS + 1]).is_err());
        assert!(with(vec!["x".repeat(MAX_WARNING_CHARS + 1)]).is_err());
    }
}
