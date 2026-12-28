//! The environment a guest program sees, shared by the backends that run real programs. The host filesystem and
//! environment are inputs to a run, so a backend starts from nothing and pins everything.
use std::collections::BTreeMap;

/// The variable an SDK reads for its process tag, and the fixed tag the backend gives the root process.
pub const ROOT_PROC_ENV: &str = "HAIRSPRING_PROC";
pub const ROOT_PROC_TAG: &str = "p1";
/// Set by an SDK for the processes it forks; inheriting it would turn the root into `p1.s<pid>`.
pub const PROC_PID_ENV: &str = "HAIRSPRING_PROC_PID";
/// The trial's seed, an input like any other; tools such as hairspring-dapr-sim derive their faults from it.
pub const SEED_ENV: &str = "HAIRSPRING_SEED";

const FIXED_PATH: &str = "/usr/local/bin:/usr/bin:/bin";
/// A directory that does not exist: Python finds no bytecode cache and, with writing disabled, never creates one.
const EMPTY_PYCACHE: &str = "/hairspring-empty-pycache";

fn is_python(command: &[String]) -> bool {
    command
        .first()
        .and_then(|c| c.rsplit('/').next())
        .is_some_and(|name| name.starts_with("python"))
}

/// Minimal pinned environment plus the target's configured variables (which win).
pub fn guest_env(
    command: &[String],
    configured: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut env = BTreeMap::from([
        ("PATH".to_string(), FIXED_PATH.to_string()),
        ("LANG".to_string(), "C".to_string()),
        ("LC_ALL".to_string(), "C".to_string()),
        ("TZ".to_string(), "UTC".to_string()),
    ]);
    if is_python(command) {
        // Native Python runs rewrite `.pyc` files, which changes what a sandboxed Python executes
        // (measured: the first run after a native run differed). Freeze that state.
        env.insert("PYTHONDONTWRITEBYTECODE".to_string(), "1".to_string());
        env.insert("PYTHONPYCACHEPREFIX".to_string(), EMPTY_PYCACHE.to_string());
        env.insert("PYTHONHASHSEED".to_string(), "0".to_string());
    }
    env.extend(configured.iter().map(|(k, v)| (k.clone(), v.clone())));
    env
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_base_is_pinned_and_the_targets_variables_win() {
        let configured = BTreeMap::from([("LANG".to_string(), "en".to_string())]);
        let env = guest_env(&["/opt/app".to_string()], &configured);
        assert_eq!(env["PATH"], "/usr/local/bin:/usr/bin:/bin");
        assert_eq!(env["LANG"], "en");
        assert_eq!(env["TZ"], "UTC");
        assert!(!env.contains_key("PYTHONHASHSEED"));
    }

    #[test]
    fn a_python_command_adds_its_three_pins() {
        let env = guest_env(&["/usr/bin/python3".to_string()], &BTreeMap::new());
        assert_eq!(env["PYTHONHASHSEED"], "0");
        assert_eq!(env["PYTHONDONTWRITEBYTECODE"], "1");
        assert!(env.contains_key("PYTHONPYCACHEPREFIX"));
    }
}
