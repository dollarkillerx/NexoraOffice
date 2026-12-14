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

/// The owner of a doc.
pub async fn owner_of(hub: &Arc<Hub>, doc: &str) -> String {
    hub.store
        .get_doc(doc)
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

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;

/// A server on a free port with an in-memory store.
pub struct Server {
    pub addr: std::net::SocketAddr,
    pub hub: Arc<Hub>,
    /// The name of the session cookie the server uses.
    pub cookie_name: String,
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
    let cookie_name = config.cookie_name();
    let app = aster_web::http::router(hub.clone(), config);
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    Server {
        addr,
        hub,
        cookie_name,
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
        .cookie_value(&server.cookie_name)
        .expect("a session cookie");
    Login {
        cookie: format!("{}={value}", server.cookie_name),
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

// --- A WebSocket client ---

pub type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

pub struct Client {
    pub socket: Socket,
    next: u64,
    pub notes: Vec<Value>,
}

impl Client {
    /// A socket opened with the cookie of somebody signed in.
    pub async fn connect(server: &Server, who: &Login) -> Self {
        Self::open(server, Some(&who.cookie)).await
    }

    /// A socket opened without any session.
    pub async fn anonymous(server: &Server) -> Self {
        Self::open(server, None).await
    }

    pub async fn open(server: &Server, cookie: Option<&str>) -> Self {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;
        let mut request = format!("ws://{}/ws", server.addr)
            .into_client_request()
            .unwrap();
        if let Some(cookie) = cookie {
            request
                .headers_mut()
                .insert("Cookie", cookie.parse().unwrap());
        }
        let (socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
        Self {
            socket,
            next: 0,
            notes: Vec::new(),
        }
    }

    pub async fn send(&mut self, method: &str, params: Value) -> u64 {
        self.next += 1;
        let id = self.next;
        let text = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.socket
            .send(Message::Text(text.to_string().into()))
            .await
            .unwrap();
        id
    }

    pub async fn read(&mut self) -> Value {
        loop {
            let frame = tokio::time::timeout(Duration::from_secs(5), self.socket.next())
                .await
                .expect("a message in time")
                .expect("the socket is open")
                .expect("no error");
            if let Message::Text(text) = frame {
                return serde_json::from_str(text.as_str()).unwrap();
            }
        }
    }

    /// The answer to a call; notifications that come first are kept.
    pub async fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.send(method, params).await;
        loop {
            let message = self.read().await;
            if message.get("id") == Some(&json!(id)) {
                return message;
            }
            self.notes.push(message);
        }
    }

    pub async fn ok(&mut self, method: &str, params: Value) -> Value {
        let answer = self.call(method, params).await;
        assert!(answer.get("error").is_none(), "{method}: {answer}");
        answer["result"].clone()
    }

    /// The next notification of this kind.
    pub async fn note(&mut self, method: &str) -> Value {
        self.note_where(method, |_| true).await
    }

    /// The next notification of this kind that `wanted` accepts.
    pub async fn note_where(&mut self, method: &str, wanted: impl Fn(&Value) -> bool) -> Value {
        if let Some(i) = self
            .notes
            .iter()
            .position(|n| n["method"] == method && wanted(n))
        {
            return self.notes.remove(i);
        }
        loop {
            let message = self.read().await;
            if message["method"] == method && wanted(&message) {
                return message;
            }
            self.notes.push(message);
        }
    }

    pub async fn users(&mut self, count: usize) -> Value {
        self.note_where("users.changed", |n| {
            n["params"]["users"]
                .as_array()
                .is_some_and(|u| u.len() == count)
        })
        .await
    }

    pub async fn hello(&mut self) -> Value {
        self.ok("session.hello", json!({})).await
    }
}

// --- A doc with everyone around it ---

/// A doc of `olive` shared in every way there is, and the people who
/// have it that way.
pub struct World {
    pub server: Server,
    pub wb: String,
    /// `sheet` or `markdown`.
    pub kind: String,
    pub owner: Login,
    pub editor: Login,
    pub viewer: Login,
    /// A member who came through the `edit` link.
    pub linker: Login,
    /// Signed in, with no part in the doc.
    pub stranger: Login,
    /// An account the owner can add and remove.
    pub spare: Login,
    pub guest_edit: Login,
    pub guest_view: Login,
    /// A guest whose link was closed to guests after they came in.
    pub guest_closed: Login,
    pub link_edit: (String, String),
    pub link_view: (String, String),
    /// A link to change and revoke.
    pub link_spare: (String, String),
    pub read_token: String,
    pub edit_token: String,
    /// A token of the owner that tests may revoke.
    pub spare_token: String,
    pub version: String,
}

/// One answer's result, which must not be an error.
pub fn ok(answer: &Value) -> &Value {
    assert!(answer.get("error").is_none(), "{answer}");
    &answer["result"]
}

/// A guest's session from a link.
pub async fn become_guest(server: &Server, name: &str, secret: &str) -> Login {
    let answer = post_rpc(
        server,
        &[],
        "auth.guest",
        json!({ "name": name, "secret": secret }),
    )
    .await;
    let body = answer.json();
    ok(&body);
    let value = answer.cookie_value(&server.cookie_name).expect("a cookie");
    Login {
        cookie: format!("{}={value}", server.cookie_name),
        account: String::new(),
        username: String::new(),
    }
}

/// The same world over a sheet.
pub async fn world() -> World {
    world_of("sheet").await
}

/// A world whose document is of `kind` (`sheet`, `markdown`, `writer` or `slides`), with one
/// change made and one version saved.
pub async fn world_of(kind: &str) -> World {
    let server = server().await;
    let owner = make_user(&server, "olive").await;
    let editor = make_user(&server, "eddie").await;
    let viewer = make_user(&server, "vera").await;
    let linker = make_user(&server, "lena").await;
    let stranger = make_user(&server, "stan").await;
    let spare = make_user(&server, "sam").await;
    let created = rpc_as(
        &server,
        &owner,
        "doc.create",
        json!({ "title": "World", "kind": kind }),
    )
    .await;
    let wb = ok(&created)["doc"]["id"].as_str().unwrap().to_owned();
    let first = if kind == "markdown" {
        json!({ "type": "edit", "edits": [{ "at": 0, "del": 0, "ins": "first" }] })
    } else if kind == "writer" {
        json!({ "type": "text", "block": "b1", "edits": [{ "at": 0, "del": 0, "ins": "first" }] })
    } else if kind == "slides" {
        json!({ "type": "add_slide", "id": 1_048_576, "after": null })
    } else {
        json!({ "type": "set_cells", "sheet": 1, "cells": [{ "r": 0, "c": 0, "input": "1" }] })
    };
    ok(&rpc_as(
        &server,
        &owner,
        "op.apply",
        json!({ "doc": wb, "op_id": "op-world-0000000001", "base_seq": 0, "op": first }),
    )
    .await);
    let version = rpc_as(
        &server,
        &owner,
        "version.create",
        json!({ "doc": wb, "name": "Kept" }),
    )
    .await;
    let version = ok(&version)["version"]["id"].as_str().unwrap().to_owned();
    for (who, role) in [("eddie", "edit"), ("vera", "view")] {
        ok(&rpc_as(
            &server,
            &owner,
            "share.add",
            json!({ "doc": wb, "username": who, "role": role }),
        )
        .await);
    }
    let mut links = Vec::new();
    for (role, guests) in [
        ("edit", true),
        ("view", true),
        ("edit", true),
        ("view", false),
    ] {
        let made = rpc_as(
            &server,
            &owner,
            "share.link_create",
            json!({ "doc": wb, "role": role, "guests": guests }),
        )
        .await;
        let link = &ok(&made)["link"];
        links.push((
            link["id"].as_str().unwrap().to_owned(),
            link["secret"].as_str().unwrap().to_owned(),
        ));
    }
    let link_spare = links.pop().unwrap();
    let link_closing = links.pop().unwrap();
    let link_view = links.pop().unwrap();
    let link_edit = links.pop().unwrap();
    ok(&rpc_as(
        &server,
        &linker,
        "share.open",
        json!({ "secret": link_edit.1 }),
    )
    .await);
    let guest_edit = become_guest(&server, "Guest E", &link_edit.1).await;
    let guest_view = become_guest(&server, "Guest V", &link_view.1).await;
    let guest_closed = become_guest(&server, "Guest C", &link_closing.1).await;
    ok(&rpc_as(
        &server,
        &owner,
        "share.link_update",
        json!({ "doc": wb, "link": link_closing.0, "guests": false }),
    )
    .await);
    let spare_made = rpc_as(
        &server,
        &owner,
        "token.create",
        json!({ "doc": wb, "name": "spare", "scope": "read" }),
    )
    .await;
    let spare_token = ok(&spare_made)["token"]["id"].as_str().unwrap().to_owned();
    let mut secrets = Vec::new();
    for scope in ["read", "edit"] {
        let made = rpc_as(
            &server,
            &owner,
            "token.create",
            json!({ "doc": wb, "name": scope, "scope": scope }),
        )
        .await;
        secrets.push(ok(&made)["secret"].as_str().unwrap().to_owned());
    }
    World {
        server,
        wb,
        kind: kind.to_owned(),
        owner,
        editor,
        viewer,
        linker,
        stranger,
        spare,
        guest_edit,
        guest_view,
        guest_closed,
        link_edit,
        link_view,
        link_spare,
        read_token: secrets[0].clone(),
        edit_token: secrets[1].clone(),
        spare_token,
        version,
    }
}

// --- A Word document made with the model ---

pub const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\rIDATx\x9cc\xf8\xff\xff?\0\x05\xfe\x02\xfe\xa7\x9a\xa1\xb2\0\0\0\0IEND\xaeB`\x82";

/// A .docx made by the editor's own functions: a heading, a paragraph with a
/// footnote, a comment, a list, a picture and a table with a joined cell.
pub fn model_docx() -> Vec<u8> {
    let blank = aster_ooxml::docx_save::blank();
    let mut doc = aster_ooxml::docx::read(blank.clone()).unwrap();
    let at = |block: usize, offset: usize| {
        aster_writer::Pos::new(aster_writer::Path::body(block), offset)
    };
    aster_writer::edit::insert_text(
        &mut doc,
        &at(0, 0),
        "Report\nBody text here\nitem one\nitem two\nlast one",
        None,
    );
    aster_writer::edit::set_style(&mut doc, &at(0, 0), &at(0, 0), "Heading1");
    aster_writer::edit::set_list(
        &mut doc,
        &at(2, 0),
        &at(3, 0),
        Some(aster_writer::edit::ListKind::Bullet),
    );
    let end = doc.paragraph(&aster_writer::Path::body(1)).unwrap().len();
    aster_writer::edit::insert_footnote(&mut doc, &at(1, end)).unwrap();
    aster_writer::edit::add_comment(&mut doc, &at(0, 0), &at(0, 6), "Ann", "A", None, "check")
        .unwrap();
    aster_writer::edit::insert_picture(
        &mut doc,
        &at(4, 0),
        Arc::from(PNG),
        (952_500, 476_250),
        Some("a dot".into()),
    )
    .unwrap();
    let last = doc.body.blocks.len() - 1;
    let len = doc
        .paragraph(&aster_writer::Path::body(last))
        .unwrap()
        .len();
    aster_writer::edit::insert_table(&mut doc, &at(last, len), 2, 3, 9000);
    let table = aster_writer::Path::body(last + 1);
    aster_writer::edit::merge_cells(
        &mut doc,
        &aster_writer::Pos::new(table.cell_block(0, 0, 0), 0),
        &aster_writer::Pos::new(table.cell_block(0, 1, 0), 0),
    );
    aster_ooxml::docx_save::save(blank, &doc).unwrap()
}

/// A .pptx made by the editor's own model: a title slide, a slide with a
/// title and a body from its layout, a preset shape with a gradient, a line
/// with arrowheads, a picture, a table, two grouped shapes, speaker notes,
/// and a hidden slide.
pub fn model_pptx() -> Vec<u8> {
    use aster_slides::edit::TextPos;
    use aster_slides::group::Object;
    use aster_slides::{
        Arrow, ArrowKind, ArrowSize, Fill, Frame, Geometry, Outline, Picture, Role, Shape,
    };
    let names = [
        "Title Slide",
        "Title and Content",
        "Section Header",
        "Title Only",
        "Blank",
    ];
    let blank = aster_ooxml::pptx_save::blank::presentation(&names);
    let mut deck = aster_ooxml::pptx::read(blank.clone()).unwrap();
    // The title slide's title.
    if let Some(text) = deck.slides[0].shapes[0].text.as_mut() {
        text.insert(TextPos::new(0, 0), "Aster \u{4ea7}\u{54c1}\u{4ecb}\u{7ecd}");
    }
    // A slide with a title and a body from the second layout.
    let mut second = deck.layouts[1].slide.clone();
    second.layout = Some(1);
    second.source = None;
    second.notes = Some("Speaker note one\nsecond paragraph".into());
    for shape in second.shapes.iter_mut().filter(|s| !s.inherited) {
        shape.uid = 0;
    }
    let own: Vec<usize> = (0..second.shapes.len())
        .filter(|i| !second.shapes[*i].inherited)
        .collect();
    if let Some(text) = second.shapes[own[0]].text.as_mut() {
        text.insert(TextPos::new(0, 0), "Features");
    }
    if let Some(text) = second.shapes[own[1]].text.as_mut() {
        text.insert(
            TextPos::new(0, 0),
            "first point\nsecond point\n\u{1F600} third",
        );
    }
    // A preset shape with a gradient.
    let mut round = Shape::new(
        Frame::new(7_000_000, 1_500_000, 2_000_000, 1_000_000),
        Geometry::RoundRect,
        Role::Shape,
    );
    round.fill = Some(Fill::linear(
        vec![
            (0.0, [0x7c, 0x5c, 0xe0, 0xff]),
            (1.0, [0x7c, 0x5c, 0xe0, 0x80]),
        ],
        90.0,
    ));
    round.line = Some(Outline::new([0x3d, 0x2f, 0x8f, 0xff], 12_700));
    second.shapes.push(round);
    // A line with arrowheads.
    let mut line = Shape::new(
        Frame::new(7_000_000, 3_000_000, 2_000_000, 0),
        Geometry::Line,
        Role::Shape,
    );
    let arrow = |kind| Arrow {
        kind,
        width: ArrowSize::Medium,
        length: ArrowSize::Medium,
    };
    let mut outline = Outline::new([0, 0, 0, 0xff], 19_050);
    outline.head = Some(arrow(ArrowKind::Oval));
    outline.tail = Some(arrow(ArrowKind::Triangle));
    line.line = Some(outline);
    second.shapes.push(line);
    // A picture.
    let mut picture = Shape::new(
        Frame::new(9_500_000, 1_500_000, 1_800_000, 1_200_000),
        Geometry::Rect,
        Role::Picture,
    );
    picture.picture = Some(Picture {
        image: Arc::from(PNG),
        crop: [0.0, 0.1, 0.0, 0.1],
        ..Picture::default()
    });
    second.shapes.push(picture);
    // A table.
    let style = aster_slides::table::TableStyle::medium_style_2(
        second.look.accent,
        second.look.on_accent,
        [0, 0, 0, 0xff],
    );
    let mut table =
        aster_slides::Table::new_table(2, 2, (4_000_000, 800_000), style, &second.look).unwrap();
    if let Some(text) = table.rows[1].cells[1].text.as_mut() {
        text.insert(TextPos::new(0, 0), "135");
    }
    let mut table_shape = aster_slides::table::new_table_shape(table, deck.size);
    table_shape.frame.y = 4_500_000;
    second.shapes.push(table_shape);
    // Two shapes in a group.
    let mut a = Shape::new(
        Frame::new(500_000, 5_000_000, 600_000, 600_000),
        Geometry::Ellipse,
        Role::Shape,
    );
    a.fill = Some(Fill::Solid([0xc0, 0, 0, 0xff]));
    let mut b = a.clone();
    b.frame.x = 1_300_000;
    second.shapes.push(a);
    second.shapes.push(b);
    let n = second.shapes.len();
    second.assign_uids();
    second.group_objects(&[Object::Shape(n - 2), Object::Shape(n - 1)]);
    deck.slides.push(second);
    // A hidden slide.
    let mut third = deck.layouts[4].slide.clone();
    third.layout = Some(4);
    third.source = None;
    third.hidden = true;
    deck.slides.push(third);
    deck.assign_slide_ids();
    aster_ooxml::pptx_save::save(blank, &deck).unwrap()
}
