//! Naming failed guest properties in a verdict.
use hairspring_props::PropertyFailure;

/// Failures named in a verdict message before the rest are summarised as a count.
const MAX_NAMED_FAILURES: usize = 3;

/// A one-line reason naming the id, thread and ordinal of each failure (the first few).
pub fn describe_failures(failures: &[PropertyFailure]) -> String {
    let named: Vec<String> = failures
        .iter()
        .take(MAX_NAMED_FAILURES)
        .map(PropertyFailure::describe)
        .collect();
    match failures.len().saturating_sub(MAX_NAMED_FAILURES) {
        0 => named.join("; "),
        n => format!("{}; and {n} more", named.join("; ")),
    }
}

/// What follows the quoted id in [`PropertyFailure::describe`], one for each way a property can fail.
const FAILED_WORDS: [&str; 3] = [
    "was false ",
    "was reached ",
    "has conflicting declarations ",
];

/// The ids that a reason made by [`describe_failures`] names, each once. Empty for any other text. A program can write such a
/// text itself, so this is for sorting findings and never decides one.
pub fn failed_ids(reason: &str) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    let mut rest = reason;
    while let Some((_, after)) = rest.split_once('\'') {
        rest = after;
        let Some((id, tail)) = after.split_once("' ") else {
            break;
        };
        let named = !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._:/-".contains(&b))
            && FAILED_WORDS.iter().any(|w| tail.starts_with(w));
        if named {
            rest = tail;
            if !ids.iter().any(|known| known == id) {
                ids.push(id.to_string());
            }
        }
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::*;
    use hairspring_props::{AssertKind, FailureReason};

    fn failure(id: &str, reason: FailureReason, msg: &str) -> PropertyFailure {
        PropertyFailure {
            id: id.into(),
            kind: AssertKind::Always,
            reason,
            msg: msg.into(),
            loc: None,
            count: 2,
            witness: None,
            dropped: None,
        }
    }

    #[test]
    fn the_ids_of_a_described_failure_are_read_back() {
        let failures = [
            failure("stock.ok", FailureReason::AlwaysFalse, "it's 'odd'; really"),
            failure("a/b:c-d", FailureReason::UnreachableHit, ""),
            failure("x", FailureReason::CatalogConflict, ""),
        ];
        assert_eq!(
            failed_ids(&describe_failures(&failures)),
            ["stock.ok", "a/b:c-d", "x"]
        );
    }

    #[test]
    fn other_text_names_no_id() {
        for text in [
            "",
            "exit code 1",
            "thread 'main' panicked",
            "it's 'x' that failed",
            "'",
        ] {
            assert!(failed_ids(text).is_empty(), "{text}");
        }
    }
}
