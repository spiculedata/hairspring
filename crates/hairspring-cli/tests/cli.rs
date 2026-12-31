//! End-to-end tests: run the real `hairspring` binary in a scratch directory.
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "hairspring-cli-{name}-{}-{}",
        std::process::id(),
        hairspring_store::now_ms()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn hairspring(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hairspring"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("binary runs")
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}
fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn targets_lists_builtin_demos() {
    let d = scratch("targets");
    let o = hairspring(&d, &["targets"]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    let s = out(&o);
    assert!(
        s.contains("lock-lease") && s.contains("pubsub-buggy") && s.contains("pubsub-atomic"),
        "{s}"
    );
}

#[test]
fn test_finds_the_bug_exits_1_and_writes_a_bundle_file() {
    let d = scratch("fail");
    let o = hairspring(&d, &["test", "lock-lease", "--seed", "7"]);
    assert_eq!(o.status.code(), Some(1), "{}{}", out(&o), err(&o));
    let s = out(&o);
    assert!(
        s.contains("FAILED") && s.contains("lock-lease") && s.contains("hairspring-bundle v2"),
        "{s}"
    );
    let bundles: Vec<_> = std::fs::read_dir(d.join(".hairspring/bundles"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(bundles.len(), 1, "one bundle file written");
    assert!(std::fs::read_to_string(&bundles[0])
        .unwrap()
        .starts_with("hairspring-bundle v2"));
}

#[test]
fn test_passes_the_fixed_target_with_exit_0() {
    let d = scratch("pass");
    let o = hairspring(
        &d,
        &[
            "test",
            "pubsub-atomic",
            "--seed",
            "1",
            "--budget-steps",
            "20000",
        ],
    );
    assert_eq!(o.status.code(), Some(0), "{}{}", out(&o), err(&o));
    assert!(out(&o).contains("PASSED"));
}

#[test]
fn machine_readable_formats_are_valid() {
    let d = scratch("formats");
    let j = hairspring(
        &d,
        &["test", "lock-lease", "--seed", "7", "--format", "json"],
    );
    let v: serde_json::Value = serde_json::from_str(&out(&j)).expect("json output parses");
    assert_eq!(v[0]["target"], "lock-lease");
    assert_eq!(v[0]["outcome"]["status"], "failed");
    let x = hairspring(
        &d,
        &["test", "lock-lease", "--seed", "7", "--format", "junit"],
    );
    assert!(out(&x).starts_with("<?xml") && out(&x).contains("<failure"));
    let s = hairspring(
        &d,
        &["test", "lock-lease", "--seed", "7", "--format", "sarif"],
    );
    let v: serde_json::Value = serde_json::from_str(&out(&s)).unwrap();
    assert_eq!(v["version"], "2.1.0");
}

#[test]
fn replay_reproduces_a_bundle_file_and_exits_1() {
    let d = scratch("replay");
    hairspring(&d, &["test", "pubsub-buggy", "--seed", "5"]);
    let file = std::fs::read_dir(d.join(".hairspring/bundles"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let o = hairspring(&d, &["replay", file.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1), "{}{}", out(&o), err(&o));
    assert!(
        out(&o).contains("reproduced") && out(&o).contains("Deliver"),
        "{}",
        out(&o)
    );
}

#[test]
fn replay_rejects_garbage_with_exit_2() {
    let d = scratch("garbage");
    std::fs::write(d.join("bad.hairspring"), "not a bundle").unwrap();
    let o = hairspring(&d, &["replay", "bad.hairspring"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("bundle"), "{}", err(&o));
}

#[test]
fn results_and_show_read_back_stored_runs() {
    let d = scratch("results");
    hairspring(&d, &["test", "lock-lease", "--seed", "7"]);
    let o = hairspring(&d, &["results"]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    let line = out(&o);
    assert!(
        line.contains("lock-lease") && line.contains("failed"),
        "{line}"
    );
    let id = line
        .split_whitespace()
        .find(|w| w.starts_with("run_"))
        .expect("run id printed")
        .to_string();
    let shown = hairspring(&d, &["show", &id]);
    assert_eq!(shown.status.code(), Some(0));
    assert!(out(&shown).contains("FAILED") && out(&shown).contains("hairspring-bundle"));
    assert_eq!(
        hairspring(&d, &["show", "run_doesnotexist"]).status.code(),
        Some(2)
    );
}

/// Splits `hairspring 0.1.0 (f819c1a 2026-10-24)` into the crate version and the text inside the brackets.
fn parse_version_line(line: &str) -> (String, String) {
    let rest = line
        .strip_prefix("hairspring ")
        .unwrap_or_else(|| panic!("{line:?}"));
    let (version, bracketed) = rest.split_once(' ').unwrap_or_else(|| panic!("{line:?}"));
    let build = bracketed
        .strip_prefix('(')
        .and_then(|b| b.strip_suffix(')'))
        .unwrap_or_else(|| panic!("{line:?}"));
    (version.to_string(), build.to_string())
}

/// The full commit and commit date git reports for this checkout, or None when git is absent or does not track this crate.
fn checkout_commit_and_date() -> Option<(String, String)> {
    let dir = env!("CARGO_MANIFEST_DIR");
    let git = |args: &[&str]| {
        let o = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .ok()?;
        o.status
            .success()
            .then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    git(&["ls-files", "--error-unmatch", "Cargo.toml"])?;
    Some((
        git(&["rev-parse", "HEAD"])?,
        git(&["show", "-s", "--format=%cs", "HEAD"])?,
    ))
}

#[test]
fn version_prints_the_crate_version_then_the_build_commit_and_date() {
    let d = scratch("version");
    for flag in ["--version", "-V"] {
        let o = hairspring(&d, &[flag]);
        assert_eq!(o.status.code(), Some(0), "{}", err(&o));
        let text = out(&o);
        let line = text.lines().next().unwrap_or_default();
        assert_eq!(text, format!("{line}\n"), "one line only: {text:?}");
        let (version, build) = parse_version_line(line);
        assert_eq!(version, env!("CARGO_PKG_VERSION"), "{line}");

        if build == "unknown" {
            assert!(
                checkout_commit_and_date().is_none(),
                "git knows the commit but the binary does not: {line}"
            );
            continue;
        }
        let (commit, date) = build.split_once(' ').unwrap_or_else(|| panic!("{line}"));
        assert_eq!(commit.len(), 7, "{line}");
        assert!(
            commit
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
            "{line}"
        );
        let date_shape = date.len() == 10
            && date.char_indices().all(|(i, c)| {
                if i == 4 || i == 7 {
                    c == '-'
                } else {
                    c.is_ascii_digit()
                }
            });
        assert!(date_shape || date == "unknown", "{line}");
        // A release build names its commit through HAIRSPRING_BUILD_COMMIT; otherwise it is this checkout's HEAD.
        if option_env!("HAIRSPRING_BUILD_COMMIT").is_none() {
            if let Some((head, head_date)) = checkout_commit_and_date() {
                assert_eq!(commit, &head[..7], "{line}");
                assert_eq!(date, head_date, "{line}");
            }
        }
    }
}

#[test]
fn doctor_passes_for_demo_targets() {
    let d = scratch("doctor");
    let o = hairspring(
        &d,
        &["doctor", "lock-lease", "--seeds", "3", "--steps", "40"],
    );
    assert_eq!(o.status.code(), Some(0), "{}{}", out(&o), err(&o));
    assert!(out(&o).contains("deterministic"));
}

#[test]
fn doctor_process_backend_reports_a_missing_hermit_and_exits_4() {
    // A Hermit that is not there blocks the backend on every platform, so the verdict does not depend on the host.
    let d = scratch("doctor-backend");
    let missing = d.join("no-such-dir").join("hermit");
    let o = Command::new(env!("CARGO_BIN_EXE_hairspring"))
        .args(["doctor", "--process-backend"])
        .current_dir(&d)
        .env("HAIRSPRING_HERMIT", &missing)
        .output()
        .expect("binary runs");
    let s = out(&o);
    assert_eq!(o.status.code(), Some(4), "{s}{}", err(&o));
    assert!(s.contains("result: CANNOT RUN"), "{s}");
    assert!(s.contains(&missing.display().to_string()), "{s}");
    assert!(s.contains("platform"), "{s}");
}

fn doctor_with_missing_hermit(d: &std::path::Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_hairspring"))
        .arg("doctor")
        .args(args)
        .current_dir(d)
        .env("HAIRSPRING_HERMIT", d.join("no-such-dir").join("hermit"))
        .output()
        .expect("binary runs")
}

#[test]
fn doctor_backend_hermit_is_byte_identical_to_the_process_backend_flag() {
    let d = scratch("doctor-backend-hermit");
    let flag = doctor_with_missing_hermit(&d, &["--process-backend"]);
    let named = doctor_with_missing_hermit(&d, &["--backend", "hermit"]);
    assert_eq!(
        named.status.code(),
        Some(4),
        "{}{}",
        out(&named),
        err(&named)
    );
    assert_eq!(named.status.code(), flag.status.code());
    assert_eq!(named.stdout, flag.stdout);
    assert_eq!(named.stderr, flag.stderr);
}

#[test]
fn doctor_backend_sim_is_ready_and_exits_0() {
    let d = scratch("doctor-backend-sim");
    let o = doctor_with_missing_hermit(&d, &["--backend", "sim"]);
    assert_eq!(o.status.code(), Some(0), "{}{}", out(&o), err(&o));
    assert!(out(&o).contains("result: ok:"), "{}", out(&o));
}

#[test]
fn doctor_backend_unknown_lists_the_available_names_and_exits_2() {
    let d = scratch("doctor-backend-unknown");
    let o = doctor_with_missing_hermit(&d, &["--backend", "qemu"]);
    assert_eq!(o.status.code(), Some(2), "{}{}", out(&o), err(&o));
    assert!(out(&o).is_empty(), "{}", out(&o));
    assert!(
        err(&o).contains(&format!(
            "unknown backend `qemu`; available: sim, hermit, wasm{}",
            if cfg!(feature = "dhyve") {
                ", dhyve"
            } else {
                ""
            }
        )),
        "{}",
        err(&o)
    );
}

#[cfg(not(feature = "dhyve"))]
#[test]
fn doctor_backend_dhyve_is_unknown_in_a_build_without_the_feature() {
    // The default build names no dhyve backend anywhere: the id is as unknown as any other.
    let d = scratch("doctor-backend-dhyve-absent");
    let o = doctor_with_missing_hermit(&d, &["--backend", "dhyve"]);
    assert_eq!(o.status.code(), Some(2), "{}{}", out(&o), err(&o));
    assert!(out(&o).is_empty(), "{}", out(&o));
    assert_eq!(
        err(&o).trim_end(),
        "error: invalid request: unknown backend `dhyve`; available: sim, hermit, wasm",
        "{}",
        err(&o)
    );
}

#[cfg(all(feature = "dhyve", not(target_os = "freebsd")))]
#[test]
fn doctor_backend_dhyve_off_freebsd_says_not_supported_and_exits_4() {
    let d = scratch("doctor-backend-dhyve-here");
    let o = doctor_with_missing_hermit(&d, &["--backend", "dhyve"]);
    let s = out(&o);
    assert_eq!(o.status.code(), Some(4), "{s}{}", err(&o));
    assert!(err(&o).is_empty(), "{}", err(&o));
    assert!(s.contains("result: CANNOT RUN the dhyve backend"), "{s}");
    assert!(s.contains("FreeBSD 15 on x86-64"), "{s}");
    // The shared "deterministic over N seeds" line is never reached from here, and no count is called reproduced.
    for word in ["deterministic", "reproduced"] {
        assert!(!s.to_lowercase().contains(word), "{s}");
    }
    assert!(
        s.contains(&format!(
            "{}/{}",
            std::env::consts::OS,
            std::env::consts::ARCH
        )),
        "{s}"
    );
}

#[test]
fn doctor_refuses_both_backend_flags_together() {
    let d = scratch("doctor-backend-both");
    let o = doctor_with_missing_hermit(&d, &["--backend", "sim", "--process-backend"]);
    assert_eq!(o.status.code(), Some(2), "{}{}", out(&o), err(&o));
}

#[test]
fn init_writes_a_config_once() {
    let d = scratch("init");
    assert_eq!(hairspring(&d, &["init"]).status.code(), Some(0));
    let text = std::fs::read_to_string(d.join("hairspring.toml")).unwrap();
    assert!(text.contains("[target."));
    let again = hairspring(&d, &["init"]);
    assert_eq!(again.status.code(), Some(2), "refuses to overwrite");
    assert_eq!(
        std::fs::read_to_string(d.join("hairspring.toml")).unwrap(),
        text
    );
    // the generated file is itself valid
    assert_eq!(hairspring(&d, &["targets"]).status.code(), Some(0));
}

#[test]
fn unknown_target_and_bad_config_exit_2() {
    let d = scratch("errors");
    let o = hairspring(&d, &["test", "no-such-target"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("no-such-target"));
    std::fs::write(d.join("hairspring.toml"), "[target.x]\nkind = \"sim\"\n").unwrap();
    let o = hairspring(&d, &["targets"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("sim"), "{}", err(&o));
}

#[test]
fn config_file_targets_are_runnable_aliases() {
    let d = scratch("alias");
    std::fs::write(d.join("hairspring.toml"), "[target.my-lock]\nkind = \"sim\"\nsim = \"lock-lease\"\n[target.my-lock.budget]\nmax_steps = 100000\n").unwrap();
    let o = hairspring(&d, &["test", "my-lock", "--seed", "7"]);
    assert_eq!(o.status.code(), Some(1), "{}{}", out(&o), err(&o));
    assert!(out(&o).contains("my-lock"));
}

// ---- serve / worker / mcp / token ----
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

struct Guard(Child);
impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn spawn(dir: &Path, args: &[&str], envs: &[(&str, &str)]) -> Guard {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_hairspring"));
    cmd.args(args)
        .current_dir(dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::piped());
    for (k, v) in envs {
        cmd.env(k, v);
    }
    Guard(cmd.spawn().expect("spawn"))
}

/// Reads stdout lines until one contains `needle`, with a timeout.
fn wait_for_line(g: &mut Guard, needle: &str) -> String {
    let stdout = g.0.stdout.take().expect("stdout piped");
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(line) if line.contains(needle) => return line,
            Ok(_) => continue,
            Err(_) => panic!("never saw `{needle}` in output"),
        }
    }
}

fn http(method: &str, url: &str, token: Option<&str>, body: Option<&str>) -> (u16, String) {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .into();
    let mut resp = match method {
        "GET" => {
            let mut r = agent.get(url);
            if let Some(t) = token {
                r = r.header("Authorization", format!("Bearer {t}"));
            }
            r.call()
        }
        _ => {
            let mut r = agent.post(url).header("Content-Type", "application/json");
            if let Some(t) = token {
                r = r.header("Authorization", format!("Bearer {t}"));
            }
            r.send(body.unwrap_or("{}"))
        }
    }
    .expect("http ok");
    (
        resp.status().as_u16(),
        resp.body_mut().read_to_string().unwrap_or_default(),
    )
}

fn url_of(line: &str) -> String {
    line.split_whitespace()
        .find(|w| w.starts_with("http://"))
        .expect("url in line")
        .to_string()
}

#[test]
fn serve_runs_a_run_end_to_end_over_http() {
    let d = scratch("serve");
    let mut g = spawn(&d, &["serve", "--addr", "127.0.0.1:0"], &[]);
    let base = url_of(&wait_for_line(&mut g, "listening on"));
    assert_eq!(
        http("GET", &format!("{base}/api/health"), None, None).0,
        200
    );
    let (status, body) = http(
        "POST",
        &format!("{base}/api/runs"),
        None,
        Some("{\"target\":\"lock-lease\",\"seed\":7}"),
    );
    assert_eq!(status, 201, "{body}");
    let id = serde_json::from_str::<serde_json::Value>(&body).unwrap()["run"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let (_, b) = http("GET", &format!("{base}/api/runs/{id}"), None, None);
        if serde_json::from_str::<serde_json::Value>(&b).unwrap()["run"]["state"] == "failed" {
            break;
        }
        assert!(Instant::now() < deadline, "run never finished: {b}");
        std::thread::sleep(Duration::from_millis(100));
    }
    // results persisted by the server are visible to the CLI afterwards
    assert!(out(&hairspring(&d, &["results"])).contains("lock-lease"));
}

#[test]
fn serve_refuses_a_public_address_without_tokens() {
    let d = scratch("serve-public");
    let o = hairspring(&d, &["serve", "--addr", "0.0.0.0:0"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("token"), "{}", err(&o));
}

#[test]
fn serve_enforces_tokens_from_the_environment() {
    let d = scratch("serve-auth");
    let tok = "env-token-0123456789abcdef";
    let mut g = spawn(
        &d,
        &["serve", "--addr", "127.0.0.1:0"],
        &[("HAIRSPRING_TOKENS", &format!("{tok}:admin"))],
    );
    let base = url_of(&wait_for_line(&mut g, "listening on"));
    assert_eq!(
        http("GET", &format!("{base}/api/targets"), None, None).0,
        401
    );
    assert_eq!(
        http("GET", &format!("{base}/api/targets"), Some(tok), None).0,
        200
    );
}

/// Collects the server's standard error lines on a thread, so a test can look for a log line.
fn collect_stderr(g: &mut Guard) -> std::sync::mpsc::Receiver<String> {
    let stderr = g.0.stderr.take().expect("stderr piped");
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    rx
}

#[test]
fn a_tokens_file_with_old_and_labelled_lines_serves_the_label_to_its_own_token_and_logs_no_token() {
    let d = scratch("serve-labels");
    let old = "old-token-0123456789abcdef";
    let ci = "ci-token-0123456789abcdef";
    let file = d.join("tokens");
    std::fs::write(&file, format!("# comment\n{old}:read\n\n{ci}:run ci bot\n")).unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let mut g = spawn(
        &d,
        &[
            "serve",
            "--addr",
            "127.0.0.1:0",
            "--tokens-file",
            file.to_str().unwrap(),
        ],
        &[],
    );
    let stderr = collect_stderr(&mut g);
    let base = url_of(&wait_for_line(&mut g, "listening on"));

    let (status, body) = http("GET", &format!("{base}/api/me"), Some(old), None);
    assert_eq!(status, 200);
    assert!(!body.contains("label"), "{body}");
    let (_, body) = http("GET", &format!("{base}/api/me"), Some(ci), None);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&body).unwrap()["label"],
        "ci bot"
    );

    let (status, body) = http(
        "POST",
        &format!("{base}/api/runs"),
        Some(ci),
        Some("{\"target\":\"lock-lease\",\"seed\":7}"),
    );
    assert_eq!(status, 201, "{body}");
    let mut seen = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let line = stderr.recv_timeout(left).expect("a created-by log line");
        seen.push(line.clone());
        if line.contains(" created by ci bot (t:") {
            break;
        }
    }
    assert!(
        seen.iter().all(|l| !l.contains(ci) && !l.contains(old)),
        "{seen:?}"
    );
}

/// Every stderr line up to and including the first one that contains `needle`.
fn stderr_until(rx: &std::sync::mpsc::Receiver<String>, needle: &str) -> Vec<String> {
    let mut seen = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let line = rx
            .recv_timeout(left)
            .unwrap_or_else(|_| panic!("never saw `{needle}`; saw {seen:?}"));
        seen.push(line.clone());
        if line.contains(needle) {
            return seen;
        }
    }
}

#[test]
fn replay_register_and_trust_are_logged_with_the_label_and_never_the_token() {
    let d = scratch("serve-label-logs");
    let (read, run, admin) = (
        "read-token-0123456789abcdef",
        "run-token-0123456789abcdef",
        "admin-token-0123456789abcdef",
    );
    let mut g = spawn(
        &d,
        &["serve", "--addr", "127.0.0.1:0", "--workers", "0"],
        &[(
            "HAIRSPRING_TOKENS",
            &format!("{read}:read,{run}:run ci bot,{admin}:admin alice"),
        )],
    );
    let stderr = collect_stderr(&mut g);
    let base = url_of(&wait_for_line(&mut g, "listening on"));
    let post = |path: &str, token: &str, body: &str| {
        http("POST", &format!("{base}{path}"), Some(token), Some(body))
    };

    // Requests that never reach a replay slot must not be logged as a replay starting.
    assert_eq!(post("/api/replay", read, "{\"bundle\":\"x\"}").0, 403);
    assert_eq!(post("/api/replay", run, "not json").0, 400);
    assert_eq!(post("/api/replay", run, "{\"bundle\":\"garbage\"}").0, 400);
    let (status, body) = post("/api/worker/register", run, "{\"name\":\"w1\"}");
    assert_eq!(status, 200, "{body}");
    let worker = serde_json::from_str::<serde_json::Value>(&body).unwrap()["worker_id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        post(
            &format!("/api/workers/{worker}/trust"),
            run,
            "{\"trusted\":true}"
        )
        .0,
        403
    );
    assert_eq!(
        post(
            &format!("/api/workers/{worker}/trust"),
            admin,
            "{\"trusted\":true}"
        )
        .0,
        200
    );

    let seen = stderr_until(&stderr, " trust set to true by alice (t:");
    let has = |needle: &str| seen.iter().filter(|l| l.contains(needle)).count();
    assert_eq!(has("replay started by ci bot (t:"), 1, "{seen:?}");
    assert_eq!(has(&format!("worker {worker} registered by ci bot (t:")), 1);
    assert_eq!(has("trust set to"), 1, "{seen:?}");
    assert_eq!(has("replay started"), 1, "{seen:?}");
    assert!(
        seen.iter()
            .all(|l| ![read, run, admin].iter().any(|t| l.contains(t))),
        "{seen:?}"
    );
}

#[test]
fn serve_refuses_a_label_that_holds_a_token_and_does_not_print_the_token() {
    let d = scratch("serve-bad-label");
    let tok = "env-token-0123456789abcdef";
    let o = {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_hairspring"));
        cmd.args(["serve", "--addr", "127.0.0.1:0"])
            .current_dir(&d)
            .env("HAIRSPRING_TOKENS", format!("{tok}:admin {tok}"));
        cmd.output().expect("run")
    };
    assert_eq!(o.status.code(), Some(2));
    assert!(err(&o).contains("label"), "{}", err(&o));
    assert!(!err(&o).contains(tok) && !out(&o).contains(tok));
}

#[test]
fn token_command_prints_distinct_strong_tokens() {
    let d = scratch("token");
    let a = out(&hairspring(&d, &["token", "--role", "run"]));
    let b = out(&hairspring(&d, &["token", "--role", "run"]));
    let tok = |s: &str| {
        s.split_whitespace()
            .find(|w| w.contains(":run"))
            .map(|w| w.trim_start_matches("HAIRSPRING_TOKENS=").to_string())
            .unwrap_or_default()
    };
    let (ta, tb) = (tok(&a), tok(&b));
    assert!(ta.len() >= 40 && ta.ends_with(":run"), "{a}");
    assert_ne!(ta, tb);
    assert_eq!(
        hairspring(&d, &["token", "--role", "root"]).status.code(),
        Some(2)
    );
}

#[test]
fn mcp_stdio_serves_the_agent_loop() {
    let d = scratch("mcp");
    let mut g = spawn(&d, &["mcp"], &[]);
    let mut stdin = g.0.stdin.take().unwrap();
    let msgs = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"start_run","arguments":{"target":"lock-lease","seed":7}}}"#,
    ];
    for m in msgs {
        writeln!(stdin, "{m}").unwrap();
    }
    drop(stdin);
    let reader = BufReader::new(g.0.stdout.take().unwrap());
    let lines: Vec<serde_json::Value> = reader
        .lines()
        .map_while(Result::ok)
        .map(|l| serde_json::from_str(&l).unwrap())
        .collect();
    assert_eq!(
        lines.len(),
        2,
        "one reply per request, none for the notification"
    );
    assert_eq!(lines[0]["result"]["serverInfo"]["name"], "hairspring");
    assert_eq!(
        lines[1]["result"]["structuredContent"]["run"]["state"],
        "failed"
    );
}

#[test]
fn a_cli_worker_executes_runs_for_a_server_without_embedded_workers() {
    let d = scratch("worker");
    let tok = "worker-token-0123456789abcdef";
    let mut srv = spawn(
        &d,
        &["serve", "--addr", "127.0.0.1:0", "--workers", "0"],
        &[("HAIRSPRING_TOKENS", &format!("{tok}:admin"))],
    );
    let base = url_of(&wait_for_line(&mut srv, "listening on"));
    let mut worker = spawn(
        &d,
        &["worker", "--server", &base, "--poll-ms", "50"],
        &[("HAIRSPRING_TOKEN", tok)],
    );
    // Printed once the server has accepted the registration.
    wait_for_line(&mut worker, "serving");
    let (_, workers) = http("GET", &format!("{base}/api/workers"), Some(tok), None);
    let workers: serde_json::Value = serde_json::from_str(&workers).unwrap();
    let backends = &workers["workers"][0]["capabilities"]["backends"];
    let names: Vec<&str> = backends
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b.as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"sim") && names.contains(&"wasm"),
        "{workers}"
    );
    // On FreeBSD it depends on how the machine is set up.
    assert!(
        cfg!(target_os = "freebsd") || !names.contains(&"dhyve"),
        "a backend this machine cannot run is not named: {workers}"
    );
    let (status, body) = http(
        "POST",
        &format!("{base}/api/runs"),
        Some(tok),
        Some("{\"target\":\"pubsub-buggy\",\"seed\":5}"),
    );
    assert_eq!(status, 201, "{body}");
    let id = serde_json::from_str::<serde_json::Value>(&body).unwrap()["run"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let (_, b) = http("GET", &format!("{base}/api/runs/{id}"), Some(tok), None);
        if serde_json::from_str::<serde_json::Value>(&b).unwrap()["run"]["state"] == "failed" {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "worker never completed the run: {b}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_worker_that_cannot_register_does_not_say_it_is_serving() {
    let d = scratch("worker-unreachable");
    // A port that was free a moment ago: connections are refused, so registration keeps retrying.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let base = format!("http://127.0.0.1:{port}");
    let mut worker = Command::new(env!("CARGO_BIN_EXE_hairspring"))
        .args(["worker", "--server", &base, "--poll-ms", "50"])
        .current_dir(&d)
        .env("HAIRSPRING_TOKEN", "worker-token-0123456789abcdef")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn");
    std::thread::sleep(Duration::from_millis(1500));
    let _ = worker.kill();
    let output = worker.wait_with_output().unwrap();
    let stdout = out(&output);
    assert!(!stdout.contains("serving"), "{stdout}");
    assert!(
        err(&output).contains("registration failed"),
        "{}",
        err(&output)
    );
}

#[test]
fn a_worker_token_file_in_the_servers_format_is_refused_with_the_reason() {
    let d = scratch("worker-token-file");
    let cases = [
        ("role", "worker-token-0123456789abcdef:run\n"),
        (
            "lines",
            "worker-token-0123456789abcdef\nsecond-token-0123456789abcdef\n",
        ),
    ];
    for (name, text) in cases {
        let file = d.join(name);
        std::fs::write(&file, text).unwrap();
        let o = hairspring(
            &d,
            &[
                "worker",
                "--server",
                "http://127.0.0.1:9",
                "--token-file",
                file.to_str().unwrap(),
            ],
        );
        assert_eq!(o.status.code(), Some(2), "{name}: {}{}", out(&o), err(&o));
        assert!(
            err(&o).contains("the worker token file must contain one bare token")
                && err(&o).contains("token:role lines"),
            "{name}: {}",
            err(&o)
        );
        assert!(!out(&o).contains("serving"), "{name}: {}", out(&o));
    }
}

// ---- process targets via the Hermit backend (fake hermit) ----
fn write_exe(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, body).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn process_project(name: &str) -> (PathBuf, String) {
    let d = scratch(name);
    let fake = d.join("fake-hermit");
    write_exe(&fake, "#!/bin/sh\nshift\nseed=0\nwhile [ \"$1\" != \"--\" ]; do case \"$1\" in --sched-seed=*) seed=${1#--sched-seed=};; esac; shift; done\nshift\nFAKE_SCHED_SEED=$seed exec \"$@\"\n");
    std::fs::write(
        d.join("hairspring.toml"),
        "[target.svc]\nkind = \"process\"\ncommand = [\"/bin/sh\", \"-c\", \"[ $((FAKE_SCHED_SEED % 5)) -eq 3 ] && { echo 'HAIRSPRING_VIOLATION: lost update'; exit 1; }; echo ok\"]\n[target.svc.budget]\nmax_trials = 20\n",
    )
    .unwrap();
    let path = fake.to_str().unwrap().to_string();
    (d, path)
}

fn hairspring_env(dir: &Path, args: &[&str], hermit: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_hairspring"))
        .args(args)
        .current_dir(dir)
        .env("HAIRSPRING_HERMIT", hermit)
        .output()
        .expect("binary runs")
}

#[test]
fn process_targets_are_explored_replayed_and_checked_through_the_cli() {
    let (d, hermit) = process_project("proc");
    let o = hairspring_env(&d, &["test", "svc", "--seed", "1"], &hermit);
    assert_eq!(o.status.code(), Some(1), "{}{}", out(&o), err(&o));
    let s = out(&o);
    assert!(
        s.contains("FAILED")
            && s.contains("sched-seed 3")
            && s.contains("lost update")
            && s.contains("backend=hermit"),
        "{s}"
    );
    let file = std::fs::read_dir(d.join(".hairspring/bundles"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let r = hairspring_env(&d, &["replay", file.to_str().unwrap()], &hermit);
    assert_eq!(r.status.code(), Some(1), "{}{}", out(&r), err(&r));
    assert!(
        out(&r).contains("output matches the recording: yes"),
        "{}",
        out(&r)
    );
    let doc = hairspring_env(&d, &["doctor", "svc", "--seeds", "3"], &hermit);
    assert_eq!(doc.status.code(), Some(0), "{}{}", out(&doc), err(&doc));
}

#[test]
fn process_targets_report_a_missing_hermit_clearly() {
    let (d, _) = process_project("noherm");
    let o = hairspring_env(&d, &["test", "svc"], "/definitely/not/hermit");
    assert_eq!(o.status.code(), Some(2), "{}{}", out(&o), err(&o));
    assert!(
        out(&o).contains("hermit executable not found")
            || err(&o).contains("hermit executable not found"),
        "{}{}",
        out(&o),
        err(&o)
    );
}

#[test]
fn a_process_target_whose_program_is_missing_is_a_configuration_error_not_a_failure() {
    let (d, hermit) = process_project("noprog");
    std::fs::write(
        d.join("hairspring.toml"),
        "[target.svc]\nkind = \"process\"\ncommand = [\"/definitely/not/a/program\", \"--flag\"]\n[target.svc.budget]\nmax_trials = 3\n",
    )
    .unwrap();
    let o = hairspring_env(&d, &["test", "svc"], &hermit);
    let both = format!("{}{}", out(&o), err(&o));
    assert_eq!(o.status.code(), Some(2), "{both}");
    assert!(
        both.contains("target svc: program /definitely/not/a/program not found or not executable"),
        "{both}"
    );
    assert!(!both.contains("FAILED"), "{both}");
    assert!(!both.contains("exit code 127"), "{both}");
    assert!(
        !d.join(".hairspring/bundles").exists(),
        "no bundle for a configuration error"
    );
}

#[test]
fn hermits_own_program_not_found_is_a_configuration_error() {
    let (d, _) = process_project("hermit-127");
    // Says what the pinned Hermit says when a program is missing inside the guest (for example under a --mount).
    let fake = d.join("refusing-hermit");
    write_exe(
        &fake,
        "#!/bin/sh\necho 'Error: Program /opt/app/svc does not exist or is not accessible. Check the path and any --mount or --bind target.' >&2\nexit 127\n",
    );
    std::fs::write(
        d.join("hairspring.toml"),
        "[target.svc]\nkind = \"process\"\ncommand = [\"/opt/app/svc\"]\nhermit_args = [\"--mount=type=bind,source=/srv/app,target=/opt/app\"]\n[target.svc.budget]\nmax_trials = 3\n",
    )
    .unwrap();
    let o = hairspring_env(&d, &["test", "svc"], fake.to_str().unwrap());
    let both = format!("{}{}", out(&o), err(&o));
    assert_eq!(o.status.code(), Some(2), "{both}");
    assert!(
        both.contains("target svc: program /opt/app/svc not found or not executable"),
        "{both}"
    );
    assert!(!both.contains("FAILED"), "{both}");
}

#[test]
fn a_program_that_exits_127_itself_is_still_a_failure() {
    let (d, hermit) = process_project("guest-127");
    std::fs::write(
        d.join("hairspring.toml"),
        "[target.svc]\nkind = \"process\"\ncommand = [\"/bin/sh\", \"-c\", \"echo 'sh: helper: not found' >&2; exit 127\"]\n[target.svc.budget]\nmax_trials = 2\n",
    )
    .unwrap();
    let o = hairspring_env(&d, &["test", "svc"], &hermit);
    assert_eq!(o.status.code(), Some(1), "{}{}", out(&o), err(&o));
    assert!(out(&o).contains("FAILED"), "{}", out(&o));
}

#[test]
fn a_program_that_prints_hermits_words_about_another_program_is_still_a_failure() {
    let (d, hermit) = process_project("guest-says-missing");
    std::fs::write(
        d.join("hairspring.toml"),
        "[target.svc]\nkind = \"process\"\ncommand = [\"/bin/sh\", \"-c\", \"echo 'Error: Program /opt/other does not exist or is not accessible.' >&2; exit 127\"]\n[target.svc.budget]\nmax_trials = 2\n",
    )
    .unwrap();
    let o = hairspring_env(&d, &["test", "svc"], &hermit);
    let both = format!("{}{}", out(&o), err(&o));
    assert_eq!(o.status.code(), Some(1), "{both}");
    assert!(out(&o).contains("FAILED"), "{both}");
    assert!(!both.contains("not found or not executable"), "{both}");
}

#[test]
fn hermit_args_that_change_the_guest_view_only_warn_about_a_program_missing_on_the_host() {
    let (d, _) = process_project("guest-view");
    // Hermit would find the program through the PATH it is given; this one just passes.
    let fake = d.join("passing-hermit");
    write_exe(&fake, "#!/bin/sh\necho ok\n");
    std::fs::write(
        d.join("hairspring.toml"),
        "[target.svc]\nkind = \"process\"\ncommand = [\"mytool-not-on-this-host\"]\nhermit_args = [\"--env=PATH=/opt/tools\"]\n[target.svc.budget]\nmax_trials = 2\n",
    )
    .unwrap();
    let o = hairspring_env(&d, &["test", "svc"], fake.to_str().unwrap());
    assert_eq!(o.status.code(), Some(0), "{}{}", out(&o), err(&o));
    let warning = "could not find mytool-not-on-this-host on the host; Hermit's arguments change what the guest sees, so continuing";
    assert_eq!(err(&o).matches(warning).count(), 1, "{}", err(&o));
}

#[test]
fn a_process_target_with_a_relative_program_in_its_cwd_still_runs() {
    let (d, hermit) = process_project("relprog");
    std::fs::create_dir_all(d.join("app")).unwrap();
    write_exe(&d.join("app/svc"), "#!/bin/sh\necho ok\n");
    std::fs::write(
        d.join("hairspring.toml"),
        "[target.svc]\nkind = \"process\"\ncwd = \"app\"\ncommand = [\"./svc\"]\n[target.svc.budget]\nmax_trials = 2\n",
    )
    .unwrap();
    let o = hairspring_env(&d, &["test", "svc"], &hermit);
    assert_eq!(o.status.code(), Some(0), "{}{}", out(&o), err(&o));
}

// ---- wasm targets ----
const LOST_UPDATE_WAT: &str = r#"
(module
  (import "hairspring" "choose" (func $choose (param i32) (result i32)))
  (import "hairspring" "fail" (func $fail (param i32 i32)))
  (memory (export "memory") 1)
  (data (i32.const 0) "lost update")
  (global $bal (mut i32) (i32.const 100))
  (global $atmp (mut i32) (i32.const 0))
  (global $btmp (mut i32) (i32.const 0))
  (global $apc (mut i32) (i32.const 0))
  (global $bpc (mut i32) (i32.const 0))
  (func $step_a
    (if (i32.eqz (global.get $apc)) (then (global.set $atmp (global.get $bal)) (global.set $apc (i32.const 1)) (return)))
    (if (i32.eq (global.get $apc) (i32.const 1)) (then (global.set $bal (i32.add (global.get $atmp) (i32.const 10))) (global.set $apc (i32.const 2)))))
  (func $step_b
    (if (i32.eqz (global.get $bpc)) (then (global.set $btmp (global.get $bal)) (global.set $bpc (i32.const 1)) (return)))
    (if (i32.eq (global.get $bpc) (i32.const 1)) (then (global.set $bal (i32.add (global.get $btmp) (i32.const 10))) (global.set $bpc (i32.const 2)))))
  (func (export "run") (result i32)
    (block $done (loop $l
      (br_if $done (i32.and (i32.eq (global.get $apc) (i32.const 2)) (i32.eq (global.get $bpc) (i32.const 2))))
      (if (i32.eq (call $choose (i32.const 2)) (i32.const 0)) (then (call $step_a)) (else (call $step_b)))
      (br $l)))
    (if (i32.ne (global.get $bal) (i32.const 120)) (then (call $fail (i32.const 0) (i32.const 11))))
    (i32.const 0)))
"#;

#[test]
fn wasm_targets_are_explored_shrunk_and_replayed_through_the_cli() {
    let d = scratch("wasm");
    std::fs::write(d.join("lost.wat"), LOST_UPDATE_WAT).unwrap();
    std::fs::write(d.join("hairspring.toml"), "[target.bank]\nkind = \"wasm\"\nmodule = \"lost.wat\"\ndescription = \"two writers, lost update\"\n[target.bank.budget]\nmax_trials = 200\n").unwrap();
    let o = hairspring(&d, &["test", "bank", "--seed", "1"]);
    assert_eq!(o.status.code(), Some(1), "{}{}", out(&o), err(&o));
    let s = out(&o);
    assert!(
        s.contains("lost update") && s.contains("choose(2)") && s.contains("backend=wasm"),
        "{s}"
    );
    let file = std::fs::read_dir(d.join(".hairspring/bundles"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let r = hairspring(&d, &["replay", file.to_str().unwrap()]);
    assert_eq!(r.status.code(), Some(1), "{}{}", out(&r), err(&r));
    assert!(out(&r).contains("reproduced"));
    assert_eq!(
        hairspring(&d, &["doctor", "bank", "--seeds", "5"])
            .status
            .code(),
        Some(0)
    );
}

// ---- PostgreSQL (runs only with HAIRSPRING_TEST_PG_URL) ----
#[test]
fn the_database_can_be_postgres_selected_by_environment() {
    let Ok(url) = std::env::var("HAIRSPRING_TEST_PG_URL") else {
        eprintln!("skipped: set HAIRSPRING_TEST_PG_URL");
        return;
    };
    let d = scratch("pg");
    let schema = format!("cli_{}_{}", std::process::id(), hairspring_store::now_ms());
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_hairspring"))
            .args(args)
            .current_dir(&d)
            .env("HAIRSPRING_DATABASE_URL", &url)
            .env("HAIRSPRING_DATABASE_SCHEMA", &schema)
            .output()
            .expect("binary runs")
    };
    let o = run(&["test", "lock-lease", "--seed", "7"]);
    assert_eq!(o.status.code(), Some(1), "{}{}", out(&o), err(&o));
    assert!(
        !d.join(".hairspring/hairspring.db").exists(),
        "the local SQLite file must not be created when Postgres is configured"
    );
    let r = run(&["results"]);
    assert!(
        out(&r).contains("lock-lease") && out(&r).contains("failed"),
        "{}{}",
        out(&r),
        err(&r)
    );
    assert!(
        !err(&r).contains(&url) && !out(&r).contains(&url),
        "the connection URL (with its password) is never printed"
    );
}

#[test]
fn a_bad_database_url_fails_cleanly_without_echoing_secrets() {
    let d = scratch("pgbad");
    let o = Command::new(env!("CARGO_BIN_EXE_hairspring"))
        .args(["results"])
        .current_dir(&d)
        .env(
            "HAIRSPRING_DATABASE_URL",
            "postgres://user:topsecret-pw@127.0.0.1:1/nope",
        )
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
    assert!(!err(&o).contains("topsecret-pw"), "{}", err(&o));
}

#[cfg(feature = "dhyve")]
#[test]
fn confirm_on_a_dhyve_sweep_is_refused_before_any_run_starts() {
    let d = scratch("dhyve-confirm");
    std::fs::create_dir_all(d.join("root")).unwrap();
    std::fs::write(
        d.join("hairspring.toml"),
        "[target.t]\nkind = \"process\"\nbackend = \"dhyve\"\ncommand = [\"/x\"]\nrootfs = \"root\"\n",
    )
    .unwrap();
    let o = hairspring(
        &d,
        &[
            "test",
            "t",
            "--sweep",
            "--seeds",
            "1..3",
            "--confirm",
            "--format",
            "text",
        ],
    );
    assert_eq!(o.status.code(), Some(2), "{}{}", out(&o), err(&o));
    let e = err(&o);
    assert!(
        e.contains("--confirm is not available for target `t` on the dhyve backend"),
        "{e}"
    );
    assert!(
        e.contains("takes minutes") && e.contains("`hairspring confirm"),
        "{e}"
    );
    // Nothing ran: no run is stored.
    assert!(!out(&o).contains("sweeping"), "{}", out(&o));
}

#[test]
fn a_failure_whose_bundle_cannot_be_written_is_still_shown_with_its_run_and_the_write_error() {
    let d = scratch("unwritable-bundles");
    // A plain file where the directory should be: nothing can be created under it, as root or not.
    std::fs::write(d.join("not-a-dir"), b"x").unwrap();
    let o = hairspring(
        &d,
        &[
            "test",
            "lock-lease",
            "--seed",
            "7",
            "--bundle-dir",
            "not-a-dir/bundles",
        ],
    );
    let (stdout, stderr) = (out(&o), err(&o));
    // The run found a violation and could not keep its bundle: the error status wins over the violation status.
    assert_eq!(o.status.code(), Some(2), "{stdout}{stderr}");
    assert!(
        stdout.contains("FAILED") && stdout.contains("lock-lease"),
        "{stdout}"
    );
    assert!(stdout.contains("seed=7"), "{stdout}");
    assert!(
        stderr.contains("cannot create") && stderr.contains("not-a-dir"),
        "{stderr}"
    );
    let run_id = stderr
        .split_whitespace()
        .find(|w| w.starts_with("run_"))
        .unwrap_or_else(|| panic!("no run id in: {stderr}"))
        .trim_end_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .to_string();
    let shown = hairspring(&d, &["show", &run_id]);
    assert_eq!(
        shown.status.code(),
        Some(0),
        "{}{}",
        out(&shown),
        err(&shown)
    );
}
