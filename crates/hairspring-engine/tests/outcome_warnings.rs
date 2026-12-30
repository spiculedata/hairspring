//! A warning stands beside a result: it is printed and kept in the JSON, whatever the status, and a run without one is
//! printed and serialised as it was before warnings existed.
use hairspring_engine::format::to_text;
use hairspring_engine::report::{FailureReport, RunOutcome, RunStatus};

const WARNING: &str = "In 2 of 3 trials the seed was never handed to the program";

fn failed() -> RunOutcome {
    RunOutcome::failed(
        1,
        1,
        5,
        FailureReport {
            target: "t".into(),
            backend: "dhyve".into(),
            message: "lost update".into(),
            original_len: 0,
            shrunk_len: 0,
            steps: Vec::new(),
            bundle: "seed=1\n".into(),
        },
    )
}

#[test]
fn a_run_with_no_warning_serialises_and_prints_as_it_always_did() {
    let outcome = RunOutcome::passed(3, 3, 9);
    assert!(outcome.warnings.is_empty());
    let json = serde_json::to_string(&outcome).unwrap();
    assert!(!json.contains("warnings"), "{json}");
    assert!(!to_text("t", &outcome).contains("warning"));
    let old: RunOutcome = serde_json::from_str(&json).unwrap();
    assert!(old.warnings.is_empty());
}

#[test]
fn a_finding_stays_a_finding_and_the_warning_is_beside_it_in_the_text_and_the_json() {
    let outcome = failed().with_warnings(vec![WARNING.to_string()]);
    assert_eq!(outcome.status, RunStatus::Failed);
    let text = to_text("t", &outcome);
    assert!(text.starts_with("FAILED  t"), "{text}");
    assert!(text.contains(&format!("warning: {WARNING}")), "{text}");
    let json = serde_json::to_value(&outcome).unwrap();
    assert_eq!(json["warnings"][0], WARNING);
    assert_eq!(json["status"], "failed");
    assert_eq!(json["failure"]["message"], "lost update");
}

#[test]
fn a_pass_with_a_warning_is_still_a_pass_and_says_the_warning() {
    let outcome = RunOutcome::passed(3, 3, 9).with_warnings(vec![WARNING.to_string()]);
    assert_eq!(outcome.status, RunStatus::Passed);
    let text = to_text("t", &outcome);
    assert!(text.starts_with("PASSED  t"), "{text}");
    assert!(text.contains(WARNING), "{text}");
}
