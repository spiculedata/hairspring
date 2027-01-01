//! `/api/runs/ID/experiments` and `/api/experiments/ID`: who may use them, what is recorded, and what is refused. The backend here
//! only answers; the machine side has its own tests, and `dhyve_exec.rs` of the command line runs the whole way.
use hairspring_engine::ask::{Answer, AnswerLine, End, What};
use hairspring_engine::backend::{Backend, Progress, RunRequest};
use hairspring_engine::backend_info::TargetService;
use hairspring_engine::branch::{BranchReceipt, ReachedStep, SavedPoint};
use hairspring_engine::config::{Budget, Config, TargetKind, TargetSpec};
use hairspring_engine::engine::Engine;
use hairspring_engine::report::{ReplayOutcome, RunOutcome};
use hairspring_engine::trial_log::{ReportedVerdict, TrialReport};
use hairspring_engine::EngineError;
use hairspring_server::{start, Auth, RunningServer, ServerConfig};
use hairspring_service::{Service, StartRun};
use hairspring_store::{RunState, SqliteStore, Store};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const READ: &str = "read-token-0123456789abcdef";
const RUN: &str = "run-token-0123456789abcdef0";
const ADMIN: &str = "admin-token-0123456789abcdef";
const PAGE: &[u8] = b"<script>alert(1)</script>\x00\xff";

/// Answers a command with two lines and a copy with `PAGE`. `held` makes the command `wait`, and an ordinary run,
/// wait for a word.
struct Answers {
    runs: Arc<AtomicUsize>,
    ran: Arc<AtomicUsize>,
    held: Mutex<Receiver<()>>,
}

impl Backend for Answers {
    fn id(&self) -> &'static str {
        "dhyve"
    }
    fn supports(&self, kind: &TargetKind) -> bool {
        matches!(
            kind,
            TargetKind::Process { .. } | TargetKind::Compose { .. }
        )
    }
    fn services(&self, spec: &TargetSpec) -> Option<Vec<TargetService>> {
        let named = |name: &str| TargetService {
            name: name.into(),
            test: false,
            networks: vec![],
            after: vec![],
        };
        matches!(spec.kind, TargetKind::Compose { .. }).then(|| vec![named("db"), named("web")])
    }
    fn takes_branches(&self) -> bool {
        true
    }
    fn run(
        &self,
        _: &TargetSpec,
        req: &RunRequest,
        _: Budget,
        go_on: &mut dyn FnMut(Progress) -> bool,
    ) -> Result<RunOutcome, EngineError> {
        let Some(asked) = req.branch.as_ref() else {
            self.runs.fetch_add(1, Ordering::SeqCst);
            let _ = self.held.lock().unwrap().recv();
            return Ok(RunOutcome::passed(0, 1, 5));
        };
        let ask = asked.ask.as_ref().expect("only experiments branch here");
        self.ran.fetch_add(1, Ordering::SeqCst);
        let done = |bytes| End::Done {
            code: 7,
            signal: 0,
            bytes,
            cut: false,
            late: false,
        };
        let line = |stderr, text: &[u8]| AnswerLine {
            stderr,
            text: text.to_vec(),
        };
        let (end, lines, file) = match &ask.what {
            What::Run(c) if c[0] == "broken" => {
                return Err(EngineError::Backend("no machine\nsecond line".into()))
            }
            What::Run(c) if c[0] == "until-stopped" => {
                let said = || Progress {
                    steps: 0,
                    trials: 0,
                    message: String::new(),
                    input_id: None,
                };
                while go_on(said()) {
                    std::thread::sleep(Duration::from_millis(10));
                }
                return Ok(RunOutcome::error("cancelled"));
            }
            What::Run(c) if c[0] == "none" => {
                let step = "exec".into();
                (End::NotDone { step, errno: 2 }, vec![], vec![])
            }
            What::Run(c) => {
                if c[0] == "wait" {
                    let _ = self.held.lock().unwrap().recv();
                }
                let out = line(false, b"<b>\x1b[31m\xe2\x80\xaex");
                (done(20), vec![out, line(true, b"careful")], vec![])
            }
            What::Copy(_) => (done(PAGE.len() as u32), vec![], PAGE.to_vec()),
        };
        let mut outcome = RunOutcome::passed(0, 0, 0);
        outcome.saved_point = Some(SavedPoint {
            answer: Some(Answer { end, lines, file }),
            branch: Some(BranchReceipt {
                run_id: asked.run_id.clone(),
                trial: asked.trial,
                checked: true,
                same_devices: true,
                steps: vec![ReachedStep {
                    seed: 7,
                    branches: 500,
                    behaviour: "b7".into(),
                }],
                line: None,
            }),
            ..point()
        });
        Ok(outcome)
    }
    fn replay(
        &self,
        _: &TargetSpec,
        _: &hairspring_core::bundle::Bundle,
    ) -> Result<ReplayOutcome, EngineError> {
        Err(EngineError::Backend("not here".into()))
    }
}

fn point() -> SavedPoint {
    SavedPoint {
        input_id: "0123456789ab".repeat(6)[..64].into(),
        save_count: 9,
        branch: None,
        lines: vec![],
        answer: None,
    }
}

struct Rig {
    /// Dropped before the server, which waits for its worker: a test that fails then ends.
    go: Sender<()>,
    server: RunningServer,
    run: String,
    store: Arc<SqliteStore>,
    ran: Arc<AtomicUsize>,
    /// The ordinary runs that were started.
    runs: Arc<AtomicUsize>,
}

fn config(on: bool, workers: usize) -> ServerConfig {
    let auth = Auth::from_spec(&format!("{READ}:read,{RUN}:run,{ADMIN}:admin Ops")).unwrap();
    let mut cfg = ServerConfig::new("127.0.0.1:0".parse().unwrap(), auth);
    cfg.embedded_workers = workers;
    cfg.rate_limit_per_min = 0;
    cfg.allow_exec = on;
    cfg
}

/// A server with one finished run, whose trial was run by a worker of this machine, or by a remote one.
fn rig(cfg: ServerConfig, remote: bool) -> Rig {
    rig_of(cfg, remote, false)
}

fn rig_of(cfg: ServerConfig, remote: bool, compose: bool) -> Rig {
    let (go, held) = channel();
    let ran = Arc::new(AtomicUsize::new(0));
    let runs = Arc::new(AtomicUsize::new(0));
    let registry = Arc::new(hairspring_engine::demos::default_registry());
    let config = Config::parse(match compose {
        false => "[target.p]\nkind = \"process\"\nbackend = \"dhyve\"\nrootfs = \"r\"\ncommand = [\"/p\"]\nbranch_points = true\n",
        true => "[target.p]\nkind = \"compose\"\nbackend = \"dhyve\"\npack = \"/srv/shop.hspack\"\nbranch_points = true\n",
    })
    .unwrap();
    let engine = Engine::new(registry, config).with_backend(Arc::new(Answers {
        ran: ran.clone(),
        runs: runs.clone(),
        held: Mutex::new(held),
    }));
    let store = Arc::new(SqliteStore::open_in_memory().unwrap());
    let svc = Service::new(store.clone());
    let request = StartRun {
        target: "p".into(),
        seed: Some(7),
        budget: None,
    };
    let run = svc.start_run(&engine, &request).unwrap();
    let worker = match remote {
        true => svc.register_remote_worker("far", "{}").unwrap().0.id,
        false => Service::local_worker_id(),
    };
    let job = svc.lease(&worker).unwrap().unwrap();
    let outcome = RunOutcome {
        trial_log: vec![TrialReport {
            behaviour_hash: Some("b7".into()),
            ..TrialReport::without_events(0, 7, ReportedVerdict::Pass, "", 1)
        }],
        saved_point: Some(point()),
        ..RunOutcome::passed(0, 1, 5)
    };
    svc.complete(&job.job_id, &worker, &outcome).unwrap();
    Rig {
        server: start(cfg, svc, engine).expect("server starts"),
        run: run.id,
        store,
        ran,
        runs,
        go,
    }
}

struct Reply {
    status: u16,
    head: std::collections::BTreeMap<String, String>,
    bytes: Vec<u8>,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.bytes).unwrap_or(Value::Null)
    }
}

impl Rig {
    fn call(&self, token: Option<&str>, path: &str, body: Option<&str>) -> Reply {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(30)))
            .http_status_as_error(false)
            .build()
            .into();
        let url = format!("http://{}{path}", self.server.addr());
        let bearer = token.map(|t| format!("Bearer {t}"));
        let mut resp = match body {
            Some(b) => {
                let mut r = agent.post(url).header("Content-Type", "application/json");
                if let Some(b) = bearer {
                    r = r.header("Authorization", b);
                }
                r.send(b)
            }
            None => {
                let mut r = agent.get(url);
                if let Some(b) = bearer {
                    r = r.header("Authorization", b);
                }
                r.call()
            }
        }
        .expect("transport ok");
        let head = resp.headers().iter();
        let head = head
            .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
            .collect();
        Reply {
            status: resp.status().as_u16(),
            head,
            bytes: resp.body_mut().read_to_vec().unwrap(),
        }
    }

    fn path(&self) -> String {
        format!("/api/runs/{}/experiments", self.run)
    }

    fn post(&self, body: Value) -> Reply {
        self.call(Some(ADMIN), &self.path(), Some(&body.to_string()))
    }

    fn started(&self, body: Value) -> String {
        let r = self.post(body);
        assert_eq!(r.status, 202, "{}", r.json());
        let e = &r.json()["experiment"];
        assert_eq!(
            (&e["state"], &e["experiment"]),
            (&json!("running"), &json!(true))
        );
        e["id"].as_str().unwrap().to_string()
    }

    fn get(&self, id: &str) -> Value {
        let r = self.call(Some(ADMIN), &format!("/api/experiments/{id}"), None);
        assert_eq!(r.status, 200);
        r.json()
    }

    fn ended(&self, id: &str) -> Value {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let v = self.get(id);
            if v["experiment"]["state"] != "running" {
                return v;
            }
            assert!(Instant::now() < until, "{v}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Starts an ordinary run for the server's worker.
    fn start_run(&self) -> String {
        let body = json!({"target": "p", "seed": 9}).to_string();
        let r = self.call(Some(RUN), "/api/runs", Some(&body));
        assert_eq!(r.status, 201, "{}", r.json());
        r.json()["run"]["id"].as_str().unwrap().to_string()
    }

    fn until_passed(&self, id: &str) {
        until("the run has passed", || {
            self.store.get_run(id).unwrap().unwrap().state == RunState::Passed
        });
    }

    fn records(&self) -> usize {
        self.store.list_experiments(&self.run, 100).unwrap().len()
    }
}

fn until(what: &str, is: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !is() {
        assert!(Instant::now() < end, "not in time: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn run(command: &[&str]) -> Value {
    json!({"trial": 0, "at": {"branches": 500}, "command": command})
}

fn copy(path: &str) -> Value {
    json!({"trial": 0, "at": {"branches": 500}, "copy": path})
}

#[test]
fn only_the_admin_role_may_use_any_of_it() {
    let rig = rig(config(true, 1), false);
    let id = rig.started(run(&["ls"]));
    rig.ended(&id);
    let (list, body) = (rig.path(), run(&["ls"]).to_string());
    let one = format!("/api/experiments/{id}");
    let file = format!("{one}/file");
    for (token, status) in [
        (None, 401),
        (Some("nobody-0123456789abcdef"), 401),
        (Some(READ), 403),
        (Some(RUN), 403),
    ] {
        // A body that cannot be read tells such a caller nothing either.
        for body in [body.as_str(), "{", "{\"trial\":0}"] {
            assert_eq!(rig.call(token, &list, Some(body)).status, status);
        }
        for path in [&list, &one, &file] {
            assert_eq!(rig.call(token, path, None).status, status, "{path}");
        }
    }
    assert_eq!((rig.ran.load(Ordering::SeqCst), rig.records()), (1, 1));
    let me = |token| rig.call(Some(token), "/api/me", None).json();
    assert_eq!(me(ADMIN)["can"]["exec"], true);
    assert_eq!(me(ADMIN)["exec"]["max_running"], 1);
    for token in [READ, RUN] {
        assert!(me(token)["can"].get("exec").is_none() && me(token).get("exec").is_none());
    }
}

#[test]
fn it_is_off_unless_it_was_turned_on_and_cannot_be_on_without_tokens() {
    assert!(!ServerConfig::new("127.0.0.1:0".parse().unwrap(), Auth::open()).allow_exec);
    let rig = rig(config(false, 1), false);
    let r = rig.post(run(&["ls"]));
    assert_eq!(
        (r.status, &r.json()["code"]),
        (403, &json!("exec_disabled"))
    );
    assert_eq!((rig.ran.load(Ordering::SeqCst), rig.records()), (0, 0));
    let listed = rig.call(Some(ADMIN), &rig.path(), None).json();
    assert_eq!(listed, json!({"enabled": false, "experiments": []}));
    assert!(rig.call(Some(ADMIN), "/api/me", None).json()["can"]
        .get("exec")
        .is_none());

    let mut open = config(true, 1);
    open.auth = Auth::open();
    let registry = Arc::new(hairspring_engine::demos::default_registry());
    let engine = Engine::new(registry.clone(), Config::from_registry(&registry));
    let svc = Service::new(Arc::new(SqliteStore::open_in_memory().unwrap()));
    let why = start(open, svc, engine).err().expect("refused").to_string();
    assert!(why.contains("need API tokens"), "{why}");
}

#[test]
fn who_asked_for_what_and_how_it_ended_are_recorded_and_the_output_is_not() {
    let rig = rig(config(true, 1), false);
    let id = rig.started(run(&["psql", "-c", "select 1"]));
    let v = rig.ended(&id);
    let e = &v["experiment"];
    assert!(e["who"].as_str().unwrap().starts_with("Ops ("), "{e}");
    assert_eq!(e["request"]["command"][2], "select 1");
    assert_eq!(e["request"]["at"]["branches"], 500);
    assert_eq!(
        (&e["end"]["code"], &e["end"]["branches"]),
        (&json!(7), &json!(500))
    );
    assert_eq!(e["state"], "ended");
    assert!(e["finished_at"].as_i64().unwrap() >= e["started_at"].as_i64().unwrap());
    // Text of the guest's is a JSON string without what could change the display of it.
    let lines =
        json!([{"stream": "out", "text": "<b>?[31m?x"}, {"stream": "err", "text": "careful"}]);
    assert_eq!(v["answer"]["lines"], lines);
    let stored = rig.store.get_experiment(&id).unwrap().unwrap();
    assert!(!format!("{stored:?}").contains("careful"));
    assert!(!format!("{stored:?}").contains(ADMIN));

    let v = rig.ended(&rig.started(run(&["none"])));
    let why = v["experiment"]["end"]["why"].as_str().unwrap();
    assert!(why.contains("no such program"), "{v}");
    let v = rig.ended(&rig.started(run(&["broken"])));
    assert_eq!(v["error"], v["experiment"]["end"]["error"]);
    assert!(v["error"].as_str().unwrap().contains("no machine"), "{v}");
    assert!(!v["error"].as_str().unwrap().contains('\n'));

    let listed = rig.call(Some(ADMIN), &rig.path(), None).json();
    assert_eq!(listed["enabled"], true);
    assert_eq!(listed["experiments"].as_array().unwrap().len(), 3);
    assert_eq!(listed["experiments"][2]["id"], id.as_str());
}

#[test]
fn a_file_is_a_download_of_bytes_and_never_a_page() {
    let rig = rig(config(true, 1), false);
    let id = rig.started(copy("/var/www/index.html"));
    let v = rig.ended(&id);
    assert_eq!(v["answer"], json!({"lines": [], "file_bytes": PAGE.len()}));
    assert_eq!(
        v["experiment"]["end"]["file_sha256"]
            .as_str()
            .unwrap()
            .len(),
        64
    );
    let r = rig.call(Some(ADMIN), &format!("/api/experiments/{id}/file"), None);
    assert_eq!((r.status, r.bytes.as_slice()), (200, PAGE));
    for (name, value) in [
        ("content-type", "application/octet-stream".to_string()),
        (
            "content-disposition",
            format!("attachment; filename=\"{id}.bin\""),
        ),
        ("x-content-type-options", "nosniff".into()),
        ("content-security-policy", "sandbox".into()),
        ("cache-control", "no-store".into()),
    ] {
        assert_eq!(r.head.get(name), Some(&value), "{name}");
    }
    let command = rig.started(run(&["ls"]));
    rig.ended(&command);
    for none in [&command, "exp_0123456789abcdef", "x"] {
        let r = rig.call(Some(ADMIN), &format!("/api/experiments/{none}/file"), None);
        assert_eq!(r.status, 404);
    }
}

#[test]
fn nothing_runs_when_it_cannot_be_recorded() {
    let rig = rig(config(true, 1), false);
    let sql = "CREATE TABLE experiments (something_else)";
    rig.store.with_connection(|c| c.execute_batch(sql).unwrap());
    let r = rig.post(run(&["ls"]));
    assert_eq!(
        (r.status, r.json()),
        (500, json!({"error": "internal error"}))
    );
    assert_eq!(rig.ran.load(Ordering::SeqCst), 0);
    // The place is free again.
    assert_eq!(rig.post(run(&["ls"])).status, 500);
}

#[test]
fn an_answer_whose_end_cannot_be_recorded_is_not_given() {
    let rig = rig(config(true, 1), false);
    let id = rig.started(run(&["wait"]));
    let sql =
        "CREATE TRIGGER t BEFORE UPDATE ON experiments BEGIN SELECT RAISE(ABORT, 'full'); END";
    rig.store.with_connection(|c| c.execute_batch(sql).unwrap());
    rig.go.send(()).unwrap();
    let v = rig.ended(&id);
    assert_eq!(v["experiment"]["state"], "interrupted");
    assert!(
        v.get("answer").is_none() && !v.to_string().contains("careful"),
        "{v}"
    );
    assert!(
        v["error"].as_str().unwrap().contains("could not record"),
        "{v}"
    );
}

#[test]
fn one_runs_at_a_time_and_the_next_is_refused_and_not_queued() {
    let rig = rig(config(true, 1), false);
    let id = rig.started(run(&["wait"]));
    let busy = rig.post(run(&["ls"]));
    assert_eq!(busy.status, 429);
    assert!(busy.head.contains_key("retry-after"));
    assert_eq!(rig.get(&id)["experiment"]["state"], "running");
    assert_eq!(rig.records(), 1);
    rig.go.send(()).unwrap();
    rig.ended(&id);
    let next = rig.started(run(&["ls"]));
    rig.ended(&next);
    assert_eq!(rig.ran.load(Ordering::SeqCst), 2);
}

#[test]
fn what_is_too_large_too_long_or_unknown_is_refused_before_it_is_recorded() {
    let rig = rig(config(true, 1), false);
    let with = |more: Value| {
        let mut v = run(&["ls"]);
        v.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        v
    };
    for (body, status) in [
        (with(json!({"time_ms": 10_001})), 400),
        (with(json!({"output_kib": 257})), 400),
        (with(json!({"copy": "/a"})), 400),
        (with(json!({"service": "db"})), 400),
        (with(json!({"trial": 9})), 404),
        (with(json!({"at": {"branches": 0}})), 400),
        (run(&[&"a".repeat(9000)]), 400),
        (run(&[&"a".repeat(70_000)]), 413),
        (copy("etc/passwd"), 400),
    ] {
        let r = rig.post(body.clone());
        assert_eq!(r.status, status, "{}", r.json());
    }
    let body = run(&["ls"]).to_string();
    for path in [
        "/api/runs/run_0123456789abcdef/experiments",
        "/api/runs/x/experiments",
    ] {
        assert_eq!(rig.call(Some(ADMIN), path, Some(&body)).status, 404);
    }
    assert_eq!((rig.ran.load(Ordering::SeqCst), rig.records()), (0, 0));
}

#[test]
fn in_a_project_the_service_is_named_and_recorded_or_nothing_starts() {
    let rig = rig_of(config(true, 1), false, true);
    let within = |mut body: Value, service: &str| {
        body["service"] = json!(service);
        body
    };
    for (body, part) in [
        (run(&["ls"]), "name the one to use, `db`, `web`"),
        (copy("/a"), "name the one to use, `db`, `web`"),
        (within(run(&["ls"]), "dbs"), "no service of that name"),
    ] {
        let r = rig.post(body);
        assert_eq!(r.status, 400, "{}", r.json());
        let why = r.json()["error"].as_str().unwrap().to_string();
        assert!(why.contains(part), "{why}");
    }
    assert_eq!((rig.ran.load(Ordering::SeqCst), rig.records()), (0, 0));
    for token in [READ, RUN] {
        let body = within(run(&["ls"]), "db").to_string();
        assert_eq!(rig.call(Some(token), &rig.path(), Some(&body)).status, 403);
    }
    for body in [within(run(&["ls"]), "db"), within(copy("/a"), "web")] {
        let id = rig.started(body.clone());
        let v = rig.ended(&id);
        assert_eq!(v["experiment"]["request"]["service"], body["service"]);
        assert_eq!(v["experiment"]["end"]["code"], 7, "{v}");
    }
}

#[test]
fn a_service_is_refused_for_a_target_that_is_one_program() {
    let rig = rig(config(true, 1), false);
    let mut body = run(&["ls"]);
    body["service"] = json!("db");
    let r = rig.post(body);
    assert_eq!(r.status, 400, "{}", r.json());
    let why = r.json()["error"].as_str().unwrap().to_string();
    assert!(why.contains("has no services"), "{why}");
    assert_eq!((rig.ran.load(Ordering::SeqCst), rig.records()), (0, 0));
}

#[test]
fn what_belongs_to_a_remote_worker_is_refused_in_words() {
    let only_remote = rig(config(true, 0), false);
    let r = only_remote.post(run(&["ls"]));
    assert_eq!((r.status, &r.json()["code"]), (409, &json!("exec_remote")));
    assert!(r.json()["error"]
        .as_str()
        .unwrap()
        .contains("remote workers"));
    assert_eq!(
        only_remote
            .call(Some(ADMIN), &only_remote.path(), None)
            .json()["enabled"],
        false
    );
    let me = only_remote.call(Some(ADMIN), "/api/me", None).json();
    assert!(me["can"].get("exec").is_none() && me.get("exec").is_none());
    assert_eq!(only_remote.records(), 0);

    let far = rig(config(true, 1), true);
    let r = far.post(run(&["ls"]));
    assert_eq!(r.status, 400);
    assert!(
        r.json()["error"]
            .as_str()
            .unwrap()
            .contains("remote worker"),
        "{}",
        r.json()
    );
    assert_eq!((far.ran.load(Ordering::SeqCst), far.records()), (0, 0));
}

#[test]
fn an_agent_over_mcp_has_no_tool_for_it() {
    let rig = rig(config(true, 1), false);
    let ask = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}).to_string();
    let r = rig.call(Some(ADMIN), "/mcp", Some(&ask));
    let tools = r.json()["result"]["tools"].as_array().unwrap().clone();
    assert!(!tools.is_empty());
    for tool in &tools {
        let name = tool["name"].as_str().unwrap();
        for word in ["exec", "experiment", "copy", "command"] {
            assert!(!name.contains(word), "{name}");
        }
    }
}

#[test]
fn an_experiment_and_a_run_of_the_servers_workers_never_go_side_by_side() {
    let rig = rig(config(true, 1), false);
    let first = rig.start_run();
    until("the run goes", || rig.runs.load(Ordering::SeqCst) == 1);
    let r = rig.post(run(&["ls"]));
    assert_eq!(
        (r.status, &r.json()["code"]),
        (409, &json!("exec_host_busy"))
    );
    let why = r.json()["error"].to_string();
    assert!(why.contains("a run of the dhyve backend"), "{why}");
    assert_eq!((rig.ran.load(Ordering::SeqCst), rig.records()), (0, 0));
    rig.go.send(()).unwrap();
    rig.until_passed(&first);

    let id = rig.started(run(&["wait"]));
    let second = rig.start_run();
    // Several times as long as an idle worker waits before it looks for a job.
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(rig.runs.load(Ordering::SeqCst), 1, "the run waits");
    rig.go.send(()).unwrap();
    assert_eq!(rig.ended(&id)["experiment"]["state"], "ended");
    rig.go.send(()).unwrap();
    rig.until_passed(&second);
}

#[test]
fn a_client_that_leaves_early_leaves_no_record_of_something_that_never_ran() {
    use std::io::Write;
    let rig = rig(config(true, 1), false);
    let body = run(&["ls"]).to_string();
    let head = format!(
        "POST {} HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {ADMIN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        rig.path(),
        body.len()
    );
    for n in 0..100 {
        let mut c = std::net::TcpStream::connect(rig.server.addr()).unwrap();
        c.write_all(format!("{head}{body}").as_bytes()).unwrap();
        std::thread::sleep(Duration::from_micros(n * 20));
        drop(c);
        std::thread::sleep(Duration::from_millis(10));
    }
    until("every record has its end", || {
        let all = rig.store.list_experiments(&rig.run, 1000).unwrap();
        !all.is_empty() && all.iter().all(|e| e.end_json.is_some())
    });
    assert_eq!(
        rig.store.list_experiments(&rig.run, 1000).unwrap().len(),
        rig.ran.load(Ordering::SeqCst)
    );
}

#[test]
fn a_run_that_waits_for_an_experiment_is_not_started_by_stopping_the_server() {
    let rig = rig(config(true, 1), false);
    rig.started(run(&["until-stopped"]));
    let waiting = rig.start_run();
    let state = || rig.store.get_run(&waiting).unwrap().unwrap().state;
    until("a worker has the run", || state() == RunState::Running);
    // A run that is started all the same ends at once, so that the test does.
    drop(rig.go);
    rig.server.shutdown();
    assert_eq!(rig.runs.load(Ordering::SeqCst), 0, "it was started");
    assert_eq!(
        rig.store.queued_job_count().unwrap(),
        1,
        "for the next server"
    );
    let state = rig.store.get_run(&waiting).unwrap().unwrap().state;
    assert!(!state.is_terminal(), "{state:?}");
}
