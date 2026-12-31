//! A client may send its request's body a moment after the head. The routes that need nothing from the body must still
//! take it: a server that answers first and then drops the connection can cost the client the answer.
use hairspring_engine::config::Config;
use hairspring_engine::demos::default_registry;
use hairspring_engine::engine::Engine;
use hairspring_server::{start, Auth, RunningServer, ServerConfig};
use hairspring_service::{Service, StartRun};
use hairspring_store::{SqliteStore, Store};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Long enough for a server that does not wait for the body to have answered.
const BODY_DELAY: Duration = Duration::from_millis(300);
/// The most of a body the server reads.
const LIMIT: usize = 2 * 1024 * 1024;

/// A server without workers, so that a run stays queued, and the id of one such run.
fn boot() -> (RunningServer, String) {
    let registry = Arc::new(default_registry());
    let engine = Engine::new(registry.clone(), Config::from_registry(&registry));
    let store: Arc<dyn Store> = Arc::new(SqliteStore::open_in_memory().unwrap());
    let mut cfg = ServerConfig::new("127.0.0.1:0".parse().unwrap(), Auth::open());
    cfg.embedded_workers = 0;
    let svc = Service::new(store);
    let run = StartRun {
        target: "lock-lease".into(),
        seed: Some(1),
        budget: None,
    };
    let id = svc.start_run(&engine, &run).unwrap().id;
    (start(cfg, svc, engine).expect("server starts"), id)
}

struct Answer {
    status: u16,
    says_close: bool,
    body: String,
}

struct Conn(BufReader<TcpStream>);

impl Conn {
    fn open(srv: &RunningServer) -> Conn {
        let stream = TcpStream::connect(srv.addr()).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        Conn(BufReader::new(stream))
    }

    /// A server that has closed the connection may refuse the write; what counts is the answers.
    fn send(&mut self, text: &str) {
        let _ = self.0.get_mut().write_all(text.as_bytes());
    }

    fn post_head(&mut self, path: &str, body_headers: &str) {
        self.send(&format!(
            "POST {path} HTTP/1.1\r\nhost: 127.0.0.1\r\n{body_headers}\r\n"
        ));
    }

    fn line(&mut self) -> Result<String, String> {
        let mut line = String::new();
        self.0.read_line(&mut line).map_err(|e| e.to_string())?;
        Ok(line.trim().to_ascii_lowercase())
    }

    fn answer(&mut self) -> Result<Answer, String> {
        let first = self.line()?;
        let status = first.split(' ').nth(1).and_then(|s| s.parse().ok());
        let status = status.ok_or_else(|| format!("no answer, got {first:?}"))?;
        let (mut length, mut says_close) = (0, false);
        loop {
            let header = self.line()?;
            if header.is_empty() {
                break;
            }
            says_close |= header == "connection: close";
            if let Some(n) = header.strip_prefix("content-length:") {
                length = n.trim().parse().unwrap();
            }
        }
        let mut body = vec![0; length];
        self.0.read_exact(&mut body).map_err(|e| e.to_string())?;
        Ok(Answer {
            status,
            says_close,
            body: String::from_utf8(body).unwrap(),
        })
    }

    fn next_request_is_answered(&mut self, case: &str) {
        self.send("GET /api/health HTTP/1.1\r\nhost: 127.0.0.1\r\n\r\n");
        let status = self.answer().map(|a| a.status);
        assert_eq!(status, Ok(200), "{case}: the next request");
    }
}

/// Both routes, with the answer each gives here: the run is cancelled, and confirming is not enabled.
fn routes(run: &str) -> [(String, u16, &'static str); 2] {
    [
        (
            format!("/api/runs/{run}/cancel"),
            200,
            "{\"cancelled\":true}",
        ),
        (
            "/api/failures/fail_0/confirm".into(),
            403,
            "confirm_disabled",
        ),
    ]
}

fn check(case: &str, got: Result<Answer, String>, status: u16, text: &str, says_close: bool) {
    let got = got.unwrap_or_else(|e| panic!("{case}: {e}"));
    assert_eq!(got.status, status, "{case}: {}", got.body);
    assert!(got.body.contains(text), "{case}: {}", got.body);
    assert_eq!(got.says_close, says_close, "{case}");
}

#[test]
fn a_body_that_comes_after_the_head_costs_neither_the_answer_nor_the_connection() {
    let (srv, run) = boot();
    for (path, status, text) in routes(&run) {
        let mut conn = Conn::open(&srv);
        conn.post_head(&path, "content-length: 2\r\n");
        std::thread::sleep(BODY_DELAY);
        conn.send("{}");
        check(&path, conn.answer(), status, text, false);
        conn.next_request_is_answered(&path);
    }
}

#[test]
fn a_request_without_a_body_is_answered_at_once_and_the_connection_stays() {
    let (srv, run) = boot();
    for (path, status, text) in routes(&run) {
        let mut conn = Conn::open(&srv);
        let asked = Instant::now();
        conn.post_head(&path, "");
        check(&path, conn.answer(), status, text, false);
        assert!(asked.elapsed() < Duration::from_secs(2), "{path}");
        conn.next_request_is_answered(&path);
    }
}

#[test]
fn a_promised_body_that_never_comes_still_gets_the_answer_and_the_connection_ends() {
    let (srv, run) = boot();
    for (path, status, text) in routes(&run) {
        let mut conn = Conn::open(&srv);
        conn.post_head(&path, "content-length: 2\r\n");
        check(&path, conn.answer(), status, text, true);
        assert_eq!(conn.line(), Ok(String::new()), "{path}: closed");
    }
}

#[test]
fn a_body_that_is_too_large_still_gets_the_answer_and_the_connection_ends() {
    let (srv, run) = boot();
    for (path, status, text) in routes(&run) {
        let mut conn = Conn::open(&srv);
        let asked = Instant::now();
        conn.post_head(&path, "content-length: 3000000\r\n");
        check(&path, conn.answer(), status, text, true);
        assert!(asked.elapsed() < Duration::from_secs(2), "{path}: not read");
        assert_eq!(conn.line(), Ok(String::new()), "{path}: closed");
    }
}

#[test]
fn a_body_of_unknown_length_that_grows_too_large_ends_the_connection() {
    let (srv, run) = boot();
    for (path, status, text) in routes(&run) {
        let mut conn = Conn::open(&srv);
        conn.post_head(&path, "transfer-encoding: chunked\r\n");
        // The limit exactly, then one byte more in a small piece of its own: the server has then read all there is, and
        // closing resets nothing.
        conn.send(&format!("{LIMIT:x}\r\n{}\r\n", " ".repeat(LIMIT)));
        std::thread::sleep(BODY_DELAY);
        conn.send("1\r\n \r\n");
        check(&path, conn.answer(), status, text, true);
    }
}

#[test]
fn a_client_that_waits_to_be_told_to_send_and_one_that_sends_two_requests_at_once_are_answered() {
    let (srv, run) = boot();
    for (path, status, text) in routes(&run) {
        let mut conn = Conn::open(&srv);
        conn.post_head(&path, "content-length: 2\r\nexpect: 100-continue\r\n");
        assert_eq!(conn.line().unwrap(), "http/1.1 100 continue");
        assert_eq!(conn.line().unwrap(), "");
        conn.send("{}");
        check(&path, conn.answer(), status, text, false);
        conn.next_request_is_answered(&path);
        // Too large: the client is not told to send it.
        let mut conn = Conn::open(&srv);
        conn.post_head(&path, "content-length: 3000000\r\nexpect: 100-continue\r\n");
        let got = conn.answer().unwrap();
        assert!(got.status != 100 && got.says_close);
        // The body's end and the next request in one write.
        let mut conn = Conn::open(&srv);
        conn.post_head(&path, "transfer-encoding: chunked\r\n");
        std::thread::sleep(BODY_DELAY);
        conn.send("2\r\n{}\r\n0\r\n\r\nGET /api/health HTTP/1.1\r\nhost: 127.0.0.1\r\n\r\n");
        assert!(!conn.answer().unwrap().says_close);
        assert_eq!(conn.answer().unwrap().status, 200);
    }
}

#[test]
fn a_cancel_whose_client_leaves_while_the_body_is_awaited_still_counts() {
    let (srv, run) = boot();
    let mut conn = Conn::open(&srv);
    conn.post_head(&format!("/api/runs/{run}/cancel"), "content-length: 2\r\n");
    std::thread::sleep(BODY_DELAY);
    drop(conn);
    let mut conn = Conn::open(&srv);
    conn.send(&format!(
        "GET /api/runs/{run} HTTP/1.1\r\nhost: 127.0.0.1\r\n\r\n"
    ));
    assert!(conn.answer().unwrap().body.contains("\"cancelled\""));
}
