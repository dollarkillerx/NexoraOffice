//! A token lasts as long as the one who made it may do what it does.

mod common;

use common::*;
use serde_json::json;

async fn reads(w: &World, secret: &str) -> String {
    error_class(
        &rpc_token(
            &w.server,
            secret,
            "workbook.info",
            json!({ "workbook": w.wb }),
        )
        .await,
    )
}

async fn make(w: &World, who: &Login, scope: &str) -> String {
    let made = rpc_as(
        &w.server,
        who,
        "token.create",
        json!({ "workbook": w.wb, "name": "Mine", "scope": scope }),
    )
    .await;
    ok(&made)["secret"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn a_token_stops_when_its_maker_loses_the_role_it_needs() {
    let w = world().await;
    let s = &w.server;
    let secret = make(&w, &w.editor, "edit").await;
    assert_eq!(reads(&w, &secret).await, "ok");
    let write = |id: &'static str| {
        let (s, wb, secret) = (&w.server, w.wb.clone(), secret.clone());
        async move {
            error_class(&rpc_token(s, &secret, "op.apply", json!({ "workbook": wb, "op_id": id, "base_seq": 0,
                "op": { "type": "set_cells", "sheet": 1, "cells": [{ "r": 8, "c": 8, "input": "t" }] } })).await)
        }
    };
    assert!(matches!(
        write("op-token-0000000011").await.as_str(),
        "ok" | "conflict"
    ));
    let read_only = make(&w, &w.editor, "read").await;
    // Lowered to view: an edit token is more than its maker may now do, so
    // it is not honoured; a read token is not more.
    ok(&rpc_as(
        s,
        &w.owner,
        "share.add",
        json!({ "workbook": w.wb, "username": "eddie", "role": "view" }),
    )
    .await);
    assert_eq!(reads(&w, &secret).await, "unauthorized");
    assert_eq!(write("op-token-0000000012").await, "unauthorized");
    assert_eq!(reads(&w, &read_only).await, "ok");
    // Raised again: it works again, as nothing was written down about it.
    ok(&rpc_as(
        s,
        &w.owner,
        "share.add",
        json!({ "workbook": w.wb, "username": "eddie", "role": "edit" }),
    )
    .await);
    assert!(matches!(
        write("op-token-0000000013").await.as_str(),
        "ok" | "conflict"
    ));
    // Removed: gone.
    ok(&rpc_as(
        s,
        &w.owner,
        "share.remove",
        json!({ "workbook": w.wb, "account": w.editor.account }),
    )
    .await);
    assert_eq!(reads(&w, &secret).await, "unauthorized");
    // Added again: it lives again.
    ok(&rpc_as(
        s,
        &w.owner,
        "share.add",
        json!({ "workbook": w.wb, "username": "eddie", "role": "edit" }),
    )
    .await);
    assert_eq!(reads(&w, &secret).await, "ok");
    // Disabled: gone.
    ok(&rpc_as(
        s,
        &s.admin,
        "account.update",
        json!({ "account": w.editor.account, "disabled": true }),
    )
    .await);
    assert_eq!(reads(&w, &secret).await, "unauthorized");
}

#[tokio::test]
async fn editors_manage_only_their_own_tokens_and_the_owner_all() {
    let w = world().await;
    let s = &w.server;
    make(&w, &w.editor, "read").await;
    let mine = rpc_as(s, &w.editor, "token.list", json!({ "workbook": w.wb })).await;
    let tokens = ok(&mine)["tokens"].as_array().unwrap().clone();
    assert_eq!(tokens.len(), 1);
    assert_eq!(tokens[0]["by"], "eddie");
    let all = rpc_as(s, &w.owner, "token.list", json!({ "workbook": w.wb })).await;
    assert_eq!(ok(&all)["tokens"].as_array().unwrap().len(), 4);
    let id = tokens[0]["id"].as_str().unwrap();
    // Someone else's is not theirs to revoke.
    let other = rpc_as(
        s,
        &w.editor,
        "token.revoke",
        json!({ "workbook": w.wb, "token": w.spare_token }),
    )
    .await;
    assert_eq!(error_class(&other), "not_found");
    ok(&rpc_as(
        s,
        &w.editor,
        "token.revoke",
        json!({ "workbook": w.wb, "token": id }),
    )
    .await);
    ok(&rpc_as(
        s,
        &w.owner,
        "token.revoke",
        json!({ "workbook": w.wb, "token": w.spare_token }),
    )
    .await);
}

#[tokio::test]
async fn a_token_that_has_no_maker_follows_the_owner_of_the_workbook() {
    let w = world().await;
    // An old token, from before there were accounts.
    let secret = "ast_oldtokenwithoutamaker0123456789";
    let row = aster_web::store::TokenRow {
        id: "t_old".into(),
        workbook: w.wb.clone(),
        name: "Old".into(),
        scope: aster_web::protocol::Scope::Read,
        maker: None,
        hash: aster_web::ids::secret_hash(secret),
        created_at: 1,
        last_used_at: None,
        calls: 0,
        revoked: false,
    };
    w.server.hub.store.create_token(&row).await.unwrap();
    assert_eq!(reads(&w, secret).await, "ok");
    ok(&rpc_as(
        &w.server,
        &w.server.admin,
        "account.update",
        json!({ "account": w.owner.account, "disabled": true }),
    )
    .await);
    assert_eq!(reads(&w, secret).await, "unauthorized");
    // And on a workbook nobody owns it is not honoured at all.
    let ownerless = w
        .server
        .hub
        .create_workbook(None, Some("Nobody".into()), None)
        .await
        .unwrap();
    let row = aster_web::store::TokenRow {
        id: "t_old2".into(),
        workbook: ownerless.id.clone(),
        hash: aster_web::ids::secret_hash("ast_ownerlessold0123456789abcdef"),
        ..row
    };
    w.server.hub.store.create_token(&row).await.unwrap();
    let answer = rpc_token(
        &w.server,
        "ast_ownerlessold0123456789abcdef",
        "workbook.info",
        json!({ "workbook": ownerless.id }),
    )
    .await;
    assert_eq!(error_class(&answer), "unauthorized");
}
