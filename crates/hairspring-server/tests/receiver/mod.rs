//! A receiver of messages on 127.0.0.1 that answers as told and keeps what it was sent.
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct Message {
    pub path: String,
    headers: Vec<(String, String)>,
    pub body: String,
}

impl Message {
    pub fn header(&self, name: &str) -> &str {
        let found = self
            .headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name));
        found.map_or("", |(_, v)| v)
    }
}

/// What a receiver does with a message.
#[derive(Clone, Copy)]
pub enum Answer {
    Status(u16),
    /// A redirect to the path `/elsewhere` of the same receiver.
    Redirect,
    /// Reads the message and says nothing for a long time.
    Silence,
}

pub struct Receiver {
    pub port: u16,
    got: Arc<Mutex<Vec<Message>>>,
}

impl Receiver {
    /// Gives `answers` in turn, and the last of them from then on.
    pub fn start(answers: &[Answer]) -> Receiver {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let got: Arc<Mutex<Vec<Message>>> = Arc::default();
        let (kept, answers) = (got.clone(), answers.to_vec());
        std::thread::spawn(move || {
            for (n, stream) in listener.incoming().enumerate() {
                let Ok(mut stream) = stream else { return };
                let answer = answers[n.min(answers.len() - 1)];
                let kept = kept.clone();
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let Some(message) = read(&mut reader) else {
                        return;
                    };
                    kept.lock().unwrap().push(message);
                    let head = match answer {
                        Answer::Status(code) => format!("HTTP/1.1 {code} Any\r\n"),
                        Answer::Redirect => {
                            format!("HTTP/1.1 307 Any\r\nLocation: http://127.0.0.1:{port}/elsewhere\r\n")
                        }
                        Answer::Silence => return std::thread::sleep(Duration::from_secs(60)),
                    };
                    let _ = write!(
                        stream,
                        "{head}Content-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                });
            }
        });
        Receiver { port, got }
    }

    /// An address at which nothing listens.
    pub fn gone() -> Receiver {
        let free = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = free.local_addr().unwrap().port();
        let got = Arc::default();
        Receiver { port, got }
    }

    pub fn count(&self) -> usize {
        self.got.lock().unwrap().len()
    }

    pub fn take(&self) -> Vec<Message> {
        std::mem::take(&mut *self.got.lock().unwrap())
    }
}

fn read(reader: &mut impl BufRead) -> Option<Message> {
    let mut first = String::new();
    reader.read_line(&mut first).ok()?;
    let path = first.split(' ').nth(1)?.to_string();
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let Some((name, value)) = line.trim_end().split_once(':') else {
            break;
        };
        headers.push((name.to_string(), value.trim().to_string()));
    }
    let length = headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case("content-length"))?;
    let mut body = vec![0; length.1.parse().ok()?];
    reader.read_exact(&mut body).ok()?;
    Some(Message {
        path,
        headers,
        body: String::from_utf8(body).ok()?,
    })
}
