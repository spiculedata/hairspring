//! The signed message that is sent when a run ends: for which runs, what is in it, and that a bad receiver holds nothing up.
//! Everything is sent to 127.0.0.1.
mod endless;
mod receiver;

use endless::*;
use hairspring_engine::config::Config;
use hairspring_engine::demos::default_registry;
use hairspring_engine::engine::Engine;
use hairspring_server::{
    start, PublicUrl, RunningServer, Webhook, WebhookOn, WebhookSecret, WebhookUrl,
};
use hairspring_service::Service;
use hairspring_store::{now_ms, RunState, Store};
use receiver::{Answer, Receiver};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

const SECRET: &str = "secret-0123456789abcdef";
const PATH_KEY: &str = "PATH-KEY";

fn hook(to: &Receiver, on: WebhookOn) -> Webhook {
    let url = format!("http://127.0.0.1:{}/in/{PATH_KEY}", to.port);
    let mut hook = Webhook::new(
        WebhookUrl::parse(&url).unwrap(),
        WebhookSecret::parse(SECRET).unwrap(),
    );
    hook.on = on;
    hook.attempt_timeout = Duration::from_millis(500);
    hook.pauses = vec![Duration::from_millis(10); 2];
    hook
}

/// A server with the built-in targets that sends by `hook`.
fn demo_server(hook: Webhook, store: &Arc<dyn Store>) -> RunningServer {
    let registry = Arc::new(default_registry());
    let engine = Engine::new(registry.clone(), Config::from_registry(&registry));
    let mut cfg = config(1);
    cfg.webhook = Some(hook);
    start(cfg, Service::new(store.clone()), engine).unwrap()
}

/// Runs the built-in `target` to its end and gives the run's id.
fn finished(srv: &RunningServer, store: &Arc<dyn Store>, target: &str) -> String {
    let made = ask(
        srv,
        RUN,
        "/api/runs",
        Some(&json!({"target": target, "seed": 1})),
    );
    let run = made["run"]["id"].as_str().expect("a run").to_string();
    until("the run ended", || state(store, &run).is_terminal());
    run
}

/// What docs/deploy.md tells a receiver to work out from the time and the body it got (HMAC-SHA256, for a key within one block).
fn signature(timestamp: &str, body: &str) -> String {
    let padded = |pad: u8| {
        let mut key = [pad; 64];
        key.iter_mut()
            .zip(SECRET.bytes())
            .for_each(|(k, s)| *k ^= s);
        key
    };
    let signed = format!("{timestamp}.{body}");
    let inner = Sha256::new()
        .chain_update(padded(0x36))
        .chain_update(signed)
        .finalize();
    let outer = Sha256::new()
        .chain_update(padded(0x5c))
        .chain_update(inner)
        .finalize();
    let hex: String = outer.iter().map(|b| format!("{b:02x}")).collect();
    format!("v1={hex}")
}

fn status(srv: &RunningServer) -> Value {
    ask(srv, ADMIN, "/api/webhook", None)
}

fn settled(srv: &RunningServer, sent: u64, failed: u64) -> Value {
    until("the messages were dealt with", || {
        let s = status(srv);
        s["sent"] == sent && s["failed"] == failed
    });
    status(srv)
}

#[test]
fn a_failed_run_sends_one_signed_message_with_only_what_is_documented() {
    let (store, to) = (memory(), Receiver::start(&[Answer::Status(204)]));
    let mut hook = hook(&to, WebhookOn::Failed);
    hook.public_url = Some(PublicUrl::parse("https://hairspring.example.com/").unwrap());
    let srv = demo_server(hook, &store);
    let passed = finished(&srv, &store, "pubsub-atomic");
    assert_eq!(state(&store, &passed), RunState::Passed);
    let run = finished(&srv, &store, "pubsub-buggy");
    assert_eq!(state(&store, &run), RunState::Failed);
    let seen = settled(&srv, 1, 0);

    let got = to.take();
    assert_eq!(
        got.len(),
        1,
        "one message, and none for the run that passed"
    );
    let stored = store.get_run(&run).unwrap().unwrap();
    let body: Value = serde_json::from_str(&got[0].body).unwrap();
    assert_eq!(
        body,
        json!({
            "run_id": run,
            "target": "pubsub-buggy",
            "status": "failed",
            "counts": {
                "trials": stored.trials,
                "inconclusive": stored.inconclusive,
                "steps": stored.steps,
                "failures": 1,
            },
            "link": format!("https://hairspring.example.com/runs/{run}"),
        })
    );
    assert_eq!(got[0].path, format!("/in/{PATH_KEY}"));
    assert_eq!(got[0].header("content-type"), "application/json");
    let sent_at: i64 = got[0].header("hairspring-timestamp").parse().unwrap();
    assert!((now_ms() / 1000 - sent_at).abs() < 60);
    let signed = got[0].header("hairspring-signature");
    assert_eq!(
        signed,
        signature(got[0].header("hairspring-timestamp"), &got[0].body)
    );

    let to = format!("http://127.0.0.1:{}", to.port);
    assert_eq!(
        (&seen["on"], &seen["runs"]),
        (&json!(true), &json!("failed"))
    );
    assert_eq!(seen["to"], to);
    assert!(seen["last_sent_at"].as_i64().is_some());
    let text = seen.to_string();
    assert!(!text.contains(SECRET) && !text.contains(PATH_KEY), "{text}");
}

#[test]
fn all_runs_send_one_when_the_operator_says_so() {
    let (store, to) = (memory(), Receiver::start(&[Answer::Status(200)]));
    let backend = Endless::default();
    let mut cfg = config(1);
    cfg.webhook = Some(hook(&to, WebhookOn::All));
    let srv = serve(cfg, &store, &backend);
    let cancelled = start_run(&srv, 60);
    until("the run started", || {
        state(&store, &cancelled) == RunState::Running
    });
    let path = format!("/api/runs/{cancelled}/cancel");
    ask(&srv, RUN, &path, Some(&json!({})));
    settled(&srv, 1, 0);
    backend.enough.store(true, Ordering::SeqCst);
    let passed = start_run(&srv, 60);
    settled(&srv, 2, 0);
    let got: Vec<Value> = to
        .take()
        .iter()
        .map(|m| serde_json::from_str(&m.body).unwrap())
        .collect();
    let said: Vec<_> = got.iter().map(|m| (&m["run_id"], &m["status"])).collect();
    assert_eq!(
        said,
        [
            (&json!(cancelled), &json!("cancelled")),
            (&json!(passed), &json!("passed"))
        ]
    );
    let link = format!("http://{}/runs/{passed}", srv.addr());
    assert_eq!(got[1]["link"], link);
}

#[test]
fn a_receiver_that_is_busy_is_tried_again_and_one_that_refuses_is_not() {
    let busy = [
        Answer::Status(503),
        Answer::Status(429),
        Answer::Status(200),
    ];
    for (answers, attempts, sent, reason) in [
        (&busy[..], 3, 1, None),
        (
            &[Answer::Status(500)][..],
            3,
            0,
            Some("the receiver answered 500"),
        ),
        (
            &[Answer::Status(400)][..],
            1,
            0,
            Some("the receiver answered 400"),
        ),
        (
            &[Answer::Redirect][..],
            1,
            0,
            Some("the receiver answered 307, a redirect, which is not followed"),
        ),
        (
            &[Answer::Silence][..],
            3,
            0,
            Some("the receiver did not answer in time"),
        ),
    ] {
        let (store, to) = (memory(), Receiver::start(answers));
        let srv = demo_server(hook(&to, WebhookOn::Failed), &store);
        let run = finished(&srv, &store, "pubsub-buggy");
        let seen = settled(&srv, sent, 1 - sent);
        let got = to.take();
        assert_eq!(got.len(), attempts, "{reason:?}");
        assert!(got.iter().all(|m| m.path != "/elsewhere"));
        match reason {
            None => assert_eq!(seen["failures"], json!([])),
            Some(reason) => {
                let first = &seen["failures"][0];
                assert_eq!(first["run_id"], run);
                assert_eq!(first["reason"], reason);
                assert_eq!(first["attempts"], attempts);
            }
        }
    }
}

#[test]
fn a_receiver_that_is_not_there_is_said_to_an_admin() {
    let gone = Receiver::gone();
    let store = memory();
    let srv = demo_server(hook(&gone, WebhookOn::Failed), &store);
    finished(&srv, &store, "pubsub-buggy");
    let seen = settled(&srv, 0, 1);
    assert_eq!(
        seen["failures"][0]["reason"],
        "no connection to the receiver could be made"
    );
}

#[test]
fn a_silent_receiver_holds_up_neither_runs_nor_a_stop() {
    let (store, to) = (memory(), Receiver::start(&[Answer::Silence]));
    let mut slow = hook(&to, WebhookOn::Failed);
    slow.attempt_timeout = Duration::from_secs(3);
    slow.pauses = vec![Duration::from_secs(600)];
    let srv = demo_server(slow, &store);
    let first = finished(&srv, &store, "pubsub-buggy");
    until("the first message was sent", || to.count() == 1);
    let began = Instant::now();
    let second = finished(&srv, &store, "pubsub-buggy");
    assert!(began.elapsed() < Duration::from_secs(3));
    for run in [&first, &second] {
        assert_eq!(state(&store, run), RunState::Failed);
    }
    let asked = Instant::now();
    srv.shutdown();
    assert!(
        asked.elapsed() < Duration::from_secs(12),
        "{:?}",
        asked.elapsed()
    );
}

#[test]
fn a_message_that_waits_when_the_server_stops_is_still_sent() {
    let answers = [Answer::Status(503), Answer::Status(200)];
    let (store, to) = (memory(), Receiver::start(&answers));
    let mut patient = hook(&to, WebhookOn::Failed);
    patient.pauses = vec![Duration::from_secs(600)];
    let srv = demo_server(patient, &store);
    finished(&srv, &store, "pubsub-buggy");
    until("the first attempt was made", || to.count() == 1);
    srv.shutdown();
    assert_eq!(to.count(), 2);
}

#[test]
fn it_is_off_by_default_and_only_an_admin_is_told() {
    let (store, to) = (memory(), Receiver::start(&[Answer::Status(200)]));
    let off = serve(config(0), &store, &Endless::default());
    assert_eq!(status(&off), json!({"on": false}));
    let on = demo_server(hook(&to, WebhookOn::Failed), &store);
    for srv in [&off, &on] {
        for token in [READ, RUN] {
            let (code, body) = asked(srv, token, "/api/webhook", None);
            assert_eq!(code, 403, "{body}");
        }
    }
}

#[test]
fn a_server_that_listens_everywhere_must_be_told_its_own_address() {
    let to = Receiver::start(&[Answer::Status(200)]);
    let with = |public_url: Option<PublicUrl>| {
        let mut cfg = config(0);
        cfg.addr = "0.0.0.0:0".parse().unwrap();
        let mut hook = hook(&to, WebhookOn::Failed);
        hook.public_url = public_url;
        cfg.webhook = Some(hook);
        start(cfg, Service::new(memory()), engine(&Endless::default()))
    };
    let why = with(None).err().expect("refused").to_string();
    assert!(why.contains("--public-url"), "{why}");
    assert!(with(Some(
        PublicUrl::parse("https://hairspring.example.com").unwrap()
    ))
    .is_ok());
}
