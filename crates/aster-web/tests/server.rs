//! The server over real sockets: WebSocket clients, `/rpc`, files, `/mcp`,
//! the static client, and the guards.

mod common;

use std::time::Duration;

use common::*;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

struct Client {
    socket: Socket,
    next: u64,
    notes: Vec<Value>,
}

impl Client {
    /// A socket opened with the cookie of somebody signed in.
    async fn connect(server: &Server, who: &Login) -> Self {
        Self::open(server, Some(&who.cookie)).await
    }

    /// A socket opened without any session.
    async fn anonymous(server: &Server) -> Self {
        Self::open(server, None).await
    }

    async fn open(server: &Server, cookie: Option<&str>) -> Self {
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

    async fn send(&mut self, method: &str, params: Value) -> u64 {
        self.next += 1;
        let id = self.next;
        let text = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.socket
            .send(Message::Text(text.to_string().into()))
            .await
            .unwrap();
        id
    }

    async fn read(&mut self) -> Value {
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
    async fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.send(method, params).await;
        loop {
            let message = self.read().await;
            if message.get("id") == Some(&json!(id)) {
                return message;
            }
            self.notes.push(message);
        }
    }

    async fn ok(&mut self, method: &str, params: Value) -> Value {
        let answer = self.call(method, params).await;
        assert!(answer.get("error").is_none(), "{method}: {answer}");
        answer["result"].clone()
    }

    /// The next notification of this kind.
    async fn note(&mut self, method: &str) -> Value {
        self.note_where(method, |_| true).await
    }

    /// The next notification of this kind that `wanted` accepts.
    async fn note_where(&mut self, method: &str, wanted: impl Fn(&Value) -> bool) -> Value {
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

    async fn users(&mut self, count: usize) -> Value {
        self.note_where("users.changed", |n| {
            n["params"]["users"]
                .as_array()
                .is_some_and(|u| u.len() == count)
        })
        .await
    }

    async fn hello(&mut self) -> Value {
        self.ok("session.hello", json!({})).await
    }
}

/// A workbook of the administrator's.
async fn create(server: &Server) -> String {
    let created = rpc_as(
        server,
        &server.admin,
        "workbook.create",
        json!({ "title": "Shared" }),
    )
    .await;
    created["result"]["workbook"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn set(sheet: u32, r: u32, c: u32, input: &str) -> Value {
    json!({ "type": "set_cells", "sheet": sheet, "cells": [{ "r": r, "c": c, "input": input }] })
}

#[tokio::test]
async fn two_clients_see_each_others_changes_in_order_and_each_others_presence() {
    let server = server().await;
    let wb = create(&server).await;
    let (ann, bo) = (
        make_user(&server, "ann").await,
        make_user(&server, "bob").await,
    );
    for who in ["ann", "bob"] {
        let shared = rpc_as(
            &server,
            &server.admin,
            "share.add",
            json!({ "workbook": wb, "username": who, "role": "edit" }),
        )
        .await;
        assert!(shared.get("error").is_none(), "{shared}");
    }
    let (mut a, mut b) = (
        Client::connect(&server, &ann).await,
        Client::connect(&server, &bo).await,
    );
    let hello_a = a.hello().await;
    b.hello().await;
    // Who a person is comes from their session, as a hash of the account
    // id that cannot be used to name the account.
    let id = hello_a["user"]["id"].as_str().unwrap();
    assert!(id.starts_with("u_") && !id.contains(&ann.account));
    assert_eq!(hello_a["user"]["kind"], "person");
    assert_eq!(hello_a["user"]["name"], "ann");
    assert!(hello_a["user"].get("guest").is_none());
    let joined = a.ok("session.join", json!({ "workbook": wb })).await;
    assert_eq!(joined["info"]["title"], "Shared");
    assert_eq!(joined["role"], "edit");
    assert_eq!(joined["info"]["sheets"][0]["name"], "Sheet1");
    assert_eq!(joined["users"].as_array().unwrap().len(), 1);
    let joined = b.ok("session.join", json!({ "workbook": wb })).await;
    assert_eq!(joined["users"].as_array().unwrap().len(), 2);
    a.users(2).await;
    // Presence goes to the other, not back.
    a.ok("session.presence", json!({ "sheet": 1, "selection": {"r0":1,"c0":1,"r1":2,"c1":2}, "active": {"r":1,"c":1}, "editing": false })).await;
    let presence = b.note("presence.changed").await;
    assert_eq!(presence["params"]["presence"]["user"]["name"], "ann");
    assert_eq!(presence["params"]["presence"]["selection"]["r1"], 2);
    // Changes in order, to both.
    for (i, (who, text)) in [("a", "one"), ("b", "two"), ("a", "three")]
        .iter()
        .enumerate()
    {
        let op_id = format!("op-from-test-{i:010}");
        let client = if *who == "a" { &mut a } else { &mut b };
        let seq = client
            .ok(
                "op.apply",
                json!({ "workbook": wb, "op_id": op_id, "base_seq": i, "op": set(1, 0, 0, text) }),
            )
            .await;
        assert_eq!(seq["seq"], i as u64 + 1);
    }
    for client in [&mut a, &mut b] {
        for (i, (name, text)) in [("ann", "one"), ("bob", "two"), ("ann", "three")]
            .iter()
            .enumerate()
        {
            let applied = client.note("op.applied").await;
            assert_eq!(applied["params"]["seq"], i as u64 + 1);
            assert_eq!(applied["params"]["by"]["name"], *name);
            assert_eq!(applied["params"]["op_id"], format!("op-from-test-{i:010}"));
            assert_eq!(
                applied["params"]["patch"]["cells"][0]["cells"][0]["t"],
                *text
            );
        }
    }
    // Reading cells.
    let cells = a
        .ok(
            "sheet.cells",
            json!({ "workbook": wb, "sheet": 1, "range": {"r0":0,"c0":0,"r1":5,"c1":5} }),
        )
        .await;
    assert_eq!(cells["seq"], 3);
    assert_eq!(cells["cells"][0]["t"], "three");
    // Leaving tells the other.
    a.ok("session.leave", json!({})).await;
    b.users(1).await;
    // A new display name shows after hello again; what the params say
    // about who the caller is is not listened to.
    let changed = rpc_as(
        &server,
        &bo,
        "auth.update_profile",
        json!({ "display_name": "Bobby" }),
    )
    .await;
    assert_eq!(changed["result"]["account"]["display_name"], "Bobby");
    let hello = b
        .ok(
            "session.hello",
            json!({ "client_id": "client-number-00000002", "name": "Mallory" }),
        )
        .await;
    assert_eq!(hello["user"]["name"], "Bobby");
    let users = b
        .note_where("users.changed", |n| {
            n["params"]["users"][0]["user"]["name"] == "Bobby"
        })
        .await;
    assert_eq!(users["params"]["users"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_client_that_reconnects_sends_its_unanswered_change_again_and_it_counts_once() {
    let server = server().await;
    let wb = create(&server).await;
    let mut a = Client::connect(&server, &server.admin).await;
    a.hello().await;
    a.ok("session.join", json!({ "workbook": wb })).await;
    let id = "op-resend-0000000001";
    let first = a
        .ok(
            "op.apply",
            json!({ "workbook": wb, "op_id": id, "base_seq": 0, "op": set(1, 0, 0, "x") }),
        )
        .await;
    drop(a);
    // The connection was lost before the answer was read: do it again.
    let mut a = Client::connect(&server, &server.admin).await;
    a.hello().await;
    a.ok("session.join", json!({ "workbook": wb })).await;
    let again = a
        .ok(
            "op.apply",
            json!({ "workbook": wb, "op_id": id, "base_seq": 0, "op": set(1, 0, 0, "x") }),
        )
        .await;
    assert_eq!(first, again);
    let history = rpc_as(
        &server,
        &server.admin,
        "history.list",
        json!({ "workbook": wb }),
    )
    .await;
    assert_eq!(history["result"]["entries"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn garbage_gets_an_error_and_the_socket_stays_open() {
    let server = server().await;
    let mut a = Client::connect(&server, &server.admin).await;
    for (text, code) in [
        ("not json at all", -32700),
        ("[1,2]", -32600),
        ("{\"jsonrpc\":\"1.0\",\"id\":1,\"method\":\"x\"}", -32600),
        ("{\"jsonrpc\":\"2.0\",\"id\":7,\"method\":\"nope\"}", -32007),
    ] {
        a.socket.send(Message::Text(text.into())).await.unwrap();
        let answer = a.read().await;
        assert_eq!(answer["error"]["code"], code, "{text}: {answer}");
    }
    a.socket
        .send(Message::Binary(vec![1, 2, 3].into()))
        .await
        .unwrap();
    assert_eq!(a.read().await["error"]["code"], -32600);
    // Before hello everything but hello is unauthorized, and still open.
    let answer = a.call("workbook.list", json!({})).await;
    assert_eq!(answer["error"]["code"], -32007);
    assert_eq!(answer["error"]["data"]["code"], "unauthorized");
    a.hello().await;
    let answer = a.call("no.such.method", json!({})).await;
    assert_eq!(answer["error"]["code"], -32601);
    assert!(answer["error"].get("data").is_none());
    let answer = a
        .call(
            "session.presence",
            json!({ "sheet": 1, "selection": null, "active": null, "editing": false }),
        )
        .await;
    assert_eq!(answer["error"]["data"]["code"], "not_joined");
    let answer = a
        .call("session.join", json!({ "workbook": "wb_nothing" }))
        .await;
    assert_eq!(answer["error"]["data"]["code"], "not_found");
    // Signing in is not done over the socket.
    let answer = a
        .call(
            "auth.login",
            json!({ "username": "lin", "password": PASSWORD }),
        )
        .await;
    assert_eq!(answer["error"]["code"], -32601);
    assert!(answer["error"].get("data").is_none());
    let answer = a.call("account.list", json!({})).await;
    assert_eq!(answer["error"]["code"], -32601);
    // A message over 4 MiB is answered, not accepted.
    let big = format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"x\",\"params\":{{\"pad\":\"{}\"}}}}",
        "a".repeat(5 * 1024 * 1024)
    );
    a.socket.send(Message::Text(big.into())).await.unwrap();
    assert_eq!(a.read().await["error"]["data"]["code"], "too_large");
    let still = a.call("workbook.list", json!({})).await;
    assert!(still.get("result").is_some(), "{still}");
}

#[tokio::test]
async fn a_flood_of_messages_is_cut_off() {
    let server = server().await;
    let mut a = Client::anonymous(&server).await;
    let started = std::time::Instant::now();
    let mut closed = false;
    'outer: while started.elapsed() < Duration::from_secs(12) {
        for _ in 0..100 {
            if a.socket
                .send(Message::Text(
                    "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}".into(),
                ))
                .await
                .is_err()
            {
                closed = true;
                break 'outer;
            }
        }
        while let Ok(Some(frame)) =
            tokio::time::timeout(Duration::from_millis(1), a.socket.next()).await
        {
            if matches!(frame, Ok(Message::Close(_)) | Err(_)) {
                closed = true;
                break 'outer;
            }
        }
    }
    assert!(
        closed,
        "a connection sending thousands of messages a second was not closed"
    );
}

#[tokio::test]
async fn http_rpc_has_callers_and_session_methods_are_for_sockets() {
    let server = server().await;
    let created = rpc_as(
        &server,
        &server.admin,
        "workbook.create",
        json!({ "title": "Via HTTP" }),
    )
    .await;
    let wb = created["result"]["workbook"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let listed = rpc_as(&server, &server.admin, "workbook.list", json!({})).await;
    assert_eq!(listed["result"]["workbooks"][0]["title"], "Via HTTP");
    assert_eq!(listed["result"]["workbooks"][0]["role"], "owner");
    let answer = rpc_as(
        &server,
        &server.admin,
        "session.join",
        json!({ "workbook": wb }),
    )
    .await;
    assert_eq!(answer["error"]["data"]["code"], "not_joined");
    // The caller is whoever the cookie says; there is no way to name
    // another person in the call.
    let ann = make_user(&server, "ann").await;
    rpc_as(
        &server,
        &server.admin,
        "share.add",
        json!({ "workbook": wb, "username": "ann", "role": "edit" }),
    )
    .await;
    rpc_as(&server, &server.admin, "op.apply", json!({ "workbook": wb, "op_id": "op-http-00000000001", "base_seq": 0, "op": set(1, 0, 0, "a") })).await;
    let who = [
        ("Cookie", ann.cookie.as_str()),
        ("X-Aster-Client", "client-number-00000009"),
        ("X-Aster-Name", "J%C3%BCrgen"),
    ];
    let applied = rpc(&server, &who, "op.apply", json!({ "workbook": wb, "op_id": "op-http-00000000002", "base_seq": 1, "op": set(1, 1, 0, "b") })).await;
    assert_eq!(applied["result"]["seq"], 2);
    let history = rpc_as(
        &server,
        &server.admin,
        "history.list",
        json!({ "workbook": wb }),
    )
    .await;
    let entries = history["result"]["entries"].as_array().unwrap();
    assert_eq!(entries[0]["by"]["name"], "ann");
    assert_eq!(entries[1]["by"]["name"], "Lin");
    // Errors keep their shapes over HTTP too.
    let answer = rpc_as(&server, &server.admin, "op.apply", json!({ "workbook": wb, "op_id": "op-http-00000000003", "base_seq": 2, "op": { "type": "delete_sheet", "sheet": 1 } })).await;
    assert_eq!(answer["error"]["code"], -32005);
    assert_eq!(answer["error"]["data"]["reason"], "last_sheet");
    let answer = rpc_as(
        &server,
        &server.admin,
        "op.apply",
        json!({ "workbook": wb, "op_id": "bad id", "base_seq": 2, "op": set(1, 0, 0, "a") }),
    )
    .await;
    assert_eq!(answer["error"]["code"], -32602);
    // Wrong content type, bad token, no session.
    let answer = http(
        &server,
        "POST",
        "/rpc",
        &[("Content-Type", "text/plain")],
        b"{}",
    )
    .await;
    assert_eq!(answer.status, 400);
    let answer = rpc(
        &server,
        &[("Authorization", "Bearer ast_nope")],
        "workbook.list",
        json!({}),
    )
    .await;
    assert_eq!(answer["error"]["data"]["code"], "unauthorized");
    let answer = rpc(&server, &[], "workbook.list", json!({})).await;
    assert_eq!(answer["error"]["data"]["code"], "unauthorized");
    let answer = http(
        &server,
        "POST",
        "/rpc",
        &[
            ("Content-Type", "application/json; charset=utf-8"),
            ("Cookie", &server.admin.cookie),
        ],
        b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"workbook.list\"}",
    )
    .await;
    assert_eq!(answer.status, 200);
}

#[tokio::test]
async fn a_token_over_rpc_is_held_to_its_workbook_and_scope() {
    let server = server().await;
    let wb = create(&server).await;
    let other = create(&server).await;
    let edit = rpc_as(
        &server,
        &server.admin,
        "token.create",
        json!({ "workbook": wb, "name": "Claude", "scope": "edit" }),
    )
    .await;
    let secret = edit["result"]["secret"].as_str().unwrap().to_owned();
    assert_eq!(secret.len(), 47);
    assert!(!edit["result"]["token"].to_string().contains(&secret));
    let read = rpc_as(
        &server,
        &server.admin,
        "token.create",
        json!({ "workbook": wb, "name": "Reader", "scope": "read" }),
    )
    .await;
    let read_secret = read["result"]["secret"].as_str().unwrap().to_owned();
    let auth = format!("Bearer {secret}");
    let headers = [("Authorization", auth.as_str())];
    let applied = rpc(&server, &headers, "op.apply", json!({ "workbook": wb, "op_id": "op-token-0000000001", "base_seq": 0, "op": set(1, 0, 0, "ai") })).await;
    assert_eq!(applied["result"]["seq"], 1);
    let history = rpc_as(
        &server,
        &server.admin,
        "history.list",
        json!({ "workbook": wb }),
    )
    .await;
    assert_eq!(history["result"]["entries"][0]["by"]["kind"], "ai");
    assert_eq!(history["result"]["entries"][0]["by"]["name"], "Claude");
    // Another workbook is as good as not there.
    for (method, params) in [
        ("workbook.info", json!({ "workbook": other })),
        (
            "op.apply",
            json!({ "workbook": other, "op_id": "op-token-0000000002", "base_seq": 0, "op": set(1, 0, 0, "x") }),
        ),
    ] {
        let answer = rpc(&server, &headers, method, params).await;
        assert_eq!(
            answer["error"]["data"]["code"], "not_found",
            "{method}: {answer}"
        );
    }
    // And the people's methods are not for it.
    for (method, params) in [
        ("workbook.list", json!({})),
        ("workbook.create", json!({})),
        ("token.list", json!({ "workbook": wb })),
        (
            "token.create",
            json!({ "workbook": wb, "name": "x", "scope": "edit" }),
        ),
        ("token.revoke", json!({ "workbook": wb, "token": "t_1" })),
        (
            "version.restore",
            json!({ "workbook": wb, "version": "v_1" }),
        ),
    ] {
        let answer = rpc(&server, &headers, method, params).await;
        assert_eq!(
            answer["error"]["data"]["code"], "forbidden",
            "{method}: {answer}"
        );
    }
    // A read token reads and cannot change.
    let read_auth = format!("Bearer {read_secret}");
    let read_headers = [("Authorization", read_auth.as_str())];
    let info = rpc(
        &server,
        &read_headers,
        "workbook.info",
        json!({ "workbook": wb }),
    )
    .await;
    assert_eq!(info["result"]["info"]["seq"], 1);
    let answer = rpc(&server, &read_headers, "op.apply", json!({ "workbook": wb, "op_id": "op-token-0000000003", "base_seq": 1, "op": set(1, 0, 0, "x") })).await;
    assert_eq!(answer["error"]["data"]["code"], "forbidden");
    assert!(
        answer["error"]["message"]
            .as_str()
            .unwrap()
            .contains("read-only")
    );
    // Revoked: no more.
    let listed = rpc_as(
        &server,
        &server.admin,
        "token.list",
        json!({ "workbook": wb }),
    )
    .await;
    let id = listed["result"]["tokens"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "Claude")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        listed["result"]["tokens"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "Claude")
            .unwrap()["calls"]
            .as_u64()
            .unwrap()
            >= 1
    );
    rpc_as(
        &server,
        &server.admin,
        "token.revoke",
        json!({ "workbook": wb, "token": id }),
    )
    .await;
    let answer = rpc(
        &server,
        &headers,
        "workbook.info",
        json!({ "workbook": wb }),
    )
    .await;
    assert_eq!(answer["error"]["data"]["code"], "unauthorized");
}

#[tokio::test]
async fn an_upload_is_stored_and_downloads_with_what_it_had_and_what_was_changed() {
    let server = server().await;
    let cookie = server.admin.cookie.clone();
    let me = [("Cookie", cookie.as_str())];
    let file = fixture::workbook();
    let answer = http(
        &server,
        "POST",
        "/api/workbooks",
        &[
            ("X-Aster-Title", "Quarter%20%E4%BA%88%E7%AE%97"),
            ("Cookie", &cookie),
        ],
        &file,
    )
    .await;
    assert_eq!(
        answer.status,
        200,
        "{}",
        String::from_utf8_lossy(&answer.body)
    );
    let summary = &answer.json()["workbook"];
    assert_eq!(summary["title"], "Quarter 予算");
    assert_eq!(summary["seq"], 0);
    let wb = summary["id"].as_str().unwrap().to_owned();
    let info = rpc_as(
        &server,
        &server.admin,
        "workbook.info",
        json!({ "workbook": wb }),
    )
    .await;
    assert_eq!(info["result"]["info"]["sheets"][0]["name"], "Sheet1");
    let cells = rpc_as(
        &server,
        &server.admin,
        "sheet.cells",
        json!({ "workbook": wb, "sheet": 1, "range": {"r0":0,"c0":0,"r1":3,"c1":1} }),
    )
    .await;
    assert_eq!(cells["result"]["cells"].as_array().unwrap().len(), 8);
    rpc_as(&server, &server.admin, "op.apply", json!({ "workbook": wb, "op_id": "op-upload-000000001", "base_seq": 0, "op": set(1, 1, 1, "99") })).await;
    let down = http(
        &server,
        "GET",
        &format!("/api/workbooks/{wb}/download"),
        &me,
        b"",
    )
    .await;
    assert_eq!(down.status, 200);
    assert!(
        down.header("content-type")
            .unwrap()
            .contains("spreadsheetml.sheet")
    );
    let disposition = down.header("content-disposition").unwrap();
    assert!(
        disposition.contains("filename*=UTF-8''Quarter%20%E4%BA%88%E7%AE%97.xlsx"),
        "{disposition}"
    );
    let again = aster_ooxml::xlsx::read(down.body.clone()).unwrap();
    assert_eq!(
        again.sheets[0]
            .cell(aster_sheets::CellRef::new(1, 1))
            .unwrap()
            .value,
        aster_sheets::Value::Number(99.0)
    );
    // What the file held and the server does not show is still there.
    let mut package = aster_ooxml::Package::open(down.body).unwrap();
    assert!(package.has("xl/charts/chart1.xml"));
    assert!(package.has("xl/media/image1.png"));
    assert!(
        String::from_utf8(package.read("xl/worksheets/sheet1.xml").unwrap())
            .unwrap()
            .contains("dataValidation")
    );
    // A version downloads too.
    let version = rpc_as(
        &server,
        &server.admin,
        "version.create",
        json!({ "workbook": wb, "name": "Kept" }),
    )
    .await;
    let vid = version["result"]["version"]["id"].as_str().unwrap();
    let down = http(
        &server,
        "GET",
        &format!("/api/workbooks/{wb}/versions/{vid}/download"),
        &me,
        b"",
    )
    .await;
    assert_eq!(down.status, 200);
    assert_eq!(
        down.header("content-length")
            .unwrap()
            .parse::<u64>()
            .unwrap(),
        version["result"]["version"]["size"].as_u64().unwrap()
    );
    // Refusals.
    assert_eq!(
        http(
            &server,
            "GET",
            "/api/workbooks/wb_missing/download",
            &me,
            b""
        )
        .await
        .status,
        404
    );
    assert_eq!(
        http(
            &server,
            "GET",
            &format!("/api/workbooks/{wb}/versions/v_missing/download"),
            &me,
            b""
        )
        .await
        .status,
        404
    );
    let bad = http(
        &server,
        "POST",
        "/api/workbooks",
        &me,
        b"this is not a zip file",
    )
    .await;
    assert_eq!(bad.status, 400);
    assert_eq!(bad.json()["error"]["data"]["code"], "bad_file");
    assert_eq!(
        http(&server, "POST", "/api/workbooks", &me, b"")
            .await
            .status,
        400
    );
    // Over 32 MiB is refused before it is read.
    let big = vec![0u8; 33 * 1024 * 1024];
    let too_big = http(&server, "POST", "/api/workbooks", &me, &big).await;
    assert_eq!(too_big.status, 413);
    assert_eq!(too_big.json()["error"]["data"]["code"], "too_large");
}

#[tokio::test]
async fn pages_of_other_sites_are_not_answered() {
    let server = server().await;
    let own = format!("http://{}", server.addr);
    for path in ["/rpc", "/mcp", "/api/workbooks"] {
        let answer = http(
            &server,
            "POST",
            path,
            &[
                ("Origin", "http://evil.example"),
                ("Content-Type", "application/json"),
            ],
            b"{}",
        )
        .await;
        assert_eq!(answer.status, 403, "{path}");
        assert_eq!(answer.json()["error"]["data"]["code"], "forbidden");
    }
    let refused = tokio_tungstenite::connect_async(
        tokio_tungstenite::tungstenite::client::IntoClientRequest::into_client_request(format!(
            "ws://{}/ws",
            server.addr
        ))
        .map(|mut r| {
            r.headers_mut()
                .insert("Origin", "http://evil.example".parse().unwrap());
            r
        })
        .unwrap(),
    )
    .await;
    assert!(
        refused.is_err(),
        "a WebSocket from another site was accepted"
    );
    // The server's own origin and no origin at all pass.
    let ok = http(
        &server,
        "POST",
        "/rpc",
        &[("Origin", &own), ("Content-Type", "application/json")],
        b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"workbook.list\"}",
    )
    .await;
    assert_eq!(ok.status, 200);
    // An allowed origin passes.
    let server = server_with(aster_web::http::Config {
        allow_origins: vec!["http://localhost:5173".into()],
        static_dir: None,
        ..Default::default()
    })
    .await;
    let ok = http(
        &server,
        "POST",
        "/rpc",
        &[
            ("Origin", "http://localhost:5173"),
            ("Content-Type", "application/json"),
        ],
        b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"workbook.list\"}",
    )
    .await;
    assert_eq!(ok.status, 200);
}

#[tokio::test]
async fn the_client_is_served_with_caching_and_unknown_paths_get_the_page() {
    let server = server().await;
    let index = http(&server, "GET", "/", &[], b"").await;
    assert_eq!(index.status, 200);
    assert!(
        index
            .header("content-type")
            .unwrap()
            .starts_with("text/html")
    );
    assert_eq!(index.header("cache-control"), Some("no-cache"));
    let route = http(&server, "GET", "/w/wb_123", &[], b"").await;
    assert_eq!(route.status, 200);
    assert_eq!(route.body, index.body);
    assert_eq!(
        http(&server, "GET", "/api/nothing", &[], b"").await.status,
        404
    );
    assert_eq!(http(&server, "DELETE", "/", &[], b"").await.status, 405);
    // A folder given with --static-dir wins, and cannot be left.
    let dir = std::env::temp_dir().join(format!(
        "aster-web-static-{}",
        aster_web::ids::new_id("t").unwrap()
    ));
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    std::fs::write(dir.join("index.html"), "<p>mine</p>").unwrap();
    std::fs::write(dir.join("assets/app-abc123.js"), "let x = 1;").unwrap();
    std::fs::write(
        dir.parent().unwrap().join("aster-secret-file.txt"),
        "secret",
    )
    .unwrap();
    let server = server_with(aster_web::http::Config {
        allow_origins: vec![],
        static_dir: Some(dir.clone()),
        ..Default::default()
    })
    .await;
    let index = http(&server, "GET", "/", &[], b"").await;
    assert_eq!(index.body, b"<p>mine</p>");
    let asset = http(&server, "GET", "/assets/app-abc123.js", &[], b"").await;
    assert_eq!(
        asset.header("cache-control"),
        Some("public, max-age=31536000, immutable")
    );
    assert!(
        asset
            .header("content-type")
            .unwrap()
            .starts_with("text/javascript")
    );
    assert_eq!(
        http(&server, "GET", "/some/route", &[], b"").await.body,
        b"<p>mine</p>"
    );
    for path in [
        "/../aster-secret-file.txt",
        "/%2e%2e/aster-secret-file.txt",
        "/assets/../../aster-secret-file.txt",
    ] {
        let answer = http(&server, "GET", path, &[], b"").await;
        assert_eq!(answer.body, b"<p>mine</p>", "{path} left the folder");
    }
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::remove_file(std::env::temp_dir().join("aster-secret-file.txt")).unwrap();
}

#[tokio::test]
async fn a_connection_too_slow_to_read_is_cut_off_instead_of_filling_the_server() {
    let server = server().await;
    let wb = create(&server).await;
    let me = caller(1);
    let (out, mut rx) = aster_web::room::Outbox::new();
    let kick = out.kick.clone();
    server
        .hub
        .ask(&wb, |reply| aster_web::room::Cmd::Join {
            subject: aster_web::access::Subject::Granted(aster_web::protocol::Role::Owner),
            role: Default::default(),
            conn: 1,
            user: me.user.clone(),
            out: out.clone(),
            reply,
        })
        .await
        .unwrap();
    for i in 0..(aster_web::room::OUTBOX as u64 + 20) {
        server
            .hub
            .apply(&wb, &me, &op_id(i), i, put(1, &[(0, 0, "x")]))
            .await
            .unwrap();
    }
    tokio::time::timeout(Duration::from_secs(2), kick.notified())
        .await
        .expect("the slow connection was told to go");
    // The queue never grew past its bound.
    let mut held = 0;
    while rx.try_recv().is_ok() {
        held += 1;
    }
    assert!(held <= aster_web::room::OUTBOX);
}

#[tokio::test]
async fn a_foreign_host_name_is_refused_everywhere() {
    let server = server_with(aster_web::http::Config {
        allow_hosts: vec!["office.example".into()],
        ..Default::default()
    })
    .await;
    let port = server.addr.port();
    let evil = format!("evil.example:{port}");
    let origin = format!("http://evil.example:{port}");
    let call = br#"{"jsonrpc":"2.0","id":1,"method":"workbook.list","params":{}}"#;
    let json = [
        ("Content-Type", "application/json"),
        ("Origin", origin.as_str()),
    ];
    for answer in [
        http_as(&server, &evil, "POST", "/rpc", &json, call).await,
        http_as(&server, &evil, "GET", "/", &[], b"").await,
        http_as(&server, &evil, "GET", "/index.html", &[], b"").await,
        http_as(
            &server,
            &evil,
            "GET",
            "/ws",
            &[
                ("Connection", "Upgrade"),
                ("Upgrade", "websocket"),
                ("Sec-WebSocket-Version", "13"),
                ("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ=="),
                ("Origin", origin.as_str()),
            ],
            b"",
        )
        .await,
    ] {
        assert_eq!(
            answer.status,
            403,
            "{}",
            String::from_utf8_lossy(&answer.body)
        );
        assert_eq!(answer.json()["error"]["code"], -32003);
    }
    // No Host header at all.
    let mut stream = tokio::net::TcpStream::connect(server.addr).await.unwrap();
    tokio::io::AsyncWriteExt::write_all(&mut stream, b"GET / HTTP/1.0\r\n\r\n")
        .await
        .unwrap();
    let mut raw = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut stream, &mut raw)
        .await
        .unwrap();
    assert!(
        String::from_utf8_lossy(&raw).starts_with("HTTP/1.0 403")
            || String::from_utf8_lossy(&raw).starts_with("HTTP/1.1 403")
    );
    // The right names are answered, and so is one given with --allow-host.
    let own = format!("localhost:{port}");
    assert_eq!(
        http_as(
            &server,
            &own,
            "POST",
            "/rpc",
            &[("Content-Type", "application/json")],
            call
        )
        .await
        .status,
        200
    );
    assert_eq!(
        http_as(&server, "office.example", "GET", "/", &[], b"")
            .await
            .status,
        200
    );
    assert_eq!(http(&server, "GET", "/", &[], b"").await.status, 200);
}
