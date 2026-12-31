//! What only the program chooses, a huge number or a violation text with invisible characters, does not cost a run its
//! result or its other trials.
//! Run against a stand-in `hermit` that runs the program with the seed in its environment.
#![cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

const FAKE_HERMIT: &str = "#!/bin/sh\n[ \"$1\" = \"--version\" ] && { echo 'fake-hermit 0.0'; exit 0; }\nshift\nwhile [ \"$1\" != \"--\" ]; do shift; done\nshift\nexec \"$@\"\n";
const HELLO: &str = r#"{"v":1,"kind":"hello","sdk":"c","sdk_version":"0.1.0","proc":"p1","catalog_hash":"abc","signal_handlers":false}"#;
const END: &str = r#"{"v":1,"kind":"end","proc":"p1"}"#;

/// Runs a sweep of two seeds whose program reports `event` and then the violation `text`.
fn violation_after(name: &str, event: &str, text: &str) -> (Option<i32>, String) {
    let dir = std::env::temp_dir().join(format!("hs-huge-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let hermit = dir.join("fake-hermit");
    std::fs::write(&hermit, FAKE_HERMIT).unwrap();
    std::fs::set_permissions(&hermit, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(
        dir.join("hairspring.toml"),
        "[target.svc]\nkind = \"process\"\ncommand = [\"/bin/sh\", \"guest.sh\"]\nparallelism = 1\ntrial_timeout_secs = 20\n",
    )
    .unwrap();
    let events: String = [HELLO, event, END]
        .iter()
        .map(|e| format!("HAIRSPRING_EVENT {e}\n"))
        .collect();
    std::fs::write(
        dir.join("guest.sh"),
        format!("cat <<'EOF'\n{events}HAIRSPRING_VIOLATION: {text}\nEOF\nexit 1\n"),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_hairspring"))
        .args(["test", "svc", "--sweep", "--seeds", "1..2"])
        .current_dir(&dir)
        .env("HAIRSPRING_HERMIT", &hermit)
        .output()
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
    (out.status.code(), said)
}

const WORK: &str = r#"{"v":1,"kind":"work","proc":"p1","ops":300}"#;

fn assert_finding(name: &str, event: &str) {
    assert_found(name, event, "a real bug");
}

fn assert_found(name: &str, event: &str, text: &str) {
    let (code, said) = violation_after(name, event, text);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("a real bug"), "{said}");
    assert!(!said.contains("was refused"), "{said}");
}

#[test]
fn a_usual_work_count_is_a_finding() {
    assert_finding("usual", WORK);
}

#[test]
fn a_huge_work_count_does_not_hide_the_finding() {
    assert_finding(
        "work",
        r#"{"v":1,"kind":"work","proc":"p1","ops":18446744073709551615}"#,
    );
}

#[test]
fn a_huge_source_line_does_not_hide_the_finding() {
    assert_finding(
        "line",
        r#"{"v":1,"kind":"catalog","proc":"p1","id":"x","type":"always","must_hit":true,"msg":"m","loc":{"file":"a.c","line":18446744073709551615}}"#,
    );
}

#[test]
fn huge_counts_of_a_property_do_not_hide_the_finding() {
    let max = u64::MAX;
    assert_finding(
        "hits",
        &format!(
            r#"{{"v":1,"kind":"catalog","proc":"p1","id":"x","type":"always","must_hit":true,"msg":"m"}}
HAIRSPRING_EVENT {{"v":1,"kind":"assert","proc":"p1","id":"x","hits":{max},"trues":0,"falses":{max},"first_false":{{"thread":"t","ord":{max},"vals":[1,2,3,4]}},"first_true":null}}
HAIRSPRING_EVENT {{"v":1,"kind":"thread","proc":"p1","thread":"t","evals":{max},"tape_consumed":{max}}}"#
        ),
    );
}

#[test]
fn invisible_characters_in_the_violation_do_not_hide_the_finding() {
    assert_found("format", WORK, "a real bug \u{200b}\u{202e}here");
    assert_found("control", WORK, "a real bug \u{7}\u{1b}[31mhere");
}

#[test]
fn counts_of_a_property_that_add_up_past_the_largest_do_not_hide_the_finding() {
    let max = u64::MAX;
    assert_finding(
        "sums",
        &format!(
            r#"{{"v":1,"kind":"catalog","proc":"p1","id":"x","type":"sometimes","must_hit":true,"msg":"m"}}
HAIRSPRING_EVENT {{"v":1,"kind":"assert","proc":"p1","id":"x","hits":{max},"trues":{max},"falses":0,"first_false":null,"first_true":null}}
HAIRSPRING_EVENT {{"v":1,"kind":"assert","proc":"p1","id":"x","hits":1,"trues":0,"falses":1,"first_false":null,"first_true":null}}"#
        ),
    );
}

#[test]
fn a_violation_that_starts_with_the_servers_own_words_does_not_hide_the_finding() {
    assert_found(
        "marker",
        WORK,
        "digest not stored: the run's digest allowance is used up. Worker's reason: a real bug",
    );
    assert_found("refused", WORK, "not stored as sent: a real bug");
}

#[test]
fn the_servers_own_words_with_nothing_after_them_do_not_hide_the_finding() {
    // The sweep puts a note after the text, which gives it the space that the server's words end in.
    let words = "digest not stored: the run's digest allowance is used up. Worker's reason:";
    let (code, said) = violation_after("bare", WORK, words);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("reported: digest not stored"), "{said}");
    let (code, said) = violation_after("bare-refused", WORK, "not stored as sent:");
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("reported: not stored as sent"), "{said}");
}
