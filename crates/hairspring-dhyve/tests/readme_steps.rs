//! The step numbers that a refusal names are the steps of `packaging/dhyve/README.md` that they say they are.
use std::fs;
use std::path::Path;

const README: &str = include_str!("../../../packaging/dhyve/README.md");

/// The number after `step ` in the first place `after` is followed by it, as a message of the source says it.
fn step_named(source_file: &str, marker: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join(source_file);
    let source = fs::read_to_string(&path).unwrap();
    let at = source
        .find(marker)
        .unwrap_or_else(|| panic!("{source_file} no longer says `{marker}`"));
    let before = &source[..at];
    let from = before
        .rfind("step ")
        .expect("a step number before the marker")
        + "step ".len();
    before[from..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect()
}

fn heading_of(step: &str) -> String {
    let start = format!("**{step}. ");
    let line = README
        .lines()
        .find(|l| l.starts_with(&start))
        .unwrap_or_else(|| panic!("the README has no step {step}"));
    line.to_string()
}

#[test]
fn the_settings_message_names_the_settings_file_step() {
    let step = step_named("backend.rs", " of packaging/dhyve/README.md");
    let heading = heading_of(&step);
    assert!(heading.contains("settings file"), "step {step}: {heading}");
}

#[test]
fn the_load_message_names_the_install_step() {
    let step = step_named("access.rs", " of its README.md says what to install first");
    let heading = heading_of(&step);
    assert!(heading.contains("install"), "step {step}: {heading}");
}
