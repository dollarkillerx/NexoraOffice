//! Borders, margins, options, styles, cells on the clipboard and resizing of
//! tables (Slides batch 3).

use super::*;
use crate::text_surface::ImeEvent;
use aster_slides::clip::CellClip;
use aster_slides::table_cells::CellsPasteError;
use aster_slides::{CellDirection, Dash, EdgeKind, EdgeState, Edges, Outline, TableOption};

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

fn centre(view: &mut SlideView, shape: usize, at: Cell) -> (f64, f64) {
    let rect = view.cell_rect(shape, at).unwrap();
    let frame = view.presentation().slides[0].shapes[shape].frame;
    let (page, per) = view.page();
    (
        page.x0 + frame.x as f64 * per + (rect.x0 + rect.x1) / 2.0,
        page.y0 + frame.y as f64 * per + (rect.y0 + rect.y1) / 2.0,
    )
}

fn select(view: &mut SlideView, shape: usize, from: Cell, to: Cell) {
    let (x0, y0) = centre(view, shape, from);
    let (x1, y1) = centre(view, shape, to);
    view.press(x0, y0, false, 1);
    view.drag(x1, y1, false);
    view.release();
}

fn red() -> Outline {
    Outline::new([0xFF, 0, 0, 0xFF], 25_400)
}

fn put(view: &mut SlideView, shape: usize, at: Cell, words: &str) {
    let (x, y) = centre(view, shape, at);
    view.press(x, y, false, 1);
    view.release();
    assert!(view.type_text(words));
}

#[test]
fn borders_are_set_on_the_cells_selected_in_one_step_and_the_state_follows() {
    let (mut view, shape) = with_table(3, 3);
    select(&mut view, shape, (0, 0), (1, 1));
    assert!(view.can_set_cell_borders());
    let steps = view.history.undo.len();
    assert!(view.set_cell_borders(Edges::OUTSIDE, Some(red())));
    assert_eq!(view.history.undo.len(), steps + 1);
    assert_eq!(
        view.cell_border_state(EdgeKind::Top),
        Some(EdgeState::Line(red()))
    );
    // The inside of the selection has the style's line: not the red one.
    assert!(matches!(
        view.cell_border_state(EdgeKind::InsideH),
        Some(EdgeState::Line(l)) if l != red()
    ));
    // The cell beside the selection got the matching side.
    assert_eq!(
        table(&view, shape).cell((0, 2)).unwrap().borders[0],
        Some(red())
    );
    assert!(!view.set_cell_borders(Edges::OUTSIDE, Some(red())));
    // One cell has no lines between cells.
    let (x, y) = centre(&mut view, shape, (2, 2));
    view.press(x, y, false, 1);
    view.release();
    assert_eq!(view.cell_border_state(EdgeKind::InsideV), None);
    assert!(view.set_cell_borders(Edges::DIAGONAL_DOWN, Some(red())));
    assert_eq!(
        view.cell_border_state(EdgeKind::DiagonalDown),
        Some(EdgeState::Line(red()))
    );
    assert_eq!(
        view.cell_border_state(EdgeKind::DiagonalUp),
        Some(EdgeState::NoLine)
    );
    // Undo takes the last step back, redo does it again.
    assert!(view.undo());
    assert_eq!(
        view.cell_border_state(EdgeKind::DiagonalDown),
        Some(EdgeState::NoLine)
    );
    assert!(view.redo());
    assert_eq!(
        view.cell_border_state(EdgeKind::DiagonalDown),
        Some(EdgeState::Line(red()))
    );
}

#[test]
fn a_table_selected_as_a_shape_takes_borders_on_all_its_cells() {
    let (mut view, shape) = with_table(2, 2);
    view.select_shape(shape);
    assert!(view.set_cell_borders(Edges::EVERY, None));
    for kind in EdgeKind::ALL {
        assert_eq!(
            view.cell_border_state(kind),
            Some(EdgeState::NoLine),
            "{kind:?}"
        );
    }
    let mut dashed = red();
    dashed.dash = Dash::Dash;
    assert!(view.set_cell_borders(Edges::ALL, Some(dashed)));
    assert_eq!(
        view.cell_border_state(EdgeKind::InsideV),
        Some(EdgeState::Line(dashed))
    );
    assert_eq!(view.cell_border_states().len(), 8);
}

#[test]
fn borders_draw_as_the_grid_says_and_a_no_line_hides_the_styles() {
    let (mut view, shape) = with_table(2, 2);
    view.select_shape(shape);
    view.render();
    let png = |view: &mut SlideView| view.encode_png().unwrap();
    let before = png(&mut view);
    assert!(view.set_cell_borders(Edges::ALL, Some(red())));
    let red_lines = png(&mut view);
    assert_ne!(before, red_lines);
    assert!(view.set_cell_borders(Edges::ALL, None));
    let none = png(&mut view);
    assert_ne!(none, red_lines);
    assert_ne!(none, before);
}

#[test]
fn margins_and_direction_are_set_read_and_undone() {
    let (mut view, shape) = with_table(2, 2);
    select(&mut view, shape, (0, 0), (0, 1));
    let margins = view.cell_margins().unwrap();
    assert_eq!(margins.left, Some(91_440));
    assert!(view.set_cell_margins(Some(300_000), None, Some(10_000), None));
    let margins = view.cell_margins().unwrap();
    assert_eq!((margins.left, margins.top), (Some(300_000), Some(10_000)));
    assert_eq!(margins.right, Some(91_440));
    assert!(!view.set_cell_margins(Some(300_000), None, None, None));
    // A range that holds another margin says "mixed".
    select(&mut view, shape, (0, 0), (1, 1));
    assert_eq!(view.cell_margins().unwrap().left, None);
    assert!(view.undo());
    assert_eq!(view.cell_margins().unwrap().left, Some(91_440));
    assert_eq!(view.cell_text_direction(), Some(CellDirection::Horizontal));
    assert!(view.set_cell_text_direction(CellDirection::Rotate90));
    assert_eq!(view.cell_text_direction(), Some(CellDirection::Rotate90));
    assert!(!view.set_cell_text_direction(CellDirection::Rotate90));
}

#[test]
fn options_switch_the_look_and_have_a_state() {
    let (mut view, shape) = with_table(3, 2);
    view.select_shape(shape);
    assert!(view.can_set_table_option());
    assert_eq!(view.table_option(TableOption::HeaderRow), Some(true));
    assert_eq!(view.table_option(TableOption::TotalRow), Some(false));
    let header = table(&view, shape).cell((0, 0)).unwrap().fill.clone();
    assert!(view.set_table_option(TableOption::HeaderRow, false));
    assert_ne!(table(&view, shape).cell((0, 0)).unwrap().fill, header);
    assert_eq!(view.table_option(TableOption::HeaderRow), Some(false));
    assert!(!view.set_table_option(TableOption::HeaderRow, false));
    assert!(view.set_table_option(TableOption::TotalRow, true));
    assert_eq!(table(&view, shape).cell((2, 0)).unwrap().fill, header);
    assert!(view.undo());
    assert_eq!(view.table_option(TableOption::TotalRow), Some(false));
    // No styles to choose from in a table made here.
    assert!(view.table_styles().is_empty());
    assert!(!view.can_set_table_style());
    assert!(view.table_style_id().is_some());
    assert!(!view.set_table_style("{nothing}"));
}

#[test]
fn a_row_a_column_or_all_cells_are_selected_from_the_caret() {
    let (mut view, shape) = with_table(3, 4);
    let (x, y) = centre(&mut view, shape, (1, 2));
    view.press(x, y, false, 1);
    view.release();
    assert!(view.can_select_table_cells());
    assert!(view.select_table_row());
    assert_eq!(
        *view.selection(),
        Selection::Cells {
            shape,
            anchor: (1, 0),
            head: (1, 3)
        }
    );
    assert!(!view.select_table_row());
    assert!(view.select_table_column());
    assert_eq!(
        *view.selection(),
        Selection::Cells {
            shape,
            anchor: (0, 0),
            head: (2, 3)
        }
    );
    // From the caret: all the cells.
    let (x, y) = centre(&mut view, shape, (1, 2));
    view.press(x, y, false, 1);
    view.release();
    assert!(view.select_table_cells());
    assert!(!view.select_table_cells());
}

#[test]
fn commands_wait_for_a_composition_to_end() {
    let (mut view, shape) = with_table(2, 2);
    assert!(view.ime(ImeEvent::Preedit {
        text: "あ".into(),
        cursor: Some((3, 3)),
    }));
    assert!(view.is_composing());
    assert!(view.set_cell_borders(Edges::ALL, Some(red())));
    assert!(!view.is_composing());
    assert_eq!(text(&view, shape, (0, 0)), "あ");
}

#[test]
fn a_range_of_cells_is_copied_with_its_looks_and_cut_clears_the_text() {
    let (mut view, shape) = with_table(3, 3);
    put(&mut view, shape, (1, 0), "a");
    put(&mut view, shape, (1, 1), "b");
    put(&mut view, shape, (2, 0), "c");
    select(&mut view, shape, (1, 0), (2, 1));
    assert!(view.can_copy_cells());
    let clip = view.copy_cells(false).unwrap();
    assert_eq!(clip.text, "a\tb\nc\t");
    assert_eq!((clip.table.rows.len(), clip.table.columns.len()), (2, 2));
    assert!(!clip.whole_table);
    assert_eq!(text(&view, shape, (1, 0)), "a");
    let steps = view.history.undo.len();
    let clip = view.copy_cells(true).unwrap();
    assert_eq!(view.history.undo.len(), steps + 1);
    assert_eq!(clip.text, "a\tb\nc\t");
    assert_eq!(text(&view, shape, (1, 0)), "");
    assert_eq!(text(&view, shape, (2, 0)), "");
    // The table keeps its shape.
    assert_eq!(table(&view, shape).rows.len(), 3);
    // A caret in a cell is not a range.
    let (x, y) = centre(&mut view, shape, (0, 0));
    view.press(x, y, false, 1);
    view.release();
    assert!(!view.can_copy_cells());
    assert!(view.copy_cells(false).is_none());
}

fn clip_of(view: &mut SlideView, shape: usize, from: Cell, to: Cell) -> CellClip {
    select(view, shape, from, to);
    view.copy_cells(false).unwrap()
}

#[test]
fn pasting_cells_starts_at_the_caret_and_grows_the_table_in_one_step() {
    let (mut view, shape) = with_table(3, 3);
    put(&mut view, shape, (1, 0), "a");
    put(&mut view, shape, (1, 1), "b");
    put(&mut view, shape, (2, 1), "d");
    let clip = clip_of(&mut view, shape, (1, 0), (2, 1));
    let (x, y) = centre(&mut view, shape, (2, 2));
    view.press(x, y, false, 1);
    view.release();
    let steps = view.history.undo.len();
    assert_eq!(view.paste_cells(&clip), Ok(true));
    assert_eq!(view.history.undo.len(), steps + 1);
    let t = table(&view, shape);
    assert_eq!((t.rows.len(), t.columns.len()), (4, 4));
    assert_eq!(text(&view, shape, (2, 2)), "a");
    assert_eq!(text(&view, shape, (2, 3)), "b");
    assert_eq!(text(&view, shape, (3, 3)), "d");
    // The frame follows the table.
    let frame = view.presentation().slides[0].shapes[shape].frame;
    assert_eq!((frame.width, frame.height), t.size());
    assert_eq!(
        *view.selection(),
        Selection::Cells {
            shape,
            anchor: (2, 2),
            head: (3, 3)
        }
    );
    assert!(view.undo());
    assert_eq!(table(&view, shape).rows.len(), 3);
    assert_eq!(text(&view, shape, (2, 2)), "");
    // Undo brings the caret back where it was.
    assert!(matches!(
        view.selection(),
        Selection::Text {
            cell: Some((2, 2)),
            ..
        }
    ));
}

#[test]
fn a_clip_fills_a_selected_range_and_a_cut_merge_is_refused() {
    let (mut view, shape) = with_table(4, 4);
    put(&mut view, shape, (1, 0), "x");
    put(&mut view, shape, (1, 1), "y");
    let clip = clip_of(&mut view, shape, (1, 0), (1, 1));
    select(&mut view, shape, (2, 0), (3, 3));
    assert_eq!(view.paste_cells(&clip), Ok(true));
    for r in 2..4 {
        for c in 0..4 {
            assert_eq!(text(&view, shape, (r, c)), ["x", "y"][c % 2], "{r} {c}");
        }
    }
    // A merged cell of the table the paste would cut: refused, as it was.
    select(&mut view, shape, (0, 2), (1, 3));
    assert!(view.merge_cells());
    let clip = clip_of(&mut view, shape, (2, 0), (2, 1));
    let (x, y) = centre(&mut view, shape, (1, 1));
    view.press(x, y, false, 1);
    view.release();
    let before = view.presentation().clone();
    assert_eq!(
        view.paste_cells(&clip),
        Err(CellsPasteError::CutsMergedCells)
    );
    assert_eq!(view.presentation().slides, before.slides);
}

#[test]
fn cells_pasted_with_no_table_selected_make_a_new_table() {
    let (mut view, shape) = with_table(3, 2);
    put(&mut view, shape, (1, 1), "q");
    let clip = clip_of(&mut view, shape, (1, 0), (1, 1));
    view.select_shape(shape);
    // Deselect: nothing selected.
    view.selection = Selection::None;
    let count = view.presentation().slides[0].shapes.len();
    assert_eq!(view.paste_cells(&clip), Ok(true));
    let shapes = &view.presentation().slides[0].shapes;
    assert_eq!(shapes.len(), count + 1);
    let new = shapes.last().unwrap().table.as_ref().unwrap();
    assert_eq!((new.rows.len(), new.columns.len()), (1, 2));
    assert_eq!(
        new.cell((0, 1))
            .and_then(|c| c.text.as_ref())
            .map(|b| b.plain_text()),
        Some("q".to_owned())
    );
    // A part of a table has its looks in its cells, not a style by position.
    assert!(new.style.is_none());
    assert!(matches!(*view.selection(), Selection::Shape(s) if s == shapes.len() - 1));
    assert!(view.undo());
    assert_eq!(view.presentation().slides[0].shapes.len(), count);
}

#[test]
fn text_with_tabs_and_lines_goes_one_field_to_a_cell() {
    let (mut view, shape) = with_table(2, 2);
    let (x, y) = centre(&mut view, shape, (1, 1));
    view.press(x, y, false, 1);
    view.release();
    let steps = view.history.undo.len();
    assert!(view.paste("a\tb\r\nc\td\r\n"));
    assert_eq!(view.history.undo.len(), steps + 1);
    let t = table(&view, shape);
    assert_eq!((t.rows.len(), t.columns.len()), (3, 3));
    assert_eq!(text(&view, shape, (1, 1)), "a");
    assert_eq!(text(&view, shape, (1, 2)), "b");
    assert_eq!(text(&view, shape, (2, 1)), "c");
    assert_eq!(text(&view, shape, (2, 2)), "d");
    // Without tabs the text goes into the cell, lines and all, as ever.
    let (x, y) = centre(&mut view, shape, (0, 0));
    view.press(x, y, false, 1);
    view.release();
    assert!(view.paste("one\ntwo"));
    assert_eq!(text(&view, shape, (0, 0)), "one\ntwo");
    assert_eq!(table(&view, shape).rows.len(), 3);
    // Cells selected: lines without tabs are rows, one line is the first
    // cell as ever.
    select(&mut view, shape, (0, 1), (0, 2));
    assert!(view.paste("x\ny"));
    assert_eq!(text(&view, shape, (0, 1)), "x");
    assert_eq!(text(&view, shape, (1, 1)), "y");
    select(&mut view, shape, (0, 1), (0, 2));
    assert!(view.paste("z"));
    assert_eq!(text(&view, shape, (0, 1)), "z");
    assert_eq!(text(&view, shape, (0, 2)), "");
}

#[test]
fn text_pasted_into_a_table_that_would_be_too_big_changes_nothing() {
    let (mut view, shape) = with_table(2, 2);
    let (x, y) = centre(&mut view, shape, (1, 0));
    view.press(x, y, false, 1);
    view.release();
    let lines = "a\tb\n".repeat(80);
    let before = view.presentation().slides.clone();
    assert_eq!(
        view.paste_cells_text(&lines),
        Err(CellsPasteError::TooLarge)
    );
    assert!(!view.paste(&lines));
    assert_eq!(view.presentation().slides, before);
}

#[test]
fn resizing_a_table_scales_it_from_where_the_drag_began() {
    let (mut view, shape) = with_table(2, 2);
    view.select_shape(shape);
    view.render();
    let before = table(&view, shape).clone();
    let frame = view.presentation().slides[0].shapes[shape].frame;
    let (page, per) = view.page();
    // The bottom right handle.
    let (hx, hy) = (
        page.x0 + (frame.x + frame.width) as f64 * per,
        page.y0 + (frame.y + frame.height) as f64 * per,
    );
    let steps = view.history.undo.len();
    assert!(view.press(hx, hy, false, 1));
    assert!(view.drag(hx + 400.0, hy + 200.0, false));
    // Small first, then bigger than the start.
    assert!(view.drag(hx - 300.0, hy - 100.0, false));
    assert!(view.drag(hx + 100.0, hy + 50.0, false));
    assert!(view.release());
    assert_eq!(view.history.undo.len(), steps + 1);
    let now = table(&view, shape);
    let grown = view.presentation().slides[0].shapes[shape].frame;
    assert!(grown.width > frame.width && grown.height > frame.height);
    // In proportion to the start, not drifting with the steps.
    let sx = grown.width as f64 / frame.width as f64;
    let sy = grown.height as f64 / frame.height as f64;
    for (was, is) in before.columns.iter().zip(&now.columns) {
        assert!(
            (*is as f64 - *was as f64 * sx).abs() <= 2.0,
            "{was} {is} {sx}"
        );
    }
    for (was, is) in before.rows.iter().zip(&now.rows) {
        assert!((is.height as f64 - was.height as f64 * sy).abs() <= 2.0);
    }
    assert!((grown.width - now.size().0).abs() <= 4);
}

#[test]
fn a_row_that_grows_with_its_text_has_the_height_it_is_drawn_at() {
    let (mut view, shape) = with_table(2, 1);
    let rows = table(&view, shape)
        .rows
        .iter()
        .map(|r| r.height)
        .collect::<Vec<_>>();
    put(&mut view, shape, (0, 0), &"long text ".repeat(60));
    let t = table(&view, shape);
    assert!(
        t.rows[0].height > rows[0],
        "{} {}",
        t.rows[0].height,
        rows[0]
    );
    assert_eq!(t.rows[1].height, rows[1]);
    let frame = view.presentation().slides[0].shapes[shape].frame;
    assert_eq!(frame.height, t.size().1);
    // The saved height is the drawn one.
    let laid = table(&view, shape).clone();
    let (_, _, ys) = crate::slide_view::lay_out_table(
        &mut view.shaper,
        &laid,
        1.0 / aster_slides::EMU_PER_POINT,
    );
    let drawn = ((ys[1] - ys[0]) * aster_slides::EMU_PER_POINT).round() as i64;
    assert_eq!(drawn, laid.rows[0].height);
}
