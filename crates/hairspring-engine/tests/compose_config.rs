//! `kind = "compose"` in `hairspring.toml`.
use hairspring_engine::config::{CheckpointAt, Config, TargetKind};

fn target(keys: &str) -> String {
    format!("[target.shop]\nkind = \"compose\"\n{keys}\n")
}

const LEAST: &str = "backend = \"dhyve\"\npack = \"shop.hspack\"";

fn refused(keys: &str) -> String {
    Config::parse(&target(keys)).unwrap_err().to_string()
}

#[test]
fn a_compose_target_names_its_backend_and_its_pack() {
    let config = Config::parse(&target(LEAST)).unwrap();
    let kind = &config.targets["shop"].kind;
    assert_eq!(
        *kind,
        TargetKind::Compose {
            backend: "dhyve".into(),
            pack: "shop.hspack".into(),
            memory_mib: None,
            branch_limit: None,
            trial_timeout_secs: None,
            ready_timeout_secs: None,
            branch_points: false,
            faults: None,
            checks: Default::default(),
        }
    );
    assert_eq!((kind.name(), kind.backend_id()), ("compose", "dhyve"));
    assert_eq!(kind.checkpoint_at(), CheckpointAt::Ready);
    assert_eq!(kind.ready_timeout_secs(), 900);
}

#[test]
fn the_numbers_are_those_of_the_backend() {
    let keys = "memory_mib = 2048\nbranch_limit = 2000000000\ntrial_timeout_secs = 90\nready_timeout_secs = 120";
    let config = Config::parse(&target(&format!("{LEAST}\n{keys}"))).unwrap();
    let kind = &config.targets["shop"].kind;
    assert_eq!(kind.ready_timeout_secs(), 120);
    let json = serde_json::to_value(kind).unwrap();
    assert_eq!(
        json,
        serde_json::json!({"kind": "compose", "backend": "dhyve", "pack": "shop.hspack", "memory_mib": 2048,
            "branch_limit": 2_000_000_000u64, "trial_timeout_secs": 90, "ready_timeout_secs": 120})
    );
    for (key, says) in [
        ("memory_mib = 100", "multiple of 64"),
        ("memory_mib = 4096", "from 256 to 3072"),
        ("branch_limit = 1", "`branch_limit` must be from"),
        ("trial_timeout_secs = 101", "at most 100"),
        ("ready_timeout_secs = 0", "from 1 to 3600"),
        ("ready_timeout_secs = 3601", "from 1 to 3600"),
    ] {
        let said = refused(&format!("{LEAST}\n{key}"));
        assert!(said.contains(says), "{key}: {said}");
    }
}

#[test]
fn a_backend_that_cannot_run_it_is_refused_and_the_one_that_can_is_named() {
    for backend in ["", "backend = \"hermit\"", "backend = \"sEcret\""] {
        let said = refused(&format!("{backend}\npack = \"a\""));
        assert!(said.contains("run") && said.contains("dhyve"), "{said}");
        assert!(!said.contains("sEcret"), "{said}");
    }
    for pack in ["", "pack = \"\""] {
        let said = refused(&format!("backend = \"dhyve\"\n{pack}"));
        assert!(said.contains("hairspring compose pack"), "{said}");
    }
}

#[test]
fn keys_that_would_do_nothing_are_refused_by_name() {
    for key in [
        "sim = \"x\"",
        "module = \"x\"",
        "command = [\"/a\"]",
        "env = { A = \"b\" }",
        "cwd = \"/\"",
        "rootfs = \"x\"",
        "hermit_args = [\"--x\"]",
        "heuristic = \"random\"",
        "sticky_permille = 1",
        "chaos = true",
        "max_timeslice_ns = 1",
        "skid_margin = 1",
        "hang_is_violation = true",
        "parallelism = 2",
        "pass_env = true",
        "checkpoint_at = \"start\"",
    ] {
        let said = refused(&format!("{LEAST}\n{key}"));
        let name = key.split(' ').next().unwrap();
        assert!(said.contains(&format!("`{name}`")), "{key}: {said}");
    }
}

#[test]
fn a_pack_is_refused_for_every_other_kind() {
    for kind in ["sim", "process", "wasm"] {
        let text = format!("[target.x]\nkind = \"{kind}\"\npack = \"a\"");
        let said = Config::parse(&text).unwrap_err().to_string();
        assert!(
            said.contains("`pack` is only valid for kind = \"compose\""),
            "{said}"
        );
    }
}

#[test]
fn branch_points_is_off_unless_the_target_asks_for_it() {
    let kind = |text: &str| {
        let config = Config::parse(&target(text)).unwrap();
        config.targets.values().next().unwrap().kind.clone()
    };
    let least = kind(LEAST);
    assert!(!least.branch_points());
    let on = kind(&format!("{LEAST}\nbranch_points = true"));
    assert!(on.branch_points());
    assert_eq!(kind(&format!("{LEAST}\nbranch_points = false")), least);
    let text = |k: &TargetKind| serde_json::to_string(k).unwrap();
    assert!(!text(&least).contains("branch_points"));
    assert!(text(&on).contains("\"branch_points\":true"));
}
