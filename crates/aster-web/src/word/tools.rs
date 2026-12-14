//! The MCP tools of a Word document: reading it in numbered blocks and
//! planning a change as one [`WriterOp`].
//!
//! The names, descriptions and arguments are those of the desktop
//! application's tools (`aster_tools::find`), without the `document`
//! argument: a token belongs to one document. Blocks are numbered from 1 in
//! the body; a table is one block, its rows and cells are numbered from 1.
//!
//! A change is planned inside the room, on the document as it is at that
//! moment ([`WordPlanner`]), and always comes out as one `batch`, so that it
//! is one change and one step of undo that never joins a person's typing.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use aster_markdown::search::{Finder, Query};
use aster_tools::{Capability, ToolSpec};
use aster_writer::Document;
use serde_json::{Map, Value, json};

use super::apply::{Rec, Work, apply};
use super::ids::{IdNode, Ids};
use super::view::{block_view, info};
use super::wire::{
    BlockView, ListChoice, ListKindView, LookPatch, NewBlock, ParaPatch, ParaView, Place,
    StyleChoice, TableDo, ViewAlign, WriterBlocksResult, WriterInfo, WriterOp,
};
use crate::protocol::TextEdit;

/// What `initialize` says of a Word document.
pub const INSTRUCTIONS: &str = "Aster Office Web: one shared Word document, edited by people at the same time as you. Call get_outline or read_word first (blocks are numbered from 1; a table is one block, its rows and cells are numbered from 1), then change it with insert_paragraphs, replace_paragraphs, delete_blocks, find_and_replace, format_text or edit_table. Block numbers are those of the moment of the call: read again after anyone may have changed the document. Changes you make appear for everyone at once, without taking away what people are typing, and are listed in the document's history under this token's name; each call is one step in your own undo list, and a person can restore an earlier version to take it back, so call save_version before a large change. Pictures, headers, footers, footnotes and comments are kept as they are and cannot be edited here.";

/// The tools of a Word document taken from the catalogue of the desktop
/// application.
pub const NAMES: &[&str] = &[
    "read_word",
    "get_outline",
    "search_document",
    "insert_paragraphs",
    "replace_paragraphs",
    "delete_blocks",
    "find_and_replace",
    "format_text",
    "edit_table",
];

/// The catalogue entry of a tool of Word documents.
pub fn spec(name: &str) -> Option<&'static ToolSpec> {
    NAMES
        .contains(&name)
        .then(|| aster_tools::find(name))
        .flatten()
}

/// Whether a tool changes the document.
pub fn changes(spec: &ToolSpec) -> bool {
    spec.capability == Capability::Edit
}

/// The arguments of a tool as the catalogue has them, less `document`.
pub fn schema(spec: &ToolSpec) -> Value {
    let mut schema = spec.schema();
    if let Some(properties) = schema.get_mut("properties").and_then(Value::as_object_mut) {
        properties.remove("document");
    }
    if let Some(required) = schema.get_mut("required").and_then(Value::as_array_mut) {
        required.retain(|name| name != "document");
    }
    schema
}

/// What a tool wants to change, decided inside the room against the
/// document as it is at that moment.
pub type WordPlanner = Arc<dyn Fn(&Document, &Ids) -> Result<WordPlan, String> + Send + Sync>;

pub struct WordPlan {
    /// One change (a batch when there are several), `None` for nothing.
    pub op: Option<WriterOp>,
    /// What was done, as JSON text.
    pub said: String,
}

// --- Arguments ---

const MAX_TEXT: usize = 100_000;
const MAX_PARAGRAPHS: usize = 2_000;
const MAX_TABLE_ROWS: usize = 200;
const MAX_TABLE_COLUMNS: usize = 20;
const MAX_TABLE_CELLS: usize = 2_000;
const MAX_COUNT: usize = 50;
const DEFAULT_BLOCKS: usize = 60;
const MAX_BLOCKS: usize = 300;
const DEFAULT_ROWS: usize = 50;
const MAX_ROWS: usize = 200;
const MAX_FOUND: usize = 200;
const FOUND_CHARS: usize = 300;
/// The most changes one `batch` holds.
const MAX_BATCH: usize = 500;

fn number(args: &Value, key: &str) -> Result<Option<usize>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => match value.as_u64() {
            Some(n) if n >= 1 => Ok(Some(n as usize)),
            _ => Err(format!("`{key}` is a whole number from 1")),
        },
    }
}

fn need(args: &Value, key: &str) -> Result<usize, String> {
    number(args, key)?.ok_or_else(|| format!("`{key}` is needed"))
}

fn text<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(format!("`{key}` is a string")),
    }
}

fn need_text<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    text(args, key)?.ok_or_else(|| format!("`{key}` is needed and must be a string"))
}

fn flag(args: &Value, key: &str) -> Result<Option<bool>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(format!("`{key}` is true or false")),
    }
}

fn fresh_id() -> Result<String, String> {
    Ok(format!(
        "n{}",
        crate::ids::hex_of(&crate::ids::random_bytes(10)?)
    ))
}

// --- Views of the body ---

/// The top-level blocks of the body as views.
fn body_views(doc: &Document, ids: &Ids) -> Vec<BlockView> {
    doc.body
        .blocks
        .iter()
        .zip(&ids.body)
        .map(|(block, node)| block_view(doc, block, node))
        .collect()
}

fn para_text(p: &ParaView) -> String {
    p.spans.iter().map(|s| s.t.as_str()).collect()
}

fn units(text: &str) -> u64 {
    text.encode_utf16().count() as u64
}

fn has_object(block: &BlockView) -> bool {
    match block {
        BlockView::Para(p) => p.spans.iter().any(|s| s.obj.is_some()),
        BlockView::Table(t) => t
            .rows
            .iter()
            .flat_map(|r| &r.cells)
            .flat_map(|c| &c.blocks)
            .any(has_object),
    }
}

/// The text of the paragraphs of a cell, joined by line breaks.
fn cell_text(blocks: &[BlockView]) -> String {
    blocks
        .iter()
        .map(|b| match b {
            BlockView::Para(p) => para_text(p),
            BlockView::Table(_) => String::new(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Every paragraph below a block, nested ones included, in order.
fn paragraphs<'a>(block: &'a BlockView, out: &mut Vec<&'a ParaView>) {
    match block {
        BlockView::Para(p) => out.push(p),
        BlockView::Table(t) => {
            for cell in t.rows.iter().flat_map(|r| &r.cells) {
                for inner in &cell.blocks {
                    paragraphs(inner, out);
                }
            }
        }
    }
}

fn style_name<'a>(styles: &'a [StyleChoice], id: Option<&'a str>) -> Option<&'a str> {
    let id = id?;
    styles
        .iter()
        .find(|s| s.id == id)
        .map(|s| s.name.as_str())
        .or(Some(id))
}

fn plain(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The id of the style a model names (by name or id, without regard to
/// case and spaces).
fn style_id(styles: &[StyleChoice], wanted: &str) -> Result<String, String> {
    let key = plain(wanted);
    styles
        .iter()
        .find(|s| plain(&s.id) == key || plain(&s.name) == key)
        .map(|s| s.id.clone())
        .ok_or_else(|| {
            format!(
                "there is no paragraph style {wanted:?}; the styles are {}",
                styles
                    .iter()
                    .map(|s| format!("{:?}", s.name))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })
}

// --- Reading ---

fn para_json(number: usize, p: &ParaView, styles: &[StyleChoice]) -> Value {
    let mut out = Map::new();
    out.insert("block".into(), json!(number));
    out.insert("type".into(), json!("paragraph"));
    if let Some(name) = style_name(styles, p.style.as_deref()) {
        out.insert("style".into(), json!(name));
    }
    out.insert("text".into(), json!(para_text(p)));
    if let Some(level) = p.heading {
        out.insert("heading".into(), json!(level));
    }
    if let Some(list) = &p.list {
        out.insert(
            "list".into(),
            json!({
                "kind": match list.kind { ListKindView::Bullet => "bullet", ListKindView::Number => "numbered" },
                "level": list.level + 1,
                "label": list.label,
            }),
        );
    }
    if let Some(align) = p.align {
        out.insert(
            "align".into(),
            json!(match align {
                ViewAlign::Left => "left",
                ViewAlign::Center => "center",
                ViewAlign::Right => "right",
                ViewAlign::Justify => "justify",
            }),
        );
    }
    let links: Vec<Value> = p
        .spans
        .iter()
        .filter_map(|s| {
            s.link
                .as_ref()
                .map(|url| json!({ "text": s.t, "url": url }))
        })
        .collect();
    if !links.is_empty() {
        out.insert("links".into(), Value::Array(links));
    }
    let objects = p.spans.iter().filter(|s| s.obj.is_some()).count();
    if objects > 0 {
        out.insert("objects".into(), json!(objects));
    }
    Value::Object(out)
}

/// `read_word`: blocks from `start_block`, the answer of `writer.blocks`
/// for them and the info of the document.
pub fn wanted_range(args: &Value) -> Result<(u64, u64), String> {
    let start = number(args, "start_block")?.unwrap_or(1);
    let count = number(args, "max_blocks")?
        .unwrap_or(DEFAULT_BLOCKS)
        .min(MAX_BLOCKS);
    Ok(((start - 1) as u64, count as u64))
}

pub fn read_word(
    part: &WriterBlocksResult,
    info: &WriterInfo,
    args: &Value,
) -> Result<String, String> {
    let (from, _) = wanted_range(args)?;
    let start_row = number(args, "start_row")?.unwrap_or(1);
    let max_rows = number(args, "max_rows")?
        .unwrap_or(DEFAULT_ROWS)
        .min(MAX_ROWS);
    let mut blocks = Vec::new();
    for (i, block) in part.blocks.iter().enumerate() {
        let number = from as usize + i + 1;
        blocks.push(match block {
            BlockView::Para(p) => para_json(number, p, &info.styles),
            BlockView::Table(t) => {
                // Only the first block of a part is read from `start_row`.
                let first = if i == 0 { start_row - 1 } else { 0 };
                let rows: Vec<Value> = t
                    .rows
                    .iter()
                    .skip(first)
                    .take(max_rows)
                    .map(|row| {
                        Value::Array(
                            row.cells
                                .iter()
                                .map(|c| json!(cell_text(&c.blocks)))
                                .collect(),
                        )
                    })
                    .collect();
                let mut out = json!({
                    "block": number,
                    "type": "table",
                    "rows": t.rows.len(),
                    "columns": t.cols.len(),
                    "start_row": first + 1,
                    "cells": rows,
                });
                if first + max_rows < t.rows.len() {
                    out["next_row"] = json!(first + max_rows + 1);
                }
                out
            }
        });
    }
    let next = from as usize + part.blocks.len();
    let mut out = json!({
        "title": info.title,
        "change_number": part.seq,
        "blocks_total": part.total,
        "blocks": blocks,
        "styles": info.styles.iter().map(|s| &s.name).collect::<Vec<_>>(),
        "kept_unseen": {
            "headers_footers": info.kept.headers_footers,
            "footnotes": info.kept.footnotes,
            "comments": info.kept.comments,
            "tracked_changes": info.kept.tracked_changes,
            "drawings": info.kept.drawings,
        },
    });
    if (next as u64) < part.total {
        out["next_block"] = json!(next + 1);
    }
    Ok(out.to_string())
}

pub fn outline(blocks: &[BlockView]) -> String {
    let headings: Vec<Value> = blocks
        .iter()
        .enumerate()
        .filter_map(|(i, b)| match b {
            BlockView::Para(p) => p
                .heading
                .map(|level| json!({ "block": i + 1, "level": level, "text": para_text(p) })),
            BlockView::Table(_) => None,
        })
        .collect();
    json!({ "headings": headings }).to_string()
}

fn finder(query: &str, regex: bool, case_sensitive: bool) -> Result<Finder, String> {
    let query = Query {
        pattern: query.to_owned(),
        case_sensitive,
        whole_word: false,
        regex,
    };
    Finder::new(&query)
        .map_err(|error| format!("the regular expression does not compile: {error}"))?
        .ok_or_else(|| "nothing to look for".to_owned())
}

/// The byte ranges of the non-empty matches in a text.
fn found_in(finder: &Finder, text: &str) -> Vec<Range<usize>> {
    finder
        .find_all(text, &AtomicBool::new(false), |_| {})
        .map(|found| found.matches)
        .unwrap_or_default()
        .into_iter()
        .filter(|m| !m.is_empty())
        .collect()
}

pub fn search(blocks: &[BlockView], args: &Value) -> Result<String, String> {
    let finder = finder(
        need_text(args, "query")?,
        flag(args, "regex")?.unwrap_or(false),
        flag(args, "case_sensitive")?.unwrap_or(false),
    )?;
    let mut found = Vec::new();
    let mut count = 0usize;
    let mut look = |place: Value, text: &str| {
        let matches = found_in(&finder, text).len();
        if matches == 0 {
            return;
        }
        count += matches;
        if found.len() < MAX_FOUND {
            let shown: String = text.chars().take(FOUND_CHARS).collect();
            let mut entry = place;
            entry["text"] = json!(shown);
            entry["matches"] = json!(matches);
            found.push(entry);
        }
    };
    for (i, block) in blocks.iter().enumerate() {
        match block {
            BlockView::Para(p) => look(json!({ "block": i + 1 }), &para_text(p)),
            BlockView::Table(t) => {
                for (r, row) in t.rows.iter().enumerate() {
                    for (c, cell) in row.cells.iter().enumerate() {
                        look(
                            json!({ "block": i + 1, "row": r + 1, "cell": c + 1 }),
                            &cell_text(&cell.blocks),
                        );
                    }
                }
            }
        }
    }
    Ok(json!({ "matches": count, "found": found }).to_string())
}

// --- Planning ---

fn plan_of(ops: Vec<WriterOp>, said: Value) -> Result<WordPlan, String> {
    if ops.len() > MAX_BATCH {
        return Err(format!(
            "this would be {} changes at once; at most {MAX_BATCH} can be made in one call: do it in parts",
            ops.len()
        ));
    }
    let op = (!ops.is_empty()).then_some(WriterOp::Batch { ops });
    Ok(WordPlan {
        op,
        said: said.to_string(),
    })
}

/// The tool `name` with `args` as a change to plan inside the room.
pub fn planner(name: &str, args: &Value) -> Result<WordPlanner, String> {
    let args = args.clone();
    Ok(match name {
        "insert_paragraphs" => {
            let a = InsertArgs::read(&args)?;
            Arc::new(move |doc, ids| insert_paragraphs(doc, ids, &a))
        }
        "replace_paragraphs" => {
            let a = ReplaceArgs::read(&args)?;
            Arc::new(move |doc, ids| replace_paragraphs(doc, ids, &a))
        }
        "delete_blocks" => {
            let first = need(&args, "block")?;
            let last = number(&args, "end_block")?.unwrap_or(first);
            Arc::new(move |doc, ids| delete_blocks(doc, ids, first, last))
        }
        "find_and_replace" => {
            let a = FindArgs::read(&args)?;
            Arc::new(move |doc, ids| find_and_replace(doc, ids, &a))
        }
        "format_text" => {
            let a = FormatArgs::read(&args)?;
            Arc::new(move |doc, ids| format_text(doc, ids, &a))
        }
        "edit_table" => {
            let a = TableArgs::read(&args)?;
            Arc::new(move |doc, ids| edit_table(doc, ids, &a))
        }
        other => return Err(format!("there is no tool called {other}")),
    })
}

fn lines_of(text: &str) -> Result<Vec<String>, String> {
    if text.chars().count() > MAX_TEXT {
        return Err(format!("the text is at most {MAX_TEXT} characters"));
    }
    let lines: Vec<String> = text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .split('\n')
        .map(str::to_owned)
        .collect();
    if lines.len() > MAX_PARAGRAPHS {
        return Err(format!("the text is at most {MAX_PARAGRAPHS} paragraphs"));
    }
    Ok(lines)
}

fn block_at(views: &[BlockView], number: usize) -> Result<&BlockView, String> {
    views.get(number - 1).ok_or_else(|| {
        format!(
            "there is no block {number}; the document has {} blocks",
            views.len()
        )
    })
}

fn new_paragraph(text: &str, style: Option<String>) -> Result<NewBlock, String> {
    Ok(NewBlock::Para {
        id: fresh_id()?,
        text: (!text.is_empty()).then(|| text.to_owned()),
        style,
        look: None,
    })
}

struct InsertArgs {
    block: usize,
    after: bool,
    lines: Vec<String>,
    style: Option<String>,
}

impl InsertArgs {
    fn read(args: &Value) -> Result<Self, String> {
        let after = match text(args, "position")? {
            None | Some("after") => true,
            Some("before") => false,
            Some(_) => return Err("`position` is before or after".to_owned()),
        };
        Ok(InsertArgs {
            block: need(args, "block")?,
            after,
            lines: lines_of(need_text(args, "text")?)?,
            style: text(args, "style")?.map(str::to_owned),
        })
    }
}

fn insert_paragraphs(doc: &Document, ids: &Ids, a: &InsertArgs) -> Result<WordPlan, String> {
    let views = body_views(doc, ids);
    let anchor = block_at(&views, a.block)?.id().to_owned();
    let styles = info(doc, "", "", 0).styles;
    let style = a
        .style
        .as_deref()
        .map(|s| style_id(&styles, s))
        .transpose()?;
    let mut ops = Vec::new();
    let mut after = anchor;
    for chunk in a.lines.chunks(500) {
        let blocks = chunk
            .iter()
            .map(|line| new_paragraph(line, style.clone()))
            .collect::<Result<Vec<_>, _>>()?;
        let last = blocks.last().map(|b| b.id().to_owned()).unwrap_or_default();
        let at = if a.after {
            Place::After(after.clone())
        } else {
            Place::Before(after.clone())
        };
        ops.push(WriterOp::Add { at, blocks });
        if a.after {
            after = last;
        }
    }
    plan_of(
        ops,
        json!({ "inserted": a.lines.len(), "next_to_block": a.block }),
    )
}

/// The changes that make the paragraphs `old` hold `lines`: the first
/// paragraphs keep their look, the extra ones follow the last's style.
fn rewrite(old: &[&ParaView], lines: &[String]) -> Result<Vec<WriterOp>, String> {
    let mut ops = Vec::new();
    let mut extra: Vec<NewBlock> = Vec::new();
    let style = old.last().and_then(|p| p.style.clone());
    for (i, line) in lines.iter().enumerate() {
        match old.get(i) {
            Some(p) => {
                let (len, new) = (units(&para_text(p)), units(line));
                if len > 0 || new > 0 {
                    ops.push(WriterOp::Text {
                        block: p.id.clone(),
                        edits: vec![TextEdit {
                            at: 0,
                            del: len,
                            ins: line.clone(),
                        }],
                    });
                }
            }
            None => extra.push(new_paragraph(line, style.clone())?),
        }
    }
    if old.len() > lines.len() {
        ops.push(WriterOp::Remove {
            blocks: old[lines.len()..].iter().map(|p| p.id.clone()).collect(),
        });
    }
    let Some(last) = old.get(lines.len().min(old.len()).wrapping_sub(1)) else {
        return Ok(ops);
    };
    let mut after = last.id.clone();
    for chunk in extra.chunks(500) {
        let next = chunk.last().map(|b| b.id().to_owned()).unwrap_or_default();
        ops.push(WriterOp::Add {
            at: Place::After(after.clone()),
            blocks: chunk.to_vec(),
        });
        after = next;
    }
    Ok(ops)
}

struct ReplaceArgs {
    first: usize,
    last: usize,
    lines: Vec<String>,
}

impl ReplaceArgs {
    fn read(args: &Value) -> Result<Self, String> {
        let first = need(args, "block")?;
        let last = number(args, "end_block")?.unwrap_or(first);
        if last < first {
            return Err("`end_block` is not before `block`".to_owned());
        }
        Ok(ReplaceArgs {
            first,
            last,
            lines: lines_of(need_text(args, "text")?)?,
        })
    }
}

fn replace_paragraphs(doc: &Document, ids: &Ids, a: &ReplaceArgs) -> Result<WordPlan, String> {
    let views = body_views(doc, ids);
    block_at(&views, a.last)?;
    let mut old = Vec::new();
    for n in a.first..=a.last {
        match block_at(&views, n)? {
            BlockView::Table(_) => {
                return Err(format!("block {n} is a table: use edit_table"));
            }
            block @ BlockView::Para(p) => {
                if has_object(block) {
                    return Err(format!(
                        "block {n} holds a picture, footnote reference or other object: use find_and_replace to change its words"
                    ));
                }
                old.push(p);
            }
        }
    }
    let ops = rewrite(&old, &a.lines)?;
    plan_of(
        ops,
        json!({ "replaced_blocks": old.len(), "paragraphs": a.lines.len() }),
    )
}

fn delete_blocks(doc: &Document, ids: &Ids, first: usize, last: usize) -> Result<WordPlan, String> {
    if last < first {
        return Err("`end_block` is not before `block`".to_owned());
    }
    let views = body_views(doc, ids);
    block_at(&views, last)?;
    let mut blocks = Vec::new();
    for n in first..=last {
        let block = block_at(&views, n)?;
        if has_object(block) {
            return Err(format!(
                "block {n} holds a picture, footnote reference or other object and cannot be deleted here"
            ));
        }
        blocks.push(block.id().to_owned());
    }
    let count = blocks.len();
    plan_of(
        vec![WriterOp::Remove { blocks }],
        json!({ "deleted_blocks": count }),
    )
}

struct FindArgs {
    find: String,
    replace: String,
    case_sensitive: bool,
    limit: usize,
}

impl FindArgs {
    fn read(args: &Value) -> Result<Self, String> {
        if flag(args, "regex")?.unwrap_or(false) {
            return Err(
                "a Word document is searched for literal text: `regex` is not supported".to_owned(),
            );
        }
        let find = need_text(args, "find")?.to_owned();
        if find.is_empty() {
            return Err("`find` is empty".to_owned());
        }
        let replace = need_text(args, "replace")?.to_owned();
        if replace.contains('\n') || replace.contains('\r') {
            return Err("the replacement holds no line breaks".to_owned());
        }
        let all = flag(args, "all")?.unwrap_or(true);
        let limit = number(args, "limit")?.unwrap_or(usize::MAX);
        Ok(FindArgs {
            find,
            replace,
            case_sensitive: flag(args, "case_sensitive")?.unwrap_or(true),
            limit: if all { limit } else { 1 },
        })
    }
}

/// The UTF-16 ranges of the spans that are objects.
fn object_ranges(p: &ParaView) -> Vec<Range<u64>> {
    let mut at = 0;
    let mut out = Vec::new();
    for span in &p.spans {
        let end = at + units(&span.t);
        if span.obj.is_some() {
            out.push(at..end);
        }
        at = end;
    }
    out
}

/// The matches in a paragraph as UTF-16 ranges, those that touch an object
/// left out.
fn matches_in_para(finder: &Finder, p: &ParaView) -> Vec<Range<u64>> {
    let text = para_text(p);
    let objects = object_ranges(p);
    found_in(finder, &text)
        .into_iter()
        .map(|m| units(&text[..m.start])..units(&text[..m.end]))
        .filter(|m| !objects.iter().any(|o| o.start < m.end && m.start < o.end))
        .collect()
}

fn find_and_replace(doc: &Document, ids: &Ids, a: &FindArgs) -> Result<WordPlan, String> {
    let views = body_views(doc, ids);
    let finder = finder(&a.find, false, a.case_sensitive)?;
    let mut all = Vec::new();
    for block in &views {
        paragraphs(block, &mut all);
    }
    let mut ops = Vec::new();
    let mut count = 0usize;
    for p in all {
        let room = a.limit.saturating_sub(count);
        if room == 0 {
            break;
        }
        let matches: Vec<Range<u64>> = matches_in_para(&finder, p).into_iter().take(room).collect();
        if matches.is_empty() {
            continue;
        }
        count += matches.len();
        // Matches that touch go in one edit.
        let mut edits: Vec<TextEdit> = Vec::new();
        for m in matches {
            match edits.last_mut() {
                Some(last) if last.at + last.del == m.start => {
                    last.del += m.end - m.start;
                    last.ins.push_str(&a.replace);
                }
                _ => edits.push(TextEdit {
                    at: m.start,
                    del: m.end - m.start,
                    ins: a.replace.clone(),
                }),
            }
        }
        ops.push(WriterOp::Text {
            block: p.id.clone(),
            edits,
        });
    }
    plan_of(ops, json!({ "replaced": count }))
}

// --- format_text ---

fn colour(name: &str) -> Option<&'static str> {
    Some(match name.to_ascii_lowercase().as_str() {
        "red" => "#c00000",
        "green" => "#00a000",
        "blue" => "#0050c0",
        "yellow" => "#ffff00",
        "orange" => "#ff8000",
        "purple" => "#7030a0",
        "gray" | "grey" => "#808080",
        "black" => "#000000",
        "white" => "#ffffff",
        _ => return None,
    })
}

fn colour_arg(args: &Value, key: &str) -> Result<Option<Option<String>>, String> {
    match text(args, key)? {
        None => Ok(None),
        Some("none") => Ok(Some(None)),
        Some(name) => {
            if let Some(hex) = colour(name) {
                return Ok(Some(Some(hex.to_owned())));
            }
            let digits = name.strip_prefix('#').unwrap_or("");
            if digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()) {
                Ok(Some(Some(name.to_ascii_lowercase())))
            } else {
                Err(format!("`{key}` is #RRGGBB, a colour name or \"none\""))
            }
        }
    }
}

struct FormatArgs {
    first: usize,
    last: usize,
    cell: Option<(usize, usize)>,
    phrase: Option<String>,
    case_sensitive: bool,
    look: LookPatch,
    style: Option<String>,
    align: Option<ViewAlign>,
    list: Option<Option<ListChoice>>,
}

impl FormatArgs {
    fn read(args: &Value) -> Result<Self, String> {
        let first = need(args, "block")?;
        let last = number(args, "end_block")?.unwrap_or(first);
        if last < first {
            return Err("`end_block` is not before `block`".to_owned());
        }
        let row = number(args, "row")?;
        let cell = match row {
            Some(row) => Some((row, number(args, "cell")?.unwrap_or(1))),
            None if args.get("cell").is_some() => return Err("`cell` goes with `row`".to_owned()),
            None => None,
        };
        let look = LookPatch {
            b: flag(args, "bold")?,
            i: flag(args, "italic")?,
            u: flag(args, "underline")?,
            s: flag(args, "strikethrough")?,
            color: colour_arg(args, "color")?,
            bg: colour_arg(args, "highlight")?,
            size: match args.get("size") {
                None | Some(Value::Null) => None,
                Some(v) => match v.as_f64() {
                    Some(size) if (1.0..=1000.0).contains(&size) => Some(size),
                    _ => return Err("`size` is a number of points".to_owned()),
                },
            },
            font: match text(args, "font")? {
                Some("default") => {
                    return Err(
                        "`font` \"default\" is not supported here: name a typeface".to_owned()
                    );
                }
                other => other.map(str::to_owned),
            },
            link: text(args, "link")?.map(|url| (!url.is_empty()).then(|| url.to_owned())),
            ..LookPatch::default()
        };
        let align = match text(args, "align")? {
            None => None,
            Some("left") => Some(ViewAlign::Left),
            Some("center") => Some(ViewAlign::Center),
            Some("right") => Some(ViewAlign::Right),
            Some("justify") => Some(ViewAlign::Justify),
            Some(_) => return Err("`align` is left, center, right or justify".to_owned()),
        };
        let list = match text(args, "list")? {
            None => None,
            Some("bullet") => Some(Some(ListChoice::Bullet)),
            Some("numbered") => Some(Some(ListChoice::Number)),
            Some("none") => Some(None),
            Some(_) => return Err("`list` is bullet, numbered or none".to_owned()),
        };
        let style = text(args, "style")?.map(str::to_owned);
        let phrase = text(args, "phrase")?.map(str::to_owned);
        if look.is_empty() && style.is_none() && align.is_none() && list.is_none() {
            return Err("give at least one setting to change".to_owned());
        }
        if phrase.is_some() && (style.is_some() || align.is_some() || list.is_some()) {
            return Err(
                "style, align and list are for whole paragraphs: leave `phrase` out".to_owned(),
            );
        }
        if phrase.as_deref() == Some("") {
            return Err("`phrase` is empty".to_owned());
        }
        Ok(FormatArgs {
            first,
            last,
            cell,
            phrase,
            case_sensitive: flag(args, "case_sensitive")?.unwrap_or(true),
            look,
            style,
            align,
            list,
        })
    }
}

fn format_text(doc: &Document, ids: &Ids, a: &FormatArgs) -> Result<WordPlan, String> {
    let views = body_views(doc, ids);
    block_at(&views, a.last)?;
    let mut targets: Vec<&ParaView> = Vec::new();
    for n in a.first..=a.last {
        let block = block_at(&views, n)?;
        match (block, a.cell) {
            (BlockView::Para(p), None) => targets.push(p),
            (BlockView::Para(_), Some(_)) => {
                return Err(format!(
                    "block {n} is a paragraph, not a table: leave out `row`"
                ));
            }
            (BlockView::Table(_), None) => {
                return Err(format!("block {n} is a table: give `row` and `cell`"));
            }
            (BlockView::Table(t), Some((row, cell))) => {
                let found = t
                    .rows
                    .get(row - 1)
                    .and_then(|r| r.cells.get(cell - 1))
                    .ok_or_else(|| format!("block {n} has no cell {cell} in row {row}"))?;
                for inner in &found.blocks {
                    paragraphs(inner, &mut targets);
                }
            }
        }
    }
    let styles = info(doc, "", "", 0).styles;
    let style = a
        .style
        .as_deref()
        .map(|s| style_id(&styles, s))
        .transpose()?;
    let mut ops = Vec::new();
    let mut touched = 0usize;
    if !a.look.is_empty() {
        let finder = a
            .phrase
            .as_deref()
            .map(|p| finder(p, false, a.case_sensitive))
            .transpose()?;
        for p in &targets {
            let ranges = match &finder {
                Some(finder) => matches_in_para(finder, p),
                None => {
                    let len = units(&para_text(p));
                    std::iter::once(0..len).filter(|r| !r.is_empty()).collect()
                }
            };
            for range in ranges {
                touched += 1;
                ops.push(WriterOp::Look {
                    block: p.id.clone(),
                    from: range.start,
                    to: range.end,
                    set: a.look.clone(),
                });
            }
        }
    }
    let para = ParaPatch {
        style,
        align: a.align,
        list: a.list,
        ..ParaPatch::default()
    };
    if !para.is_empty() {
        touched += targets.len();
        ops.push(WriterOp::Para {
            blocks: targets.iter().map(|p| p.id.clone()).collect(),
            set: para,
        });
    }
    plan_of(ops, json!({ "formatted": touched }))
}

// --- edit_table ---

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Insert,
    SetCell,
    InsertRow,
    DeleteRow,
    InsertColumn,
    DeleteColumn,
}

struct TableArgs {
    action: Action,
    block: usize,
    row: Option<usize>,
    cell: Option<usize>,
    after: bool,
    count: usize,
    lines: Vec<String>,
    cells: Vec<Vec<String>>,
}

impl TableArgs {
    fn read(args: &Value) -> Result<Self, String> {
        let action = match need_text(args, "action")? {
            "insert" => Action::Insert,
            "set_cell" => Action::SetCell,
            "insert_row" => Action::InsertRow,
            "delete_row" => Action::DeleteRow,
            "insert_column" => Action::InsertColumn,
            "delete_column" => Action::DeleteColumn,
            _ => {
                return Err("`action` is insert, set_cell, insert_row, delete_row, insert_column or delete_column".to_owned());
            }
        };
        let after = match text(args, "position")? {
            None | Some("after") => true,
            Some("before") => false,
            Some(_) => return Err("`position` is before or after".to_owned()),
        };
        let count = number(args, "count")?.unwrap_or(1);
        if count > MAX_COUNT {
            return Err(format!("`count` is at most {MAX_COUNT}"));
        }
        let mut cells = Vec::new();
        if action == Action::Insert {
            let rows = args
                .get("cells")
                .and_then(Value::as_array)
                .ok_or("`cells` is needed for insert: an array of rows of cell texts")?;
            if rows.is_empty() || rows.len() > MAX_TABLE_ROWS {
                return Err(format!("`cells` has 1 to {MAX_TABLE_ROWS} rows"));
            }
            for row in rows {
                let row = row.as_array().ok_or("each row of `cells` is an array")?;
                if row.is_empty() || row.len() > MAX_TABLE_COLUMNS {
                    return Err(format!(
                        "a row of `cells` has 1 to {MAX_TABLE_COLUMNS} cells"
                    ));
                }
                cells.push(
                    row.iter()
                        .map(|v| match v {
                            Value::String(s) => Ok(s.clone()),
                            Value::Number(n) => Ok(n.to_string()),
                            Value::Bool(b) => Ok(b.to_string()),
                            Value::Null => Ok(String::new()),
                            _ => Err("a cell text is a string".to_owned()),
                        })
                        .collect::<Result<Vec<_>, String>>()?,
                );
            }
            if cells.iter().map(Vec::len).sum::<usize>() > MAX_TABLE_CELLS {
                return Err(format!("`cells` has at most {MAX_TABLE_CELLS} cells"));
            }
        }
        let lines = if action == Action::SetCell {
            lines_of(need_text(args, "text")?)?
        } else {
            Vec::new()
        };
        Ok(TableArgs {
            action,
            block: need(args, "block")?,
            row: number(args, "row")?,
            cell: number(args, "cell")?,
            after,
            count,
            lines,
            cells,
        })
    }
}

/// The column of cell `cell` of a row: the widths of the cells before it.
fn column_of(row: &super::wire::TableRowView, cell: usize) -> Result<(u64, u64), String> {
    let mut at = 0u64;
    for (i, c) in row.cells.iter().enumerate() {
        let span = u64::from(c.span.unwrap_or(1));
        if i + 1 == cell {
            return Ok((at, span));
        }
        at += span;
    }
    Err(format!("the row has {} cells, not {cell}", row.cells.len()))
}

fn edit_table(doc: &Document, ids: &Ids, a: &TableArgs) -> Result<WordPlan, String> {
    let views = body_views(doc, ids);
    let block = block_at(&views, a.block)?;
    if a.action == Action::Insert {
        return insert_table(doc, ids, block.id(), a);
    }
    let BlockView::Table(table) = block else {
        return Err(format!("block {} is not a table", a.block));
    };
    let row_number = a.row.unwrap_or(1);
    let row = table
        .rows
        .get(row_number - 1)
        .ok_or_else(|| format!("the table has {} rows, not {row_number}", table.rows.len()))?;
    let rows_op = |at: u64, count: u64, action| WriterOp::Rows {
        table: table.id.clone(),
        at,
        count,
        action,
    };
    let columns_op = |at: u64, count: u64, action| WriterOp::Columns {
        table: table.id.clone(),
        at,
        count,
        action,
    };
    let (ops, said) = match a.action {
        Action::Insert => unreachable!("handled above"),
        Action::SetCell => {
            let cell_number = a.cell.unwrap_or(1);
            let cell = row.cells.get(cell_number - 1).ok_or_else(|| {
                format!(
                    "row {row_number} has {} cells, not {cell_number}",
                    row.cells.len()
                )
            })?;
            let mut old = Vec::new();
            for inner in &cell.blocks {
                match inner {
                    BlockView::Para(p) if !has_object(inner) => old.push(p),
                    _ => {
                        return Err(
                            "this cell holds a picture, an object or a nested table".to_owned()
                        );
                    }
                }
            }
            (
                rewrite(&old, &a.lines)?,
                json!({ "set_cell": [a.block, row_number, cell_number] }),
            )
        }
        Action::InsertRow => {
            let at = if a.after { row_number } else { row_number - 1 } as u64;
            (
                vec![rows_op(at, a.count as u64, TableDo::Insert)],
                json!({ "inserted_rows": a.count }),
            )
        }
        Action::DeleteRow => {
            if table.rows.len() == 1 {
                return Err("a table keeps one row: use delete_blocks to delete it".to_owned());
            }
            (
                vec![rows_op(row_number as u64 - 1, 1, TableDo::Delete)],
                json!({ "deleted_row": row_number }),
            )
        }
        Action::InsertColumn => {
            let (column, span) = column_of(row, a.cell.unwrap_or(1))?;
            let at = if a.after { column + span } else { column };
            (
                vec![columns_op(at, a.count as u64, TableDo::Insert)],
                json!({ "inserted_columns": a.count }),
            )
        }
        Action::DeleteColumn => {
            if table.cols.len() == 1 {
                return Err("a table keeps one column: use delete_blocks to delete it".to_owned());
            }
            let (column, _) = column_of(row, a.cell.unwrap_or(1))?;
            (
                vec![columns_op(column, 1, TableDo::Delete)],
                json!({ "deleted_column": column + 1 }),
            )
        }
    };
    plan_of(ops, said)
}

/// A new table next to a block, filled with the texts of `a.cells`. The
/// ids of its cells are those the room will make: found by making the
/// table in a copy.
fn insert_table(
    doc: &Document,
    ids: &Ids,
    anchor: &str,
    a: &TableArgs,
) -> Result<WordPlan, String> {
    let rows = a.cells.len();
    let cols = a.cells.iter().map(Vec::len).max().unwrap_or(1);
    let filled = a.cells.iter().flatten().filter(|t| !t.is_empty()).count();
    if filled + 1 > MAX_BATCH {
        return Err(format!(
            "at most {} cells with text can be filled in at once: insert the table in parts, or fill the rest with edit_table set_cell",
            MAX_BATCH - 1
        ));
    }
    let id = fresh_id()?;
    let at = if a.after {
        Place::After(anchor.to_owned())
    } else {
        Place::Before(anchor.to_owned())
    };
    let add = WriterOp::Add {
        at,
        blocks: vec![NewBlock::Table {
            id: id.clone(),
            rows: rows as u32,
            cols: cols as u32,
        }],
    };
    let mut work = Work {
        doc: doc.clone(),
        ids: ids.clone(),
    };
    let mut rec = Rec::new(&work, &add);
    apply(&mut work, &add, &mut rec, &HashSet::new()).map_err(|e| e.message)?;
    let node = work
        .ids
        .find(&id)
        .and_then(|steps| work.ids.node(&steps).cloned())
        .ok_or("the table was not made")?;
    let IdNode::Table(_, node_rows) = node else {
        return Err("the table was not made".to_owned());
    };
    let mut ops = vec![add];
    for (r, row) in a.cells.iter().enumerate() {
        for (c, cell_text) in row.iter().enumerate() {
            if cell_text.is_empty() {
                continue;
            }
            let Some(IdNode::Para(para)) = node_rows
                .get(r)
                .and_then(|row| row.get(c))
                .and_then(|cell| cell.first())
            else {
                return Err("a cell of the new table is not a paragraph".to_owned());
            };
            ops.push(WriterOp::Text {
                block: para.to_string(),
                edits: vec![TextEdit {
                    at: 0,
                    del: 0,
                    ins: cell_text.replace(['\r', '\n'], " "),
                }],
            });
        }
    }
    plan_of(
        ops,
        json!({ "inserted_table": { "rows": rows, "columns": cols } }),
    )
}
