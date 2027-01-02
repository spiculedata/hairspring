//! The server refuses a request without a valid token before it reads the body, and closes the connection. A test's client must get
//! that answer all the same, however late the body is.
mod client;
use hairspring_engine::config::Config;
use hairspring_engine::demos::default_registry;
use hairspring_engine::engine::Engine;
use hairspring_server::{start, Auth, RunningServer, ServerConfig};
use hairspring_service::Service;
use hairspring_store::SqliteStore;
use std::io::Read;
use std::net::TcpListener;
use std::sync::Arc;
use std::time::Duration;

const RUN: &str = "run-token-0123456789abcdef";
const NOBODY: &str = "nobody-0123456789abcdef";
/// Long enough for the server to have answered and closed.
const BODY_DELAY: Duration = Duration::from_millis(200);

fn boot() -> RunningServer {
    let registry = Arc::new(default_registry());
    let engine = Engine::new(registry.clone(), Config::from_registry(&registry));
    let auth = Auth::from_spec(&format!("{RUN}:run")).unwrap();
    let mut cfg = ServerConfig::new("127.0.0.1:0".parse().unwrap(), auth);
    cfg.embedded_workers = 0;
    let store = Arc::new(SqliteStore::open_in_memory().unwrap());
    start(cfg, Service::new(store), engine).expect("server starts")
}

const BODY: &[u8] = br#"{"target":"lock-lease","seed":1}"#;

/// A body that comes in two parts, each after a while. The first part that meets the closed connection resets it, so a client that
/// sends without asking cannot send the second, and never looks at the answer.
struct Late<'a>(&'a [u8]);

impl Read for Late<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        std::thread::sleep(BODY_DELAY);
        let part = buf.len().min(BODY.len().div_ceil(2));
        self.0.read(&mut buf[..part])
    }
}

fn post_late(
    agent: &ureq::Agent,
    srv: &RunningServer,
    path: &str,
    token: &str,
) -> Result<u16, ureq::Error> {
    let mut body = Late(BODY);
    agent
        .post(format!("http://{}{path}", srv.addr()))
        .header("Content-Type", "application/json")
        .header("Content-Length", BODY.len().to_string())
        .header("Authorization", format!("Bearer {token}"))
        .send(ureq::SendBody::from_reader(&mut body))
        .map(|r| r.status().as_u16())
}

#[test]
fn a_refusal_before_the_body_reaches_the_client() {
    let srv = boot();
    let agent = client::agent(Duration::from_secs(30));
    let got = post_late(&agent, &srv, "/api/runs", NOBODY);
    assert_eq!(got.expect("an answer"), 401);
}

#[test]
fn a_late_body_that_is_wanted_is_sent_once() {
    let srv = boot();
    let agent = client::agent(Duration::from_secs(30));
    let made = post_late(&agent, &srv, "/api/runs", RUN);
    assert_eq!(made.expect("an answer"), 201);
    let url = format!("http://{}/api/runs", srv.addr());
    let asked = agent
        .get(url)
        .header("Authorization", format!("Bearer {RUN}"));
    let text = asked.call().unwrap().body_mut().read_to_string().unwrap();
    let runs: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(runs["runs"].as_array().unwrap().len(), 1, "{text}");
}

/// What is no answer stays an error, and the request is not sent again.
#[test]
fn a_connection_that_ends_without_an_answer_is_an_error() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut conn, _) = listener.accept().unwrap();
        let _ = conn.read(&mut [0; 4096]);
        drop(conn);
        listener.set_nonblocking(true).unwrap();
        std::thread::sleep(BODY_DELAY);
        listener.accept().is_ok()
    });
    let agent = client::agent(Duration::from_secs(30));
    assert!(agent.post(format!("http://{addr}/")).send("{}").is_err());
    assert!(!server.join().unwrap(), "it came back");
}
