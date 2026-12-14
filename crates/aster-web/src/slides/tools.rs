//! The MCP tools of a presentation: reading it slide by slide and planning
//! a change as one `batch` of [`SlidesOp`]s.
//!
//! The names, descriptions and arguments are those of the desktop
//! application's tools (`aster_tools::find`), without the `document`
//! argument: a token belongs to one document. Slides are numbered from 1.
//! Shapes are named by the handle `read_slides` gives: `s` and the shape's
//! id, which stays the same when other things change (the words `title` and
//! `body` name the slide's placeholders too).
//!
//! A change is planned inside the room, on the presentation as it is at that
//! moment ([`SlidesPlanner`]), and always comes out as one `batch`, so that
//! it is one change and one step of undo that never joins a person's typing.

use std::sync::Arc;

use aster_slides::{Role, Slide};
use aster_tools::{Capability, ToolSpec};
use serde_json::{Map, Value, json};

use super::apply::apply;
use super::file::MIN_CLIENT_ID;
use super::view::{px, slide_view};
use super::wire::{
    Align, CellRef, NewKind, NewShape, ParaSet, PlaceholderKind, ShapeKind, ShapeSet, ShapeView,
    SlideView, SlidesInfo, SlidesOp, SpanSet,
};
use super::work::{Work, own_ids};
use crate::error::ApiError;

/// What `initialize` says of a presentation.
pub const INSTRUCTIONS: &str = "Aster Office Web: one shared presentation, edited by people at the same time as you. Call get_outline or read_slides first (slides are numbered from 1; shapes have handles like \"s12\" that read_slides gives, and \"title\" and \"body\" name a slide's placeholders), then change it with add_slide, edit_slides, set_slide_text, format_slide_text, add_shape, move_shape, delete_shape or set_table_cells. Slide numbers are those of the moment of the call: read again after anyone may have changed the presentation. Changes you make appear for everyone at once, without taking away what people are typing, and are listed in the document's history under this token's name; each call is one step in your own undo list, and a person can restore an earlier version to take it back, so call save_version before a large change. Pictures, charts, transitions and animations are kept as they are and cannot be edited here.";

/// The tools of a presentation taken from the catalogue of the desktop
/// application (`list_versions` and `save_version` are shared by all kinds).
pub const NAMES: &[&str] = &[
    "read_slides",
    "get_outline",
    "search_document",
    "add_slide",
    "edit_slides",
    "set_slide_text",
    "format_slide_text",
    "add_shape",
    "move_shape",
    "delete_shape",
    "set_table_cells",
];

/// The catalogue entry of a tool of presentations.
pub fn spec(name: &str) -> Option<&'static ToolSpec> {
    NAMES
        .contains(&name)
        .then(|| aster_tools::find(name))
        .flatten()
}

/// Whether a tool changes the presentation.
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

/// What a tool decided to do to a presentation: one change (a `batch` when
/// it does several things), or nothing, and what to tell the model (JSON).
pub struct SlidesPlan {
    pub op: Option<SlidesOp>,
    pub said: String,
}

/// Reads the presentation and decides at one moment, inside the room.
pub type SlidesPlanner = Arc<dyn Fn(&Work) -> Result<SlidesPlan, String> + Send + Sync>;

// --- Limits ---

const DEFAULT_SLIDES: usize = 20;
const MAX_SLIDES: usize = 100;
const DEFAULT_ROWS: usize = 30;
const MAX_ROWS: usize = 100;
const MAX_COLUMNS: usize = 30;
const PARAGRAPH_READ: usize = 2_000;
const CELL_READ: usize = 200;
const NOTES_READ: usize = 6_000;
const MAX_TEXT: usize = 100_000;
const MAX_PARAGRAPHS: usize = 2_000;
const MAX_CELLS: usize = 2_000;
const MAX_FOUND: usize = 200;
const FOUND_CHARS: usize = 200;
const MAX_POINTS: f64 = 50_000.0;
/// Points in one CSS pixel of the views.
const POINTS_PER_PX: f64 = 0.75;

// --- Arguments ---

fn number(args: &Value, key: &str, min: u64) -> Result<Option<usize>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => match value.as_u64() {
            Some(n) if n >= min => Ok(Some(n as usize)),
            _ => Err(format!("`{key}` is a whole number from {min}")),
        },
    }
}

fn text<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(format!("`{key}` is a string")),
    }
}

fn flag(args: &Value, key: &str) -> Result<Option<bool>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(format!("`{key}` is true or false")),
    }
}

fn clean(text: &str, key: &str) -> Result<String, String> {
    if text.chars().count() > MAX_TEXT {
        return Err(format!("`{key}` is at most {MAX_TEXT} characters"));
    }
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

/// Paragraphs: each a string or `{text, level}` (level 1 to 9).
fn paragraphs_arg(args: &Value, key: &str) -> Result<Vec<(String, Option<u32>)>, String> {
    let Some(list) = args.get(key).filter(|v| !v.is_null()) else {
        return Ok(Vec::new());
    };
    let list = list
        .as_array()
        .ok_or_else(|| format!("`{key}` is a list of paragraphs"))?;
    if list.len() > MAX_PARAGRAPHS {
        return Err(format!("`{key}` has at most {MAX_PARAGRAPHS} paragraphs"));
    }
    let mut total = 0;
    let mut out = Vec::new();
    for item in list {
        let (text, level) = match item {
            Value::String(s) => (s.as_str(), None),
            Value::Object(o) => {
                let text = o
                    .get("text")
                    .and_then(Value::as_str)
                    .ok_or_else(|| format!("a paragraph of `{key}` needs a `text`"))?;
                let level = match o.get("level") {
                    None | Some(Value::Null) => None,
                    Some(l) => match l.as_u64() {
                        Some(n @ 1..=9) => Some(n as u32 - 1),
                        _ => return Err("`level` is from 1 (top) to 9".to_owned()),
                    },
                };
                (text, level)
            }
            _ => {
                return Err(format!(
                    "a paragraph of `{key}` is a string or {{text, level}}"
                ));
            }
        };
        let text = clean(text, key)?;
        total += text.chars().count();
        if total > MAX_TEXT {
            return Err(format!("`{key}` is at most {MAX_TEXT} characters"));
        }
        out.push((text, level));
    }
    Ok(out)
}

fn para_set(text: &str, level: Option<u32>) -> ParaSet {
    ParaSet {
        level,
        spans: if text.is_empty() {
            Vec::new()
        } else {
            vec![SpanSet {
                t: text.to_owned(),
                ..SpanSet::default()
            }]
        },
        ..ParaSet::default()
    }
}

/// A frame in points: any part may be left out.
#[derive(Clone, Copy, Default)]
struct Frame {
    x: Option<f64>,
    y: Option<f64>,
    width: Option<f64>,
    height: Option<f64>,
}

fn frame_arg(args: &Value) -> Result<Option<Frame>, String> {
    let Some(frame) = args.get("frame").filter(|f| !f.is_null()) else {
        return Ok(None);
    };
    let object = frame.as_object().ok_or("`frame` is an object")?;
    let one = |key: &str, min: f64| -> Result<Option<f64>, String> {
        match object.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => match v.as_f64() {
                Some(n) if n.is_finite() && n.abs() <= MAX_POINTS && n >= min => Ok(Some(n)),
                _ => Err(format!("`frame.{key}` is a number of points")),
            },
        }
    };
    Ok(Some(Frame {
        x: one("x", -MAX_POINTS)?,
        y: one("y", -MAX_POINTS)?,
        width: one("width", 0.0)?,
        height: one("height", 0.0)?,
    }))
}

fn slide_number(args: &Value, key: &str, total: usize) -> Result<usize, String> {
    let n = number(args, key, 1)?.ok_or_else(|| format!("`{key}` is needed"))?;
    if n > total {
        return Err(format!(
            "there is no slide {n}; the presentation has {total} slides"
        ));
    }
    Ok(n)
}

/// A slide by its number, from 1.
fn slide_at(work: &Work, number: usize) -> Result<&Arc<Slide>, String> {
    work.slides.get(number - 1).ok_or_else(|| {
        format!(
            "there is no slide {number}; the presentation has {} slides",
            work.slides.len()
        )
    })
}

fn view_of(work: &Work, slide: &Slide) -> SlideView {
    slide_view(work.head.layouts.len(), slide)
}

fn slide_id(slide: &Slide) -> u32 {
    slide.id as u32
}

// --- Handles ---

/// The handle of a shape.
pub fn handle(shape: &ShapeView) -> String {
    format!("s{}", shape.id)
}

/// The shape a handle (or `title`, `body`) names on a slide.
fn find_shape<'a>(view: &'a SlideView, number: usize, name: &str) -> Result<&'a ShapeView, String> {
    let name = name.trim();
    let own = &view.shapes;
    let found = match name {
        "title" => own
            .iter()
            .find(|s| s.placeholder == Some(PlaceholderKind::Title) && s.text.is_some()),
        "body" => own.iter().find(|s| {
            s.placeholder == Some(PlaceholderKind::Body)
                && s.text.is_some()
                && s.kind == ShapeKind::Shape
        }),
        _ => name
            .strip_prefix('s')
            .and_then(|id| id.parse::<u32>().ok())
            .and_then(|id| own.iter().find(|s| s.id == id)),
    };
    found.ok_or_else(|| {
        let listed: Vec<String> = own
            .iter()
            .take(40)
            .map(|s| format!("{} ({})", handle(s), kind_name(s)))
            .collect();
        if listed.is_empty() {
            format!("slide {number} has no shape `{name}`: it has no shapes of its own")
        } else {
            format!(
                "slide {number} has no shape `{name}`; its shapes are {}",
                listed.join(", ")
            )
        }
    })
}

fn handle_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    text(args, key)?.ok_or_else(|| {
        format!("`{key}` is needed (the web has no selection): name a shape by a handle from read_slides")
    })
}

fn kind_name(shape: &ShapeView) -> &'static str {
    match shape.kind {
        ShapeKind::Table => "table",
        ShapeKind::Picture => "picture",
        ShapeKind::Line => "line",
        ShapeKind::Chart => "chart",
        ShapeKind::Other => "other",
        ShapeKind::Shape => match shape.placeholder {
            Some(PlaceholderKind::Title) => "title",
            Some(PlaceholderKind::Body) => "body",
            Some(PlaceholderKind::Footer) => "footer",
            Some(PlaceholderKind::Other) => "shape",
            None if shape.fill.is_none() && shape.line.is_none() => "text_box",
            None => "shape",
        },
    }
}

// --- Reading ---

fn para_text(para: &super::wire::SlidePara) -> String {
    para.spans.iter().map(|s| s.t.as_str()).collect()
}

/// A paragraph as the desktop lists it: two spaces of indent per level,
/// then the bullet or number, then the text.
fn para_line(para: &super::wire::SlidePara) -> String {
    let mut line = "  ".repeat(para.level as usize);
    if let Some(mark) = &para.mark {
        line.push_str(mark);
        line.push(' ');
    }
    line.push_str(&para_text(para));
    line
}

fn cut(text: &str, max: usize) -> (String, bool) {
    if text.chars().count() <= max {
        return (text.to_owned(), false);
    }
    (text.chars().take(max).collect(), true)
}

fn title_of(view: &SlideView) -> String {
    view.shapes
        .iter()
        .find(|s| s.placeholder == Some(PlaceholderKind::Title))
        .and_then(|s| s.text.as_ref())
        .map(|t| t.paras.iter().map(para_text).collect::<Vec<_>>().join(" "))
        .unwrap_or_default()
}

fn round(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn points(px: f64) -> f64 {
    round(px * POINTS_PER_PX)
}

/// `read_slides`: `part` holds the slides from `start` (counting from 1).
pub fn read_slides(
    info: &SlidesInfo,
    part: &[SlideView],
    start: usize,
    total: u64,
    args: &Value,
) -> Result<String, String> {
    let notes = flag(args, "notes")?.unwrap_or(true);
    let frames = flag(args, "frames")?.unwrap_or(false);
    let empties = flag(args, "empty_placeholders")?.unwrap_or(false);
    let max_rows = number(args, "max_rows", 1)?
        .unwrap_or(DEFAULT_ROWS)
        .min(MAX_ROWS);
    let mut slides = Vec::new();
    for (i, view) in part.iter().enumerate() {
        let mut shapes = Vec::new();
        let mut empty = 0;
        for shape in &view.shapes {
            let blank = shape.placeholder.is_some()
                && shape
                    .text
                    .as_ref()
                    .is_some_and(|t| t.paras.iter().all(|p| para_text(p).is_empty()));
            if blank && !empties {
                empty += 1;
                continue;
            }
            let mut one = Map::new();
            one.insert("handle".into(), json!(handle(shape)));
            one.insert("kind".into(), json!(kind_name(shape)));
            if let Some(body) = shape.text.as_ref().filter(|_| shape.table.is_none()) {
                let mut cut_any = false;
                let lines: Vec<String> = body
                    .paras
                    .iter()
                    .take(100)
                    .map(|p| {
                        let (line, was) = cut(&para_line(p), PARAGRAPH_READ);
                        cut_any |= was;
                        line
                    })
                    .collect();
                if body.paras.len() > 100 {
                    cut_any = true;
                }
                one.insert("text".into(), json!(lines));
                if cut_any {
                    one.insert("note".into(), json!("long text was cut"));
                }
                let links: Vec<Value> = body
                    .paras
                    .iter()
                    .flat_map(|p| p.spans.iter())
                    .filter_map(|s| {
                        s.link
                            .as_ref()
                            .map(|l| json!({ "text": cut(&s.t, 80).0, "link": cut(l, 300).0 }))
                    })
                    .take(20)
                    .collect();
                if !links.is_empty() {
                    one.insert("links".into(), json!(links));
                }
            }
            if let Some(table) = &shape.table {
                let rows: Vec<Vec<String>> = table
                    .rows
                    .iter()
                    .take(max_rows)
                    .map(|row| {
                        row.cells
                            .iter()
                            .take(MAX_COLUMNS)
                            .map(|c| {
                                let joined = c
                                    .text
                                    .paras
                                    .iter()
                                    .map(para_text)
                                    .collect::<Vec<_>>()
                                    .join("\n");
                                cut(&joined, CELL_READ).0
                            })
                            .collect()
                    })
                    .collect();
                one.insert("rows".into(), json!(table.rows.len()));
                one.insert("columns".into(), json!(table.cols.len()));
                one.insert("cells".into(), json!(rows));
                if table.rows.len() > max_rows {
                    one.insert(
                        "note".into(),
                        json!(format!("only the first {max_rows} rows are listed")),
                    );
                }
            }
            if let Some(label) = &shape.label {
                one.insert("label".into(), json!(label));
            }
            if let Some(group) = shape.group {
                one.insert("group".into(), json!(format!("g{group}")));
            }
            if frames {
                one.insert(
                    "frame".into(),
                    json!({
                        "x": points(shape.x),
                        "y": points(shape.y),
                        "width": points(shape.w),
                        "height": points(shape.h),
                    }),
                );
            }
            shapes.push(Value::Object(one));
        }
        let mut slide = Map::new();
        slide.insert("number".into(), json!(start + i));
        if view.hidden == Some(true) {
            slide.insert("hidden".into(), json!(true));
        }
        if let Some(layout) = view.layout {
            slide.insert("layout".into(), json!(layout));
        }
        slide.insert("title".into(), json!(title_of(view)));
        slide.insert("shapes".into(), json!(shapes));
        if empty > 0 {
            slide.insert("empty_placeholders".into(), json!(empty));
        }
        if notes && !view.notes.is_empty() {
            let (text, was) = cut(&view.notes, NOTES_READ);
            slide.insert("notes".into(), json!(text));
            if was {
                slide.insert("notes_cut".into(), json!(true));
            }
        }
        slides.push(Value::Object(slide));
    }
    let layouts: Vec<Value> = info
        .layouts
        .iter()
        .map(|l| json!({ "number": l.id, "name": l.name }))
        .collect();
    let next = start + part.len();
    let mut out = json!({
        "slide_size": { "width": points(info.size.width), "height": points(info.size.height) },
        "layouts": layouts,
        "total_slides": total,
        "slides": slides,
    });
    if !part.is_empty() && (next as u64) <= total {
        out["next_start_slide"] = json!(next);
    }
    Ok(out.to_string())
}

/// The first and the count `read_slides` asks for.
pub fn wanted_range(args: &Value) -> Result<(u64, u64), String> {
    let start = number(args, "start_slide", 1)?.unwrap_or(1);
    let count = number(args, "max_slides", 1)?
        .unwrap_or(DEFAULT_SLIDES)
        .min(MAX_SLIDES);
    Ok((start as u64 - 1, count as u64))
}

/// `get_outline`: every slide's number and title.
pub fn outline(slides: &[SlideView]) -> String {
    if slides.is_empty() {
        return "The presentation has no slides.".to_owned();
    }
    slides
        .iter()
        .enumerate()
        .map(|(i, view)| {
            let title = title_of(view);
            let title = if title.is_empty() {
                "(no title)"
            } else {
                &title
            };
            let hidden = if view.hidden == Some(true) {
                " (hidden)"
            } else {
                ""
            };
            format!("{}. {title}{hidden}", i + 1)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `search_document`: literal text in shapes, table cells and notes.
pub fn search(slides: &[SlideView], args: &Value) -> Result<String, String> {
    let query = text(args, "query")?.ok_or("`query` is needed")?;
    if query.is_empty() {
        return Err("`query` is empty".to_owned());
    }
    if flag(args, "regex")? == Some(true) {
        return Err(
            "regular expressions are not supported in a presentation: search for literal text"
                .to_owned(),
        );
    }
    let sensitive = flag(args, "case_sensitive")?.unwrap_or(false);
    let fold = |s: &str| {
        if sensitive {
            s.to_owned()
        } else {
            s.to_lowercase()
        }
    };
    let needle = fold(query);
    let mut found = Vec::new();
    let mut total = 0;
    let mut look = |slide: usize, target: Value, text: &str| {
        let hay = fold(text);
        let count = hay.matches(&needle).count();
        if count > 0 {
            total += count;
            if found.len() < MAX_FOUND {
                found.push(json!({
                    "slide": slide,
                    "in": target,
                    "matches": count,
                    "text": cut(text, FOUND_CHARS).0,
                }));
            }
        }
    };
    for (i, view) in slides.iter().enumerate() {
        for shape in &view.shapes {
            if let Some(body) = shape.text.as_ref().filter(|_| shape.table.is_none()) {
                for para in &body.paras {
                    look(i + 1, json!(handle(shape)), &para_text(para));
                }
            }
            if let Some(table) = &shape.table {
                for (r, row) in table.rows.iter().enumerate() {
                    for (c, cell) in row.cells.iter().enumerate() {
                        for para in &cell.text.paras {
                            look(
                                i + 1,
                                json!({ "handle": handle(shape), "row": r + 1, "column": c + 1 }),
                                &para_text(para),
                            );
                        }
                    }
                }
            }
        }
        for line in view.notes.split('\n') {
            look(i + 1, json!("notes"), line);
        }
    }
    Ok(json!({ "matches": total, "found": found, "listed": found.len() }).to_string())
}

// --- Planning ---

/// The planner of a changing tool.
pub fn planner(name: &str, args: &Value) -> Result<SlidesPlanner, String> {
    let args = args.clone();
    Ok(match name {
        "add_slide" => {
            let a = AddSlide::read(&args)?;
            Arc::new(move |work| add_slide(work, &a))
        }
        "edit_slides" => Arc::new(move |work| edit_slides(work, &args)),
        "set_slide_text" => {
            let a = SetText::read(&args)?;
            Arc::new(move |work| set_slide_text(work, &a))
        }
        "format_slide_text" => {
            let a = Format::read(&args)?;
            Arc::new(move |work| format_slide_text(work, &a))
        }
        "add_shape" => {
            let a = AddShape::read(&args)?;
            Arc::new(move |work| add_shape(work, &a))
        }
        "move_shape" => {
            let a = MoveShape::read(&args)?;
            Arc::new(move |work| move_shape(work, &a))
        }
        "delete_shape" => {
            let slide = number(&args, "slide", 1)?.ok_or("`slide` is needed")?;
            let handle = handle_arg(&args, "handle")?.to_owned();
            Arc::new(move |work| delete_shape(work, slide, &handle))
        }
        "set_table_cells" => {
            let a = TableCells::read(&args)?;
            Arc::new(move |work| set_table_cells(work, &a))
        }
        other => return Err(format!("there is no tool called {other}")),
    })
}

fn plan(ops: Vec<SlidesOp>, said: Value) -> Result<SlidesPlan, String> {
    Ok(SlidesPlan {
        op: Some(SlidesOp::Batch { ops }),
        said: said.to_string(),
    })
}

fn why(error: ApiError) -> String {
    match error.reason {
        Some(reason) => format!("{reason}: {}", error.message),
        None => error.message,
    }
}

/// An id for a new slide: the smallest from the clients' range that is free.
fn fresh_slide_id(work: &Work) -> u32 {
    (MIN_CLIENT_ID..)
        .find(|id| !work.has_slide(*id))
        .unwrap_or(MIN_CLIENT_ID)
}

/// An id for a new shape: the smallest from the clients' range free on the
/// slide, avoiding `taken` too.
fn fresh_shape_id(slide: &Slide, taken: &[u32]) -> u32 {
    let used = own_ids(slide);
    (MIN_CLIENT_ID..)
        .find(|id| !used.contains(id) && !taken.contains(id))
        .unwrap_or(MIN_CLIENT_ID)
}

/// A layout by name or number (from 1) as the model gave it; the index.
fn layout_arg(work: &Work, value: &Value) -> Result<u32, String> {
    let layouts = &work.head.layouts;
    let names = || {
        layouts
            .iter()
            .enumerate()
            .map(|(i, l)| format!("{} {}", i + 1, l.name))
            .collect::<Vec<_>>()
            .join(", ")
    };
    if layouts.is_empty() {
        return Err("the presentation has no layouts".to_owned());
    }
    if let Some(n) = value.as_u64() {
        return if (1..=layouts.len() as u64).contains(&n) {
            Ok(n as u32)
        } else {
            Err(format!(
                "layout {n} does not exist; the layouts are {}",
                names()
            ))
        };
    }
    let wanted = value
        .as_str()
        .ok_or("`layout` is a layout's name or number")?
        .trim()
        .to_lowercase();
    if let Some(i) = layouts.iter().position(|l| l.name.to_lowercase() == wanted) {
        return Ok(i as u32 + 1);
    }
    let partial: Vec<usize> = layouts
        .iter()
        .enumerate()
        .filter(|(_, l)| !wanted.is_empty() && l.name.to_lowercase().contains(&wanted))
        .map(|(i, _)| i)
        .collect();
    if let [only] = partial[..] {
        return Ok(only as u32 + 1);
    }
    Err(format!(
        "no layout `{wanted}` (or more than one); the layouts are {}",
        names()
    ))
}

fn is_text_placeholder(shape: &aster_slides::Shape) -> bool {
    shape.takes_text()
        && shape.placeholder.as_ref().is_none_or(|p| {
            !matches!(
                p.kind.as_str(),
                "pic" | "chart" | "tbl" | "media" | "clipArt" | "dgm"
            )
        })
}

/// A layout with a title, and with a body when one is wanted.
fn default_layout(work: &Work, with_body: bool) -> Option<u32> {
    let facts = |l: &aster_slides::Layout| {
        let title = l
            .slide
            .shapes
            .iter()
            .any(|s| !s.inherited && s.role == Role::Title && s.takes_text());
        let body = l.slide.shapes.iter().any(|s| {
            !s.inherited
                && s.role == Role::Body
                && is_text_placeholder(s)
                && s.placeholder.as_ref().is_none_or(|p| p.kind != "subTitle")
        });
        (title, body)
    };
    work.head
        .layouts
        .iter()
        .position(|l| {
            let (title, body) = facts(l);
            title && body == with_body
        })
        .or_else(|| work.head.layouts.iter().position(|l| facts(l).0))
        .map(|i| i as u32 + 1)
}

fn lines_of(text: &str) -> Vec<String> {
    text.split('\n').map(str::to_owned).collect()
}

// add_slide

struct AddSlide {
    layout: Option<Value>,
    after: Option<usize>,
    title: Option<String>,
    body: Vec<(String, Option<u32>)>,
    has_body: bool,
    notes: Option<String>,
}

impl AddSlide {
    fn read(args: &Value) -> Result<Self, String> {
        let after = match args.get("after") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_u64()
                    .ok_or("`after` is a slide number (0 puts the slide first)")?
                    as usize,
            ),
        };
        Ok(AddSlide {
            layout: args.get("layout").filter(|l| !l.is_null()).cloned(),
            after,
            title: text(args, "title")?
                .map(|t| clean(t, "title"))
                .transpose()?,
            has_body: args.get("body").is_some_and(|b| !b.is_null()),
            body: paragraphs_arg(args, "body")?,
            notes: text(args, "notes")?
                .map(|t| clean(t, "notes"))
                .transpose()?,
        })
    }
}

fn add_slide(work: &Work, a: &AddSlide) -> Result<SlidesPlan, String> {
    let total = work.slides.len();
    let after_number = a.after.unwrap_or(total);
    if after_number > total {
        return Err(format!(
            "there is no slide {after_number}; the presentation has {total} slides"
        ));
    }
    let after = (after_number > 0).then(|| slide_id(&work.slides[after_number - 1]));
    let wants_body = a.has_body && !a.body.is_empty();
    let layout = match &a.layout {
        Some(value) => Some(layout_arg(work, value)?),
        None if a.title.is_some() || wants_body => default_layout(work, wants_body),
        None => None,
    };
    let id = fresh_slide_id(work);
    let add = SlidesOp::AddSlide { id, after, layout };
    // The placeholders get their ids when the slide is made: look at it.
    let mut sim = work.clone();
    apply(&mut sim, &add).map_err(why)?;
    let made = sim
        .slides
        .iter()
        .find(|s| slide_id(s) == id)
        .ok_or("the slide was not made")?;
    let view = view_of(&sim, made);
    let mut ops = vec![add];
    let mut handles = Map::new();
    for (i, shape) in view.shapes.iter().enumerate() {
        handles.insert(
            format!("{}_{}", kind_name(shape), i + 1),
            json!(handle(shape)),
        );
    }
    if let Some(title) = &a.title {
        let shape = view
            .shapes
            .iter()
            .find(|s| s.placeholder == Some(PlaceholderKind::Title) && s.text.is_some())
            .ok_or(
                "this layout has no title placeholder: pick another layout or leave `title` out",
            )?;
        ops.push(SlidesOp::SetText {
            slide: id,
            shape: shape.id,
            cell: None,
            paras: lines_of(title).iter().map(|l| para_set(l, None)).collect(),
        });
    }
    if wants_body {
        let shape = view
            .shapes
            .iter()
            .find(|s| {
                s.placeholder == Some(PlaceholderKind::Body)
                    && s.text.is_some()
                    && s.kind == ShapeKind::Shape
            })
            .ok_or(
                "this layout has no body placeholder: pick another layout or leave `body` out",
            )?;
        ops.push(SlidesOp::SetText {
            slide: id,
            shape: shape.id,
            cell: None,
            paras: a.body.iter().map(|(t, l)| para_set(t, *l)).collect(),
        });
    }
    if let Some(notes) = &a.notes {
        ops.push(SlidesOp::SetSlide {
            slide: id,
            hidden: None,
            notes: Some(notes.clone()),
            layout: None,
            background: None,
        });
    }
    plan(
        ops,
        json!({ "slide": after_number + 1, "layout": view.layout, "handles": handles }),
    )
}

// edit_slides

fn slides_arg(work: &Work, args: &Value) -> Result<Vec<usize>, String> {
    let total = work.slides.len();
    let mut out = Vec::new();
    if let Some(list) = args.get("slides").filter(|l| !l.is_null()) {
        let list = list
            .as_array()
            .ok_or("`slides` is a list of slide numbers")?;
        if list.len() > 5_000 {
            return Err("`slides` has too many entries".to_owned());
        }
        for item in list {
            let n = item
                .as_u64()
                .filter(|n| *n >= 1)
                .ok_or("`slides` holds whole numbers from 1")? as usize;
            if n > total {
                return Err(format!(
                    "there is no slide {n}; the presentation has {total} slides"
                ));
            }
            out.push(n);
        }
    }
    if args.get("slide").is_some_and(|s| !s.is_null()) {
        out.push(slide_number(args, "slide", total)?);
    }
    if out.is_empty() {
        return Err("name the slide with `slide` (or `slides`)".to_owned());
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

fn edit_slides(work: &Work, args: &Value) -> Result<SlidesPlan, String> {
    let op = text(args, "op")?.ok_or("`op` is needed")?;
    let total = work.slides.len();
    let id_of = |n: usize| slide_id(&work.slides[n - 1]);
    match op {
        "delete" => {
            let numbers = slides_arg(work, args)?;
            if numbers.len() >= total {
                return Err("one slide always stays: a presentation cannot be emptied".to_owned());
            }
            plan(
                vec![SlidesOp::DeleteSlides {
                    slides: numbers.iter().map(|n| id_of(*n)).collect(),
                }],
                json!({ "deleted": numbers, "slides_left": total - numbers.len() }),
            )
        }
        "duplicate" => {
            let n = slide_number(args, "slide", total)?;
            let id = fresh_slide_id(work);
            plan(
                vec![SlidesOp::DuplicateSlide {
                    slide: id_of(n),
                    id,
                }],
                json!({ "copy": n + 1 }),
            )
        }
        "move" => {
            let n = slide_number(args, "slide", total)?;
            let to = number(args, "to", 1)?.ok_or("`to` is needed")?;
            if to > total {
                return Err(format!("`to` is from 1 to {total}"));
            }
            let mut order: Vec<usize> = (1..=total).filter(|k| *k != n).collect();
            order.insert(to - 1, n);
            let after = (to > 1).then(|| id_of(order[to - 2]));
            plan(
                vec![SlidesOp::MoveSlides {
                    slides: vec![id_of(n)],
                    after,
                }],
                json!({ "slide": n, "now": to }),
            )
        }
        "hide" | "show" => {
            let numbers = slides_arg(work, args)?;
            plan(
                numbers
                    .iter()
                    .map(|n| SlidesOp::SetSlide {
                        slide: id_of(*n),
                        hidden: Some(op == "hide"),
                        notes: None,
                        layout: None,
                        background: None,
                    })
                    .collect(),
                json!({ op: numbers }),
            )
        }
        "set_layout" => {
            let numbers = slides_arg(work, args)?;
            let layout = layout_arg(
                work,
                args.get("layout")
                    .filter(|l| !l.is_null())
                    .ok_or("`layout` is needed")?,
            )?;
            plan(
                numbers
                    .iter()
                    .map(|n| SlidesOp::SetSlide {
                        slide: id_of(*n),
                        hidden: None,
                        notes: None,
                        layout: Some(layout),
                        background: None,
                    })
                    .collect(),
                json!({ "layout": layout, "slides": numbers }),
            )
        }
        other => Err(format!(
            "`op` is delete, duplicate, move, hide, show or set_layout, not `{other}`"
        )),
    }
}

// set_slide_text

struct SetText {
    slide: usize,
    target: String,
    paragraphs: Vec<(String, Option<u32>)>,
}

impl SetText {
    fn read(args: &Value) -> Result<Self, String> {
        Ok(SetText {
            slide: number(args, "slide", 1)?.ok_or("`slide` is needed")?,
            target: text(args, "target")?
                .ok_or("`target` is needed")?
                .to_owned(),
            paragraphs: paragraphs_arg(args, "paragraphs")?,
        })
    }
}

fn set_slide_text(work: &Work, a: &SetText) -> Result<SlidesPlan, String> {
    let slide = slide_at(work, a.slide)?;
    let id = slide_id(slide);
    if a.target.trim() == "notes" {
        let notes = a
            .paragraphs
            .iter()
            .map(|(t, _)| t.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        return plan(
            vec![SlidesOp::SetSlide {
                slide: id,
                hidden: None,
                notes: Some(notes),
                layout: None,
                background: None,
            }],
            json!({ "slide": a.slide, "target": "notes" }),
        );
    }
    let view = view_of(work, slide);
    let shape = find_shape(&view, a.slide, &a.target)?;
    if shape.table.is_some() {
        return Err("this shape is a table: use set_table_cells".to_owned());
    }
    if shape.text.is_none() {
        return Err(format!("{} takes no text", handle(shape)));
    }
    let paras: Vec<ParaSet> = if a.paragraphs.is_empty() {
        vec![ParaSet::default()]
    } else {
        a.paragraphs.iter().map(|(t, l)| para_set(t, *l)).collect()
    };
    plan(
        vec![SlidesOp::SetText {
            slide: id,
            shape: shape.id,
            cell: None,
            paras,
        }],
        json!({ "slide": a.slide, "shape": handle(shape) }),
    )
}

// format_slide_text

struct Format {
    slide: usize,
    handle: String,
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    size: Option<f64>,
    color: Option<String>,
    align: Option<Align>,
}

fn colour(text: &str) -> Result<String, String> {
    let lower = text.trim().to_lowercase();
    let named = match lower.as_str() {
        "black" => "#000000",
        "white" => "#ffffff",
        "red" => "#ff0000",
        "green" => "#008000",
        "blue" => "#0000ff",
        "yellow" => "#ffff00",
        "orange" => "#ffa500",
        "purple" => "#800080",
        "gray" | "grey" => "#808080",
        other => other,
    };
    let digits = named.strip_prefix('#').unwrap_or("");
    if digits.len() == 6 && digits.chars().all(|c| c.is_ascii_hexdigit()) {
        Ok(named.to_lowercase())
    } else if named == "none" {
        Err(
            "restoring the slide's own colour (\"none\") is not possible here: name a colour"
                .to_owned(),
        )
    } else {
        Err(format!("`color` is #RRGGBB or a colour name, not `{text}`"))
    }
}

impl Format {
    fn read(args: &Value) -> Result<Self, String> {
        let size = match args.get("size") {
            None | Some(Value::Null) => None,
            Some(v) => match v.as_f64() {
                Some(n) if (1.0..=1000.0).contains(&n) => Some(n),
                _ => return Err("`size` is a number of points from 1 to 1000".to_owned()),
            },
        };
        let align = match text(args, "align")? {
            None => None,
            Some("left") => Some(Align::Left),
            Some("center") => Some(Align::Center),
            Some("right") => Some(Align::Right),
            Some("justify") => Some(Align::Justify),
            Some(other) => {
                return Err(format!(
                    "`align` is left, center, right or justify, not `{other}`"
                ));
            }
        };
        let a = Format {
            slide: number(args, "slide", 1)?.ok_or("`slide` is needed")?,
            handle: handle_arg(args, "handle")?.to_owned(),
            bold: flag(args, "bold")?,
            italic: flag(args, "italic")?,
            underline: flag(args, "underline")?,
            size,
            color: text(args, "color")?.map(colour).transpose()?,
            align,
        };
        if a.bold.is_none()
            && a.italic.is_none()
            && a.underline.is_none()
            && a.size.is_none()
            && a.color.is_none()
            && a.align.is_none()
        {
            return Err(
                "name something to change: bold, italic, underline, size, color or align"
                    .to_owned(),
            );
        }
        Ok(a)
    }
}

fn format_slide_text(work: &Work, a: &Format) -> Result<SlidesPlan, String> {
    let slide = slide_at(work, a.slide)?;
    let view = view_of(work, slide);
    let shape = find_shape(&view, a.slide, &a.handle)?;
    if shape.table.is_some() {
        return Err("this shape is a table: its cells keep their look".to_owned());
    }
    let body = shape
        .text
        .as_ref()
        .ok_or_else(|| format!("{} takes no text", handle(shape)))?;
    let paras: Vec<ParaSet> = body
        .paras
        .iter()
        .map(|p| ParaSet {
            align: a.align,
            spans: p
                .spans
                .iter()
                .map(|s| SpanSet {
                    t: s.t.clone(),
                    b: a.bold,
                    i: a.italic,
                    u: a.underline,
                    size: a.size,
                    color: a.color.clone(),
                    ..SpanSet::default()
                })
                .collect(),
            ..ParaSet::default()
        })
        .collect();
    plan(
        vec![SlidesOp::SetText {
            slide: slide_id(slide),
            shape: shape.id,
            cell: None,
            paras,
        }],
        json!({ "slide": a.slide, "shape": handle(shape) }),
    )
}

// add_shape

struct AddShape {
    slide: usize,
    kind: String,
    frame: Option<Frame>,
    text: Option<String>,
}

impl AddShape {
    fn read(args: &Value) -> Result<Self, String> {
        Ok(AddShape {
            slide: number(args, "slide", 1)?.ok_or("`slide` is needed")?,
            kind: text(args, "kind")?.ok_or("`kind` is needed")?.to_owned(),
            frame: frame_arg(args)?,
            text: text(args, "text")?.map(|t| clean(t, "text")).transpose()?,
        })
    }
}

fn add_shape(work: &Work, a: &AddShape) -> Result<SlidesPlan, String> {
    let slide = slide_at(work, a.slide)?;
    let (kind, default) = match a.kind.as_str() {
        "text" => (NewKind::Text, (288.0, 36.0)),
        "rect" => (NewKind::Rect, (144.0, 108.0)),
        "roundRect" => (NewKind::RoundRect, (144.0, 108.0)),
        "ellipse" => (NewKind::Ellipse, (144.0, 108.0)),
        "triangle" => (NewKind::Triangle, (144.0, 108.0)),
        "rightArrow" => (NewKind::RightArrow, (144.0, 108.0)),
        "line" => (NewKind::Line, (216.0, 0.0)),
        "table" => {
            return Err("tables cannot be added on the web: add a text box, or ask a person to add the table in the desktop application".to_owned());
        }
        "arrow" => {
            return Err("arrows with a head cannot be made on the web: use kind \"line\" or \"rightArrow\" (a block arrow)".to_owned());
        }
        other => {
            return Err(format!(
                "the web adds text, rect, roundRect, ellipse, triangle, rightArrow and line, not `{other}`"
            ));
        }
    };
    if kind == NewKind::Line && a.text.as_deref().is_some_and(|t| !t.is_empty()) {
        return Err("a line takes no text; add a text box beside it".to_owned());
    }
    let (slide_w, slide_h) = (
        px(work.head.size.0) * POINTS_PER_PX,
        px(work.head.size.1) * POINTS_PER_PX,
    );
    let given = a.frame.unwrap_or_default();
    let width = given.width.unwrap_or(default.0);
    let height = given.height.unwrap_or(default.1);
    let x = given.x.unwrap_or((slide_w - width) / 2.0);
    let y = given.y.unwrap_or((slide_h - height) / 2.0);
    let id = fresh_shape_id(slide, &[]);
    let op = SlidesOp::AddShape {
        slide: slide_id(slide),
        id,
        shape: NewShape {
            kind,
            x: x / POINTS_PER_PX,
            y: y / POINTS_PER_PX,
            w: width / POINTS_PER_PX,
            h: height / POINTS_PER_PX,
            text: a.text.clone().filter(|t| !t.is_empty()),
        },
    };
    plan(
        vec![op],
        json!({ "slide": a.slide, "handle": format!("s{id}") }),
    )
}

// move_shape

struct MoveShape {
    slide: usize,
    handle: String,
    frame: Frame,
}

impl MoveShape {
    fn read(args: &Value) -> Result<Self, String> {
        let frame = frame_arg(args)?.ok_or("`frame` is needed")?;
        if frame.x.is_none() && frame.y.is_none() && frame.width.is_none() && frame.height.is_none()
        {
            return Err("`frame` names at least one of x, y, width and height".to_owned());
        }
        Ok(MoveShape {
            slide: number(args, "slide", 1)?.ok_or("`slide` is needed")?,
            handle: handle_arg(args, "handle")?.to_owned(),
            frame,
        })
    }
}

fn move_shape(work: &Work, a: &MoveShape) -> Result<SlidesPlan, String> {
    let slide = slide_at(work, a.slide)?;
    let view = view_of(work, slide);
    let shape = find_shape(&view, a.slide, &a.handle)?;
    if shape.table.is_some() && (a.frame.width.is_some() || a.frame.height.is_some()) {
        return Err("a table can only be moved (x, y)".to_owned());
    }
    let px = |v: Option<f64>| v.map(|p| p / POINTS_PER_PX);
    plan(
        vec![SlidesOp::SetShapes {
            slide: slide_id(slide),
            shapes: vec![ShapeSet {
                id: shape.id,
                x: px(a.frame.x),
                y: px(a.frame.y),
                w: px(a.frame.width),
                h: px(a.frame.height),
                ..ShapeSet::default()
            }],
        }],
        json!({ "slide": a.slide, "shape": handle(shape) }),
    )
}

// delete_shape

fn delete_shape(work: &Work, number: usize, name: &str) -> Result<SlidesPlan, String> {
    let slide = slide_at(work, number)?;
    let view = view_of(work, slide);
    let shape = find_shape(&view, number, name)?;
    plan(
        vec![SlidesOp::DeleteShapes {
            slide: slide_id(slide),
            shapes: vec![shape.id],
        }],
        json!({ "slide": number, "deleted": handle(shape) }),
    )
}

// set_table_cells

struct TableCells {
    slide: usize,
    handle: String,
    row: usize,
    column: usize,
    cells: Vec<Vec<String>>,
}

impl TableCells {
    fn read(args: &Value) -> Result<Self, String> {
        let rows = args
            .get("cells")
            .and_then(Value::as_array)
            .ok_or("`cells` is a list of rows of texts")?;
        let mut cells = Vec::new();
        let mut count = 0;
        for row in rows {
            let row = row.as_array().ok_or("`cells` is a list of rows of texts")?;
            let mut out = Vec::new();
            for cell in row {
                out.push(match cell {
                    Value::Null => String::new(),
                    Value::String(s) => clean(s, "cells")?,
                    Value::Bool(b) => b.to_string(),
                    Value::Number(n) => n.to_string(),
                    _ => return Err("a cell is a string, a number, a boolean or null".to_owned()),
                });
                count += 1;
            }
            cells.push(out);
        }
        if count == 0 {
            return Err("`cells` holds no texts".to_owned());
        }
        if count > MAX_CELLS {
            return Err(format!("`cells` holds at most {MAX_CELLS} texts"));
        }
        Ok(TableCells {
            slide: number(args, "slide", 1)?.ok_or("`slide` is needed")?,
            handle: handle_arg(args, "handle")?.to_owned(),
            row: number(args, "row", 1)?.unwrap_or(1),
            column: number(args, "column", 1)?.unwrap_or(1),
            cells,
        })
    }
}

fn set_table_cells(work: &Work, a: &TableCells) -> Result<SlidesPlan, String> {
    let slide = slide_at(work, a.slide)?;
    let view = view_of(work, slide);
    let shape = find_shape(&view, a.slide, &a.handle)?;
    let table = shape
        .table
        .as_ref()
        .ok_or_else(|| format!("{} is not a table", handle(shape)))?;
    let mut ops = Vec::new();
    for (r, row) in a.cells.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            let (row_at, col_at) = (a.row - 1 + r, a.column - 1 + c);
            let grid = table
                .rows
                .get(row_at)
                .and_then(|row| row.cells.get(col_at))
                .ok_or_else(|| {
                    format!(
                        "the table has {} rows and {} columns: cell ({}, {}) is outside it and the table does not grow",
                        table.rows.len(),
                        table.cols.len(),
                        row_at + 1,
                        col_at + 1
                    )
                })?;
            if grid.covered == Some(true) {
                return Err(format!(
                    "cell ({}, {}) is covered by a merged cell",
                    row_at + 1,
                    col_at + 1
                ));
            }
            ops.push(SlidesOp::SetText {
                slide: slide_id(slide),
                shape: shape.id,
                cell: Some(CellRef {
                    row: row_at as u32,
                    col: col_at as u32,
                }),
                paras: lines_of(cell).iter().map(|l| para_set(l, None)).collect(),
            });
        }
    }
    plan(
        ops,
        json!({ "slide": a.slide, "table": handle(shape), "cells_set": a.cells.iter().map(Vec::len).sum::<usize>() }),
    )
}
