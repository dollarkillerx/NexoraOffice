//! Helpers the integration tests share.
#![allow(dead_code)]

use std::sync::Arc;
use std::time::Duration;

use aster_web::protocol::{CellInput, Op, Range};
use aster_web::room::{Caller, Hub, person};
use aster_web::store::MemoryStore;

pub fn caller(n: u32) -> Caller {
    Caller {
        user: person(&format!("client-number-{n:08}"), &format!("Person {n}")),
        ai: false,
    }
}

pub fn hub() -> Arc<Hub> {
    Hub::new(Arc::new(MemoryStore::new()), Duration::from_millis(40))
}

pub fn op_id(n: u64) -> String {
    format!("op-{n:016}")
}

pub fn put(sheet: u32, cells: &[(u32, u32, &str)]) -> Op {
    Op::SetCells {
        sheet,
        cells: cells
            .iter()
            .map(|(r, c, input)| CellInput {
                r: *r,
                c: *c,
                input: (*input).to_owned(),
            })
            .collect(),
    }
}

pub fn range(r0: u32, c0: u32, r1: u32, c1: u32) -> Range {
    Range { r0, c0, r1, c1 }
}

/// What a cell shows, `None` for a blank one.
pub async fn shown(hub: &Arc<Hub>, wb: &str, sheet: u32, r: u32, c: u32) -> Option<String> {
    let result = hub.cells(wb, sheet, range(r, c, r, c), None).await.unwrap();
    result
        .cells
        .into_iter()
        .find(|cell| cell.r == r && cell.c == c)
        .and_then(|cell| cell.t)
}

/// Wait until what `read` gives stops changing (the calculation thread
/// answers a little after a change does).
pub async fn settled<T: PartialEq + std::fmt::Debug, F, Fut>(mut read: F) -> T
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = T>,
{
    let mut last = read().await;
    let mut same = 0;
    for _ in 0..200 {
        tokio::time::sleep(Duration::from_millis(15)).await;
        let now = read().await;
        if now == last {
            same += 1;
            if same >= 4 {
                return now;
            }
        } else {
            same = 0;
            last = now;
        }
    }
    last
}

/// A PostgreSQL store in a schema of its own, if the test database is set;
/// otherwise the test says it was skipped and returns `None`.
pub struct PgTest {
    pub store: Arc<aster_web::pg::PgStore>,
    schema: String,
}

pub async fn pg(test: &str) -> Option<PgTest> {
    let Ok(url) = std::env::var("ASTER_WEB_TEST_DATABASE_URL") else {
        println!("skipped: {test} (ASTER_WEB_TEST_DATABASE_URL is not set)");
        return None;
    };
    let schema = aster_web::ids::new_id("aster_test").unwrap();
    let store = aster_web::pg::PgStore::connect(&url, Some(&schema))
        .await
        .unwrap_or_else(|e| panic!("the test database: {e}"));
    Some(PgTest {
        store: Arc::new(store),
        schema,
    })
}

impl PgTest {
    pub fn hub(&self) -> Arc<Hub> {
        Hub::new(self.store.clone(), Duration::from_millis(40))
    }

    pub fn schema(&self) -> &str {
        &self.schema
    }

    /// Remove the schema of the test.
    pub async fn finish(self) {
        self.store.drop_schema(&self.schema).await.unwrap();
    }
}

#[path = "../../src/book/fixture.rs"]
pub mod fixture;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// A server on a free port with an in-memory store.
pub struct Server {
    pub addr: std::net::SocketAddr,
    pub hub: Arc<Hub>,
}

pub async fn server() -> Server {
    server_with(aster_web::http::Config::default()).await
}

pub async fn server_with(mut config: aster_web::http::Config) -> Server {
    let hub = Hub::new(Arc::new(MemoryStore::new()), Duration::from_secs(30));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    config.listen = Some(addr);
    let app = aster_web::http::router(hub.clone(), config);
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    Server { addr, hub }
}

pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Answer {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|e| panic!("not JSON ({e}): {}", String::from_utf8_lossy(&self.body)))
    }
}

/// One HTTP/1.1 request on its own connection.
pub async fn http(
    server: &Server,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Answer {
    let host = server.addr.to_string();
    http_as(server, &host, method, path, headers, body).await
}

/// Like [`http`], with a `Host` header of the caller's choosing.
pub async fn http_as(
    server: &Server,
    host: &str,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Answer {
    let mut stream = TcpStream::connect(server.addr).await.unwrap();
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    // A server that refuses early may close before the body is sent; what
    // it answered is still read.
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(body).await;
    let mut raw = Vec::new();
    let mut chunk = [0u8; 65536];
    loop {
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => raw.extend_from_slice(&chunk[..n]),
        }
    }
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("a complete answer");
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|l| l.split(' ').nth(1))
        .and_then(|s| s.parse().ok())
        .expect("a status");
    let headers = lines
        .filter_map(|l| l.split_once(": "))
        .map(|(n, v)| (n.to_owned(), v.to_owned()))
        .collect();
    Answer {
        status,
        headers,
        body: raw[split + 4..].to_vec(),
    }
}

pub async fn rpc(server: &Server, headers: &[(&str, &str)], method: &str, params: Value) -> Value {
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    let mut all = vec![("Content-Type", "application/json")];
    all.extend_from_slice(headers);
    http(server, "POST", "/rpc", &all, body.to_string().as_bytes())
        .await
        .json()
}
