//! Time the frames of every kind of document surface at the size of a laptop
//! window (1740 by 1000 physical pixels at scale 2): the first frame, a frame
//! after a caret blink, after one typed character, after a small scroll, after
//! a selection change and (slides) during a shape drag.
//!
//! Every row is the median and the worst of the runs, in milliseconds, of the
//! surface's command plus the frame it needs (`op+frame`), and of the frame
//! alone (`frame`). The commands are the ones the shell calls; the shell's own
//! work around them (decorating Markdown, the status bar, the copy into a
//! Slint image) is not here: `ASTER_FRAME_LOG` in the shell measures that.
//!
//! ```text
//! cargo run --profile dist -p aster-surface --example frame_cost
//! cargo run --profile dist -p aster-surface --example frame_cost -- slides sheet
//! ASTER_RENDER_THREADS=0 cargo run --profile dist -p aster-surface --example frame_cost
//! ```
//!
//! Arguments choose the surfaces (`slides`, `sheet`, `writer`, `markdown`,
//! `preview`); with none, all of them run. `ASTER_FRAME_RUNS` sets the number
//! of runs (default 30).

use std::sync::Arc;
use std::time::Instant;

use aster_surface::doc_view::{DocView, Move, Zoom};
use aster_surface::cell_editor::EditMode;
use aster_surface::preview::{PreviewBuilder, PreviewStyle, PreviewView};
use aster_surface::sheet_view::{SheetKey, SheetView};
use aster_surface::slide_view::{NewShape, SlideView};
use aster_surface::text_view::TextView;
use aster_writer::{Block, Document, Paragraph, Run, RunLook, Section, Story};

const WIDTH: u16 = 1740;
const HEIGHT: u16 = 1000;
const SCALE: f32 = 2.0;

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

fn runs() -> usize {
    std::env::var("ASTER_FRAME_RUNS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(30)
}

fn median(samples: &[f64]) -> f64 {
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    sorted[sorted.len() / 2]
}

fn worst(samples: &[f64]) -> f64 {
    samples.iter().copied().fold(0.0, f64::max)
}

/// Run `step` once to warm up, then once for each of the runs. It returns
/// (frame ms, whole ms) for the run.
fn row(surface: &str, kind: &str, mut step: impl FnMut(usize) -> (f64, f64)) {
    let _ = step(usize::MAX);
    let (mut frames, mut wholes) = (Vec::new(), Vec::new());
    for n in 0..runs() {
        let (frame, whole) = step(n);
        frames.push(frame);
        wholes.push(whole);
    }
    println!(
        "{surface:<9} {kind:<20} op+frame median {:>7.2}  worst {:>7.2}   frame median {:>7.2}  worst {:>7.2}",
        median(&wholes),
        worst(&wholes),
        median(&frames),
        worst(&frames)
    );
}

/// The operation, then the frame, timed: (frame ms, whole ms). A macro, so
/// that both parts can use the same surface.
macro_rules! timed {
    (|| $op:block, || $frame:block $(,)?) => {{
        let started = Instant::now();
        $op;
        let drawn = Instant::now();
        $frame;
        (ms(drawn), ms(started))
    }};
    (|| $op:expr, || $frame:block $(,)?) => {{
        let started = Instant::now();
        $op;
        let drawn = Instant::now();
        $frame;
        (ms(drawn), ms(started))
    }};
}

// --- Pictures ------------------------------------------------------------

/// A PNG of `w` by `h` pixels with a gradient and some noise, so it does not
/// compress to nothing.
fn png_bytes(w: u32, h: u32) -> Arc<[u8]> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("header");
        let mut data = Vec::with_capacity((w * h * 4) as usize);
        let mut seed = 12345u32;
        for y in 0..h {
            for x in 0..w {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                data.extend_from_slice(&[
                    (x * 255 / w) as u8,
                    (y * 255 / h) as u8,
                    ((seed >> 24) as u8 / 4).saturating_add(60),
                    255,
                ]);
            }
        }
        writer.write_image_data(&data).expect("data");
    }
    out.into()
}

// --- Slides --------------------------------------------------------------

fn blank_deck() -> SlideView {
    let source = aster_ooxml::pptx_save::blank::presentation(&[
        "Title Slide",
        "Title and Content",
        "Section Header",
        "Title Only",
        "Blank",
    ]);
    let presentation = aster_ooxml::pptx::read(source).expect("a blank deck");
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(WIDTH, HEIGHT, SCALE);
    view
}

/// A deck of `count` slides with pictures, gradients, shadows, a table and
/// a text box.
fn deck(count: usize) -> SlideView {
    let mut view = blank_deck();
    let picture = png_bytes(480, 320);
    for slide in 0..count {
        if slide > 0 {
            view.add_slide(3);
        }
        view.go_to(slide);
        if slide % 3 == 0 {
            view.insert_picture(picture.clone(), (480, 320));
        }
        if slide % 4 == 1 {
            view.insert_table(4, 5);
        }
        for kind in [NewShape::Rect, NewShape::Ellipse, NewShape::RoundRect] {
            view.insert_shape(kind);
            view.set_fill_gradient(&aster_slides::Gradient {
                stops: vec![
                    (0.0, [0x30, 0x60, 0xd0, 0xff]),
                    (1.0, [0xe0, 0x90, 0x30, 0xff]),
                ],
                angle: 45.0,
                path: None,
                focus: [0.0; 4],
                scaled: false,
                rotate_with_shape: true,
            });
            view.set_shadow_preset(aster_slides::ShadowPreset::BottomRight);
        }
        view.insert_shape(NewShape::TextBox);
        view.type_text("Quarterly numbers, 季度数字 and some more text to fill a line");
    }
    view.go_to(1);
    view
}

fn slides() {
    let started = Instant::now();
    let mut view = deck(24);
    println!(
        "slides: {} slides built in {:.0} ms",
        view.count(),
        ms(started)
    );
    row("slides", "first frame", |_| {
        let mut fresh = deck(6);
        let started = Instant::now();
        fresh.render();
        let t = ms(started);
        (t, t)
    });
    view.go_to(1);
    view.render();
    // The text box just made on slide 2 is where the caret is.
    view.insert_shape(NewShape::TextBox);
    view.type_text("x");
    row("slides", "caret blink", |n| {
        timed!(
            || view.set_caret_on(n % 2 == 0),
            || {
                view.render();
            },
        )
    });
    row("slides", "typed character", |n| {
        timed!(
            || {
                view.type_text(if n % 2 == 0 { "a" } else { "中" });
            },
            || {
                view.render();
            },
        )
    });
    row("slides", "small scroll (strip)", |n| {
        timed!(
            || {
                view.wheel(10.0, if n % 2 == 0 { 40.0 } else { -40.0 });
            },
            || {
                view.render();
            },
        )
    });
    // Selection changes: click the page at two places.
    let (cx, cy) = (f64::from(WIDTH) * 0.6, f64::from(HEIGHT) * 0.5);
    row("slides", "selection change", |n| {
        timed!(
            || {
                let dx = if n % 2 == 0 { 0.0 } else { 160.0 };
                view.press(cx + dx, cy + dx / 2.0, false, 1);
                view.release();
            },
            || {
                view.render();
            },
        )
    });
    // A drag: press on a shape, move in steps, release at the end.
    view.press(cx, cy, false, 1);
    row("slides", "shape drag step", |n| {
        let k = (n % 40) as f64;
        timed!(
            || {
                view.drag(cx + 4.0 * k, cy + 3.0 * k, false);
            },
            || {
                view.render();
            },
        )
    });
    view.release();
}

// --- Sheets --------------------------------------------------------------

fn workbook() -> aster_sheets::Workbook {
    use aster_sheets::chart::{
        AxisKind, AxisSide, Chart, ChartAxis, Grouping, LegendPos, Plot, PlotKind, Series,
        cell_source,
    };
    use aster_sheets::{
        Anchor, Cell, CellRef, CellStyle, Font, Format, Picture, Placement, SheetBuilder,
        SheetKind, Value, Workbook,
    };
    let mut sheet = SheetBuilder::new("S", SheetKind::Worksheet);
    for col in 0..10u32 {
        let mut cell = Cell::new(col, Value::Text(format!("Column {col}").into()));
        cell.style = 1;
        sheet.push(0, cell);
    }
    for row in 1..350u32 {
        for col in 0..10u32 {
            let value = if col == 0 {
                Value::Text(format!("Item {row}").into())
            } else {
                Value::Number(f64::from(row * (col + 3)) * 1.37)
            };
            let mut cell = Cell::new(col, value);
            cell.style = match col {
                0 => 0,
                1..=3 => 2,
                4..=6 => 3,
                _ => {
                    if row % 5 == 0 {
                        4
                    } else {
                        0
                    }
                }
            };
            sheet.push(row, cell);
        }
    }
    let series = |values: &str| Series {
        name: Some(cell_source("S!$B$1")),
        categories: Some(cell_source("S!$A$2:$A$13")),
        values: Some(cell_source(values)),
        fill: Some([0x30, 0x60, 0xd0, 0xff]),
        line: Some([0x30, 0x60, 0xd0, 0xff]),
        ..Series::default()
    };
    let axis = |id, kind, side, gridlines| ChartAxis {
        id,
        kind,
        side,
        deleted: false,
        reversed: false,
        min: None,
        max: None,
        major_unit: None,
        log_base: None,
        gridlines,
        title: None,
        format: None,
        labels: true,
    };
    let chart = Chart {
        title: Some("Totals".to_owned()),
        plots: vec![Plot {
            kind: PlotKind::Bar {
                horizontal: false,
                grouping: Grouping::Clustered,
                gap: 80.0,
                overlap: 0.0,
            },
            series: vec![series("S!$B$2:$B$13"), series("S!$C$2:$C$13")],
            axes: vec![1, 2],
        }],
        axes: vec![
            axis(1, AxisKind::Category, AxisSide::Bottom, false),
            axis(2, AxisKind::Value, AxisSide::Left, true),
        ],
        legend: Some(LegendPos::Bottom),
        visible_only: true,
        ..Chart::default()
    };
    sheet.pictures.push(Picture {
        placement: Placement::TwoCell {
            from: Anchor {
                cell: CellRef::new(2, 11),
                dx: 0.0,
                dy: 0.0,
            },
            to: Anchor {
                cell: CellRef::new(20, 18),
                dx: 0.0,
                dy: 0.0,
            },
        },
        image: None,
        name: "Chart 1".into(),
        chart: Some(Arc::new(chart)),
    });
    let font = |bold| {
        Arc::new(Font {
            bold,
            ..Font::default()
        })
    };
    let styles = vec![
        CellStyle::default(),
        CellStyle {
            font: font(true),
            fill: Some([0xdd, 0xe6, 0xf5, 0xff]),
            ..CellStyle::default()
        },
        CellStyle {
            format: Arc::new(Format::parse("#,##0.00")),
            ..CellStyle::default()
        },
        CellStyle {
            format: Arc::new(Format::parse("0.0%")),
            ..CellStyle::default()
        },
        CellStyle {
            font: font(true),
            fill: Some([0xff, 0xf0, 0xc0, 0xff]),
            ..CellStyle::default()
        },
    ];
    Workbook {
        sheets: vec![sheet.finish()],
        styles,
        ..Workbook::default()
    }
}

fn sheet() {
    use aster_sheets::CellRef;
    let mut view = SheetView::new(Arc::new(workbook()));
    view.resize(WIDTH, HEIGHT, SCALE);
    row("sheet", "first frame", |_| {
        let mut fresh = SheetView::new(Arc::new(workbook()));
        fresh.resize(WIDTH, HEIGHT, SCALE);
        let started = Instant::now();
        fresh.render();
        let t = ms(started);
        (t, t)
    });
    view.render();
    row("sheet", "caret blink", |n| {
        timed!(
            || view.set_caret_on(n % 2 == 0),
            || {
                view.render();
            },
        )
    });
    view.select(CellRef::new(5, 2));
    view.begin_edit(EditMode::Enter, Some("1".into()));
    row("sheet", "typed character", |_| {
        timed!(
            || {
                view.edit(|editor| editor.insert("2"));
            },
            || {
                view.render();
            },
        )
    });
    view.cancel_edit();
    row("sheet", "small scroll", |n| {
        timed!(
            || {
                view.scroll_by(0.0, if n % 2 == 0 { 60.0 } else { -60.0 });
            },
            || {
                view.render();
            },
        )
    });
    row("sheet", "selection change", |n| {
        timed!(
            || {
                view.key(if n % 2 == 0 {
                    SheetKey::Down
                } else {
                    SheetKey::Right
                });
            },
            || {
                view.render();
            },
        )
    });
}

// --- Writer --------------------------------------------------------------

fn paragraph(text: &str) -> Block {
    let look = RunLook {
        size: 11.0,
        ..RunLook::default()
    };
    Block::paragraph(Paragraph {
        runs: vec![Run::text(text, look.clone())],
        base: look.clone(),
        mark: look,
        ..Paragraph::default()
    })
}

fn writer_document(paragraphs: usize) -> Document {
    let latin = "The quick brown fox jumps over the lazy dog while the office suite lays \
                 out another paragraph of ordinary running text for the page. ";
    let chinese = "我们喜欢办公软件，也喜欢把文档排得整整齐齐，让每一页都清晰易读。";
    let blocks = (0..paragraphs)
        .map(|i| {
            if i % 3 == 2 {
                paragraph(&chinese.repeat(4))
            } else {
                paragraph(&latin.repeat(3))
            }
        })
        .collect();
    Document {
        body: Story { blocks, part: None },
        last_section: Arc::new(Section::default()),
        ..Document::default()
    }
}

fn writer_view() -> DocView {
    let mut view = DocView::new(writer_document(40));
    view.resize(WIDTH, HEIGHT, SCALE);
    view.set_zoom(Zoom::FitWidth);
    // A table and a picture, in the first pages.
    let start = view.document().start().expect("a start");
    view.go_to(&start);
    view.move_caret(Move::Down, false);
    view.insert_table(4, 4);
    view.move_caret(Move::Down, false);
    let _ = view.insert_picture(png_bytes(480, 320), (480, 320), None);
    view.go_to(&start);
    view
}

fn writer() {
    let mut view = writer_view();
    println!("writer: {} pages", view.page_count());
    row("writer", "first frame", |_| {
        let mut fresh = writer_view();
        let started = Instant::now();
        fresh.render();
        let t = ms(started);
        (t, t)
    });
    view.render();
    row("writer", "caret blink", |n| {
        timed!(
            || view.set_caret_on(n % 2 == 0),
            || {
                view.render();
            },
        )
    });
    row("writer", "typed character", |n| {
        timed!(
            || {
                view.type_text(if n % 2 == 0 { "a" } else { "中" });
            },
            || {
                view.render();
            },
        )
    });
    row("writer", "small scroll", |n| {
        timed!(
            || {
                view.scroll_by(if n % 2 == 0 { 80.0 } else { -80.0 });
            },
            || {
                view.render();
            },
        )
    });
    row("writer", "selection change", |n| {
        timed!(
            || {
                view.move_caret(
                    if n % 2 == 0 { Move::Down } else { Move::Right },
                    n % 3 == 0,
                );
            },
            || {
                view.render();
            },
        )
    });
}

// --- Markdown ------------------------------------------------------------

fn markdown_text() -> String {
    let mut text = String::new();
    for section in 0..60 {
        text.push_str(&format!("# Section {section} 第{section}节\n\n"));
        text.push_str(
            "Some *emphasised* and **strong** words, a [link](https://example.org), \
             `code` and 中文文字 in one paragraph that is long enough to wrap onto a second line.\n\n",
        );
        text.push_str("- first item\n- second item with more words\n- third item\n\n");
        text.push_str("```rust\nfn main() {\n    println!(\"hello\");\n}\n```\n\n");
        text.push_str("| a | b | c |\n|---|---|---|\n| 1 | 2 | 3 |\n| 4 | 5 | 6 |\n\n");
        text.push_str("> A quotation that goes on for a while to take some room.\n\n");
    }
    text
}

fn markdown() {
    let source = markdown_text();
    let mut view = TextView::new(ropey::Rope::from_str(&source));
    view.resize(WIDTH, HEIGHT, SCALE);
    row("markdown", "first frame", |_| {
        let mut fresh = TextView::new(ropey::Rope::from_str(&source));
        fresh.resize(WIDTH, HEIGHT, SCALE);
        let started = Instant::now();
        fresh.render();
        let t = ms(started);
        (t, t)
    });
    view.set_selection(200, 200);
    view.render();
    row("markdown", "caret blink", |n| {
        timed!(
            || view.set_caret_on(n % 2 == 0),
            || {
                view.render();
            },
        )
    });
    row("markdown", "typed character", |n| {
        timed!(
            || {
                let at = view.selection().1;
                view.replace_range(at..at, if n % 2 == 0 { "a" } else { "中" });
                view.reveal_caret();
            },
            || {
                view.render();
            },
        )
    });
    row("markdown", "small scroll", |n| {
        timed!(
            || {
                view.scroll_by(if n % 2 == 0 { 80.0 } else { -80.0 });
            },
            || {
                view.render();
            },
        )
    });
    row("markdown", "selection change", |n| {
        timed!(
            || {
                view.pointer_down(300.0 + 40.0 * (n % 10) as f64, 400.0, n % 3 == 0);
            },
            || {
                view.render();
            },
        )
    });
}

fn preview() {
    let source = markdown_text();
    let style = PreviewStyle {
        background: [0xff, 0xff, 0xff, 0xff],
        text: [0x0b, 0x0b, 0x0b, 0xff],
        secondary: [0x5a, 0x5a, 0x58, 0xff],
        tertiary: [0x76, 0x76, 0x74, 0xff],
        accent: [0x7c, 0x5c, 0xe0, 0xff],
        fill: [0xf1, 0xf1, 0xf0, 0xff],
        line: [0xde, 0xde, 0xdd, 0xff],
        selection: [0xe4, 0xdc, 0xfa, 0xff],
        callouts: [[0x40, 0x40, 0xd0, 0xff]; 5],
        code: [[0x80, 0x30, 0x30, 0xff]; 6],
        callout_labels: ["Note", "Tip", "Important", "Warning", "Caution"],
        font_size: 15.0,
        page: aster_surface::PageLayout {
            margin: 0.0,
            padding: 48.0,
            max_width: Some(890.0),
            min_aspect: None,
        },
    };
    let mut builder = PreviewBuilder::new();
    let mut view = PreviewView::new();
    view.resize(WIDTH, HEIGHT, SCALE);
    row("preview", "layout (worker)", |_| {
        let started = Instant::now();
        let layout = builder.build(&source, WIDTH, SCALE, &style);
        let t = ms(started);
        view.set_layout(Arc::new(layout));
        (t, t)
    });
    row("preview", "first frame", |_| {
        view.invalidate();
        let started = Instant::now();
        view.render();
        let t = ms(started);
        (t, t)
    });
    view.render();
    row("preview", "new layout + frame", |_| {
        let layout = builder.build(&source, WIDTH, SCALE, &style);
        let started = Instant::now();
        view.set_layout(Arc::new(layout));
        view.render();
        let t = ms(started);
        (t, t)
    });
    row("preview", "small scroll", |n| {
        timed!(
            || {
                view.scroll_by(if n % 2 == 0 { 80.0 } else { -80.0 });
            },
            || {
                view.render();
            },
        )
    });
    row("preview", "selection change", |n| {
        timed!(
            || {
                view.press(300.0 + 40.0 * (n % 10) as f64, 400.0, false);
                view.drag(600.0, 500.0);
            },
            || {
                view.render();
            },
        )
    });
}

fn main() {
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    let on = |name: &str| wanted.is_empty() || wanted.iter().any(|w| w == name);
    println!(
        "{WIDTH}x{HEIGHT} px at scale {SCALE}, {} runs, debug assertions {}, render threads {}",
        runs(),
        if cfg!(debug_assertions) { "on" } else { "off" },
        std::env::var("ASTER_RENDER_THREADS").unwrap_or_else(|_| "default".into())
    );
    if on("slides") {
        slides();
    }
    if on("sheet") {
        sheet();
    }
    if on("writer") {
        writer();
    }
    if on("markdown") {
        markdown();
    }
    if on("preview") {
        preview();
    }
}
