//! The Word tools of `/mcp`: what a token for a Word document can read and
//! change, in read and in edit scope.

mod common;

use aster_ooxml::docx;
use common::*;
use serde_json::{Value, json};

struct Fixture {
    server: Server,
    doc: String,
    edit: String,
    read: String,
}

async fn setup() -> Fixture {
    let server = server().await;
    let answer = http(
        &server,
        "POST",
        "/api/docs",
        &[
            ("Cookie", &server.admin.cookie),
            ("X-Aster-Kind", "writer"),
            ("X-Aster-Title", "Weekly report"),
        ],
        &model_docx(),
    )
    .await;
    assert_eq!(
        answer.status,
        200,
        "{}",
        String::from_utf8_lossy(&answer.body)
    );
    let doc = answer.json()["doc"]["id"].as_str().unwrap().to_owned();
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

async fn good(f: &Fixture, name: &str, arguments: Value) -> Value {
    let (text, error) = tool(f, &f.edit, name, arguments).await;
    assert!(!error, "{name}: {text}");
    serde_json::from_str(&text).unwrap_or(Value::String(text))
}

async fn bad(f: &Fixture, name: &str, arguments: Value) -> String {
    let (text, error) = tool(f, &f.edit, name, arguments).await;
    assert!(error, "{name} should have been refused: {text}");
    text
}

/// The texts of the top-level blocks, as people see them.
async fn texts(f: &Fixture) -> Vec<String> {
    let read = rpc_as(
        &f.server,
        &f.server.admin,
        "writer.blocks",
        json!({ "doc": f.doc }),
    )
    .await;
    ok(&read)["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| {
            if b["type"] == "table" {
                "<table>".to_owned()
            } else {
                b["spans"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|s| s["t"].as_str().unwrap())
                    .collect()
            }
        })
        .collect()
}

#[tokio::test]
async fn the_tools_and_the_instructions_are_those_of_a_word_document() {
    let f = setup().await;
    let init = mcp(
        &f,
        &f.edit,
        "initialize",
        json!({ "protocolVersion": "2025-06-18" }),
    )
    .await;
    let instructions = init["result"]["instructions"].as_str().unwrap();
    assert!(instructions.contains("Word"));
    assert!(instructions.contains("Weekly report"));
    assert!(!instructions.contains("workbook_info"));
    let list = mcp(&f, &f.edit, "tools/list", json!({})).await;
    let tools = list["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "read_word",
            "get_outline",
            "search_document",
            "insert_paragraphs",
            "replace_paragraphs",
            "delete_blocks",
            "find_and_replace",
            "format_text",
            "edit_table",
            "list_versions",
            "save_version"
        ]
    );
    for tool in tools {
        let spec = aster_tools::find(tool["name"].as_str().unwrap());
        if let Some(spec) = spec {
            assert_eq!(tool["description"], spec.description);
            assert!(tool["inputSchema"]["properties"].get("document").is_none());
            assert!(
                !tool["inputSchema"]["required"]
                    .as_array()
                    .is_some_and(|r| r.iter().any(|n| n == "document"))
            );
        }
    }
    // A tool of another kind is not there.
    assert!(
        bad(&f, "read_document", json!({}))
            .await
            .contains("no tool")
    );
    assert!(bad(&f, "write_cells", json!({})).await.contains("no tool"));
}

#[tokio::test]
async fn reading_gives_numbered_blocks_headings_search_and_parts() {
    let f = setup().await;
    let read = good(&f, "read_word", json!({})).await;
    assert_eq!(read["blocks_total"], 7);
    assert_eq!(read["blocks"][0]["block"], 1);
    assert_eq!(read["blocks"][0]["text"], "Report");
    assert_eq!(read["blocks"][0]["heading"], 1);
    assert_eq!(read["blocks"][2]["list"]["kind"], "bullet");
    assert_eq!(read["blocks"][4]["objects"], 1);
    assert_eq!(read["blocks"][5]["type"], "table");
    assert_eq!(read["blocks"][5]["rows"], 2);
    assert_eq!(read["kept_unseen"]["comments"], 1);
    // In parts.
    let part = good(
        &f,
        "read_word",
        json!({ "start_block": 2, "max_blocks": 2 }),
    )
    .await;
    assert_eq!(part["blocks"][0]["block"], 2);
    assert_eq!(part["blocks"].as_array().unwrap().len(), 2);
    assert_eq!(part["next_block"], 4);
    let rows = good(
        &f,
        "read_word",
        json!({ "start_block": 6, "start_row": 2, "max_rows": 1 }),
    )
    .await;
    assert_eq!(rows["blocks"][0]["start_row"], 2);
    let outline = good(&f, "get_outline", json!({})).await;
    assert_eq!(
        outline["headings"],
        json!([{ "block": 1, "level": 1, "text": "Report" }])
    );
    let found = good(&f, "search_document", json!({ "query": "ITEM" })).await;
    assert_eq!(found["matches"], 2);
    assert_eq!(found["found"][0]["block"], 3);
    let found = good(
        &f,
        "search_document",
        json!({ "query": "it.m \\w+", "regex": true }),
    )
    .await;
    assert_eq!(found["matches"], 2);
    assert!(
        bad(
            &f,
            "search_document",
            json!({ "query": "(", "regex": true })
        )
        .await
        .contains("regular")
    );
    // A read token reads.
    let (text, error) = tool(&f, &f.read, "read_word", json!({})).await;
    assert!(!error, "{text}");
}

#[tokio::test]
async fn every_changing_call_is_one_change_and_one_undo_step_of_the_token() {
    let f = setup().await;
    let before = texts(&f).await;
    let said = good(
        &f,
        "insert_paragraphs",
        json!({ "block": 1, "text": "one\ntwo\n\u{4E2D}\u{6587}\u{1F600}" }),
    )
    .await;
    assert_eq!(said["inserted"], 3);
    assert!(said["change_number"].as_u64().is_some());
    let now = texts(&f).await;
    assert_eq!(
        &now[..4],
        ["Report", "one", "two", "\u{4E2D}\u{6587}\u{1F600}"]
    );
    assert!(now[4].starts_with("Body text here"));
    // Before, with a style.
    good(
        &f,
        "insert_paragraphs",
        json!({ "block": 1, "position": "before", "text": "Title line", "style": "heading 2" }),
    )
    .await;
    assert_eq!(texts(&f).await[0], "Title line");
    let outline = good(&f, "get_outline", json!({})).await;
    assert_eq!(outline["headings"].as_array().unwrap().len(), 2);
    assert!(
        bad(
            &f,
            "insert_paragraphs",
            json!({ "block": 1, "text": "x", "style": "no such style" })
        )
        .await
        .contains("styles")
    );
    assert!(
        bad(&f, "insert_paragraphs", json!({ "block": 99, "text": "x" }))
            .await
            .contains("no block 99")
    );
    // Replace: two paragraphs with three lines, then with one.
    let report = texts(&f).await.iter().position(|t| t == "two").unwrap() + 1;
    good(
        &f,
        "replace_paragraphs",
        json!({ "block": report, "end_block": report + 1, "text": "A\nB\nC" }),
    )
    .await;
    let now = texts(&f).await;
    assert_eq!(&now[report - 1..report + 2], ["A", "B", "C"]);
    good(
        &f,
        "replace_paragraphs",
        json!({ "block": report, "end_block": report + 2, "text": "only" }),
    )
    .await;
    let now = texts(&f).await;
    assert_eq!(now[report - 1], "only");
    assert_ne!(now[report], "B");
    // Refused: tables, objects.
    let table = now.iter().position(|t| t == "<table>").unwrap() + 1;
    assert!(
        bad(
            &f,
            "replace_paragraphs",
            json!({ "block": table, "text": "x" })
        )
        .await
        .contains("table")
    );
    let picture = now.iter().position(|t| t.contains('\u{FFFC}')).unwrap() + 1;
    assert!(
        bad(&f, "delete_blocks", json!({ "block": picture }))
            .await
            .contains("cannot be deleted")
    );
    assert!(
        bad(
            &f,
            "replace_paragraphs",
            json!({ "block": picture, "text": "x" })
        )
        .await
        .contains("object")
    );
    // Delete.
    good(&f, "delete_blocks", json!({ "block": 1, "end_block": 1 })).await;
    assert_eq!(texts(&f).await[0], "Report");
    // Each of them is a step of the token's own list: the person's undo list
    // is empty, the token's takes them back one by one.
    let person = rpc_as(
        &f.server,
        &f.server.admin,
        "op.undo",
        json!({ "doc": f.doc, "op_id": "op-mcpword-person-01" }),
    )
    .await;
    assert_eq!(error_class(&person), "invalid_op/nothing_to_undo");
    let token_undo = rpc_token(
        &f.server,
        &f.edit,
        "op.undo",
        json!({ "doc": f.doc, "op_id": "op-mcpword-token-01" }),
    )
    .await;
    ok(&token_undo);
    assert_eq!(texts(&f).await[0], "Title line");
    let history = rpc_as(
        &f.server,
        &f.server.admin,
        "history.list",
        json!({ "doc": f.doc }),
    )
    .await;
    let entries = ok(&history)["entries"].as_array().unwrap().clone();
    assert!(
        entries.iter().all(|e| e["by"]["kind"] == "ai"),
        "{entries:?}"
    );
    // Five calls, five changes, one undo; entries of one author a minute
    // apart are grouped (the undo has its own).
    let seqs: u64 = entries
        .iter()
        .map(|e| {
            e["seq"].as_u64().unwrap()
                - e["from_seq"].as_u64().unwrap_or(e["seq"].as_u64().unwrap())
                + 1
        })
        .sum();
    assert_eq!(seqs, 6);
    let _ = before;
}

#[tokio::test]
async fn find_and_replace_format_and_tables() {
    let f = setup().await;
    let said = good(
        &f,
        "find_and_replace",
        json!({ "find": "item", "replace": "ITEM" }),
    )
    .await;
    assert_eq!(said["replaced"], 2);
    let now = texts(&f).await;
    assert_eq!(&now[2..4], ["ITEM one", "ITEM two"]);
    let said = good(
        &f,
        "find_and_replace",
        json!({ "find": "item", "replace": "x", "case_sensitive": false, "all": false }),
    )
    .await;
    assert_eq!(said["replaced"], 1);
    let said = good(
        &f,
        "find_and_replace",
        json!({ "find": "nothing here", "replace": "x" }),
    )
    .await;
    assert_eq!(said["replaced"], 0);
    assert!(said["change_number"].is_null());
    assert!(
        bad(
            &f,
            "find_and_replace",
            json!({ "find": "a", "replace": "b\nc" })
        )
        .await
        .contains("line breaks")
    );
    assert!(
        bad(
            &f,
            "find_and_replace",
            json!({ "find": "a", "replace": "b", "regex": true })
        )
        .await
        .contains("regex")
    );
    // The picture is not touched by a replacement of the words around it.
    good(
        &f,
        "find_and_replace",
        json!({ "find": "last", "replace": "final" }),
    )
    .await;
    let read = good(
        &f,
        "read_word",
        json!({ "start_block": 5, "max_blocks": 1 }),
    )
    .await;
    assert_eq!(read["blocks"][0]["objects"], 1);
    // Format.
    good(
        &f,
        "format_text",
        json!({ "block": 2, "phrase": "Body", "bold": true, "color": "red" }),
    )
    .await;
    let blocks = rpc_as(
        &f.server,
        &f.server.admin,
        "writer.blocks",
        json!({ "doc": f.doc }),
    )
    .await;
    let spans = ok(&blocks)["blocks"][1]["spans"].clone();
    assert_eq!(spans[0]["t"], "Body");
    assert_eq!(spans[0]["b"], true);
    assert_eq!(spans[0]["color"], "#c00000");
    good(&f, "format_text", json!({ "block": 3, "end_block": 4, "list": "numbered", "align": "right", "style": "Heading 2" })).await;
    let read = good(
        &f,
        "read_word",
        json!({ "start_block": 3, "max_blocks": 2 }),
    )
    .await;
    assert_eq!(read["blocks"][0]["list"]["kind"], "numbered");
    assert_eq!(read["blocks"][1]["align"], "right");
    assert!(
        bad(&f, "format_text", json!({ "block": 3 }))
            .await
            .contains("at least one")
    );
    assert!(
        bad(
            &f,
            "format_text",
            json!({ "block": 3, "phrase": "x", "align": "left" })
        )
        .await
        .contains("whole paragraphs")
    );
    assert!(
        bad(&f, "format_text", json!({ "block": 6, "bold": true }))
            .await
            .contains("table")
    );
    good(
        &f,
        "format_text",
        json!({ "block": 6, "row": 2, "cell": 1, "italic": true }),
    )
    .await;
    // Tables.
    good(
        &f,
        "edit_table",
        json!({ "action": "set_cell", "block": 6, "row": 2, "cell": 2, "text": "x\ny" }),
    )
    .await;
    let read = good(
        &f,
        "read_word",
        json!({ "start_block": 6, "max_blocks": 1 }),
    )
    .await;
    assert_eq!(read["blocks"][0]["cells"][1][1], "x\ny");
    good(
        &f,
        "edit_table",
        json!({ "action": "insert_row", "block": 6, "row": 1, "count": 2, "position": "before" }),
    )
    .await;
    let read = good(
        &f,
        "read_word",
        json!({ "start_block": 6, "max_blocks": 1 }),
    )
    .await;
    assert_eq!(read["blocks"][0]["rows"], 4);
    good(
        &f,
        "edit_table",
        json!({ "action": "delete_row", "block": 6, "row": 1 }),
    )
    .await;
    good(
        &f,
        "edit_table",
        json!({ "action": "insert_column", "block": 6, "row": 3, "cell": 3 }),
    )
    .await;
    good(
        &f,
        "edit_table",
        json!({ "action": "delete_column", "block": 6, "row": 3, "cell": 3 }),
    )
    .await;
    let read = good(
        &f,
        "read_word",
        json!({ "start_block": 6, "max_blocks": 1 }),
    )
    .await;
    assert_eq!(read["blocks"][0]["rows"], 3);
    // A column cannot go through a joined cell.
    assert!(bad(&f, "edit_table", json!({ "action": "insert_column", "block": 6, "row": 3, "cell": 2, "position": "before" })).await.contains("structure_blocked"));
    assert!(
        bad(
            &f,
            "edit_table",
            json!({ "action": "insert_row", "block": 1, "row": 1 })
        )
        .await
        .contains("not a table")
    );
    assert!(
        bad(
            &f,
            "edit_table",
            json!({ "action": "insert_row", "block": 6, "row": 30 })
        )
        .await
        .contains("rows")
    );
    // A new table, with text in it.
    good(&f, "edit_table", json!({ "action": "insert", "block": 1, "cells": [["a", "b"], ["\u{4E2D}", ""]], "position": "before" })).await;
    let read = good(
        &f,
        "read_word",
        json!({ "start_block": 1, "max_blocks": 1 }),
    )
    .await;
    assert_eq!(read["blocks"][0]["type"], "table");
    assert_eq!(
        read["blocks"][0]["cells"],
        json!([["a", "b"], ["\u{4E2D}", ""]])
    );
    assert!(
        bad(
            &f,
            "edit_table",
            json!({ "action": "insert", "block": 1, "cells": [] })
        )
        .await
        .contains("rows")
    );
    // The saved file shows all of it.
    let file = http(
        &f.server,
        "GET",
        &format!("/api/docs/{}/download", f.doc),
        &[("Cookie", &f.server.admin.cookie)],
        b"",
    )
    .await;
    let back = docx::read(file.body).unwrap();
    assert_eq!(back.comments.len(), 1);
}

#[tokio::test]
async fn a_read_token_cannot_change_and_versions_work() {
    let f = setup().await;
    for (name, args) in [
        ("insert_paragraphs", json!({ "block": 1, "text": "x" })),
        ("replace_paragraphs", json!({ "block": 1, "text": "x" })),
        ("delete_blocks", json!({ "block": 1 })),
        ("find_and_replace", json!({ "find": "a", "replace": "b" })),
        ("format_text", json!({ "block": 1, "bold": true })),
        (
            "edit_table",
            json!({ "action": "insert_row", "block": 6, "row": 1 }),
        ),
        ("save_version", json!({ "name": "x" })),
    ] {
        let (text, error) = tool(&f, &f.read, name, args).await;
        assert!(error && text.contains("read-only"), "{name}: {text}");
    }
    let before = texts(&f).await;
    let saved = good(&f, "save_version", json!({ "name": "before the edit" })).await;
    assert!(saved.as_str().unwrap().contains("before the edit"));
    good(
        &f,
        "replace_paragraphs",
        json!({ "block": 1, "text": "Changed" }),
    )
    .await;
    let versions = good(&f, "list_versions", json!({})).await;
    let list = versions["versions"].as_array().unwrap();
    assert!(list.iter().any(|v| v["name"] == "before the edit"));
    let id = list
        .iter()
        .find(|v| v["name"] == "before the edit")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    // A person restores it.
    ok(&rpc_as(
        &f.server,
        &f.server.admin,
        "version.restore",
        json!({ "doc": f.doc, "version": id }),
    )
    .await);
    assert_eq!(texts(&f).await, before);
    // The token cannot restore (an AI token's call is refused by the gate).
    let restore = rpc_token(
        &f.server,
        &f.edit,
        "version.restore",
        json!({ "doc": f.doc, "version": id }),
    )
    .await;
    assert!(restore.get("error").is_some());
}
