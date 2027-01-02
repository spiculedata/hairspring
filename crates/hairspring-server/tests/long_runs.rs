//! Runs of more than 600 seconds: only as long as whoever started the server allows, shown to callers, and still right
//! after the server was stopped or the run cancelled.
mod endless;

use endless::*;
use hairspring_server::{start, ServerConfig};
use hairspring_service::Service;
use hairspring_store::{RunState, Store};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

const TWO_HOURS: u64 = 7200;

fn limited(max_run_secs: Option<u64>, workers: usize) -> ServerConfig {
    let mut cfg = config(workers);
    if let Some(secs) = max_run_secs {
        cfg.max_run_secs = secs;
    }
    cfg
}

fn stored_wall_secs(store: &Arc<dyn Store>, run: &str) -> u64 {
    let config = store.get_run(run).unwrap().unwrap().config_json;
    let config: Value = serde_json::from_str(&config).unwrap();
    config["budget"]["wall_secs"].as_u64().unwrap()
}

#[test]
fn a_run_is_held_to_the_limit_the_server_was_started_with() {
    for (limit, held) in [
        (None, 600),
        (Some(TWO_HOURS), TWO_HOURS),
        (Some(86_400), 86_400),
    ] {
        let store = memory();
        let srv = serve(limited(limit, 0), &store, &Endless::default());
        let run = start_run(&srv, 90_000);
        assert_eq!(stored_wall_secs(&store, &run), held);
        let run = start_run(&srv, 30);
        assert_eq!(stored_wall_secs(&store, &run), 30);
    }
}

#[test]
fn a_limit_of_nothing_or_of_more_than_a_day_is_refused_at_the_start() {
    for secs in [0, 86_401] {
        let refused = start(
            limited(Some(secs), 0),
            Service::new(memory()),
            engine(&Endless::default()),
        );
        let why = refused.err().expect("refused").to_string();
        assert!(why.contains("86400"), "{why}");
    }
}

#[test]
fn callers_who_may_start_runs_are_told_the_limit() {
    let store = memory();
    let srv = serve(limited(Some(TWO_HOURS), 0), &store, &Endless::default());
    assert_eq!(
        ask(&srv, RUN, "/api/me", None)["run"],
        json!({"max_wall_secs": TWO_HOURS})
    );
    assert!(ask(&srv, READ, "/api/me", None).get("run").is_none());
    let targets = ask(&srv, READ, "/api/targets", None);
    assert_eq!(targets["targets"][0]["budget"]["wall_secs"], TWO_HOURS);
    let usual = serve(limited(None, 0), &store, &Endless::default());
    assert_eq!(
        ask(&usual, RUN, "/api/me", None)["run"],
        json!({"max_wall_secs": 600})
    );
}

#[test]
fn agents_are_told_the_limit_and_held_to_it() {
    let store = memory();
    let srv = serve(limited(Some(TWO_HOURS), 0), &store, &Endless::default());
    let rpc = |method: &str, params: Value| {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        ask(&srv, RUN, "/mcp", Some(&body))
    };
    let tools = rpc("tools/list", json!({}));
    let tools = tools["result"]["tools"].as_array().unwrap();
    let start = tools.iter().find(|t| t["name"] == "start_run").unwrap();
    let said = start["inputSchema"]["properties"]["wall_secs"]["description"]
        .as_str()
        .unwrap();
    assert!(said.contains("7200") && !said.contains("600 "), "{said}");
    let args =
        json!({"name": "start_run", "arguments": {"target": "t", "seed": 1, "wall_secs": 90_000}});
    let made = rpc("tools/call", args);
    let run = made["result"]["structuredContent"]["run"]["id"]
        .as_str()
        .unwrap();
    assert_eq!(stored_wall_secs(&store, run), TWO_HOURS);
}

#[test]
fn a_remote_worker_gives_a_run_the_time_the_server_gave_it_and_hears_a_cancel() {
    let (store, backend) = (memory(), Endless::default());
    let srv = serve(limited(Some(TWO_HOURS), 0), &store, &Endless::default());
    let (stop, worker) = remote_worker(&srv, &backend);
    let run = start_run(&srv, TWO_HOURS);
    until("the run started", || {
        backend.given_secs.load(Ordering::SeqCst) > 0
    });
    assert_eq!(backend.given_secs.load(Ordering::SeqCst), TWO_HOURS);
    let answer = ask(
        &srv,
        RUN,
        &format!("/api/runs/{run}/cancel"),
        Some(&json!({})),
    );
    assert_eq!(answer["cancelled"], true);
    until("the worker stopped the run", || {
        backend.ended.load(Ordering::SeqCst)
    });
    stop.store(true, Ordering::SeqCst);
    worker.join().unwrap();
    assert_eq!(state(&store, &run), RunState::Cancelled);
}

#[test]
fn a_long_run_does_not_hold_up_a_stop_and_the_next_server_finishes_it() {
    let (store, backend) = (memory(), Endless::default());
    let srv = serve(limited(Some(TWO_HOURS), 1), &store, &backend);
    let run = start_run(&srv, TWO_HOURS);
    until("the run started", || {
        state(&store, &run) == RunState::Running
    });
    let asked = Instant::now();
    srv.shutdown();
    assert!(asked.elapsed() < Duration::from_secs(10));
    assert!(!state(&store, &run).is_terminal());

    backend.enough.store(true, Ordering::SeqCst);
    let _next = serve(limited(Some(TWO_HOURS), 1), &store, &backend);
    until("the run passed", || state(&store, &run) == RunState::Passed);
    let events = store.list_events(&run, 0, 1000).unwrap();
    let starts = events.iter().filter(|e| e.kind == "started").count();
    assert_eq!(starts, 2);
}

#[test]
fn a_run_accepted_before_a_restart_keeps_the_time_it_was_given() {
    let (store, backend) = (memory(), Endless::default());
    let first = serve(limited(Some(TWO_HOURS), 0), &store, &backend);
    let run = start_run(&first, TWO_HOURS);
    first.shutdown();
    backend.enough.store(true, Ordering::SeqCst);
    let _next = serve(limited(None, 1), &store, &backend);
    until("the run ended", || state(&store, &run).is_terminal());
    assert_eq!(backend.given_secs.load(Ordering::SeqCst), TWO_HOURS);
}
