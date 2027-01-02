//! `hairspring targets`: as JSON the objects of the HTTP API, and for a target of the experimental dhyve backend what it can do.
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "hairspring-cli-targets-{name}-{}-{}",
        std::process::id(),
        hairspring_store::now_ms()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn targets(dir: &Path, more: &[&str]) -> String {
    let o = Command::new(env!("CARGO_BIN_EXE_hairspring"))
        .arg("targets")
        .args(more)
        .current_dir(dir)
        .output()
        .expect("binary runs");
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8(o.stdout).unwrap()
}

#[test]
fn json_has_one_line_for_each_target_and_opens_no_database() {
    let dir = scratch("json");
    let out = targets(&dir, &["--json"]);
    let lines: Vec<Value> = out
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let (last, all) = lines.split_last().unwrap();
    assert_eq!(*last, serde_json::json!({"_next": null}));
    let lease = all.iter().find(|t| t["name"] == "lock-lease").unwrap();
    assert_eq!(lease["kind"], "sim");
    assert_eq!(lease["capabilities"]["snapshot_branch"], false);
    assert!(
        !dir.join(".hairspring").exists(),
        "a listing stores nothing"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_target_that_has_neither_keeps_its_one_line() {
    let dir = scratch("plain");
    let out = targets(&dir, &[]);
    assert!(out.lines().all(|l| !l.starts_with(' ')), "{out}");
    std::fs::remove_dir_all(&dir).ok();
}

#[cfg(feature = "dhyve")]
#[test]
fn a_dhyve_target_says_whether_moments_and_faults_are_on() {
    const PROGRAM: &str =
        "kind = \"process\"\nbackend = \"dhyve\"\nrootfs = \"r\"\ncommand = [\"/a\"]\n";
    const PROJECT: &str =
        "kind = \"compose\"\nbackend = \"dhyve\"\npack = \"/srv/private-root/p.hspack\"\n";
    let dir = scratch("dhyve");
    let config = format!(
        "[target.one]\n{PROGRAM}[target.one-on]\n{PROGRAM}branch_points = true\n[target.shop]\n{PROJECT}\
         [target.shop-on]\n{PROJECT}branch_points = true\n[target.shop-on.faults]\nlevel = \"low\"\nkinds = [\"kill\", \"cut\"]\n"
    );
    std::fs::write(dir.join("hairspring.toml"), config).unwrap();
    let out = targets(&dir, &[]);
    let said = |name: &str| {
        let mut lines = out
            .lines()
            .skip_while(|l| l.split(' ').next() != Some(name));
        lines.next().unwrap_or_else(|| panic!("no {name}: {out}"));
        lines.next().unwrap_or("").trim().to_owned()
    };
    let moments = "experimental: starting from a moment";
    assert_eq!(said("one"), format!("{moments} is off (`branch_points`)"));
    assert_eq!(said("one-on"), format!("{moments} is on"));
    assert_eq!(
        said("shop"),
        format!("{moments} is off (`branch_points`); faults are off (`faults`)")
    );
    assert_eq!(
        said("shop-on"),
        format!("{moments} is on; faults are on: kill, cut")
    );
    assert!(!out.contains("private-root"), "{out}");
    std::fs::remove_dir_all(&dir).ok();
}
