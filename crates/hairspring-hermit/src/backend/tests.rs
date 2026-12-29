use super::inconclusive_text;

#[test]
fn the_inconclusive_note_keeps_the_spawn_error_text() {
    let text = inconclusive_text(2, Some("cannot start hermit: no such file"));
    assert!(text.contains("2 reruns inconclusive"), "{text}");
    assert!(text.contains("cannot start hermit: no such file"), "{text}");
}

#[test]
fn the_inconclusive_note_without_a_spawn_error_is_unchanged() {
    assert_eq!(
        inconclusive_text(1, None),
        "; 1 rerun inconclusive (host or infrastructure, not the program)"
    );
}

#[test]
fn the_longest_failure_message_still_fits_with_its_counts_and_its_notes() {
    use super::{cut_for_message, MAX_GUEST_REASON_CHARS};
    let reason = cut_for_message(&"é".repeat(900), MAX_GUEST_REASON_CHARS);
    assert_eq!(reason.chars().count(), MAX_GUEST_REASON_CHARS);
    assert!(reason.ends_with("..."), "{reason}");
    let message = format!(
        "property violated at sched-seed {} ({reason}); reproduced 0/3{} - not reproducible: the program or its \
         environment is non-deterministic under hermit",
        u64::MAX,
        inconclusive_text(3, Some(&"x".repeat(900)))
    );
    assert!(
        message.chars().count() <= 500,
        "{}: {message}",
        message.chars().count()
    );
}
