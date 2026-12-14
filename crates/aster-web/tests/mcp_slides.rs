//! The presentation tools of `/mcp`: what a token for a presentation can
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

async fn setup() -> Fixture {
    let server = server().await;
    let answer = http(
        &server,
        "POST",
        "/api/docs",
        &[
            ("Cookie", &server.admin.cookie),
            ("X-Aster-Kind", "slides"),
            ("X-Aster-Title", "Launch deck"),
        ],
        &model_pptx(),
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

/// The views of every slide, as people read them.
async fn slides(f: &Fixture) -> Vec<Value> {
    let read = rpc_as(
        &f.server,
        &f.server.admin,
        "slides.read",
        json!({ "doc": f.doc }),
    )
    .await;
    ok(&read)["slides"].as_array().unwrap().clone()
}

fn text_of(shape: &Value) -> String {
    shape["text"]["paras"]
        .as_array()
        .map(|paras| {
            paras
                .iter()
                .map(|p| {
                    p["spans"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|s| s["t"].as_str().unwrap())
                        .collect::<String>()
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn shape<'a>(slide: &'a Value, handle: &str) -> &'a Value {
    let id: u64 = handle[1..].parse().unwrap();
    slide["shapes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == id)
        .unwrap_or_else(|| panic!("no {handle}"))
}

#[tokio::test]
async fn the_tools_and_the_instructions_are_those_of_a_presentation() {
    let f = setup().await;
    let init = mcp(
        &f,
        &f.edit,
        "initialize",
        json!({ "protocolVersion": "2025-06-18" }),
    )
    .await;
    let instructions = init["result"]["instructions"].as_str().unwrap();
    assert!(instructions.contains("presentation"));
    assert!(instructions.contains("Launch deck"));
    assert!(!instructions.contains("workbook_info"));
    let list = mcp(&f, &f.edit, "tools/list", json!({})).await;
    let tools = list["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "read_slides",
            "get_outline",
            "search_document",
            "add_slide",
            "edit_slides",
            "set_slide_text",
            "format_slide_text",
            "add_shape",
            "move_shape",
            "delete_shape",
            "set_table_cells",
            "list_versions",
            "save_version"
        ]
    );
    for tool in tools {
        if let Some(spec) = aster_tools::find(tool["name"].as_str().unwrap()) {
            assert_eq!(tool["description"], spec.description);
            assert!(tool["inputSchema"]["properties"].get("document").is_none());
            assert!(
                !tool["inputSchema"]["required"]
                    .as_array()
                    .is_some_and(|r| r.iter().any(|n| n == "document"))
            );
        }
    }
    assert!(bad(&f, "read_word", json!({})).await.contains("no tool"));
    assert!(bad(&f, "write_cells", json!({})).await.contains("no tool"));
}

#[tokio::test]
async fn reading_gives_numbered_slides_handles_outline_and_search() {
    let f = setup().await;
    let read = good(&f, "read_slides", json!({ "frames": true })).await;
    assert_eq!(read["total_slides"], 3);
    assert_eq!(read["slide_size"]["width"], 960.0);
    assert_eq!(read["layouts"][0]["name"], "Title Slide");
    let first = &read["slides"][0];
    assert_eq!(first["number"], 1);
    assert_eq!(first["title"], "Aster \u{4ea7}\u{54c1}\u{4ecb}\u{7ecd}");
    assert_eq!(first["empty_placeholders"], 1);
    let second = &read["slides"][1];
    assert_eq!(second["notes"], "Speaker note one\nsecond paragraph");
    let shapes = second["shapes"].as_array().unwrap();
    let kinds: Vec<&str> = shapes.iter().map(|s| s["kind"].as_str().unwrap()).collect();
    assert_eq!(
        kinds,
        [
            "title", "body", "shape", "line", "picture", "table", "shape", "shape"
        ]
    );
    assert!(shapes[0]["handle"].as_str().unwrap().starts_with('s'));
    assert_eq!(shapes[1]["text"][2], "\u{2022} \u{1F600} third");
    assert_eq!(shapes[5]["cells"][1][1], "135");
    assert!(shapes[2]["frame"]["width"].as_f64().unwrap() > 0.0);
    assert_eq!(shapes[6]["group"], shapes[7]["group"]);
    assert_eq!(read["slides"][2]["hidden"], true);
    // Without notes; in parts.
    let part = good(
        &f,
        "read_slides",
        json!({ "start_slide": 2, "max_slides": 1, "notes": false }),
    )
    .await;
    assert_eq!(part["slides"].as_array().unwrap().len(), 1);
    assert_eq!(part["slides"][0]["number"], 2);
    assert!(part["slides"][0].get("notes").is_none());
    assert_eq!(part["next_start_slide"], 3);
    let (outline, error) = tool(&f, &f.edit, "get_outline", json!({})).await;
    assert!(!error);
    assert_eq!(
        outline,
        "1. Aster \u{4ea7}\u{54c1}\u{4ecb}\u{7ecd}\n2. Features\n3. (no title) (hidden)"
    );
    let found = good(&f, "search_document", json!({ "query": "POINT" })).await;
    assert_eq!(found["matches"], 2);
    assert_eq!(found["found"][0]["slide"], 2);
    let found = good(&f, "search_document", json!({ "query": "note one" })).await;
    assert_eq!(found["found"][0]["in"], "notes");
    let found = good(&f, "search_document", json!({ "query": "135" })).await;
    assert_eq!(found["found"][0]["in"]["row"], 2);
    assert!(
        bad(
            &f,
            "search_document",
            json!({ "query": "x", "regex": true })
        )
        .await
        .contains("literal")
    );
    assert!(
        bad(&f, "read_slides", json!({ "start_slide": 0 }))
            .await
            .contains("from 1")
    );
}

#[tokio::test]
async fn a_read_token_reads_and_is_refused_every_change() {
    let f = setup().await;
    let (text, error) = tool(&f, &f.read, "read_slides", json!({})).await;
    assert!(!error, "{text}");
    for (name, args) in [
        ("add_slide", json!({})),
        ("edit_slides", json!({ "op": "hide", "slide": 1 })),
        (
            "set_slide_text",
            json!({ "slide": 1, "target": "title", "paragraphs": ["x"] }),
        ),
        ("add_shape", json!({ "slide": 1, "kind": "rect" })),
    ] {
        let (text, error) = tool(&f, &f.read, name, args).await;
        assert!(error && text.contains("read-only"), "{name}: {text}");
    }
    assert_eq!(slides(&f).await.len(), 3);
}

#[tokio::test]
async fn slides_are_added_and_edited() {
    let f = setup().await;
    let said = good(
        &f,
        "add_slide",
        json!({ "after": 1, "title": "New \u{4e2d}\u{6587}", "body": ["one", { "text": "two", "level": 2 }], "notes": "n1\nn2" }),
    )
    .await;
    assert_eq!(said["slide"], 2);
    assert!(said["change_number"].as_u64().is_some());
    let now = slides(&f).await;
    assert_eq!(now.len(), 4);
    let added = &now[1];
    assert_eq!(added["notes"], "n1\nn2");
    assert_eq!(text_of(&added["shapes"][0]), "New \u{4e2d}\u{6587}");
    assert_eq!(text_of(&added["shapes"][1]), "one\ntwo");
    assert_eq!(added["shapes"][1]["text"]["paras"][1]["level"], 1);
    // First, last, a named layout.
    good(
        &f,
        "add_slide",
        json!({ "after": 0, "layout": "Section Header" }),
    )
    .await;
    assert_eq!(slides(&f).await[0]["layout"], 3);
    good(&f, "add_slide", json!({ "layout": 4, "title": "Last" })).await;
    let now = slides(&f).await;
    assert_eq!(now.len(), 6);
    assert_eq!(text_of(&now[5]["shapes"][0]), "Last");
    assert!(
        bad(&f, "add_slide", json!({ "layout": 99 }))
            .await
            .contains("layout 99")
    );
    assert!(
        bad(&f, "add_slide", json!({ "layout": "Blank", "title": "x" }))
            .await
            .contains("no title")
    );
    assert!(
        bad(&f, "add_slide", json!({ "after": 77 }))
            .await
            .contains("no slide 77")
    );
    // Hide, show, duplicate, move, layout, delete.
    good(&f, "edit_slides", json!({ "op": "hide", "slides": [1, 2] })).await;
    let now = slides(&f).await;
    assert_eq!(now[0]["hidden"], true);
    assert_eq!(now[1]["hidden"], true);
    good(&f, "edit_slides", json!({ "op": "show", "slide": 1 })).await;
    assert!(slides(&f).await[0].get("hidden").is_none());
    good(&f, "edit_slides", json!({ "op": "duplicate", "slide": 3 })).await;
    let ids: Vec<u64> = slides(&f)
        .await
        .iter()
        .map(|s| s["id"].as_u64().unwrap())
        .collect();
    assert_eq!(ids.len(), 7);
    good(
        &f,
        "edit_slides",
        json!({ "op": "move", "slide": 6, "to": 1 }),
    )
    .await;
    let moved: Vec<u64> = slides(&f)
        .await
        .iter()
        .map(|s| s["id"].as_u64().unwrap())
        .collect();
    assert_eq!(moved[0], ids[5]);
    assert_eq!(moved[1..], [&ids[..5], &ids[6..]].concat()[..]);
    good(
        &f,
        "edit_slides",
        json!({ "op": "set_layout", "slide": 4, "layout": 2 }),
    )
    .await;
    good(
        &f,
        "edit_slides",
        json!({ "op": "delete", "slides": [1, 2] }),
    )
    .await;
    assert_eq!(slides(&f).await.len(), 5);
    assert!(
        bad(
            &f,
            "edit_slides",
            json!({ "op": "delete", "slides": [1, 2, 3, 4, 5] })
        )
        .await
        .contains("always stays")
    );
    assert!(
        bad(
            &f,
            "edit_slides",
            json!({ "op": "move", "slide": 1, "to": 9 })
        )
        .await
        .contains("1 to 5")
    );
    assert!(
        bad(&f, "edit_slides", json!({ "op": "fly", "slide": 1 }))
            .await
            .contains("`op`")
    );
    assert!(
        bad(&f, "edit_slides", json!({ "op": "hide" }))
            .await
            .contains("name the slide")
    );
}

#[tokio::test]
async fn text_shapes_and_tables_are_changed_by_handle() {
    let f = setup().await;
    let read = good(&f, "read_slides", json!({})).await;
    let handles: Vec<String> = read["slides"][1]["shapes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["handle"].as_str().unwrap().to_owned())
        .collect();
    let (title, body, round, line, picture, table) = (
        &handles[0],
        &handles[1],
        &handles[2],
        &handles[3],
        &handles[4],
        &handles[5],
    );
    // Text by word, by handle, notes.
    good(
        &f,
        "set_slide_text",
        json!({ "slide": 2, "target": "title", "paragraphs": ["Capabilities \u{1F600}"] }),
    )
    .await;
    good(&f, "set_slide_text", json!({ "slide": 2, "target": body, "paragraphs": ["a", { "text": "b", "level": 2 }, "c"] })).await;
    good(
        &f,
        "set_slide_text",
        json!({ "slide": 2, "target": "notes", "paragraphs": ["x", "y"] }),
    )
    .await;
    let now = slides(&f).await;
    assert_eq!(text_of(shape(&now[1], title)), "Capabilities \u{1F600}");
    assert_eq!(text_of(shape(&now[1], body)), "a\nb\nc");
    assert_eq!(now[1]["notes"], "x\ny");
    assert_eq!(shape(&now[1], body)["text"]["paras"][1]["level"], 1);
    good(
        &f,
        "set_slide_text",
        json!({ "slide": 2, "target": "body", "paragraphs": [] }),
    )
    .await;
    assert_eq!(text_of(shape(&slides(&f).await[1], body)), "");
    assert!(
        bad(
            &f,
            "set_slide_text",
            json!({ "slide": 2, "target": table, "paragraphs": ["x"] })
        )
        .await
        .contains("set_table_cells")
    );
    assert!(
        bad(
            &f,
            "set_slide_text",
            json!({ "slide": 2, "target": "s999", "paragraphs": ["x"] })
        )
        .await
        .contains("no shape")
    );
    assert!(
        bad(
            &f,
            "set_slide_text",
            json!({ "slide": 2, "target": line, "paragraphs": ["x"] })
        )
        .await
        .contains("no text")
    );
    assert!(
        bad(
            &f,
            "set_slide_text",
            json!({ "slide": 9, "target": "title", "paragraphs": ["x"] })
        )
        .await
        .contains("no slide 9")
    );
    assert!(
        bad(
            &f,
            "set_slide_text",
            json!({ "slide": 2, "target": "title", "paragraphs": [{ "text": "x", "level": 12 }] })
        )
        .await
        .contains("level")
    );
    // Format.
    good(
        &f,
        "set_slide_text",
        json!({ "slide": 2, "target": body, "paragraphs": ["first", "second"] }),
    )
    .await;
    good(&f, "format_slide_text", json!({ "slide": 2, "handle": body, "bold": true, "size": 20, "color": "red", "align": "center" })).await;
    let now = slides(&f).await;
    let paras = shape(&now[1], body)["text"]["paras"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(paras.len(), 2);
    for para in &paras {
        assert_eq!(para["align"], "center");
        assert_eq!(para["spans"][0]["b"], true);
        assert_eq!(para["spans"][0]["size"], 20.0);
        assert_eq!(para["spans"][0]["color"], "#ff0000");
    }
    assert_eq!(text_of(shape(&now[1], body)), "first\nsecond");
    assert!(
        bad(
            &f,
            "format_slide_text",
            json!({ "slide": 2, "handle": body })
        )
        .await
        .contains("name something")
    );
    assert!(
        bad(&f, "format_slide_text", json!({ "slide": 2, "bold": true }))
            .await
            .contains("handle")
    );
    assert!(
        bad(
            &f,
            "format_slide_text",
            json!({ "slide": 2, "handle": body, "color": "none" })
        )
        .await
        .contains("colour")
    );
    assert!(
        bad(
            &f,
            "format_slide_text",
            json!({ "slide": 2, "handle": table, "bold": true })
        )
        .await
        .contains("table")
    );
    // Move and resize: points.
    good(
        &f,
        "move_shape",
        json!({ "slide": 2, "handle": round, "frame": { "x": 300, "y": 150, "width": 120 } }),
    )
    .await;
    let now = slides(&f).await;
    let moved = shape(&now[1], round);
    assert_eq!((moved["x"].as_f64().unwrap() * 0.75).round(), 300.0);
    assert_eq!((moved["w"].as_f64().unwrap() * 0.75).round(), 120.0);
    good(
        &f,
        "move_shape",
        json!({ "slide": 2, "handle": table, "frame": { "x": 10 } }),
    )
    .await;
    assert!(
        bad(
            &f,
            "move_shape",
            json!({ "slide": 2, "handle": table, "frame": { "width": 10 } })
        )
        .await
        .contains("only be moved")
    );
    assert!(
        bad(
            &f,
            "move_shape",
            json!({ "slide": 2, "handle": round, "frame": {} })
        )
        .await
        .contains("at least one")
    );
    // Add: every kind, with text and a frame, then the refused ones.
    for kind in [
        "text",
        "rect",
        "roundRect",
        "ellipse",
        "triangle",
        "rightArrow",
        "line",
    ] {
        let said = good(&f, "add_shape", json!({ "slide": 3, "kind": kind, "frame": { "x": 50, "y": 60, "width": 100, "height": if kind == "line" { 0 } else { 40 } } })).await;
        assert!(said["handle"].as_str().unwrap().starts_with('s'));
    }
    let said = good(
        &f,
        "add_shape",
        json!({ "slide": 3, "kind": "rect", "text": "line one\nline two" }),
    )
    .await;
    let handle = said["handle"].as_str().unwrap();
    let now = slides(&f).await;
    let made = shape(&now[2], handle);
    assert_eq!(text_of(made), "line one\nline two");
    // In the middle by default: 960 by 540 points.
    assert_eq!((made["x"].as_f64().unwrap() * 0.75).round(), 408.0);
    assert!(
        bad(&f, "add_shape", json!({ "slide": 3, "kind": "table" }))
            .await
            .contains("tables")
    );
    assert!(
        bad(&f, "add_shape", json!({ "slide": 3, "kind": "star5" }))
            .await
            .contains("star5")
    );
    assert!(
        bad(&f, "add_shape", json!({ "slide": 3, "kind": "arrow" }))
            .await
            .contains("rightArrow")
    );
    assert!(
        bad(
            &f,
            "add_shape",
            json!({ "slide": 3, "kind": "line", "text": "x" })
        )
        .await
        .contains("no text")
    );
    assert!(
        bad(&f, "add_shape", json!({ "slide": 8, "kind": "rect" }))
            .await
            .contains("no slide 8")
    );
    // Delete.
    good(&f, "delete_shape", json!({ "slide": 2, "handle": picture })).await;
    let now = slides(&f).await;
    assert!(
        now[1]["shapes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["kind"] != "picture")
    );
    assert!(
        bad(&f, "delete_shape", json!({ "slide": 2, "handle": picture }))
            .await
            .contains("no shape")
    );
    // Table cells.
    good(
        &f,
        "set_table_cells",
        json!({ "slide": 2, "handle": table, "cells": [["a", "b"], [1, true]] }),
    )
    .await;
    let now = slides(&f).await;
    let grid = &shape(&now[1], table)["table"]["rows"];
    assert_eq!(
        text_of(&json!({ "text": grid[0]["cells"][0]["text"] })),
        "a"
    );
    assert_eq!(
        text_of(&json!({ "text": grid[1]["cells"][0]["text"] })),
        "1"
    );
    assert_eq!(
        text_of(&json!({ "text": grid[1]["cells"][1]["text"] })),
        "true"
    );
    good(
        &f,
        "set_table_cells",
        json!({ "slide": 2, "handle": table, "row": 2, "column": 2, "cells": [[""]] }),
    )
    .await;
    assert_eq!(
        text_of(
            &json!({ "text": shape(&slides(&f).await[1], table)["table"]["rows"][1]["cells"][1]["text"] })
        ),
        ""
    );
    assert!(
        bad(
            &f,
            "set_table_cells",
            json!({ "slide": 2, "handle": table, "cells": [["a", "b", "c"]] })
        )
        .await
        .contains("does not grow")
    );
    assert!(
        bad(
            &f,
            "set_table_cells",
            json!({ "slide": 2, "handle": body, "cells": [["a"]] })
        )
        .await
        .contains("not a table")
    );
}

#[tokio::test]
async fn every_changing_call_is_one_change_and_one_undo_step_of_the_token() {
    let f = setup().await;
    let before = slides(&f).await;
    good(
        &f,
        "add_slide",
        json!({ "title": "One", "body": ["a", "b"], "notes": "n" }),
    )
    .await;
    good(&f, "edit_slides", json!({ "op": "hide", "slide": 1 })).await;
    good(
        &f,
        "set_slide_text",
        json!({ "slide": 1, "target": "title", "paragraphs": ["T"] }),
    )
    .await;
    // The person's own undo list is empty; the token's takes the calls back
    // one by one.
    let person = rpc_as(
        &f.server,
        &f.server.admin,
        "op.undo",
        json!({ "doc": f.doc, "op_id": "op-mcpslides-person1" }),
    )
    .await;
    assert_eq!(error_class(&person), "invalid_op/nothing_to_undo");
    for n in 0..3 {
        let undone = rpc_token(
            &f.server,
            &f.edit,
            "op.undo",
            json!({ "doc": f.doc, "op_id": format!("op-mcpslides-token-{n:02}") }),
        )
        .await;
        ok(&undone);
    }
    assert_eq!(slides(&f).await, before);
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
    // Two calls on one shape in a row do not join: two steps.
    good(
        &f,
        "set_slide_text",
        json!({ "slide": 1, "target": "title", "paragraphs": ["A"] }),
    )
    .await;
    good(
        &f,
        "set_slide_text",
        json!({ "slide": 1, "target": "title", "paragraphs": ["AB"] }),
    )
    .await;
    let undone = rpc_token(
        &f.server,
        &f.edit,
        "op.undo",
        json!({ "doc": f.doc, "op_id": "op-mcpslides-token-10" }),
    )
    .await;
    ok(&undone);
    assert_eq!(text_of(&slides(&f).await[0]["shapes"][0]), "A");
}

#[tokio::test]
async fn versions_are_listed_and_saved_by_the_tools_of_every_kind() {
    let f = setup().await;
    good(&f, "save_version", json!({ "name": "before the rewrite" })).await;
    let list = good(&f, "list_versions", json!({})).await;
    assert!(list.to_string().contains("before the rewrite"), "{list}");
    // A person's change and the token's do not hide each other.
    let slides_before = slides(&f).await.len();
    good(&f, "edit_slides", json!({ "op": "duplicate", "slide": 1 })).await;
    assert_eq!(slides(&f).await.len(), slides_before + 1);
}
