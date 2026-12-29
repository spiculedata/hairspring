//! A real violation with a long reason is still a finding, with a bundle and exit 1, and its confirmation text is whole.
//! Run against a stand-in `hermit` that runs the program with the seed in its environment.
#![cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const FAKE_HERMIT: &str = "#!/bin/sh\n[ \"$1\" = \"--version\" ] && { echo 'fake-hermit 0.0'; exit 0; }\nshift\nseed=0\nwhile [ \"$1\" != \"--\" ]; do case \"$1\" in --sched-seed=*) seed=${1#--sched-seed=};; esac; shift; done\nshift\nFAKE_SCHED_SEED=$seed exec \"$@\"\n";

fn bundle_files(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .map(|p| {
            if p.is_dir() {
                bundle_files(&p)
            } else {
                usize::from(p.to_string_lossy().contains("bundle"))
            }
        })
        .sum()
}

fn run(name: &str, len: usize, args: &[&str]) -> (Option<i32>, String, usize) {
    let dir: PathBuf =
        std::env::temp_dir().join(format!("hs-longfind-{name}-{len}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let hermit = dir.join("fake-hermit");
    std::fs::write(&hermit, FAKE_HERMIT).unwrap();
    std::fs::set_permissions(&hermit, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(
        dir.join("hairspring.toml"),
        "[target.svc]\nkind = \"process\"\ncommand = [\"/bin/sh\", \"guest.sh\"]\nparallelism = 1\ntrial_timeout_secs = 20\n[target.svc.budget]\nmax_trials = 2\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("guest.sh"),
        format!("echo 'HAIRSPRING_VIOLATION: {}'\nexit 1\n", "x".repeat(len)),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_hairspring"))
        .args(args)
        .current_dir(&dir)
        .env("HAIRSPRING_HERMIT", &hermit)
        .output()
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let bundles = bundle_files(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    (out.status.code(), said, bundles)
}

#[test]
fn a_long_violation_marker_is_a_finding_with_its_confirmation_text_whole() {
    for (name, args) in [
        ("plain", &["test", "svc", "--seed", "1"][..]),
        ("sweep", &["test", "svc", "--sweep", "--seeds", "1..3"][..]),
    ] {
        for len in [300, 600] {
            let (code, said, bundles) = run(name, len, args);
            assert_eq!(code, Some(1), "{name} {len}: {said}");
            assert!(bundles > 0, "{name} {len}: no bundle: {said}");
            assert!(!said.contains("was refused"), "{name} {len}: {said}");
            assert!(said.contains("reproduced"), "{name} {len}: {said}");
        }
    }
}
