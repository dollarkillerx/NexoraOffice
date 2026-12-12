//! Sharing: members by name, links, guests, and what each of them keeps or
//! loses when the owner changes their mind.

mod common;

use common::*;
use serde_json::{Value, json};

async fn list(w: &World) -> Value {
    ok(&rpc_as(
        &w.server,
        &w.owner,
        "share.list",
        json!({ "workbook": w.wb }),
    )
    .await)
    .clone()
}

fn member<'a>(list: &'a Value, username: &str) -> Option<&'a Value> {
    list["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["username"] == username)
}

fn link<'a>(list: &'a Value, id: &str) -> &'a Value {
    list["links"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["id"] == id)
        .unwrap()
}

async fn can_read(w: &World, who: &Login) -> bool {
    rpc_as(&w.server, who, "workbook.info", json!({ "workbook": w.wb }))
        .await
        .get("result")
        .is_some()
}

async fn can_write(w: &World, who: &Login, id: &str) -> String {
    let answer = rpc_as(
        &w.server,
        who,
        "op.apply",
        json!({ "workbook": w.wb, "op_id": id, "base_seq": 0,
        "op": { "type": "set_cells", "sheet": 1, "cells": [{ "r": 9, "c": 9, "input": "w" }] } }),
    )
    .await;
    match error_class(&answer).as_str() {
        "conflict" | "ok" => "ok".to_owned(),
        other => other.to_owned(),
    }
}

#[tokio::test]
async fn the_owner_shares_by_name_and_changes_or_ends_it() {
    let w = world().await;
    let s = &w.server;
    let shown = list(&w).await;
    assert_eq!(
        shown["owner"],
        json!({ "username": "olive", "display_name": "olive" })
    );
    assert_eq!(member(&shown, "eddie").unwrap()["role"], "edit");
    assert_eq!(member(&shown, "vera").unwrap()["via_link"], json!(null));
    assert_eq!(member(&shown, "lena").unwrap()["via_link"], w.link_edit.0);
    // The name is looked up without regard to case; roles change in place.
    let up = rpc_as(
        s,
        &w.owner,
        "share.add",
        json!({ "workbook": w.wb, "username": "VERA", "role": "edit" }),
    )
    .await;
    assert_eq!(ok(&up)["member"]["role"], "edit");
    assert_eq!(can_write(&w, &w.viewer, "op-share-0000000001").await, "ok");
    let down = rpc_as(
        s,
        &w.owner,
        "share.add",
        json!({ "workbook": w.wb, "username": "vera", "role": "view" }),
    )
    .await;
    assert_eq!(ok(&down)["member"]["role"], "view");
    assert_eq!(
        can_write(&w, &w.viewer, "op-share-0000000002").await,
        "forbidden/read_only"
    );
    // Refusals.
    let missing = rpc_as(
        s,
        &w.owner,
        "share.add",
        json!({ "workbook": w.wb, "username": "nobody", "role": "view" }),
    )
    .await;
    assert_eq!(error_class(&missing), "not_found/no_such_account");
    let itself = rpc_as(
        s,
        &w.owner,
        "share.add",
        json!({ "workbook": w.wb, "username": "olive", "role": "view" }),
    )
    .await;
    assert_eq!(error_class(&itself), "invalid_op/is_owner");
    let bad = rpc_as(
        s,
        &w.owner,
        "share.add",
        json!({ "workbook": w.wb, "username": "sam", "role": "owner" }),
    )
    .await;
    assert_eq!(bad["error"]["code"], -32602);
    ok(&rpc_as(
        s,
        &s.admin,
        "account.update",
        json!({ "account": w.spare.account, "disabled": true }),
    )
    .await);
    let off = rpc_as(
        s,
        &w.owner,
        "share.add",
        json!({ "workbook": w.wb, "username": "sam", "role": "view" }),
    )
    .await;
    assert_eq!(error_class(&off), "not_found/no_such_account");
    // Removing ends the access at once, and removing twice is not found.
    assert!(can_read(&w, &w.editor).await);
    ok(&rpc_as(
        s,
        &w.owner,
        "share.remove",
        json!({ "workbook": w.wb, "account": w.editor.account }),
    )
    .await);
    assert!(!can_read(&w, &w.editor).await);
    let again = rpc_as(
        s,
        &w.owner,
        "share.remove",
        json!({ "workbook": w.wb, "account": w.editor.account }),
    )
    .await;
    assert_eq!(error_class(&again), "not_found");
    assert!(member(&list(&w).await, "eddie").is_none());
}

#[tokio::test]
async fn links_are_made_changed_and_revoked_by_the_owner() {
    let w = world().await;
    let s = &w.server;
    let shown = list(&w).await;
    let edit = link(&shown, &w.link_edit.0);
    assert_eq!(edit["secret"], w.link_edit.1);
    assert_eq!(edit["role"], "edit");
    assert_eq!(edit["guests"], true);
    assert!(
        edit["secret"].as_str().unwrap().len() >= 22,
        "a secret that cannot be guessed"
    );
    // Lowering a link lowers those who came through it, members and guests
    // alike, and does not touch those who were named.
    assert_eq!(can_write(&w, &w.linker, "op-link-00000000001").await, "ok");
    assert_eq!(
        can_write(&w, &w.guest_edit, "op-link-00000000002").await,
        "ok"
    );
    let lowered = rpc_as(
        s,
        &w.owner,
        "share.link_update",
        json!({ "workbook": w.wb, "link": w.link_edit.0, "role": "view" }),
    )
    .await;
    assert_eq!(ok(&lowered)["link"]["role"], "view");
    assert_eq!(
        can_write(&w, &w.linker, "op-link-00000000003").await,
        "forbidden/read_only"
    );
    assert_eq!(
        can_write(&w, &w.guest_edit, "op-link-00000000004").await,
        "forbidden/read_only"
    );
    assert_eq!(can_write(&w, &w.editor, "op-link-00000000005").await, "ok");
    // Nothing to change is refused; so is a link of another workbook.
    let unknown = rpc_as(
        s,
        &w.owner,
        "share.link_update",
        json!({ "workbook": w.wb, "link": "l_unknown", "role": "view" }),
    )
    .await;
    assert_eq!(error_class(&unknown), "not_found");
    let other = ok(&rpc_as(s, &w.stranger, "workbook.create", json!({})).await)["workbook"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let cross = rpc_as(
        s,
        &w.stranger,
        "share.link_update",
        json!({ "workbook": other, "link": w.link_edit.0, "role": "edit" }),
    )
    .await;
    assert_eq!(error_class(&cross), "not_found");
    let cross = rpc_as(
        s,
        &w.stranger,
        "share.link_revoke",
        json!({ "workbook": other, "link": w.link_edit.0 }),
    )
    .await;
    assert_eq!(error_class(&cross), "not_found");
    // Revoking: those who came through it lose their way in, people named
    // keep theirs, and the link itself is gone.
    ok(&rpc_as(
        s,
        &w.owner,
        "share.link_revoke",
        json!({ "workbook": w.wb, "link": w.link_view.0 }),
    )
    .await);
    assert!(!can_read(&w, &w.guest_view).await);
    let peek = rpc(s, &[], "share.peek", json!({ "secret": w.link_view.1 })).await;
    assert_eq!(error_class(&peek), "not_found");
    let open = rpc_as(
        s,
        &w.stranger,
        "share.open",
        json!({ "secret": w.link_view.1 }),
    )
    .await;
    assert_eq!(error_class(&open), "not_found");
    ok(&rpc_as(
        s,
        &w.owner,
        "share.link_revoke",
        json!({ "workbook": w.wb, "link": w.link_edit.0 }),
    )
    .await);
    assert!(!can_read(&w, &w.linker).await);
    assert!(!can_read(&w, &w.guest_edit).await);
    assert!(can_read(&w, &w.editor).await && can_read(&w, &w.viewer).await);
    assert!(member(&list(&w).await, "lena").is_none());
}

#[tokio::test]
async fn a_member_promoted_by_name_keeps_the_workbook_when_the_link_goes() {
    let w = world().await;
    let s = &w.server;
    ok(&rpc_as(
        s,
        &w.owner,
        "share.add",
        json!({ "workbook": w.wb, "username": "lena", "role": "edit" }),
    )
    .await);
    assert_eq!(
        member(&list(&w).await, "lena").unwrap()["via_link"],
        json!(null)
    );
    ok(&rpc_as(
        s,
        &w.owner,
        "share.link_revoke",
        json!({ "workbook": w.wb, "link": w.link_edit.0 }),
    )
    .await);
    assert!(can_read(&w, &w.linker).await);
    assert_eq!(can_write(&w, &w.linker, "op-keep-000000000001").await, "ok");
}

#[tokio::test]
async fn opening_a_link_never_lowers_a_role_and_counts_arrivals_only() {
    let w = world().await;
    let s = &w.server;
    async fn count(w: &World, id: &str) -> u64 {
        link(&list(w).await, id)["opens"].as_u64().unwrap()
    }
    // The setup of the world: one account and one guest came by the edit
    // link, one guest by the view link.
    assert_eq!(count(&w, &w.link_edit.0).await, 2);
    assert_eq!(count(&w, &w.link_view.0).await, 1);
    // The editor opens the view link: nothing changes, nothing is counted.
    let opened = rpc_as(
        s,
        &w.editor,
        "share.open",
        json!({ "secret": w.link_view.1 }),
    )
    .await;
    assert_eq!(ok(&opened)["workbook"]["role"], "edit");
    assert_eq!(member(&list(&w).await, "eddie").unwrap()["role"], "edit");
    assert_eq!(count(&w, &w.link_view.0).await, 1);
    // The viewer was added by name: no link changes that, and nothing is
    // counted.
    let opened = rpc_as(
        s,
        &w.viewer,
        "share.open",
        json!({ "secret": w.link_edit.1 }),
    )
    .await;
    assert_eq!(ok(&opened)["workbook"]["role"], "view");
    assert_eq!(count(&w, &w.link_edit.0).await, 2);
    // Someone with no role takes the link, counted once.
    let opened = rpc_as(
        s,
        &w.stranger,
        "share.open",
        json!({ "secret": w.link_edit.1 }),
    )
    .await;
    assert_eq!(ok(&opened)["workbook"]["role"], "edit");
    assert_eq!(count(&w, &w.link_edit.0).await, 3);
    let again = rpc_as(
        s,
        &w.stranger,
        "share.open",
        json!({ "secret": w.link_edit.1 }),
    )
    .await;
    assert_eq!(ok(&again)["workbook"]["role"], "edit");
    assert_eq!(count(&w, &w.link_edit.0).await, 3);
    // The owner opening any link stays the owner.
    let own = rpc_as(
        s,
        &w.owner,
        "share.open",
        json!({ "secret": w.link_view.1 }),
    )
    .await;
    assert_eq!(ok(&own)["workbook"]["role"], "owner");
    // A guest that has the link: `share.open` answers the workbook and
    // changes and counts nothing, over HTTP as well.
    let guest = rpc_as(
        s,
        &w.guest_view,
        "share.open",
        json!({ "secret": w.link_view.1 }),
    )
    .await;
    assert_eq!(ok(&guest)["workbook"]["id"], w.wb);
    assert_eq!(ok(&guest)["workbook"]["role"], "view");
    assert_eq!(count(&w, &w.link_view.0).await, 1);
    // A new guest: `auth.guest` counts, the `share.open` after it does not.
    let fresh = become_guest(s, "Fresh", &w.link_view.1).await;
    assert_eq!(count(&w, &w.link_view.0).await, 2);
    let after = rpc_as(s, &fresh, "share.open", json!({ "secret": w.link_view.1 })).await;
    assert_eq!(ok(&after)["workbook"]["role"], "view");
    assert_eq!(count(&w, &w.link_view.0).await, 2);
    // A guest takes a second link by `auth.guest` with a secret.
    let more = rpc_as(
        s,
        &fresh,
        "auth.guest",
        json!({ "name": "Fresh", "secret": w.link_edit.1 }),
    )
    .await;
    assert!(more.get("result").is_some(), "{more}");
    assert_eq!(count(&w, &w.link_edit.0).await, 4);
    assert_eq!(can_write(&w, &fresh, "op-fresh-0000000001").await, "ok");
}

#[tokio::test]
async fn guests_need_a_link_that_takes_them_and_a_name() {
    let w = world().await;
    let s = &w.server;
    // Closed to guests: no guest gets in, and says why; the peek tells it
    // is for people with an account, and hides the title.
    let closed = ok(&rpc_as(
        s,
        &w.owner,
        "share.link_create",
        json!({ "workbook": w.wb, "role": "view", "guests": false }),
    )
    .await)["link"]
        .clone();
    let secret = closed["secret"].as_str().unwrap();
    let answer = rpc(
        s,
        &[],
        "auth.guest",
        json!({ "name": "G", "secret": secret }),
    )
    .await;
    assert_eq!(error_class(&answer), "forbidden/sign_in_required");
    let peek = rpc(s, &[], "share.peek", json!({ "secret": secret })).await;
    assert_eq!(
        ok(&peek),
        &json!({ "role": "view", "guests": false, "title": null })
    );
    // Open to guests: the title shows.
    let peek = rpc(s, &[], "share.peek", json!({ "secret": w.link_view.1 })).await;
    assert_eq!(
        ok(&peek),
        &json!({ "role": "view", "guests": true, "title": "World" })
    );
    let unknown = rpc(s, &[], "share.peek", json!({ "secret": "nothing-like-it" })).await;
    assert_eq!(error_class(&unknown), "not_found");
    // An account may open the closed link.
    let opened = rpc_as(s, &w.stranger, "share.open", json!({ "secret": secret })).await;
    assert_eq!(ok(&opened)["workbook"]["role"], "view");
    // No secret and no session: invalid parameters. A bad name too.
    let none = rpc(s, &[], "auth.guest", json!({ "name": "G" })).await;
    assert_eq!(none["error"]["code"], -32602);
    let nameless = rpc(
        s,
        &[],
        "auth.guest",
        json!({ "name": "  ", "secret": w.link_view.1 }),
    )
    .await;
    assert_eq!(error_class(&nameless), "invalid_op/bad_name");
    // An account does not become a guest, and says nothing more.
    let account = rpc_as(
        s,
        &w.stranger,
        "auth.guest",
        json!({ "name": "G", "secret": w.link_view.1 }),
    )
    .await;
    assert_eq!(error_class(&account), "forbidden");
    assert!(account["error"]["data"].get("reason").is_none());
    // A guest sees what it is, and may change its name.
    let me = rpc_as(s, &w.guest_view, "auth.me", json!({})).await;
    assert_eq!(ok(&me)["account"], json!(null));
    assert_eq!(ok(&me)["guest"]["name"], "Guest V");
    let renamed = rpc_as(s, &w.guest_view, "auth.guest", json!({ "name": "Gert" })).await;
    assert_eq!(ok(&renamed)["guest"]["name"], "Gert");
    // A guest is not an account: no list of workbooks beyond its own, none
    // of the account methods.
    let listed = rpc_as(s, &w.guest_view, "workbook.list", json!({})).await;
    assert_eq!(error_class(&listed), "ok");
    assert_eq!(ok(&listed)["workbooks"].as_array().unwrap().len(), 1);
    assert_eq!(ok(&listed)["workbooks"][0]["role"], "view");
    for method in ["account.list", "auth.change_password"] {
        let answer = rpc_as(
            s,
            &w.guest_view,
            method,
            json!({ "old_password": "x", "new_password": "y" }),
        )
        .await;
        assert_ne!(error_class(&answer), "ok", "{method}");
    }
    // A guest that came in is out when the link is closed to guests.
    assert!(!can_read(&w, &w.guest_closed).await);
}

#[tokio::test]
async fn the_list_of_workbooks_is_each_callers_own() {
    let w = world().await;
    let s = &w.server;
    let ids = |answer: &Value| -> Vec<(String, String)> {
        ok(answer)["workbooks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| {
                (
                    b["id"].as_str().unwrap().to_owned(),
                    b["role"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    };
    let mine = |role: &str| vec![(w.wb.clone(), role.to_owned())];
    assert_eq!(
        ids(&rpc_as(s, &w.owner, "workbook.list", json!({})).await),
        mine("owner")
    );
    assert_eq!(
        ids(&rpc_as(s, &w.editor, "workbook.list", json!({})).await),
        mine("edit")
    );
    assert_eq!(
        ids(&rpc_as(s, &w.viewer, "workbook.list", json!({})).await),
        mine("view")
    );
    assert_eq!(
        ids(&rpc_as(s, &w.linker, "workbook.list", json!({})).await),
        mine("edit")
    );
    assert_eq!(
        ids(&rpc_as(s, &w.guest_edit, "workbook.list", json!({})).await),
        mine("edit")
    );
    assert_eq!(
        ids(&rpc_as(s, &w.guest_view, "workbook.list", json!({})).await),
        mine("view")
    );
    assert!(ids(&rpc_as(s, &w.guest_closed, "workbook.list", json!({})).await).is_empty());
    assert!(ids(&rpc_as(s, &w.stranger, "workbook.list", json!({})).await).is_empty());
    // The owner's name is shown to those who have the workbook.
    let editor = rpc_as(s, &w.editor, "workbook.list", json!({})).await;
    assert_eq!(ok(&editor)["workbooks"][0]["owner"], "olive");
    // An administrator is not given other people's workbooks.
    assert!(ids(&rpc_as(s, &s.admin, "workbook.list", json!({})).await).is_empty());
    assert_eq!(
        error_class(&rpc_as(s, &s.admin, "workbook.info", json!({ "workbook": w.wb })).await),
        "not_found"
    );
}

#[tokio::test]
async fn share_peek_and_open_work_over_rpc_before_there_is_a_socket() {
    let w = world().await;
    let s = &w.server;
    // Peek needs no session; open needs one.
    let peek = rpc(s, &[], "share.peek", json!({ "secret": w.link_edit.1 })).await;
    assert_eq!(ok(&peek)["role"], "edit");
    let open = rpc(s, &[], "share.open", json!({ "secret": w.link_edit.1 })).await;
    assert_eq!(error_class(&open), "unauthorized");
    // An AI token does neither of the account's things.
    let token = rpc_token(
        s,
        &w.edit_token,
        "share.open",
        json!({ "secret": w.link_edit.1 }),
    )
    .await;
    assert_eq!(error_class(&token), "forbidden/account_only");
}

#[tokio::test]
async fn a_member_by_name_is_left_alone_by_links_and_one_by_link_takes_a_higher_link() {
    let w = world().await;
    let s = &w.server;
    // A viewer by name opening an edit link stays a viewer by name, and
    // keeps the workbook when the link is revoked.
    let opened = rpc_as(
        s,
        &w.viewer,
        "share.open",
        json!({ "secret": w.link_edit.1 }),
    )
    .await;
    assert_eq!(ok(&opened)["workbook"]["role"], "view");
    let shown = list(&w).await;
    assert_eq!(member(&shown, "vera").unwrap()["via_link"], json!(null));
    ok(&rpc_as(
        s,
        &w.owner,
        "share.link_revoke",
        json!({ "workbook": w.wb, "link": w.link_edit.0 }),
    )
    .await);
    assert!(can_read(&w, &w.viewer).await);
    assert_eq!(
        can_write(&w, &w.viewer, "op-name-00000000001").await,
        "forbidden/read_only"
    );
    // A member through a view link opening an edit link takes the edit
    // link; revoking it removes them.
    let view = ok(&rpc_as(
        s,
        &w.owner,
        "share.link_create",
        json!({ "workbook": w.wb, "role": "view", "guests": true }),
    )
    .await)["link"]
        .clone();
    let edit = ok(&rpc_as(
        s,
        &w.owner,
        "share.link_create",
        json!({ "workbook": w.wb, "role": "edit", "guests": true }),
    )
    .await)["link"]
        .clone();
    ok(&rpc_as(
        s,
        &w.stranger,
        "share.open",
        json!({ "secret": view["secret"] }),
    )
    .await);
    assert_eq!(
        member(&list(&w).await, "stan").unwrap()["via_link"],
        view["id"]
    );
    let up = rpc_as(
        s,
        &w.stranger,
        "share.open",
        json!({ "secret": edit["secret"] }),
    )
    .await;
    assert_eq!(ok(&up)["workbook"]["role"], "edit");
    assert_eq!(
        member(&list(&w).await, "stan").unwrap()["via_link"],
        edit["id"]
    );
    ok(&rpc_as(
        s,
        &w.owner,
        "share.link_revoke",
        json!({ "workbook": w.wb, "link": edit["id"] }),
    )
    .await);
    assert!(!can_read(&w, &w.stranger).await);
}
