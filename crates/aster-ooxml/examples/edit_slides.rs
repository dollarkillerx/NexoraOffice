//! Open a presentation, make edits as the Slides tab would, save a copy, read
//! it back and list which parts changed: to check what saving changes.
//!
//! `cargo run -p aster-ooxml --example edit_slides -- in.pptx out.pptx [edit ...]`
//!
//! Slides and shapes count from 1; shapes are the slide's own, in drawing
//! order. Edits:
//!
//! - `type S N TEXT`: add TEXT at the end of shape N's text (a new line
//!   with `\n`);
//! - `bold S N`: make all of shape N's text bold;
//! - `move S N DX DY`: move shape N by DX, DY EMU;
//! - `rect S`: add a rectangle in the middle of slide S;
//! - `add L`: add a slide on layout L at the end;
//! - `copy S`: copy slide S to the end;
//! - `delete S`: delete slide S;
//! - `notes S TEXT`: give slide S these notes;
//! - `fill S N RRGGBB|none`: fill shape N with a colour, or with nothing;
//! - `line S N RRGGBB|none [WIDTH_PT] [DASH]`: give shape N an outline (width
//!   in points, default 1; DASH as `a:prstDash` names: `dash`, `sysDot` ...),
//!   or none;
//! - `ends S N HEAD TAIL`: arrowheads of line N (`none`, `triangle`, `arrow`,
//!   `stealth`, `oval`, `diamond`);
//! - `rotate S N DEGREES`: turn shape N to this rotation, clockwise;
//! - `flip S N h|v`: mirror shape N left to right or top to bottom;
//! - `shape S KIND`: add a shape of KIND (`rect`, `roundRect`, `ellipse`,
//!   `triangle`, `rightArrow`, `line`, `arrow`) in the middle of slide S;
//! - `spacing S N LINE [BEFORE AFTER]`: line spacing LINE (1.5 is one and a
//!   half lines; a number with `pt` after it is exact points) and the space
//!   before and after in points, for all paragraphs of shape N;
//! - `font S N NAME`: set the typeface of all of shape N's text;
//! - `super S N`: raise all of shape N's text (superscript);
//! - `anchor S N top|middle|bottom`: the vertical anchor of shape N's text;
//! - `replace OLD NEW`: replace every OLD with NEW in the text of every
//!   shape and in the notes (case sensitive).
//! - for the table edits below, `S N` may be `t t` (the first table of the
//!   first slide that has one) or `S t` (the first table of slide S), to run
//!   an edit over many files;
//! - `cell S N ROW COL TEXT`: add TEXT at the end of a cell of table N (rows
//!   and columns count from 1);
//! - `row S N AT` and `col S N AT`: insert a row or column before row or
//!   column AT (one past the last adds at the end), looking like its
//!   neighbour;
//! - `delrow S N AT` and `delcol S N AT`: delete a row or column;
//! - `merge S N R1 C1 R2 C2`: merge the cells of a range;
//! - `cellfill S N ROW COL RRGGBB|none`: fill a cell (`none`: no fill);
//! - `table S ROWS COLS`: add a table in PowerPoint's default style in the
//!   middle of slide S.
//!
//! - `bg S RRGGBB|none`: give slide S a background colour, or (`none`) its
//!   layout's again; `bggrad S RRGGBB RRGGBB [DEGREES]`: a gradient;
//!   `bgpic S FILE`: a picture (PNG, JPEG or GIF file); `bgall RRGGBB`: every
//!   slide gets this colour;
//! - `hidegfx S 1|0`: hide (1) or show the layout's graphics on slide S;
//! - `hide S`: hide slide S from the show; `delmany S S ...`: delete these
//!   slides in one step;
//! - `size W H fit|keep`: the slide size in EMU, the content scaled to fit
//!   the new page or kept as it is (`fit` and `keep` as in
//!   `aster_slides::deck::SizeScale`);
//! - `footer SCOPE ITEMS`: SCOPE is `all` or a slide number; ITEMS are
//!   comma-separated: `number`, `date` or `dateN` (a field, format N 1 to
//!   13), `datetext:TEXT`, `text:TEXT` (the footer), `skiptitle`;
//! - `pasteinto OTHER.pptx S`: copy slide S of the input and paste it at the
//!   end of OTHER; what follows edits OTHER, and OTHER's result is the
//!   output.
//!
//! With no edits the file is saved as read, which must change no part.
//! `blank` as the input starts from a new presentation.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use std::sync::Arc;

use aster_ooxml::pptx_save::save;
use aster_slides::edit::TextPos;
use aster_slides::{
    Anchor, Arrow, ArrowKind, ArrowSize, Dash, Fill, Frame, Geometry, LineSpacing, Outline,
    ParaSpace, Role, Shape,
};

fn color(text: &str) -> Option<[u8; 4]> {
    let value = u32::from_str_radix(text, 16)
        .ok()
        .filter(|_| text.len() == 6)?;
    Some([(value >> 16) as u8, (value >> 8) as u8, value as u8, 255])
}

fn arrow(name: &str) -> Option<Arrow> {
    let kind = match name {
        "triangle" => ArrowKind::Triangle,
        "arrow" => ArrowKind::Arrow,
        "stealth" => ArrowKind::Stealth,
        "oval" => ArrowKind::Oval,
        "diamond" => ArrowKind::Diamond,
        _ => return None,
    };
    Some(Arrow {
        kind,
        width: ArrowSize::Medium,
        length: ArrowSize::Medium,
    })
}

fn parts(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("a zip file");
    (0..archive.len())
        .map(|i| {
            let mut entry = archive.by_index(i).expect("an entry");
            let mut data = Vec::new();
            entry.read_to_end(&mut data).expect("its bytes");
            (entry.name().to_owned(), data)
        })
        .collect()
}

fn number(text: Option<&String>) -> usize {
    text.and_then(|t| t.parse::<usize>().ok())
        .filter(|n| *n >= 1)
        .unwrap_or_else(|| usage())
        - 1
}

/// The slide and shape a table edit names: `S N` as numbers, or `t t` for the
/// first table of the first slide that has one (to run an edit over many
/// files), or `S t` for the first table of slide S.
fn locate(
    presentation: &aster_slides::Presentation,
    rest: &mut std::slice::Iter<String>,
) -> (usize, usize) {
    let (s, n) = (rest.next(), rest.next());
    let tables = |s: usize| {
        presentation.slides[s]
            .shapes
            .iter()
            .position(|shape| !shape.inherited && shape.table.is_some())
    };
    let slide = match s.map(String::as_str) {
        Some("t") => (0..presentation.slides.len())
            .find(|s| tables(*s).is_some())
            .expect("no table in the file"),
        _ => number(s),
    };
    let shape = match n.map(String::as_str) {
        Some("t") => tables(slide).expect("no table on the slide"),
        _ => presentation.slides[slide]
            .shapes
            .iter()
            .enumerate()
            .filter(|(_, shape)| !shape.inherited)
            .nth(number(n))
            .map(|(i, _)| i)
            .expect("no such shape"),
    };
    (slide, shape)
}

/// The slide an edit names must be there, else the usage line.
fn exists(presentation: &aster_slides::Presentation, s: usize) {
    if s >= presentation.slides.len() {
        eprintln!("no slide {}", s + 1);
        usage();
    }
}

fn set_bg(
    presentation: &mut aster_slides::Presentation,
    s: usize,
    fill: &aster_slides::deck::BackgroundFill,
) {
    exists(presentation, s);
    let layout = presentation.slides[s]
        .layout
        .and_then(|l| presentation.layouts.get(l))
        .cloned();
    aster_slides::deck::set_background(&mut presentation.slides[s], layout.as_ref(), fill);
}

/// `footer SCOPE ITEMS`: the date, footer and slide number as the dialog
/// sets them.
fn footer(presentation: &mut aster_slides::Presentation, scope: &str, items: &str) {
    use aster_slides::footers::{DateOption, FooterOptions};
    let mut options = FooterOptions::default();
    for item in items.split(',') {
        match item {
            "number" => options.number = true,
            "skiptitle" => options.skip_title_slide = true,
            "date" => options.date = DateOption::Auto(1),
            other => {
                if let Some(text) = other.strip_prefix("datetext:") {
                    options.date = DateOption::Fixed(text.to_owned());
                } else if let Some(text) = other.strip_prefix("text:") {
                    options.footer = Some(text.to_owned());
                } else if let Some(n) = other.strip_prefix("date").and_then(|n| n.parse().ok()) {
                    options.date = DateOption::Auto(n);
                } else {
                    usage();
                }
            }
        }
    }
    let targets: Vec<usize> = match scope {
        "all" => (0..presentation.slides.len()).collect(),
        n => vec![
            n.parse::<usize>()
                .ok()
                .filter(|n| *n >= 1)
                .unwrap_or_else(|| usage())
                - 1,
        ],
    };
    let layouts = presentation.layouts.clone();
    let first = presentation.first_slide_number;
    let mut seed = 1;
    let (mut changed, mut missing) = (0, 0);
    for i in targets {
        let slide = &mut presentation.slides[i];
        let layout = slide.layout.and_then(|l| layouts.get(l));
        let done = aster_slides::footers::apply(
            slide,
            layout,
            &options,
            i as u32 + first,
            aster_slides::fields::Date::today(),
            &mut seed,
        );
        changed += usize::from(done.changed);
        missing += done.missing;
    }
    presentation.show_special_on_title = !options.skip_title_slide;
    println!("footers: {changed} slides changed, {missing} placeholders missing on their layout");
}

fn usage() -> ! {
    eprintln!(
        "usage: edit_slides <in.pptx> <out.pptx> [type S N TEXT | bold S N | move S N DX DY | rect S | add L | copy S | delete S | notes S TEXT | spacing S N LINE [BEFORE AFTER] | font S N NAME | super S N | anchor S N top|middle|bottom | replace OLD NEW | fill S N RRGGBB|none | line S N RRGGBB|none [PT] [DASH] | ends S N HEAD TAIL | rotate S N DEG | flip S N h|v | shape S KIND | cell S N R C TEXT | row|col|delrow|delcol S N AT | merge S N R1 C1 R2 C2 | cellfill S N R C RRGGBB|none | table S ROWS COLS | bg S RRGGBB|none | bggrad S RRGGBB RRGGBB [DEG] | bgpic S FILE | bgall RRGGBB | hidegfx S 1|0 | hide S | delmany S S ... | size W H fit|keep | footer all|S ITEMS | pasteinto OTHER.pptx S] ..."
    );
    std::process::exit(2);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(input), Some(output)) = (args.first(), args.get(1)) else {
        usage();
    };
    let mut source = if input == "blank" {
        aster_ooxml::pptx_save::blank::presentation(&[
            "Title Slide",
            "Title and Content",
            "Section Header",
            "Title Only",
            "Blank",
        ])
    } else {
        std::fs::read(input).expect("read")
    };
    let mut presentation = aster_ooxml::pptx::read(source.clone()).expect("decode");
    let mut rest = args[2..].iter();
    while let Some(command) = rest.next() {
        let own = |presentation: &mut aster_slides::Presentation, s: usize, n: usize| -> usize {
            presentation.slides[s]
                .shapes
                .iter()
                .enumerate()
                .filter(|(_, shape)| !shape.inherited)
                .nth(n)
                .map(|(i, _)| i)
                .expect("no such shape")
        };
        match command.as_str() {
            "type" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let text = rest.next().unwrap_or_else(|| usage()).replace("\\n", "\n");
                let i = own(&mut presentation, s, n);
                let shape = &mut presentation.slides[s].shapes[i];
                let body = shape.text.get_or_insert_with(Default::default);
                let end = body.end();
                body.insert(end, &text);
            }
            "bold" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let i = own(&mut presentation, s, n);
                if let Some(body) = presentation.slides[s].shapes[i].text.as_mut() {
                    let end = body.end();
                    body.format(TextPos::default(), end, |run| run.bold = true);
                }
            }
            "move" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let dx: i64 = rest
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or_else(|| usage());
                let dy: i64 = rest
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or_else(|| usage());
                let i = own(&mut presentation, s, n);
                let frame = &mut presentation.slides[s].shapes[i].frame;
                frame.x += dx;
                frame.y += dy;
            }
            "rect" => {
                let s = number(rest.next());
                let (w, h) = presentation.size;
                let slide = &mut presentation.slides[s];
                let mut shape = Shape::new(
                    Frame::new(w / 2 - 1_000_000, h / 2 - 500_000, 2_000_000, 1_000_000),
                    Geometry::Rect,
                    Role::Shape,
                );
                shape.fill = Some(Fill::Solid(slide.look.accent));
                shape.line = Some(Outline::new(slide.look.accent_line, 12_700));
                slide.shapes.push(shape);
            }
            "fill" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let value = rest.next().unwrap_or_else(|| usage());
                let i = own(&mut presentation, s, n);
                presentation.slides[s].shapes[i].fill = match value.as_str() {
                    "none" => None,
                    hex => Some(Fill::Solid(color(hex).unwrap_or_else(|| usage()))),
                };
            }
            "line" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let value = rest.next().unwrap_or_else(|| usage());
                let i = own(&mut presentation, s, n);
                let shape = &mut presentation.slides[s].shapes[i];
                if value == "none" {
                    shape.line = None;
                } else {
                    let mut line = shape.line.unwrap_or_default();
                    line.color = color(value).unwrap_or_else(|| usage());
                    // The optional width and dash follow, if the next word is
                    // not another edit.
                    let mut peek = rest.clone();
                    if let Some(width) = peek.next().and_then(|w| w.parse::<f64>().ok()) {
                        line.width = (width * 12_700.0).round() as i64;
                        rest.next();
                        let mut after = rest.clone();
                        if let Some(name) = after.next()
                            && (name.starts_with("sys")
                                || matches!(
                                    name.as_str(),
                                    "solid"
                                        | "dot"
                                        | "dash"
                                        | "dashDot"
                                        | "lgDash"
                                        | "lgDashDot"
                                        | "lgDashDotDot"
                                ))
                        {
                            line.dash = Dash::from_name(name);
                            rest.next();
                        }
                    }
                    shape.line = Some(line);
                }
            }
            "ends" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let head = rest.next().unwrap_or_else(|| usage());
                let tail = rest.next().unwrap_or_else(|| usage());
                let i = own(&mut presentation, s, n);
                let line = presentation.slides[s].shapes[i]
                    .line
                    .as_mut()
                    .expect("the shape has an outline");
                line.head = arrow(head);
                line.tail = arrow(tail);
            }
            "rotate" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let degrees: f64 = rest
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or_else(|| usage());
                let i = own(&mut presentation, s, n);
                presentation.slides[s].shapes[i].rotation = degrees;
            }
            "flip" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let which = rest.next().unwrap_or_else(|| usage());
                let i = own(&mut presentation, s, n);
                let shape = &mut presentation.slides[s].shapes[i];
                match which.as_str() {
                    "h" => shape.flip_h = !shape.flip_h,
                    "v" => shape.flip_v = !shape.flip_v,
                    _ => usage(),
                }
                shape.rotation = (360.0 - shape.rotation).rem_euclid(360.0);
            }
            "shape" => {
                let s = number(rest.next());
                let kind = rest.next().unwrap_or_else(|| usage());
                let (w, h) = presentation.size;
                let slide = &mut presentation.slides[s];
                let geometry = match kind.as_str() {
                    "rect" => Geometry::Rect,
                    "roundRect" => Geometry::RoundRect,
                    "ellipse" => Geometry::Ellipse,
                    "line" | "arrow" => Geometry::Line,
                    name => Geometry::Other(name.to_owned()),
                };
                let flat = matches!(geometry, Geometry::Line);
                let height = if flat { 0 } else { 1_000_000 };
                let mut shape = Shape::new(
                    Frame::new(w / 2 - 1_000_000, h / 2 - height / 2, 2_000_000, height),
                    geometry,
                    Role::Shape,
                );
                if flat {
                    let mut line = Outline::new(slide.look.accent, 12_700);
                    if kind == "arrow" {
                        line.tail = arrow("triangle");
                    }
                    shape.line = Some(line);
                } else {
                    shape.fill = Some(Fill::Solid(slide.look.accent));
                    shape.line = Some(Outline::new(slide.look.accent_line, 12_700));
                }
                slide.shapes.push(shape);
            }
            "add" => {
                let l = number(rest.next());
                let slide = presentation
                    .layouts
                    .get(l)
                    .expect("no such layout")
                    .slide
                    .clone();
                presentation.slides.push(slide);
            }
            "copy" => {
                let s = number(rest.next());
                let mut copy = presentation.slides[s].clone();
                if let Some(source) = &copy.source {
                    let mut source = (**source).clone();
                    source.copy = true;
                    copy.source = Some(Arc::new(source));
                }
                presentation.slides.push(copy);
            }
            "delete" => {
                let s = number(rest.next());
                presentation.slides.remove(s);
            }
            "notes" => {
                let s = number(rest.next());
                let text = rest.next().unwrap_or_else(|| usage()).replace("\\n", "\n");
                presentation.slides[s].notes = Some(text);
            }
            "spacing" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let line = rest.next().unwrap_or_else(|| usage());
                let spacing = match line.strip_suffix("pt") {
                    Some(points) => LineSpacing::Points(points.parse().unwrap_or_else(|_| usage())),
                    None => LineSpacing::Percent(line.parse().unwrap_or_else(|_| usage())),
                };
                // Optional space before and after: the next words if numbers.
                let mut space = [None, None];
                for slot in &mut space {
                    if let Some(value) = rest.as_slice().first().and_then(|v| v.parse::<f32>().ok())
                    {
                        *slot = Some(value);
                        rest.next();
                    }
                }
                let i = own(&mut presentation, s, n);
                if let Some(body) = presentation.slides[s].shapes[i].text.as_mut() {
                    for paragraph in &mut body.paragraphs {
                        paragraph.line_spacing = spacing;
                        if let Some(before) = space[0] {
                            paragraph.space_before = ParaSpace::Points(before);
                        }
                        if let Some(after) = space[1] {
                            paragraph.space_after = ParaSpace::Points(after);
                        }
                    }
                }
            }
            "font" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let name = rest.next().unwrap_or_else(|| usage()).clone();
                let i = own(&mut presentation, s, n);
                if let Some(body) = presentation.slides[s].shapes[i].text.as_mut() {
                    let end = body.end();
                    body.format(TextPos::default(), end, |run| {
                        run.font = Some(name.clone());
                        run.east_asian_font = Some(name.clone());
                    });
                }
            }
            "super" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let i = own(&mut presentation, s, n);
                if let Some(body) = presentation.slides[s].shapes[i].text.as_mut() {
                    let end = body.end();
                    body.format(TextPos::default(), end, |run| run.baseline = 30.0);
                }
            }
            "anchor" => {
                let (s, n) = (number(rest.next()), number(rest.next()));
                let anchor = match rest.next().map(String::as_str) {
                    Some("top") => Anchor::Top,
                    Some("middle") => Anchor::Middle,
                    Some("bottom") => Anchor::Bottom,
                    _ => usage(),
                };
                let i = own(&mut presentation, s, n);
                if let Some(body) = presentation.slides[s].shapes[i].text.as_mut() {
                    body.anchor = anchor;
                }
            }
            "replace" => {
                let old = rest.next().unwrap_or_else(|| usage()).clone();
                let new = rest.next().unwrap_or_else(|| usage()).clone();
                let mut count = 0;
                for slide in &mut presentation.slides {
                    for shape in slide.shapes.iter_mut().filter(|s| !s.inherited) {
                        let Some(body) = shape.text.as_mut() else {
                            continue;
                        };
                        for para in 0..body.paragraphs.len() {
                            // From the end so that offsets stay right.
                            let text = body.paragraphs[para].text();
                            let found: Vec<usize> =
                                text.match_indices(old.as_str()).map(|(at, _)| at).collect();
                            for at in found.into_iter().rev() {
                                let (from, to) =
                                    (TextPos::new(para, at), TextPos::new(para, at + old.len()));
                                if body.replace_text(from, to, &new).is_some() {
                                    count += 1;
                                }
                            }
                        }
                    }
                    if let Some(notes) = slide.notes.as_mut() {
                        count += notes.matches(old.as_str()).count();
                        *notes = notes.replace(old.as_str(), &new);
                    }
                }
                println!("replaced {count}");
            }
            "cell" => {
                let (s, i) = locate(&presentation, &mut rest);
                let (r, c) = (number(rest.next()), number(rest.next()));
                let text = rest.next().unwrap_or_else(|| usage()).replace("\\n", "\n");
                let table = presentation.slides[s].shapes[i]
                    .table
                    .as_mut()
                    .expect("not a table");
                let cell = &mut table.rows[r].cells[c];
                let body = cell.text.get_or_insert_with(Default::default);
                body.ensure_paragraph();
                let end = body.end();
                body.insert(end, &text);
            }
            "row" | "col" | "delrow" | "delcol" => {
                let (s, i) = locate(&presentation, &mut rest);
                let at = number(rest.next());
                let shape = &mut presentation.slides[s].shapes[i];
                let table = shape.table.as_mut().expect("not a table");
                let ok = match command.as_str() {
                    "row" => table.insert_row(at, at.min(table.rows.len() - 1)),
                    "col" => table.insert_column(at, at.min(table.columns.len() - 1)),
                    "delrow" => table.delete_rows(at, at),
                    _ => table.delete_columns(at, at),
                };
                assert!(ok, "the table refused");
                aster_slides::table::fit_frame(shape);
            }
            "merge" => {
                let (s, i) = locate(&presentation, &mut rest);
                let first = (number(rest.next()), number(rest.next()));
                let last = (number(rest.next()), number(rest.next()));
                let table = presentation.slides[s].shapes[i]
                    .table
                    .as_mut()
                    .expect("not a table");
                assert!(table.merge(aster_slides::CellRange::new(first, last)));
            }
            "cellfill" => {
                let (s, i) = locate(&presentation, &mut rest);
                let at = (number(rest.next()), number(rest.next()));
                let color = rest.next().unwrap_or_else(|| usage());
                let fill = if color == "none" {
                    Some(None)
                } else {
                    let v = u32::from_str_radix(color, 16).unwrap_or_else(|_| usage());
                    Some(Some(Fill::Solid([
                        (v >> 16) as u8,
                        (v >> 8) as u8,
                        v as u8,
                        0xFF,
                    ])))
                };
                let table = presentation.slides[s].shapes[i]
                    .table
                    .as_mut()
                    .expect("not a table");
                table.set_fill(aster_slides::CellRange::new(at, at), fill);
            }
            "table" => {
                let s = number(rest.next());
                let rows = number(rest.next()) + 1;
                let columns = number(rest.next()) + 1;
                let size = presentation.size;
                let slide = &mut presentation.slides[s];
                let look = &slide.look;
                let style = aster_slides::TableStyle::medium_style_2(
                    look.accent,
                    [0xFF; 4],
                    [0, 0, 0, 0xFF],
                );
                let width = size.0 * 4 / 5;
                let table = aster_slides::Table::new_table(
                    rows,
                    columns,
                    (width, rows as i64 * aster_slides::table::NEW_ROW_HEIGHT),
                    style,
                    look,
                )
                .expect("a table of that size");
                slide
                    .shapes
                    .push(aster_slides::table::new_table_shape(table, size));
            }
            "bg" => {
                let s = number(rest.next());
                let value = rest.next().unwrap_or_else(|| usage());
                let fill = match value.as_str() {
                    "none" => aster_slides::deck::BackgroundFill::Layout,
                    hex => aster_slides::deck::BackgroundFill::Solid(
                        color(hex).unwrap_or_else(|| usage()),
                    ),
                };
                set_bg(&mut presentation, s, &fill);
            }
            "bggrad" => {
                let s = number(rest.next());
                let one = color(rest.next().unwrap_or_else(|| usage())).unwrap_or_else(|| usage());
                let two = color(rest.next().unwrap_or_else(|| usage())).unwrap_or_else(|| usage());
                let angle = rest
                    .as_slice()
                    .first()
                    .and_then(|v| v.parse::<f64>().ok())
                    .inspect(|_| {
                        rest.next();
                    })
                    .unwrap_or(90.0);
                let fill = aster_slides::deck::BackgroundFill::Gradient {
                    stops: vec![(0.0, one), (1.0, two)],
                    angle,
                };
                set_bg(&mut presentation, s, &fill);
            }
            "bgpic" => {
                let s = number(rest.next());
                let file = rest.next().unwrap_or_else(|| usage());
                let bytes: Arc<[u8]> = std::fs::read(file).expect("the picture").into();
                set_bg(
                    &mut presentation,
                    s,
                    &aster_slides::deck::BackgroundFill::Picture(bytes),
                );
            }
            "bgall" => {
                let fill = aster_slides::deck::BackgroundFill::Solid(
                    color(rest.next().unwrap_or_else(|| usage())).unwrap_or_else(|| usage()),
                );
                for s in 0..presentation.slides.len() {
                    set_bg(&mut presentation, s, &fill);
                }
            }
            "hidegfx" => {
                let s = number(rest.next());
                let hide = rest.next().map(String::as_str) == Some("1");
                exists(&presentation, s);
                let layout = presentation.slides[s]
                    .layout
                    .and_then(|l| presentation.layouts.get(l))
                    .cloned();
                aster_slides::deck::set_hide_background_graphics(
                    &mut presentation.slides[s],
                    layout.as_ref(),
                    hide,
                );
            }
            "hide" => {
                let s = number(rest.next());
                exists(&presentation, s);
                presentation.slides[s].hidden = true;
            }
            "delmany" => {
                let mut gone: Vec<usize> = Vec::new();
                while let Some(n) = rest
                    .as_slice()
                    .first()
                    .and_then(|v| v.parse::<usize>().ok())
                {
                    rest.next();
                    gone.push(n.checked_sub(1).unwrap_or_else(|| usage()));
                }
                gone.sort_unstable();
                gone.dedup();
                for &i in gone.iter().rev() {
                    exists(&presentation, i);
                    presentation.slides.remove(i);
                }
            }
            "size" => {
                let w: i64 = rest
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or_else(|| usage());
                let h: i64 = rest
                    .next()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or_else(|| usage());
                let mode = match rest.next().map(String::as_str) {
                    Some("fit") => aster_slides::deck::SizeScale::Fit,
                    Some("keep") => aster_slides::deck::SizeScale::Keep,
                    _ => usage(),
                };
                if !presentation.set_slide_size((w, h), mode) {
                    eprintln!("the size is out of range or the one it is");
                }
            }
            "footer" => {
                let scope = rest.next().unwrap_or_else(|| usage()).clone();
                let items = rest.next().unwrap_or_else(|| usage()).clone();
                footer(&mut presentation, &scope, &items);
            }
            "pasteinto" => {
                let other = rest.next().unwrap_or_else(|| usage());
                let s = number(rest.next());
                let bytes = std::fs::read(other).expect("read the other file");
                let mut target = aster_ooxml::pptx::read(bytes.clone()).expect("decode the other");
                exists(&presentation, s);
                let slide = presentation.slides[s].clone();
                let layout = slide
                    .layout
                    .and_then(|l| presentation.layouts.get(l))
                    .map(aster_slides::clip::ClipLayout::of);
                let mut seed = 1;
                let number = target.slides.len() as u32 + target.first_slide_number;
                let done = aster_slides::import::import_slide(
                    &slide,
                    layout.as_ref(),
                    presentation.size,
                    &target,
                    number,
                    aster_slides::fields::Date::today(),
                    &mut seed,
                )
                .expect("the other file has a layout");
                println!("pasted; {} shapes left out", done.left_out);
                target.slides.push(done.slide);
                source = bytes;
                presentation = target;
            }
            _ => usage(),
        }
    }
    let bytes = save(source.clone(), &presentation).expect("save");
    std::fs::write(output, &bytes).expect("write");
    let again = aster_ooxml::pptx::read(bytes.clone()).expect("the saved file reads");
    let (before, after) = (parts(&source), parts(&bytes));
    let mut same = 0;
    for name in before
        .keys()
        .chain(after.keys().filter(|k| !before.contains_key(*k)))
    {
        match (before.get(name), after.get(name)) {
            (Some(a), Some(b)) if a == b => same += 1,
            (Some(_), Some(_)) => println!("changed  {name}"),
            (Some(_), None) => println!("removed  {name}"),
            (None, Some(_)) => println!("added    {name}"),
            (None, None) => {}
        }
    }
    println!("{same} of {} parts byte for byte the same", before.len());
    for (i, slide) in again.slides.iter().enumerate() {
        let notes = slide.notes.as_deref().map_or(String::new(), |n| {
            format!(" — notes: {}", n.replace('\n', " / "))
        });
        println!(
            "slide {}: {}{notes}",
            i + 1,
            slide.title().unwrap_or_default()
        );
    }
}
