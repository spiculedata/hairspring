use hairspring_engine::config::Config;
use hairspring_engine::demos::default_registry;
use hairspring_engine::engine::Engine;
use hairspring_engine::mode::RunMode;
use hairspring_mcp::{McpServer, ReplaySlots};
use hairspring_service::{Role, Service, StartRun};
use hairspring_store::{RunState, SqliteStore, Store};
use serde_json::{json, Value};
use std::sync::Arc;

fn server() -> McpServer {
    let registry = Arc::new(default_registry());
    let engine = Engine::new(registry.clone(), Config::from_registry(&registry));
    let store: Arc<dyn Store> = Arc::new(SqliteStore::open_in_memory().unwrap());
    McpServer::new(Service::new(store), engine, true)
}

fn rpc(s: &McpServer, role: Role, method: &str, params: Value) -> Value {
    let req = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
    let resp = s
        .handle_message(&req.to_string(), role)
        .expect("a response");
    serde_json::from_str(&resp).expect("response is JSON")
}

fn tool(s: &McpServer, role: Role, name: &str, args: Value) -> Value {
    rpc(
        s,
        role,
        "tools/call",
        json!({"name": name, "arguments": args}),
    )
}

fn structured(resp: &Value) -> &Value {
    assert!(resp["error"].is_null(), "unexpected rpc error: {resp}");
    assert_ne!(resp["result"]["isError"], json!(true), "tool error: {resp}");
    &resp["result"]["structuredContent"]
}

#[test]
fn initialize_negotiates_and_declares_capabilities() {
    let s = server();
    let r = rpc(
        &s,
        Role::Read,
        "initialize",
        json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}),
    );
    assert_eq!(r["result"]["serverInfo"]["name"], "hairspring");
    assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
    assert!(
        r["result"]["capabilities"]["tools"].is_object()
            && r["result"]["capabilities"]["resources"].is_object()
    );
    assert!(r["result"]["instructions"]
        .as_str()
        .unwrap()
        .contains("start_run"));
    let old = rpc(
        &s,
        Role::Read,
        "initialize",
        json!({"protocolVersion": "1999-01-01"}),
    );
    assert!(
        old["result"]["protocolVersion"]
            .as_str()
            .unwrap()
            .starts_with("20"),
        "falls back to a version we support"
    );
}

#[test]
fn notifications_get_no_response_and_ping_works() {
    let s = server();
    assert!(s
        .handle_message(
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
            Role::Read
        )
        .is_none());
    assert_eq!(rpc(&s, Role::Read, "ping", json!({}))["result"], json!({}));
}

#[test]
fn tools_list_has_schemas_and_expected_tools() {
    let s = server();
    let r = rpc(&s, Role::Read, "tools/list", json!({}));
    let tools = r["result"]["tools"].as_array().unwrap();
    let names: Vec<_> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    for n in [
        "list_targets",
        "start_run",
        "get_run",
        "list_runs",
        "list_failures",
        "get_failure",
        "replay_bundle",
        "cancel_run",
    ] {
        assert!(names.contains(&n), "{n} missing from {names:?}");
    }
    assert!(tools
        .iter()
        .all(|t| t["inputSchema"]["type"] == "object"
            && !t["description"].as_str().unwrap().is_empty()));
}

#[test]
fn list_targets_keeps_its_fields_and_adds_the_backend_and_its_capabilities() {
    let s = server();
    let r = tool(&s, Role::Read, "list_targets", json!({}));
    let target = structured(&r)["targets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "lock-lease")
        .expect("lock-lease is listed")
        .clone();
    for kept in ["name", "kind", "description", "budget"] {
        assert!(!target[kept].is_null(), "{kept} missing from {target}");
    }
    assert_eq!(target["kind"], "sim");
    assert_eq!(target["backend"], "sim");
    assert_eq!(
        target["capabilities"],
        json!({
            "replay": true,
            "confirm": false,
            "shrink": true,
            "strict_verify": false,
            "snapshot_branch": false,
            "fault_injection": false,
            "multi_process": false,
            "shared_start": false
        })
    );
}

#[test]
fn full_agent_loop_find_inspect_replay() {
    let s = server();
    let targets = tool(&s, Role::Run, "list_targets", json!({}));
    assert!(structured(&targets)["targets"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t["name"] == "lock-lease"));

    let run = tool(
        &s,
        Role::Run,
        "start_run",
        json!({"target": "lock-lease", "seed": 7, "wait": true}),
    );
    let run = structured(&run);
    assert_eq!(run["run"]["state"], "failed");
    let failure_id = run["failures"][0]["id"].as_str().unwrap().to_string();

    let f = tool(
        &s,
        Role::Read,
        "get_failure",
        json!({"failure_id": failure_id}),
    );
    let f = structured(&f);
    let steps = f["steps"].as_array().unwrap();
    assert!(
        !steps.is_empty() && steps.len() == f["record"]["shrunk_len"].as_u64().unwrap() as usize
    );
    assert!(
        f["explanation"]
            .as_str()
            .unwrap()
            .contains("Minimal reproduction"),
        "{}",
        f["explanation"]
    );
    let bundle = f["bundle"].as_str().unwrap().to_string();
    assert!(bundle.starts_with("hairspring-bundle v2"));

    let by_text = tool(&s, Role::Run, "replay_bundle", json!({"bundle": bundle}));
    assert_eq!(structured(&by_text)["reproduced"], json!(true));
    let hash = f["record"]["bundle_hash"].as_str().unwrap();
    let by_hash = tool(&s, Role::Run, "replay_bundle", json!({"bundle_hash": hash}));
    assert_eq!(structured(&by_hash)["reproduced"], json!(true));

    let got = tool(
        &s,
        Role::Read,
        "get_run",
        json!({"run_id": run["run"]["id"]}),
    );
    assert_eq!(structured(&got)["run"]["target"], "lock-lease");
    assert_eq!(
        structured(&tool(&s, Role::Read, "list_runs", json!({"limit": 5})))["runs"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        structured(&tool(&s, Role::Read, "list_failures", json!({})))["failures"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn passing_target_reports_passed() {
    let s = server();
    let r = tool(
        &s,
        Role::Run,
        "start_run",
        json!({"target": "pubsub-atomic", "seed": 1, "max_steps": 20000, "wait": true}),
    );
    assert_eq!(structured(&r)["run"]["state"], "passed");
}

#[test]
fn an_inline_start_run_leaves_another_runs_queued_job_alone() {
    let registry = Arc::new(default_registry());
    let engine = Engine::new(registry.clone(), Config::from_registry(&registry));
    let store: Arc<dyn Store> = Arc::new(SqliteStore::open_in_memory().unwrap());
    let queued = Service::new(store.clone())
        .start_run_with_mode(
            &engine,
            &StartRun {
                target: "pubsub-atomic".into(),
                seed: Some(1),
                budget: None,
            },
            RunMode::Sweep,
        )
        .unwrap()
        .id;
    let s = McpServer::new(Service::new(store.clone()), engine, true);
    let r = tool(
        &s,
        Role::Run,
        "start_run",
        json!({"target": "pubsub-atomic", "seed": 1, "max_steps": 20000}),
    );
    assert_eq!(structured(&r)["run"]["state"], "passed");
    let other = Service::new(store.clone())
        .get_run(&queued)
        .unwrap()
        .unwrap();
    assert_eq!(other.run.state, RunState::Queued, "{:?}", other.run);
    assert_eq!(other.run.trials, 0);
}

#[test]
fn read_only_role_cannot_start_or_cancel() {
    let s = server();
    for (name, args) in [
        ("start_run", json!({"target": "lock-lease"})),
        ("cancel_run", json!({"run_id": "run_x"})),
    ] {
        let r = tool(&s, Role::Read, name, args);
        assert_eq!(r["result"]["isError"], json!(true), "{name}: {r}");
        assert!(
            r["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("permission"),
            "{r}"
        );
    }
}

#[test]
fn bad_arguments_are_rejected_with_invalid_params() {
    let s = server();
    for args in [
        json!({}),
        json!({"target": 5}),
        json!({"target": "x".repeat(200)}),
        json!({"target": "lock-lease", "seed": "abc"}),
        json!({"target": "lock-lease", "max_steps": -1}),
    ] {
        let r = tool(&s, Role::Run, "start_run", args.clone());
        assert_eq!(r["error"]["code"], -32602, "{args}: {r}");
    }
    let r = tool(
        &s,
        Role::Read,
        "get_run",
        json!({"run_id": "../../etc/passwd"}),
    );
    assert_eq!(r["error"]["code"], -32602);
}

#[test]
fn domain_errors_are_tool_errors_not_protocol_errors() {
    let s = server();
    let r = tool(
        &s,
        Role::Run,
        "start_run",
        json!({"target": "no-such-target"}),
    );
    assert_eq!(r["result"]["isError"], json!(true));
    assert!(r["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("no-such-target"));
    let r = tool(
        &s,
        Role::Read,
        "get_run",
        json!({"run_id": "run_0123456789abcdef"}),
    );
    assert_eq!(r["result"]["isError"], json!(true));
    let r = tool(&s, Role::Run, "replay_bundle", json!({"bundle": "garbage"}));
    assert_eq!(r["result"]["isError"], json!(true));
}

#[test]
fn protocol_errors_have_standard_codes() {
    let s = server();
    assert_eq!(
        rpc(&s, Role::Read, "no/such/method", json!({}))["error"]["code"],
        -32601
    );
    assert_eq!(
        rpc(
            &s,
            Role::Read,
            "tools/call",
            json!({"name": "nope", "arguments": {}})
        )["error"]["code"],
        -32602
    );
    let bad: Value =
        serde_json::from_str(&s.handle_message("{not json", Role::Read).unwrap()).unwrap();
    assert_eq!(bad["error"]["code"], -32700);
    let bad: Value = serde_json::from_str(&s.handle_message("[1]", Role::Read).unwrap()).unwrap();
    assert!(bad.is_array() && bad[0]["error"]["code"] == -32600, "{bad}");
    let huge = "x".repeat(3 * 1024 * 1024);
    let bad: Value = serde_json::from_str(&s.handle_message(&huge, Role::Read).unwrap()).unwrap();
    assert_eq!(bad["error"]["code"], -32600);
}

#[test]
fn batches_are_answered_in_order_and_skip_notifications() {
    let s = server();
    let batch = json!([
        {"jsonrpc": "2.0", "id": 1, "method": "ping"},
        {"jsonrpc": "2.0", "method": "notifications/initialized"},
        {"jsonrpc": "2.0", "id": "b", "method": "tools/list"}
    ]);
    let resp: Value =
        serde_json::from_str(&s.handle_message(&batch.to_string(), Role::Read).unwrap()).unwrap();
    let arr = resp.as_array().unwrap();
    assert_eq!(arr.len(), 2);
    assert_eq!(
        (arr[0]["id"].clone(), arr[1]["id"].clone()),
        (json!(1), json!("b"))
    );
}

#[test]
fn resources_list_templates_and_read() {
    let s = server();
    let run = tool(
        &s,
        Role::Run,
        "start_run",
        json!({"target": "pubsub-buggy", "seed": 5, "wait": true}),
    );
    let run = structured(&run).clone();
    let id = run["run"]["id"].as_str().unwrap();
    let list = rpc(&s, Role::Read, "resources/list", json!({}));
    let uris: Vec<_> = list["result"]["resources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["uri"].as_str().unwrap().to_string())
        .collect();
    assert!(
        uris.contains(&format!("hairspring://runs/{id}")),
        "{uris:?}"
    );
    assert!(
        rpc(&s, Role::Read, "resources/templates/list", json!({}))["result"]["resourceTemplates"]
            .as_array()
            .unwrap()
            .len()
            >= 3
    );
    let read = rpc(
        &s,
        Role::Read,
        "resources/read",
        json!({"uri": format!("hairspring://runs/{id}")}),
    );
    let text = read["result"]["contents"][0]["text"].as_str().unwrap();
    assert!(serde_json::from_str::<Value>(text).unwrap()["run"]["target"] == "pubsub-buggy");
    let fid = run["failures"][0]["id"].as_str().unwrap();
    assert!(rpc(
        &s,
        Role::Read,
        "resources/read",
        json!({"uri": format!("hairspring://failures/{fid}")})
    )["result"]["contents"][0]["text"]
        .as_str()
        .unwrap()
        .contains("steps"));
    let hash = run["failures"][0]["bundle_hash"].as_str().unwrap();
    assert!(rpc(
        &s,
        Role::Read,
        "resources/read",
        json!({"uri": format!("hairspring://bundles/{hash}")})
    )["result"]["contents"][0]["text"]
        .as_str()
        .unwrap()
        .starts_with("hairspring-bundle"));
    for bad in [
        "hairspring://runs/../../etc/passwd",
        "file:///etc/passwd",
        "hairspring://nothing/x",
        "hairspring://runs/",
    ] {
        assert!(
            rpc(&s, Role::Read, "resources/read", json!({"uri": bad}))["error"].is_object(),
            "{bad} must be rejected"
        );
    }
}

#[test]
fn stdio_loop_processes_lines_and_stops_at_eof() {
    let s = server();
    let input = format!(
        "{}\n\n{}\n",
        json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})
    );
    let mut out = Vec::new();
    hairspring_mcp::serve_stdio(&s, Role::Admin, std::io::Cursor::new(input), &mut out).unwrap();
    let lines: Vec<_> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[1]["id"], 2);
}

// ---- hardening (security review) ----
#[test]
fn batches_are_capped() {
    let s = server();
    let ping = |n: usize| {
        Value::Array(
            (0..n)
                .map(|i| json!({"jsonrpc": "2.0", "id": i, "method": "ping"}))
                .collect(),
        )
    };
    let ok: Value =
        serde_json::from_str(&s.handle_message(&ping(16).to_string(), Role::Read).unwrap())
            .unwrap();
    assert_eq!(ok.as_array().unwrap().len(), 16);
    let too_many: Value =
        serde_json::from_str(&s.handle_message(&ping(17).to_string(), Role::Read).unwrap())
            .unwrap();
    assert_eq!(too_many["error"]["code"], -32600, "{too_many}");
    assert!(too_many["error"]["message"]
        .as_str()
        .unwrap()
        .contains("batch"));
}

#[test]
fn concurrent_waits_are_bounded_so_they_cannot_exhaust_the_server() {
    let registry = Arc::new(default_registry());
    let engine = Engine::new(registry.clone(), Config::from_registry(&registry));
    let store: Arc<dyn Store> = Arc::new(SqliteStore::open_in_memory().unwrap());
    let s = McpServer::new(Service::new(store), engine, false).with_max_waits(0);
    let r = tool(
        &s,
        Role::Run,
        "start_run",
        json!({"target": "lock-lease", "wait": true}),
    );
    assert_eq!(r["result"]["isError"], json!(true), "{r}");
    assert!(
        r["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("too many"),
        "{r}"
    );
    let queued = tool(&s, Role::Run, "start_run", json!({"target": "lock-lease"}));
    assert_eq!(
        structured(&queued)["run"]["state"],
        "queued",
        "non-waiting submissions still work"
    );
}

#[test]
fn agent_facing_text_marks_system_output_as_untrusted() {
    let s = server();
    let init = rpc(&s, Role::Read, "initialize", json!({}));
    assert!(init["result"]["instructions"]
        .as_str()
        .unwrap()
        .to_lowercase()
        .contains("untrusted"));
    let run = tool(
        &s,
        Role::Run,
        "start_run",
        json!({"target": "lock-lease", "seed": 7}),
    );
    let fid = structured(&run)["failures"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let f = tool(&s, Role::Read, "get_failure", json!({"failure_id": fid}));
    let explanation = structured(&f)["explanation"]
        .as_str()
        .unwrap()
        .to_lowercase();
    assert!(explanation.contains("untrusted"), "{explanation}");
}

#[test]
fn internal_errors_are_not_leaked_through_tool_results() {
    // A run id that exists in the format but whose lookup path hits storage must never echo SQL text.
    let s = server();
    let r = tool(
        &s,
        Role::Read,
        "get_run",
        json!({"run_id": "run_0123456789abcdef"}),
    );
    let text = r["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_lowercase();
    assert!(
        !text.contains("sqlite") && !text.contains("rusqlite") && !text.contains("sql"),
        "{text}"
    );
}

#[test]
fn stdio_survives_an_oversized_line_and_keeps_serving() {
    let s = server();
    let huge = "x".repeat(MAX + 1000);
    let input = format!(
        "{huge}\n{}\n",
        json!({"jsonrpc": "2.0", "id": 9, "method": "ping"})
    );
    let mut out = Vec::new();
    hairspring_mcp::serve_stdio(&s, Role::Admin, std::io::Cursor::new(input), &mut out).unwrap();
    let lines: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(lines[0]["error"]["code"], -32600);
    assert_eq!(lines[1]["id"], 9, "the next message is still handled");
}

const MAX: usize = hairspring_mcp::MAX_MESSAGE_BYTES;

#[test]
fn replay_needs_the_run_role_because_it_executes_target_code() {
    let s = server();
    let r = tool(
        &s,
        Role::Read,
        "replay_bundle",
        json!({"bundle": "anything"}),
    );
    assert_eq!(r["result"]["isError"], json!(true));
    assert!(
        r.to_string().to_lowercase().contains("permission")
            || r.to_string().to_lowercase().contains("role")
            || r.to_string().to_lowercase().contains("not allowed"),
        "{r}"
    );
}

#[test]
fn replay_bundle_takes_an_explicit_environment_override_and_checks_its_type() {
    let s = server();
    let r = rpc(&s, Role::Read, "tools/list", json!({}));
    let replay = r["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "replay_bundle")
        .unwrap();
    assert_eq!(
        replay["inputSchema"]["properties"]["allow_environment_change"]["type"],
        "boolean"
    );
    let bundle = "hairspring-bundle v2\nseed=1\nbuild=x\npath=\n";
    let bad = tool(
        &s,
        Role::Run,
        "replay_bundle",
        json!({"bundle": bundle, "allow_environment_change": "yes"}),
    );
    assert!(!bad["error"].is_null(), "{bad}");
}

#[test]
fn replays_beyond_the_shared_limit_are_refused_at_once_and_not_queued() {
    // Arrange: one replay slot, shared with whatever else runs replays, and already held.
    let slots = ReplaySlots::new(1);
    let s = server().with_replay_slots(slots.clone());
    let held = slots.try_acquire().expect("the only slot is free");
    assert!(slots.try_acquire().is_none(), "a second permit is refused");

    // Act
    let busy = tool(&s, Role::Run, "replay_bundle", json!({"bundle": "garbage"}));

    // Assert: refused with a code a client can branch on, before the bundle is even looked at.
    assert_eq!(busy["result"]["isError"], json!(true), "{busy}");
    assert_eq!(
        busy["result"]["structuredContent"]["code"], "replay_busy",
        "{busy}"
    );
    assert!(busy["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("try again"));

    // Once the slot is free the same call reaches the bundle (and fails on it, as garbage should).
    drop(held);
    let after = tool(&s, Role::Run, "replay_bundle", json!({"bundle": "garbage"}));
    assert_eq!(after["result"]["isError"], json!(true), "{after}");
    assert!(
        after["result"]["structuredContent"]["code"].is_null(),
        "{after}"
    );
    assert!(
        slots.try_acquire().is_some(),
        "the replay gave its slot back"
    );
}

#[test]
fn replaying_a_bundle_from_another_backend_runs_nothing_and_says_the_environment_changed() {
    // Arrange: a sim bundle relabelled as one a wasm backend recorded
    let s = server();
    let run = tool(
        &s,
        Role::Run,
        "start_run",
        json!({"target": "lock-lease", "seed": 7, "wait": true}),
    );
    let failure_id = structured(&run)["failures"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let f = tool(
        &s,
        Role::Read,
        "get_failure",
        json!({"failure_id": failure_id}),
    );
    let bundle = structured(&f)["bundle"].as_str().unwrap().to_string();
    assert!(bundle.contains("\nbackend=sim\n"), "{bundle}");
    let other = bundle.replace("\nbackend=sim\n", "\nbackend=wasm\n");
    // Act
    let same = tool(&s, Role::Run, "replay_bundle", json!({"bundle": bundle}));
    let replay = tool(&s, Role::Run, "replay_bundle", json!({"bundle": other}));
    // Assert
    assert!(structured(&same).get("ran").is_none());
    let replay = structured(&replay);
    assert_eq!(replay["ran"], json!(false));
    assert_eq!(replay["environment_changed"], json!(true));
    assert_eq!(replay["reproduced"], json!(false));
    assert_eq!(replay["steps"], json!([]));
}

#[test]
fn a_sweep_over_a_named_number_of_trials_that_ends_early_is_inconclusive() {
    let s = server();
    let state =
        |args: Value| structured(&tool(&s, Role::Admin, "start_run", args))["run"]["state"].clone();
    // Enough steps for one round of the simulation, so the first seed runs and the next ones do not.
    let sweep =
        json!({"target": "pubsub-atomic", "seed": 1, "mode": "sweep", "max_steps": 150_000});
    let mut named = sweep.clone();
    named["max_trials"] = json!(50);
    assert_eq!(state(sweep), "passed", "no number was named");
    assert_eq!(state(named.clone()), "inconclusive");
    named["mode"] = json!("search");
    assert_eq!(state(named), "passed", "the rule is for sweeps only");
}
