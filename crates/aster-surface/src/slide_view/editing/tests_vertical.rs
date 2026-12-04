//! Tests of vertical text and of text in columns in the view: the commands
//! that set the direction and the direction of columns, where a character is
//! drawn and the click that finds it again (for every direction, with and
//! without columns), the arrow keys, fitting a box and a turned cell.

use std::sync::Arc;

use aster_slides::edit::TextPos;
use aster_slides::{
    AutoFit, CellDirection, CellRange, Frame, Geometry, Role, Shape, TextBody, TextDirection,
};
use vello_cpu::kurbo::Point;

use super::*;
use crate::slide_view::SlideView;
use crate::text_surface::ImeEvent;

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

const ALL: [TextDirection; 7] = [
    TextDirection::Horizontal,
    TextDirection::Down,
    TextDirection::Up,
    TextDirection::EastAsian,
    TextDirection::Stacked,
    TextDirection::StackedRtl,
    TextDirection::Mongolian,
];

fn blank_slide() -> SlideView {
    let bytes = aster_ooxml::pptx_save::blank::presentation(&NAMES);
    let presentation = aster_ooxml::pptx::read(bytes).unwrap();
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(1600, 1000, 1.0);
    view.render();
    assert!(view.add_slide(4));
    view
}

fn text_box(width: i64, height: i64, text: &str) -> Shape {
    let mut shape = Shape::new(
        Frame::new(1_000_000, 800_000, width, height),
        Geometry::Rect,
        Role::Shape,
    );
    let mut body = TextBody::default();
    body.ensure_paragraph();
    body.insert(TextPos::default(), text);
    shape.text = Some(body);
    shape
}

fn push(view: &mut SlideView, shape: Shape) -> usize {
    let index = view.current();
    let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
    slide.shapes.push(shape);
    let last = slide.shapes.len() - 1;
    view.forget(None);
    view.render();
    last
}

fn body(view: &SlideView, shape: usize) -> &TextBody {
    view.presentation().slides[view.current()].shapes[shape]
        .text
        .as_ref()
        .unwrap()
}

const TEXT: &str = "春眠不覚暁、ABC 処処聞啼鳥。夜来風雨声 123 花落知多少";

/// The point on the page at the middle of the character at `offset`.
fn centre_of(view: &mut SlideView, shape: usize, offset: usize) -> Point {
    let laid = view.text_layout(shape, None).unwrap();
    let (rect, transform) = view.text_space(shape, None).unwrap();
    let at = text_space::piece_of(&laid.paras, 0, offset).unwrap();
    let para = &laid.paras[at];
    let paragraph = para.laid.as_ref().unwrap();
    let len = paragraph.text()[offset..]
        .chars()
        .next()
        .unwrap()
        .len_utf8();
    let [x0, y0, x1, y1] = paragraph.rects(offset..offset + len)[0];
    transform
        * Point::new(
            rect.x0 + para.x + f64::from(x0 * 3.0 + x1) / 4.0,
            rect.y0 + para.y + f64::from(y0 + y1) / 2.0,
        )
}

fn offsets(text: &str) -> Vec<usize> {
    text.char_indices()
        .filter(|(_, c)| !c.is_whitespace())
        .map(|(i, _)| i)
        .collect()
}

fn round_trip(view: &mut SlideView, shape: usize, what: &str) {
    for offset in offsets(TEXT) {
        let point = centre_of(view, shape, offset);
        let found = view.text_at_in(shape, None, point).unwrap();
        assert_eq!(found, TextPos::new(0, offset), "{what} at {offset}");
    }
}

#[test]
fn a_click_on_a_character_finds_it_in_every_direction() {
    for direction in ALL {
        let mut view = blank_slide();
        let a = push(&mut view, text_box(2_400_000, 3_000_000, TEXT));
        view.select_shape(a);
        if direction != TextDirection::Horizontal {
            assert!(view.set_text_direction(direction));
        }
        round_trip(&mut view, a, direction.name());
    }
}

#[test]
fn a_click_on_a_character_finds_it_with_columns() {
    for direction in ALL {
        let mut view = blank_slide();
        let a = push(&mut view, text_box(3_600_000, 1_300_000, TEXT));
        view.select_shape(a);
        assert!(view.set_text_direction(direction) || direction == TextDirection::Horizontal);
        assert!(view.set_columns(3, 100_000));
        round_trip(&mut view, a, &format!("{} in columns", direction.name()));
        for rtl in [true, false] {
            view.set_columns_rtl(rtl);
            round_trip(&mut view, a, &format!("{} rtl {rtl}", direction.name()));
        }
    }
}

#[test]
fn text_runs_into_the_next_column_when_the_first_is_full() {
    let mut view = blank_slide();
    let text = "one two three four five six seven eight nine ten eleven twelve";
    let a = push(&mut view, text_box(3_000_000, 700_000, text));
    view.select_shape(a);
    assert!(view.set_columns(3, 0));
    let laid = view.text_layout(a, None).unwrap();
    let columns: Vec<usize> = laid.paras.iter().map(|p| p.column).collect();
    assert_eq!(columns.first(), Some(&0));
    assert!(columns.contains(&1), "{columns:?}");
    assert!(columns.windows(2).all(|w| w[0] <= w[1]), "{columns:?}");
    // Every piece is a piece of the one paragraph, and the next column
    // starts at the top.
    assert!(laid.paras.iter().all(|p| p.index == 0));
    let first_of_next = laid.paras.iter().find(|p| p.column == 1).unwrap();
    assert!((first_of_next.y - laid.paras[0].y).abs() < 1.0);
    // With one column it is a single piece.
    assert!(view.set_columns(1, 0));
    assert_eq!(view.text_layout(a, None).unwrap().paras.len(), 1);
}

#[test]
fn the_glyphs_of_a_piece_in_a_later_column_are_drawn_at_the_top_of_it() {
    let mut view = blank_slide();
    let text = "one two three four five six seven eight nine ten eleven twelve";
    let a = push(&mut view, text_box(3_000_000, 700_000, text));
    view.select_shape(a);
    assert!(view.set_columns(3, 0));
    let laid = view.text_layout(a, None).unwrap();
    assert!(laid.paras.iter().any(|p| p.column > 0));
    for para in &laid.paras {
        let paragraph = para.laid.as_ref().unwrap();
        let lines = paragraph.lines().len();
        let height = paragraph.height();
        for run in paragraph.draw_runs_in(0..lines) {
            for glyph in &run.glyphs {
                assert!(
                    glyph.y >= 0.0 && glyph.y <= height + 1.0,
                    "column {}: glyph at {} in a piece {height} high",
                    para.column,
                    glyph.y
                );
            }
        }
    }
}

#[test]
fn the_direction_is_set_queried_and_undone_in_one_step() {
    let mut view = blank_slide();
    let a = push(&mut view, text_box(2_000_000, 3_000_000, "春眠"));
    view.select_shape(a);
    assert!(view.can_set_text_direction());
    assert_eq!(view.text_direction(), Some(TextDirection::Horizontal));
    assert!(!view.set_text_direction(TextDirection::Horizontal));
    assert!(view.set_text_direction(TextDirection::EastAsian));
    assert!(!view.set_text_direction(TextDirection::EastAsian));
    assert_eq!(view.text_direction(), Some(TextDirection::EastAsian));
    assert!(view.undo());
    assert_eq!(body(&view, a).direction, TextDirection::Horizontal);
    assert!(view.set_columns_rtl(true));
    assert!(body(&view, a).column_rtl);
    assert!(view.undo());
    assert!(!body(&view, a).column_rtl);
    // Nothing selected: nothing to act on.
    view.selection = Selection::None;
    assert!(!view.can_set_text_direction());
    assert!(!view.set_text_direction(TextDirection::Down));
}

#[test]
fn the_direction_commands_commit_a_composition_first() {
    for which in 0..2 {
        let mut view = blank_slide();
        let a = push(&mut view, text_box(2_000_000, 3_000_000, "HELLO"));
        view.select_shape(a);
        assert!(view.begin_typing());
        assert!(view.ime(ImeEvent::Preedit {
            text: "ni".into(),
            cursor: Some((2, 2)),
        }));
        assert!(view.is_composing());
        if which == 0 {
            view.set_text_direction(TextDirection::Down);
        } else {
            view.set_columns_rtl(true);
        }
        assert!(!view.is_composing());
    }
}

#[test]
fn a_box_that_grows_grows_sideways_when_its_lines_run_down() {
    let mut view = blank_slide();
    let a = push(&mut view, text_box(4_000_000, 2_000_000, "春眠不覚暁"));
    view.select_shape(a);
    assert!(view.set_text_direction(TextDirection::EastAsian));
    let before = view.presentation().slides[view.current()].shapes[a].frame;
    assert!(view.set_autofit(AutoFit::Grow));
    let after = view.presentation().slides[view.current()].shapes[a].frame;
    // One line: the width follows the line, the height stays.
    assert!(after.width < before.width, "{before:?} {after:?}");
    assert_eq!(after.height, before.height);
}

#[test]
fn a_box_that_shrinks_its_text_fits_the_columns() {
    let mut view = blank_slide();
    let text = "one two three four five six seven eight nine ten eleven twelve thirteen fourteen";
    let a = push(&mut view, text_box(3_000_000, 500_000, text));
    view.select_shape(a);
    assert!(view.set_columns(2, 0));
    assert!(view.set_autofit(AutoFit::Shrink));
    let scale = body(&view, a).font_scale;
    assert!(scale < 1.0 && scale > 0.0, "{scale}");
    // The text of the last column ends inside the box.
    let laid = view.text_layout(a, None).unwrap();
    let emu = view.presentation().slides[view.current()].shapes[a]
        .frame
        .height as f64;
    let height = emu * laid_scale(&mut view);
    let bottom = laid
        .paras
        .iter()
        .map(|p| p.y + p.height)
        .fold(0.0, f64::max);
    assert!(bottom <= height + 2.0, "{bottom} {height}");
}

/// Pixels to an EMU of the page as drawn.
fn laid_scale(view: &mut SlideView) -> f64 {
    let (_, per) = view.page();
    per
}

#[test]
fn the_arrow_keys_follow_the_screen_in_vertical_text() {
    let arrow_for_screen = SlideView::arrow_for_screen;
    // Lines run down and stack to the left: Down goes on in the line, Left
    // goes to the next line.
    assert_eq!(
        arrow_for_screen(TextDirection::Down, CaretMove::Down),
        CaretMove::Right
    );
    assert_eq!(
        arrow_for_screen(TextDirection::Down, CaretMove::Left),
        CaretMove::Down
    );
    assert_eq!(
        arrow_for_screen(TextDirection::Down, CaretMove::Up),
        CaretMove::Left
    );
    assert_eq!(
        arrow_for_screen(TextDirection::Horizontal, CaretMove::Left),
        CaretMove::Left
    );
    // Lines run up: Up goes on, Right goes to the next line.
    assert_eq!(
        arrow_for_screen(TextDirection::Up, CaretMove::Up),
        CaretMove::Right
    );
    assert_eq!(
        arrow_for_screen(TextDirection::Up, CaretMove::Right),
        CaretMove::Down
    );
}

#[test]
fn a_turned_cell_is_as_high_as_its_longest_line_and_clicks_find_its_text() {
    let mut view = blank_slide();
    let slide = view.current();
    assert!(view.insert_table(2, 2));
    let table = view.presentation().slides[slide]
        .shapes
        .iter()
        .position(|s| s.table.is_some())
        .unwrap();
    view.select_shape(table);
    view.selection = Selection::Text {
        shape: table,
        cell: Some((0, 0)),
        anchor: TextPos::new(0, 0),
        caret: TextPos::new(0, 0),
    };
    assert!(view.type_text(TEXT));
    let flat = view.cell_rect(table, (0, 0)).unwrap();
    {
        let presentation = Arc::make_mut(&mut view.presentation);
        let t = presentation.slides[slide].shapes[table]
            .table
            .as_mut()
            .unwrap();
        assert!(t.set_direction(CellRange::new((0, 0), (0, 0)), CellDirection::EastAsian));
    }
    view.forget(None);
    view.render();
    let turned = view.cell_rect(table, (0, 0)).unwrap();
    // The text no longer wraps at the cell's width: the row is as high as
    // the one long line asks, so the cell is much higher than before.
    assert!(turned.height() > flat.height() * 2.0, "{flat:?} {turned:?}");
    // And the click finds each character of it.
    for offset in offsets(TEXT) {
        let laid = view.text_layout(table, Some((0, 0))).unwrap();
        let (rect, transform) = view.text_space(table, Some((0, 0))).unwrap();
        let at = text_space::piece_of(&laid.paras, 0, offset).unwrap();
        let para = &laid.paras[at];
        let paragraph = para.laid.as_ref().unwrap();
        let len = paragraph.text()[offset..]
            .chars()
            .next()
            .unwrap()
            .len_utf8();
        let [x0, y0, x1, y1] = paragraph.rects(offset..offset + len)[0];
        let point = transform
            * Point::new(
                rect.x0 + para.x + f64::from(x0 * 3.0 + x1) / 4.0,
                rect.y0 + para.y + f64::from(y0 + y1) / 2.0,
            );
        let found = view.text_at_in(table, Some((0, 0)), point).unwrap();
        assert_eq!(found, TextPos::new(0, offset), "cell at {offset}");
    }
}
