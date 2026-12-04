//! Tests of how the four parts of Slides batch 2 work together: shape look
//! and geometry, text look, tables, and selecting several shapes with the
//! clipboard.

use std::sync::Arc;

use vello_cpu::kurbo::Point;

use aster_slides::{
    Anchor, Arrow, ArrowKind, ArrowSize, Dash, Fill, Frame, Geometry, LineSpacing, Outline, Role,
    Shape, TextBody,
};

use super::*;
use crate::slide_view::{FillState, LineStyle, SlideView};
use crate::text_surface::ImeEvent;

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn blank_bytes() -> Vec<u8> {
    aster_ooxml::pptx_save::blank::presentation(&NAMES)
}

fn view() -> SlideView {
    let presentation = aster_ooxml::pptx::read(blank_bytes()).unwrap();
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(1600, 1000, 1.0);
    view.render();
    view
}

/// A view on a slide of the Blank layout (nothing inherited).
fn blank_slide() -> SlideView {
    let mut view = view();
    assert!(view.add_slide(4));
    view
}

fn slide_shapes(view: &SlideView) -> &[Shape] {
    &view.presentation().slides[view.current()].shapes
}

fn text_box(x: i64, y: i64, text: &str) -> Shape {
    let mut shape = Shape::new(
        Frame::new(x, y, 2_000_000, 600_000),
        Geometry::Rect,
        Role::Shape,
    );
    let mut body = TextBody::default();
    body.ensure_paragraph();
    body.insert(aster_slides::edit::TextPos::default(), text);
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

fn push_table(view: &mut SlideView, rows: usize, columns: usize) -> usize {
    assert!(view.insert_table(rows, columns));
    view.render();
    let shape = view.selection().shape().unwrap();
    view.escape();
    shape
}

fn set_cell(view: &mut SlideView, shape: usize, at: (usize, usize), text: &str) {
    let index = view.current();
    let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
    let cell = &mut slide.shapes[shape].table.as_mut().unwrap().rows[at.0].cells[at.1];
    let body = cell.text.get_or_insert_with(Default::default);
    body.ensure_paragraph();
    body.insert(aster_slides::edit::TextPos::default(), text);
    view.forget(None);
}

fn cell_text(view: &SlideView, shape: usize, at: (usize, usize)) -> String {
    slide_shapes(view)[shape].table.as_ref().unwrap().rows[at.0].cells[at.1]
        .text
        .as_ref()
        .map(|b| b.plain_text())
        .unwrap_or_default()
}

fn body_text(view: &SlideView, shape: usize) -> String {
    slide_shapes(view)[shape]
        .text
        .as_ref()
        .map(|b| b.plain_text())
        .unwrap_or_default()
}

fn match_place(found: &Match) -> (Option<usize>, Option<(usize, usize)>) {
    match &found.place {
        MatchPlace::Shape { shape, cell, .. } => (Some(*shape), *cell),
        MatchPlace::Notes { .. } => (None, None),
    }
}

// --- Find and replace in cells ---

#[test]
fn find_goes_through_the_cells_in_reading_order_between_the_shapes() {
    let mut view = blank_slide();
    let first = push(&mut view, text_box(500_000, 500_000, "needle one"));
    let table = push_table(&mut view, 2, 2);
    let last = push(&mut view, text_box(500_000, 5_000_000, "needle two"));
    set_cell(&mut view, table, (0, 1), "a needle");
    set_cell(&mut view, table, (1, 0), "needle here");
    let options = FindOptions::default();
    view.select_shapes(&[]);
    assert_eq!(view.match_count("needle", options), 4);
    let mut order = Vec::new();
    for _ in 0..4 {
        let found = view.find("needle", options, true).unwrap();
        order.push(match_place(&found));
    }
    assert_eq!(
        order,
        vec![
            (Some(first), None),
            (Some(table), Some((0, 1))),
            (Some(table), Some((1, 0))),
            (Some(last), None),
        ]
    );
    // Backwards from the first goes round to the last, then into the table.
    view.find("needle", options, true).unwrap();
    assert_eq!(
        match_place(&view.find("needle", options, false).unwrap()),
        (Some(last), None)
    );
    assert_eq!(
        match_place(&view.find("needle", options, false).unwrap()),
        (Some(table), Some((1, 0)))
    );
    // The match is selected in its cell.
    match view.selection() {
        Selection::Text {
            shape,
            cell,
            anchor,
            caret,
        } => {
            assert_eq!((*shape, *cell), (table, Some((1, 0))));
            assert_eq!((anchor.offset, caret.offset), (0, 6));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn replace_and_replace_all_reach_cells_with_one_undo_step() {
    let mut view = blank_slide();
    push(&mut view, text_box(500_000, 500_000, "needle one"));
    let table = push_table(&mut view, 2, 2);
    set_cell(&mut view, table, (0, 1), "a needle");
    set_cell(&mut view, table, (1, 1), "needle needle");
    let options = FindOptions::default();
    view.select_shapes(&[]);
    // Replace one: the match in the cell.
    view.find("needle", options, true).unwrap();
    view.find("needle", options, true).unwrap();
    assert!(view.can_replace());
    assert!(view.replace("pin"));
    assert_eq!(cell_text(&view, table, (0, 1)), "a pin");
    assert!(view.undo());
    assert_eq!(cell_text(&view, table, (0, 1)), "a needle");
    // Replace all: every one, one step.
    let depth = view.depth();
    assert_eq!(view.replace_all("needle", "thread", options), 4);
    assert_eq!(view.depth(), depth + 1);
    assert_eq!(cell_text(&view, table, (0, 1)), "a thread");
    assert_eq!(cell_text(&view, table, (1, 1)), "thread thread");
    assert!(view.undo());
    assert_eq!(cell_text(&view, table, (1, 1)), "needle needle");
    assert_eq!(body_text(&view, 0), "needle one");
}

#[test]
fn replace_all_in_a_cell_makes_the_rows_as_high_as_the_text_asks() {
    let mut view = blank_slide();
    let table = push_table(&mut view, 2, 2);
    set_cell(&mut view, table, (0, 0), "x");
    let before = slide_shapes(&view)[table].frame.height;
    let long = "very long text that needs several lines in a narrow column ".repeat(12);
    assert_eq!(view.replace_all("x", &long, FindOptions::default()), 1);
    assert!(slide_shapes(&view)[table].frame.height > before);
}

// --- Formats on several shapes and tables ---

#[test]
fn a_format_acts_on_all_selected_shapes_and_tables_in_one_step() {
    let mut view = blank_slide();
    let a = push(&mut view, text_box(500_000, 500_000, "one"));
    let b = push(&mut view, text_box(500_000, 2_000_000, "two"));
    let table = push_table(&mut view, 2, 2);
    set_cell(&mut view, table, (0, 0), "cell");
    view.select_shapes(&[a, b, table]);
    let depth = view.depth();
    assert!(view.format(TextFormat::Bold));
    assert_eq!(view.depth(), depth + 1);
    for shape in [a, b] {
        assert!(
            slide_shapes(&view)[shape].text.as_ref().unwrap().paragraphs[0]
                .runs
                .iter()
                .all(|r| r.bold)
        );
    }
    assert!(
        slide_shapes(&view)[table].table.as_ref().unwrap().rows[0].cells[0]
            .text
            .as_ref()
            .unwrap()
            .paragraphs[0]
            .runs
            .iter()
            .all(|r| r.bold)
    );
    assert!(view.look().unwrap().bold);
    // Toggling again turns them all off.
    assert!(view.format(TextFormat::Bold));
    assert!(!view.look().unwrap().bold);
    // Spacing and a font: all, one step; the look reports what they share.
    let depth = view.depth();
    assert!(view.format(TextFormat::LineSpacing(LineSpacing::Percent(1.5))));
    assert!(view.format(TextFormat::Font("Courier New".into())));
    assert!(view.format(TextFormat::Superscript));
    assert_eq!(view.depth(), depth + 3);
    let look = view.look().unwrap();
    assert_eq!(look.line_spacing, Some(LineSpacing::Percent(1.5)));
    assert_eq!(look.font.as_deref(), Some("Courier New"));
    assert!(look.superscript);
    // One different shape makes the shared value `None`.
    view.select_shapes(&[a]);
    assert!(view.format(TextFormat::LineSpacing(LineSpacing::Percent(2.0))));
    view.select_shapes(&[a, b, table]);
    let look = view.look().unwrap();
    assert_eq!(look.line_spacing, None);
    assert_eq!(look.font.as_deref(), Some("Courier New"));
    // Undo takes one format back.
    assert!(view.undo());
    assert!(view.undo());
    assert!(view.undo());
    assert_eq!(view.look().unwrap().font, None);
}

#[test]
fn a_toggle_on_shapes_that_differ_sets_all_to_what_the_first_becomes() {
    let mut view = blank_slide();
    let a = push(&mut view, text_box(500_000, 500_000, "one"));
    let b = push(&mut view, text_box(500_000, 2_000_000, "two"));
    view.select_shapes(&[b]);
    assert!(view.format(TextFormat::Italic));
    view.select_shapes(&[a, b]);
    // The first is not italic: it becomes italic, and so does the second
    // (not toggled back).
    assert!(view.format(TextFormat::Italic));
    for shape in [a, b] {
        assert!(
            slide_shapes(&view)[shape].text.as_ref().unwrap().paragraphs[0]
                .runs
                .iter()
                .all(|r| r.italic)
        );
    }
}

#[test]
fn cells_take_the_new_formats_like_shapes_do() {
    let mut view = blank_slide();
    let table = push_table(&mut view, 2, 2);
    set_cell(&mut view, table, (0, 0), "a");
    set_cell(&mut view, table, (0, 1), "b");
    view.select_shape(table);
    view.select_all();
    let depth = view.depth();
    assert!(view.format(TextFormat::Superscript));
    assert!(view.look().unwrap().superscript);
    assert!(view.format(TextFormat::Superscript));
    assert!(!view.look().unwrap().superscript);
    assert!(view.format(TextFormat::SpaceBefore(6.0)));
    assert!(view.format(TextFormat::Font("Arial".into())));
    let look = view.look().unwrap();
    assert_eq!(
        look.space_before,
        Some(aster_slides::ParaSpace::Points(6.0))
    );
    assert_eq!(look.font.as_deref(), Some("Arial"));
    assert_eq!(view.depth(), depth + 4);
}

#[test]
fn anchor_acts_on_text_shapes_and_tables() {
    let mut view = blank_slide();
    let a = push(&mut view, text_box(500_000, 500_000, "one"));
    let b = push(&mut view, text_box(500_000, 2_000_000, "two"));
    let table = push_table(&mut view, 2, 2);
    view.select_shapes(&[a, b, table]);
    assert!(view.can_set_anchor());
    let depth = view.depth();
    assert!(view.set_anchor(Anchor::Bottom));
    assert_eq!(view.depth(), depth + 1);
    assert_eq!(view.anchor(), Some(Anchor::Bottom));
    for shape in [a, b] {
        assert_eq!(
            slide_shapes(&view)[shape].text.as_ref().unwrap().anchor,
            Anchor::Bottom
        );
    }
    let t = slide_shapes(&view)[table].table.as_ref().unwrap();
    assert!(
        t.rows
            .iter()
            .flat_map(|r| &r.cells)
            .filter_map(|c| c.text.as_ref())
            .all(|b| b.anchor == Anchor::Bottom)
    );
    assert!(view.undo());
    assert_eq!(view.anchor(), Some(Anchor::Top));
    // A table alone.
    view.select_shape(table);
    assert!(view.can_set_anchor());
    assert!(view.set_anchor(Anchor::Middle));
    assert_eq!(view.anchor(), Some(Anchor::Middle));
}

// --- Fill, outline and turn on several shapes ---

fn boxes(view: &mut SlideView) -> Vec<usize> {
    let mut one = Shape::new(
        Frame::new(500_000, 500_000, 1_000_000, 500_000),
        Geometry::Rect,
        Role::Shape,
    );
    one.fill = Some(Fill::Solid([255, 0, 0, 255]));
    let mut two = Shape::new(
        Frame::new(3_000_000, 500_000, 1_000_000, 500_000),
        Geometry::Ellipse,
        Role::Shape,
    );
    two.fill = Some(Fill::Solid([0, 255, 0, 255]));
    let three = Shape::new(
        Frame::new(500_000, 3_000_000, 2_000_000, 0),
        Geometry::Line,
        Role::Shape,
    );
    vec![push(view, one), push(view, two), push(view, three)]
}

#[test]
fn fill_outline_and_turn_act_on_all_with_one_step_and_report_mixed() {
    let mut view = blank_slide();
    let list = boxes(&mut view);
    view.select_shapes(&list);
    // The line takes no fill: the two others do, and differ.
    assert_eq!(view.shape_fill(), Some(FillState::Mixed));
    let depth = view.depth();
    assert!(view.set_shape_fill(Some([0, 0, 255, 255])));
    assert_eq!(view.depth(), depth + 1);
    assert_eq!(view.shape_fill(), Some(FillState::Solid([0, 0, 255, 255])));
    assert!(view.undo());
    assert_eq!(view.shape_fill(), Some(FillState::Mixed));
    // Outline on all three (a line takes one too).
    let style = LineStyle {
        color: [1, 2, 3, 255],
        width: 3.0,
        dash: Dash::Dash,
    };
    let depth = view.depth();
    assert!(view.set_shape_line(Some(style)));
    assert_eq!(view.depth(), depth + 1);
    for &i in &list {
        let line = slide_shapes(&view)[i].line.unwrap();
        assert_eq!((line.color, line.dash), ([1, 2, 3, 255], Dash::Dash));
    }
    // Arrowheads reach the line only.
    let arrow = Arrow {
        kind: ArrowKind::Triangle,
        width: ArrowSize::Medium,
        length: ArrowSize::Medium,
    };
    assert!(view.set_line_ends(None, Some(arrow)));
    assert_eq!(slide_shapes(&view)[list[2]].line.unwrap().tail, Some(arrow));
    assert_eq!(slide_shapes(&view)[list[0]].line.unwrap().tail, None);
    // Turn: the menu's turn acts on each shape about its own centre (one
    // step); the handle on the frame is only for one shape.
    assert!(view.can_rotate());
    let depth = view.depth();
    assert!(view.rotate_by(90.0));
    assert_eq!(view.depth(), depth + 1);
    for &i in &list {
        assert_eq!(slide_shapes(&view)[i].rotation, 90.0);
    }
    assert!(view.flip(true));
    assert!(slide_shapes(&view)[list[1]].flip_h);
    // No handle is offered for several shapes.
    assert_eq!(find_handle(&view, list[0]), None);
    assert!(view.undo());
    assert!(view.undo());
}

#[test]
fn fill_reaches_the_cells_of_a_selected_table() {
    let mut view = blank_slide();
    let table = push_table(&mut view, 2, 2);
    view.select_shape(table);
    assert!(view.can_set_fill());
    let depth = view.depth();
    assert!(view.set_shape_fill(Some([9, 8, 7, 255])));
    assert_eq!(view.depth(), depth + 1);
    let t = slide_shapes(&view)[table].table.as_ref().unwrap();
    assert!(
        t.rows
            .iter()
            .flat_map(|r| &r.cells)
            .all(|c| c.fill == Some(Fill::Solid([9, 8, 7, 255])))
    );
    assert!(view.undo());
}

// --- Pointer order ---

fn at(view: &SlideView, x: i64, y: i64) -> (f64, f64) {
    let (page, per) = view.page();
    (page.x0 + x as f64 * per, page.y0 + y as f64 * per)
}

fn center(view: &SlideView, index: usize) -> (f64, f64) {
    let f = slide_shapes(view)[index].frame;
    at(view, f.x + f.width / 2, f.y + f.height / 2)
}

/// Where the rotation handle of a shape is, found by asking the view.
fn find_handle(view: &SlideView, index: usize) -> Option<(f64, f64)> {
    let f = slide_shapes(view)[index].frame;
    let (x, top) = at(view, f.x + f.width / 2, f.y);
    (0..120).rev().find_map(|up| {
        let y = top - f64::from(up);
        view.rotation_handle_at(vello_cpu::kurbo::Point::new(x, y))
            .map(|_| (x, y))
    })
}

fn cell_center(view: &mut SlideView, shape: usize, cell: (usize, usize)) -> (f64, f64) {
    let rect = view.cell_rect(shape, cell).unwrap();
    let frame = slide_shapes(view)[shape].frame;
    let (page, per) = view.page();
    (
        page.x0 + frame.x as f64 * per + (rect.x0 + rect.x1) / 2.0,
        page.y0 + frame.y as f64 * per + (rect.y0 + rect.y1) / 2.0,
    )
}

#[test]
fn a_press_on_a_cell_with_several_shapes_selected() {
    let mut view = blank_slide();
    let a = push(&mut view, text_box(500_000, 500_000, "one"));
    let b = push(&mut view, text_box(500_000, 1_500_000, "two"));
    let table = push_table(&mut view, 3, 3);
    // Move the table down so that it does not lie over the boxes.
    {
        let index = view.current();
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
        slide.shapes[table].frame.y = 3_000_000;
        view.forget(None);
        view.render();
    }
    view.select_shapes(&[a, b]);
    // A plain press on a cell: the caret goes there, the shapes are not kept.
    let (x, y) = cell_center(&mut view, table, (1, 1));
    view.press(x, y, false, 1);
    view.release();
    assert!(matches!(
        view.selection(),
        Selection::Text {
            shape,
            cell: Some((1, 1)),
            ..
        } if *shape == table
    ));
    // Shift+click from the caret in a cell to a shape: both are selected.
    let (x, y) = center(&view, a);
    view.press(x, y, true, 1);
    view.release();
    assert_eq!(view.selection(), &Selection::Shapes(vec![a, table]));
    // Cmd+click on a cell of the table takes the table out again.
    let (x, y) = cell_center(&mut view, table, (0, 0));
    view.press_with(x, y, false, true, 1);
    view.release();
    assert_eq!(view.selection(), &Selection::Shape(a));
    // Shift+click on a cell with a text shape selected adds the table.
    let (x, y) = cell_center(&mut view, table, (2, 2));
    view.press(x, y, true, 1);
    view.release();
    assert_eq!(view.selection(), &Selection::Shapes(vec![a, table]));
    // A press on a cell of a table that is one of several: all are dragged.
    let before = slide_shapes(&view)[a].frame;
    let (x, y) = cell_center(&mut view, table, (1, 1));
    view.press(x, y, false, 1);
    view.drag(x + 30.0, y + 30.0, false);
    view.release();
    assert_ne!(slide_shapes(&view)[a].frame, before);
    assert_eq!(view.selection(), &Selection::Shapes(vec![a, table]));
    assert!(view.undo());
    assert_eq!(slide_shapes(&view)[a].frame, before);
    // Shift+click from a range of cells to another cell of the same table
    // extends the range. (The first plain click on a table that is one of
    // several selected shapes selects it alone, as on any shape.)
    let (x, y) = cell_center(&mut view, table, (0, 0));
    view.press(x, y, false, 1);
    view.release();
    assert_eq!(view.selection(), &Selection::Shape(table));
    view.press(x, y, false, 1);
    view.release();
    let (x, y) = cell_center(&mut view, table, (2, 1));
    view.press(x, y, true, 1);
    view.release();
    assert!(matches!(
        view.selection(),
        Selection::Cells {
            anchor: (0, 0),
            head: (2, 1),
            ..
        }
    ));
    // And to a shape: both.
    let (x, y) = center(&view, b);
    view.press(x, y, true, 1);
    view.release();
    assert_eq!(view.selection(), &Selection::Shapes(vec![b, table]));
}

#[test]
fn a_rubber_band_may_start_over_an_inherited_shape_and_over_a_table_edge() {
    // The Title Only layout has a title placeholder that the slide inherits
    // as an empty shape of its own; on a layout with inherited shapes a band
    // can start over them.
    let mut view = view();
    assert!(view.add_slide(3));
    let a = push(&mut view, text_box(500_000, 4_000_000, "one"));
    let b = push(&mut view, text_box(3_000_000, 4_000_000, "two"));
    let inherited = slide_shapes(&view).iter().position(|s| s.inherited);
    // A band from far away over both boxes.
    let (x0, y0) = at(&view, 100_000, 3_800_000);
    let (x1, y1) = at(&view, 6_000_000, 4_800_000);
    view.press(x0, y0, false, 1);
    view.drag(x1, y1, false);
    view.release();
    assert_eq!(view.selection(), &Selection::Shapes(vec![a, b]));
    if let Some(i) = inherited {
        assert!(!view.selection().shapes().contains(&i));
    }
}

#[test]
fn the_rotation_handle_wins_over_a_table_or_shape_under_it() {
    let mut view = blank_slide();
    let a = push(&mut view, text_box(2_000_000, 2_500_000, "one"));
    let table = push_table(&mut view, 3, 3);
    {
        // The table covers the place above the box where the handle is.
        let index = view.current();
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
        slide.shapes[table].frame.x = 1_000_000;
        slide.shapes[table].frame.y = 1_000_000;
        view.forget(None);
        view.render();
    }
    view.select_shape(a);
    view.render();
    let handle = find_handle(&view, a).expect("a handle");
    let before = slide_shapes(&view)[a].rotation;
    view.press(handle.0, handle.1, false, 1);
    view.drag(handle.0 + 80.0, handle.1 + 10.0, false);
    view.release();
    assert_ne!(slide_shapes(&view)[a].rotation, before);
    assert_eq!(view.selection(), &Selection::Shape(a));
    assert!(view.undo());
    assert_eq!(slide_shapes(&view)[a].rotation, before);
}

// --- Rotation and text ---

#[test]
fn text_positions_and_the_candidate_window_follow_a_turned_shape() {
    let mut view = blank_slide();
    let mut shape = text_box(2_000_000, 2_000_000, "HELLO");
    shape.rotation = 90.0;
    let a = push(&mut view, shape);
    view.select_shape(a);
    assert!(view.begin_typing());
    view.render();
    let laid = view.text_layout(a, None).unwrap();
    let para = &laid.paras[0];
    let rect = view.placed(&slide_shapes(&view)[a]).0;
    let transform = shapes::text_transform(&slide_shapes(&view)[a], rect);
    // The start of the first line as drawn: a press there is offset 0 of the
    // first paragraph, a press at its end is the end of the text.
    let start = transform * Point::new(rect.x0 + para.x + 1.0, rect.y0 + para.y + 2.0);
    let found = view.text_at(a, start).unwrap();
    assert_eq!((found.para, found.offset), (0, 0));
    let end = transform * Point::new(rect.x0 + para.x + para.width - 1.0, rect.y0 + para.y + 2.0);
    let found = view.text_at(a, end).unwrap();
    assert_eq!(found.offset, 5);
    // The candidate window: at the caret, turned with the text, so that the
    // end of a line is below its start for a quarter turn.
    view.move_caret(CaretMove::End, false);
    view.render();
    let (x, y, _, _) = view.ime_cursor_area();
    assert!(y > start.y + 1.0, "{y} {}", start.y);
    assert!((x - start.x).abs() < 40.0 * view.s(), "{x} {}", start.x);
}

// --- The input method: commands commit the composition first ---

#[test]
fn every_new_command_commits_a_composition_first() {
    type Command = Box<dyn Fn(&mut SlideView, usize, usize) -> bool>;
    let commands: Vec<(&str, Command)> = vec![
        (
            "fill",
            Box::new(|v, a, _| {
                v.select_shape(a);
                v.set_shape_fill(Some([1, 2, 3, 255]))
            }),
        ),
        (
            "line",
            Box::new(|v, a, _| {
                v.select_shape(a);
                v.set_shape_line(Some(LineStyle {
                    color: [1, 2, 3, 255],
                    width: 2.0,
                    dash: Dash::Solid,
                }))
            }),
        ),
        (
            "rotate",
            Box::new(|v, a, _| {
                v.select_shape(a);
                v.rotate_by(30.0)
            }),
        ),
        (
            "flip",
            Box::new(|v, a, _| {
                v.select_shape(a);
                v.flip(true)
            }),
        ),
        (
            "anchor",
            Box::new(|v, a, _| {
                v.select_shape(a);
                v.set_anchor(Anchor::Bottom)
            }),
        ),
        (
            "spacing",
            Box::new(|v, a, _| {
                v.select_shape(a);
                v.format(TextFormat::LineSpacing(LineSpacing::Percent(1.5)))
            }),
        ),
        (
            "align",
            Box::new(|v, a, _| {
                v.select_shape(a);
                v.align(AlignEdge::Left)
            }),
        ),
        (
            "distribute",
            Box::new(|v, a, b| {
                v.select_shapes(&[a, b]);
                v.distribute(true)
            }),
        ),
        (
            "copy_shapes",
            Box::new(|v, a, _| {
                v.select_shape(a);
                v.copy_shapes(false).is_some()
            }),
        ),
        ("insert_table", Box::new(|v, _, _| v.insert_table(2, 2))),
        (
            "order",
            Box::new(|v, a, _| {
                v.select_shape(a);
                v.order_shape(true)
            }),
        ),
        ("hide", Box::new(|v, _, _| v.set_hidden(true))),
        ("layout", Box::new(|v, _, _| v.set_layout(1))),
        (
            "replace_all",
            Box::new(|v, _, _| v.replace_all("HELLO", "X", FindOptions::default()) > 0),
        ),
    ];
    for (name, command) in commands {
        let mut view = blank_slide();
        let a = push(&mut view, text_box(500_000, 500_000, "HELLO"));
        let b = push(&mut view, text_box(3_000_000, 2_500_000, "HELLO"));
        // Compose in the first shape.
        view.select_shape(a);
        assert!(view.begin_typing(), "{name}");
        assert!(
            view.ime(ImeEvent::Preedit {
                text: "ni".into(),
                cursor: Some((2, 2)),
            }),
            "{name}"
        );
        assert!(view.is_composing(), "{name}");
        command(&mut view, a, b);
        assert!(!view.is_composing(), "{name}: the composition is committed");
    }
}

// --- Undo across features ---

#[test]
fn a_mix_of_all_four_undoes_step_by_step_to_the_start_and_redoes_to_the_end() {
    let mut view = blank_slide();
    let a = push(&mut view, text_box(500_000, 500_000, "needle"));
    let b = push(&mut view, text_box(3_000_000, 2_500_000, "needle"));
    let table = push_table(&mut view, 2, 2);
    let mut states = vec![view.presentation().slides.clone()];
    let mut record = |view: &mut SlideView, ok: bool| {
        assert!(ok);
        states.push(view.presentation().slides.clone());
    };
    // Type in a cell.
    let (x, y) = cell_center(&mut view, table, (0, 0));
    view.press(x, y, false, 1);
    view.release();
    let ok = view.type_text("cell");
    record(&mut view, ok);
    // Fill, rotate.
    view.select_shape(a);
    let ok = view.set_shape_fill(Some([1, 2, 3, 255]));
    record(&mut view, ok);
    let ok = view.rotate_by(20.0);
    record(&mut view, ok);
    // Align several.
    view.select_shapes(&[a, b]);
    let ok = view.align(AlignEdge::Left);
    record(&mut view, ok);
    // Paste.
    let clip = view.copy_shapes(false).unwrap();
    let out = view.paste_shapes(&clip);
    record(&mut view, out.pasted == 2);
    // Layout.
    let ok = view.set_layout(1);
    record(&mut view, ok);
    // Replace all, hide.
    let ok = view.replace_all("needle", "pin", FindOptions::default()) > 0;
    record(&mut view, ok);
    let ok = view.set_hidden(true);
    record(&mut view, ok);
    let end = view.presentation().slides.clone();
    // Back, one by one, with the selection valid at each step.
    for expected in states.iter().rev().skip(1) {
        assert!(view.undo());
        assert_eq!(&view.presentation().slides, expected);
        let selection = view.selection().clone();
        assert_eq!(view.valid(selection.clone()), selection);
    }
    // And forward again to the end.
    for expected in states.iter().skip(1) {
        if !view.redo() {
            break;
        }
        assert_eq!(&view.presentation().slides, expected);
    }
    assert_eq!(view.presentation().slides, end);
}

// --- Pasting into another presentation keeps the look ---

/// The last `count` shapes of the first slide of a presentation read back.
fn pasted_shapes(read: &aster_slides::Presentation, count: usize) -> Vec<&Shape> {
    let shapes = &read.slides[0].shapes;
    shapes[shapes.len() - count..].iter().collect()
}

fn look_source() -> (SlideView, Vec<usize>) {
    let mut view = blank_slide();
    let mut fancy = text_box(1_000_000, 1_000_000, "fancy text");
    fancy.geometry = Geometry::Other("roundRect".into());
    fancy.adjust = vec![("adj".into(), 30_000.0)];
    fancy.fill = Some(Fill::Solid([200, 30, 30, 255]));
    let mut line = Outline::new([10, 20, 30, 255], 38_100);
    line.dash = Dash::Dash;
    fancy.line = Some(line);
    fancy.rotation = 25.0;
    fancy.flip_h = true;
    {
        let body = fancy.text.as_mut().unwrap();
        body.anchor = Anchor::Bottom;
        body.insets = [10_000, 20_000, 30_000, 40_000];
        body.wrap = false;
        body.paragraphs[0].line_spacing = LineSpacing::Percent(1.5);
    }
    let a = push(&mut view, fancy);
    let mut arrow = Shape::new(
        Frame::new(1_000_000, 4_000_000, 2_000_000, 0),
        Geometry::Line,
        Role::Shape,
    );
    let mut line = Outline::new([0, 0, 0, 255], 25_400);
    line.tail = Some(Arrow {
        kind: ArrowKind::Triangle,
        width: ArrowSize::Medium,
        length: ArrowSize::Medium,
    });
    arrow.line = Some(line);
    let b = push(&mut view, arrow);
    let table = push_table(&mut view, 2, 3);
    set_cell(&mut view, table, (0, 0), "head");
    (view, vec![a, b, table])
}

#[test]
fn a_paste_into_another_presentation_keeps_fill_outline_turn_geometry_and_body() {
    let (mut source, list) = look_source();
    source.select_shapes(&list);
    let clip = source.copy_shapes(false).unwrap();
    let mut target = view();
    let out = target.paste_shapes(&clip);
    assert_eq!((out.pasted, out.left_out), (3, 0));
    // Save and read it back: what the file says is what was copied.
    let saved = aster_ooxml::pptx_save::save(blank_bytes(), target.presentation()).unwrap();
    let read = aster_ooxml::pptx::read(saved).unwrap();
    let shapes = pasted_shapes(&read, 3);
    let fancy = shapes[0];
    assert_eq!(fancy.geometry, Geometry::RoundRect);
    assert_eq!(fancy.adjust, vec![("adj".to_owned(), 30_000.0)]);
    assert_eq!(fancy.fill, Some(Fill::Solid([200, 30, 30, 255])));
    let line = fancy.line.unwrap();
    assert_eq!(
        (line.color, line.width, line.dash),
        ([10, 20, 30, 255], 38_100, Dash::Dash)
    );
    assert_eq!((fancy.rotation, fancy.flip_h), (25.0, true));
    let body = fancy.text.as_ref().unwrap();
    assert_eq!(body.anchor, Anchor::Bottom);
    assert_eq!(body.insets, [10_000, 20_000, 30_000, 40_000]);
    assert!(!body.wrap);
    assert_eq!(body.paragraphs[0].line_spacing, LineSpacing::Percent(1.5));
    assert_eq!(body.plain_text(), "fancy text");
    let arrow = shapes[1];
    assert_eq!(
        arrow.line.unwrap().tail.map(|t| t.kind),
        Some(ArrowKind::Triangle)
    );
    let table = shapes[2].table.as_ref().expect("a table");
    assert_eq!((table.rows.len(), table.columns.len()), (2, 3));
    assert_eq!(
        table.rows[0].cells[0].text.as_ref().unwrap().plain_text(),
        "head"
    );
    // The default style travels as its id and the part with the styles is
    // there once.
    assert!(table.style_id.is_some());
}

#[test]
fn a_table_of_another_style_is_pasted_with_its_look_written_into_the_cells() {
    let (mut source, list) = look_source();
    {
        let index = source.current();
        let slide = &mut Arc::make_mut(&mut source.presentation).slides[index];
        let table = slide.shapes[list[2]].table.as_mut().unwrap();
        table.style_id = Some("{ABCDEF00-0000-0000-0000-000000000000}".into());
        table.rows[0].cells[0].fill = Some(Fill::Solid([5, 6, 7, 255]));
    }
    source.select_shapes(&[list[2]]);
    let clip = source.copy_shapes(false).unwrap();
    let mut target = view();
    assert_eq!(target.paste_shapes(&clip).pasted, 1);
    let pasted = slide_shapes(&target)
        .last()
        .unwrap()
        .table
        .as_ref()
        .unwrap();
    assert!(pasted.style_id.is_none() && pasted.style.is_none());
    assert_eq!(
        pasted.rows[0].cells[0].own_fill,
        Some(Some(Fill::Solid([5, 6, 7, 255])))
    );
    let saved = aster_ooxml::pptx_save::save(blank_bytes(), target.presentation()).unwrap();
    let read = aster_ooxml::pptx::read(saved).unwrap();
    let table = read.slides[0]
        .shapes
        .last()
        .unwrap()
        .table
        .as_ref()
        .unwrap();
    assert_eq!(
        table.rows[0].cells[0].fill,
        Some(Fill::Solid([5, 6, 7, 255]))
    );
}

#[test]
fn a_shape_with_a_custom_outline_and_a_cropped_picture_paste_with_them() {
    let mut view = blank_slide();
    let mut free = Shape::new(
        Frame::new(1_000_000, 1_000_000, 2_000_000, 1_000_000),
        Geometry::Custom(Arc::new(vec![aster_slides::CustomPath {
            w: 100.0,
            h: 100.0,
            cmds: vec![
                aster_shapes::Cmd::Move((0.0, 0.0)),
                aster_shapes::Cmd::Line((100.0, 0.0)),
                aster_shapes::Cmd::Line((50.0, 100.0)),
                aster_shapes::Cmd::Close,
            ],
            fill: true,
            stroke: true,
        }])),
        Role::Shape,
    );
    free.fill = Some(Fill::Solid([1, 1, 1, 255]));
    let a = push(&mut view, free);
    let mut picture = Shape::new(
        Frame::new(4_000_000, 1_000_000, 1_000_000, 1_000_000),
        Geometry::Ellipse,
        Role::Picture,
    );
    picture.picture = Some(aster_slides::Picture {
        image: Arc::from(vec![0x89, b'P', b'N', b'G', 1, 2, 3]),
        crop: [0.1, 0.2, 0.0, 0.0],
        ..Default::default()
    });
    let b = push(&mut view, picture);
    view.select_shapes(&[a, b]);
    let clip = view.copy_shapes(false).unwrap();
    let mut target = self::view();
    let out = target.paste_shapes(&clip);
    assert_eq!((out.pasted, out.left_out), (2, 0));
    let saved = aster_ooxml::pptx_save::save(blank_bytes(), target.presentation()).unwrap();
    let read = aster_ooxml::pptx::read(saved).unwrap();
    let shapes = pasted_shapes(&read, 2);
    assert!(matches!(shapes[0].geometry, Geometry::Custom(_)));
    let picture = shapes[1];
    assert_eq!(picture.geometry, Geometry::Ellipse);
    let crop = picture.picture.as_ref().unwrap().crop;
    assert!((crop[0] - 0.1).abs() < 1e-6 && (crop[1] - 0.2).abs() < 1e-6);
}

#[test]
fn what_the_saver_cannot_write_is_still_left_out() {
    let mut view = blank_slide();
    let mut other = Shape::new(
        Frame::new(0, 0, 1000, 1000),
        Geometry::Other("custom".into()),
        Role::Shape,
    );
    other.fill = None;
    let a = push(&mut view, other);
    let chart = push(
        &mut view,
        Shape::new(Frame::new(0, 0, 10, 10), Geometry::Rect, Role::Chart),
    );
    view.select_shapes(&[a, chart]);
    let clip = view.copy_shapes(false).unwrap();
    let mut target = self::view();
    let out = target.paste_shapes(&clip);
    assert_eq!((out.pasted, out.left_out), (0, 2));
}

// --- Shrink on overflow follows the frame ---

#[test]
fn a_body_that_shrinks_on_overflow_is_fitted_again_when_the_frame_is_resized() {
    let mut view = blank_slide();
    let mut shape = text_box(500_000, 500_000, &"word ".repeat(80));
    shape.frame = Frame::new(500_000, 500_000, 2_000_000, 600_000);
    shape.text.as_mut().unwrap().shrink = true;
    let a = push(&mut view, shape);
    view.select_shape(a);
    // Typing fits it.
    assert!(view.begin_typing());
    view.move_caret(CaretMove::End, false);
    assert!(view.type_text("x"));
    view.escape();
    let small = slide_shapes(&view)[a].text.as_ref().unwrap().font_scale;
    assert!(small < 1.0, "{small}");
    // Drag the bottom right handle far out: the text fits at full size
    // again, in one step of undo with the resize.
    view.select_shape(a);
    let (_, handle) = view
        .handles(&slide_shapes(&view)[a])
        .into_iter()
        .find(|(h, _)| *h == Handle::BottomRight)
        .unwrap();
    let depth = view.depth();
    view.press(handle.x, handle.y, false, 1);
    view.drag(handle.x + 600.0, handle.y + 400.0, false);
    view.release();
    assert_eq!(view.depth(), depth + 1);
    let big = slide_shapes(&view)[a].text.as_ref().unwrap().font_scale;
    assert!(big > small, "{big} {small}");
    assert!(view.undo());
    assert_eq!(
        slide_shapes(&view)[a].text.as_ref().unwrap().font_scale,
        small
    );
}

// --- Shift held before the press on a handle ---

#[test]
fn shift_held_before_the_press_on_the_rotation_handle_still_turns_with_snap() {
    let mut view = blank_slide();
    let a = push(&mut view, text_box(2_000_000, 2_500_000, "one"));
    let b = push(&mut view, text_box(5_000_000, 3_500_000, "two"));
    view.select_shape(a);
    view.render();
    let handle = find_handle(&view, a).expect("a handle");
    let depth = view.depth();
    // Shift is down from the press to the release.
    assert!(view.press(handle.0, handle.1, true, 1));
    assert_eq!(view.selection(), &Selection::Shape(a));
    let frame = slide_shapes(&view)[a].frame;
    view.drag(handle.0 + 90.0, handle.1 + 25.0, true);
    view.release();
    let turned = slide_shapes(&view)[a].rotation;
    assert!(turned != 0.0, "turned");
    assert!(
        (turned / 15.0 - (turned / 15.0).round()).abs() < 1e-9,
        "snapped to 15 degrees: {turned}"
    );
    assert_eq!(slide_shapes(&view)[a].frame, frame, "not moved");
    assert_eq!(view.depth(), depth + 1);
    assert_eq!(view.selection(), &Selection::Shape(a));
    // Shift and a press on another shape still adds it.
    let (x, y) = center(&view, b);
    assert!(view.press(x, y, true, 1));
    view.release();
    assert_eq!(view.selection(), &Selection::Shapes(vec![a, b]));
}

#[test]
fn shift_held_before_the_press_on_a_corner_handle_resizes_in_proportion() {
    let mut view = blank_slide();
    let a = push(&mut view, text_box(2_000_000, 2_500_000, "one"));
    view.select_shape(a);
    view.render();
    let before = slide_shapes(&view)[a].frame;
    let (_, handle) = view
        .handles(&slide_shapes(&view)[a])
        .into_iter()
        .find(|(h, _)| *h == Handle::BottomRight)
        .unwrap();
    assert!(view.press(handle.x, handle.y, true, 1));
    view.drag(handle.x + 120.0, handle.y + 10.0, true);
    view.release();
    let after = slide_shapes(&view)[a].frame;
    assert!(after.width > before.width, "resized");
    assert_eq!((after.x, after.y), (before.x, before.y), "not moved");
    let ratio = |f: Frame| f.width as f64 / f.height as f64;
    assert!(
        (ratio(after) - ratio(before)).abs() < 0.01,
        "{before:?} {after:?}"
    );
    assert_eq!(view.selection(), &Selection::Shape(a));
}

/// How far down the laid-out text of a shape reaches and how tall the
/// frame is, physical pixels, as drawn.
fn text_reach(view: &mut SlideView, shape: usize) -> (f64, f64) {
    let (page, per) = view.page();
    let index = view.current();
    let laid = view.laid_slide(index, page);
    let found = laid.shapes.iter().find(|s| s.index == shape).unwrap();
    let reach = found
        .texts
        .iter()
        .map(|(_, y, p)| y + f64::from(p.height()))
        .fold(0.0, f64::max);
    (reach, slide_shapes(view)[shape].frame.height as f64 * per)
}

#[test]
fn dragging_a_handle_refits_shrinking_text_while_dragging_and_at_release() {
    let mut view = blank_slide();
    let mut shape = text_box(500_000, 500_000, &"word ".repeat(8));
    shape.frame = Frame::new(500_000, 500_000, 2_000_000, 1_200_000);
    shape.text.as_mut().unwrap().shrink = true;
    let a = push(&mut view, shape);
    view.select_shape(a);
    let scale_of = |view: &SlideView| {
        let body = slide_shapes(view)[a].text.as_ref().unwrap();
        (body.font_scale, body.line_reduction)
    };
    assert_eq!(scale_of(&view), (1.0, 0.0));
    let (_, handle) = view
        .handles(&slide_shapes(&view)[a])
        .into_iter()
        .find(|(h, _)| *h == Handle::Bottom)
        .unwrap();
    let (_, per) = view.page();
    let depth = view.depth();
    assert!(view.press(handle.x, handle.y, false, 1));
    // Up to half the height.
    assert!(view.drag(handle.x, handle.y - 600_000.0 * per, false));
    view.render();
    assert_eq!(slide_shapes(&view)[a].frame.height, 600_000);
    let during = scale_of(&view);
    assert!(during.0 < 1.0, "refitted while dragging: {during:?}");
    let (reach, height) = text_reach(&mut view, a);
    assert!(reach <= height + 1.0, "{reach} {height}");
    assert!(view.release());
    assert_eq!(scale_of(&view), during);
    let (reach, height) = text_reach(&mut view, a);
    assert!(reach <= height + 1.0, "{reach} {height}");
    // One step restores frame and scale together.
    assert_eq!(view.depth(), depth + 1);
    assert!(view.undo());
    assert_eq!(slide_shapes(&view)[a].frame.height, 1_200_000);
    assert_eq!(scale_of(&view), (1.0, 0.0));
    assert!(view.redo());
    assert_eq!(slide_shapes(&view)[a].frame.height, 600_000);
    assert_eq!(scale_of(&view), during);
}

#[test]
fn aligning_and_nudging_leave_the_text_scale_alone() {
    let mut view = blank_slide();
    let mut shape = text_box(500_000, 500_000, &"word ".repeat(40));
    shape.text.as_mut().unwrap().shrink = true;
    let a = push(&mut view, shape);
    let b = push(&mut view, text_box(3_000_000, 2_000_000, "b"));
    view.select_shape(a);
    assert!(view.nudge(100_000, 0));
    let nudged = slide_shapes(&view)[a].text.as_ref().unwrap().font_scale;
    view.select_shapes(&[a, b]);
    assert!(view.align(AlignEdge::Right));
    assert_eq!(
        slide_shapes(&view)[a].text.as_ref().unwrap().font_scale,
        nudged
    );
}
