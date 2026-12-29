//! A backend's error text that is longer than the server accepts is cut by the program that reports it, with a mark at the
//! end. The server's own check of what a worker sends is as strict as ever.
use hairspring_engine::report::{RunOutcome, RunStatus};
use hairspring_service::sanitize::{outcome, MAX_MESSAGE_CHARS};

#[test]
fn a_long_error_from_a_backend_is_cut_with_a_mark_and_accepted() {
    // Multi-byte characters, so a cut by bytes would split one.
    let reason = format!("the device is not usable: {}", "é".repeat(900));
    let reported = RunOutcome::error(reason.clone());
    let text = reported.error.clone().unwrap();
    assert_eq!(text.chars().count(), MAX_MESSAGE_CHARS);
    assert!(text.starts_with("the device is not usable: éé") && text.ends_with("..."));
    let kept = outcome(&reported, "svc").expect("the cut text passes the server's check");
    assert_eq!(kept.status, RunStatus::Error);
}

#[test]
fn an_outcome_built_by_hand_is_cut_by_with_texts_fitted() {
    let long = RunOutcome {
        error: Some("x".repeat(MAX_MESSAGE_CHARS + 1)),
        ..RunOutcome::error("short")
    };
    assert!(outcome(&long, "svc").is_err());
    let fitted = long.with_texts_fitted();
    assert!(outcome(&fitted, "svc").is_ok());
    assert!(fitted.error.unwrap().ends_with("..."));
}

#[test]
fn a_short_error_is_left_as_it_was() {
    let text = "two\nlines  and   gaps";
    assert_eq!(RunOutcome::error(text).error.as_deref(), Some(text));
}

#[test]
fn the_limit_is_exact_for_one_and_for_multi_byte_characters() {
    for n in [499, MAX_MESSAGE_CHARS, MAX_MESSAGE_CHARS + 1] {
        for ch in ["x", "é", "𝄞"] {
            let text = ch.repeat(n);
            let got = RunOutcome::error(text.clone()).error.unwrap();
            assert_eq!(got.chars().count(), n.min(MAX_MESSAGE_CHARS));
            assert_eq!(got == text, n <= MAX_MESSAGE_CHARS, "{n} {ch}");
            assert!(outcome(&RunOutcome::error(text), "svc").is_ok());
        }
    }
}
