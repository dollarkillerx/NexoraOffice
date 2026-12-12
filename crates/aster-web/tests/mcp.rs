//! `/mcp` over a real socket: a client such as Claude Code talks to it with
//! a token.

mod common;

use common::*;
use serde_json::{Value, json};

async fn setup() -> (Server, String, String, String) {
    let server = server().await;
    let created = rpc_as(
        &server,
        &server.admin,
        "workbook.create",
        json!({ "title": "For AI" }),
    )
    .await;
    let wb = created["result"]["workbook"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let edit = rpc_as(
        &server,
        &server.admin,
        "token.create",
        json!({ "workbook": wb, "name": "Claude Code", "scope": "edit" }),
    )
    .await;
    let read = rpc_as(
        &server,
        &server.admin,
        "token.create",
        json!({ "workbook": wb, "name": "Reader", "scope": "read" }),
    )
    .await;
    (
        server,
        wb,
        edit["result"]["secret"].as_str().unwrap().to_owned(),
        read["result"]["secret"].as_str().unwrap().to_owned(),
    )
}

async fn mcp(server: &Server, secret: &str, body: Value) -> Answer {
    let auth = format!("Bearer {secret}");
    http(
        server,
        "POST",
        "/mcp",
        &[
            ("Content-Type", "application/json"),
            ("Authorization", &auth),
            ("Accept", "application/json, text/event-stream"),
        ],
        body.to_string().as_bytes(),
    )
    .await
}

async fn tool(server: &Server, secret: &str, name: &str, arguments: Value) -> Value {
    let answer = mcp(
        server,
        secret,
        json!({
            "jsonrpc": "2.0", "id": 5, "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        }),
    )
    .await;
    assert_eq!(answer.status, 200);
    let body = answer.json();
    assert!(body.get("error").is_none(), "{body}");
    body["result"].clone()
}

fn text(result: &Value) -> String {
    result["content"][0]["text"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn initialize_ping_and_the_list_of_tools() {
    let (server, _, secret, _) = setup().await;
    let init = mcp(&server, &secret, json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "claude-code", "version": "2" } }
    }))
    .await;
    assert_eq!(init.status, 200);
    assert!(
        init.header("content-type")
            .unwrap()
            .starts_with("application/json")
    );
    let result = &init.json()["result"];
    assert_eq!(result["protocolVersion"], "2025-06-18");
    assert_eq!(result["serverInfo"]["name"], "aster-office-web");
    assert!(result["capabilities"]["tools"].is_object());
    assert!(
        result["instructions"]
            .as_str()
            .unwrap()
            .contains("workbook_info")
    );
    // An unknown version gets the newest we speak.
    let init = mcp(&server, &secret, json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "1999-01-01" } })).await;
    assert_eq!(init.json()["result"]["protocolVersion"], "2025-11-25");
    let note = mcp(
        &server,
        &secret,
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
    )
    .await;
    assert_eq!(note.status, 202);
    assert!(note.body.is_empty());
    let ping = mcp(
        &server,
        &secret,
        json!({ "jsonrpc": "2.0", "id": "p", "method": "ping" }),
    )
    .await;
    assert_eq!(
        ping.json(),
        json!({ "jsonrpc": "2.0", "id": "p", "result": {} })
    );
    let list = mcp(
        &server,
        &secret,
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
    )
    .await
    .json();
    let tools = list["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "workbook_info",
            "read_sheet",
            "write_cells",
            "format_cells",
            "add_sheet",
            "list_versions",
            "save_version"
        ]
    );
    for tool in tools {
        assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
        assert!(
            tool["description"].as_str().unwrap().len() > 60,
            "{}",
            tool["name"]
        );
        assert!(tool["annotations"]["readOnlyHint"].is_boolean());
        for required in tool["inputSchema"]["required"]
            .as_array()
            .into_iter()
            .flatten()
        {
            assert!(tool["inputSchema"]["properties"][required.as_str().unwrap()].is_object());
        }
    }
    let unknown = mcp(
        &server,
        &secret,
        json!({ "jsonrpc": "2.0", "id": 3, "method": "resources/list" }),
    )
    .await
    .json();
    assert_eq!(unknown["error"]["code"], -32601);
    let garbage = http(
        &server,
        "POST",
        "/mcp",
        &[
            ("Content-Type", "application/json"),
            ("Authorization", &format!("Bearer {secret}")),
        ],
        b"{nope",
    )
    .await;
    assert_eq!(garbage.json()["error"]["code"], -32700);
}

#[tokio::test]
async fn without_a_good_token_the_answer_is_401_and_get_is_405() {
    let (server, wb, secret, _) = setup().await;
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }).to_string();
    let json_type = [("Content-Type", "application/json")];
    let none = http(&server, "POST", "/mcp", &json_type, body.as_bytes()).await;
    assert_eq!(none.status, 401);
    assert_eq!(none.header("www-authenticate"), Some("Bearer"));
    let unknown = mcp(
        &server,
        "ast_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" }),
    )
    .await;
    assert_eq!(unknown.status, 401);
    assert_eq!(unknown.header("www-authenticate"), Some("Bearer"));
    let basic = http(
        &server,
        "POST",
        "/mcp",
        &[
            ("Content-Type", "application/json"),
            ("Authorization", "Basic abc"),
        ],
        body.as_bytes(),
    )
    .await;
    assert_eq!(basic.status, 401);
    // Revoked.
    let listed = rpc_as(
        &server,
        &server.admin,
        "token.list",
        json!({ "workbook": wb }),
    )
    .await;
    let id = listed["result"]["tokens"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "Claude Code")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        mcp(
            &server,
            &secret,
            json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" })
        )
        .await
        .status,
        200
    );
    rpc_as(
        &server,
        &server.admin,
        "token.revoke",
        json!({ "workbook": wb, "token": id }),
    )
    .await;
    let revoked = mcp(
        &server,
        &secret,
        json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" }),
    )
    .await;
    assert_eq!(revoked.status, 401);
    assert_eq!(revoked.header("www-authenticate"), Some("Bearer"));
    let get = http(
        &server,
        "GET",
        "/mcp",
        &[("Authorization", &format!("Bearer {secret}"))],
        b"",
    )
    .await;
    assert_eq!(get.status, 405);
    assert_eq!(get.header("allow"), Some("POST"));
    let wrong_type = http(
        &server,
        "POST",
        "/mcp",
        &[
            ("Content-Type", "text/plain"),
            ("Authorization", &format!("Bearer {secret}")),
        ],
        b"{}",
    )
    .await;
    assert_eq!(wrong_type.status, 415);
}

#[tokio::test]
async fn every_tool_reads_and_changes_the_workbook_as_the_token() {
    let (server, wb, secret, _) = setup().await;
    let info = tool(&server, &secret, "workbook_info", json!({})).await;
    assert_eq!(info["isError"], false);
    let info: Value = serde_json::from_str(&text(&info)).unwrap();
    assert_eq!(info["title"], "For AI");
    assert_eq!(info["access"], "edit");
    assert_eq!(info["sheets"][0]["name"], "Sheet1");
    assert_eq!(info["sheets"][0]["used_range"], Value::Null);
    let empty = tool(&server, &secret, "read_sheet", json!({ "sheet": "Sheet1" })).await;
    assert!(text(&empty).contains("empty"));
    // Write a block: text, numbers, a formula, a date, a boolean, null.
    let written = tool(&server, &secret, "write_cells", json!({
        "sheet": "sheet1", "start": "B2",
        "rows": [["Item", "Price"], ["Pen", 2.5], ["Ink", "4"], ["Total", "=SUM(C3:C4)"], [null, true, "2026-12-12"]]
    }))
    .await;
    assert_eq!(written["isError"], false, "{written}");
    assert!(
        text(&written).contains("Wrote 10 cells"),
        "{}",
        text(&written)
    );
    // The calculation answers a moment later.
    let mut total = String::new();
    for _ in 0..100 {
        let read = tool(
            &server,
            &secret,
            "read_sheet",
            json!({ "sheet": "Sheet1", "range": "B2:D6" }),
        )
        .await;
        let read: Value = serde_json::from_str(&text(&read)).unwrap();
        total = read["rows"][3][1].as_str().unwrap().to_owned();
        if total == "6.5" {
            assert_eq!(read["range"], "B2:D6");
            assert_eq!(read["rows"][0], json!(["Item", "Price", ""]));
            assert_eq!(read["rows"][4][0], "");
            assert_eq!(read["rows"][4][1], "TRUE");
            assert_eq!(read["formulas"]["C5"], "=SUM(C3:C4)");
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(total, "6.5");
    let used = tool(&server, &secret, "read_sheet", json!({ "sheet": "Sheet1" })).await;
    let used: Value = serde_json::from_str(&text(&used)).unwrap();
    assert_eq!(used["range"], "B2:D6");
    // Format and add a sheet.
    let formatted = tool(&server, &secret, "format_cells", json!({ "sheet": "Sheet1", "range": "B2:C2", "bold": true, "fill": "#ffeeaa", "align": "center", "number_format": "0.00" })).await;
    assert_eq!(formatted["isError"], false, "{formatted}");
    let added = tool(&server, &secret, "add_sheet", json!({ "name": "Summary" })).await;
    assert_eq!(added["isError"], false);
    let info: Value = serde_json::from_str(&text(
        &tool(&server, &secret, "workbook_info", json!({})).await,
    ))
    .unwrap();
    assert_eq!(info["sheets"].as_array().unwrap().len(), 2);
    // Versions.
    let saved = tool(
        &server,
        &secret,
        "save_version",
        json!({ "name": "before cleaning" }),
    )
    .await;
    assert_eq!(saved["isError"], false);
    let listed: Value = serde_json::from_str(&text(
        &tool(&server, &secret, "list_versions", json!({})).await,
    ))
    .unwrap();
    assert_eq!(listed["versions"][0]["name"], "before cleaning");
    assert_eq!(listed["versions"][0]["kind"], "named");
    assert_eq!(listed["versions"][0]["by"], "Claude Code");
    // Everything is in the history as the token, and counted on it.
    let history = rpc_as(
        &server,
        &server.admin,
        "history.list",
        json!({ "workbook": wb }),
    )
    .await;
    let entries = history["result"]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 3);
    assert!(
        entries
            .iter()
            .all(|e| e["by"]["kind"] == "ai" && e["by"]["name"] == "Claude Code")
    );
    assert_eq!(entries[2]["type"], "set_cells");
    assert_eq!(entries[2]["cells"], 10);
    let tokens = rpc_as(
        &server,
        &server.admin,
        "token.list",
        json!({ "workbook": wb }),
    )
    .await;
    let mine = tokens["result"]["tokens"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "Claude Code")
        .unwrap()
        .clone();
    assert!(mine["calls"].as_u64().unwrap() >= 10, "{mine}");
    assert!(mine["last_used_at"].is_number());
    // People see the result: through the RPC the cell reads as the token wrote it.
    let cells = rpc_as(
        &server,
        &server.admin,
        "sheet.cells",
        json!({ "workbook": wb, "sheet": 1, "range": {"r0":1,"c0":1,"r1":1,"c1":2} }),
    )
    .await;
    let first = &cells["result"]["cells"][0];
    assert_eq!(first["t"], "Item");
    assert!(
        cells["result"]["styles"]
            .to_string()
            .contains("\"bold\":true")
    );
}

#[tokio::test]
async fn failures_are_results_the_model_can_read() {
    let (server, _, secret, read_secret) = setup().await;
    for (name, arguments, expect) in [
        ("read_sheet", json!({ "sheet": "Nope" }), "no sheet called"),
        (
            "read_sheet",
            json!({ "sheet": "Sheet1", "range": "not a range" }),
            "A1 notation",
        ),
        (
            "read_sheet",
            json!({ "sheet": "Sheet1", "range": "A1:Z1000" }),
            "at most 2000",
        ),
        ("read_sheet", json!({}), "`sheet` is needed"),
        (
            "write_cells",
            json!({ "sheet": "Sheet1", "start": "B2", "rows": [] }),
            "nothing to write",
        ),
        (
            "write_cells",
            json!({ "sheet": "Sheet1", "start": "zz", "rows": [["a"]] }),
            "A1 notation",
        ),
        (
            "write_cells",
            json!({ "sheet": "Nope", "start": "A1", "rows": [["a"]] }),
            "no sheet called",
        ),
        (
            "write_cells",
            json!({ "sheet": "Sheet1", "start": "A1", "rows": [[{"a": 1}]] }),
            "string, a number",
        ),
        (
            "write_cells",
            json!({ "sheet": "Sheet1", "start": "A1", "rows": [["=WEBSERVICE(\"http://x.example\")"]] }),
            "formula_reaches_outside",
        ),
        (
            "write_cells",
            json!({ "sheet": "Sheet1", "start": "A1", "rows": [["=SUM("]] }),
            "bad_formula",
        ),
        (
            "format_cells",
            json!({ "sheet": "Sheet1", "range": "A1" }),
            "at least one setting",
        ),
        (
            "format_cells",
            json!({ "sheet": "Sheet1", "range": "A1", "fill": "red" }),
            "colour",
        ),
        (
            "format_cells",
            json!({ "sheet": "Sheet1", "range": "A1", "align": "middle" }),
            "left, center or right",
        ),
        ("add_sheet", json!({ "name": "Sheet1" }), "name_taken"),
        ("add_sheet", json!({ "name": "a/b" }), "bad_sheet_name"),
        ("save_version", json!({ "name": "  " }), "1 to 100"),
        ("no_such_tool", json!({}), "no tool called"),
    ] {
        let result = tool(&server, &secret, name, arguments.clone()).await;
        assert_eq!(result["isError"], true, "{name} {arguments}: {result}");
        assert!(text(&result).contains(expect), "{name}: {}", text(&result));
    }
    // A read token reads, and is told in words why it cannot change.
    let info = tool(&server, &read_secret, "workbook_info", json!({})).await;
    assert_eq!(info["isError"], false);
    assert!(text(&info).contains("\"access\":\"read\""));
    for (name, arguments) in [
        (
            "write_cells",
            json!({ "sheet": "Sheet1", "start": "A1", "rows": [["x"]] }),
        ),
        (
            "format_cells",
            json!({ "sheet": "Sheet1", "range": "A1", "bold": true }),
        ),
        ("add_sheet", json!({ "name": "New" })),
        ("save_version", json!({ "name": "v" })),
    ] {
        let result = tool(&server, &read_secret, name, arguments).await;
        assert_eq!(result["isError"], true, "{name}");
        assert!(text(&result).contains("read-only"), "{}", text(&result));
    }
    let list = tool(&server, &read_secret, "list_versions", json!({})).await;
    assert_eq!(list["isError"], false);
    // Nothing was changed by any of it.
    let wb =
        rpc_as(&server, &server.admin, "workbook.list", json!({})).await["result"]["workbooks"][0]
            ["id"]
            .as_str()
            .unwrap()
            .to_owned();
    let info = rpc_as(
        &server,
        &server.admin,
        "workbook.info",
        json!({ "workbook": wb }),
    )
    .await;
    assert_eq!(info["result"]["info"]["seq"], 0);
}
