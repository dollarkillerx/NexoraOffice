//! Tables in a presentation, in the window: the Table dialog (Format menu
//! and toolbar), the Table submenu of the Format menu (rows, columns, merge,
//! distribute, the table style's own cell fill), and what the status bar
//! says of a caret in a cell or a range of cells.
//!
//! The work is the view's (`aster_surface::slide_view`, `editing/tables.rs`).
//! This module asks it what the items may do (`can_…`), writes the answers
//! into the `slide-can-…` properties the menus are bound to, and carries the
//! commands out. Each command is one step of undo; the view refuses it, and
//! nothing changes, where it does not apply.
//!
//! The colour of cells is not a menu of its own: the cells with the caret or
//! the selected range take Format → Shape Fill (no fill, the palette, More
//! Colours…), whose check marks read the cells, and the vertical alignment
//! of Format → Vertical Alignment, which the Table submenu repeats. The
//! Table submenu adds only "Table Style Fill", which gives the cells back the
//! fill their style has.
//!
//! The Format menu's codes (`format` in `app.slint`) for a presentation: 10
//! opens the Table dialog; 400 and 401 insert a row above or below, 402 and
//! 403 a column left or right, 404 deletes the rows, 405 the columns of the
//! selected cells, 406 merges them, 407 splits a merged cell, 408 and 409
//! distribute the rows and the columns evenly, 410 gives the cells the fill
//! of the table style.
//!
//! Nothing here acts while an input method composes: the items are disabled
//! and the commands return.

use aster_shell::dialog_forms;
use aster_shell::i18n::{self, Strings};
use aster_shell::office::SlidesTab;
use aster_slides::table::{CellRange, MAX_TABLE_SIDE};
use aster_surface::slide_view::{Selection, SlideView};

use super::slides_ui::after_change;
use super::{AppWindow, Shell};

/// Tell the menus what the table items may do.
pub(crate) fn sync(ui: &AppWindow, tab: &SlidesTab) {
    let view = &tab.view;
    let idle = !view.is_composing();
    ui.set_slide_can_table(idle && view.can_insert_table());
    ui.set_slide_can_row(idle && view.can_insert_table_row());
    ui.set_slide_can_column(idle && view.can_insert_table_column());
    ui.set_slide_can_delete_rows(idle && view.can_delete_table_rows());
    ui.set_slide_can_delete_columns(idle && view.can_delete_table_columns());
    ui.set_slide_can_merge(idle && view.can_merge_cells());
    ui.set_slide_can_unmerge(idle && view.can_split_cell());
    ui.set_slide_can_dist_rows(idle && view.can_distribute_rows());
    ui.set_slide_can_dist_columns(idle && view.can_distribute_columns());
    ui.set_slide_can_cells(idle && view.can_format_cells());
}

/// The Format menu's table codes (see the module documentation).
pub(crate) fn format(ui: &AppWindow, shell: &mut Shell, code: i32) {
    if code == 10 {
        return open_dialog(ui, shell);
    }
    let Some(tab) = shell.active_slides() else {
        return;
    };
    let view = &mut tab.view;
    if view.is_composing() {
        return;
    }
    let done = match code {
        400 => view.insert_table_row(false),
        401 => view.insert_table_row(true),
        402 => view.insert_table_column(false),
        403 => view.insert_table_column(true),
        404 => view.delete_table_rows(),
        405 => view.delete_table_columns(),
        406 => view.merge_cells(),
        407 => view.split_cell(),
        408 => view.distribute_table_rows(),
        409 => view.distribute_table_columns(),
        410 => view.set_cell_fill(None),
        _ => false,
    };
    if done {
        after_change(ui, shell);
    }
    ui.invoke_focus_document();
}

// --- The Table dialog ---

/// Open the dialog (Format → Table… or the toolbar button): three rows by
/// three columns to start with, and the limits said under the fields.
pub(crate) fn open_dialog(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let strings = shell.language.strings();
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if tab.view.is_composing() || !tab.view.can_insert_table() {
        return;
    }
    shell.slide_table_for = Some(id);
    ui.set_table_rows("3".into());
    ui.set_table_columns("3".into());
    ui.set_table_problem(slint::SharedString::new());
    ui.set_table_hint(
        i18n::fill(strings.table_limit_hint, "max", &MAX_TABLE_SIDE.to_string()).into(),
    );
    ui.set_table_open(true);
}

/// OK in the dialog, when it was opened for a presentation (returns whether
/// it was). Numbers that are not whole numbers, or are 0, keep it open and
/// the dialog says so; larger ones than the limit are cut to it.
pub(crate) fn accept(ui: &AppWindow, shell: &mut Shell) -> bool {
    let Some(id) = shell.slide_table_for else {
        return false;
    };
    let (rows, columns) = match dialog_forms::table_sides(
        shell.language.strings(),
        ui.get_table_rows().as_str(),
        ui.get_table_columns().as_str(),
        (MAX_TABLE_SIDE, MAX_TABLE_SIDE),
    ) {
        Ok(sides) => sides,
        Err(said) => {
            ui.set_table_problem(said.into());
            return true;
        }
    };
    close(ui, shell);
    if shell.tabs.active_id() == Some(id)
        && let Some(tab) = shell.active_slides()
        && tab.view.insert_table(rows, columns)
    {
        after_change(ui, shell);
    }
    ui.invoke_focus_document();
    true
}

/// Escape or Cancel in the dialog, whichever kind of document it was for.
pub(crate) fn cancel(ui: &AppWindow, shell: &mut Shell) {
    close(ui, shell);
    shell.doc_table_for = None;
    ui.invoke_focus_document();
}

fn close(ui: &AppWindow, shell: &mut Shell) {
    shell.slide_table_for = None;
    ui.set_table_open(false);
    ui.set_table_hint(slint::SharedString::new());
    ui.set_table_problem(slint::SharedString::new());
}

// --- The status bar ---

/// What the status bar says of a caret in a table cell ("Table") or a range
/// of cells ("Table · 2 × 3 cells"), reusing the words of the table and the
/// cell count; `None` for any other selection.
pub(crate) fn selection_name(strings: &Strings, view: &SlideView) -> Option<String> {
    let (shape, range) = match view.selection() {
        Selection::Text {
            shape,
            cell: Some(_),
            ..
        } => (*shape, None),
        Selection::Cells {
            shape,
            anchor,
            head,
        } => (*shape, Some(CellRange::new(*anchor, *head))),
        _ => return None,
    };
    let table = strings.shape_table.to_owned();
    let Some(range) = range else {
        return Some(table);
    };
    // Merged cells at the edge widen the range: say what is selected.
    let range = view
        .presentation()
        .slides
        .get(view.current())?
        .shapes
        .get(shape)?
        .table
        .as_ref()
        .map_or(range, |t| t.widen(range));
    let rows = range.last.0 - range.first.0 + 1;
    let columns = range.last.1 - range.first.1 + 1;
    Some(format!(
        "{table} · {}",
        i18n::fill(strings.cell_count, "count", &format!("{rows} × {columns}"))
    ))
}

// --- Copy ---

/// The text of the selected range of cells, for Copy and Cut: the cells of
/// a row separated by tabs, the rows by line breaks (a merged cell once, its
/// covered cells not at all), as a workbook's cells are copied. `None` when
/// no range of cells is selected.
///
/// The cells are copied as text only: they do not come back as cells (a
/// paste puts the text into the first selected cell, replacing its text),
/// and the clipboard of shapes is not used for them, so Cut clears the
/// cells' text (one step of undo) and never takes the table off the slide.
pub(crate) fn cells_text(view: &SlideView) -> Option<String> {
    let Selection::Cells {
        shape,
        anchor,
        head,
    } = view.selection()
    else {
        return None;
    };
    let table = view
        .presentation()
        .slides
        .get(view.current())?
        .shapes
        .get(*shape)?
        .table
        .as_ref()?;
    let range = table.widen(CellRange::new(*anchor, *head));
    let rows: Vec<String> = (range.first.0..=range.last.0)
        .map(|r| {
            (range.first.1..=range.last.1)
                .filter_map(|c| table.cell((r, c)).filter(|cell| !cell.merged))
                .map(|cell| {
                    cell.text
                        .as_ref()
                        .map(|t| t.plain_text())
                        .unwrap_or_default()
                })
                .collect::<Vec<_>>()
                .join("\t")
        })
        .collect();
    Some(rows.join("\n"))
}
