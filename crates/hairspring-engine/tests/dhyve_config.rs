//! The `rootfs` key and the `dhyve` backend id: what a config may say, what it must not, and what a build without the
//! backend does with a file that names it.
use hairspring_engine::backend::RunRequest;
use hairspring_engine::config::{
    CheckpointAt, Config, ConfigError, TargetKind, DHYVE_DEFAULT_READY_TIMEOUT_SECS,
};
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
        "trial_timeout_secs = 601",
    ] {
        let text = format!("{DHYVE}{extra}\n");
        let message = refused(&text);
        assert!(message.contains("`p`"), "{extra}: {message}");
        assert!(
            !message.contains("601"),
            "the value is not repeated: {message}"
        );
    }
    for fine in [
        "parallelism = 1",
        "trial_timeout_secs = 100",
        "trial_timeout_secs = 101",
        "trial_timeout_secs = 600",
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

#[test]
fn memory_mib_and_branch_limit_are_read_and_default_to_nothing() {
    let plain = parse(DHYVE).unwrap();
    assert!(matches!(
        &plain.targets["p"].kind,
        TargetKind::Process {
            memory_mib: None,
            branch_limit: None,
            checkpoint_at: None,
            ready_timeout_secs: None,
            branch_points: false,
            ..
        }
    ));
    let json = serde_json::to_string(&plain.targets["p"]).unwrap();
    assert!(
        !json.contains("memory_mib") && !json.contains("branch_limit"),
        "{json}"
    );
    let sized = format!("{DHYVE}memory_mib = 1024\nbranch_limit = 3000000000\n");
    let config = parse(&sized).unwrap();
    assert!(matches!(
        &config.targets["p"].kind,
        TargetKind::Process {
            memory_mib: Some(1024),
            branch_limit: Some(3_000_000_000),
            ..
        }
    ));
}

#[test]
fn memory_mib_must_be_a_whole_number_of_64_mib_between_256_and_3072() {
    for ok in [256, 320, 512, 1024, 2048, 3008, 3072] {
        assert!(
            parse(&format!("{DHYVE}memory_mib = {ok}\n")).is_ok(),
            "{ok}"
        );
    }
    for bad in [0, 64, 255, 257, 300, 2049, 3073, 3136, 4096] {
        let text = refused(&format!("{DHYVE}memory_mib = {bad}\n"));
        assert!(
            text.contains("`memory_mib`") && text.contains("256") && text.contains("3072"),
            "{bad}: {text}"
        );
        assert!(
            !text.contains(&bad.to_string()) || bad < 1000,
            "the message repeats the value: {text}"
        );
    }
}

#[test]
fn branch_limit_stays_within_its_bounds() {
    for ok in [1_000_000_000u64, 4_000_000_000, 4_294_967_296] {
        assert!(
            parse(&format!("{DHYVE}branch_limit = {ok}\n")).is_ok(),
            "{ok}"
        );
    }
    for bad in [0u64, 1, 999_999_999, 4_294_967_297, 100_000_000_000] {
        let text = refused(&format!("{DHYVE}branch_limit = {bad}\n"));
        assert!(text.contains("`branch_limit`"), "{bad}: {text}");
    }
}

#[test]
fn the_vm_keys_are_refused_without_the_dhyve_backend_and_on_other_kinds() {
    let hermit = "[target.p]\nkind = \"process\"\ncommand = [\"/bin/true\"]\n";
    for key in ["memory_mib = 512", "branch_limit = 4000000000"] {
        let text = refused(&format!("{hermit}{key}\n"));
        assert!(text.contains("only valid with backend"), "{key}: {text}");
        let sim = refused(&format!("[target.p]\nkind = \"sim\"\nsim = \"x\"\n{key}\n"));
        assert!(sim.contains("only valid for kind"), "{key}: {sim}");
    }
}

#[test]
fn checkpoint_at_defaults_to_the_start_and_leaves_no_trace_in_the_target() {
    let plain = parse(DHYVE).unwrap();
    assert!(matches!(
        &plain.targets["p"].kind,
        TargetKind::Process {
            checkpoint_at: None,
            ready_timeout_secs: None,
            branch_points: false,
            ..
        }
    ));
    let json = serde_json::to_string(&plain.targets["p"]).unwrap();
    assert!(
        !json.contains("checkpoint_at") && !json.contains("ready_timeout"),
        "{json}"
    );
    let start = parse(&format!("{DHYVE}checkpoint_at = \"start\"\n")).unwrap();
    assert!(matches!(
        &start.targets["p"].kind,
        TargetKind::Process {
            checkpoint_at: Some(CheckpointAt::Start),
            ..
        }
    ));
    assert_eq!(start.targets["p"].kind.checkpoint_at(), CheckpointAt::Start);
}

#[test]
fn ready_mode_is_read_with_its_default_and_its_own_timeout() {
    let ready = parse(&format!("{DHYVE}checkpoint_at = \"ready\"\n")).unwrap();
    let kind = &ready.targets["p"].kind;
    assert_eq!(kind.checkpoint_at(), CheckpointAt::Ready);
    assert_eq!(kind.ready_timeout_secs(), DHYVE_DEFAULT_READY_TIMEOUT_SECS);
    assert_eq!(DHYVE_DEFAULT_READY_TIMEOUT_SECS, 900);
    let timed = parse(&format!(
        "{DHYVE}checkpoint_at = \"ready\"\nready_timeout_secs = 120\n"
    ))
    .unwrap();
    assert_eq!(timed.targets["p"].kind.ready_timeout_secs(), 120);
    let json = serde_json::to_string(&timed.targets["p"]).unwrap();
    assert!(json.contains("\"checkpoint_at\":\"ready\""), "{json}");
    assert!(json.contains("\"ready_timeout_secs\":120"), "{json}");
}

#[test]
fn ready_timeout_secs_stays_within_one_second_and_an_hour() {
    for ok in [1u64, 900, 3600] {
        let text = format!("{DHYVE}checkpoint_at = \"ready\"\nready_timeout_secs = {ok}\n");
        assert!(parse(&text).is_ok(), "{ok}");
    }
    for bad in [0u64, 3601, 100_000] {
        let text = refused(&format!(
            "{DHYVE}checkpoint_at = \"ready\"\nready_timeout_secs = {bad}\n"
        ));
        assert!(
            text.contains("`ready_timeout_secs`") && text.contains("3600"),
            "{bad}: {text}"
        );
    }
}

#[test]
fn ready_timeout_secs_without_ready_mode_says_why_it_is_refused() {
    for lead in ["", "checkpoint_at = \"start\"\n"] {
        let text = refused(&format!("{DHYVE}{lead}ready_timeout_secs = 60\n"));
        assert!(
            text.contains("`ready_timeout_secs`")
                && text.contains("checkpoint_at = \"ready\"")
                && text.contains("only"),
            "{text}"
        );
    }
}

#[test]
fn checkpoint_at_takes_only_start_or_ready_and_never_repeats_the_value() {
    let text = refused(&format!("{DHYVE}checkpoint_at = \"later-than-ready\"\n"));
    assert!(
        text.contains("`checkpoint_at`")
            && text.contains("\"start\"")
            && text.contains("\"ready\""),
        "{text}"
    );
    assert!(!text.contains("later-than-ready"), "{text}");
}

#[test]
fn the_ready_keys_are_refused_without_the_dhyve_backend_and_on_other_kinds() {
    let hermit = "[target.p]\nkind = \"process\"\ncommand = [\"/bin/true\"]\n";
    for key in ["checkpoint_at = \"ready\"", "ready_timeout_secs = 60"] {
        let text = refused(&format!("{hermit}{key}\n"));
        assert!(text.contains("only valid with backend"), "{key}: {text}");
        let named = refused(&format!("{hermit}backend = \"hermit\"\n{key}\n"));
        assert!(named.contains("only valid with backend"), "{key}: {named}");
        let sim = refused(&format!("[target.p]\nkind = \"sim\"\nsim = \"x\"\n{key}\n"));
        assert!(sim.contains("only valid for kind"), "{key}: {sim}");
    }
}

#[test]
fn branch_points_is_off_unless_asked_for_and_then_leaves_no_trace_in_the_target() {
    let off = parse(DHYVE).unwrap();
    let said = parse(&format!("{DHYVE}branch_points = false\n")).unwrap();
    assert_eq!(off, said);
    let spec = off.targets.values().next().unwrap();
    assert!(!spec.kind.branch_points());
    assert!(!serde_json::to_string(spec)
        .unwrap()
        .contains("branch_points"));
    let on = parse(&format!("{DHYVE}branch_points = true\n")).unwrap();
    let spec = on.targets.values().next().unwrap();
    assert!(spec.kind.branch_points());
    assert!(serde_json::to_string(spec)
        .unwrap()
        .contains("\"branch_points\":true"));
}

#[test]
fn branch_points_is_refused_without_the_dhyve_backend_and_on_other_kinds() {
    for text in [
        "[target.p]\nkind = \"process\"\ncommand = [\"/bin/true\"]\nbranch_points = true\n",
        "[target.p]\nkind = \"process\"\ncommand = [\"/bin/true\"]\nbranch_points = false\n",
        "[target.p]\nkind = \"sim\"\nsim = \"x\"\nbranch_points = true\n",
    ] {
        assert!(refused(text).contains("`branch_points` is only valid"));
    }
}
