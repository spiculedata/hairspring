//! `hairspring exec` and `hairspring copy` through the real command line against the stand-in VM programs, with the local store. Build
//! the stand-ins first (see dhyve_ready.rs).
#![cfg(all(unix, feature = "dhyve-fake"))]
mod common;
use common::dhyve::{text, Rig};
use std::os::unix::fs::PermissionsExt;

const CONFIG: &str = "[target.t]\nkind = \"process\"\nbackend = \"dhyve\"\ncommand = [\"/bin/app\"]\nrootfs = \"rootfs\"\ntrial_timeout_secs = 3\ncheckpoint_at = \"ready\"\nbranch_points = true\n";
const PROGRAM: &str = "200 O started {seed}\n4000 O half way {seed}\n20000 exit\n";
const LOG: &str = ".hairspring/exec.log";

/// A rig whose run has seeds 101 to 104, and the id of the run.
fn rig(name: &str) -> (Rig, String) {
    let rig = Rig::new(name, &["user timeline"]);
    let put = |path: &str, bytes: &str| std::fs::write(rig.root.join(path), bytes).unwrap();
    put("hairspring.toml", CONFIG);
    put(
        "img/initrd",
        "busybox HS_SEED_READ init HS_READY_FILE HS_BRANCH HS_ASK_END end",
    );
    put("fake/timeline", PROGRAM);
    put("fake/ctl", "cpu_entry=long\n");
    let args = ["test", "t", "--sweep", "--seeds", "101..105"];
    let o = rig.command(&args).output().unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let said = text(&rig.command(&["results"]).output().unwrap());
    let id = said.split_whitespace().find(|w| w.starts_with("run_"));
    let id = id.unwrap_or_else(|| panic!("{said}")).to_string();
    (rig, id)
}

/// One of the two commands with the switch on, after the guest was told what to answer.
fn use_it(rig: &Rig, answer: &str, args: &[&str]) -> (Option<i32>, String) {
    std::fs::write(rig.root.join("fake/ask_answer"), answer).unwrap();
    let mut c = rig.command(args);
    let o = c.env("HAIRSPRING_ALLOW_EXEC", "1").output().unwrap();
    (o.status.code(), text(&o))
}

fn exec<'a>(run: &'a str, command: &[&'a str]) -> Vec<&'a str> {
    let head = ["exec", run, "--trial", "1", "--at", "5000", "--"];
    [&head, command].concat()
}

fn copy<'a>(run: &'a str, more: &[&'a str]) -> Vec<&'a str> {
    [
        &["copy", run, "--trial", "1", "--after-line", "half way"],
        more,
    ]
    .concat()
}

fn starts(rig: &Rig) -> usize {
    let log = std::fs::read_to_string(rig.root.join("fake/starts.log")).unwrap();
    log.lines().count()
}

fn log(rig: &Rig) -> Vec<serde_json::Value> {
    std::fs::read_to_string(rig.root.join(LOG))
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn a_command_shows_its_output_as_an_experiment_and_stores_nothing() {
    let (rig, run) = rig("exec");
    let shown = |args: &[&str]| text(&rig.command(args).output().unwrap());
    let before = (shown(&["results"]), shown(&["show", &run]));
    let answer = "A name \\x1b[31m| id\nB careful\nHS_ASK_END 7 0 30 1 0\n";
    let (code, said) = use_it(&rig, answer, &exec(&run, &["psql", "-c", "select 1"]));
    assert_eq!(code, Some(0), "the command's own code is not ours: {said}");
    let head = format!("EXPERIMENT, not a test result: a copy of {run} trial 1 (seed 102), at 5000 branches after the save.");
    assert!(said.contains(&head), "{said}");
    assert!(
        said.contains("out | name ?[31m| id\nerr | careful\n"),
        "{said}"
    );
    assert!(
        said.contains("exit code: 7") && said.contains("is cut"),
        "{said}"
    );
    assert!(!said.contains('\u{1b}'));
    assert_eq!((shown(&["results"]), shown(&["show", &run])), before);

    let lines = log(&rig);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(lines[0]["event"], "start");
    assert_eq!(lines[0]["run"], run.as_str());
    assert_eq!(lines[0]["what"]["command"][2], "select 1");
    assert_eq!(
        (&lines[1]["event"], &lines[1]["code"]),
        (&"end".into(), &7.into())
    );
    let mode = std::fs::metadata(rig.root.join(LOG)).unwrap().permissions();
    assert_eq!(mode.mode() & 0o777, 0o600);

    let (code, said) = use_it(&rig, "HS_ASK_FAIL exec 2\n", &exec(&run, &["nothing"]));
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("no such program in the guest"), "{said}");
    assert_eq!(log(&rig)[3]["not_done"], "exec");
    let (_, said) = use_it(&rig, "HS_ASK_END 0 9 0 0 1\n", &exec(&run, &["sleep"]));
    assert!(said.contains("ended after its 5000 ms"), "{said}");
    let (_, said) = use_it(&rig, "HS_ASK_END 0 11 0 0 0\n", &exec(&run, &["crash"]));
    assert!(said.contains("ended by signal 11"), "{said}");
}

#[test]
fn without_the_switch_or_the_log_nothing_is_run() {
    let (rig, run) = rig("exec-off");
    let before = starts(&rig);
    for args in [exec(&run, &["ls"]), copy(&run, &["/a", "local"])] {
        for value in [None, Some("0"), Some("true")] {
            let mut c = rig.command(&args);
            c.env_remove("HAIRSPRING_ALLOW_EXEC");
            if let Some(value) = value {
                c.env("HAIRSPRING_ALLOW_EXEC", value);
            }
            let o = c.output().unwrap();
            assert_eq!(o.status.code(), Some(2));
            assert!(text(&o).contains("HAIRSPRING_ALLOW_EXEC=1"), "{}", text(&o));
        }
    }
    assert!(log(&rig).is_empty());
    std::fs::create_dir(rig.root.join(LOG)).unwrap();
    let (code, said) = use_it(&rig, "HS_ASK_END 0 0 0 0 0\n", &exec(&run, &["ls"]));
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("nothing was run"), "{said}");
    std::fs::remove_dir(rig.root.join(LOG)).unwrap();
    for (args, part) in [
        (vec!["exec", &run, "--trial", "1", "--", "ls"], "--at COUNT"),
        (
            vec!["exec", &run, "--trial", "9", "--at", "1", "--", "ls"],
            "trial 9",
        ),
        (
            vec!["exec", "run_no", "--trial", "1", "--at", "1", "--", "ls"],
            "run_no",
        ),
        (exec(&run, &[""]), "which command"),
        (copy(&run, &["etc/passwd", "local"]), "absolute"),
    ] {
        let (code, said) = use_it(&rig, "", &args);
        assert_eq!(code, Some(2), "{said}");
        assert!(said.contains(part), "{said}");
    }
    assert_eq!(starts(&rig), before, "no machine was started");
    assert!(log(&rig).is_empty());
}

#[test]
fn a_file_is_written_whole_to_the_one_place_that_was_named() {
    let (rig, run) = rig("exec-copy");
    let local = rig.root.join("local");
    let good = "F AP/+\nF Zg==\nHS_ASK_END 0 0 4 0 0\n";
    let args = copy(&run, &["/var/log/a b", "local"]);
    let (code, said) = use_it(&rig, good, &args);
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.contains("EXPERIMENT") && said.contains("wrote local (4 bytes"),
        "{said}"
    );
    assert_eq!(std::fs::read(&local).unwrap(), b"\x00\xff\xfef");
    let end = log(&rig).pop().unwrap();
    assert_eq!(end["file_sha256"].as_str().unwrap().len(), 64);
    assert_eq!(end["written"], true);
    let closed = rig.root.join("closed");
    std::fs::create_dir(&closed).unwrap();
    let mode = |m| std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(m)).unwrap();
    mode(0o555);
    let (code, said) = use_it(&rig, good, &copy(&run, &["/a", "closed/local"]));
    mode(0o755);
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("cannot write closed/local"), "{said}");
    assert!(!said.contains("EXPERIMENT"), "{said}");
    let end = log(&rig).pop().unwrap();
    assert_eq!(
        (&end["event"], &end["written"]),
        (&"end".into(), &false.into())
    );

    let before = starts(&rig);
    let (code, said) = use_it(&rig, good, &args);
    assert_eq!(code, Some(2));
    assert!(said.contains("exists already"), "{said}");
    std::os::unix::fs::symlink("local", rig.root.join("link")).unwrap();
    let (code, said) = use_it(&rig, good, &copy(&run, &["--overwrite", "/a", "link"]));
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("not a regular file"), "{said}");
    assert_eq!(starts(&rig), before, "refused before a machine was started");

    let again = copy(&run, &["--overwrite", "/a", "local"]);
    let (code, said) = use_it(&rig, "F Zg==\nHS_ASK_FAIL size 27\n", &again);
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("larger than"), "{said}");
    assert_eq!(std::fs::read(&local).unwrap().len(), 4, "left as it was");
    let (code, said) = use_it(&rig, "F Zg==\nHS_ASK_END 0 0 1 0 0\n", &again);
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(std::fs::read(&local).unwrap(), b"f");
}

const ADMIN: &str = "admin-token-0123456789abcdef";

struct Server {
    child: std::process::Child,
    base: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Server {
    fn new(rig: &Rig) -> Server {
        use std::io::BufRead;
        let mut c = rig.command(&["serve", "--addr", "127.0.0.1:0", "--allow-exec"]);
        c.env("HAIRSPRING_TOKENS", format!("{ADMIN}:admin Ops"));
        // The switch of the local commands is not the server's.
        c.env_remove("HAIRSPRING_ALLOW_EXEC");
        c.stdout(std::process::Stdio::piped());
        let mut child = c.spawn().unwrap();
        let mut lines = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
        let mut base = None;
        while let Some(Ok(line)) = lines.next() {
            if let Some(url) = line.split_whitespace().find(|w| w.starts_with("http://")) {
                base = Some(url.to_string());
            }
            if line.contains("EXPERIMENTAL: any admin token") {
                break;
            }
        }
        std::thread::spawn(move || for _ in lines {});
        let base = base.expect("it says where it listens");
        Server { child, base }
    }

    fn call(&self, path: &str, body: Option<&str>) -> (u16, String) {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(std::time::Duration::from_secs(30)))
            .build()
            .into();
        let (url, auth) = (format!("{}{path}", self.base), format!("Bearer {ADMIN}"));
        let resp = match body {
            None => agent.get(url).header("Authorization", auth).call(),
            Some(b) => agent
                .post(url)
                .header("Authorization", auth)
                .header("Content-Type", "application/json")
                .send(b),
        };
        let mut resp = resp.unwrap();
        let text = resp.body_mut().read_to_vec().unwrap();
        let text = String::from_utf8_lossy(&text).into_owned();
        (resp.status().as_u16(), text)
    }

    fn json(&self, path: &str, body: Option<&str>) -> serde_json::Value {
        let (_, text) = self.call(path, body);
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("{path}: {e}: {text}"))
    }

    /// Runs one to its end and gives what is shown of it.
    fn experiment(&self, run: &str, body: serde_json::Value) -> serde_json::Value {
        let started = self.json(
            &format!("/api/runs/{run}/experiments"),
            Some(&body.to_string()),
        );
        let id = started["experiment"]["id"].as_str();
        let id = id.unwrap_or_else(|| panic!("{started}"));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            let v = self.json(&format!("/api/experiments/{id}"), None);
            if v["experiment"]["state"] != "running" {
                return v;
            }
            assert!(std::time::Instant::now() < until, "{v}");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

/// `text` without what differs between two runs with the same result: ids, hashes and times.
fn masked(text: &str) -> String {
    let word = |w: &str| {
        let hex = w.len() >= 16 && w.chars().all(|c| c.is_ascii_hexdigit());
        hex || w.starts_with("run_") || w.starts_with("fail_") || w.parse::<f64>().is_ok()
    };
    text.split_inclusive(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '.')
        .map(|w| {
            let end =
                w.trim_end_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '.');
            match word(end) {
                true => format!("#{}", &w[end.len()..]),
                false => w.to_string(),
            }
        })
        .collect()
}

/// Everything here that shows results reads the same after an experiment as before it: each is compared by itself.
#[test]
fn an_experiment_on_the_server_is_in_no_rate_list_report_or_bundle() {
    let (rig, _) = rig("exec-serve");
    let modes = rig.root.join("fake/modes");
    std::fs::write(modes, "user timeline\ntimeline exit_odd\n").unwrap();
    // The first start of each use prepares; the others follow the second line. Of the seeds 101 to 104 two fail.
    let first_start = || {
        let _ = std::fs::remove_file(rig.root.join("fake/bhyve.count"));
    };
    let report = |format: &str| {
        first_start();
        let args = ["test", "t", "--sweep", "--seeds", "101..105", "--format"];
        let o = rig
            .command(&[&args[..], &[format]].concat())
            .output()
            .unwrap();
        assert_eq!(o.status.code(), Some(1), "{}", text(&o));
        masked(&String::from_utf8(o.stdout).unwrap())
    };
    let formats = ["text", "json", "junit", "sarif"];
    let reports: Vec<String> = formats.iter().map(|f| report(f)).collect();

    let server = Server::new(&rig);
    let newest = server.json("/api/runs", None);
    let run = newest["runs"][0]["id"].as_str().unwrap().to_string();
    let failures = server.json("/api/failures", None);
    let failure = &failures["failures"][0];
    let (fail, hash) = (
        failure["id"].as_str().unwrap().to_string(),
        failure["bundle_hash"].as_str().unwrap().to_string(),
    );
    let bundles = || {
        let dir = std::fs::read_dir(rig.root.join(".hairspring/bundles")).unwrap();
        let mut all: Vec<_> = dir.map(|e| e.unwrap().path()).collect();
        all.sort();
        let read = |p: &std::path::PathBuf| (p.clone(), std::fs::read(p).unwrap());
        all.iter().map(read).collect::<Vec<_>>()
    };
    let shown = || {
        let mut all = Vec::new();
        for args in [
            vec!["results"],
            vec!["results", "--json"],
            vec!["show", &run],
            vec!["show", &run, "--json"],
            vec!["bundle", "show", &hash],
            vec!["search-output", &run, "careful"],
            vec!["search-output", &run, "started", "--json"],
        ] {
            let o = rig.command(&args).output().unwrap();
            assert_ne!(o.status.code(), Some(2), "{args:?}: {}", text(&o));
            all.push((args.join(" "), text(&o)));
        }
        for path in [
            "/api/runs".to_string(),
            format!("/api/runs/{run}"),
            format!("/api/runs/{run}/points"),
            format!("/api/runs/{run}/properties"),
            format!("/api/runs/{run}/trials"),
            format!("/api/runs/{run}/trials/0"),
            format!("/api/runs/{run}/strip"),
            format!("/api/runs/{run}/coverage"),
            format!("/api/runs/{run}/output/search?q=careful"),
            "/api/failures".into(),
            format!("/api/failures/{fail}"),
            format!("/api/failures/{fail}/checks"),
            format!("/api/bundles/{hash}"),
            "/api/search?q=careful".into(),
            "/api/targets".into(),
        ] {
            let (status, body) = server.call(&path, None);
            assert_eq!(status, 200, "{path}: {body}");
            all.push((path, body));
        }
        all
    };
    let (before, files) = (shown(), bundles());

    // Trial 0 failed. The command prints and ends like a violation, which is nobody's finding.
    let answer = "B HAIRSPRING_VIOLATION: careful\nHS_ASK_END 1 0 40 0 0\n";
    std::fs::write(rig.root.join("fake/ask_answer"), answer).unwrap();
    first_start();
    let at = serde_json::json!({"trial": 0, "at": {"branches": 5000}, "command": ["ls"]});
    let v = server.experiment(&run, at);
    assert_eq!(v["experiment"]["end"]["code"], 1, "{v}");
    assert_eq!(v["experiment"]["end"]["branches"], 5000, "{v}");
    assert_eq!(
        v["answer"]["lines"][0]["text"],
        "HAIRSPRING_VIOLATION: careful"
    );
    let answer = "F PGI+\nHS_ASK_END 0 0 3 0 0\n";
    std::fs::write(rig.root.join("fake/ask_answer"), answer).unwrap();
    first_start();
    let after = serde_json::json!({"after_line": {"text": "half way", "occurrence": 1}});
    let v = server.experiment(
        &run,
        serde_json::json!({"trial": 0, "at": after, "copy": "/a.html"}),
    );
    let id = v["experiment"]["id"].as_str().unwrap();
    assert_eq!(
        server.call(&format!("/api/experiments/{id}/file"), None),
        (200, "<b>".into())
    );
    let listed = server.json(&format!("/api/runs/{run}/experiments"), None);
    assert_eq!(listed["experiments"].as_array().unwrap().len(), 2);
    assert!(!rig.root.join(LOG).exists(), "the record is the server's");

    for (was, is) in before.iter().zip(shown()) {
        assert_eq!(was, &is, "{}", was.0);
    }
    assert!(files == bundles());
    for (format, was) in formats.iter().zip(reports) {
        assert_eq!(report(format), was, "{format}");
    }
}

/// With a reason of its own, because such a project can be branched from.
#[test]
fn a_compose_project_is_refused_before_any_machine_starts() {
    let (rig, run) = rig("exec-compose");
    let before = starts(&rig);
    let compose = "[target.t]\nkind = \"compose\"\nbackend = \"dhyve\"\npack = \"shop.hspack\"\nbranch_points = true\n";
    std::fs::write(rig.root.join("hairspring.toml"), compose).unwrap();
    for args in [exec(&run, &["ls"]), copy(&run, &["/a", "local"])] {
        let (code, said) = use_it(&rig, "HS_ASK_END 0 0 0 0 0\n", &args);
        assert_eq!(code, Some(2), "{said}");
        assert!(
            said.contains("Compose project") && said.contains("not supported yet"),
            "{said}"
        );
    }
    assert_eq!(starts(&rig), before);
    assert!(log(&rig).is_empty());
    assert!(!rig.root.join("local").exists());
}
