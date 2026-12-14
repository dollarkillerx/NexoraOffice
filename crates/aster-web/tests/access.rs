//! What every caller may do with a document, method by method, for a sheet,
//! a Markdown document, a Word document and a presentation.
//!
//! The table below is written by hand from `api/protocol.md` (section 4,
//! "Sharing"); it is the main thing to review in this batch. A method that
//! takes a document and is missing from it fails the test. A method that is
//! not for the document's kind answers `wrong_kind` once the caller is let
//! through, which counts as passing here: that is the gate this table is
//! about, and `tests/kinds.rs` checks the kinds.

mod common;

use aster_web::rpc::{METHODS, Needs};
use common::*;
use serde_json::{Value, json};

// What an answer can be.
const OK: &str = "ok";
const NF: &str = "not_found";
const UN: &str = "unauthorized";
const RO: &str = "forbidden/read_only";
const OW: &str = "forbidden/owner_only";
const AO: &str = "forbidden/account_only";

/// The callers, in the order of the columns below.
const WHO: [&str; 11] = [
    "owner",
    "editor",
    "viewer",
    "via link",
    "guest edit",
    "guest view",
    "guest closed",
    "stranger",
    "nobody",
    "read token",
    "edit token",
];

/// Read the table like this: one line per method, one column per caller.
///
///   owner: the account that made the doc
///   editor / viewer: accounts added by name with `edit` / `view`
///   via link: an account that came through an `edit` link
///   guest edit / guest view: guests that came through an `edit` / `view` link
///   guest closed: a guest whose link was closed to guests afterwards
///   stranger: signed in, no part in the doc
///   nobody: no session, no token
///   read token / edit token: AI tokens of this doc
#[rustfmt::skip]
const TABLE: &[(&str, [&str; 11])] = &[
    //                       owner editor viewer link  g.ed  g.vw  g.cl  strng nobdy r.tok e.tok
    // Any role is enough.
    ("session.join",        [OK,   OK,    OK,    OK,   OK,   OK,   NF,   NF,   UN,   UN,   UN ]),
    ("doc.get",             [OK,   OK,    OK,    OK,   OK,   OK,   NF,   NF,   UN,   OK,   OK ]),
    ("workbook.info",       [OK,   OK,    OK,    OK,   OK,   OK,   NF,   NF,   UN,   OK,   OK ]),
    ("sheet.cells",         [OK,   OK,    OK,    OK,   OK,   OK,   NF,   NF,   UN,   OK,   OK ]),
    ("text.read",           [OK,   OK,    OK,    OK,   OK,   OK,   NF,   NF,   UN,   OK,   OK ]),
    ("writer.info",        [OK,   OK,    OK,    OK,   OK,   OK,   NF,   NF,   UN,   OK,   OK ]),
    ("writer.blocks",      [OK,   OK,    OK,    OK,   OK,   OK,   NF,   NF,   UN,   OK,   OK ]),
    ("slides.info",         [OK,   OK,    OK,    OK,   OK,   OK,   NF,   NF,   UN,   OK,   OK ]),
    ("slides.read",         [OK,   OK,    OK,    OK,   OK,   OK,   NF,   NF,   UN,   OK,   OK ]),
    ("text.changes",        [OK,   OK,    OK,    OK,   OK,   OK,   NF,   NF,   UN,   OK,   OK ]),
    ("version.list",        [OK,   OK,    OK,    OK,   OK,   OK,   NF,   NF,   UN,   OK,   OK ]),
    ("history.list",        [OK,   OK,    OK,    OK,   OK,   OK,   NF,   NF,   UN,   OK,   OK ]),
    ("GET download",        [OK,   OK,    OK,    OK,   OK,   OK,   NF,   NF,   UN,   OK,   OK ]),
    ("GET version download",[OK,   OK,    OK,    OK,   OK,   OK,   NF,   NF,   UN,   OK,   OK ]),
    // `edit` or `owner`.
    ("op.apply",            [OK,   OK,    RO,    OK,   OK,   RO,   NF,   NF,   UN,   RO,   OK ]),
    ("op.undo",             [OK,   OK,    RO,    OK,   OK,   RO,   NF,   NF,   UN,   RO,   OK ]),
    ("op.redo",             [OK,   OK,    RO,    OK,   OK,   RO,   NF,   NF,   UN,   RO,   OK ]),
    ("version.create",      [OK,   OK,    RO,    OK,   OK,   RO,   NF,   NF,   UN,   RO,   OK ]),
    // `edit` or `owner`, and not an AI token (it cannot take back what people did).
    ("doc.rename",     [OK,   OK,    RO,    OK,   OK,   RO,   NF,   NF,   UN,   AO,   AO ]),
    ("version.restore",     [OK,   OK,    RO,    OK,   OK,   RO,   NF,   NF,   UN,   AO,   AO ]),
    // `edit` or `owner`, and an account. Editors see and revoke only the
    // tokens they made themselves (the one tried here is the owner's).
    ("token.list",          [OK,   OK,    RO,    OK,   AO,   AO,   NF,   NF,   UN,   AO,   AO ]),
    ("token.create",        [OK,   OK,    RO,    OK,   AO,   AO,   NF,   NF,   UN,   AO,   AO ]),
    ("token.revoke",        [OK,   NF,    RO,    NF,   AO,   AO,   NF,   NF,   UN,   AO,   AO ]),
    // `owner`.
    ("share.list",          [OK,   OW,    OW,    OW,   OW,   OW,   NF,   NF,   UN,   OW,   OW ]),
    ("share.add",           [OK,   OW,    OW,    OW,   OW,   OW,   NF,   NF,   UN,   OW,   OW ]),
    ("share.remove",        [OK,   OW,    OW,    OW,   OW,   OW,   NF,   NF,   UN,   OW,   OW ]),
    ("share.link_create",   [OK,   OW,    OW,    OW,   OW,   OW,   NF,   NF,   UN,   OW,   OW ]),
    ("share.link_update",   [OK,   OW,    OW,    OW,   OW,   OW,   NF,   NF,   UN,   OW,   OW ]),
    ("share.link_revoke",   [OK,   OW,    OW,    OW,   OW,   OW,   NF,   NF,   UN,   OW,   OW ]),
    // An account.
    ("POST upload",         [OK,   OK,    OK,    OK,   AO,   AO,   AO,   OK,   UN,   AO,   AO ]),
];

/// How a caller shows itself on a request.
fn headers_of(world: &World, who: usize) -> Vec<(String, String)> {
    let cookie = |l: &Login| vec![("Cookie".to_owned(), l.cookie.clone())];
    match who {
        0 => cookie(&world.owner),
        1 => cookie(&world.editor),
        2 => cookie(&world.viewer),
        3 => cookie(&world.linker),
        4 => cookie(&world.guest_edit),
        5 => cookie(&world.guest_view),
        6 => cookie(&world.guest_closed),
        7 => cookie(&world.stranger),
        8 => Vec::new(),
        9 => vec![(
            "Authorization".to_owned(),
            format!("Bearer {}", world.read_token),
        )],
        _ => vec![(
            "Authorization".to_owned(),
            format!("Bearer {}", world.edit_token),
        )],
    }
}

/// Calls that did their job but had nothing to do (nothing to undo) have
/// passed the gate, which is all this table is about.
fn passed(class: String) -> String {
    if class.starts_with("invalid_op") || class == "conflict" {
        OK.to_owned()
    } else {
        class
    }
}

fn params_of(world: &World, method: &str) -> Value {
    let wb = &world.wb;
    match method {
        "doc.get" | "workbook.info" | "text.read" | "writer.info" | "writer.blocks"
        | "slides.info" | "slides.read" | "version.list" | "share.list" | "token.list"
        | "session.join" => {
            json!({ "doc": wb })
        }
        "text.changes" => json!({ "doc": wb, "after_seq": 0 }),
        "sheet.cells" => {
            json!({ "doc": wb, "sheet": 1, "range": { "r0": 0, "c0": 0, "r1": 3, "c1": 3 } })
        }
        "history.list" => json!({ "doc": wb }),
        "op.apply" if world.kind == "markdown" => {
            json!({ "doc": wb, "op_id": "op-table-0000000001",
            "base_seq": 1, "op": { "type": "edit", "edits": [{ "at": 0, "del": 0, "ins": "x" }] } })
        }
        "op.apply" if world.kind == "writer" => {
            json!({ "doc": wb, "op_id": "op-table-0000000001",
            "base_seq": 1, "op": { "type": "text", "block": "b1", "edits": [{ "at": 0, "del": 0, "ins": "x" }] } })
        }
        "op.apply" if world.kind == "slides" => {
            json!({ "doc": wb, "op_id": "op-table-0000000001",
            "base_seq": 1, "op": { "type": "add_slide", "id": 1_048_577, "after": null } })
        }
        "op.apply" => json!({ "doc": wb, "op_id": "op-table-0000000001", "base_seq": 1,
            "op": { "type": "set_cells", "sheet": 1, "cells": [{ "r": 5, "c": 5, "input": "x" }] } }),
        "op.undo" => json!({ "doc": wb, "op_id": "op-table-undo-00001" }),
        "op.redo" => json!({ "doc": wb, "op_id": "op-table-redo-00001" }),
        "version.create" => json!({ "doc": wb, "name": "Table" }),
        "version.restore" => json!({ "doc": wb, "version": world.version }),
        "doc.rename" => json!({ "doc": wb, "title": "Renamed" }),
        "token.create" => json!({ "doc": wb, "name": "Made", "scope": "read" }),
        "token.revoke" => json!({ "doc": wb, "token": world.spare_token }),
        "share.add" => json!({ "doc": wb, "username": "sam", "role": "view" }),
        "share.remove" => json!({ "doc": wb, "account": world.spare.account }),
        "share.link_create" => json!({ "doc": wb, "role": "view", "guests": false }),
        "share.link_update" => {
            json!({ "doc": wb, "link": world.link_spare.0, "role": "edit" })
        }
        "share.link_revoke" => json!({ "doc": wb, "link": world.link_spare.0 }),
        other => panic!("no parameters for {other}"),
    }
}

async fn http_class(answer: Answer) -> String {
    if answer.status == 200 {
        return OK.to_owned();
    }
    error_class(&answer.json())
}

async fn call(world: &World, who: usize, method: &str) -> String {
    let server = &world.server;
    let headers = headers_of(world, who);
    let pairs: Vec<(&str, &str)> = headers
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    match method {
        "GET download" => {
            http_class(
                http(
                    server,
                    "GET",
                    &format!("/api/docs/{}/download", world.wb),
                    &pairs,
                    b"",
                )
                .await,
            )
            .await
        }
        "GET version download" => {
            let url = format!("/api/docs/{}/versions/{}/download", world.wb, world.version);
            http_class(http(server, "GET", &url, &pairs, b"").await).await
        }
        "POST upload" => {
            http_class(http(server, "POST", "/api/docs", &pairs, &fixture::workbook()).await).await
        }
        "session.join" => {
            // Over a socket, which has the cookie and never a token.
            let cookie = pairs.iter().find(|(n, _)| *n == "Cookie").map(|(_, v)| *v);
            let mut socket = Client::open(server, cookie).await;
            let hello = socket.call("session.hello", json!({})).await;
            if hello.get("error").is_some() {
                return error_class(&hello);
            }
            error_class(&socket.call("session.join", params_of(world, method)).await)
        }
        _ => {
            let answer = rpc(server, &pairs, method, params_of(world, method)).await;
            passed(error_class(&answer))
        }
    }
}

#[tokio::test]
async fn every_method_that_takes_a_document_is_in_the_table_and_the_table_holds_for_a_sheet() {
    table_holds(world().await).await;
}

#[tokio::test]
async fn the_same_table_holds_for_a_markdown_document() {
    table_holds(world_of("markdown").await).await;
}

#[tokio::test]
async fn the_same_table_holds_for_a_word_document() {
    table_holds(world_of("writer").await).await;
}

#[tokio::test]
async fn the_same_table_holds_for_a_presentation() {
    table_holds(world_of("slides").await).await;
}

async fn table_holds(world: World) {
    // The table covers exactly the methods the dispatcher says take a
    // doc, and the file routes.
    let mut wanted: Vec<&str> = METHODS
        .iter()
        .filter(|(_, needs)| matches!(needs, Needs::Doc(_)))
        .map(|(name, _)| *name)
        .collect();
    wanted.extend(["GET download", "GET version download", "POST upload"]);
    wanted.sort_unstable();
    let mut have: Vec<&str> = TABLE.iter().map(|(name, _)| *name).collect();
    have.sort_unstable();
    assert_eq!(have, wanted, "the table and the dispatcher disagree");

    let mut wrong = Vec::new();
    for (method, expected) in TABLE {
        for (who, want) in expected.iter().enumerate() {
            let got = call(&world, who, method).await;
            if got != *want {
                wrong.push(format!(
                    "{method} as {}: wanted {want}, got {got}",
                    WHO[who]
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[tokio::test]
async fn the_methods_that_need_no_document_are_held_to_their_callers_too() {
    let world = world().await;
    let s = &world.server;
    let headers_for = |who: usize| headers_of(&world, who);
    // (method, params, expected for each of the 11 callers)
    let table: [(&str, Value, [&str; 11]); 3] = [
        (
            "doc.list",
            json!({}),
            [OK, OK, OK, OK, OK, OK, OK, OK, UN, AO, AO],
        ),
        (
            "doc.create",
            json!({}),
            [OK, OK, OK, OK, AO, AO, AO, OK, UN, AO, AO],
        ),
        (
            "share.open",
            json!({ "secret": world.link_view.1 }),
            [OK, OK, OK, OK, OK, OK, OK, OK, UN, AO, AO],
        ),
    ];
    for (method, params, expected) in table {
        for (who, want) in expected.iter().enumerate() {
            let headers = headers_for(who);
            let pairs: Vec<(&str, &str)> = headers
                .iter()
                .map(|(a, b)| (a.as_str(), b.as_str()))
                .collect();
            let got = error_class(&rpc(s, &pairs, method, params.clone()).await);
            // A guest opening a link that takes guests is fine; the closed
            // guest's own link is another one.
            assert_eq!(got, *want, "{method} as {}", WHO[who]);
        }
    }
}
