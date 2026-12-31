//! `hairspring compose check`, against a stand-in for `docker` that prints what a test gives it.
#![cfg(all(unix, feature = "compose"))]
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::time::{Duration, Instant};

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("hs-compose-cli-{name}-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap(); // fails if somebody else has made it
    dir.canonicalize().unwrap()
}

impl Project {
    /// A project folder, and a `docker` that prints `json` and `warnings`, notes its arguments and two of its variables,
    /// and ends with `status`. For the project as it was written it prints the file `written`.
    fn new(name: &str, json: &str, warnings: &str, status: i32) -> Project {
        let dir = folder(name);
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::write(dir.join("compose.yaml"), "a: 1\npw: abc$topsecret\n").unwrap();
        std::fs::write(dir.join("json"), json).unwrap();
        std::fs::write(dir.join("written"), json).unwrap();
        std::fs::write(dir.join("warnings"), warnings).unwrap();
        let script = format!(
            "#!/bin/sh\ncd '{}'\nprintf '%s\\n' \"$@\" >> arguments\n\
             echo \"$COMPOSE_EXPERIMENTAL_GIT_REMOTE $COMPOSE_EXPERIMENTAL_OCI_REMOTE\" >> remote\n\
             case \"$*\" in *--no-interpolate*) /bin/cat written || exit 1; exit 0;; esac\n\
             case \"$*\" in *--file=-*) /bin/cat > asked; /bin/cat answer; exit 0;; esac\n\
             case \"$*\" in *--environment*) echo SET=1; echo FORGED=1; exit 0;; esac\n\
             /bin/cat json\n/bin/cat warnings >&2\nexit {status}\n",
            dir.display()
        );
        let docker = dir.join("bin/docker");
        std::fs::write(&docker, script).unwrap();
        std::fs::set_permissions(&docker, std::fs::Permissions::from_mode(0o755)).unwrap();
        Project(dir)
    }

    fn command(&self, file: &str, extra: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_hairspring"));
        command
            .args(["compose", "check", file])
            .args(extra)
            .current_dir(&self.0)
            .env_remove("COMPOSE_PROFILES")
            .env("PATH", self.0.join("bin"));
        command
    }

    fn check(&self, extra: &[&str]) -> Output {
        self.command("compose.yaml", extra).output().unwrap()
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[test]
fn a_project_that_can_be_taken_exits_0_and_says_what_was_not_done() {
    let json =
        r#"{"services": {"db": {"image": "db", "restart": "always"}, "web": {"image": "web"}}}"#;
    let project = Project::new("taken", json, "", 0);
    let output = project.check(&["--profile", "test"]);
    let (out, err) = (text(&output.stdout), text(&output.stderr));
    assert_eq!(output.status.code(), Some(0), "{out}{err}");
    assert!(
        out.contains("notice: service db: `restart` has no effect"),
        "{out}"
    );
    assert!(
        out.contains("2 services (db, web): no key is refused"),
        "{out}"
    );
    assert!(out.contains("Nothing was run or packed"), "{out}");
    assert!(out.contains("images were not looked at"), "{out}");
    assert_eq!(err, "");
    let arguments = std::fs::read_to_string(project.0.join("arguments")).unwrap();
    assert!(
        arguments.contains("--profile=test\nconfig\n"),
        "{arguments}"
    );
    assert!(!project.0.join(".hairspring").exists());
}

#[test]
fn every_refusal_is_printed_and_the_exit_is_2() {
    let json = r#"{"services": {"db": {"image": "db", "privileged": true}, "web": {"image": "web", "pid": "host"}}}"#;
    let output = Project::new("refused", json, "", 0).check(&[]);
    let (out, err) = (text(&output.stdout), text(&output.stderr));
    assert_eq!(output.status.code(), Some(2));
    assert!(
        err.contains("error: service db: `privileged` is not supported"),
        "{err}"
    );
    assert!(
        err.contains("error: service web: `pid` is not supported"),
        "{err}"
    );
    assert!(
        err.contains("2 things in this project are refused"),
        "{err}"
    );
    assert!(!out.contains("no key is refused"), "{out}");
}

const UNSET: &str = "time=\"2026\" level=warning msg=\"The \\\"topsecret\\\" variable is not set. Defaulting to a blank string.\"\n";
const ONE: &str = r#"{"services": {"db": {"image": "db"}}}"#;

#[test]
fn a_variable_without_a_value_is_refused_by_line_and_dockers_other_words_are_not_shown() {
    let warnings = format!("{UNSET}something with hunter2\n");
    let output = Project::new("unset", ONE, &warnings, 0).check(&[]);
    let all = text(&output.stdout) + &text(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{all}");
    assert!(
        all.contains("error: line 2 of compose.yaml uses a variable that has no value"),
        "{all}"
    );
    assert!(all.contains("which is not shown here"), "{all}");
    assert!(
        !all.contains("topsecret") && !all.contains("hunter2"),
        "{all}"
    );
}

#[test]
fn a_file_docker_does_not_accept_is_an_error_without_dockers_words() {
    let warnings = format!(
        "{UNSET}invalid interpolation format for services.web.environment.PW.\nYou may need to escape any $ with another $.\nhunter2${{\n"
    );
    let output = Project::new("bad", "", &warnings, 1).check(&[]);
    let err = text(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{err}");
    assert!(
        err.contains("Docker does not accept this project: a `$`"),
        "{err}"
    );
    assert!(
        err.contains("line 2 of compose.yaml uses a variable"),
        "{err}"
    );
    assert!(
        !err.contains("topsecret") && !err.contains("hunter2"),
        "{err}"
    );
}

#[test]
fn docker_is_told_to_fetch_nothing_whatever_the_caller_has_set() {
    let project = Project::new("remote", ONE, "", 0);
    let mut command = project.command("compose.yaml", &[]);
    command.env("COMPOSE_EXPERIMENTAL_GIT_REMOTE", "true");
    assert_eq!(command.output().unwrap().status.code(), Some(0));
    let seen = std::fs::read_to_string(project.0.join("remote")).unwrap();
    assert!(
        !seen.is_empty() && seen.lines().all(|l| l == "false false"),
        "{seen}"
    );
}

#[test]
fn an_address_is_not_a_file_and_docker_is_not_asked() {
    let project = Project::new("address", ONE, "", 0);
    for file in ["https://127.0.0.1:1/x.git", "oci://127.0.0.1:1/x", "-", "."] {
        let output = project.command(file, &[]).output().unwrap();
        let err = text(&output.stderr);
        assert_eq!(output.status.code(), Some(2), "{err}");
        assert!(err.contains("is not a file on this computer"), "{err}");
    }
    assert!(!project.0.join("arguments").exists());
}

#[test]
fn services_of_a_profile_that_was_not_chosen_are_named() {
    let project = Project::new("profile", ONE, "", 0);
    let written =
        r#"{"services": {"db": {"image": "db"}, "adm": {"image": "a", "profiles": ["adm"]}}}"#;
    std::fs::write(project.0.join("written"), written).unwrap();
    let out = text(&project.check(&[]).stdout);
    assert!(
        out.contains("notice: not looked at, because their profile was not chosen: adm"),
        "{out}"
    );
    assert!(!out.contains("COMPOSE_PROFILES"), "{out}");
    let mut command = project.command("compose.yaml", &[]);
    let out = text(
        &command
            .env("COMPOSE_PROFILES", "x")
            .output()
            .unwrap()
            .stdout,
    );
    assert!(out.contains("COMPOSE_PROFILES is set"), "{out}");
}

#[test]
fn ctrl_c_stops_docker_and_what_it_started() {
    let project = Project::new("interrupt", ONE, "", 0);
    let script = format!(
        "#!/bin/sh\n/bin/sleep 60 &\necho $! > '{0}/pid.new'\n/bin/mv '{0}/pid.new' '{0}/pid'\nwait\n",
        project.0.display()
    );
    std::fs::write(project.0.join("bin/docker"), script).unwrap();
    let mut child = project.command("compose.yaml", &[]).spawn().unwrap();
    let pid_file = project.0.join("pid");
    let end = Instant::now() + Duration::from_secs(20);
    while !pid_file.exists() {
        assert!(Instant::now() < end, "`docker` did not start");
        std::thread::sleep(Duration::from_millis(20));
    }
    let kill = |signal: &str, pid: &str| {
        let kill = Command::new("/bin/kill").args([signal, pid]).output();
        kill.unwrap().status.success()
    };
    assert!(kill("-INT", &child.id().to_string()));
    assert_eq!(child.wait().unwrap().code(), Some(130));
    let pid = std::fs::read_to_string(pid_file).unwrap();
    while kill("-0", pid.trim()) {
        assert!(Instant::now() < end, "a child of `docker` was left behind");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn project_with_env_files(name: &str, files: &str) -> Project {
    let project = Project::new(name, ONE, "", 0);
    let written = format!(r#"{{"services": {{"db": {{"image": "db", "env_file": {files}}}}}}}"#);
    std::fs::write(project.0.join("written"), written).unwrap();
    project
}

#[test]
fn an_env_file_outside_the_project_is_named() {
    let other = Project(folder("env-other"));
    let outside = other.0.join("a$b.env");
    std::fs::write(&outside, "A=1").unwrap();
    // As written, a `$` in a path is `$$`.
    let written = outside.display().to_string().replace('$', "$$");
    let files = format!(r#"[{{"path": "{written}", "required": true}}]"#);
    let project = project_with_env_files("env-outside", &files);
    let out = text(&project.check(&[]).stdout);
    let folder = other.0.file_name().unwrap().to_str().unwrap();
    let wanted = format!("notice: service db: `env_file` reads ../{folder}/a$b.env, which is outside the project folder");
    assert!(out.contains(&wanted), "{out}");
}

#[test]
fn an_env_file_that_is_missing_or_cannot_be_worked_out_gets_a_notice() {
    let files = r#"[{"path": "/no/n$$o.env", "required": false}, {"path": "/p/${HOME}/x.env", "required": false}]"#;
    let project = project_with_env_files("env-unknown", files);
    let out = text(&project.check(&[]).stdout);
    assert!(
        out.contains("/no/n$o.env, which does not exist") && out.contains("names ../"),
        "{out}"
    );
    assert!(
        out.contains("service db: `env_file` has a path with a variable in it"),
        "{out}"
    );
}

#[test]
fn a_failed_look_at_the_file_as_written_is_said() {
    let project = Project::new("unwritten", ONE, "", 0);
    std::fs::remove_file(project.0.join("written")).unwrap();
    let out = text(&project.check(&[]).stdout);
    assert!(out.contains("cannot tell whether a profile"), "{out}");
    assert!(
        out.contains("or whether an `env_file` is missing or outside the project folder"),
        "{out}"
    );
}

#[test]
fn a_variable_inside_the_value_of_another_is_not_one_that_is_set() {
    let json = r#"{"services": {"db": {"image": "db"}}, "secrets": {
        "a": {"environment": "SET"}, "b": {"environment": "FORGED"}, "c": {"environment": "A B"}}}"#;
    let project = Project::new("forged", json, "", 0);
    let answer = r#"{"services": {"ask": {"environment": {"v0": "", "v1": "set"}}}}"#;
    std::fs::write(project.0.join("answer"), answer).unwrap();
    let err = text(&project.check(&[]).stderr);
    assert!(
        err.contains("`secrets.b.environment` is not supported"),
        "{err}"
    );
    assert!(
        err.contains("`secrets.c.environment` is not supported"),
        "{err}"
    );
    assert!(!err.contains("`secrets.a.environment`"), "{err}");
    let asked = std::fs::read_to_string(project.0.join("asked")).unwrap();
    assert!(
        asked.contains("${FORGED+set}") && asked.contains("${SET+set}"),
        "{asked}"
    );
    assert!(!asked.contains("A B"), "{asked}");
}

#[test]
fn an_unset_variable_in_an_env_file_that_was_given_is_found_there() {
    let project = Project::new("env-given", ONE, UNSET, 0);
    std::fs::write(project.0.join("compose.yaml"), "a: 1\n").unwrap();
    std::fs::write(project.0.join("v.env"), "A=1\nGOOD=x$topsecret\n").unwrap();
    let err = text(&project.check(&["--env-file", "v.env"]).stderr);
    assert!(
        err.contains("line 2 of v.env uses a variable that has no value"),
        "{err}"
    );
    assert!(!err.contains("topsecret"), "{err}");
}

/// With the real `docker compose config`, which starts nothing. Each project here once showed a value or got past a rule.
#[test]
fn the_real_docker_gives_the_same_answers() {
    let version = Command::new("docker").args(["compose", "version"]).output();
    if !version.is_ok_and(|o| o.status.success()) {
        println!("SKIPPED: the_real_docker_gives_the_same_answers: no `docker compose` here");
        return;
    }
    let project = Project(folder("real"));
    let dir = &project.0;
    std::os::unix::fs::symlink("/etc", dir.join("a$b")).unwrap();
    let outside = format!(
        "{}/no/../../../../../../../../../../../../var/run/docker.sock",
        dir.display()
    );
    let bind = format!("volumes: [{{type: bind, source: '{outside}', target: /y, bind: {{create_host_path: true}}}}]");
    // Exit statuses and values only: another version of Compose may use other words, and then ours differ too.
    let cases = [
        ("environment: {PW: 'hunter2${'}", "", 2),
        ("environment: {PW: 'abc$hunter2'}", "", 2),
        ("command: '${IMG:?hunter2}'", "", 2),
        ("env_file: [s.env]", "", 2),
        (bind.as_str(), "", 2),
        ("volumes: ['./a$$b:/x']", "", 2),
        ("env_file: [{path: no.env, required: false}]", "", 0),
        ("secrets: [s]", "secrets: {s: {environment: HS_NOT_SET}}", 2),
        ("secrets: [s]", "secrets: {s: {environment: HS_FORGED}}", 2),
        ("secrets: [s]", "secrets: {s: {environment: HS_OUTER}}", 0),
        ("init: true", "include: ['git://127.0.0.1:1/x.git']", 2),
        ("init: true", "include: ['oci://127.0.0.1:1/x']", 2),
        ("init: true", "", 0),
    ];
    std::fs::write(
        dir.join("s.env"),
        "KEY=-----BEGIN KEY-----\nMIIhunter2/abc\n",
    )
    .unwrap();
    for (service, top, status) in cases {
        let yaml = format!("services: {{web: {{image: a, {service}}}}}\n{top}\n");
        std::fs::write(dir.join("compose.yaml"), yaml).unwrap();
        let mut command = project.command("compose.yaml", &[]);
        command.env("PATH", std::env::var_os("PATH").unwrap());
        command.env("HS_OUTER", "hunter2\nHS_FORGED=hunter2");
        let output = command.output().unwrap();
        let all = text(&output.stdout) + &text(&output.stderr);
        assert_eq!(output.status.code(), Some(status), "{service} {top}: {all}");
        assert!(!all.contains("hunter2"), "{service} {top}: {all}");
    }
}

#[test]
fn a_computer_without_docker_is_told_so() {
    let project = Project::new("none", "", "", 0);
    std::fs::remove_file(project.0.join("bin/docker")).unwrap();
    let output = project.check(&[]);
    let err = text(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{err}");
    assert!(err.contains("cannot run `docker`"), "{err}");
}
