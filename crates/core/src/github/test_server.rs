//! A local HTTP server for the GitHub tests: answers each request with the next scripted
//! reply and records what it was asked. Plain `http` on 127.0.0.1; only tests may point
//! [`Endpoints`](super::Endpoints) at it.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

/// One scripted reply.
#[derive(Clone)]
pub struct Reply {
    /// The status sent; in `start`, `CUT` sends nothing and closes the connection
    /// (`start_keep_alive` sends it as written).
    pub status: u16,
    /// The body sent, with its length as `Content-Length`.
    pub body: Vec<u8>,
    /// Extra headers sent as they are, after `Content-Length`.
    pub headers: Vec<(String, String)>,
}

impl Reply {
    /// A reply of `status` with `body` as JSON.
    pub fn json(status: u16, body: &str) -> Reply {
        Reply {
            status,
            body: body.as_bytes().to_vec(),
            headers: vec![("Content-Type".into(), "application/json".into())],
        }
    }

    /// No answer at all: the connection is closed once the request has been read.
    pub fn cut() -> Reply {
        Reply {
            status: CUT,
            body: Vec::new(),
            headers: Vec::new(),
        }
    }
}

/// The status of [`Reply::cut`]: no real answer has it.
const CUT: u16 = 0;

/// One request the server received.
#[derive(Clone, Debug)]
pub struct Seen {
    /// The request's method (`GET`, `POST`, …).
    pub method: String,
    /// The path and query asked for, as sent.
    pub path: String,
    /// Every header, in the order sent, name and value trimmed.
    pub headers: Vec<(String, String)>,
    /// The body, as text (lossy), of the length `Content-Length` gave.
    pub body: String,
}

impl Seen {
    /// The value of header `name` (letter case ignored), when it was sent.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// A running server on a free port of 127.0.0.1; its thread runs until the test process
/// ends.
pub struct TestServer {
    /// `http://127.0.0.1:PORT`, for `Endpoints::local`.
    pub base: String,
    /// Every request read so far, in order.
    seen: Arc<Mutex<Vec<Seen>>>,
    /// The connections accepted; counted by `start_keep_alive` only.
    connections: Arc<std::sync::atomic::AtomicUsize>,
}

impl TestServer {
    /// Serves `replies` in order, one per connection; after the last, every request gets
    /// a 500.
    pub fn start(replies: Vec<Reply>) -> TestServer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            let mut replies = replies.into_iter();
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let Some(request) = read_request(&mut stream) else {
                    continue;
                };
                log.lock().unwrap().push(request);
                let reply = replies
                    .next()
                    .unwrap_or_else(|| Reply::json(500, "{\"message\":\"no more replies\"}"));
                if reply.status == CUT {
                    continue;
                }
                let mut head = format!(
                    "HTTP/1.1 {} X\r\nContent-Length: {}\r\nConnection: close\r\n",
                    reply.status,
                    reply.body.len()
                );
                for (k, v) in &reply.headers {
                    head.push_str(&format!("{k}: {v}\r\n"));
                }
                head.push_str("\r\n");
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&reply.body);
                let _ = stream.flush();
            }
        });
        TestServer {
            base,
            seen,
            connections: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        }
    }

    /// Serves `replies` in order as [`TestServer::start`] does, but keeps each connection
    /// open for the next request (HTTP/1.1 keep-alive), counting the connections made
    /// ([`TestServer::connections`]).
    pub fn start_keep_alive(replies: Vec<Reply>) -> TestServer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let connections = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (log, count) = (seen.clone(), connections.clone());
        let replies = Arc::new(Mutex::new(replies.into_iter()));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let (log, replies) = (log.clone(), replies.clone());
                std::thread::spawn(move || {
                    while let Some(request) = read_request(&mut stream) {
                        log.lock().unwrap().push(request);
                        let reply = replies.lock().unwrap().next().unwrap_or_else(|| {
                            Reply::json(500, "{\"message\":\"no more replies\"}")
                        });
                        let mut head = format!(
                            "HTTP/1.1 {} X\r\nContent-Length: {}\r\n",
                            reply.status,
                            reply.body.len()
                        );
                        for (k, v) in &reply.headers {
                            head.push_str(&format!("{k}: {v}\r\n"));
                        }
                        head.push_str("\r\n");
                        if stream.write_all(head.as_bytes()).is_err()
                            || stream.write_all(&reply.body).is_err()
                            || stream.flush().is_err()
                        {
                            return;
                        }
                    }
                });
            }
        });
        TestServer {
            base,
            seen,
            connections,
        }
    }

    /// Reads and records every request but never answers: each connection is held open,
    /// silent, until the test process ends (a server that does not answer in time).
    pub fn start_silent() -> TestServer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            let mut held = Vec::new();
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                if let Some(request) = read_request(&mut stream) {
                    log.lock().unwrap().push(request);
                }
                held.push(stream);
            }
        });
        TestServer {
            base,
            seen,
            connections: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        }
    }

    /// A copy of every request read so far, in order.
    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    /// The connections made to a [`TestServer::start_keep_alive`] server.
    pub fn connections(&self) -> usize {
        self.connections.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// Reads one request: its first line, its headers and a body of `Content-Length` bytes;
/// `None` when the connection ends or the request is not of that shape.
fn read_request(stream: &mut std::net::TcpStream) -> Option<Seen> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();
    let mut headers = Vec::new();
    loop {
        let mut h = String::new();
        reader.read_line(&mut h).ok()?;
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    let len: usize = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0; len];
    reader.read_exact(&mut body).ok()?;
    Some(Seen {
        method,
        path,
        headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

/// A base address where nothing listens: every request fails to connect.
pub fn closed_base() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    base
}
