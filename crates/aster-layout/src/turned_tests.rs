//! Text that runs down or up the page: table cells, text boxes, sections.

use std::sync::Arc;

use aster_writer::*;

use crate::{Item, Layout, Layouter, TextItem, Turn};

fn look() -> RunLook {
    RunLook {
        size: 10.0,
        ..RunLook::default()
    }
}

fn pb(text: &str) -> Block {
    Block::paragraph(Paragraph {
        runs: vec![Run::text(text, look())],
        base: look(),
        mark: look(),
        ..Paragraph::default()
    })
}

fn small() -> Section {
    Section {
        page: (6_000, 4_000),
        margins: Margins {
            top: 400,
            right: 400,
            bottom: 400,
            left: 400,
            header: 200,
            footer: 200,
            gutter: 0,
        },
        ..Section::default()
    }
}

fn doc(blocks: Vec<Block>) -> Document {
    Document {
        body: Story { blocks, part: None },
        last_section: Arc::new(small()),
        ..Document::default()
    }
}

fn lay(document: &Document) -> Layout {
    Layouter::new().layout(document)
}

/// A table of one cell, 50 points wide, with `blocks` in it.
fn cell_doc(direction: TextDir, blocks: Vec<Block>, height: RowHeight) -> Document {
    let cell = Cell {
        blocks,
        direction,
        ..Cell::default()
    };
    let table = Table {
        columns: vec![1_000],
        rows: vec![Row {
            cells: vec![cell],
            height,
            ..Row::default()
        }],
        ..Table::default()
    };
    doc(vec![Block::table(table)])
}

fn turned(layout: &Layout) -> Vec<&TextItem> {
    layout.pages[0]
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Text(text) if text.turn.is_turned() => Some(text),
            _ => None,
        })
        .collect()
}

fn at(path: Path, offset: usize) -> Pos {
    Pos::new(path, offset)
}

/// The text of the first cell's `k`-th paragraph.
fn cell_path(k: usize) -> Path {
    Path::body(0).cell_block(0, 0, k)
}

#[test]
fn a_cell_with_text_running_down_is_a_block_turned_clockwise() {
    let document = cell_doc(
        TextDir::DownUpright,
        vec![pb("abc")],
        RowHeight::Exactly(2_000),
    );
    let layout = lay(&document);
    let grid = layout.table_grids(0).next().expect("a table");
    let items = turned(&layout);
    assert_eq!(items.len(), 1, "{items:?}");
    let item = items[0];
    assert_eq!(item.turn, Turn::Cw);
    assert!(item.upright);
    // The first line is against the right edge less the cell margin, the
    // text starts at the top.
    let right = grid.columns[1] - 5.75;
    assert!((item.x - right).abs() < 0.01, "{} {right}", item.x);
    assert!((item.y - grid.rows[0].top).abs() < 0.01);
    // A caret is a horizontal bar, and it moves down the page along the
    // line.
    let start = layout.caret(&at(cell_path(0), 0)).unwrap();
    let end = layout.caret(&at(cell_path(0), 3)).unwrap();
    assert!(start.is_flat() && end.is_flat());
    assert!((start.top - grid.rows[0].top).abs() < 0.01);
    assert!(end.top > start.top + 10.0, "{start:?} {end:?}");
    // The bar spans the line, which is as thick as a line of text, and its
    // right end is at the cell's inner right edge.
    assert!((start.x + start.width - right).abs() < 0.01, "{start:?}");
    assert!(start.width > 8.0 && start.width < 16.0, "{start:?}");
}

#[test]
fn a_cell_with_text_running_up_starts_at_the_bottom_left() {
    let document = cell_doc(TextDir::Up, vec![pb("abc")], RowHeight::Exactly(2_000));
    let layout = lay(&document);
    let grid = layout.table_grids(0).next().unwrap();
    let items = turned(&layout);
    assert_eq!(items[0].turn, Turn::Ccw);
    assert!(!items[0].upright);
    let left = grid.columns[0] + 5.75;
    assert!((items[0].x - left).abs() < 0.01);
    assert!((items[0].y - grid.rows[0].bottom).abs() < 0.01);
    let start = layout.caret(&at(cell_path(0), 0)).unwrap();
    let end = layout.caret(&at(cell_path(0), 3)).unwrap();
    assert!((start.x - left).abs() < 0.01, "{start:?}");
    assert!((start.top - grid.rows[0].bottom).abs() < 0.01);
    assert!(end.top < start.top - 10.0, "{start:?} {end:?}");
}

#[test]
fn the_lines_stack_from_the_right_for_down_and_from_the_left_for_up() {
    // A line that is 20 points long holds about three letters.
    let text = "aaa bbb ccc";
    let down = lay(&cell_doc(
        TextDir::Down,
        vec![pb(text)],
        RowHeight::Exactly(400),
    ));
    let first = down.caret(&at(cell_path(0), 0)).unwrap();
    let last = down.caret(&at(cell_path(0), text.len())).unwrap();
    assert!(last.x + last.width <= first.x + 0.01, "{first:?} {last:?}");
    assert!(last.x < first.x);
    let up = lay(&cell_doc(
        TextDir::Up,
        vec![pb(text)],
        RowHeight::Exactly(400),
    ));
    let first = up.caret(&at(cell_path(0), 0)).unwrap();
    let last = up.caret(&at(cell_path(0), text.len())).unwrap();
    assert!(last.x > first.x, "{first:?} {last:?}");
}

#[test]
fn the_height_of_a_row_follows_the_line_length_rules() {
    let long = "abcdefghijklmnopqrstuvwxyz";
    // Fixed height: that is the line length, the text wraps.
    let fixed = lay(&cell_doc(
        TextDir::Down,
        vec![pb(long)],
        RowHeight::Exactly(1_000),
    ));
    let g = fixed.table_grids(0).next().unwrap();
    assert!((g.rows[0].height - 50.0).abs() < 0.01);
    assert!(fixed.caret(&at(cell_path(0), long.len())).unwrap().x < g.columns[1] - 6.0);
    // Automatic and alone: the text on one line.
    let auto = lay(&cell_doc(TextDir::Down, vec![pb(long)], RowHeight::Auto));
    let h = auto.table_grids(0).next().unwrap().rows[0].height;
    let end = auto.caret(&at(cell_path(0), long.len())).unwrap();
    let start = auto.caret(&at(cell_path(0), 0)).unwrap();
    assert!(h > 80.0, "{h}");
    assert!(
        (end.top - start.top - (h - 0.0)).abs() < 2.0,
        "{h} {start:?} {end:?}"
    );
    assert!((end.x - start.x).abs() < 0.5, "one line");
    // Automatic with another cell that has text: its height.
    let other = Cell {
        blocks: vec![pb("x"), pb("y"), pb("z")],
        ..Cell::default()
    };
    let down = Cell {
        blocks: vec![pb(long)],
        direction: TextDir::Down,
        ..Cell::default()
    };
    let table = Table {
        columns: vec![1_000, 1_000],
        rows: vec![Row {
            cells: vec![other, down],
            ..Row::default()
        }],
        ..Table::default()
    };
    let shared = lay(&doc(vec![Block::table(table)]));
    let h = shared.table_grids(0).next().unwrap().rows[0].height;
    assert!(h < 50.0, "the three short lines set the row: {h}");
}

#[test]
fn the_row_of_a_long_text_is_not_taller_than_the_body() {
    let long = "w".repeat(2_000);
    let layout = lay(&cell_doc(TextDir::Down, vec![pb(&long)], RowHeight::Auto));
    let g = layout.table_grids(0).next().unwrap();
    // The page is 200 points tall with 20 point margins.
    assert!(g.rows[0].height <= 160.0 + 0.01, "{}", g.rows[0].height);
}

#[test]
fn every_caret_of_a_turned_cell_is_found_again_by_clicking_it() {
    for direction in [TextDir::Down, TextDir::DownUpright, TextDir::Up] {
        let text = "hello world and more";
        let layout = lay(&cell_doc(
            direction,
            vec![pb(text), pb("second paragraph")],
            RowHeight::Exactly(1_200),
        ));
        for (k, len) in [(0usize, text.len()), (1, "second paragraph".len())] {
            for offset in 0..=len {
                let pos = at(cell_path(k), offset);
                let caret = layout.caret(&pos).expect("a caret");
                let (x, y) = (caret.x + caret.width / 2.0, caret.top);
                let hit = layout.hit(caret.page, x, y).expect("a hit");
                assert_eq!(hit, pos, "{direction:?} {k} {offset} at ({x}, {y})");
            }
        }
    }
}

#[test]
fn selection_rectangles_follow_the_turned_line() {
    let layout = lay(&cell_doc(
        TextDir::Down,
        vec![pb("abcdef")],
        RowHeight::Exactly(2_000),
    ));
    let rects = layout.selection(&at(cell_path(0), 1), &at(cell_path(0), 4));
    assert_eq!(rects.len(), 1, "{rects:?}");
    let r = rects[0].1;
    let a = layout.caret(&at(cell_path(0), 1)).unwrap();
    let b = layout.caret(&at(cell_path(0), 4)).unwrap();
    assert!(
        (r.y0 - a.top).abs() < 0.01 && (r.y1 - b.top).abs() < 0.01,
        "{r:?}"
    );
    assert!(r.width() > 8.0 && r.width() < 16.0 && r.height() > 10.0);
}

#[test]
fn the_keys_between_lines_go_to_the_line_on_the_left_for_text_running_down() {
    // Two paragraphs: the second is the next line, to the left.
    let layout = lay(&cell_doc(
        TextDir::Down,
        vec![pb("first"), pb("second")],
        RowHeight::Exactly(2_000),
    ));
    let from = at(cell_path(0), 2);
    assert_eq!(layout.turn_at(None, &from), Turn::Cw);
    let goal = layout.goal_on(None, &from).unwrap();
    let next = layout
        .below_on(None, &from, goal)
        .expect("the line to the left");
    assert_eq!(next.path, cell_path(1));
    let here = layout.caret(&from).unwrap();
    let there = layout.caret(&next).unwrap();
    assert!(there.x < here.x, "{here:?} {there:?}");
    // The goal is kept along the line: the same height on the page.
    assert!((there.top - here.top).abs() < 6.0, "{here:?} {there:?}");
    let back = layout.above_on(None, &next, goal).unwrap();
    assert_eq!(back.path, cell_path(0));
    // Home and End are the ends of the line.
    assert_eq!(layout.line_start(&from).unwrap().offset, 0);
    assert_eq!(layout.line_end(&from).unwrap().offset, 5);
}

#[test]
fn an_east_asian_line_with_latin_in_it_has_upright_runs() {
    let layout = lay(&cell_doc(
        TextDir::DownUpright,
        vec![pb("日本abc語、")],
        RowHeight::Exactly(3_000),
    ));
    let items = turned(&layout);
    let paragraph = &items[0].paragraph;
    let runs = paragraph.draw_runs_vertical_in(0..1);
    let upright: usize = runs
        .iter()
        .filter(|r| r.upright)
        .map(|r| r.glyphs.len())
        .sum();
    let lying: usize = runs
        .iter()
        .filter(|r| !r.upright)
        .map(|r| r.glyphs.len())
        .sum();
    assert_eq!(upright, 4, "日, 本, 語 and the comma");
    assert_eq!(lying, 3, "abc");
    assert!(
        runs.iter().any(|r| r.corner),
        "the comma stands in the corner"
    );
    assert!(
        runs.iter()
            .all(|r| !r.upright || r.advances.len() == r.glyphs.len())
    );
    // A cell that is not set to stand upright keeps everything on its side.
    let plain = lay(&cell_doc(
        TextDir::Down,
        vec![pb("日本abc")],
        RowHeight::Exactly(3_000),
    ));
    assert!(!turned(&plain)[0].upright);
}

#[test]
fn a_cell_that_is_not_vertical_lays_out_as_before() {
    let a = lay(&cell_doc(
        TextDir::Horizontal,
        vec![pb("abc")],
        RowHeight::Auto,
    ));
    assert!(turned(&a).is_empty());
    let caret = a.caret(&at(cell_path(0), 1)).unwrap();
    assert!(!caret.is_flat());
}

#[test]
fn a_turned_cell_does_not_split_across_pages() {
    // A fixed row of 120 points does not fit the 20 points left on the page.
    let mut blocks: Vec<Block> = (0..9).map(|_| pb("filler")).collect();
    let cell = Cell {
        blocks: vec![pb("turned")],
        direction: TextDir::Down,
        ..Cell::default()
    };
    blocks.push(Block::table(Table {
        columns: vec![1_000],
        rows: vec![Row {
            cells: vec![cell],
            height: RowHeight::Exactly(2_400),
            ..Row::default()
        }],
        ..Table::default()
    }));
    let layout = lay(&doc(blocks));
    assert_eq!(layout.pages.len(), 2);
    let grids: Vec<_> = (0..2).flat_map(|p| layout.table_grids(p)).collect();
    assert_eq!(grids.len(), 1, "the row is on one page, whole");
    assert!(grids[0].rows[0].starts && grids[0].rows[0].finishes);
}

/// A text box `w` by `h` points (twips of 20) anchored in a paragraph.
fn box_doc(direction: TextDir, autofit: bool, text: &str, w: i64, h: i64) -> Document {
    let drawing = Drawing {
        size: (w * 12_700, h * 12_700),
        content: DrawingContent::TextBox(TextBox {
            blocks: vec![pb(text)],
            fill: None,
            line: None,
            insets: [0; 4],
            autofit,
            shape: None,
            direction,
        }),
        float: None,
        alt: None,
        vml: false,
    };
    let host = Paragraph {
        runs: vec![Run {
            text: aster_writer::OBJECT.to_string(),
            kind: Inline::Drawing(Arc::new(drawing)),
            look: look(),
            ..Run::default()
        }],
        base: look(),
        mark: look(),
        ..Paragraph::default()
    };
    doc(vec![Block::paragraph(host)])
}

fn box_story(document: &Document) -> StoryId {
    document.text_box_sites().first().expect("a text box").id
}

#[test]
fn a_text_box_with_vertical_text_is_a_turned_block_in_its_frame() {
    let document = box_doc(TextDir::Down, false, "hello", 100, 60);
    let layout = lay(&document);
    let items = turned(&layout);
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0].turn, Turn::Cw);
    let frames = layout.text_boxes(0);
    assert_eq!(frames.len(), 1);
    let frame = frames[0].1;
    assert!((frame.width() - 100.0).abs() < 0.01 && (frame.height() - 60.0).abs() < 0.01);
    // The first line is at the right edge of the frame and the text starts
    // at its top.
    assert!((items[0].x - frame.x1).abs() < 0.01);
    assert!((items[0].y - frame.y0).abs() < 0.01);
    let story = box_story(&document);
    let pos = Pos::new(Path::in_story(story, 0), 5);
    let caret = layout.caret(&pos).unwrap();
    assert!(caret.is_flat());
    assert!(caret.top > frame.y0 && caret.top < frame.y1);
    // A click on the caret finds it again.
    let hit = layout
        .hit_in(caret.page, story, caret.x + caret.width / 2.0, caret.top)
        .unwrap();
    assert_eq!(hit, pos);

    let up = lay(&box_doc(TextDir::Up, false, "hello", 100, 60));
    let items = turned(&up);
    assert_eq!(items[0].turn, Turn::Ccw);
    let frame = up.text_boxes(0)[0].1;
    assert!((items[0].x - frame.x0).abs() < 0.01);
    assert!((items[0].y - frame.y1).abs() < 0.01);
}

#[test]
fn a_box_that_fits_its_text_grows_across_the_lines_when_they_run_down() {
    let wide = lay(&box_doc(TextDir::Down, true, "one", 20, 300));
    let narrow_frame = wide.text_boxes(0)[0].1;
    let many = lay(&box_doc(TextDir::Down, true, &"word ".repeat(80), 20, 100));
    let frame = many.text_boxes(0)[0].1;
    assert!((frame.height() - 100.0).abs() < 0.01, "the height stays");
    assert!(
        frame.width() > narrow_frame.width() + 20.0,
        "{frame:?} {narrow_frame:?}"
    );
}

#[test]
fn a_box_that_is_not_turned_is_laid_out_as_before() {
    let layout = lay(&box_doc(TextDir::Horizontal, false, "hello", 100, 60));
    assert!(turned(&layout).is_empty());
}

fn picture(width: f64, height: f64, float: Option<Float>) -> Run {
    Run::object(
        Inline::Drawing(Arc::new(Drawing {
            size: ((width * 12_700.0) as i64, (height * 12_700.0) as i64),
            content: DrawingContent::Picture(Picture {
                image: Arc::from(vec![0u8; 4]),
                crop: [0.0; 4],
            }),
            float,
            alt: None,
            vml: false,
        })),
        look(),
    )
}

fn pictures(layout: &Layout) -> Vec<crate::Rect> {
    layout.pages[0]
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Picture(p) => Some(p.rect),
            _ => None,
        })
        .collect()
}

/// A paragraph with text, an inline picture and a floating picture placed
/// at `x`, `y` from the margin and the paragraph.
fn with_pictures(direction: TextDir, x: i64, y: i64) -> Document {
    let float = Float {
        x: FloatAxis {
            from: FloatFrom::Margin,
            at: FloatAt::Offset(x * 12_700),
        },
        y: FloatAxis {
            from: FloatFrom::Paragraph,
            at: FloatAt::Offset(y * 12_700),
        },
        wrap: Wrap::Square,
        wrap_text: WrapText::BothSides,
        behind: false,
        distance: [0; 4],
        polygon: None,
    };
    let paragraph = Paragraph {
        runs: vec![
            Run::text("abc ", look()),
            picture(20.0, 20.0, None),
            Run::text(" def", look()),
            picture(30.0, 30.0, Some(float)),
        ],
        base: look(),
        mark: look(),
        ..Paragraph::default()
    };
    cell_doc(
        direction,
        vec![Block::paragraph(paragraph)],
        RowHeight::Exactly(2_000),
    )
}

#[test]
fn pictures_in_a_turned_cell_stay_inside_it_and_the_text_is_found() {
    for direction in [TextDir::Down, TextDir::DownUpright, TextDir::Up] {
        // Far outside to the right and below, far outside to the left and
        // above, and in the middle.
        for (x, y) in [(900, 900), (-900, -900), (10, 10)] {
            let document = with_pictures(direction, x, y);
            let layout = lay(&document);
            let grid = layout.table_grids(0).next().expect("a table");
            let (left, right) = (grid.columns[0], grid.columns[1]);
            let (top, bottom) = (grid.rows[0].top, grid.rows[0].bottom);
            let found = pictures(&layout);
            assert_eq!(found.len(), 2, "{direction:?} {x} {y}: {found:?}");
            for r in found {
                assert!(
                    r.x0 >= left - 0.01 && r.x1 <= right + 0.01,
                    "{direction:?} {x} {y}: {r:?} in {left}..{right}"
                );
                assert!(
                    r.y0 >= top - 0.01 && r.y1 <= bottom + 0.01,
                    "{direction:?} {x} {y}: {r:?} in {top}..{bottom}"
                );
            }
            // Every place of the paragraph has a caret.
            let Block::Table(table) = &document.body.blocks[0] else {
                unreachable!()
            };
            let Block::Paragraph(p) = &table.rows[0].cells[0].blocks[0] else {
                unreachable!()
            };
            for offset in 0..=p.text().len() {
                assert!(
                    layout.caret(&at(cell_path(0), offset)).is_some(),
                    "{direction:?} offset {offset}"
                );
            }
        }
    }
}
