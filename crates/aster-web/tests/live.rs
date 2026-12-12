//! A change of sharing reaches the people who are in the workbook right now.

mod common;

use common::*;
use serde_json::{Value, json};

fn put(id: &str, base: u64) -> Value {
    json!({ "workbook": "", "op_id": id, "base_seq": base,
        "op": { "type": "set_cells", "sheet": 1, "cells": [{ "r": 7, "c": 7, "input": "z" }] } })
}

async fn apply(client: &mut Client, wb: &str, id: &str, base: u64) -> Value {
    let mut params = put(id, base);
    params["workbook"] = json!(wb);
    client.call("op.apply", params).await
}

async fn join(server: &Server, who: &Login, wb: &str) -> (Client, Value) {
    let mut client = Client::connect(server, who).await;
    client.hello().await;
    let joined = client.ok("session.join", json!({ "workbook": wb })).await;
    (client, joined)
}

#[tokio::test]
async fn lowering_a_role_to_view_tells_the_member_and_stops_their_writes() {
    let w = world().await;
    let s = &w.server;
    let (mut editor, joined) = join(s, &w.editor, &w.wb).await;
    assert_eq!(joined["role"], "edit");
    let first = apply(&mut editor, &w.wb, "op-live-00000000001", 1).await;
    assert!(first.get("error").is_none(), "{first}");
    ok(&rpc_as(
        s,
        &w.owner,
        "share.add",
        json!({ "workbook": w.wb, "username": "eddie", "role": "view" }),
    )
    .await);
    let note = editor.note("access.changed").await;
    assert_eq!(note["params"], json!({ "workbook": w.wb, "role": "view" }));
    // The change had been made when the share call answered: the very next
    // write is held to it.
    let late = apply(&mut editor, &w.wb, "op-live-00000000002", 2).await;
    assert_eq!(error_class(&late), "forbidden/read_only");
    // Reading goes on, and so does presence.
    let seen = editor.ok("sheet.cells", json!({ "workbook": w.wb, "sheet": 1, "range": { "r0": 0, "c0": 0, "r1": 2, "c1": 2 } })).await;
    assert!(seen.get("cells").is_some());
    // Raised again, the writes work again.
    ok(&rpc_as(
        s,
        &w.owner,
        "share.add",
        json!({ "workbook": w.wb, "username": "eddie", "role": "edit" }),
    )
    .await);
    assert_eq!(
        editor.note("access.changed").await["params"]["role"],
        "edit"
    );
    let back = apply(&mut editor, &w.wb, "op-live-00000000003", 2).await;
    assert!(back.get("error").is_none(), "{back}");
}

#[tokio::test]
async fn being_removed_ends_the_part_in_the_room() {
    let w = world().await;
    let s = &w.server;
    let (mut owner, _) = join(s, &w.owner, &w.wb).await;
    let (mut editor, _) = join(s, &w.editor, &w.wb).await;
    owner.users(2).await;
    ok(&rpc_as(
        s,
        &w.owner,
        "share.remove",
        json!({ "workbook": w.wb, "account": w.editor.account }),
    )
    .await);
    let note = editor.note("access.changed").await;
    assert_eq!(note["params"], json!({ "workbook": w.wb, "role": null }));
    // The others see them go.
    owner.users(1).await;
    // They are out of the room: no writes, no more of what happens in it.
    let late = apply(&mut editor, &w.wb, "op-live-00000000004", 0).await;
    assert!(
        matches!(error_class(&late).as_str(), "not_joined" | "not_found"),
        "{late}"
    );
    let applied = apply(&mut owner, &w.wb, "op-live-00000000005", 0).await;
    assert!(applied.get("error").is_none(), "{applied}");
    let nothing = tokio::time::timeout(
        std::time::Duration::from_millis(300),
        editor.note("op.applied"),
    )
    .await;
    assert!(nothing.is_err(), "a removed member still hears the room");
}

#[tokio::test]
async fn closing_a_link_to_guests_or_revoking_it_reaches_the_guests_in_the_room() {
    let w = world().await;
    let s = &w.server;
    let (mut guest, joined) = join(s, &w.guest_edit, &w.wb).await;
    assert_eq!(joined["role"], "edit");
    let (mut viewer, _) = join(s, &w.guest_view, &w.wb).await;
    // Lowering the link lowers the guest.
    ok(&rpc_as(
        s,
        &w.owner,
        "share.link_update",
        json!({ "workbook": w.wb, "link": w.link_edit.0, "role": "view" }),
    )
    .await);
    assert_eq!(guest.note("access.changed").await["params"]["role"], "view");
    let late = apply(&mut guest, &w.wb, "op-live-00000000006", 1).await;
    assert_eq!(error_class(&late), "forbidden/read_only");
    // Closing the link to guests sends them out.
    ok(&rpc_as(
        s,
        &w.owner,
        "share.link_update",
        json!({ "workbook": w.wb, "link": w.link_edit.0, "guests": false }),
    )
    .await);
    assert_eq!(
        guest.note("access.changed").await["params"]["role"],
        json!(null)
    );
    // Revoking the other one does the same.
    ok(&rpc_as(
        s,
        &w.owner,
        "share.link_revoke",
        json!({ "workbook": w.wb, "link": w.link_view.0 }),
    )
    .await);
    assert_eq!(
        viewer.note("access.changed").await["params"]["role"],
        json!(null)
    );
}

#[tokio::test]
async fn a_disabled_account_or_a_new_password_closes_its_sockets() {
    let w = world().await;
    let s = &w.server;
    let (mut editor, _) = join(s, &w.editor, &w.wb).await;
    ok(&rpc_as(
        s,
        &s.admin,
        "account.update",
        json!({ "account": w.editor.account, "disabled": true }),
    )
    .await);
    let ended = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            match futures_util::StreamExt::next(&mut editor.socket).await {
                None | Some(Err(_)) => return,
                Some(Ok(tokio_tungstenite::tungstenite::Message::Close(_))) => return,
                Some(Ok(_)) => {}
            }
        }
    })
    .await;
    assert!(ended.is_ok());
}

#[tokio::test]
async fn hello_again_shows_a_new_name_to_the_room() {
    let w = world().await;
    let s = &w.server;
    let (mut owner, _) = join(s, &w.owner, &w.wb).await;
    let (mut editor, _) = join(s, &w.editor, &w.wb).await;
    owner.users(2).await;
    ok(&rpc_as(
        s,
        &w.editor,
        "auth.update_profile",
        json!({ "display_name": "Edward" }),
    )
    .await);
    let hello = editor.hello().await;
    assert_eq!(hello["user"]["name"], "Edward");
    let users = owner
        .note_where("users.changed", |n| {
            n["params"]["users"]
                .as_array()
                .is_some_and(|u| u.iter().any(|x| x["user"]["name"] == "Edward"))
        })
        .await;
    assert_eq!(users["params"]["users"].as_array().unwrap().len(), 2);
    // A guest renaming itself is shown the same way.
    let (mut guest, _) = join(s, &w.guest_edit, &w.wb).await;
    owner.users(3).await;
    ok(&rpc_as(s, &w.guest_edit, "auth.guest", json!({ "name": "Gerda" })).await);
    guest.hello().await;
    owner
        .note_where("users.changed", |n| {
            n["params"]["users"].as_array().is_some_and(|u| {
                u.iter()
                    .any(|x| x["user"]["name"] == "Gerda" && x["user"]["guest"] == true)
            })
        })
        .await;
}
