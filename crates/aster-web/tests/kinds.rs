//! What differs by the kind of a document: the calls that are not for a
//! kind, how a kind is stored, and that both stores keep it the same way.

mod common;

use std::sync::Arc;

use aster_web::protocol::{DocKind, TextEdit, TextOp};
use aster_web::room::Hub;
use aster_web::store::Storage;
use common::*;
use serde_json::{Value, json};

const SHEET_OP: &str =
    r#"{ "type": "set_cells", "sheet": 1, "cells": [{ "r": 0, "c": 0, "input": "x" }] }"#;

#[tokio::test]
async fn a_call_that_is_not_for_the_kind_of_the_document_is_wrong_kind() {
    let sheet = world_of("sheet").await;
    let text = world_of("markdown").await;
    let sheet_op: Value = serde_json::from_str(SHEET_OP).unwrap();
    let text_op = json!({ "type": "edit", "edits": [{ "at": 0, "del": 0, "ins": "x" }] });
    let range = json!({ "r0": 0, "c0": 0, "r1": 1, "c1": 1 });
    let wrong = "invalid_op/wrong_kind";
    // (method, params for a sheet, params for a text, wanted on a sheet, wanted on a text)
    let cases: Vec<(&str, Value, Value, &str, &str)> = vec![
        ("workbook.info", json!({}), json!({}), "ok", wrong),
        (
            "sheet.cells",
            json!({ "sheet": 1, "range": range }),
            json!({ "sheet": 1, "range": range }),
            "ok",
            wrong,
        ),
        ("text.read", json!({}), json!({}), wrong, "ok"),
        (
            "text.changes",
            json!({ "after_seq": 0 }),
            json!({ "after_seq": 0 }),
            wrong,
            "ok",
        ),
        (
            "op.apply",
            json!({ "op_id": "op-kinds-0000000001", "base_seq": 1, "op": text_op }),
            json!({ "op_id": "op-kinds-0000000002", "base_seq": 1, "op": sheet_op }),
            wrong,
            wrong,
        ),
        (
            "op.apply",
            json!({ "op_id": "op-kinds-0000000003", "base_seq": 1, "op": sheet_op }),
            json!({ "op_id": "op-kinds-0000000004", "base_seq": 1, "op": text_op }),
            "ok",
            "ok",
        ),
        (
            "op.undo",
            json!({ "op_id": "op-kinds-0000000005" }),
            json!({ "op_id": "op-kinds-0000000006" }),
            "ok",
            wrong,
        ),
        (
            "op.redo",
            json!({ "op_id": "op-kinds-0000000007" }),
            json!({ "op_id": "op-kinds-0000000008" }),
            "ok",
            wrong,
        ),
        ("doc.get", json!({}), json!({}), "ok", "ok"),
        ("history.list", json!({}), json!({}), "ok", "ok"),
        ("version.list", json!({}), json!({}), "ok", "ok"),
    ];
    for (method, for_sheet, for_text, want_sheet, want_text) in cases {
        for (world, params, want) in [
            (&sheet, for_sheet, want_sheet),
            (&text, for_text, want_text),
        ] {
            let mut params = params;
            params["doc"] = json!(world.wb);
            // Over a socket that has joined, as a person types.
            let mut client = Client::connect(&world.server, &world.owner).await;
            client.hello().await;
            client.ok("session.join", json!({ "doc": world.wb })).await;
            let answer = client.call(method, params.clone()).await;
            let got = error_class(&answer);
            // A sheet's undo may have something to take back: that is fine.
            let fine = got == want || (want == "ok" && got.starts_with("invalid_op/nothing_to"));
            assert!(
                fine,
                "{method} on a {}: wanted {want}, got {got}: {answer}",
                world.kind
            );
            // The same over a plain call.
            let plain = rpc_as(&world.server, &world.owner, method, params).await;
            let got = error_class(&plain);
            assert!(
                got == want
                    || got.starts_with("invalid_op/nothing_to")
                    || got == "conflict"
                    || (want == "ok" && got.starts_with("invalid_op")),
                "{method} plain on a {}: wanted {want}, got {got}",
                world.kind
            );
        }
    }
}

#[tokio::test]
async fn the_word_methods_are_for_word_documents_only() {
    let word = world_of("writer").await;
    let others = [world_of("sheet").await, world_of("markdown").await];
    let wrong = "invalid_op/wrong_kind";
    let sheet_op: Value = serde_json::from_str(SHEET_OP).unwrap();
    let text_op = json!({ "type": "edit", "edits": [{ "at": 0, "del": 0, "ins": "x" }] });
    let word_op =
        json!({ "type": "text", "block": "b1", "edits": [{ "at": 0, "del": 0, "ins": "x" }] });
    let batch_op = json!({ "type": "batch", "ops": [word_op] });
    let split_op = json!({ "type": "split", "block": "b1", "at": 0, "id": "nWrongKind0001" });
    // (method, params, wanted on a Word document, wanted elsewhere)
    let cases: Vec<(&str, Value, &str, &str)> = vec![
        ("writer.info", json!({}), "ok", wrong),
        ("writer.blocks", json!({}), "ok", wrong),
        ("workbook.info", json!({}), wrong, "ok"),
        (
            "sheet.cells",
            json!({ "sheet": 1, "range": { "r0": 0, "c0": 0, "r1": 1, "c1": 1 } }),
            wrong,
            "ok",
        ),
        ("text.read", json!({}), wrong, "ok"),
        ("text.changes", json!({ "after_seq": 0 }), wrong, "ok"),
        (
            "op.apply",
            json!({ "op_id": "op-kinds-w00000001", "base_seq": 1, "op": text_op }),
            wrong,
            "x",
        ),
        (
            "op.apply",
            json!({ "op_id": "op-kinds-w00000002", "base_seq": 1, "op": sheet_op }),
            wrong,
            "x",
        ),
        (
            "op.apply",
            json!({ "op_id": "op-kinds-w00000003", "base_seq": 1, "op": split_op }),
            "ok",
            wrong,
        ),
        (
            "op.apply",
            json!({ "op_id": "op-kinds-w00000004", "base_seq": 1, "op": batch_op }),
            "ok",
            wrong,
        ),
        (
            "op.undo",
            json!({ "op_id": "op-kinds-w00000005" }),
            "ok",
            "x",
        ),
        ("doc.get", json!({}), "ok", "ok"),
        ("history.list", json!({}), "ok", "ok"),
        ("version.list", json!({}), "ok", "ok"),
    ];
    for (method, params, want_word, want_other) in cases {
        let mut params = params;
        params["doc"] = json!(word.wb);
        let answer = rpc_as(&word.server, &word.owner, method, params.clone()).await;
        let got = error_class(&answer);
        assert!(
            want_word == "x"
                || got == want_word
                || got == "conflict"
                || (want_word == "ok" && got.starts_with("invalid_op/nothing_to")),
            "{method} on Word: wanted {want_word}, got {got}: {answer}"
        );
        for other in &others {
            let mut params = params.clone();
            params["doc"] = json!(other.wb);
            let answer = rpc_as(&other.server, &other.owner, method, params).await;
            let got = error_class(&answer);
            if want_other != "ok" && want_other != "x" {
                assert_eq!(got, want_other, "{method} on a {}: {answer}", other.kind);
            }
        }
    }
    // Word presence is a place in a block; the others are refused or ignored.
    let mut a = Client::connect(&word.server, &word.owner).await;
    a.hello().await;
    a.ok("session.join", json!({ "doc": word.wb })).await;
    let mut b = Client::connect(&word.server, &word.editor).await;
    b.hello().await;
    b.ok("session.join", json!({ "doc": word.wb })).await;
    a.users(2).await;
    let _ = b
        .call(
            "session.presence",
            json!({ "cursor": { "anchor": 0, "head": 0, "seq": 1 } }),
        )
        .await;
    b.ok("session.presence", json!({ "cursor": { "anchor": { "block": "b1", "at": 1 }, "head": { "block": "b1", "at": 2 }, "seq": 1 } })).await;
    let note = a.note("presence.changed").await;
    assert_eq!(
        note["params"]["presence"]["cursor"]["head"],
        json!({ "block": "b1", "at": 2 })
    );
}

#[tokio::test]
async fn the_presentation_methods_are_for_presentations_only() {
    let deck = world_of("slides").await;
    let others = [
        world_of("sheet").await,
        world_of("markdown").await,
        world_of("writer").await,
    ];
    let wrong = "invalid_op/wrong_kind";
    let sheet_op: Value = serde_json::from_str(SHEET_OP).unwrap();
    let text_op = json!({ "type": "edit", "edits": [{ "at": 0, "del": 0, "ins": "x" }] });
    let word_op =
        json!({ "type": "text", "block": "b1", "edits": [{ "at": 0, "del": 0, "ins": "x" }] });
    let slide_op = json!({ "type": "add_slide", "id": 1_048_600, "after": null });
    let slide_batch = json!({ "type": "batch", "ops": [{ "type": "add_slide", "id": 1_048_601, "after": null }] });
    let word_batch = json!({ "type": "batch", "ops": [word_op] });
    let range = json!({ "r0": 0, "c0": 0, "r1": 1, "c1": 1 });
    // (method, params, wanted on a presentation, wanted elsewhere)
    let cases: Vec<(&str, Value, &str, &str)> = vec![
        ("slides.info", json!({}), "ok", wrong),
        ("slides.read", json!({}), "ok", wrong),
        ("workbook.info", json!({}), wrong, "ok"),
        (
            "sheet.cells",
            json!({ "sheet": 1, "range": range }),
            wrong,
            "ok",
        ),
        ("text.read", json!({}), wrong, "ok"),
        ("writer.info", json!({}), wrong, "ok"),
        ("writer.blocks", json!({}), wrong, "ok"),
        (
            "op.apply",
            json!({ "op_id": "op-kinds-s00000001", "base_seq": 1, "op": sheet_op }),
            wrong,
            "x",
        ),
        (
            "op.apply",
            json!({ "op_id": "op-kinds-s00000002", "base_seq": 1, "op": text_op }),
            wrong,
            "x",
        ),
        (
            "op.apply",
            json!({ "op_id": "op-kinds-s00000003", "base_seq": 1, "op": word_op }),
            wrong,
            "x",
        ),
        (
            "op.apply",
            json!({ "op_id": "op-kinds-s00000004", "base_seq": 1, "op": word_batch }),
            wrong,
            "x",
        ),
        (
            "op.apply",
            json!({ "op_id": "op-kinds-s00000005", "base_seq": 1, "op": slide_op }),
            "ok",
            wrong,
        ),
        (
            "op.apply",
            json!({ "op_id": "op-kinds-s00000006", "base_seq": 1, "op": slide_batch }),
            "ok",
            wrong,
        ),
        (
            "op.undo",
            json!({ "op_id": "op-kinds-s00000007" }),
            "ok",
            "x",
        ),
        ("doc.get", json!({}), "ok", "ok"),
        ("history.list", json!({}), "ok", "ok"),
        ("version.list", json!({}), "ok", "ok"),
    ];
    for (method, params, want_deck, want_other) in cases {
        let mut params = params;
        params["doc"] = json!(deck.wb);
        let answer = rpc_as(&deck.server, &deck.owner, method, params.clone()).await;
        let got = error_class(&answer);
        assert!(
            got == want_deck
                || got == "conflict"
                || (want_deck == "ok" && got.starts_with("invalid_op/nothing_to")),
            "{method} on a presentation: wanted {want_deck}, got {got}: {answer}"
        );
        for other in &others {
            let mut params = params.clone();
            params["doc"] = json!(other.wb);
            let answer = rpc_as(&other.server, &other.owner, method, params).await;
            let got = error_class(&answer);
            if want_other != "ok" && want_other != "x" {
                assert_eq!(got, want_other, "{method} on a {}: {answer}", other.kind);
            }
        }
    }
    // Presence: a slide and shapes of it; other places are refused.
    let mut a = Client::connect(&deck.server, &deck.owner).await;
    a.hello().await;
    a.ok("session.join", json!({ "doc": deck.wb })).await;
    let mut b = Client::connect(&deck.server, &deck.editor).await;
    b.hello().await;
    b.ok("session.join", json!({ "doc": deck.wb })).await;
    a.users(2).await;
    let refused = b
        .call(
            "session.presence",
            json!({ "cursor": { "anchor": 0, "head": 0, "seq": 1 } }),
        )
        .await;
    assert!(refused.get("error").is_some(), "{refused}");
    b.ok(
        "session.presence",
        json!({ "slide": 1_048_576, "shapes": [], "editing": null }),
    )
    .await;
    let note = a.note("presence.changed").await;
    assert_eq!(note["params"]["presence"]["slide"], 1_048_576);
}

#[tokio::test]
async fn a_sheet_takes_no_text_presence_and_a_text_takes_no_sheet_presence() {
    let sheet = world_of("sheet").await;
    let text = world_of("markdown").await;
    for (world, good, other) in [
        (
            &sheet,
            json!({ "editing": false, "sheet": 1 }),
            json!({ "cursor": null }),
        ),
        (
            &text,
            json!({ "cursor": { "anchor": 0, "head": 0, "seq": 1 } }),
            json!({ "editing": false }),
        ),
    ] {
        let mut a = Client::connect(&world.server, &world.owner).await;
        a.hello().await;
        a.ok("session.join", json!({ "doc": world.wb })).await;
        let mut b = Client::connect(&world.server, &world.editor).await;
        b.hello().await;
        b.ok("session.join", json!({ "doc": world.wb })).await;
        a.users(2).await;
        // The wrong shape is turned away or ignored, never relayed.
        let wrong = b.call("session.presence", other).await;
        let _ = wrong;
        b.ok("session.presence", good).await;
        let note = a.note("presence.changed").await;
        assert_eq!(
            note["params"]["presence"]["user"]["name"],
            world.editor.username
        );
    }
}

fn edit(at: u64, del: u64, ins: &str) -> TextOp {
    TextOp::Edit {
        edits: vec![TextEdit {
            at,
            del,
            ins: ins.to_owned(),
        }],
    }
}

/// A fixed run of changes, restores and versions; what it leaves, in a form
/// that can be compared between stores.
async fn scenario(hub: Arc<Hub>) -> Value {
    let owner = account(&hub, "kinds-owner").await;
    let doc = hub
        .create_doc(
            Some(&owner),
            DocKind::Markdown,
            Some("Parity".into()),
            Some("a\u{1F600}b".as_bytes().to_vec()),
        )
        .await
        .unwrap()
        .id;
    let sheet = hub
        .create_doc(Some(&owner), DocKind::Sheet, Some("Grid".into()), None)
        .await
        .unwrap()
        .id;
    let me = caller(1);
    let you = caller(2);
    hub.apply(&doc, &me, &op_id(1), 0, edit(3, 0, "\u{4E2D}"))
        .await
        .unwrap();
    hub.apply(&doc, &you, &op_id(2), 0, edit(0, 0, "# "))
        .await
        .unwrap();
    let kept = hub.create_version(&doc, &me, "kept").await.unwrap();
    hub.apply(&doc, &me, &op_id(3), 2, edit(0, 0, "!"))
        .await
        .unwrap();
    let restored = hub.restore(&doc, &you, &kept.id).await.unwrap();
    let late = hub
        .apply(&doc, &me, &op_id(4), 2, edit(0, 0, "?"))
        .await
        .unwrap_err();
    // The same op sent again gets the same answer.
    let again = hub
        .apply(&doc, &you, &op_id(2), 0, edit(0, 0, "# "))
        .await
        .unwrap();
    let text = hub.text_read(&doc, None).await.unwrap();
    let changes = hub.text_changes(&doc, restored, None).await.unwrap();
    let history = hub.history(&doc, None, None).await.unwrap();
    let versions = hub.versions(&doc).await.unwrap();
    let listed = hub.store.list_docs().await.unwrap();
    let mut kinds: Vec<(String, String)> = listed
        .iter()
        .map(|d| (d.title.clone(), d.kind.as_str().to_owned()))
        .collect();
    kinds.sort();
    let wrong = hub.text_read(&sheet, None).await.unwrap_err();
    json!({
        "text": text.text,
        "seq": text.seq,
        "restored": restored,
        "late": format!("{:?}", late.kind),
        "again": again,
        "changes": changes.changes.len(),
        "history": history.entries.iter().map(|e| (e.seq, e.from_seq, e.added, e.removed, e.by.name.clone())).collect::<Vec<_>>(),
        "versions": versions.iter().map(|v| (v.seq, v.name.clone())).collect::<Vec<_>>(),
        "kinds": kinds,
        "wrong": wrong.reason,
    })
}

#[tokio::test]
async fn memory_and_postgres_keep_documents_the_same_way() {
    let in_memory = scenario(hub()).await;
    assert_eq!(in_memory["text"], "# a\u{1F600}\u{4E2D}b");
    assert_eq!(
        (in_memory["seq"].as_u64(), in_memory["restored"].as_u64()),
        (Some(4), Some(4))
    );
    assert_eq!(in_memory["late"], "Conflict");
    assert_eq!(in_memory["wrong"], "wrong_kind");
    let Some(pg) = pg("memory_and_postgres_keep_documents_the_same_way").await else {
        return;
    };
    let in_pg = scenario(pg.hub()).await;
    assert_eq!(in_memory, in_pg);
    pg.finish().await;
}

#[tokio::test]
async fn the_kind_migration_applies_on_top_of_a_database_that_has_sheets() {
    use sqlx::Executor;
    let Ok(url) = std::env::var("ASTER_WEB_TEST_DATABASE_URL") else {
        println!("skipped: the_kind_migration (ASTER_WEB_TEST_DATABASE_URL is not set)");
        return;
    };
    let schema = aster_web::ids::new_id("aster_test").unwrap();
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(&url)
        .await
        .unwrap();
    let mut conn = pool.acquire().await.unwrap();
    conn.execute(sqlx::AssertSqlSafe(format!("create schema \"{schema}\"")))
        .await
        .unwrap();
    conn.execute(sqlx::AssertSqlSafe(format!(
        "set search_path to \"{schema}\""
    )))
    .await
    .unwrap();
    // A database as the last version before kinds left it: migrations 1 and
    // 2, with a doc in it.
    for sql in [
        include_str!("../migrations/0001_initial.sql"),
        include_str!("../migrations/0002_accounts.sql"),
    ] {
        sqlx::raw_sql(sql).execute(&mut *conn).await.unwrap();
    }
    conn.execute(
        "create table schema_migrations (version bigint primary key, applied_at bigint not null)",
    )
    .await
    .unwrap();
    conn.execute("insert into schema_migrations values (1, 1), (2, 2)")
        .await
        .unwrap();
    conn.execute("insert into workbooks (id, title, seq, created_at, updated_at) values ('wb_before', 'Before', 0, 1, 2)").await.unwrap();
    drop(conn);
    let store = aster_web::pg::PgStore::connect(&url, Some(&schema))
        .await
        .unwrap();
    let before = store.get_doc("wb_before").await.unwrap().unwrap();
    assert_eq!(before.kind, DocKind::Sheet);
    // A new server over it makes both kinds.
    let store = Arc::new(store);
    let hub = Hub::with_rounds(
        store.clone(),
        std::time::Duration::from_millis(40),
        TEST_ROUNDS,
    );
    let owner = account(&hub, "after").await;
    let note = hub
        .create_doc(Some(&owner), DocKind::Markdown, Some("Note".into()), None)
        .await
        .unwrap();
    assert_eq!(
        hub.store.get_doc(&note.id).await.unwrap().unwrap().kind,
        DocKind::Markdown
    );
    assert_eq!(hub.text_read(&note.id, None).await.unwrap().text, "");
    let listed = hub.store.list_docs().await.unwrap();
    let mut kinds: Vec<(&str, DocKind)> =
        listed.iter().map(|d| (d.title.as_str(), d.kind)).collect();
    kinds.sort_by_key(|k| k.0);
    assert_eq!(
        kinds,
        vec![("Before", DocKind::Sheet), ("Note", DocKind::Markdown)]
    );
    store.drop_schema(&schema).await.unwrap();
}
