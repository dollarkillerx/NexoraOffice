use super::*;
use crate::text_surface::ImeEvent;

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn view() -> SlideView {
    let bytes = aster_ooxml::pptx_save::blank::presentation(&NAMES);
    let presentation = aster_ooxml::pptx::read(bytes).unwrap();
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(1600, 1000, 1.0);
    view.render();
    view
}

fn with_table(rows: usize, columns: usize) -> (SlideView, usize) {
    let mut view = view();
    assert!(view.insert_table(rows, columns));
    view.render();
    let shape = view.selection().shape().unwrap();
    (view, shape)
}

fn table(view: &SlideView, shape: usize) -> &Table {
    view.presentation().slides[0].shapes[shape]
        .table
        .as_ref()
        .unwrap()
}

fn text(view: &SlideView, shape: usize, at: Cell) -> String {
    table(view, shape)
        .cell(at)
        .and_then(|c| c.text.as_ref())
        .map(|b| b.plain_text())
        .unwrap_or_default()
}

/// The middle of a cell on screen.
fn centre(view: &mut SlideView, shape: usize, at: Cell) -> (f64, f64) {
    let rect = view.cell_rect(shape, at).unwrap();
    let frame = view.presentation().slides[0].shapes[shape].frame;
    let (page, per) = view.page();
    (
        page.x0 + frame.x as f64 * per + (rect.x0 + rect.x1) / 2.0,
        page.y0 + frame.y as f64 * per + (rect.y0 + rect.y1) / 2.0,
    )
}

fn click_cell(view: &mut SlideView, shape: usize, at: Cell, shift: bool) {
    let (x, y) = centre(view, shape, at);
    view.press(x, y, shift, 1);
    view.release();
}

fn drag_cells(view: &mut SlideView, shape: usize, from: Cell, to: Cell) {
    let (x0, y0) = centre(view, shape, from);
    let (x1, y1) = centre(view, shape, to);
    view.press(x0, y0, false, 1);
    view.drag(x1, y1, false);
    view.release();
}

#[test]
fn inserting_a_table_has_limits_and_one_undo_step() {
    let mut view = view();
    let before = view.presentation().slides[0].shapes.len();
    assert!(!view.insert_table(0, 3));
    assert!(!view.insert_table(3, 0));
    assert!(!view.insert_table(76, 3));
    assert!(!view.insert_table(3, 76));
    assert_eq!(view.presentation().slides[0].shapes.len(), before);
    assert!(view.insert_table(3, 4));
    let shape = view.selection().shape().unwrap();
    let t = table(&view, shape);
    assert_eq!((t.rows.len(), t.columns.len()), (3, 4));
    assert!(t.style.is_some());
    assert!(matches!(
        view.selection(),
        Selection::Text {
            cell: Some((0, 0)),
            ..
        }
    ));
    assert!(view.is_editing_text() && view.in_table());
    assert!(view.undo());
    assert_eq!(view.presentation().slides[0].shapes.len(), before);
    assert!(view.insert_table(75, 75));
}

#[test]
fn typing_in_cells_with_tab_shift_tab_and_composition() {
    let (mut view, shape) = with_table(2, 2);
    assert!(view.ime(ImeEvent::Preedit {
        text: "とうきょう".into(),
        cursor: Some((3, 3)),
    }));
    assert!(view.is_composing());
    assert_eq!(text(&view, shape, (0, 0)), "");
    view.ime(ImeEvent::Commit("東京".into()));
    assert_eq!(text(&view, shape, (0, 0)), "東京");
    assert!(view.type_text("A"));
    assert_eq!(text(&view, shape, (0, 0)), "東京A");
    // Tab goes to the next cell, selecting its text.
    assert!(view.tab(false));
    assert!(view.type_text("B"));
    assert_eq!(text(&view, shape, (0, 1)), "B");
    assert!(view.tab(false));
    assert!(view.type_text("C"));
    assert_eq!(text(&view, shape, (1, 0)), "C");
    // Shift+Tab goes back.
    assert!(view.tab(true));
    assert!(view.type_text("Z"));
    assert_eq!(text(&view, shape, (0, 1)), "Z");
    // Tab in the last cell adds a row.
    click_cell(&mut view, shape, (1, 1), false);
    assert!(view.tab(false));
    assert_eq!(table(&view, shape).rows.len(), 3);
    assert!(matches!(
        view.selection(),
        Selection::Text {
            cell: Some((2, 0)),
            ..
        }
    ));
    // Esc leaves the text with the shape selected.
    assert!(view.escape());
    assert_eq!(view.selection(), &Selection::Shape(shape));
}

#[test]
fn a_drag_or_shift_click_selects_a_range_of_cells() {
    let (mut view, shape) = with_table(3, 3);
    drag_cells(&mut view, shape, (0, 0), (1, 1));
    assert!(matches!(
        view.selection(),
        Selection::Cells {
            anchor: (0, 0),
            head: (1, 1),
            ..
        }
    ));
    assert!(view.can_format_cells() && view.can_merge_cells());
    // Shift+click extends from the anchor.
    click_cell(&mut view, shape, (0, 0), false);
    click_cell(&mut view, shape, (2, 1), true);
    assert!(matches!(
        view.selection(),
        Selection::Cells {
            anchor: (0, 0),
            head: (2, 1),
            ..
        }
    ));
}

#[test]
fn structure_commands_are_one_undo_step_and_restore_the_selection() {
    let (mut view, shape) = with_table(2, 2);
    let frame = view.presentation().slides[0].shapes[shape].frame;
    assert!(view.can_insert_table_row() && view.can_insert_table_column());
    assert!(view.insert_table_row(true));
    assert_eq!(table(&view, shape).rows.len(), 3);
    assert!(view.insert_table_column(false));
    assert_eq!(table(&view, shape).columns.len(), 3);
    assert!(view.undo());
    assert!(view.undo());
    assert_eq!(table(&view, shape).rows.len(), 2);
    assert_eq!(table(&view, shape).columns.len(), 2);
    assert_eq!(view.presentation().slides[0].shapes[shape].frame, frame);
    // Merge a range, then split it.
    drag_cells(&mut view, shape, (0, 0), (0, 1));
    assert!(view.merge_cells());
    assert!(table(&view, shape).is_merged((0, 0)));
    assert!(view.can_split_cell());
    assert!(view.split_cell());
    assert!(!table(&view, shape).is_merged((0, 0)));
    assert!(view.undo());
    assert!(table(&view, shape).is_merged((0, 0)));
    assert!(view.undo());
    assert!(!table(&view, shape).is_merged((0, 0)));
    // Fill and anchor.
    click_cell(&mut view, shape, (1, 0), false);
    assert!(view.set_cell_fill(Some(Some([1, 2, 3, 0xff]))));
    assert_eq!(
        table(&view, shape).cell((1, 0)).unwrap().fill,
        Some(Fill::Solid([1, 2, 3, 0xff]))
    );
    assert!(view.set_cell_anchor(Anchor::Bottom));
    assert!(view.undo());
    assert!(view.undo());
    // Deleting every row deletes the table.
    let count = view.presentation().slides[0].shapes.len();
    click_cell(&mut view, shape, (1, 0), false);
    assert!(view.delete_table_rows());
    assert_eq!(table(&view, shape).rows.len(), 1);
    assert!(view.delete_table_rows());
    assert_eq!(view.presentation().slides[0].shapes.len(), count - 1);
    assert!(view.undo());
    assert_eq!(view.presentation().slides[0].shapes.len(), count);
}

#[test]
fn a_format_on_a_range_is_one_undo_step() {
    let (mut view, shape) = with_table(2, 2);
    drag_cells(&mut view, shape, (0, 0), (1, 1));
    let before = table(&view, shape).clone();
    assert!(view.format(TextFormat::Italic));
    assert_ne!(table(&view, shape), &before);
    assert!(view.undo());
    assert_eq!(table(&view, shape), &before);
    assert!(view.redo());
    assert_ne!(table(&view, shape), &before);
}

#[test]
fn dragging_a_line_between_columns_resizes_and_undoes() {
    let (mut view, shape) = with_table(2, 3);
    let frame = view.presentation().slides[0].shapes[shape].frame;
    let columns = table(&view, shape).columns.clone();
    let (page, per) = view.page();
    let line = page.x0 + (frame.x + columns[0]) as f64 * per;
    let (_, y) = centre(&mut view, shape, (0, 0));
    assert_eq!(view.cursor_at(line, y), Cursor::ResizeX);
    view.press(line, y, false, 1);
    view.drag(line + 60.0, y, false);
    view.release();
    let now = table(&view, shape).columns.clone();
    assert!(now[0] > columns[0], "{now:?} {columns:?}");
    assert!(view.undo());
    assert_eq!(table(&view, shape).columns, columns);
}

#[test]
fn commands_refuse_outside_a_table() {
    let mut view = view();
    assert!(!view.in_table());
    assert!(!view.insert_table_row(true));
    assert!(!view.merge_cells());
    assert!(!view.set_cell_fill(None));
    assert!(!view.distribute_table_rows());
}
