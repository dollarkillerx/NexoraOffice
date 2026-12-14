//! The Markdown tools of `/mcp`: what a token for a Markdown document can
//! read and change, in read and in edit scope.

mod common;

use common::*;
use serde_json::{Value, json};

struct Fixture {
    server: Server,
    doc: String,
    edit: String,
    read: String,
}

async fn setup(text: &str) -> Fixture {
    let server = server().await;
    let made = rpc_as(
        &server,
        &server.admin,
        "doc.create",
        json!({ "title": "Meeting notes", "kind": "markdown" }),
    )
    .await;
    let doc = ok(&made)["doc"]["id"].as_str().unwrap().to_owned();
    ok(&rpc_as(
        &server,
        &server.admin,
        "op.apply",
        json!({ "doc": doc, "op_id": "op-mdmcp-seed-0001", "base_seq": 0,
            "op": { "type": "edit", "edits": [{ "at": 0, "del": 0, "ins": text }] } }),
    )
    .await);
    let mut secrets = Vec::new();
    for scope in ["edit", "read"] {
        let made = rpc_as(
            &server,
            &server.admin,
            "token.create",
            json!({ "doc": doc, "name": scope, "scope": scope }),
        )
        .await;
        secrets.push(ok(&made)["secret"].as_str().unwrap().to_owned());
    }
    Fixture {
        server,
        doc,
        edit: secrets[0].clone(),
        read: secrets[1].clone(),
    }
}

async fn mcp(f: &Fixture, secret: &str, method: &str, params: Value) -> Value {
    let auth = format!("Bearer {secret}");
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    let answer = http(
        &f.server,
        "POST",
        "/mcp",
        &[
            ("Content-Type", "application/json"),
            ("Authorization", &auth),
        ],
        body.to_string().as_bytes(),
    )
    .await;
    assert_eq!(answer.status, 200);
    answer.json()
}

/// The text of a tool's answer and whether it was an error.
async fn tool(f: &Fixture, secret: &str, name: &str, arguments: Value) -> (String, bool) {
    let answer = mcp(
        f,
        secret,
        "tools/call",
        json!({ "name": name, "arguments": arguments }),
    )
    .await;
    let result = &answer["result"];
    (
        result["content"][0]["text"].as_str().unwrap().to_owned(),
        result["isError"].as_bool().unwrap(),
    )
}

async fn current(f: &Fixture) -> String {
    let read = rpc_as(
        &f.server,
        &f.server.admin,
        "text.read",
        json!({ "doc": f.doc }),
    )
    .await;
    ok(&read)["text"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn the_tools_and_the_instructions_are_those_of_the_kind() {
    let f = setup("# One\n").await;
    let init = mcp(
        &f,
        &f.edit,
        "initialize",
        json!({ "protocolVersion": "2025-06-18" }),
    )
    .await;
    let instructions = init["result"]["instructions"].as_str().unwrap();
    assert!(instructions.contains("Markdown"));
    assert!(instructions.contains("Meeting notes"));
    assert!(!instructions.contains("workbook_info"));
    let list = mcp(&f, &f.edit, "tools/list", json!({})).await;
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "read_document",
            "get_outline",
            "search_document",
            "insert_text",
            "replace_lines",
            "find_and_replace",
            "list_versions",
            "save_version"
        ]
    );
    // A tool of the other kind is not there to call.
    let (text, error) = tool(&f, &f.edit, "workbook_info", json!({})).await;
    assert!(error, "{text}");
    // And a sheet's token is told the sheet's.
    let server = &f.server;
    let sheet = rpc_as(server, &server.admin, "doc.create", json!({ "title": "S" })).await;
    let sheet = ok(&sheet)["doc"]["id"].as_str().unwrap().to_owned();
    let made = rpc_as(
        server,
        &server.admin,
        "token.create",
        json!({ "doc": sheet, "name": "s", "scope": "edit" }),
    )
    .await;
    let secret = ok(&made)["secret"].as_str().unwrap().to_owned();
    let list = mcp(&f, &secret, "tools/list", json!({})).await;
    assert_eq!(list["result"]["tools"][0]["name"], "workbook_info");
    let (text, error) = tool(&f, &secret, "read_document", json!({})).await;
    assert!(error, "{text}");
}

#[tokio::test]
async fn reading_tools() {
    let text = "# Title\n\nSome text \u{1F600} here\n## Sub \u{4E2D}\u{6587}\nmore text\n\n```\n# not a heading\n```\n";
    let f = setup(text).await;
    // Both scopes read.
    for secret in [&f.read, &f.edit] {
        let (all, error) = tool(&f, secret, "read_document", json!({})).await;
        assert!(!error);
        assert!(
            all.starts_with("[lines 1-10 of 10]\n1: # Title\n2: \n3: Some text \u{1F600} here\n"),
            "{all}"
        );
        assert!(all.contains("4: ## Sub \u{4E2D}\u{6587}\n"));
        assert!(all.ends_with("10: \n"));
        let (part, _) = tool(
            &f,
            secret,
            "read_document",
            json!({ "start_line": 3, "max_lines": 2 }),
        )
        .await;
        assert_eq!(
            part,
            "[lines 3-4 of 10]\n3: Some text \u{1F600} here\n4: ## Sub \u{4E2D}\u{6587}\n[6 more lines; read on with start_line 5]\n"
        );
        let (outline, _) = tool(&f, secret, "get_outline", json!({})).await;
        assert_eq!(
            serde_json::from_str::<Value>(&outline).unwrap(),
            json!({ "headings": [
                { "level": 1, "text": "Title", "line": 1 },
                { "level": 2, "text": "Sub \u{4E2D}\u{6587}", "line": 4 }
            ] })
        );
        let (found, _) = tool(&f, secret, "search_document", json!({ "query": "TEXT" })).await;
        assert_eq!(
            found,
            "[2 matches on 2 lines]\n3: Some text \u{1F600} here\n5: more text\n"
        );
        let (found, _) = tool(
            &f,
            secret,
            "search_document",
            json!({ "query": "TEXT", "case_sensitive": true }),
        )
        .await;
        assert_eq!(found, "[0 matches on 0 lines]\n");
        let (found, _) = tool(
            &f,
            secret,
            "search_document",
            json!({ "query": "^#+ ", "regex": true }),
        )
        .await;
        assert!(
            found.starts_with("[3 matches on 3 lines]\n1: # Title\n4: ## Sub"),
            "{found}"
        );
        let (bad, error) = tool(
            &f,
            secret,
            "search_document",
            json!({ "query": "(", "regex": true }),
        )
        .await;
        assert!(error, "{bad}");
        let (versions, _) = tool(&f, secret, "list_versions", json!({})).await;
        assert!(versions.contains("versions"));
    }
}

#[tokio::test]
async fn a_read_token_changes_nothing() {
    let f = setup("abc\n").await;
    for (name, arguments) in [
        ("insert_text", json!({ "text": "x", "position": "start" })),
        (
            "replace_lines",
            json!({ "start_line": 1, "end_line": 1, "text": "x" }),
        ),
        ("find_and_replace", json!({ "find": "a", "replace": "b" })),
        ("save_version", json!({ "name": "v" })),
    ] {
        let (text, error) = tool(&f, &f.read, name, arguments).await;
        assert!(error, "{name}: {text}");
        assert!(text.contains("read-only"), "{text}");
    }
    assert_eq!(current(&f).await, "abc\n");
}

#[tokio::test]
async fn insert_text() {
    let f = setup("one\ntwo\n").await;
    let (text, error) = tool(
        &f,
        &f.edit,
        "insert_text",
        json!({ "text": "# Top\n", "position": "start" }),
    )
    .await;
    assert!(!error, "{text}");
    let said: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(said["ok"], true);
    assert_eq!(said["change_number"], 2);
    assert_eq!(current(&f).await, "# Top\none\ntwo\n");
    tool(
        &f,
        &f.edit,
        "insert_text",
        json!({ "text": "\u{1F600}end", "position": "end" }),
    )
    .await;
    assert_eq!(current(&f).await, "# Top\none\ntwo\n\u{1F600}end");
    // Before line 3, and one past the last line (the end).
    tool(
        &f,
        &f.edit,
        "insert_text",
        json!({ "text": "mid\n", "position": "line", "line": 3 }),
    )
    .await;
    assert_eq!(current(&f).await, "# Top\none\nmid\ntwo\n\u{1F600}end");
    for (arguments, wanted) in [
        (
            json!({ "text": "x", "position": "line", "line": 0 }),
            "outside",
        ),
        (
            json!({ "text": "x", "position": "line", "line": 99 }),
            "outside",
        ),
        (json!({ "text": "x", "position": "line" }), "needs `line`"),
        (json!({ "text": "x", "position": "cursor" }), "position"),
        (json!({ "position": "end" }), "`text`"),
        (json!({ "text": "a\u{0}b", "position": "end" }), "NUL"),
    ] {
        let (text, error) = tool(&f, &f.edit, "insert_text", arguments).await;
        assert!(error && text.contains(wanted), "{text}");
    }
    // Windows line ends are made plain.
    tool(
        &f,
        &f.edit,
        "insert_text",
        json!({ "text": "a\r\nb", "position": "start" }),
    )
    .await;
    assert!(current(&f).await.starts_with("a\nb# Top"));
}

#[tokio::test]
async fn replace_lines() {
    let f = setup("a\nb\nc\nd").await;
    let (text, error) = tool(
        &f,
        &f.edit,
        "replace_lines",
        json!({ "start_line": 2, "end_line": 3, "text": "X\nY\nZ" }),
    )
    .await;
    assert!(!error, "{text}");
    assert_eq!(current(&f).await, "a\nX\nY\nZ\nd");
    // Empty text deletes the lines with a line break.
    tool(
        &f,
        &f.edit,
        "replace_lines",
        json!({ "start_line": 2, "end_line": 4, "text": "" }),
    )
    .await;
    assert_eq!(current(&f).await, "a\nd");
    tool(
        &f,
        &f.edit,
        "replace_lines",
        json!({ "start_line": 2, "end_line": 2, "text": "" }),
    )
    .await;
    assert_eq!(current(&f).await, "a");
    tool(
        &f,
        &f.edit,
        "replace_lines",
        json!({ "start_line": 1, "end_line": 1, "text": "" }),
    )
    .await;
    assert_eq!(current(&f).await, "");
    let (text, error) = tool(
        &f,
        &f.edit,
        "replace_lines",
        json!({ "start_line": 1, "end_line": 5, "text": "x" }),
    )
    .await;
    assert!(error && text.contains("not in the document"), "{text}");
    let (text, error) = tool(
        &f,
        &f.edit,
        "replace_lines",
        json!({ "start_line": 2, "end_line": 1, "text": "x" }),
    )
    .await;
    assert!(error, "{text}");
    let (text, error) = tool(&f, &f.edit, "replace_lines", json!({ "start_line": 1 })).await;
    assert!(error, "{text}");
}

#[tokio::test]
async fn find_and_replace() {
    let f = setup("cat \u{1F600} cat\nDog cat\n").await;
    // By default exactly one match must exist.
    let (text, error) = tool(
        &f,
        &f.edit,
        "find_and_replace",
        json!({ "find": "cat", "replace": "owl" }),
    )
    .await;
    assert!(error && text.contains("3 matches"), "{text}");
    assert_eq!(current(&f).await, "cat \u{1F600} cat\nDog cat\n");
    let (text, error) = tool(
        &f,
        &f.edit,
        "find_and_replace",
        json!({ "find": "Dog", "replace": "Fox" }),
    )
    .await;
    assert!(!error, "{text}");
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["replaced"], 1);
    let (text, _) = tool(
        &f,
        &f.edit,
        "find_and_replace",
        json!({ "find": "cat", "replace": "owl", "all": true, "limit": 2 }),
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["replaced"], 2);
    assert_eq!(current(&f).await, "owl \u{1F600} owl\nFox cat\n");
    // Case matters by default; groups work with regex.
    let (text, _) = tool(
        &f,
        &f.edit,
        "find_and_replace",
        json!({ "find": "FOX", "replace": "x", "all": true }),
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["replaced"], 0);
    let (text, _) = tool(
        &f,
        &f.edit,
        "find_and_replace",
        json!({ "find": "(\\w+) (cat)", "replace": "$2 $1", "regex": true }),
    )
    .await;
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["replaced"], 1);
    assert_eq!(current(&f).await, "owl \u{1F600} owl\ncat Fox\n");
    // The change is one `edit` op that holds only what differs.
    let changes = rpc_as(
        &f.server,
        &f.server.admin,
        "text.changes",
        json!({ "doc": f.doc, "after_seq": 0 }),
    )
    .await;
    let changes = ok(&changes)["changes"].as_array().unwrap().clone();
    let last = changes.last().unwrap();
    assert_eq!(last["by"]["kind"], "ai");
    assert_eq!(last["op"]["type"], "edit");
    assert_eq!(
        last["op"]["edits"],
        json!([{ "at": 11, "del": 7, "ins": "cat Fox" }])
    );
    // A replacement that changes nothing makes no change.
    let before = changes.len();
    let (text, _) = tool(
        &f,
        &f.edit,
        "find_and_replace",
        json!({ "find": "owl", "replace": "owl", "all": true }),
    )
    .await;
    let said: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(said["change_number"], Value::Null);
    let after = rpc_as(
        &f.server,
        &f.server.admin,
        "text.changes",
        json!({ "doc": f.doc, "after_seq": 0 }),
    )
    .await;
    assert_eq!(ok(&after)["changes"].as_array().unwrap().len(), before);
}

#[tokio::test]
async fn a_change_keeps_what_people_typed_and_is_shown_to_everyone() {
    let f = setup("hello world\n").await;
    let mut person = Client::connect(&f.server, &f.server.admin).await;
    person.hello().await;
    person.ok("session.join", json!({ "doc": f.doc })).await;
    // The person typed at the front on the text they had (seq 1).
    let typed = person
        .call(
            "op.apply",
            json!({ "doc": f.doc, "op_id": "op-mdmcp-typed-001", "base_seq": 1,
                "op": { "type": "edit", "edits": [{ "at": 0, "del": 0, "ins": "Oh, " }] } }),
        )
        .await;
    assert!(typed.get("error").is_none(), "{typed}");
    let (text, error) = tool(
        &f,
        &f.edit,
        "find_and_replace",
        json!({ "find": "world", "replace": "there" }),
    )
    .await;
    assert!(!error, "{text}");
    let note = person
        .note_where("op.applied", |n| n["params"]["by"]["kind"] == "ai")
        .await;
    assert_eq!(note["params"]["by"]["name"], "edit");
    assert_eq!(note["params"]["seq"], 3);
    assert_eq!(current(&f).await, "Oh, hello there\n");
}
