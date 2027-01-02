//! A connection to a server that can be cut, in whole or only for the result of a run. Everything is on 127.0.0.1.
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

#[derive(Clone, Default)]
pub struct Switches {
    /// The server is away: nothing gets through.
    pub away: Arc<AtomicBool>,
    /// Only what ends a run is answered with 503.
    pub refuses_results: Arc<AtomicBool>,
    pub results_refused: Arc<AtomicU64>,
}

/// Passes requests on to `server` as `switches` allow, and gives the address to use in its place.
pub fn connection(server: SocketAddr, switches: &Switches) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let switches = switches.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let (Ok(stream), switches) = (stream, switches.clone()) else {
                return;
            };
            std::thread::spawn(move || pass_on(stream, server, &switches));
        }
    });
    addr
}

/// One request and its answer; the connection is closed after it.
fn pass_on(mut from: TcpStream, server: SocketAddr, switches: &Switches) -> Option<()> {
    let mut reader = BufReader::new(from.try_clone().ok()?);
    let (mut head, mut length) = (String::new(), 0);
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        if line.trim_end().is_empty() {
            break;
        }
        let (name, value) = line.split_once(':').unwrap_or((&line, ""));
        if name.eq_ignore_ascii_case("content-length") {
            length = value.trim().parse().ok()?;
        }
        if !name.eq_ignore_ascii_case("connection") {
            head.push_str(&line);
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    if switches.away.load(Ordering::SeqCst) {
        return None;
    }
    let is_result = head.lines().next()?.contains("/complete ");
    if is_result && switches.refuses_results.load(Ordering::SeqCst) {
        switches.results_refused.fetch_add(1, Ordering::SeqCst);
        let answer = "HTTP/1.1 503 Away\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        return from.write_all(answer.as_bytes()).ok();
    }
    let mut to = TcpStream::connect(server).ok()?;
    write!(to, "{head}Connection: close\r\n\r\n").ok()?;
    to.write_all(&body).ok()?;
    std::io::copy(&mut to, &mut from).ok().map(|_| ())
}
