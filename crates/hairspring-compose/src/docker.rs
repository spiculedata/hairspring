//! Asks Docker to read the Compose file. `docker compose config` needs no running Docker engine and starts nothing.
use crate::report::clean;
use crate::runner::{self, Limits, Output, Stopped};
use crate::trouble;
use crate::written;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

/// Which project to read.
#[derive(Debug, Clone, Default)]
pub struct Request {
    /// The Compose files, in Docker's order. The folder of the first is the project folder.
    pub files: Vec<PathBuf>,
    pub profiles: Vec<String>,
    pub env_files: Vec<PathBuf>,
}

/// What Docker made of it. The texts are our own sentences.
#[derive(Debug, Clone, PartialEq)]
pub struct Rendered {
    pub project: Value,
    /// Those of the variables named by secrets and configs that have a value.
    pub variables: BTreeSet<String>,
    /// Variables without a value, for which Docker puts an empty text. Each is a reason to refuse.
    pub unset: Vec<String>,
    pub notices: Vec<String>,
}

/// Why there is no project to look at.
#[derive(Debug, Clone, PartialEq)]
pub struct Failure {
    pub message: String,
    pub unset: Vec<String>,
}

impl From<String> for Failure {
    fn from(message: String) -> Failure {
        Failure {
            message,
            unset: Vec::new(),
        }
    }
}

/// The folder of the first file. It is given to Docker too, so that both mean the same folder.
pub fn project_dir(request: &Request) -> PathBuf {
    let first = request.files.first().map(|f| absolute(f));
    first
        .as_deref()
        .and_then(Path::parent)
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

/// Docker takes a name such as `https://...` or `oci://...` for an address, but never an absolute path.
fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

fn only_local_files(request: &Request) -> Result<(), String> {
    for file in request.files.iter().chain(&request.env_files) {
        if !file.is_file() {
            return Err(format!(
                "{} is not a file on this computer",
                clean(&file.display().to_string())
            ));
        }
    }
    Ok(())
}

fn option(name: &str, value: &OsStr) -> OsString {
    let mut whole = OsString::from(name);
    whole.push(value);
    whole
}

pub(crate) fn arguments(request: &Request, profiles: &[String], config: &[&str]) -> Vec<OsString> {
    let mut args = vec![OsString::from("compose")];
    args.push(option(
        "--project-directory=",
        project_dir(request).as_os_str(),
    ));
    for file in &request.files {
        args.push(option("--file=", absolute(file).as_os_str()));
    }
    for file in &request.env_files {
        args.push(option("--env-file=", absolute(file).as_os_str()));
    }
    for profile in profiles {
        args.push(option("--profile=", profile.as_ref()));
    }
    args.push("config".into());
    args.extend(config.iter().map(OsString::from));
    args
}

/// Compose can fetch files that a project names by a Git or OCI address. These settings turn that off.
const NO_FETCHING: [&str; 2] = [
    "COMPOSE_EXPERIMENTAL_GIT_REMOTE",
    "COMPOSE_EXPERIMENTAL_OCI_REMOTE",
];

pub(crate) fn docker(
    args: Vec<OsString>,
    input: Option<String>,
    limits: &Limits,
    stop: &AtomicBool,
) -> Result<Output, String> {
    let mut command = Command::new("docker");
    command.args(args);
    command.envs(NO_FETCHING.map(|name| (name, "false")));
    runner::run(command, input, limits, stop).map_err(|stopped| match stopped {
        Stopped::NotStarted(e) => {
            format!("cannot run `docker`: {e}. This command needs Docker with its Compose plugin")
        }
        Stopped::Lost(e) => format!("lost sight of `docker`: {e}"),
        Stopped::TooSlow => format!(
            "`docker compose config` did not end within {} seconds and was stopped. A file that the project names may be a pipe, or very large",
            limits.time.as_secs()
        ),
        Stopped::TooMuch => {
            "`docker compose config` printed more than this command reads, and was stopped. The project is too large, or repeats itself with YAML aliases".into()
        }
        Stopped::Interrupted => "interrupted; `docker` was stopped".into(),
    })
}

/// The JSON of a project. Docker writes every `$` as `$$` in it, so that it can be read as a Compose file again. That is
/// undone here, once and for everything, so that a path is the real path.
fn read_project(printed: &[u8]) -> Result<Value, String> {
    let text = std::str::from_utf8(printed)
        .map_err(|_| "`docker compose config` printed something that is not text")?;
    let plain = text.replace("$$", "$");
    if text.matches('$').count() != 2 * plain.matches('$').count() {
        return Err(
            "`docker compose config` wrote a `$` in a way this command does not know".into(),
        );
    }
    json(plain.as_bytes())
}

pub(crate) fn json(printed: &[u8]) -> Result<Value, String> {
    serde_json::from_slice(printed).map_err(|e| {
        if e.to_string().contains("recursion limit") {
            "the project has lists or keys inside each other more than about 120 levels deep, which this command does not read".into()
        } else {
            "`docker compose config` printed something that is not JSON".into()
        }
    })
}

/// Runs `docker compose config` on the project.
pub fn render(request: &Request, limits: &Limits, stop: &AtomicBool) -> Result<Rendered, Failure> {
    only_local_files(request)?;
    let args = arguments(request, &request.profiles, &["--format=json"]);
    let output = docker(args, None, limits, stop)?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    let unset = trouble::unset(&stderr, &files_with_variables(request));
    if !output.status.success() {
        let message = trouble::failure(&stderr, &request.files);
        return Err(Failure { message, unset });
    }
    let project = read_project(&output.stdout)?;
    let mut notices: Vec<String> = trouble::remarks(&stderr).into_iter().collect();
    notices.extend(written::notices(request, &project, limits, stop)?);
    let variables = set_variables(request, named_variables(&project), limits, stop)?;
    Ok(Rendered {
        project,
        variables,
        unset,
        notices,
    })
}

/// The files whose variables Docker fills in, as far as they are known: those given, and `.env` when none is given for it.
fn files_with_variables(request: &Request) -> Vec<PathBuf> {
    let mut files = request.files.clone();
    files.extend(request.env_files.iter().cloned());
    let usual = project_dir(request).join(".env");
    if request.env_files.is_empty() && usual.is_file() {
        files.push(usual);
    }
    files
}

/// The variables that secrets and configs come from.
fn named_variables(project: &Value) -> BTreeSet<String> {
    ["secrets", "configs"]
        .iter()
        .filter_map(|kind| project[kind].as_object())
        .flat_map(|items| items.values())
        .filter_map(|item| item["environment"].as_str())
        .map(str::to_string)
        .collect()
}

/// Which of `names` have a value for Docker.
fn set_variables(
    request: &Request,
    names: BTreeSet<String>,
    limits: &Limits,
    stop: &AtomicBool,
) -> Result<BTreeSet<String>, String> {
    let answers = ask(
        request,
        names,
        |name| format!("${{{name}+set}}"),
        limits,
        stop,
    )?;
    let set = answers.into_iter().filter(|(_, answer)| answer == "set");
    Ok(set.map(|(name, _)| name).collect())
}

/// The values of `names`. They are secrets: nothing may print them.
pub(crate) fn values(
    request: &Request,
    names: BTreeSet<String>,
    limits: &Limits,
    stop: &AtomicBool,
) -> Result<BTreeMap<String, String>, String> {
    ask(request, names, |name| format!("${{{name}}}"), limits, stop)
}

/// What Docker makes of a text for each of `names`. It says nothing about a secret whose variable is not set, so it is asked
/// with a project of our own that has the text for each. A list of all variables would not do: a value can have a line in
/// it that looks like another variable.
fn ask(
    request: &Request,
    names: BTreeSet<String>,
    question: impl Fn(&str) -> String,
    limits: &Limits,
    stop: &AtomicBool,
) -> Result<BTreeMap<String, String>, String> {
    let names: Vec<String> = names.into_iter().filter(|n| is_plain_name(n)).collect();
    if names.is_empty() {
        return Ok(BTreeMap::new());
    }
    let asked: serde_json::Map<String, Value> = names
        .iter()
        .enumerate()
        .map(|(i, name)| (format!("v{i}"), question(name).into()))
        .collect();
    let ours = json!({"name": "ask", "services": {"ask": {"image": "ask", "environment": asked}}});
    let on_stdin = Request {
        files: vec!["-".into()],
        ..request.clone()
    };
    let mut args = arguments(&on_stdin, &[], &["--format=json"]);
    args[1] = option("--project-directory=", project_dir(request).as_os_str());
    args[2] = "--file=-".into();
    let output = docker(args, Some(ours.to_string()), limits, stop)?;
    if !output.status.success() {
        return Ok(BTreeMap::new());
    }
    let mut answer = read_project(&output.stdout)?;
    let answer = &mut answer["services"]["ask"]["environment"];
    let value = |(i, name)| match answer[format!("v{i}")].take() {
        Value::String(text) => Some((name, text)),
        _ => None,
    };
    Ok(names.into_iter().enumerate().filter_map(value).collect())
}

fn is_plain_name(name: &str) -> bool {
    !name.starts_with(|c: char| c.is_ascii_digit())
        && !name.is_empty()
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docker_is_only_asked_to_print_the_project() {
        let request = Request {
            files: vec!["/shop/compose.yaml".into(), "/shop/more.yaml".into()],
            profiles: vec!["test".into()],
            env_files: vec!["/shop/test.env".into()],
        };
        assert_eq!(
            arguments(&request, &request.profiles, &["--format=json"]),
            [
                "compose",
                "--project-directory=/shop",
                "--file=/shop/compose.yaml",
                "--file=/shop/more.yaml",
                "--env-file=/shop/test.env",
                "--profile=test",
                "config",
                "--format=json"
            ]
        );
    }

    #[test]
    fn docker_never_sees_a_name_that_could_be_an_address() {
        let here = std::env::current_dir().unwrap();
        let request = Request {
            files: vec!["https://example.invalid/x.git".into()],
            ..Request::default()
        };
        let args = arguments(&request, &[], &[]);
        assert!(args[2]
            .to_str()
            .unwrap()
            .starts_with(&format!("--file={}", here.display())));
        assert!(only_local_files(&request).is_err());
    }

    #[test]
    fn a_dollar_that_docker_doubled_is_undone_once() {
        let read = |text: &str| read_project(text.as_bytes());
        assert_eq!(read(r#"{"a$$b": "c$$$$d"}"#).unwrap()["a$b"], "c$$d");
        assert!(read(r#"{"a": "b$c"}"#).is_err());
        assert!(read(r#"{"a": "b$$$c"}"#).is_err());
    }

    #[test]
    fn a_project_nested_too_deeply_is_named_as_that() {
        let deep = format!("{{\"x-a\": {}{}}}", "[".repeat(500), "]".repeat(500));
        let said = read_project(deep.as_bytes()).unwrap_err();
        assert!(said.contains("levels deep"), "{said}");
    }

    #[test]
    fn unreadable_output_is_not_quoted() {
        let said = read_project(b"hunter2").unwrap_err();
        assert!(!said.contains("hunter2"), "{said}");
    }
}
