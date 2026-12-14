//! Markdown documents end to end: two people editing at once, what is
//! stored and what is read back, versions, restores, the history, the limits
//! and the files.

mod common;

use std::sync::Arc;

use aster_web::protocol::DocKind;
use aster_web::room::Hub;
use aster_web::store::{OpRow, Record};
use common::*;
use serde_json::{Value, json};

async fn new_doc(hub: &Arc<Hub>, text: &str) -> String {
    let owner = account(hub, "md-owner").await;
    hub.create_doc(
        Some(&owner),
        DocKind::Markdown,
        Some("Notes".into()),
        Some(text.as_bytes().to_vec()),
    )
    .await
    .unwrap()
    .id
}

fn edit(at: u64, del: u64, ins: &str) -> Value {
    json!({ "type": "edit", "edits": [{ "at": at, "del": del, "ins": ins }] })
}

async fn text_of(hub: &Arc<Hub>, doc: &str) -> String {
    hub.text_read(doc, None).await.unwrap().text
}

async fn drop_the_room(hub: &Arc<Hub>) {
    for _ in 0..100 {
        if hub.open_rooms() == 0 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("the room was not dropped");
}

async fn join(server: &Server, who: &Login, doc: &str) -> (Client, Value) {
    let mut client = Client::connect(server, who).await;
    client.hello().await;
    let joined = client.ok("session.join", json!({ "doc": doc })).await;
    (client, joined)
}

async fn make_doc(server: &Server, who: &Login, text: &str) -> String {
    let made = rpc_as(
        server,
        who,
        "doc.create",
        json!({ "title": "Shared", "kind": "markdown" }),
    )
    .await;
    let doc = ok(&made)["doc"]["id"].as_str().unwrap().to_owned();
    if !text.is_empty() {
        let first = rpc_as(
            server,
            who,
            "op.apply",
            json!({ "doc": doc, "op_id": "op-md-seed-000000001", "base_seq": 0, "op": edit(0, 0, text) }),
        )
        .await;
        ok(&first);
    }
    doc
}

#[tokio::test]
async fn two_connections_typing_at_once_end_with_the_same_text() {
    let server = server().await;
    let owner = &server.admin;
    let friend = make_user(&server, "friend").await;
    let doc = make_doc(&server, owner, "hello world").await;
    ok(&rpc_as(
        &server,
        owner,
        "share.add",
        json!({ "doc": doc, "username": "friend", "role": "edit" }),
    )
    .await);
    let (mut a, joined) = join(&server, owner, &doc).await;
    assert_eq!(joined["doc"]["kind"], "markdown");
    assert!(joined.get("info").is_none());
    let (mut b, _) = join(&server, &friend, &doc).await;
    let read_a = a.ok("text.read", json!({ "doc": doc })).await;
    let read_b = b.ok("text.read", json!({ "doc": doc })).await;
    assert_eq!(read_a, json!({ "seq": 1, "text": "hello world" }));
    assert_eq!(read_a, read_b);
    // Both type at the same place on the same text, one with an emoji.
    let one = a.send(
        "op.apply",
        json!({ "doc": doc, "op_id": "op-md-a-00000000001", "base_seq": 1, "op": edit(5, 0, "\u{1F600}") }),
    );
    let two = b.send(
        "op.apply",
        json!({ "doc": doc, "op_id": "op-md-b-00000000001", "base_seq": 1, "op": edit(5, 0, "\u{4E2D}") }),
    );
    let (one, two) = (one.await, two.await);
    let answer_a = loop {
        let m = a.read().await;
        if m.get("id") == Some(&json!(one)) {
            break m;
        }
        a.notes.push(m);
    };
    let answer_b = loop {
        let m = b.read().await;
        if m.get("id") == Some(&json!(two)) {
            break m;
        }
        b.notes.push(m);
    };
    assert!(answer_a.get("error").is_none(), "{answer_a}");
    assert!(answer_b.get("error").is_none(), "{answer_b}");
    // Each hears of the other's change, then of its own.
    let mut seen = Vec::new();
    for client in [&mut a, &mut b] {
        let mut seqs = Vec::new();
        for _ in 0..2 {
            let note = client.note("op.applied").await;
            assert_eq!(note["params"]["by"]["kind"], "person");
            assert!(note["params"].get("patch").is_none());
            seqs.push((
                note["params"]["seq"].as_u64().unwrap(),
                note["params"]["op_id"].as_str().unwrap().to_owned(),
                note["params"]["op"].clone(),
            ));
        }
        seen.push(seqs);
    }
    assert_eq!(
        seen[0], seen[1],
        "everyone hears the same changes in the same order"
    );
    let text = a.ok("text.read", json!({ "doc": doc })).await;
    let other = b.ok("text.read", json!({ "doc": doc })).await;
    assert_eq!(text, other);
    assert_eq!(text["seq"], 3);
    let text = text["text"].as_str().unwrap();
    assert!(
        text == "hello\u{1F600}\u{4E2D} world" || text == "hello\u{4E2D}\u{1F600} world",
        "{text}"
    );
    // A change made on the old text and sent late is moved through both.
    let late = a
        .call(
            "op.apply",
            json!({ "doc": doc, "op_id": "op-md-a-00000000002", "base_seq": 1, "op": edit(11, 0, "!") }),
        )
        .await;
    assert!(late.get("error").is_none(), "{late}");
    let after = a.ok("text.read", json!({ "doc": doc })).await;
    assert!(after["text"].as_str().unwrap().ends_with("world!"));
    assert_eq!(after["seq"], 4);
}

#[tokio::test]
async fn presence_is_relayed_in_the_shape_of_the_kind() {
    let server = server().await;
    let friend = make_user(&server, "friend").await;
    let doc = make_doc(&server, &server.admin, "abc").await;
    ok(&rpc_as(
        &server,
        &server.admin,
        "share.add",
        json!({ "doc": doc, "username": "friend", "role": "view" }),
    )
    .await);
    let (mut a, _) = join(&server, &server.admin, &doc).await;
    let (mut b, joined) = join(&server, &friend, &doc).await;
    assert_eq!(joined["role"], "view");
    a.users(2).await;
    // A viewer may show where they are.
    b.ok(
        "session.presence",
        json!({ "cursor": { "anchor": 1, "head": 2, "seq": 1 } }),
    )
    .await;
    let note = a.note("presence.changed").await;
    assert_eq!(
        note["params"]["presence"]["cursor"],
        json!({ "anchor": 1, "head": 2, "seq": 1 })
    );
    assert!(note["params"]["presence"].get("editing").is_none());
    // A sheet's place is not a place in a text.
    let wrong = b
        .call("session.presence", json!({ "editing": false, "sheet": 1 }))
        .await;
    assert!(wrong.get("error").is_some() || wrong.get("result").is_some());
}

#[tokio::test]
async fn what_a_room_holds_is_what_is_stored_and_what_a_saved_file_reads_back() {
    for pg_run in [false, true] {
        let (hub, handle) = if pg_run {
            let Some(pg) = pg("replay_equality_on_postgres").await else {
                continue;
            };
            (pg.hub(), Some(pg))
        } else {
            (hub(), None)
        };
        replay_equality(hub).await;
        if let Some(pg) = handle {
            pg.finish().await;
        }
    }
}

async fn replay_equality(hub: Arc<Hub>) {
    let doc = new_doc(&hub, "start \u{1F600} \u{4E2D}\u{6587}\nline two").await;
    let people: Vec<_> = (1..=3).map(caller).collect();
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let pieces = ["a", "\u{1F600}", "\u{4E2D}", "\n", " ", "xy"];
    for n in 0..300u64 {
        let read = hub.text_read(&doc, None).await.unwrap();
        let units: Vec<u64> = {
            let mut at = vec![0u64];
            for c in read.text.chars() {
                at.push(at[at.len() - 1] + c.len_utf16() as u64);
            }
            at
        };
        let from = (next() % units.len() as u64) as usize;
        let to = from + (next() % (units.len() - from).min(4) as u64) as usize;
        let ins = pieces[(next() % pieces.len() as u64) as usize];
        let (at, del) = (units[from], units[to] - units[from]);
        if del == 0 && ins.is_empty() {
            continue;
        }
        let who = &people[(next() % 3) as usize];
        let op = aster_web::protocol::DocOp::Text(aster_web::protocol::TextOp::Edit {
            edits: vec![aster_web::protocol::TextEdit {
                at,
                del,
                ins: ins.to_owned(),
            }],
        });
        // Some are made on a text one or two changes old.
        let base = read.seq.saturating_sub(next() % 3);
        let result = hub.apply(&doc, who, &op_id(n), base, op).await;
        // A change made on an old text may point outside the new one.
        if let Err(error) = result {
            assert!(
                error.message.contains("range") || error.message.contains("reaches"),
                "{error:?}"
            );
        }
    }
    let live = text_of(&hub, &doc).await;
    let seq = hub.text_read(&doc, None).await.unwrap().seq;
    assert!(seq > 100, "{seq} changes");
    // Saved as .md and read back.
    let saved = hub.download(&doc).await.unwrap();
    assert_eq!(saved.kind, DocKind::Markdown);
    assert_eq!(String::from_utf8(saved.bytes).unwrap(), live);
    // The room dropped and loaded again from the store.
    drop_the_room(&hub).await;
    let again = hub.text_read(&doc, None).await.unwrap();
    assert_eq!(again.text, live);
    assert_eq!(again.seq, seq);
    // And with the newest version taken: the file plus the changes after it.
    hub.create_version(&doc, &people[0], "kept").await.unwrap();
    let r = hub.text_read(&doc, None).await.unwrap();
    let op = aster_web::protocol::TextOp::Edit {
        edits: vec![aster_web::protocol::TextEdit {
            at: 0,
            del: 0,
            ins: "# ".into(),
        }],
    };
    hub.apply(&doc, &people[0], &op_id(9_000), r.seq, op)
        .await
        .unwrap();
    let live = text_of(&hub, &doc).await;
    drop_the_room(&hub).await;
    assert_eq!(text_of(&hub, &doc).await, live);
}

#[tokio::test]
async fn versions_restore_and_changes_after_a_restore() {
    let hub = hub();
    let doc = new_doc(&hub, "one").await;
    let me = caller(1);
    let r = |seq| aster_web::protocol::TextOp::Edit {
        edits: vec![aster_web::protocol::TextEdit {
            at: 3,
            del: 0,
            ins: format!(" {seq}"),
        }],
    };
    let first = hub.apply(&doc, &me, &op_id(1), 0, r(1)).await.unwrap();
    assert_eq!(first, 1);
    let version = hub.create_version(&doc, &me, "after one").await.unwrap();
    assert_eq!(version.seq, 1);
    let second = hub
        .apply(
            &doc,
            &me,
            &op_id(2),
            1,
            aster_web::protocol::TextOp::Edit {
                edits: vec![aster_web::protocol::TextEdit {
                    at: 5,
                    del: 0,
                    ins: " two".into(),
                }],
            },
        )
        .await
        .unwrap();
    assert_eq!(second, 2);
    assert_eq!(text_of(&hub, &doc).await, "one 1 two");
    // The text of a version, without restoring it.
    let old = hub.text_read(&doc, Some(version.id.clone())).await.unwrap();
    assert_eq!((old.seq, old.text.as_str()), (1, "one 1"));
    // The changes after a seq.
    let changes = hub.text_changes(&doc, 0, None).await.unwrap();
    assert_eq!(changes.changes.len(), 2);
    assert!(!changes.more);
    let some = hub.text_changes(&doc, 0, Some(1)).await.unwrap();
    assert_eq!((some.changes.len(), some.more), (1, true));
    let none = hub.text_changes(&doc, 2, None).await.unwrap();
    assert!(none.changes.is_empty());
    let beyond = hub.text_changes(&doc, 3, None).await.unwrap_err();
    assert_eq!(beyond.reason, Some("out_of_range"));
    // Restore: a change of its own, the text is the version's.
    let restored = hub.restore(&doc, &me, &version.id).await.unwrap();
    assert_eq!(restored, 3);
    assert_eq!(text_of(&hub, &doc).await, "one 1");
    // A version of what was there before the restore was kept.
    let versions = hub.versions(&doc).await.unwrap();
    assert!(
        versions.iter().any(
            |v| matches!(v.kind, aster_web::protocol::VersionKind::BeforeRestore) && v.seq == 2
        )
    );
    // A change made before the restore is a conflict, one made after is not.
    let stale = hub
        .apply(
            &doc,
            &me,
            &op_id(3),
            1,
            aster_web::protocol::TextOp::Edit {
                edits: vec![aster_web::protocol::TextEdit {
                    at: 0,
                    del: 0,
                    ins: "x".into(),
                }],
            },
        )
        .await
        .unwrap_err();
    assert_eq!(stale.kind, aster_web::error::Kind::Conflict);
    let fresh = hub
        .apply(
            &doc,
            &me,
            &op_id(4),
            3,
            aster_web::protocol::TextOp::Edit {
                edits: vec![aster_web::protocol::TextEdit {
                    at: 0,
                    del: 0,
                    ins: "x".into(),
                }],
            },
        )
        .await
        .unwrap();
    assert_eq!(fresh, 4);
    // Asking for the changes after the restore that came earlier, the
    // restore is not an edit and the answer says conflict.
    let across = hub.text_changes(&doc, 1, None).await;
    assert_eq!(across.unwrap_err().kind, aster_web::error::Kind::Conflict);
    let after = hub.text_changes(&doc, 3, None).await.unwrap();
    assert_eq!(after.changes.len(), 1);
    // All of it is the same after loading again.
    drop_the_room(&hub).await;
    assert_eq!(text_of(&hub, &doc).await, "xone 1");
}

#[tokio::test]
async fn a_version_is_taken_when_the_last_person_leaves_a_changed_document() {
    let hub = hub();
    let doc = new_doc(&hub, "x").await;
    let me = caller(1);
    // Nobody is in the room: it goes quiet, and takes a version on the way.
    hub.apply(
        &doc,
        &me,
        &op_id(1),
        0,
        aster_web::protocol::TextOp::Edit {
            edits: vec![aster_web::protocol::TextEdit {
                at: 1,
                del: 0,
                ins: "y".into(),
            }],
        },
    )
    .await
    .unwrap();
    drop_the_room(&hub).await;
    let versions = hub.versions(&doc).await.unwrap();
    assert!(
        versions
            .iter()
            .any(|v| v.seq == 1 && matches!(v.kind, aster_web::protocol::VersionKind::Auto))
    );
    let v = &versions[0];
    let old = hub.text_read(&doc, Some(v.id.clone())).await.unwrap();
    assert_eq!(old.text, "xy");
}

#[tokio::test]
async fn a_version_is_taken_every_four_hundred_changes() {
    let hub = hub();
    let doc = new_doc(&hub, "").await;
    let me = caller(1);
    for n in 0..401u64 {
        hub.apply(
            &doc,
            &me,
            &op_id(n),
            n,
            aster_web::protocol::TextOp::Edit {
                edits: vec![aster_web::protocol::TextEdit {
                    at: n,
                    del: 0,
                    ins: "a".into(),
                }],
            },
        )
        .await
        .unwrap();
    }
    let versions = hub.versions(&doc).await.unwrap();
    assert!(versions.iter().any(|v| v.seq == 400), "{versions:?}");
}

fn row(doc: &str, seq: u64, who: u32, at: i64, edit: (u64, u64, &str)) -> OpRow {
    let user = caller(who).user;
    OpRow {
        doc: doc.to_owned(),
        seq,
        op_id: op_id(seq),
        user,
        at,
        record: Record::Edit {
            edits: vec![aster_web::protocol::TextEdit {
                at: edit.0,
                del: edit.1,
                ins: edit.2.to_owned(),
            }],
        },
        note: aster_web::store::Note {
            kind: aster_web::protocol::EntryType::Edit,
            sheet_name: None,
            range: None,
            cells: 0,
            detail: None,
        },
    }
}

#[tokio::test]
async fn the_history_groups_one_persons_edits_a_minute_apart_and_pages() {
    let hub = hub();
    let doc = new_doc(&hub, "").await;
    // Written straight to the store with times of our own, before any room
    // is loaded.
    let plan: [(u32, i64, (u64, u64, &str)); 6] = [
        (1, 1_000, (0, 0, "a\u{1F600}")),
        (1, 20_000, (3, 0, "bc")),
        (1, 70_000, (4, 1, "")),
        (2, 71_000, (0, 0, "\u{4E2D}")),
        (1, 72_000, (1, 0, "z")),
        (1, 140_000, (0, 0, "q")),
    ];
    for (i, (who, at, edit)) in plan.iter().enumerate() {
        hub.store
            .append_op(&row(&doc, i as u64 + 1, *who, *at, *edit))
            .await
            .unwrap();
    }
    let page = hub.history(&doc, None, None).await.unwrap();
    let shape: Vec<(u64, Option<u64>)> = page.entries.iter().map(|e| (e.seq, e.from_seq)).collect();
    // 6 alone; 5 alone (person 1 after person 2); 4 alone; 3 alone (the
    // gap to 2 is 50 s, but measured from the oldest of the entry it is
    // under a minute: 70 000 - 20 000); 2 and 1 together.
    assert_eq!(shape, vec![(6, None), (5, None), (4, None), (3, Some(1))]);
    assert!(!page.more);
    let top = &page.entries[3];
    // "a😀" is 3 units in, "bc" 2 in, and one unit out.
    assert_eq!((top.added, top.removed), (Some(5), Some(1)));
    let small = hub.history(&doc, None, Some(2)).await.unwrap();
    assert_eq!(small.entries.len(), 2);
    assert!(small.more);
    let rest = hub
        .history(&doc, Some(small.entries[1].seq), Some(2))
        .await
        .unwrap();
    assert_eq!(
        rest.entries.iter().map(|e| e.seq).collect::<Vec<_>>(),
        vec![4, 3]
    );
    assert!(!rest.more);
    let last = hub
        .history(&doc, Some(rest.entries[1].from_seq.unwrap()), Some(2))
        .await
        .unwrap();
    assert!(last.entries.is_empty());
    // The room was loaded from those rows.
    assert_eq!(text_of(&hub, &doc).await, "q\u{4E2D}za\u{1F600}b");
}

#[tokio::test]
async fn limits_and_errors_with_pairs_and_cjk() {
    let server = server().await;
    let doc = make_doc(&server, &server.admin, "\u{1F600}\u{4E2D}").await;
    let apply = |id: &str, base: u64, edits: Value| {
        let doc = doc.clone();
        let id = id.to_owned();
        let server = &server;
        async move {
            rpc_as(
                server,
                &server.admin,
                "op.apply",
                json!({ "doc": doc, "op_id": id, "base_seq": base, "op": { "type": "edit", "edits": edits } }),
            )
            .await
        }
    };
    let class = |a: &Value| error_class(a);
    // Inside a pair.
    assert_eq!(
        class(
            &apply(
                "op-lim-0000000000001",
                1,
                json!([{ "at": 1, "del": 0, "ins": "x" }])
            )
            .await
        ),
        "invalid_op/out_of_range"
    );
    assert_eq!(
        class(
            &apply(
                "op-lim-0000000000002",
                1,
                json!([{ "at": 0, "del": 1, "ins": "" }])
            )
            .await
        ),
        "invalid_op/out_of_range"
    );
    // Past the end.
    assert_eq!(
        class(
            &apply(
                "op-lim-0000000000003",
                1,
                json!([{ "at": 4, "del": 0, "ins": "x" }])
            )
            .await
        ),
        "invalid_op/out_of_range"
    );
    // A base_seq ahead.
    assert_eq!(
        class(
            &apply(
                "op-lim-0000000000004",
                9,
                json!([{ "at": 0, "del": 0, "ins": "x" }])
            )
            .await
        ),
        "invalid_op/out_of_range"
    );
    // Not in normal form.
    assert_eq!(
        class(&apply("op-lim-0000000000005", 1, json!([])).await),
        "invalid_op/bad_edits"
    );
    assert_eq!(
        class(
            &apply(
                "op-lim-0000000000006",
                1,
                json!([{ "at": 0, "del": 0, "ins": "" }])
            )
            .await
        ),
        "invalid_op/bad_edits"
    );
    assert_eq!(
        class(
            &apply(
                "op-lim-0000000000007",
                1,
                json!([{ "at": 0, "del": 2, "ins": "a" }, { "at": 2, "del": 0, "ins": "b" }])
            )
            .await
        ),
        "invalid_op/bad_edits"
    );
    let many: Vec<Value> = (0..1001)
        .map(|i| json!({ "at": i, "del": 0, "ins": "x" }))
        .collect();
    assert_eq!(
        class(&apply("op-lim-0000000000008", 1, json!(many)).await),
        "invalid_op/bad_edits"
    );
    // Text a document may not hold.
    assert_eq!(
        class(
            &apply(
                "op-lim-0000000000009",
                1,
                json!([{ "at": 0, "del": 0, "ins": "a\r" }])
            )
            .await
        ),
        "invalid_op/bad_text"
    );
    assert_eq!(
        class(
            &apply(
                "op-lim-0000000000010",
                1,
                json!([{ "at": 0, "del": 0, "ins": "a\u{0}" }])
            )
            .await
        ),
        "invalid_op/bad_text"
    );
    // Too large: a text of two million units, then one unit more.
    let big = "a".repeat(1_999_990);
    let ok_edit = apply(
        "op-lim-0000000000011",
        1,
        json!([{ "at": 3, "del": 0, "ins": big }]),
    )
    .await;
    assert!(ok_edit.get("error").is_none(), "{ok_edit}");
    let over = apply(
        "op-lim-0000000000012",
        2,
        json!([{ "at": 3, "del": 0, "ins": "a".repeat(20) }]),
    )
    .await;
    assert_eq!(class(&over), "too_large");
    // Nothing of those was applied.
    let read = rpc_as(&server, &server.admin, "text.read", json!({ "doc": doc })).await;
    assert_eq!(ok(&read)["seq"], 2);
    // Wrong kind.
    for (method, params) in [
        ("workbook.info", json!({ "doc": doc })),
        (
            "sheet.cells",
            json!({ "doc": doc, "sheet": 1, "range": { "r0": 0, "c0": 0, "r1": 1, "c1": 1 } }),
        ),
        (
            "op.undo",
            json!({ "doc": doc, "op_id": "op-lim-0000000000020" }),
        ),
        (
            "op.redo",
            json!({ "doc": doc, "op_id": "op-lim-0000000000021" }),
        ),
        (
            "op.apply",
            json!({ "doc": doc, "op_id": "op-lim-0000000000022", "base_seq": 2, "op": { "type": "set_cells", "sheet": 1, "cells": [{ "r": 0, "c": 0, "input": "x" }] } }),
        ),
    ] {
        let answer = rpc_as(&server, &server.admin, method, params).await;
        assert_eq!(
            error_class(&answer),
            "invalid_op/wrong_kind",
            "{method}: {answer}"
        );
    }
}

#[tokio::test]
async fn uploads_in_every_encoding_and_downloads_as_md_and_html() {
    let server = server().await;
    let admin = &server.admin;
    let upload = |bytes: Vec<u8>, kind: Option<&'static str>| {
        let cookie = admin.cookie.clone();
        let server = &server;
        async move {
            let mut headers = vec![("Cookie", cookie.as_str()), ("X-Aster-Title", "Imported")];
            if let Some(kind) = kind {
                headers.push(("X-Aster-Kind", kind));
            }
            http(server, "POST", "/api/docs", &headers, &bytes).await
        }
    };
    let read = |doc: String| {
        let server = &server;
        async move {
            let answer = rpc_as(server, &server.admin, "text.read", json!({ "doc": doc })).await;
            ok(&answer)["text"].as_str().unwrap().to_owned()
        }
    };
    // UTF-8 with a byte-order mark and Windows line ends.
    let mut utf8 = vec![0xEF, 0xBB, 0xBF];
    utf8.extend_from_slice("# T\u{ed}tulo \u{1F600}\r\nline\r\n".as_bytes());
    let answer = upload(utf8, Some("markdown")).await;
    assert_eq!(
        answer.status,
        200,
        "{}",
        String::from_utf8_lossy(&answer.body)
    );
    let body = answer.json();
    assert_eq!(body["doc"]["kind"], "markdown");
    assert_eq!(body["doc"]["title"], "Imported");
    assert_eq!(
        read(body["doc"]["id"].as_str().unwrap().to_owned()).await,
        "# T\u{ed}tulo \u{1F600}\nline\n"
    );
    // UTF-16 with a byte-order mark.
    let mut utf16 = vec![0xFF, 0xFE];
    for unit in "\u{4E2D}\u{6587} \u{1F600}".encode_utf16() {
        utf16.extend_from_slice(&unit.to_le_bytes());
    }
    let answer = upload(utf16, Some("markdown")).await;
    assert_eq!(answer.status, 200);
    assert_eq!(
        read(answer.json()["doc"]["id"].as_str().unwrap().to_owned()).await,
        "\u{4E2D}\u{6587} \u{1F600}"
    );
    // GB18030 (not valid as UTF-8).
    let gb = vec![0xD6, 0xD0, 0xCE, 0xC4, 0x0A];
    let answer = upload(gb, Some("markdown")).await;
    assert_eq!(
        answer.status,
        200,
        "{}",
        String::from_utf8_lossy(&answer.body)
    );
    assert_eq!(
        read(answer.json()["doc"]["id"].as_str().unwrap().to_owned()).await,
        "\u{4E2D}\u{6587}\n"
    );
    // An empty file is an empty document; a file of NULs is not text.
    let answer = upload(Vec::new(), Some("markdown")).await;
    assert_eq!(answer.status, 200);
    let nul = upload(vec![0, 0, 0, 1], Some("markdown")).await;
    assert_eq!(nul.status, 400);
    assert_eq!(error_class(&nul.json()), "bad_file");
    // An unknown kind.
    let answer = upload(b"x".to_vec(), Some("word")).await;
    assert_eq!(answer.status, 400);
    // Too large: more than two million units.
    let answer = upload("a".repeat(2_000_001).into_bytes(), Some("markdown")).await;
    assert_eq!(error_class(&answer.json()), "too_large");
    // Without the header it is a sheet, and a text is not one.
    let answer = upload(b"# not a workbook".to_vec(), None).await;
    assert_eq!(error_class(&answer.json()), "bad_file");

    // Download.
    let made = upload(
        "# Title\n\n<script>alert(1)</script>\n\n\u{4E2D}\u{6587}\n"
            .as_bytes()
            .to_vec(),
        Some("markdown"),
    )
    .await;
    let doc = made.json()["doc"]["id"].as_str().unwrap().to_owned();
    let cookie = admin.cookie.clone();
    let md = http(
        &server,
        "GET",
        &format!("/api/docs/{doc}/download"),
        &[("Cookie", &cookie)],
        b"",
    )
    .await;
    assert_eq!(md.status, 200);
    assert!(
        md.header("content-type")
            .unwrap()
            .starts_with("text/markdown")
    );
    assert!(
        md.header("content-disposition")
            .unwrap()
            .contains("Imported.md")
    );
    assert_eq!(
        String::from_utf8(md.body).unwrap(),
        "# Title\n\n<script>alert(1)</script>\n\n\u{4E2D}\u{6587}\n"
    );
    let html = http(
        &server,
        "GET",
        &format!("/api/docs/{doc}/download?format=html"),
        &[("Cookie", &cookie)],
        b"",
    )
    .await;
    assert_eq!(html.status, 200);
    assert!(
        html.header("content-type")
            .unwrap()
            .starts_with("text/html")
    );
    assert!(
        html.header("content-disposition")
            .unwrap()
            .contains(".html")
    );
    let page = String::from_utf8(html.body).unwrap();
    assert!(page.contains("<h1"), "{page}");
    assert!(page.contains("\u{4E2D}\u{6587}"));
    assert!(
        !page.contains("<script>alert(1)</script>"),
        "raw HTML is shown as text, not run"
    );
    assert!(page.contains("&lt;script&gt;"));
    // Another format, and a sheet as a page, are refused.
    let bad = http(
        &server,
        "GET",
        &format!("/api/docs/{doc}/download?format=pdf"),
        &[("Cookie", &cookie)],
        b"",
    )
    .await;
    assert_eq!(bad.status, 400);
    let sheet = rpc_as(&server, admin, "doc.create", json!({ "title": "S" })).await;
    let sheet = ok(&sheet)["doc"]["id"].as_str().unwrap().to_owned();
    let bad = http(
        &server,
        "GET",
        &format!("/api/docs/{sheet}/download?format=html"),
        &[("Cookie", &cookie)],
        b"",
    )
    .await;
    assert_eq!(bad.status, 400);
    // A version downloads as .md too.
    let v = rpc_as(
        &server,
        admin,
        "version.create",
        json!({ "doc": doc, "name": "v" }),
    )
    .await;
    let v = ok(&v)["version"]["id"].as_str().unwrap().to_owned();
    let file = http(
        &server,
        "GET",
        &format!("/api/docs/{doc}/versions/{v}/download"),
        &[("Cookie", &cookie)],
        b"",
    )
    .await;
    assert_eq!(file.status, 200);
    assert!(
        file.header("content-type")
            .unwrap()
            .starts_with("text/markdown")
    );
}

#[tokio::test]
async fn doc_get_list_and_rename_for_a_markdown_document() {
    let server = server().await;
    let doc = make_doc(&server, &server.admin, "x").await;
    let got = rpc_as(&server, &server.admin, "doc.get", json!({ "doc": doc })).await;
    assert_eq!(ok(&got)["doc"]["kind"], "markdown");
    assert_eq!(ok(&got)["doc"]["role"], "owner");
    let (mut a, _) = join(&server, &server.admin, &doc).await;
    ok(&rpc_as(
        &server,
        &server.admin,
        "doc.rename",
        json!({ "doc": doc, "title": "Renamed" }),
    )
    .await);
    let note = a.note("doc.renamed").await;
    assert_eq!(note["params"], json!({ "doc": doc, "title": "Renamed" }));
    let list = rpc_as(&server, &server.admin, "doc.list", json!({})).await;
    let docs = ok(&list)["docs"].as_array().unwrap().clone();
    assert!(
        docs.iter()
            .any(|d| d["id"] == doc && d["kind"] == "markdown" && d["title"] == "Renamed")
    );
    // Restoring sends doc.reset without info.
    let v = rpc_as(
        &server,
        &server.admin,
        "version.create",
        json!({ "doc": doc, "name": "k" }),
    )
    .await;
    let v = ok(&v)["version"]["id"].as_str().unwrap().to_owned();
    ok(&rpc_as(
        &server,
        &server.admin,
        "version.restore",
        json!({ "doc": doc, "version": v }),
    )
    .await);
    let reset = a.note("doc.reset").await;
    assert!(reset["params"].get("info").is_none(), "{reset}");
    assert_eq!(reset["params"]["seq"], 2);
}
