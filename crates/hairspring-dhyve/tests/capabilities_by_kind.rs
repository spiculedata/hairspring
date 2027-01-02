//! What a target of this backend can do, as callers are told it: a single program and a Compose project differ.
use hairspring_dhyve::DhyveBackend;
use hairspring_engine::backend_info::Capabilities;
use hairspring_engine::config::Config;
use hairspring_engine::engine::Engine;
use hairspring_engine::erased::Registry;
use std::sync::Arc;

const PROGRAM: &str =
    "kind = \"process\"\nbackend = \"dhyve\"\nrootfs = \"r\"\ncommand = [\"/a\"]\n";
const PROJECT: &str = "kind = \"compose\"\nbackend = \"dhyve\"\npack = \"p.hspack\"\n";

/// What is said of a target, whatever it has switched on.
fn of(target: &str) -> Capabilities {
    let config = Config::parse(&format!("[target.t]\n{target}")).unwrap();
    let engine =
        Engine::new(Arc::new(Registry::new()), config).with_backend(Arc::new(DhyveBackend::new()));
    let info = engine.backend_info(&engine.config().targets["t"]);
    info.expect("the backend is registered").capabilities
}

const BOTH_KINDS: Capabilities = Capabilities {
    replay: true,
    confirm: true,
    shrink: false,
    strict_verify: true,
    snapshot_branch: true,
    fault_injection: false,
    multi_process: true,
    shared_start: true,
};

#[test]
fn a_single_program_can_start_from_a_moment_and_has_no_faults() {
    assert_eq!(of(PROGRAM), BOTH_KINDS);
    assert_eq!(of(&format!("{PROGRAM}branch_points = true\n")), BOTH_KINDS);
}

#[test]
fn a_compose_project_can_start_from_a_moment_and_can_have_faults() {
    let project = Capabilities {
        fault_injection: true,
        ..BOTH_KINDS
    };
    assert_eq!(of(PROJECT), project);
    let faults = "branch_points = true\n[target.t.faults]\nlevel = \"low\"\n";
    assert_eq!(of(&format!("{PROJECT}{faults}")), project);
}
