//! `parallelism` on process targets: default, range and where it is allowed.
use hairspring_engine::config::{Config, ConfigError, TargetKind};

fn parallelism(extra: &str) -> Result<u32, ConfigError> {
    let c = Config::parse(&format!(
        "[target.x]\nkind = \"process\"\ncommand = [\"./svc\"]\n{extra}\n"
    ))?;
    match &c.targets["x"].kind {
        TargetKind::Process { parallelism, .. } => Ok(*parallelism),
        other => panic!("expected a process target, got {}", other.name()),
    }
}

#[test]
fn trials_run_one_at_a_time_unless_asked() {
    assert_eq!(parallelism("").unwrap(), 1);
    assert_eq!(parallelism("parallelism = 4").unwrap(), 4);
}

#[test]
fn parallelism_is_range_checked() {
    assert!(matches!(
        parallelism("parallelism = 0"),
        Err(ConfigError::Invalid(_))
    ));
    assert!(matches!(
        parallelism("parallelism = 65"),
        Err(ConfigError::Invalid(_))
    ));
    assert_eq!(parallelism("parallelism = 64").unwrap(), 64);
}

/// The setting of a simulation and of a WebAssembly module.
fn of_the_others(extra: &str) -> Vec<Result<u32, ConfigError>> {
    [
        "kind = \"sim\"\nsim = \"lock-lease\"",
        "kind = \"wasm\"\nmodule = \"m.wasm\"",
    ]
    .iter()
    .map(|kind| {
        let config = Config::parse(&format!("[target.x]\n{kind}\n{extra}\n"))?;
        Ok(config.targets["x"].kind.parallelism())
    })
    .collect()
}

#[test]
fn simulations_and_wasm_modules_take_it_with_the_same_default_and_range() {
    for (extra, want) in [("", 1), ("parallelism = 4", 4), ("parallelism = 64", 64)] {
        for got in of_the_others(extra) {
            assert_eq!(got.unwrap(), want, "{extra}");
        }
    }
    for extra in ["parallelism = 0", "parallelism = 65"] {
        for got in of_the_others(extra) {
            assert!(
                matches!(&got, Err(ConfigError::Invalid(m)) if m.contains("must be 1-64")),
                "{got:?}"
            );
        }
    }
}

#[test]
fn a_simulation_and_a_module_still_refuse_what_only_a_process_has() {
    for got in of_the_others("pass_env = true")
        .into_iter()
        .chain(of_the_others("chaos = true"))
    {
        assert!(
            matches!(&got, Err(ConfigError::Invalid(m)) if m.contains("process")),
            "{got:?}"
        );
    }
}
