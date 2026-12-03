//! The view in text that runs down or up the page: the caret is a
//! horizontal bar, the keys are physical, a click finds its place.

use std::sync::Arc;

use aster_writer::{
    Block, Cell, Document, Margins, Paragraph, Path, Pos, Row, RowHeight, Run, RunLook, Section,
    Story, Table, TextDir,
};

use super::*;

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

fn vertical(direction: TextDir, texts: &[&str]) -> DocView {
    let cell = Cell {
        blocks: texts.iter().map(|t| pb(t)).collect(),
        direction,
        ..Cell::default()
    };
    let table = Table {
        columns: vec![2_000],
        rows: vec![Row {
            cells: vec![cell],
            height: RowHeight::Exactly(2_400),
            ..Row::default()
        }],
        ..Table::default()
    };
    let section = Section {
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
    };
    let document = Document {
        body: Story {
            blocks: vec![Block::table(table)],
            part: None,
        },
        last_section: Arc::new(section),
        ..Document::default()
    };
    let mut view = DocView::new(document);
    view.resize(600, 500, 1.0);
    view.set_zoom(Zoom::Percent(100.0));
    view
}

fn at(paragraph: usize, offset: usize) -> Pos {
    Pos::new(Path::body(0).cell_block(0, 0, paragraph), offset)
}

/// Click the middle of the caret bar of a place.
fn click(view: &mut DocView, pos: &Pos) {
    click_inside(view, pos, 1.0);
}

/// `inward` is added to the page y of the click: away from an edge the bar
/// may be on (the bottom edge of a row is where its height is dragged).
fn click_inside(view: &mut DocView, pos: &Pos, inward: f64) {
    let caret = view.layout().caret(pos).expect("a place on a page");
    let rect = view.page_rect(caret.page);
    let ppp = view.pixels_per_point();
    let (x, y) = if caret.is_flat() {
        (
            rect.x0 + f64::from(caret.x + caret.width / 2.0) * ppp,
            rect.y0 + f64::from(caret.top) * ppp + inward,
        )
    } else {
        (
            rect.x0 + f64::from(caret.x) * ppp,
            rect.y0 + f64::from(caret.top + caret.height / 2.0) * ppp,
        )
    };
    view.press(x, y, 1, false);
    view.release();
}

#[test]
fn the_caret_of_vertical_text_is_a_horizontal_bar() {
    let mut view = vertical(TextDir::Down, &["hello"]);
    click(&mut view, &at(0, 2));
    assert_eq!(view.caret(), Some(&at(0, 2)));
    let (_, _, width, height) = view.caret_rect().expect("a caret rectangle");
    assert!(width > height * 3.0, "{width} x {height}");
}

#[test]
fn clicking_a_place_of_turned_text_puts_the_caret_there() {
    for direction in [TextDir::Down, TextDir::DownUpright, TextDir::Up] {
        let mut view = vertical(direction, &["hello world", "second"]);
        for (k, len) in [(0, 11), (1, 6)] {
            for offset in [0, 1, len / 2, len] {
                if direction == TextDir::Up && offset == 0 {
                    // The start of text that runs up is on the bottom edge
                    // of the row, where a press drags the row's height: a
                    // click just inside it is on the first character.
                    click_inside(&mut view, &at(k, offset), -5.0);
                    let got = view.caret().expect("a caret");
                    assert!(got.path == at(k, 0).path && got.offset <= 1, "{got:?}");
                    continue;
                }
                let inward = if direction == TextDir::Up { 0.0 } else { 1.0 };
                click_inside(&mut view, &at(k, offset), inward);
                assert_eq!(
                    view.caret(),
                    Some(&at(k, offset)),
                    "{direction:?} {k} {offset}"
                );
            }
        }
    }
}

#[test]
fn the_arrow_keys_are_physical_in_text_that_runs_down() {
    let mut view = vertical(TextDir::Down, &["first", "second"]);
    click(&mut view, &at(0, 2));
    // Down goes on along the line, up goes back.
    assert!(view.move_caret(Move::Down, false));
    assert_eq!(view.caret(), Some(&at(0, 3)));
    assert!(view.move_caret(Move::Up, false));
    assert_eq!(view.caret(), Some(&at(0, 2)));
    // Left is the next line, which is the next paragraph; right goes back.
    assert!(view.move_caret(Move::Left, false));
    assert_eq!(view.caret().unwrap().path, at(1, 0).path);
    assert!(view.move_caret(Move::Right, false));
    assert_eq!(view.caret().unwrap().path, at(0, 0).path);
    // Home and End are the ends of the line.
    assert!(view.move_caret(Move::LineEnd, false));
    assert_eq!(view.caret(), Some(&at(0, 5)));
    assert!(view.move_caret(Move::LineStart, false));
    assert_eq!(view.caret(), Some(&at(0, 0)));
}

#[test]
fn the_arrow_keys_are_physical_in_text_that_runs_up() {
    let mut view = vertical(TextDir::Up, &["first", "second"]);
    click(&mut view, &at(0, 2));
    // The text reads from the bottom up: up goes on along the line.
    assert!(view.move_caret(Move::Up, false));
    assert_eq!(view.caret(), Some(&at(0, 3)));
    assert!(view.move_caret(Move::Down, false));
    assert_eq!(view.caret(), Some(&at(0, 2)));
    // The next line is to the right.
    assert!(view.move_caret(Move::Right, false));
    assert_eq!(view.caret().unwrap().path, at(1, 0).path);
    assert!(view.move_caret(Move::Left, false));
    assert_eq!(view.caret().unwrap().path, at(0, 0).path);
}

#[test]
fn a_selection_in_turned_text_has_rectangles_and_is_not_moved_by_horizontal_keys_alone() {
    let mut view = vertical(TextDir::Down, &["abcdef"]);
    click(&mut view, &at(0, 1));
    assert!(view.move_caret(Move::Down, true));
    assert!(view.move_caret(Move::Down, true));
    let rects = view.layout().selection(&at(0, 1), &at(0, 3));
    assert_eq!(rects.len(), 1);
    assert!(rects[0].1.height() > rects[0].1.width() * 0.4);
}

fn vertical_section(direction: TextDir, texts: &[&str]) -> DocView {
    let section = Section {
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
        vertical_text: true,
        direction,
        ..Section::default()
    };
    let document = Document {
        body: Story {
            blocks: texts.iter().map(|t| pb(t)).collect(),
            part: None,
        },
        last_section: Arc::new(section),
        ..Document::default()
    };
    let mut view = DocView::new(document);
    view.resize(600, 500, 1.0);
    view.set_zoom(Zoom::Percent(100.0));
    view
}

fn body_at(block: usize, offset: usize) -> Pos {
    Pos::new(Path::body(block), offset)
}

#[test]
fn clicks_and_keys_work_in_a_vertical_section() {
    let mut view = vertical_section(TextDir::DownUpright, &["hello world", "second"]);
    for (block, len) in [(0, 11), (1, 6)] {
        for offset in [1, len / 2, len] {
            click(&mut view, &body_at(block, offset));
            assert_eq!(
                view.caret(),
                Some(&body_at(block, offset)),
                "{block} {offset}"
            );
        }
    }
    // Down goes on along the line, left goes to the next line.
    click(&mut view, &body_at(0, 2));
    assert!(view.move_caret(Move::Down, false));
    assert_eq!(view.caret(), Some(&body_at(0, 3)));
    assert!(view.move_caret(Move::Left, false));
    assert_eq!(view.caret().unwrap().path, body_at(1, 0).path);
    assert!(view.move_caret(Move::Right, false));
    assert_eq!(view.caret().unwrap().path, body_at(0, 0).path);
}
