//! `POST /mcp`: the document for AI clients, over MCP's Streamable HTTP with
//! plain JSON answers.
//!
//! A token belongs to one document and has a scope, so no tool takes a
//! document argument, and `tools/list` answers the tools of the document's
//! kind (a sheet's, or a Markdown document's) and a read token's edit tools answer with an error the
//! model can read. Changes go through the same room queue as people's, so
//! they get a `seq`, are stored, and are shown to everyone as made by the
//! token. The shapes are those of `aster_mcp::protocol` (the desktop
//! application's MCP server).

use std::sync::Arc;

use aster_sheets::{CellRange, CellRef};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};

use crate::access::bearer;
use crate::error::{ApiError, Kind};
use crate::http::{AppState, body_bytes, error_response, is_json};
use crate::ids::new_id;
use crate::protocol::{DocKind, DocOp, Op, Range, Scope, StylePatch};
use crate::room::{Hub, Plan, Planner, token_caller};
use crate::rpc::MAX_MESSAGE;
use crate::store::TokenRow;
use crate::text::tools::{
    outline, plan_find_and_replace, plan_insert, plan_replace_lines, read, search,
};

/// The protocol versions spoken, newest first.
pub const PROTOCOL_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// The most cells `read_sheet` answers.
pub const MAX_READ_CELLS: u64 = 2_000;

/// What `initialize` says of a sheet; the title follows.
const SHEET_INSTRUCTIONS: &str = "Aster Office Web: one shared spreadsheet, edited by people at the same time as you. Call workbook_info first to see the sheets, then read_sheet. Changes you make appear for everyone at once and are listed in the document's history under this token's name; a person can restore an earlier version to take them back, so call save_version before a large change. Cells are addressed in A1 notation and sheets by name.";

/// What `initialize` says of a Markdown document; the title follows.
const MARKDOWN_INSTRUCTIONS: &str = "Aster Office Web: one shared Markdown document, edited by people at the same time as you. Call get_outline or read_document first (lines are numbered from 1), then change it with insert_text, replace_lines or find_and_replace. Changes you make appear for everyone at once, without taking away what people are typing, and are listed in the document's history under this token's name; a person can restore an earlier version to take them back, so call save_version before a large change.";

fn instructions(kind: DocKind, title: &str) -> String {
    let (what, text) = match kind {
        DocKind::Sheet => ("a spreadsheet", SHEET_INSTRUCTIONS),
        DocKind::Markdown => ("a Markdown document", MARKDOWN_INSTRUCTIONS),
        DocKind::Writer => ("a Word document", crate::word::tools::INSTRUCTIONS),
        DocKind::Slides => ("a presentation", crate::slides::tools::INSTRUCTIONS),
    };
    format!("This token is for {what} titled {title:?}. {text}")
}

pub async fn not_allowed() -> Response {
    let mut response = StatusCode::METHOD_NOT_ALLOWED.into_response();
    response
        .headers_mut()
        .insert(header::ALLOW, HeaderValue::from_static("POST"));
    response
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn json_ok(status: StatusCode, body: &Value) -> Response {
    let mut response = (status, body.to_string()).into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
}

fn unauthorized(why: &str) -> Response {
    error_response(&ApiError::new(Kind::Unauthorized, why))
}

pub async fn post(State(state): State<AppState>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    if !is_json(&parts.headers) {
        return json_ok(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            &rpc_error(Value::Null, -32600, "Content-Type must be application/json"),
        );
    }
    let token = match token_of(&state.hub, &parts.headers).await {
        Ok(token) => token,
        Err(response) => return *response,
    };
    let bytes = match body_bytes(Request::from_parts(parts, body), MAX_MESSAGE).await {
        Ok(bytes) => bytes,
        Err(error) => return error_response(&error),
    };
    match handle(&state.hub, &token, &bytes).await {
        Some(answer) => json_ok(StatusCode::OK, &answer),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

async fn token_of(hub: &Arc<Hub>, headers: &HeaderMap) -> Result<TokenRow, Box<Response>> {
    let secret = match bearer(headers) {
        Ok(Some(secret)) => secret,
        Ok(None) => {
            return Err(Box::new(unauthorized(
                "an Authorization: Bearer <token> header is needed",
            )));
        }
        Err(error) => return Err(Box::new(error_response(&error))),
    };
    hub.authenticate(&secret).await.map_err(|error| {
        Box::new(if error.kind == Kind::Unauthorized {
            unauthorized("unknown or revoked token")
        } else {
            error_response(&error)
        })
    })
}

/// One MCP message in, the answer out (none for a notification).
pub async fn handle(hub: &Arc<Hub>, token: &TokenRow, bytes: &[u8]) -> Option<Value> {
    let message: Value = match serde_json::from_slice(bytes) {
        Ok(message) => message,
        Err(error) => {
            return Some(rpc_error(
                Value::Null,
                -32700,
                &format!("parse error: {error}"),
            ));
        }
    };
    let Some(object) = message.as_object() else {
        return Some(rpc_error(
            Value::Null,
            -32600,
            "a message is one JSON object (batches are not supported)",
        ));
    };
    let id = match object.get("id") {
        None => None,
        Some(id @ (Value::String(_) | Value::Number(_))) => Some(id.clone()),
        Some(_) => return Some(rpc_error(Value::Null, -32600, "id is a string or a number")),
    };
    let Some(method) = object.get("method").and_then(Value::as_str) else {
        return match id {
            Some(id) if !object.contains_key("result") && !object.contains_key("error") => {
                Some(rpc_error(id, -32600, "method is missing"))
            }
            _ => None,
        };
    };
    let params = object.get("params").cloned().unwrap_or(Value::Null);
    let id = id?;
    let row = match hub.store.get_doc(&token.doc).await {
        Ok(Some(row)) => row,
        Ok(None) => return Some(rpc_error(id, -32603, "the document is gone")),
        Err(error) => {
            return Some(rpc_error(
                id,
                -32603,
                &crate::room::store_error(error).message,
            ));
        }
    };
    let reply = |result: Value| json!({ "jsonrpc": "2.0", "id": id, "result": result });
    Some(match method {
        "ping" => reply(json!({})),
        "initialize" => {
            let asked = params.get("protocolVersion").and_then(Value::as_str);
            let version = PROTOCOL_VERSIONS
                .iter()
                .find(|v| Some(**v) == asked)
                .unwrap_or(&PROTOCOL_VERSIONS[0]);
            reply(json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": {
                    "name": "aster-office-web",
                    "title": "Aster Office Web",
                    "version": env!("CARGO_PKG_VERSION"),
                },
                "instructions": instructions(row.kind, &row.title),
            }))
        }
        "tools/list" => reply(tool_list(row.kind)),
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return Some(rpc_error(id, -32602, "params.name is the name of a tool"));
            };
            let arguments = match params.get("arguments") {
                None | Some(Value::Null) => Value::Object(Map::new()),
                Some(arguments) => arguments.clone(),
            };
            reply(call(hub, token, row.kind, name, arguments).await)
        }
        _ => rpc_error(id, -32601, &format!("method `{method}` is not supported")),
    })
}

// --- The tools ---

struct Tool {
    name: &'static str,
    title: &'static str,
    description: &'static str,
    edit: bool,
    kinds: &'static [DocKind],
    schema: fn() -> Value,
}

const SHEET: &[DocKind] = &[DocKind::Sheet];
const MARKDOWN: &[DocKind] = &[DocKind::Markdown];
const ANY: &[DocKind] = &[
    DocKind::Sheet,
    DocKind::Markdown,
    DocKind::Writer,
    DocKind::Slides,
];

const TOOLS: &[Tool] = &[
    Tool {
        name: "workbook_info",
        title: "Workbook info",
        description: "Describes the doc this token is for: its title, the last change number, your access (read or edit) and each sheet's name and used size. Call this first. Sheets are addressed by name in the other tools.",
        edit: false,
        kinds: SHEET,
        schema: || json!({ "type": "object", "properties": {}, "additionalProperties": false }),
    },
    Tool {
        name: "read_sheet",
        title: "Read cells",
        description: "Reads cells of one sheet as they are shown (formulas give their calculated result; text, numbers and dates as formatted). `rows` is a grid of the displayed text, one array per row, starting at the first cell of `range`; an empty string is an empty cell. `formulas` lists the formula behind each calculated cell by A1 address. Without `range` the whole used area is read. At most 2,000 cells per call: for a larger sheet read it in parts.",
        edit: false,
        kinds: SHEET,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "sheet": { "type": "string", "description": "The sheet's name, as workbook_info lists it (case does not matter)." },
                    "range": { "type": "string", "description": "A1 notation: a cell (\"B2\") or a range (\"A1:F40\"). Default: the used area of the sheet, up to 2,000 cells." }
                },
                "required": ["sheet"],
                "additionalProperties": false
            })
        },
    },
    Tool {
        name: "write_cells",
        title: "Write cells",
        description: "Writes a block of cells, starting at `start` and going right and down. Each value is read as a person would type it into the cell: a string starting with = is a formula (\"=SUM(B2:B9)\"), \"12.5\" and \"2026-12-12\" become a number and a date, a number or true/false is written as given, and any other string is text (start it with an apostrophe to keep something like \"007\" as text). null leaves that cell as it is; use \"\" to empty a cell (its formatting stays). The change is one step that other people can see and undo; at most 50,000 cells. Formulas that could reach outside the doc (WEBSERVICE, external links and the like) are refused. Formats are not set here: use format_cells.",
        edit: true,
        kinds: SHEET,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "sheet": { "type": "string", "description": "The sheet's name." },
                    "start": { "type": "string", "description": "The top-left cell to write, A1 notation, e.g. \"B2\"." },
                    "rows": {
                        "type": "array",
                        "description": "The rows to write, top to bottom; each row is an array of cell values, left to right.",
                        "items": {
                            "type": "array",
                            "items": { "type": ["string", "number", "boolean", "null"] }
                        }
                    }
                },
                "required": ["sheet", "start", "rows"],
                "additionalProperties": false
            })
        },
    },
    Tool {
        name: "format_cells",
        title: "Format cells",
        description: "Changes how cells look, without changing what they hold. Give the range and any of the settings; settings you leave out stay as they are. Colours are \"#rrggbb\". number_format is an Excel format code such as \"0.00\", \"#,##0\", \"0%\" or \"yyyy-mm-dd\" (\"General\" resets it).",
        edit: true,
        kinds: SHEET,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "sheet": { "type": "string", "description": "The sheet's name." },
                    "range": { "type": "string", "description": "A1 notation: \"B2\" or \"A1:F1\"." },
                    "bold": { "type": "boolean" },
                    "italic": { "type": "boolean" },
                    "underline": { "type": "boolean" },
                    "color": { "type": "string", "description": "Text colour, \"#rrggbb\"." },
                    "fill": { "type": "string", "description": "Background colour, \"#rrggbb\"." },
                    "align": { "type": "string", "enum": ["left", "center", "right"], "description": "Horizontal alignment." },
                    "number_format": { "type": "string", "description": "An Excel number format code." }
                },
                "required": ["sheet", "range"],
                "additionalProperties": false
            })
        },
    },
    Tool {
        name: "add_sheet",
        title: "Add a sheet",
        description: "Adds an empty sheet at the end of the doc. The name is at most 31 characters, has none of \\ / ? * [ ] : and is not already used by another sheet.",
        edit: true,
        kinds: SHEET,
        schema: || {
            json!({
                "type": "object",
                "properties": { "name": { "type": "string", "description": "The new sheet's name." } },
                "required": ["name"],
                "additionalProperties": false
            })
        },
    },
    Tool {
        name: "list_versions",
        title: "List saved versions",
        description: "Lists the saved versions of the doc, newest first: named ones people or AI saved, automatic ones the server took, and ones kept before a restore. A person can restore any of them in the application.",
        edit: false,
        kinds: ANY,
        schema: || json!({ "type": "object", "properties": {}, "additionalProperties": false }),
    },
    Tool {
        name: "save_version",
        title: "Save a named version",
        description: "Saves the doc as it is now under a name, so that it can be restored later. Do this before a large or risky change. The name is 1 to 100 characters.",
        edit: true,
        kinds: ANY,
        schema: || {
            json!({
                "type": "object",
                "properties": { "name": { "type": "string", "description": "What to call the version, e.g. \"before cleaning the data\"." } },
                "required": ["name"],
                "additionalProperties": false
            })
        },
    },
    Tool {
        name: "read_document",
        title: "Read document",
        description: "The text of the document with 1-based line numbers, in parts (start_line, max_lines). The answer says how many lines the document has and where to read on.",
        edit: false,
        kinds: MARKDOWN,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "start_line": { "type": "integer", "description": "1-based. Default 1." },
                    "max_lines": { "type": "integer", "description": "Default 400, at most 2000." }
                },
                "additionalProperties": false
            })
        },
    },
    Tool {
        name: "get_outline",
        title: "Get outline",
        description: "The headings of the document with their levels and line numbers.",
        edit: false,
        kinds: MARKDOWN,
        schema: || json!({ "type": "object", "properties": {}, "additionalProperties": false }),
    },
    Tool {
        name: "search_document",
        title: "Search document",
        description: "Find a text or regular expression: the matching lines with line numbers, at most 200.",
        edit: false,
        kinds: MARKDOWN,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "regex": { "type": "boolean", "description": "Default false." },
                    "case_sensitive": { "type": "boolean", "description": "Default false." }
                },
                "required": ["query"],
                "additionalProperties": false
            })
        },
    },
    Tool {
        name: "insert_text",
        title: "Insert text",
        description: "Insert text into the document at its start, at its end, or before a line (position \"line\"). People who are typing at the same time keep what they typed. A person can undo it in the document's history by restoring a version.",
        edit: true,
        kinds: MARKDOWN,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "text": { "type": "string" },
                    "position": { "type": "string", "enum": ["start", "end", "line"] },
                    "line": { "type": "integer", "description": "With position \"line\": the 1-based line the text goes before." }
                },
                "required": ["text", "position"],
                "additionalProperties": false
            })
        },
    },
    Tool {
        name: "replace_lines",
        title: "Replace lines",
        description: "Replace lines start_line to end_line (1-based, inclusive) of the document with new text; empty text deletes them (and one of their line breaks).",
        edit: true,
        kinds: MARKDOWN,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "start_line": { "type": "integer" },
                    "end_line": { "type": "integer" },
                    "text": { "type": "string", "description": "Without a final line break." }
                },
                "required": ["start_line", "end_line", "text"],
                "additionalProperties": false
            })
        },
    },
    Tool {
        name: "find_and_replace",
        title: "Find and replace",
        description: "Replace a text or regular expression in the document; returns the count. By default exactly one match must exist (otherwise nothing changes and the count of matches is told); pass all: true to replace every match.",
        edit: true,
        kinds: MARKDOWN,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "find": { "type": "string" },
                    "replace": { "type": "string", "description": "With regex, $1 and ${name} insert groups." },
                    "regex": { "type": "boolean", "description": "Default false." },
                    "case_sensitive": { "type": "boolean", "description": "Default true." },
                    "all": { "type": "boolean", "description": "Default false: exactly one match must exist. true replaces every match." },
                    "limit": { "type": "integer", "description": "With all: at most this many, from the start." }
                },
                "required": ["find", "replace"],
                "additionalProperties": false
            })
        },
    },
];

fn tool_json(name: &str, title: &str, description: &str, schema: Value, edit: bool) -> Value {
    json!({
        "name": name,
        "title": title,
        "description": description,
        "inputSchema": schema,
        "annotations": {
            "title": title,
            "readOnlyHint": !edit,
            "destructiveHint": false,
            "idempotentHint": !edit,
            "openWorldHint": false,
        },
    })
}

fn tool_list(kind: DocKind) -> Value {
    // The tools of the kind first, then the ones every kind has.
    let word: Vec<Value> = if kind == DocKind::Writer {
        crate::word::tools::NAMES
            .iter()
            .filter_map(|name| crate::word::tools::spec(name))
            .map(|spec| {
                tool_json(
                    spec.name,
                    spec.title,
                    spec.description,
                    crate::word::tools::schema(spec),
                    crate::word::tools::changes(spec),
                )
            })
            .collect()
    } else {
        Vec::new()
    };
    let own = TOOLS.iter().filter(|tool| tool.kinds == [kind]);
    let shared = TOOLS
        .iter()
        .filter(|tool| tool.kinds.len() > 1 && tool.kinds.contains(&kind));
    let tools: Vec<Value> = own
        .chain(shared)
        .map(|tool| {
            json!({
                "name": tool.name,
                "title": tool.title,
                "description": tool.description,
                "inputSchema": (tool.schema)(),
                "annotations": {
                    "title": tool.title,
                    "readOnlyHint": !tool.edit,
                    "destructiveHint": false,
                    "idempotentHint": !tool.edit,
                    "openWorldHint": false,
                },
            })
        })
        .collect();
    let slides: Vec<Value> = if kind == DocKind::Slides {
        crate::slides::tools::NAMES
            .iter()
            .filter_map(|name| crate::slides::tools::spec(name))
            .map(|spec| {
                tool_json(
                    spec.name,
                    spec.title,
                    spec.description,
                    crate::slides::tools::schema(spec),
                    crate::slides::tools::changes(spec),
                )
            })
            .collect()
    } else {
        Vec::new()
    };
    let tools = word
        .into_iter()
        .chain(slides)
        .chain(tools)
        .collect::<Vec<_>>();
    json!({ "tools": tools })
}

fn text_result(text: String, is_error: bool) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
}

fn failure(text: impl Into<String>) -> Value {
    text_result(text.into(), true)
}

/// An error of the room, in words for a model.
fn describe(error: &ApiError) -> String {
    match (error.kind, error.reason) {
        (Kind::InvalidOp, Some(reason)) => format!("{reason}: {}", error.message),
        (Kind::Conflict, _) => format!("conflict: {}", error.message),
        (Kind::NotFound, _) => format!("not found: {}", error.message),
        _ => error.message.clone(),
    }
}

async fn call(
    hub: &Arc<Hub>,
    token: &TokenRow,
    kind: DocKind,
    name: &str,
    arguments: Value,
) -> Value {
    if kind == DocKind::Writer
        && let Some(spec) = crate::word::tools::spec(name)
    {
        if !arguments.is_object() {
            return failure("the arguments must be an object");
        }
        if crate::word::tools::changes(spec) && token.scope != Scope::Edit {
            return failure(
                "this token is read-only: it can read the doc but not change it. Ask the person who made the token for one with edit access.",
            );
        }
        return match word_tool(hub, token, name, &arguments).await {
            Ok(text) => text_result(text, false),
            Err(text) => failure(text),
        };
    }
    if kind == DocKind::Slides
        && let Some(spec) = crate::slides::tools::spec(name)
    {
        if !arguments.is_object() {
            return failure("the arguments must be an object");
        }
        if crate::slides::tools::changes(spec) && token.scope != Scope::Edit {
            return failure(
                "this token is read-only: it can read the doc but not change it. Ask the person who made the token for one with edit access.",
            );
        }
        return match slides_tool(hub, token, name, &arguments).await {
            Ok(text) => text_result(text, false),
            Err(text) => failure(text),
        };
    }
    let Some(tool) = TOOLS
        .iter()
        .find(|t| t.name == name && t.kinds.contains(&kind))
    else {
        return failure(format!("there is no tool called {name}"));
    };
    if !arguments.is_object() {
        return failure("the arguments must be an object");
    }
    if tool.edit && token.scope != Scope::Edit {
        return failure(
            "this token is read-only: it can read the doc but not change it. Ask the person who made the token for one with edit access.",
        );
    }
    let outcome = match name {
        "workbook_info" => workbook_info(hub, token).await,
        "read_sheet" => read_sheet(hub, token, &arguments).await,
        "write_cells" => write_cells(hub, token, &arguments).await,
        "format_cells" => format_cells(hub, token, &arguments).await,
        "add_sheet" => add_sheet(hub, token, &arguments).await,
        "read_document" => text_read(hub, token, &arguments).await,
        "get_outline" => text_outline(hub, token).await,
        "search_document" => text_search(hub, token, &arguments).await,
        "insert_text" => text_change(hub, token, plan_insert(&arguments)).await,
        "replace_lines" => text_change(hub, token, plan_replace_lines(&arguments)).await,
        "find_and_replace" => text_change(hub, token, plan_find_and_replace(&arguments)).await,
        "list_versions" => list_versions(hub, token).await,
        "save_version" => save_version(hub, token, &arguments).await,
        _ => Err(format!("there is no tool called {name}")),
    };
    match outcome {
        Ok(text) => text_result(text, false),
        Err(text) => failure(text),
    }
}

fn string_arg<'a>(arguments: &'a Value, key: &str) -> Result<&'a str, String> {
    arguments
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("`{key}` is needed and must be a string"))
}

fn api(error: ApiError) -> String {
    describe(&error)
}

/// The id of a sheet and the `seq` it was read at, by name.
async fn find_sheet(hub: &Arc<Hub>, token: &TokenRow, sheet: &str) -> Result<(u32, u64), String> {
    let wanted = sheet.to_owned();
    let found = hub
        .inspect(&token.doc, move |book, _| {
            match book.sheet_by_name(&wanted) {
                Some((id, _)) => json!({ "id": id, "seq": book.seq() }),
                None => json!({ "names": book.sheets_meta().iter().map(|s| s.name.clone()).collect::<Vec<_>>() }),
            }
        })
        .await
        .map_err(api)?;
    match (found["id"].as_u64(), found["seq"].as_u64()) {
        (Some(id), Some(seq)) => Ok((id as u32, seq)),
        _ => Err(format!(
            "there is no sheet called {sheet:?}; the sheets are {}",
            found["names"]
        )),
    }
}

fn a1(range: CellRange) -> String {
    range.to_string()
}

fn parse_range(text: &str) -> Result<CellRange, String> {
    CellRange::parse(text.trim())
        .or_else(|| CellRef::parse(text.trim()).map(CellRange::single))
        .ok_or_else(|| {
            format!("{text:?} is not a cell or range in A1 notation, such as \"B2\" or \"A1:F40\"")
        })
}

fn wire(range: CellRange) -> Range {
    crate::view::wire_range(range)
}

async fn workbook_info(hub: &Arc<Hub>, token: &TokenRow) -> Result<String, String> {
    let scope = token.scope;
    let value = hub
        .inspect(&token.doc, move |book, title| {
            let sheets: Vec<Value> = book
                .sheets_meta()
                .iter()
                .map(|s| {
                    let used = if s.rows == 0 || s.cols == 0 {
                        Value::Null
                    } else {
                        json!(format!(
                            "A1:{}{}",
                            aster_sheets::column_name(s.cols - 1),
                            s.rows
                        ))
                    };
                    json!({ "name": s.name, "rows": s.rows, "columns": s.cols, "used_range": used })
                })
                .collect();
            json!({
                "title": title,
                "change_number": book.seq(),
                "access": if scope == Scope::Edit { "edit" } else { "read" },
                "sheets": sheets,
            })
        })
        .await
        .map_err(api)?;
    Ok(value.to_string())
}

async fn read_sheet(hub: &Arc<Hub>, token: &TokenRow, arguments: &Value) -> Result<String, String> {
    let sheet = string_arg(arguments, "sheet")?.to_owned();
    let asked = arguments
        .get("range")
        .and_then(Value::as_str)
        .map(parse_range)
        .transpose()?;
    let value = hub
        .inspect(&token.doc, move |book, _| {
            let Some((id, index)) = book.sheet_by_name(&sheet) else {
                return json!({ "error": format!("there is no sheet called {sheet:?}"),
                               "sheets": book.sheets_meta().iter().map(|s| s.name.clone()).collect::<Vec<_>>() });
            };
            let range = match asked {
                Some(range) => range,
                None => match book.workbook().sheets[index].used_range() {
                    Some(used) => used,
                    None => {
                        return json!({ "sheet": sheet, "range": null, "rows": [], "formulas": {},
                                       "note": "the sheet is empty" });
                    }
                },
            };
            let count = u64::from(range.rows()) * u64::from(range.cols());
            if count > MAX_READ_CELLS {
                return json!({ "error": format!(
                    "{} has {count} cells; at most {MAX_READ_CELLS} can be read in one call. Read it in smaller ranges, for example by rows.",
                    a1(range)) });
            }
            let answered = match book.cells(id, wire(range)) {
                Ok(answered) => answered,
                Err(error) => return json!({ "error": error.message }),
            };
            let (rows, cols) = (range.rows() as usize, range.cols() as usize);
            let mut grid = vec![vec![String::new(); cols]; rows];
            let mut formulas = Map::new();
            for cell in &answered.cells {
                let (Some(r), Some(c)) = (
                    cell.r.checked_sub(range.first.row),
                    cell.c.checked_sub(range.first.col),
                ) else {
                    continue;
                };
                if let Some(slot) = grid.get_mut(r as usize).and_then(|row| row.get_mut(c as usize)) {
                    *slot = cell.t.clone().unwrap_or_default();
                }
                if let Some(input) = &cell.i
                    && input.starts_with('=')
                {
                    formulas.insert(
                        CellRef::new(cell.r, cell.c).to_string(),
                        Value::String(input.clone()),
                    );
                }
            }
            json!({ "sheet": sheet, "range": a1(range), "rows": grid, "formulas": formulas })
        })
        .await
        .map_err(api)?;
    match value.get("error").and_then(Value::as_str) {
        Some(error) => Err(match value.get("sheets") {
            Some(sheets) => format!("{error}; the sheets are {sheets}"),
            None => error.to_owned(),
        }),
        None => Ok(value.to_string()),
    }
}

/// What a cell value is typed as.
fn typed(value: &Value) -> Result<Option<String>, String> {
    Ok(match value {
        Value::Null => None,
        Value::String(text) => Some(text.clone()),
        Value::Bool(true) => Some("TRUE".to_owned()),
        Value::Bool(false) => Some("FALSE".to_owned()),
        Value::Number(n) => Some(n.to_string()),
        _ => return Err("a cell value is a string, a number, true/false or null".to_owned()),
    })
}

async fn run_op(hub: &Arc<Hub>, token: &TokenRow, base_seq: u64, op: Op) -> Result<u64, String> {
    let id = new_id("op").map_err(|e| e.to_string())?;
    hub.apply(
        &token.doc,
        &token_caller(token),
        &id,
        base_seq,
        DocOp::Sheet(op),
    )
    .await
    .map_err(api)
}

async fn write_cells(
    hub: &Arc<Hub>,
    token: &TokenRow,
    arguments: &Value,
) -> Result<String, String> {
    let sheet = string_arg(arguments, "sheet")?;
    let start = CellRef::parse(string_arg(arguments, "start")?.trim())
        .ok_or("`start` is a cell in A1 notation, such as \"B2\"")?;
    let rows = arguments
        .get("rows")
        .and_then(Value::as_array)
        .ok_or("`rows` is needed and must be an array of arrays")?;
    let mut cells = Vec::new();
    for (r, row) in rows.iter().enumerate() {
        let row = row.as_array().ok_or("each row is an array of values")?;
        for (c, value) in row.iter().enumerate() {
            let (Some(row_index), Some(col_index)) = (
                start.row.checked_add(r as u32),
                start.col.checked_add(c as u32),
            ) else {
                return Err("the block runs past the end of the sheet".to_owned());
            };
            if let Some(input) = typed(value)? {
                cells.push(crate::protocol::CellInput {
                    r: row_index,
                    c: col_index,
                    input,
                });
            }
        }
    }
    if cells.is_empty() {
        return Err("there is nothing to write".to_owned());
    }
    let count = cells.len();
    let (id, seq) = find_sheet(hub, token, sheet).await?;
    let done = run_op(hub, token, seq, Op::SetCells { sheet: id, cells }).await?;
    Ok(format!(
        "Wrote {count} cell{} to {sheet} from {start} (change {done}).",
        if count == 1 { "" } else { "s" }
    ))
}

fn colour(arguments: &Value, key: &str) -> Result<Option<Option<String>>, String> {
    match arguments.get(key) {
        None => Ok(None),
        Some(Value::String(text)) if crate::view::parse_hex(text).is_some() => {
            Ok(Some(Some(text.clone())))
        }
        Some(_) => Err(format!("`{key}` is a colour like \"#ff0000\"")),
    }
}

fn flag(arguments: &Value, key: &str) -> Result<Option<Option<bool>>, String> {
    match arguments.get(key) {
        None => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(Some(*b))),
        Some(_) => Err(format!("`{key}` is true or false")),
    }
}

async fn format_cells(
    hub: &Arc<Hub>,
    token: &TokenRow,
    arguments: &Value,
) -> Result<String, String> {
    let sheet = string_arg(arguments, "sheet")?;
    let range = parse_range(string_arg(arguments, "range")?)?;
    let align = match arguments.get("align") {
        None => None,
        Some(Value::String(text)) => Some(Some(match text.as_str() {
            "left" => crate::protocol::Align::Left,
            "center" => crate::protocol::Align::Center,
            "right" => crate::protocol::Align::Right,
            _ => return Err("`align` is left, center or right".to_owned()),
        })),
        Some(_) => return Err("`align` is left, center or right".to_owned()),
    };
    let number_format = match arguments.get("number_format") {
        None => None,
        Some(Value::String(text)) => Some(Some(text.clone())),
        Some(_) => return Err("`number_format` is a format code string".to_owned()),
    };
    let style = StylePatch {
        bold: flag(arguments, "bold")?,
        italic: flag(arguments, "italic")?,
        underline: flag(arguments, "underline")?,
        color: colour(arguments, "color")?,
        fill: colour(arguments, "fill")?,
        align,
        number_format,
        ..StylePatch::default()
    };
    if style == StylePatch::default() {
        return Err("give at least one setting to change".to_owned());
    }
    let (id, seq) = find_sheet(hub, token, sheet).await?;
    let done = run_op(
        hub,
        token,
        seq,
        Op::Format {
            sheet: id,
            range: wire(range),
            style,
        },
    )
    .await?;
    Ok(format!(
        "Formatted {} on {sheet} (change {done}).",
        a1(range)
    ))
}

async fn add_sheet(hub: &Arc<Hub>, token: &TokenRow, arguments: &Value) -> Result<String, String> {
    let name = string_arg(arguments, "name")?.to_owned();
    let seq = hub
        .inspect(&token.doc, |book, _| json!(book.seq()))
        .await
        .map_err(api)?
        .as_u64()
        .unwrap_or(0);
    let done = run_op(
        hub,
        token,
        seq,
        Op::AddSheet {
            name: Some(name.clone()),
        },
    )
    .await?;
    Ok(format!("Added the sheet {name:?} (change {done})."))
}

async fn list_versions(hub: &Arc<Hub>, token: &TokenRow) -> Result<String, String> {
    let versions = hub.versions(&token.doc).await.map_err(api)?;
    let list: Vec<Value> = versions
        .iter()
        .map(|v| {
            json!({
                "id": v.id,
                "name": v.name,
                "kind": match v.kind {
                    crate::protocol::VersionKind::Named => "named",
                    crate::protocol::VersionKind::Auto => "auto",
                    crate::protocol::VersionKind::BeforeRestore => "before_restore",
                },
                "change_number": v.seq,
                "created_at_ms": v.created_at,
                "by": v.by.as_ref().map(|b| b.name.clone()),
            })
        })
        .collect();
    Ok(json!({ "versions": list }).to_string())
}

async fn save_version(
    hub: &Arc<Hub>,
    token: &TokenRow,
    arguments: &Value,
) -> Result<String, String> {
    let name = string_arg(arguments, "name")?;
    let version = hub
        .create_version(&token.doc, &token_caller(token), name)
        .await
        .map_err(api)?;
    Ok(format!(
        "Saved the version {:?} at change {} (id {}).",
        version.name, version.seq, version.id
    ))
}

// --- Markdown tools ---

async fn text_now(hub: &Arc<Hub>, token: &TokenRow) -> Result<String, String> {
    Ok(hub.text_read(&token.doc, None).await.map_err(api)?.text)
}

async fn text_read(hub: &Arc<Hub>, token: &TokenRow, arguments: &Value) -> Result<String, String> {
    read(&text_now(hub, token).await?, arguments)
}

async fn text_outline(hub: &Arc<Hub>, token: &TokenRow) -> Result<String, String> {
    Ok(outline(&text_now(hub, token).await?))
}

async fn text_search(
    hub: &Arc<Hub>,
    token: &TokenRow,
    arguments: &Value,
) -> Result<String, String> {
    search(&text_now(hub, token).await?, arguments)
}

/// Run a change of the text inside the room, on the text as it is at that
/// moment, and say what it did together with the change number it got.
async fn text_change<F>(
    hub: &Arc<Hub>,
    token: &TokenRow,
    plan: Result<F, String>,
) -> Result<String, String>
where
    F: Fn(&str) -> Result<Plan, String> + Send + Sync + 'static,
{
    let planner: Planner = Arc::new(plan?);
    let id = new_id("op").map_err(|e| e.to_string())?;
    let done = hub
        .plan_text(&token.doc, &token_caller(token), &id, planner)
        .await
        .map_err(api)?;
    let mut said: Value = serde_json::from_str(&done.said).map_err(|e| e.to_string())?;
    if let Some(object) = said.as_object_mut() {
        object.insert("change_number".to_owned(), json!(done.seq));
    }
    Ok(said.to_string())
}

// --- Word tools ---

/// Every top-level block of the document, and the `seq` they were read at.
async fn word_body(
    hub: &Arc<Hub>,
    token: &TokenRow,
) -> Result<(Vec<crate::word::wire::BlockView>, u64), String> {
    let mut blocks = Vec::new();
    loop {
        let part = hub
            .writer_blocks(&token.doc, Some(blocks.len() as u64), Some(2_000), None)
            .await
            .map_err(api)?;
        let done =
            part.blocks.is_empty() || (blocks.len() + part.blocks.len()) as u64 >= part.total;
        let seq = part.seq;
        blocks.extend(part.blocks);
        if done {
            return Ok((blocks, seq));
        }
    }
}

async fn word_tool(
    hub: &Arc<Hub>,
    token: &TokenRow,
    name: &str,
    arguments: &Value,
) -> Result<String, String> {
    use crate::word::tools;
    match name {
        "read_word" => {
            let (from, count) = tools::wanted_range(arguments)?;
            let part = hub
                .writer_blocks(&token.doc, Some(from), Some(count), None)
                .await
                .map_err(api)?;
            let info = hub.writer_info(&token.doc, None).await.map_err(api)?;
            tools::read_word(&part, &info, arguments)
        }
        "get_outline" => Ok(tools::outline(&word_body(hub, token).await?.0)),
        "search_document" => tools::search(&word_body(hub, token).await?.0, arguments),
        _ => {
            let planner = tools::planner(name, arguments)?;
            let id = new_id("op").map_err(|e| e.to_string())?;
            let done = hub
                .plan_word(&token.doc, &token_caller(token), &id, planner)
                .await
                .map_err(api)?;
            let mut said: Value = serde_json::from_str(&done.said).map_err(|e| e.to_string())?;
            if let Some(object) = said.as_object_mut() {
                object.insert("change_number".to_owned(), json!(done.seq));
            }
            Ok(said.to_string())
        }
    }
}

// --- Presentation tools ---

/// Every slide of the presentation, and the `seq` they were read at.
async fn slides_all(
    hub: &Arc<Hub>,
    token: &TokenRow,
) -> Result<Vec<crate::slides::wire::SlideView>, String> {
    let mut slides = Vec::new();
    loop {
        let part = hub
            .slides_read(&token.doc, Some(slides.len() as u64), Some(100), None)
            .await
            .map_err(api)?;
        let done =
            part.slides.is_empty() || (slides.len() + part.slides.len()) as u64 >= part.total;
        slides.extend(part.slides);
        if done {
            return Ok(slides);
        }
    }
}

async fn slides_tool(
    hub: &Arc<Hub>,
    token: &TokenRow,
    name: &str,
    arguments: &Value,
) -> Result<String, String> {
    use crate::slides::tools;
    match name {
        "read_slides" => {
            let (from, count) = tools::wanted_range(arguments)?;
            let part = hub
                .slides_read(&token.doc, Some(from), Some(count), None)
                .await
                .map_err(api)?;
            let info = hub.slides_info(&token.doc, None).await.map_err(api)?;
            tools::read_slides(
                &info,
                &part.slides,
                from as usize + 1,
                part.total,
                arguments,
            )
        }
        "get_outline" => Ok(tools::outline(&slides_all(hub, token).await?)),
        "search_document" => tools::search(&slides_all(hub, token).await?, arguments),
        _ => {
            let planner = tools::planner(name, arguments)?;
            let id = new_id("op").map_err(|e| e.to_string())?;
            let done = hub
                .plan_slides(&token.doc, &token_caller(token), &id, planner)
                .await
                .map_err(api)?;
            let mut said: Value = serde_json::from_str(&done.said).map_err(|e| e.to_string())?;
            if let Some(object) = said.as_object_mut() {
                object.insert("change_number".to_owned(), json!(done.seq));
            }
            Ok(said.to_string())
        }
    }
}
