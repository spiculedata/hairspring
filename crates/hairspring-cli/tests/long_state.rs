//! A user's own simulation with a big state or a long action label still gives a finding: exit 1, a bundle that replays,
//! and never the server's refusal of a text that is too long.
use hairspring_core::{sim::Sim, ActionId};
use hairspring_engine::erased::Registry;
use std::path::{Path, PathBuf};

#[derive(Clone)]
struct Big {
    n: usize,
    pad: usize,
    need: usize,
}
impl std::fmt::Debug for Big {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Big n={} {}", self.n, "s".repeat(self.pad))
    }
}
#[derive(Clone, Copy)]
struct Act(usize);
impl std::fmt::Debug for Act {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Act{}", "a".repeat(self.0))
    }
}
impl Sim for Big {
    type Action = Act;
    fn enabled(&self) -> Vec<Act> {
        vec![Act(self.label_len())]
    }
    fn action_id(_: &Act) -> ActionId {
        1
    }
    fn apply(&self, _: Act) -> Big {
        Big {
            n: self.n + 1,
            ..self.clone()
        }
    }
    fn signature(&self) -> u64 {
        self.n as u64
    }
    fn violated(&self) -> bool {
        self.n >= self.need
    }
}
impl Big {
    /// A long label is asked for by a pad of 1, so the two cases differ in one thing each.
    fn label_len(&self) -> usize {
        if self.pad == 1 {
            600
        } else {
            3
        }
    }
}

struct Said {
    code: i32,
    text: String,
}

fn cli(dir: &Path, pad: usize, args: &[&str]) -> Said {
    let mut all = vec!["hairspring".to_string()];
    all.extend(args.iter().map(|a| a.to_string()));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = hairspring_cli::run(
        Registry::new_with("big", "x", move || Big { n: 0, pad, need: 3 }),
        all,
        &mut out,
        &mut err,
    );
    let _ = dir;
    Said {
        code,
        text: format!(
            "{}{}",
            String::from_utf8_lossy(&out),
            String::from_utf8_lossy(&err)
        ),
    }
}

fn bundles(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    found.sort();
    found
}

#[test]
fn a_big_state_or_a_long_label_is_still_a_finding_and_its_bundle_replays() {
    for (name, pad) in [("state", 5000), ("label", 1)] {
        for (mode, args) in [
            ("plain", vec!["test", "big", "--seed", "1"]),
            ("sweep", vec!["test", "big", "--sweep", "--seeds", "1..4"]),
        ] {
            let dir = std::env::temp_dir()
                .join(format!("hs-longstate-{name}-{mode}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("hairspring.toml"), "").unwrap();
            let config = dir.join("hairspring.toml");
            let store = dir.join("bundles");
            let mut full = vec!["--config", config.to_str().unwrap()];
            full.extend(&args);
            full.extend(["--bundle-dir", store.to_str().unwrap()]);
            std::env::set_current_dir(&dir).unwrap();
            let said = cli(&dir, pad, &full);
            assert_eq!(said.code, 1, "{name} {mode}: {}", said.text);
            assert!(
                !said.text.contains("was refused"),
                "{name} {mode}: {}",
                said.text
            );
            let found = bundles(&store);
            assert!(!found.is_empty(), "{name} {mode}: no bundle: {}", said.text);
            let replayed = cli(
                &dir,
                pad,
                &[
                    "--config",
                    config.to_str().unwrap(),
                    "replay",
                    found[0].to_str().unwrap(),
                ],
            );
            assert_eq!(replayed.code, 1, "{name} {mode} replay: {}", replayed.text);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
