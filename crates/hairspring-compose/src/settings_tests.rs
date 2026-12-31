use super::*;
use serde_json::json;

fn list(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn image() -> Config {
    Config {
        entrypoint: list(&["/entry"]),
        command: list(&["serve"]),
        env: list(&["PATH=/app", "VERSION=1", "MODE=image"]),
        ..Config::default()
    }
}

/// Each of these was tried with `docker compose create` and `docker inspect`, Docker 29.1 and Compose 2.40.
#[test]
fn the_command_follows_dockers_rules() {
    let of = |service: Value| command(&service, &image()).unwrap();
    assert_eq!(of(json!({})), ["/entry", "serve"]);
    assert_eq!(
        of(json!({"command": null, "entrypoint": null})),
        ["/entry", "serve"]
    );
    assert_eq!(of(json!({"command": ["x"]})), ["/entry", "x"]);
    assert_eq!(of(json!({"command": []})), ["/entry", "serve"]);
    assert_eq!(of(json!({"entrypoint": ["/own"]})), ["/own"]);
    assert_eq!(
        of(json!({"entrypoint": ["/own"], "command": ["x"]})),
        ["/own", "x"]
    );
    assert_eq!(of(json!({"entrypoint": []})), ["serve"]);
    assert_eq!(of(json!({"entrypoint": [], "command": ["x"]})), ["x"]);
}

#[test]
fn a_service_without_a_command_is_refused() {
    let of = |service: Value| command(&service, &Config::default());
    assert!(of(json!({})).unwrap_err().contains("Set `command`"));
    assert!(of(json!({"command": [""]})).is_err());
    assert!(of(json!({"command": "text"})).is_err());
    assert!(of(json!({"command": [1]})).is_err());
}

#[test]
fn variables_of_the_file_replace_those_of_the_image() {
    let service = json!({"environment": {"MODE": "own", "VERSION": null, "N": 5, "EMPTY": ""}});
    let env = environment(&service, &image(), "web").unwrap();
    assert_eq!(
        env,
        ["HOSTNAME=web", "PATH=/app", "EMPTY=", "MODE=own", "N=5"]
    );
    let env = environment(&json!({}), &Config::default(), "web").unwrap();
    assert_eq!(env, [format!("PATH={PATH}"), "HOSTNAME=web".into()]);
    let env = environment(&json!({"environment": {"PATH": null}}), &image(), "w").unwrap();
    assert!(!env.iter().any(|v| v.starts_with("PATH")), "{env:?}");
}

#[test]
fn a_variable_that_cannot_be_given_is_refused_without_its_value() {
    for environment_ in [
        json!({"HAIRSPRING_SEED": "hunter2"}),
        json!({"": "hunter2"}),
        json!({"A=B": "hunter2"}),
        json!({"A": ["hunter2"]}),
        json!(["A=hunter2"]),
    ] {
        let service = json!({"environment": environment_});
        let said = environment(&service, &Config::default(), "w").unwrap_err();
        assert!(!said.contains("hunter2"), "{said}");
    }
}

#[test]
fn a_duration_is_read_as_docker_writes_it() {
    for (text, ns) in [
        ("1m30s", 90_000_000_000),
        ("500ms", 500_000_000),
        ("1.5s", 1_500_000_000),
        ("1h0m0s", 3_600_000_000_000),
        ("7us", 7000),
        ("0s", 0),
        ("", 0),
    ] {
        assert_eq!(duration(text), Some(ns), "{text}");
    }
    for bad in ["5", "s", "-1s", "1x", "1..2s", "99999999999999h"] {
        assert_eq!(duration(bad), None, "{bad}");
    }
}

#[test]
fn a_health_check_takes_each_value_from_the_file_then_the_image_then_docker() {
    let with_check = Config {
        healthcheck: json!({"Test": ["CMD-SHELL", "image ok"], "Timeout": 5_000_000_000u64, "Retries": 7}),
        ..Config::default()
    };
    let of = |check: Value, image: &Config| health(&json!({"healthcheck": check}), image);
    let shell = |text: &str| list(&["/bin/sh", "-c", text]);
    let from_image = of(Value::Null, &with_check).unwrap().unwrap();
    assert_eq!(from_image.args, shell("image ok"));
    assert_eq!((from_image.timeout_ms, from_image.retries), (5000, 7));
    let own = json!({"test": ["CMD", "own"], "timeout": "1m30s", "start_period": "2s", "interval": "5s", "retries": 0});
    let mixed = of(own, &with_check).unwrap().unwrap();
    assert_eq!(mixed.args, ["own"]);
    assert_eq!(
        (mixed.timeout_ms, mixed.retries, mixed.start_period_ms),
        (90_000, 7, 37_000)
    );
    let plain = of(json!({"test": ["CMD-SHELL", "ok"]}), &Config::default());
    let plain = plain.unwrap().unwrap();
    assert_eq!((plain.timeout_ms, plain.retries), (30_000, 3));
    assert_eq!(plain.start_period_ms, 90_000, "3 times Docker's 30 s");
    let other_shell = Config {
        shell: list(&["/bin/bash", "-o", "pipefail", "-c"]),
        ..Config::default()
    };
    let bash = of(json!({"test": ["CMD-SHELL", "ok"]}), &other_shell);
    assert_eq!(bash.unwrap().unwrap().args[0], "/bin/bash");
}

#[test]
fn a_memory_limit_is_read_from_both_places_and_0_is_none() {
    let limits = |bytes: Value| json!({"deploy": {"resources": {"limits": {"memory": bytes}}}});
    assert_eq!(
        memory_limit(&json!({"mem_limit": "1073741824"})),
        Some(1 << 30)
    );
    assert_eq!(memory_limit(&limits(json!("5"))), Some(5));
    assert_eq!(memory_limit(&limits(json!(5))), Some(5));
    assert_eq!(memory_limit(&json!({"mem_limit": "0"})), None);
    assert_eq!(memory_limit(&json!({})), None);
}

#[test]
fn a_service_can_have_no_health_check() {
    let with_check = Config {
        healthcheck: json!({"Test": ["CMD", "ok"]}),
        ..Config::default()
    };
    let of = |check: Value, image: &Config| health(&json!({"healthcheck": check}), image);
    assert_eq!(of(json!({"disable": true}), &with_check), Ok(None));
    assert_eq!(of(json!({"test": ["NONE"]}), &with_check), Ok(None));
    assert_eq!(of(Value::Null, &Config::default()), Ok(None));
    assert_eq!(of(json!({"retries": 5}), &Config::default()), Ok(None));
    for bad in [
        json!(["CMD"]),
        json!(["ODD", "x"]),
        json!(["CMD-SHELL", "a", "b"]),
        json!([1]),
    ] {
        assert!(of(json!({"test": bad}), &with_check).is_err());
    }
}
