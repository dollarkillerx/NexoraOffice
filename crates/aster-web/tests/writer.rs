//! Word documents end to end: a file made by the model, uploaded, changed by
//! two people at once, saved, versioned, restored and loaded again.

mod common;

use std::sync::Arc;

use aster_ooxml::docx;
use aster_web::protocol::TextEdit;
use aster_web::protocol::{DocKind, DocOp};
use aster_web::room::Hub;
use aster_web::word::wire::{BlockView, LookPatch, NewBlock, ParaPatch, Place, WriterOp};
use aster_writer::Path;
use common::*;
use serde_json::{Value, json};

async fn new_doc(hub: &Arc<Hub>, bytes: Option<Vec<u8>>) -> String {
    let owner = account(hub, "word-owner").await;
    hub.create_doc(Some(&owner), DocKind::Writer, Some("Report".into()), bytes)
        .await
        .unwrap()
        .id
}

async fn blocks(hub: &Arc<Hub>, doc: &str) -> Vec<BlockView> {
    hub.writer_blocks(doc, None, Some(2000), None)
        .await
        .unwrap()
        .blocks
}

fn texts(blocks: &[BlockView]) -> Vec<String> {
    blocks
        .iter()
        .map(|b| match b {
            BlockView::Para(p) => p.spans.iter().map(|s| s.t.as_str()).collect(),
            BlockView::Table(_) => "<table>".to_owned(),
        })
        .collect()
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

fn type_at(block: &str, at: u64, del: u64, ins: &str) -> WriterOp {
    WriterOp::Text {
        block: block.to_owned(),
        edits: vec![TextEdit {
            at,
            del,
            ins: ins.to_owned(),
        }],
    }
}

fn nid(n: u64) -> String {
    format!("nIntegration{n:05}")
}

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n.max(1)
    }
}

/// The ids of the blocks in a view, tables and cells included, in order.
fn id_list(blocks: &[BlockView], out: &mut Vec<String>) {
    for block in blocks {
        out.push(block.id().to_owned());
        if let BlockView::Table(t) = block {
            for cell in t.rows.iter().flat_map(|r| &r.cells) {
                id_list(&cell.blocks, out);
            }
        }
    }
}

fn paragraphs(blocks: &[BlockView], out: &mut Vec<(String, u64)>) {
    for block in blocks {
        match block {
            BlockView::Para(p) => out.push((
                p.id.clone(),
                p.spans
                    .iter()
                    .map(|s| s.t.encode_utf16().count() as u64)
                    .sum(),
            )),
            BlockView::Table(t) => {
                for cell in t.rows.iter().flat_map(|r| &r.cells) {
                    paragraphs(&cell.blocks, out);
                }
            }
        }
    }
}

async fn replay_equality(hub: Arc<Hub>) {
    let doc = new_doc(&hub, Some(model_docx())).await;
    let people: Vec<_> = (1..=3).map(caller).collect();
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let pieces = ["a", "\u{1F600}", "\u{4E2D}\u{6587}", " ", "xy"];
    let mut made = 0u64;
    let mut checkpoint = None;
    for n in 0..260u64 {
        let seq = hub
            .writer_blocks(&doc, Some(0), Some(1), None)
            .await
            .unwrap()
            .seq;
        let view = blocks(&hub, &doc).await;
        let mut paras = Vec::new();
        paragraphs(&view, &mut paras);
        let who = &people[rng.below(3) as usize];
        let (id, len) = paras[rng.below(paras.len() as u64) as usize].clone();
        let op: DocOp = match rng.below(10) {
            0..=4 => {
                let at = if len == 0 { 0 } else { rng.below(len + 1) };
                // Stay on a character boundary by only inserting at ends and 0.
                let at = if rng.below(2) == 0 {
                    0
                } else {
                    len.min(at).max(len)
                };
                type_at(&id, at, 0, pieces[rng.below(5) as usize]).into()
            }
            5 => WriterOp::Look {
                block: id,
                from: 0,
                to: len,
                set: LookPatch {
                    b: Some(rng.below(2) == 0),
                    ..LookPatch::default()
                },
            }
            .into(),
            6 => WriterOp::Para {
                blocks: vec![id],
                set: ParaPatch {
                    list: Some(Some(aster_web::word::wire::ListChoice::Number)),
                    ..ParaPatch::default()
                },
            }
            .into(),
            7 => {
                made += 1;
                WriterOp::Split {
                    block: id,
                    at: len,
                    id: nid(made),
                }
                .into()
            }
            8 => {
                made += 1;
                WriterOp::Add {
                    at: Place::After(id),
                    blocks: vec![NewBlock::Para {
                        id: nid(made),
                        text: Some("new".into()),
                        style: None,
                        look: None,
                    }],
                }
                .into()
            }
            _ => {
                if paras.len() < 4 {
                    continue;
                }
                WriterOp::Remove { blocks: vec![id] }.into()
            }
        };
        if n % 11 == 5 {
            let _ = hub.undo(&doc, who, &op_id(10_000 + n), n % 2 == 0).await;
            continue;
        }
        let base = seq.saturating_sub(rng.below(3));
        let _ = hub.apply(&doc, who, &op_id(n), base, op).await;
        if n == 120 {
            checkpoint = Some(hub.create_version(&doc, &people[0], "kept").await.unwrap());
        }
    }
    let seq = hub.writer_blocks(&doc, None, None, None).await.unwrap().seq;
    assert!(seq > 100, "{seq} changes");
    let live = blocks(&hub, &doc).await;
    let mut live_ids = Vec::new();
    id_list(&live, &mut live_ids);
    // The saved .docx reads back as the same text (the ids are not in it).
    let saved = hub.download(&doc).await.unwrap();
    assert_eq!(saved.kind, DocKind::Writer);
    let read_back = docx::read(saved.bytes.clone()).unwrap();
    let saved_texts: Vec<String> = read_back
        .body
        .blocks
        .iter()
        .map(|b| match b.as_paragraph() {
            Some(p) => p.text(),
            None => "<table>".to_owned(),
        })
        .collect();
    assert_eq!(saved_texts, texts(&live));
    // The room dropped and loaded again from the store: same views, same ids.
    drop_the_room(&hub).await;
    let again = blocks(&hub, &doc).await;
    assert_eq!(again, live);
    let mut again_ids = Vec::new();
    id_list(&again, &mut again_ids);
    assert_eq!(again_ids, live_ids);
    // Undo and redo go on after the reload (the lists are in memory, so a
    // room that was just loaded has none: the new changes make them).
    let before = blocks(&hub, &doc).await;
    let who = &people[0];
    let mut paras = Vec::new();
    paragraphs(&before, &mut paras);
    let mut seq = hub
        .writer_blocks(&doc, None, Some(1), None)
        .await
        .unwrap()
        .seq;
    // Three paragraphs, so that they are not one typing run (and no waiting:
    // a room with nobody in it is let go after a moment).
    for (n, (id, len)) in paras.iter().take(3).enumerate() {
        hub.apply(
            &doc,
            who,
            &op_id(19_000 + n as u64),
            seq,
            type_at(id, *len, 0, "u"),
        )
        .await
        .unwrap();
        seq += 1;
    }
    let typed = blocks(&hub, &doc).await;
    assert_ne!(typed, before);
    for n in 0..3 {
        hub.undo(&doc, who, &op_id(20_000 + n), true).await.unwrap();
    }
    assert_eq!(blocks(&hub, &doc).await, before);
    for n in 0..3 {
        hub.undo(&doc, who, &op_id(21_000 + n), false)
            .await
            .unwrap();
    }
    assert_eq!(blocks(&hub, &doc).await, typed);
    drop_the_room(&hub).await;
    assert_eq!(blocks(&hub, &doc).await, typed);
    // Restore the version of the middle, then reload: the same as live.
    let version = checkpoint.expect("a version");
    let old = hub
        .writer_blocks(&doc, None, None, Some(version.id.clone()))
        .await
        .unwrap();
    hub.restore(&doc, &people[1], &version.id).await.unwrap();
    assert_eq!(blocks(&hub, &doc).await, old.blocks);
    let restored = blocks(&hub, &doc).await;
    let mut restored_ids = Vec::new();
    id_list(&restored, &mut restored_ids);
    drop_the_room(&hub).await;
    let after = blocks(&hub, &doc).await;
    assert_eq!(after, restored);
    let mut after_ids = Vec::new();
    id_list(&after, &mut after_ids);
    assert_eq!(after_ids, restored_ids);
    // A change after the restore, then again from the store.
    let (id, len) = {
        let mut p = Vec::new();
        paragraphs(&after, &mut p);
        p[0].clone()
    };
    let seq = hub
        .writer_blocks(&doc, None, Some(1), None)
        .await
        .unwrap()
        .seq;
    hub.apply(&doc, who, &op_id(30_000), seq, type_at(&id, len, 0, "!"))
        .await
        .unwrap();
    let live = blocks(&hub, &doc).await;
    drop_the_room(&hub).await;
    assert_eq!(blocks(&hub, &doc).await, live);
}

#[tokio::test]
async fn a_room_loaded_again_is_the_room_that_was_dropped() {
    replay_equality(hub()).await;
}

#[tokio::test]
async fn the_same_on_postgres() {
    let Some(pg) = pg("word_replay_equality_on_postgres").await else {
        return;
    };
    replay_equality(pg.hub()).await;
    pg.finish().await;
}

#[tokio::test]
async fn a_new_document_has_one_empty_paragraph_and_counted_ids() {
    let hub = hub();
    let doc = new_doc(&hub, None).await;
    let view = blocks(&hub, &doc).await;
    assert_eq!(texts(&view), vec![""]);
    assert_eq!(view[0].id(), "b1");
    let uploaded = new_doc(&hub, Some(model_docx())).await;
    let view = blocks(&hub, &uploaded).await;
    let mut ids = Vec::new();
    id_list(&view, &mut ids);
    assert_eq!(&ids[..3], ["b1", "b2", "b3"]);
    let info = hub.writer_info(&uploaded, None).await.unwrap();
    assert_eq!(info.blocks, 7);
    // Garbage is not a document.
    let owner = account(&hub, "word-garbage").await;
    let bad = hub
        .create_doc(
            Some(&owner),
            DocKind::Writer,
            None,
            Some(b"not a zip".to_vec()),
        )
        .await
        .unwrap_err();
    assert_eq!(bad.kind, aster_web::error::Kind::BadFile);
}

#[tokio::test]
async fn upload_edit_download_keeps_what_the_web_does_not_show() {
    let server = server().await;
    let admin = &server.admin;
    let answer = http(
        &server,
        "POST",
        "/api/docs",
        &[
            ("Cookie", &admin.cookie),
            ("X-Aster-Kind", "writer"),
            ("X-Aster-Title", "Imported"),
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
    let body = answer.json();
    assert_eq!(body["doc"]["kind"], "writer");
    let doc = body["doc"]["id"].as_str().unwrap().to_owned();
    let bad = http(
        &server,
        "POST",
        "/api/docs",
        &[("Cookie", &admin.cookie), ("X-Aster-Kind", "writer")],
        b"plain text",
    )
    .await;
    assert_eq!(bad.status, 400, "{}", String::from_utf8_lossy(&bad.body));
    let info = rpc_as(&server, admin, "writer.info", json!({ "doc": doc })).await;
    assert_eq!(ok(&info)["info"]["kept"]["comments"], 1);
    assert_eq!(ok(&info)["info"]["kept"]["footnotes"], 1);
    let read = rpc_as(&server, admin, "writer.blocks", json!({ "doc": doc })).await;
    let list = ok(&read)["blocks"].as_array().unwrap().clone();
    assert_eq!(list[0]["heading"], 1);
    assert_eq!(list[2]["list"]["kind"], "bullet");
    let picture = &list[4]["spans"][0]["obj"];
    assert_eq!(picture["type"], "picture");
    let media = picture["media"].as_str().unwrap();
    let got = http(
        &server,
        "GET",
        &format!("/api/docs/{doc}/media/{media}"),
        &[("Cookie", &admin.cookie)],
        b"",
    )
    .await;
    assert_eq!(got.status, 200);
    assert_eq!(got.header("content-type"), Some("image/png"));
    assert_eq!(got.header("x-content-type-options"), Some("nosniff"));
    assert_eq!(got.body, PNG);
    let missing = http(
        &server,
        "GET",
        &format!("/api/docs/{doc}/media/m_000000000000000000000000"),
        &[("Cookie", &admin.cookie)],
        b"",
    )
    .await;
    assert_eq!(missing.status, 404);
    // A picture is for those who may read the document: nobody without a
    // session, and for an account the document is not shared with it does
    // not exist.
    let picture_url = format!("/api/docs/{doc}/media/{media}");
    let anonymous = http(&server, "GET", &picture_url, &[], b"").await;
    assert_eq!(anonymous.status, 401);
    let stranger = make_user(&server, "stranger").await;
    let refused = http(
        &server,
        "GET",
        &picture_url,
        &[("Cookie", &stranger.cookie)],
        b"",
    )
    .await;
    assert_eq!(refused.status, 404);
    let shared = rpc_as(
        &server,
        admin,
        "share.add",
        json!({ "doc": doc, "username": "stranger", "role": "view" }),
    )
    .await;
    ok(&shared);
    let allowed = http(
        &server,
        "GET",
        &picture_url,
        &[("Cookie", &stranger.cookie)],
        b"",
    )
    .await;
    assert_eq!(allowed.status, 200);
    assert_eq!(allowed.body, PNG);
    // A change, then the file.
    let first = list[0]["id"].as_str().unwrap();
    let changed = rpc_as(
        &server,
        admin,
        "op.apply",
        json!({ "doc": doc, "op_id": "op-word-up-0000000001", "base_seq": 0,
            "op": { "type": "text", "block": first, "edits": [{ "at": 0, "del": 0, "ins": "\u{1F600}New " }] } }),
    )
    .await;
    ok(&changed);
    let file = http(
        &server,
        "GET",
        &format!("/api/docs/{doc}/download"),
        &[("Cookie", &admin.cookie)],
        b"",
    )
    .await;
    assert_eq!(file.status, 200, "{}", String::from_utf8_lossy(&file.body));
    let doc_back = docx::read(file.body.clone()).unwrap();
    assert_eq!(
        doc_back.paragraph(&Path::body(0)).unwrap().text(),
        "\u{1F600}New Report"
    );
    assert_eq!(doc_back.comments.len(), 1);
    assert!(doc_back.body.blocks.iter().any(|b| b.as_table().is_some()));
    // The wrong kind of op is refused.
    let wrong = rpc_as(
        &server,
        admin,
        "op.apply",
        json!({ "doc": doc, "op_id": "op-word-up-0000000002", "base_seq": 1,
            "op": { "type": "edit", "edits": [{ "at": 0, "del": 0, "ins": "x" }] } }),
    )
    .await;
    assert!(wrong.get("error").is_some(), "{wrong}");
}

#[tokio::test]
async fn two_connections_typing_in_one_paragraph_end_with_the_same_text() {
    let server = server().await;
    let owner = &server.admin;
    let friend = make_user(&server, "wfriend").await;
    let made = rpc_as(
        &server,
        owner,
        "doc.create",
        json!({ "title": "Shared", "kind": "writer" }),
    )
    .await;
    let doc = ok(&made)["doc"]["id"].as_str().unwrap().to_owned();
    ok(&rpc_as(
        &server,
        owner,
        "share.add",
        json!({ "doc": doc, "username": "wfriend", "role": "edit" }),
    )
    .await);
    let first = rpc_as(
        &server,
        owner,
        "op.apply",
        json!({ "doc": doc, "op_id": "op-word-seed-0000001", "base_seq": 0,
            "op": { "type": "text", "block": "b1", "edits": [{ "at": 0, "del": 0, "ins": "hello world" }] } }),
    )
    .await;
    ok(&first);
    let mut a = Client::connect(&server, owner).await;
    a.hello().await;
    let joined = a.ok("session.join", json!({ "doc": doc })).await;
    assert_eq!(joined["doc"]["kind"], "writer");
    let mut b = Client::connect(&server, &friend).await;
    b.hello().await;
    b.ok("session.join", json!({ "doc": doc })).await;
    let ia = a
        .send(
            "op.apply",
            json!({ "doc": doc, "op_id": "op-word-a-00000000001", "base_seq": 1,
                "op": { "type": "text", "block": "b1", "edits": [{ "at": 5, "del": 0, "ins": "\u{1F600}" }] } }),
        )
        .await;
    let ib = b
        .send(
            "op.apply",
            json!({ "doc": doc, "op_id": "op-word-b-00000000001", "base_seq": 1,
                "op": { "type": "text", "block": "b1", "edits": [{ "at": 5, "del": 0, "ins": "\u{4E2D}" }] } }),
        )
        .await;
    for (client, id) in [(&mut a, ia), (&mut b, ib)] {
        loop {
            let m = client.read().await;
            if m.get("id") == Some(&json!(id)) {
                assert!(m.get("error").is_none(), "{m}");
                break;
            }
            client.notes.push(m);
        }
    }
    let mut seen = Vec::new();
    for client in [&mut a, &mut b] {
        let mut one = Vec::new();
        for _ in 0..2 {
            let note = client.note("op.applied").await;
            assert!(note["params"]["patch"]["blocks"].is_array(), "{note}");
            one.push((
                note["params"]["seq"].clone(),
                note["params"]["op"].clone(),
                note["params"]["patch"].clone(),
            ));
        }
        seen.push(one);
    }
    assert_eq!(seen[0], seen[1]);
    let read = a.ok("writer.blocks", json!({ "doc": doc })).await;
    let text: String = read["blocks"][0]["spans"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["t"].as_str().unwrap())
        .collect();
    assert!(
        text == "hello\u{1F600}\u{4E2D} world" || text == "hello\u{4E2D}\u{1F600} world",
        "{text}"
    );
    // Presence in the shape of the kind.
    a.ok("session.presence", json!({ "cursor": { "anchor": { "block": "b1", "at": 1 }, "head": { "block": "b1", "at": 3 }, "seq": 3 } })).await;
    let note = b.note("presence.changed").await;
    assert_eq!(
        note["params"]["presence"]["cursor"]["anchor"],
        json!({ "block": "b1", "at": 1 })
    );
    let bad: Value = a
        .call("session.presence", json!({ "cursor": { "anchor": { "block": "nope", "at": 1 }, "head": { "block": "b1", "at": 3 }, "seq": 3 } }))
        .await;
    // A place that is not there is not passed on (and is no error).
    assert!(bad.get("error").is_none(), "{bad}");
}

#[tokio::test]
async fn a_version_is_taken_every_three_hundred_changes_and_when_the_room_goes_quiet() {
    let hub = hub();
    let doc = new_doc(&hub, None).await;
    let me = caller(1);
    for n in 0..301u64 {
        hub.apply(&doc, &me, &op_id(n), n, type_at("b1", n, 0, "a"))
            .await
            .unwrap();
    }
    let versions = hub.versions(&doc).await.unwrap();
    assert!(versions.iter().any(|v| v.seq == 300), "{versions:?}");
    drop_the_room(&hub).await;
    let versions = hub.versions(&doc).await.unwrap();
    assert!(versions.iter().any(|v| v.seq == 301), "{versions:?}");
    // The version is a .docx.
    let file = hub.download_version(&doc, &versions[0].id).await.unwrap();
    assert!(docx::read(file.bytes).is_ok());
}
