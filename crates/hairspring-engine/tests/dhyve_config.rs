//! The `rootfs` key and the `dhyve` backend id: what a config may say, what it must not, and what a build without the
//! backend does with a file that names it.
use hairspring_engine::backend::RunRequest;
use hairspring_engine::config::{Config, ConfigError, TargetKind};
use hairspring_engine::engine::Engine;
use hairspring_engine::erased::Registry;
use hairspring_engine::EngineError;
use std::sync::Arc;

const DHYVE: &str = "[target.p]\nkind = \"process\"\ncommand = [\"/app/server\", \"--port\", \"80\"]\nbackend = \"dhyve\"\nrootfs = \"root\"\n";

fn parse(text: &str) -> Result<Config, ConfigError> {
    Config::parse(text)
}

fn refused(text: &str) -> String {
    match parse(text) {
        Err(ConfigError::Invalid(m)) => m,
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn a_dhyve_target_with_a_rootfs_loads_and_names_its_backend() {
    let config = parse(DHYVE).unwrap();
    let kind = &config.targets["p"].kind;
    assert_eq!(kind.backend_id(), "dhyve");
    assert!(matches!(
        kind,
        TargetKind::Process { rootfs: Some(r), .. } if r == "root"
    ));
}

#[test]
fn a_target_with_no_rootfs_serialises_exactly_as_it_did_before_the_key_existed() {
    let config = parse("[target.p]\nkind = \"process\"\ncommand = [\"/bin/true\"]\n").unwrap();
    let json = serde_json::to_string(&config.targets["p"]).unwrap();
    assert!(!json.contains("rootfs"), "{json}");
    assert!(!json.contains("backend"), "{json}");
}

#[test]
fn a_dhyve_target_needs_a_rootfs_that_is_not_empty() {
    let none = DHYVE.replace("rootfs = \"root\"\n", "");
    assert!(refused(&none).contains("needs `rootfs`"));
    let empty = DHYVE.replace("rootfs = \"root\"", "rootfs = \"\"");
    assert!(refused(&empty).contains("needs `rootfs`"));
}

#[test]
fn rootfs_is_refused_without_the_dhyve_backend_and_on_other_kinds() {
    let hermit = "[target.p]\nkind = \"process\"\ncommand = [\"/bin/true\"]\nrootfs = \"r\"\n";
    assert!(refused(hermit).contains("only valid with backend"));
    let named = format!("{hermit}backend = \"hermit\"\n");
    assert!(refused(&named).contains("only valid with backend"));
    let sim = "[target.p]\nkind = \"sim\"\nsim = \"x\"\nrootfs = \"r\"\n";
    assert!(refused(sim).contains("`rootfs` is only valid for kind"));
}

#[test]
fn keys_only_hermit_reads_are_refused_for_a_dhyve_target() {
    for extra in [
        "parallelism = 2",
        "hermit_args = [\"--x\"]",
        "heuristic = \"random\"",
        "chaos = true",
        "sticky_permille = 5",
        "max_timeslice_ns = 1000",
        "skid_margin = 2",
        "pass_env = false",
        "pass_env = true",
        "hang_is_violation = true",
        "hang_is_violation = false",
        "trial_timeout_secs = 101",
    ] {
        let text = format!("{DHYVE}{extra}\n");
        let message = refused(&text);
        assert!(message.contains("`p`"), "{extra}: {message}");
        assert!(
            !message.contains("101"),
            "the value is not repeated: {message}"
        );
    }
    for fine in [
        "parallelism = 1",
        "trial_timeout_secs = 100",
        "trial_timeout_secs = 5",
    ] {
        parse(&format!("{DHYVE}{fine}\n")).unwrap_or_else(|e| panic!("{fine}: {e}"));
    }
}

#[test]
fn a_refusal_never_repeats_what_the_file_said() {
    let marker = "zz-marker-rootfs";
    let text =
        DHYVE.replace("rootfs = \"root\"", &format!("rootfs = \"{marker}\"")) + "chaos = true\n";
    assert!(!refused(&text).contains(marker));
}

#[test]
fn a_build_without_the_backend_loads_the_file_and_runs_its_other_targets() {
    let text = format!("{DHYVE}\n[target.s]\nkind = \"sim\"\nsim = \"ok\"\n");
    let engine = Engine::new(Arc::new(Registry::new()), parse(&text).unwrap());
    // The sim target has no sim registered: that is its own error, and not the file failing to load.
    let sim = engine.run(&RunRequest::new("s", 1), &mut |_| true);
    assert!(
        !matches!(&sim, Err(EngineError::BackendChoice(_))),
        "{sim:?}"
    );
    let err = engine
        .run(&RunRequest::new("p", 1), &mut |_| true)
        .unwrap_err();
    assert!(matches!(err, EngineError::BackendChoice(_)), "{err}");
    assert_eq!(
        err.to_string(),
        "backend choice refused: backend `dhyve` is not available in this build"
    );
}

#[test]
fn a_dhyve_target_whose_program_is_not_an_absolute_path_is_refused() {
    let relative = DHYVE.replace("\"/app/server\"", "\"app/server\"");
    let why = refused(&relative);
    assert!(why.contains("absolute path"), "{why}");
}

/// The ready configuration shipped in the guest kit must load, and name the program the kit ships.
#[test]
fn the_example_config_in_the_guest_kit_loads() {
    let text = include_str!("../../../guest/dhyve/kit/hairspring.toml");
    let config = parse(text).unwrap();
    let kind = &config.targets["lost-update"].kind;
    assert_eq!(kind.backend_id(), "dhyve");
    assert!(matches!(
        kind,
        TargetKind::Process { command, rootfs: Some(r), .. } if command[0] == "/lost-update" && r == "rootfs"
    ));
}
