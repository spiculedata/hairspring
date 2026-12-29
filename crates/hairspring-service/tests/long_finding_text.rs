//! A real finding whose message is long is kept, cut to the limit with its confirmation text intact where the backend
//! built it so. The server's check of what a worker sends is not loosened.
use hairspring_core::bundle::Bundle;
use hairspring_engine::report::{FailureReport, RunOutcome};
use hairspring_engine::verdict::{judge, TrialFacts, Verdict};
use hairspring_props::{AssertKind, FailureReason, PropertyFailure};
use hairspring_service::sanitize::outcome;

fn report(message: String) -> RunOutcome {
    let failure = FailureReport {
        target: "svc".into(),
        backend: "hermit".into(),
        message,
        original_len: 0,
        shrunk_len: 0,
        steps: vec![],
        bundle: Bundle::new(1, "t", vec![]).with_target("svc").encode(),
    };
    RunOutcome::failed(1, 1, 1, failure)
}

#[test]
fn a_long_message_is_refused_as_sent_and_kept_once_fitted() {
    let long = report("é".repeat(900));
    assert!(outcome(&long, "svc").is_err());
    let kept = outcome(&long.with_texts_fitted(), "svc").expect("a real finding is kept");
    assert!(kept.failure.unwrap().message.ends_with("..."));
}

#[test]
fn every_further_finding_is_fitted_too() {
    let mut run = report("short".into());
    run.more_failures = vec![report("x".repeat(900)).failure.unwrap()];
    assert!(outcome(&run, "svc").is_err());
    assert!(outcome(&run.with_texts_fitted(), "svc").is_ok());
}

#[test]
fn a_marker_reason_of_600_characters_is_kept_as_a_finding() {
    let facts = TrialFacts {
        exit_code: Some(1),
        marker_line: Some(format!("HAIRSPRING_VIOLATION: {}", "x".repeat(600))),
        ..TrialFacts::default()
    };
    let Verdict::Violation(message) = judge(&facts) else {
        panic!("not a violation");
    };
    outcome(&report(message).with_texts_fitted(), "svc").expect("a real violation is kept");
}

#[test]
fn three_long_property_messages_are_kept_as_a_finding() {
    let failure = |id: &str| PropertyFailure {
        id: id.into(),
        kind: AssertKind::Always,
        reason: FailureReason::AlwaysFalse,
        msg: "m".repeat(150),
        loc: None,
        count: 1,
        witness: None,
        dropped: None,
    };
    let facts = TrialFacts {
        exit_code: Some(1),
        property_failures: vec![failure("a.b"), failure("c.d"), failure("e.f")],
        ..TrialFacts::default()
    };
    let Verdict::Violation(message) = judge(&facts) else {
        panic!("not a violation");
    };
    outcome(&report(message).with_texts_fitted(), "svc").expect("a real violation is kept");
}

fn with_step(label: String, state: String) -> RunOutcome {
    let mut run = report("short".into());
    let step = hairspring_engine::report::Step {
        index: 0,
        action_id: "1".into(),
        label,
        state,
    };
    run.failure.as_mut().unwrap().steps = vec![step.clone()];
    run.more_failures = vec![FailureReport {
        steps: vec![step],
        ..run.failure.clone().unwrap()
    }];
    run
}

#[test]
fn the_figures_the_program_cuts_to_are_the_servers_own() {
    use hairspring_engine::report::{MAX_STEP_LABEL_CHARS, MAX_STEP_STATE_CHARS};
    assert_eq!(
        MAX_STEP_LABEL_CHARS,
        hairspring_service::sanitize::MAX_LABEL_CHARS
    );
    assert_eq!(
        MAX_STEP_STATE_CHARS,
        hairspring_service::sanitize::MAX_STATE_CHARS
    );
}

#[test]
fn a_big_state_or_label_is_refused_as_sent_and_kept_once_fitted() {
    let run = with_step("é".repeat(600), "𝄞\n".repeat(3000));
    assert!(outcome(&run, "svc").is_err());
    let kept = outcome(&run.with_texts_fitted(), "svc").expect("a real finding is kept");
    let steps = kept.failure.unwrap().steps;
    assert!(steps[0].label.ends_with("...") && steps[0].state.ends_with("..."));
    assert!(steps[0].state.contains('\n'));
    let further = &kept.more_failures[0].steps[0];
    assert!(further.label.chars().count() <= 500 && further.state.chars().count() <= 4000);
}

#[test]
fn a_label_and_state_that_fit_are_left_alone() {
    let run = with_step("a".repeat(500), "b".repeat(4000));
    let fitted = run.clone().with_texts_fitted();
    assert_eq!(fitted.failure, run.failure);
}
