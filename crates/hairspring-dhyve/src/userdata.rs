//! The three small files that tell the guest what to run: `hs/argv`, `hs/env` and `hs/cwd`. They are data, never shell
//! text. Each string in `hs/argv` and `hs/env` ends with a NUL; `hs/cwd` is one absolute path with a closing NUL.
use hairspring_engine::guest_env::{guest_env, ROOT_PROC_ENV, ROOT_PROC_TAG};
use std::collections::BTreeMap;

/// The most bytes `hs/argv`, `hs/env` and `hs/cwd` may hold between them.
pub const MAX_USER_DATA_BYTES: usize = 128 * 1024;
/// The directory the program starts in when the target names none.
pub const DEFAULT_CWD: &str = "/";
/// Longest path the guest accepts for the directory, and most items it accepts in the command or the environment.
const MAX_PATH_BYTES: usize = 4095;
const MAX_ITEMS: usize = 4096;
/// Set by the guest launcher itself, whatever the file says; a target that sets one is refused rather than ignored.
const GUEST_SET: [&str; 2] = ["HAIRSPRING_SEED", ROOT_PROC_ENV];
const HOME: &str = "HOME";
const HOME_DIR: &str = "/";

/// The contents of the three files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserFiles {
    pub argv: Vec<u8>,
    pub env: Vec<u8>,
    pub cwd: Vec<u8>,
    /// Ready mode (experimental): the image also holds `hs/ready`, which tells the guest to start the program before the
    /// checkpoint and save the machine when the program says `ready`. Not set, no such file is written and the image is the one
    /// every earlier build made.
    pub ready: bool,
    /// Branch points (experimental): the image also holds `hs/branch`, which tells the launcher to look at its seed again while
    /// the program runs. Not set, no such file is written.
    pub branch: bool,
}

/// The text of `hs/ready`: the one way the guest is told the program says `ready` through a pipe.
pub const READY_FILE_TEXT: &[u8] = b"pipe\n";
/// The text of `hs/branch`: the launcher takes a new seed when it finds one.
pub const BRANCH_FILE_TEXT: &[u8] = b"seed\n";

impl UserFiles {
    /// The same files for a program that is saved once it is ready.
    pub fn with_ready_mode(self) -> UserFiles {
        UserFiles {
            ready: true,
            ..self
        }
    }

    /// The same files for a target with branch points.
    pub fn with_branch_points(self) -> UserFiles {
        UserFiles {
            branch: true,
            ..self
        }
    }
}

/// The environment the program is given, apart from the trial's seed, which the guest sets itself: the pinned base the
/// Hermit backend uses, the target's own variables, the process tag, and `HOME=/` when nothing set it. Names in byte order.
pub fn program_env(
    command: &[String],
    configured: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut env = guest_env(command, configured);
    env.insert(ROOT_PROC_ENV.to_string(), ROOT_PROC_TAG.to_string());
    env.entry(HOME.to_string())
        .or_insert_with(|| HOME_DIR.to_string());
    env
}

fn has_nul(text: &str) -> bool {
    text.as_bytes().contains(&0)
}

fn check_env(env: &BTreeMap<String, String>) -> Result<(), String> {
    for (key, value) in env {
        if key.is_empty() || key.contains('=') {
            return Err("an environment name is empty or holds `=`".to_string());
        }
        if has_nul(key) || has_nul(value) {
            return Err("an environment variable holds a NUL byte".to_string());
        }
    }
    Ok(())
}

fn check_shape(
    command: &[String],
    configured: &BTreeMap<String, String>,
    cwd: &str,
) -> Result<(), String> {
    if command.first().is_none_or(|c| c.is_empty()) {
        return Err("the command is empty, or its first item is".to_string());
    }
    if !command[0].starts_with('/') {
        return Err(
            "the program (the first item of the command) must be an absolute path in the guest"
                .to_string(),
        );
    }
    if command.len() > MAX_ITEMS {
        return Err(format!("the command holds more than {MAX_ITEMS} items"));
    }
    if !cwd.starts_with('/') || cwd.len() > MAX_PATH_BYTES {
        return Err(format!(
            "the directory must be an absolute path of at most {MAX_PATH_BYTES} bytes"
        ));
    }
    if let Some(name) = GUEST_SET.iter().find(|n| configured.contains_key(**n)) {
        return Err(format!(
            "the guest sets {name} itself; remove it from the target's environment"
        ));
    }
    Ok(())
}

/// Builds the files for `command` (the program and its arguments), the target's `configured` environment and `cwd`.
pub fn user_files(
    command: &[String],
    configured: &BTreeMap<String, String>,
    cwd: Option<&str>,
) -> Result<UserFiles, String> {
    let cwd = cwd.unwrap_or(DEFAULT_CWD);
    if command.iter().any(|a| has_nul(a)) || has_nul(cwd) {
        return Err("the command or the directory holds a NUL byte".to_string());
    }
    check_shape(command, configured, cwd)?;
    let env = program_env(command, configured);
    check_env(&env)?;
    if env.len() > MAX_ITEMS {
        return Err(format!(
            "the environment holds more than {MAX_ITEMS} variables"
        ));
    }
    let mut argv = Vec::new();
    for arg in command {
        argv.extend_from_slice(arg.as_bytes());
        argv.push(0);
    }
    let mut env_bytes = Vec::new();
    for (key, value) in &env {
        env_bytes.extend_from_slice(format!("{key}={value}").as_bytes());
        env_bytes.push(0);
    }
    let files = UserFiles {
        argv,
        env: env_bytes,
        cwd: [cwd.as_bytes(), &[0]].concat(),
        ready: false,
        branch: false,
    };
    let total = files.argv.len() + files.env.len() + files.cwd.len();
    if total > MAX_USER_DATA_BYTES {
        return Err(format!(
            "the command, environment and directory hold {total} bytes; the most allowed is {MAX_USER_DATA_BYTES}"
        ));
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn env_of(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn each_argument_ends_with_a_nul_and_the_directory_is_plain_text() {
        let files = user_files(
            &command(&["/app/server", "--port", "80"]),
            &env_of(&[]),
            Some("/srv"),
        )
        .unwrap();
        assert_eq!(files.argv, b"/app/server\0--port\x0080\0");
        assert_eq!(files.cwd, b"/srv\0");
    }

    #[test]
    fn the_directory_defaults_to_the_root() {
        let files = user_files(&command(&["/a"]), &env_of(&[]), None).unwrap();
        assert_eq!(files.cwd, b"/\0");
    }

    #[test]
    fn the_environment_is_pinned_sorted_and_has_the_tag_and_home_and_no_seed() {
        let files = user_files(
            &command(&["/a"]),
            &env_of(&[("ZED", "1"), ("LANG", "en")]),
            None,
        )
        .unwrap();
        let text = String::from_utf8(files.env.clone()).unwrap();
        let items: Vec<&str> = text.split('\0').filter(|s| !s.is_empty()).collect();
        let mut sorted = items.clone();
        sorted.sort_unstable();
        assert_eq!(items, sorted);
        assert!(items.contains(&"HAIRSPRING_PROC=p1"));
        assert!(items.contains(&"HOME=/"));
        assert!(items.contains(&"LANG=en"), "the target's variable wins");
        assert!(items.contains(&"ZED=1"));
        assert!(items.contains(&"PATH=/usr/local/bin:/usr/bin:/bin"));
        assert!(!items.iter().any(|i| i.starts_with("HAIRSPRING_SEED")));
    }

    #[test]
    fn a_home_the_target_sets_is_kept() {
        let files = user_files(&command(&["/a"]), &env_of(&[("HOME", "/root")]), None).unwrap();
        let text = String::from_utf8(files.env).unwrap();
        assert!(text.contains("HOME=/root\0") && !text.contains("HOME=/\0"));
    }

    #[test]
    fn a_nul_anywhere_is_refused() {
        assert!(user_files(&command(&["/a\0b"]), &env_of(&[]), None).is_err());
        assert!(user_files(&command(&["/a"]), &env_of(&[]), Some("/x\0")).is_err());
        assert!(user_files(&command(&["/a"]), &env_of(&[("K", "v\0")]), None).is_err());
        assert!(user_files(&command(&["/a"]), &env_of(&[("K\0", "v")]), None).is_err());
    }

    #[test]
    fn an_environment_name_that_is_empty_or_holds_an_equals_sign_is_refused() {
        assert!(user_files(&command(&["/a"]), &env_of(&[("", "v")]), None).is_err());
        assert!(user_files(&command(&["/a"]), &env_of(&[("A=B", "v")]), None).is_err());
        assert!(user_files(&command(&["/a"]), &env_of(&[("A", "b=c")]), None).is_ok());
    }

    #[test]
    fn the_guests_own_checks_are_made_here_first() {
        let e = env_of(&[]);
        assert!(user_files(&[], &e, None).is_err());
        assert!(user_files(&command(&[""]), &e, None).is_err());
        let relative = user_files(&command(&["bin/app"]), &e, None).unwrap_err();
        assert!(relative.contains("absolute"), "{relative}");
        assert!(user_files(&command(&["/a"]), &e, Some("rel")).is_err());
        assert!(user_files(
            &command(&["/a"]),
            &e,
            Some(&format!("/{}", "d".repeat(4095)))
        )
        .is_err());
        for name in ["HAIRSPRING_SEED", "HAIRSPRING_PROC"] {
            let err = user_files(&command(&["/a"]), &env_of(&[(name, "1")]), None).unwrap_err();
            assert!(err.contains(name) && !err.contains("=1"), "{err}");
        }
        assert!(user_files(&command(&["/a"]), &env_of(&[("HOME", "/h")]), None).is_ok());
    }

    #[test]
    fn the_three_files_together_are_capped() {
        let big = "x".repeat(MAX_USER_DATA_BYTES);
        let err = user_files(&command(&["/a", &big]), &env_of(&[]), None).unwrap_err();
        assert!(err.contains("most allowed"), "{err}");
        assert!(user_files(&command(&["/a", &"x".repeat(1000)]), &env_of(&[]), None).is_ok());
    }

    #[test]
    fn nothing_in_the_command_is_read_as_shell_text() {
        let nasty = "$(rm -rf /); `x` \"q\" 'q' \n";
        let files = user_files(&command(&["/a", nasty]), &env_of(&[("K", nasty)]), None).unwrap();
        assert!(files
            .argv
            .windows(nasty.len())
            .any(|w| w == nasty.as_bytes()));
        assert!(files
            .env
            .windows(nasty.len())
            .any(|w| w == nasty.as_bytes()));
    }
}
