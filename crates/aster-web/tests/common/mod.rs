//! Helpers the integration tests share.
#![allow(dead_code)]

use std::sync::Arc;
use std::time::Duration;

use aster_web::ids::{account_user_id, color_of};
use aster_web::protocol::{CellInput, Op, Range, User, UserKind};
use aster_web::room::{Caller, Hub};
use aster_web::store::{AccountRow, MemoryStore};

/// PBKDF2 rounds for the hashes the tests make: few, to stay fast.
pub const TEST_ROUNDS: u32 = 4;

/// A made-up password for the accounts the tests make.
pub const PASSWORD: &str = "test-password-123";
/// The password an administrator hands over; the person replaces it.
pub const TEMPORARY: &str = "temporary-pass-1";

/// A person as a room shows them, for tests that go to the hub directly.
pub fn person(seed: &str, name: &str) -> User {
    let id = account_user_id(seed);
    User {
        color: color_of(&id).to_owned(),
        id,
        name: name.to_owned(),
        kind: UserKind::Person,
        guest: false,
    }
}

pub fn caller(n: u32) -> Caller {
    Caller {
        user: person(&format!("client-number-{n:08}"), &format!("Person {n}")),
        ai: false,
    }
}

pub fn hub() -> Arc<Hub> {
    Hub::with_rounds(
        Arc::new(MemoryStore::new()),
        Duration::from_millis(40),
        TEST_ROUNDS,
    )
}

/// An account made straight in the store (it cannot sign in: it has no
/// real password hash). Asking again for the same username gives the same
/// account.
pub async fn account(hub: &Arc<Hub>, username: &str) -> String {
    if let Some(found) = hub.store.account_by_username(username).await.unwrap() {
        return found.id;
    }
    let row = AccountRow {
        id: aster_web::ids::new_id("a").unwrap(),
        username: username.to_owned(),
        display_name: username.to_owned(),
        admin: false,
        disabled: false,
        must_change_password: false,
        created_at: 1,
    };
    hub.store.create_account(&row, "not-a-hash").await.unwrap();
    row.id
}

/// The owner of a workbook.
pub async fn owner_of(hub: &Arc<Hub>, workbook: &str) -> String {
    hub.store
        .get_workbook(workbook)
        .await
        .unwrap()
        .unwrap()
        .owner
        .unwrap()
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
        Hub::with_rounds(self.store.clone(), Duration::from_millis(40), TEST_ROUNDS)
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
    /// The administrator that `server` made (not there on a bare server).
    pub admin: Login,
}

/// A signed-in caller: the cookie it sends and the id of its account.
#[derive(Clone, Debug)]
pub struct Login {
    pub cookie: String,
    pub account: String,
    pub username: String,
}

/// A server that has no account yet.
pub async fn bare_server() -> Server {
    bare_server_with(aster_web::http::Config::default()).await
}

pub async fn bare_server_with(mut config: aster_web::http::Config) -> Server {
    let hub = Hub::with_rounds(
        Arc::new(MemoryStore::new()),
        Duration::from_secs(30),
        TEST_ROUNDS,
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    config.listen = Some(addr);
    let app = aster_web::http::router(hub.clone(), config);
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    Server {
        addr,
        hub,
        admin: Login {
            cookie: String::new(),
            account: String::new(),
            username: String::new(),
        },
    }
}

/// A server with its first account, an administrator called `lin`.
pub async fn server() -> Server {
    server_with(aster_web::http::Config::default()).await
}

pub async fn server_with(config: aster_web::http::Config) -> Server {
    let mut server = bare_server_with(config).await;
    let code = server.hub.start_setup().await.unwrap();
    server.admin = setup(&server, "lin", "Lin", code.as_deref()).await;
    server
}

/// The name of the session cookie of a server.
pub fn cookie_name(server: &Server) -> String {
    format!("aster_session_{}", server.addr.port())
}

/// The first account.
pub async fn setup(
    server: &Server,
    username: &str,
    display_name: &str,
    code: Option<&str>,
) -> Login {
    let mut params =
        json!({ "username": username, "display_name": display_name, "password": PASSWORD });
    if let Some(code) = code {
        params["code"] = json!(code);
    }
    let answer = post_rpc(server, &[], "auth.setup", params).await;
    login_from(server, &answer)
}

/// The login a sign-in answer gave, from its body and its cookie.
pub fn login_from(server: &Server, answer: &Answer) -> Login {
    let body = answer.json();
    let account = &body["result"]["account"];
    assert!(account.is_object(), "no sign-in: {body}");
    let value = answer
        .cookie_value(&cookie_name(server))
        .expect("a session cookie");
    Login {
        cookie: format!("{}={value}", cookie_name(server)),
        account: account["id"].as_str().unwrap().to_owned(),
        username: account["username"].as_str().unwrap().to_owned(),
    }
}

/// Sign in with a username and password.
pub async fn sign_in(server: &Server, username: &str, password: &str) -> Login {
    let answer = post_rpc(
        server,
        &[],
        "auth.login",
        json!({ "username": username, "password": password }),
    )
    .await;
    login_from(server, &answer)
}

/// A new account made by the administrator, that has signed in and
/// replaced the password it was handed. `PASSWORD` is its password.
pub async fn make_user(server: &Server, username: &str) -> Login {
    let created = rpc_as(
        server,
        &server.admin,
        "account.create",
        json!({ "username": username, "display_name": username, "password": TEMPORARY }),
    )
    .await;
    assert!(created.get("error").is_none(), "{created}");
    let login = sign_in(server, username, TEMPORARY).await;
    let changed = rpc_as(
        server,
        &login,
        "auth.change_password",
        json!({ "old_password": TEMPORARY, "new_password": PASSWORD }),
    )
    .await;
    assert!(changed.get("error").is_none(), "{changed}");
    login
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

    /// The value of a cookie the answer sets; an empty one (a cookie being
    /// cleared) is `Some("")`.
    pub fn cookie_value(&self, name: &str) -> Option<String> {
        self.headers
            .iter()
            .filter(|(n, _)| n.eq_ignore_ascii_case("set-cookie"))
            .find_map(|(_, v)| {
                let (pair, _) = v.split_once(';').unwrap_or((v, ""));
                let (key, value) = pair.split_once('=')?;
                (key == name).then(|| value.to_owned())
            })
    }

    /// The whole `Set-Cookie` line for a cookie.
    pub fn set_cookie(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .filter(|(n, _)| n.eq_ignore_ascii_case("set-cookie"))
            .map(|(_, v)| v.as_str())
            .find(|v| v.starts_with(&format!("{name}=")))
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

/// One call to `/rpc` with the headers given; the whole answer.
pub async fn post_rpc(
    server: &Server,
    headers: &[(&str, &str)],
    method: &str,
    params: Value,
) -> Answer {
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    let mut all = vec![("Content-Type", "application/json")];
    all.extend_from_slice(headers);
    http(server, "POST", "/rpc", &all, body.to_string().as_bytes()).await
}

/// One call to `/rpc` with the headers given; the JSON-RPC answer.
pub async fn rpc(server: &Server, headers: &[(&str, &str)], method: &str, params: Value) -> Value {
    post_rpc(server, headers, method, params).await.json()
}

/// One call to `/rpc` as somebody who is signed in.
pub async fn rpc_as(server: &Server, who: &Login, method: &str, params: Value) -> Value {
    rpc(server, &[("Cookie", &who.cookie)], method, params).await
}

/// One call with a bearer token.
pub async fn rpc_token(server: &Server, secret: &str, method: &str, params: Value) -> Value {
    let auth = format!("Bearer {secret}");
    rpc(server, &[("Authorization", &auth)], method, params).await
}

/// The `error.data.code` of an answer, with its reason when it has one:
/// `forbidden/read_only`, `not_found`.
pub fn error_class(answer: &Value) -> String {
    let error = if answer
        .get("error")
        .is_some_and(|e| e.get("data").is_some() || e.get("code").is_some())
    {
        &answer["error"]
    } else {
        return "ok".to_owned();
    };
    match (
        error["data"]["code"].as_str(),
        error["data"]["reason"].as_str(),
    ) {
        (Some(code), Some(reason)) => format!("{code}/{reason}"),
        (Some(code), None) => code.to_owned(),
        _ => format!("rpc{}", error["code"]),
    }
}
