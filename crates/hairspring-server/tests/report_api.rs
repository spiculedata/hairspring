//! `GET /api/runs/{id}/report`: who may read it, what is refused, and that it comes as a file.
use hairspring_engine::config::Config;
use hairspring_engine::engine::Engine;
use hairspring_server::{start, Auth, RunningServer, ServerConfig};
use hairspring_service::{Service, StartRun};
use hairspring_store::SqliteStore;
use std::sync::Arc;

const READ: &str = "read-token-0123456789abcdef";

struct Resp {
    status: u16,
    body: String,
    headers: Vec<(String, String)>,
}

impl Resp {
    fn header(&self, name: &str) -> &str {
        let found = self.headers.iter().find(|(k, _)| k == name);
        found.map_or("", |(_, v)| v.as_str())
    }
}

fn get(server: &RunningServer, token: Option<&str>, path: &str) -> Resp {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let mut r = agent.get(format!("http://{}{path}", server.addr()));
    if let Some(t) = token {
        r = r.header("Authorization", format!("Bearer {t}"));
    }
    let mut resp = r.call().expect("transport ok");
    Resp {
        status: resp.status().as_u16(),
        headers: resp
            .headers()
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
            .collect(),
        body: resp.body_mut().read_to_string().unwrap_or_default(),
    }
}

/// A server with a run that failed, one that was cancelled and one that is still queued.
fn boot() -> (RunningServer, [String; 3]) {
    let registry = Arc::new(hairspring_engine::demos::default_registry());
    let engine = Engine::new(registry.clone(), Config::from_registry(&registry));
    let svc = Service::new(Arc::new(SqliteStore::open_in_memory().unwrap()));
    let begin = || {
        let req = StartRun {
            target: "lock-lease".into(),
            seed: Some(7),
            budget: None,
        };
        svc.start_run(&engine, &req).unwrap().id
    };
    let failed = begin();
    svc.execute_next(&engine, &Service::local_worker_id())
        .unwrap();
    let cancelled = begin();
    svc.cancel_run(&cancelled).unwrap();
    let queued = begin();
    let auth = Auth::from_spec(&format!("{READ}:read")).unwrap();
    let mut cfg = ServerConfig::new("127.0.0.1:0".parse().unwrap(), auth);
    cfg.embedded_workers = 0;
    (
        start(cfg, svc, engine).unwrap(),
        [failed, cancelled, queued],
    )
}

#[test]
fn the_read_role_is_enough_and_a_token_is_needed() {
    let (server, [failed, ..]) = boot();
    let path = format!("/api/runs/{failed}/report?format=junit");
    assert_eq!(get(&server, None, &path).status, 401);
    assert_eq!(
        get(&server, Some("wrong-token-0123456789abcdef"), &path).status,
        401
    );
    assert_eq!(get(&server, Some(READ), &path).status, 200);
}

#[test]
fn a_report_comes_as_a_file_that_a_browser_does_not_run() {
    let (server, [failed, cancelled, _]) = boot();
    for (format, kind, end) in [
        ("junit", "application/xml; charset=utf-8", "xml"),
        ("sarif", "application/sarif+json; charset=utf-8", "sarif"),
    ] {
        let r = get(
            &server,
            Some(READ),
            &format!("/api/runs/{failed}/report?format={format}"),
        );
        assert_eq!(r.status, 200);
        assert_eq!(r.header("content-type"), kind);
        assert_eq!(
            r.header("content-disposition"),
            format!("attachment; filename=\"{failed}-{format}.{end}\"")
        );
        assert_eq!(r.header("x-content-type-options"), "nosniff");
        assert_eq!(r.header("content-security-policy"), "sandbox");
        assert_eq!(r.header("cache-control"), "no-store");
        assert!(r.body.contains("lock-lease"), "{}", r.body);
    }
    let r = get(
        &server,
        Some(READ),
        &format!("/api/runs/{cancelled}/report?format=junit"),
    );
    assert_eq!(r.status, 200);
    assert!(
        r.body.contains("errors=\"1\""),
        "no pass and no failure: {}",
        r.body
    );
}

#[test]
fn what_cannot_be_reported_is_refused_in_one_short_line() {
    let (server, [failed, _, queued]) = boot();
    for query in [
        "",
        "?format=",
        "?format=text",
        "?format=%3Cscript%3E",
        "?format=JUNIT",
    ] {
        let r = get(
            &server,
            Some(READ),
            &format!("/api/runs/{failed}/report{query}"),
        );
        assert_eq!(r.status, 400, "{query}: {}", r.body);
        assert_eq!(r.body, "{\"error\":\"`format` must be junit or sarif\"}");
    }
    let r = get(
        &server,
        Some(READ),
        &format!("/api/runs/{queued}/report?format=junit"),
    );
    assert_eq!(r.status, 409, "{}", r.body);
    assert_eq!(
        r.body,
        "{\"code\":\"run_not_finished\",\"error\":\"the run has not finished\"}"
    );
    for id in ["run_0000000000000000", "nope", "..%2f.."] {
        let r = get(
            &server,
            Some(READ),
            &format!("/api/runs/{id}/report?format=junit"),
        );
        assert_eq!(r.status, 404, "{id}");
    }
}
