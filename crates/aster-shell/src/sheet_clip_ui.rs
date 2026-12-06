//! The Sheets clipboard, link, cell and zoom commands in the window: the
//! paste special, link and insert-cells dialogs, the cell context menu, the
//! format painter and Cmd+click on a link. The work itself is in
//! `office/sheet_cells.rs`; this module reads the dialogs and shows what
//! came of it.

use std::cell::RefCell;
use std::rc::Rc;

use aster_sheets::paste::{Operation, PasteOptions, PasteRefusal, PasteWhat};
use aster_sheets::{CellRange, CellRef, LinkGoal};
use aster_surface::sheet_view::Hit;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::office::cells::{LinkEdit, LinkRefusal};
use super::toolbar::Command;
use super::{
    AppWindow, CellsState, ContextEntry, Shell, after_sheet_change, refresh_status,
    refresh_toolbar, slides_links,
};

/// The rows of the cell context menu: `4000 +` these.
const PASTE_SPECIAL: i32 = 1;
const PASTE_VALUES: i32 = 2;
const PASTE_FORMATS: i32 = 3;
const PASTE_TRANSPOSED: i32 = 4;
const INSERT_CELLS: i32 = 5;
const DELETE_CELLS: i32 = 6;
const EDIT_LINK: i32 = 7;
const OPEN_LINK: i32 = 8;
const REMOVE_LINK: i32 = 9;
const INSERT_LINK: i32 = 10;

fn composing(shell: &mut Shell) -> bool {
    shell
        .active_sheet()
        .is_some_and(|tab| tab.view.is_composing())
}

/// A sheet takes the command: one is in front and no input method is
/// composing.
fn ready(shell: &mut Shell) -> bool {
    shell.active_sheet().is_some() && !composing(shell)
}

fn notice(ui: &AppWindow, text: &str) {
    ui.set_status_notice(SharedString::from(text));
}

// --- Paste special ---

/// Open the paste special dialog.
pub(crate) fn open_paste_special(ui: &AppWindow, shell: &mut Shell) {
    if !ready(shell) {
        return;
    }
    let text = ui.invoke_clipboard_text();
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    let ours = tab.clip_matches(text.as_str());
    if !ours && text.is_empty() {
        notice(ui, shell.language.cells_strings().ps_nothing);
        return;
    }
    let state = ui.global::<CellsState>();
    state.set_ps_what(if ours { 0 } else { 2 });
    state.set_ps_op(0);
    state.set_ps_skip(false);
    state.set_ps_transpose(false);
    state.set_ps_external(!ours);
    state.set_ps_error(SharedString::new());
    state.set_ps_open(true);
}

fn options_of(state: &CellsState<'_>) -> PasteOptions {
    let what = usize::try_from(state.get_ps_what())
        .ok()
        .and_then(|i| PasteWhat::ALL.get(i).copied())
        .unwrap_or_default();
    let operation = match state.get_ps_op() {
        1 => Operation::Add,
        2 => Operation::Subtract,
        3 => Operation::Multiply,
        4 => Operation::Divide,
        _ => Operation::None,
    };
    PasteOptions {
        what,
        operation,
        skip_blanks: state.get_ps_skip(),
        transpose: state.get_ps_transpose(),
    }
}

fn paste_with(ui: &AppWindow, shell: &mut Shell, options: &PasteOptions) -> Result<(), String> {
    let text = ui.invoke_clipboard_text();
    let language = shell.language.tag();
    let words = shell.language.cells_strings();
    let Some(tab) = shell.active_sheet() else {
        return Ok(());
    };
    match tab.paste_special(text.as_str(), options, language) {
        Ok(changes) => {
            after_sheet_change(ui, shell, changes);
            Ok(())
        }
        Err(PasteRefusal::Merged) => Err(words.ps_merged.to_owned()),
        Err(PasteRefusal::Nothing) => Err(words.ps_nothing.to_owned()),
    }
}

fn accept_paste_special(ui: &AppWindow, shell: &mut Shell) {
    if composing(shell) {
        return;
    }
    let options = options_of(&ui.global::<CellsState>());
    match paste_with(ui, shell, &options) {
        Ok(()) => ui.global::<CellsState>().set_ps_open(false),
        Err(message) => ui.global::<CellsState>().set_ps_error(message.into()),
    }
    ui.invoke_focus_document();
}

/// The three quick pastes of the context menu.
fn quick_paste(ui: &AppWindow, shell: &mut Shell, what: PasteWhat, transpose: bool) {
    if !ready(shell) {
        return;
    }
    let options = PasteOptions {
        what,
        transpose,
        ..PasteOptions::default()
    };
    if let Err(message) = paste_with(ui, shell, &options) {
        notice(ui, &message);
    }
}

// --- Links ---

/// Open the link dialog on the active cell's link, or a new one.
pub(crate) fn open_link_dialog(ui: &AppWindow, shell: &mut Shell) {
    if !ready(shell) {
        return;
    }
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    let form = tab.link_form();
    let editing = tab.active_link().is_some();
    let names: Vec<SharedString> = tab
        .view
        .workbook()
        .sheets
        .iter()
        .map(|sheet| SharedString::from(sheet.name.as_str()))
        .collect();
    let here = tab.view.sheet_index();
    let (mut sheet, mut cell) = (here, tab.view.selected().to_string());
    if let Some((name, range)) = aster_sheets::validation::parse_range(&form.location) {
        cell = range.to_string();
        if let Some(name) = name
            && let Some(found) = tab
                .view
                .workbook()
                .sheets
                .iter()
                .position(|s| s.name.eq_ignore_ascii_case(&name))
        {
            sheet = found;
        }
    }
    let state = ui.global::<CellsState>();
    state.set_lk_edit(editing);
    state.set_lk_kind(i32::from(
        form.address.is_empty() && !form.location.is_empty(),
    ));
    state.set_lk_address(form.address.into());
    state.set_lk_display(form.display.into());
    state.set_lk_tooltip(form.tooltip.into());
    state.set_lk_sheets(ModelRc::new(VecModel::from(names)));
    state.set_lk_sheet(i32::try_from(sheet).unwrap_or(0));
    state.set_lk_cell(cell.into());
    state.set_lk_error(SharedString::new());
    state.set_lk_open(true);
}

fn accept_link(ui: &AppWindow, shell: &mut Shell) {
    if composing(shell) {
        return;
    }
    let state = ui.global::<CellsState>();
    let words = shell.language.cells_strings();
    let mut edit = LinkEdit {
        display: state.get_lk_display().to_string(),
        tooltip: state.get_lk_tooltip().to_string(),
        ..LinkEdit::default()
    };
    if state.get_lk_kind() == 0 {
        edit.address = state.get_lk_address().to_string();
    } else {
        let Some(tab) = shell.active_sheet() else {
            return;
        };
        let name = usize::try_from(state.get_lk_sheet())
            .ok()
            .and_then(|i| tab.view.workbook().sheets.get(i))
            .map(|s| s.name.clone());
        let range = CellRange::parse(state.get_lk_cell().trim());
        let (Some(name), Some(range)) = (name, range) else {
            state.set_lk_error(words.lk_no_place.into());
            return;
        };
        edit.location = aster_sheets::link::place_text(&name, range);
    }
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    match tab.set_link(&edit) {
        Ok(changes) => {
            state.set_lk_open(false);
            ui.invoke_focus_document();
            after_sheet_change(ui, shell, changes);
        }
        Err(refusal) => {
            let text = match refusal {
                LinkRefusal::Empty => words.lk_empty,
                LinkRefusal::NoPlace => words.lk_no_place,
                LinkRefusal::Formula => words.lk_formula,
            };
            state.set_lk_error(text.into());
        }
    }
}

fn remove_link(ui: &AppWindow, shell: &mut Shell) {
    if !ready(shell) {
        return;
    }
    if let Some(tab) = shell.active_sheet()
        && tab.remove_link()
    {
        after_sheet_change(ui, shell, Vec::new());
    }
}

/// Follow the link of the cell at `at`: open its address (web and mail
/// only) or go to its place. Says so when it cannot.
pub(crate) fn follow_link(ui: &AppWindow, shell: &mut Shell, at: CellRef) -> bool {
    let words = shell.language.cells_strings();
    let Some(tab) = shell.active_sheet() else {
        return false;
    };
    let Some((_, goal)) = tab.link_goal(at) else {
        return false;
    };
    match goal {
        LinkGoal::Open(address) => {
            if slides_links::open_address(&address).is_err() {
                notice(ui, words.lk_refused);
            }
        }
        LinkGoal::Jump(name, range) => {
            let index = match name {
                Some(name) => tab
                    .view
                    .workbook()
                    .sheets
                    .iter()
                    .position(|s| s.name.eq_ignore_ascii_case(&name)),
                None => Some(tab.view.sheet_index()),
            };
            let Some(index) = index else {
                notice(ui, words.lk_missing);
                return true;
            };
            tab.view.set_sheet(index);
            tab.view.select(range.first);
            tab.view.extend_to(range.last);
            after_sheet_change(ui, shell, Vec::new());
        }
        LinkGoal::Shown(_) => notice(ui, words.lk_refused),
    }
    true
}

/// Cmd+click: select as a click does, then follow the link under the
/// pointer.
pub(crate) fn follow_link_at_pointer(ui: &AppWindow, shell: &mut Shell, x: f64, y: f64) {
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    if let Some(Hit::Cell(at)) = tab.view.hit(x, y)
        && follow_link(ui, shell, at)
        && let Some(tab) = shell.active_sheet()
    {
        // The jump is the whole click: the button still being down must
        // not stretch the new selection back to the cell clicked.
        tab.cell_press = false;
    }
}

// --- Inserting and deleting cells ---

/// Open the insert (or delete) cells dialog.
pub(crate) fn open_cells_dialog(ui: &AppWindow, shell: &mut Shell, delete: bool) {
    if !ready(shell) {
        return;
    }
    let state = ui.global::<CellsState>();
    state.set_ic_delete(delete);
    state.set_ic_choice(i32::from(!delete));
    state.set_ic_open(true);
}

fn accept_cells_dialog(ui: &AppWindow, shell: &mut Shell) {
    if composing(shell) {
        return;
    }
    let state = ui.global::<CellsState>();
    let delete = state.get_ic_delete();
    let choice = state.get_ic_choice();
    state.set_ic_open(false);
    ui.invoke_focus_document();
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    let result = match choice {
        0 => tab.change_cells(true, !delete),
        1 => tab.change_cells(false, !delete),
        2 | 3 => {
            // Whole rows or columns: the selection grows to them.
            let columns = choice == 3;
            let range = tab.view.selection();
            let (first, last) = if columns {
                (
                    CellRef::new(0, range.first.col),
                    CellRef::new(aster_sheets::MAX_ROWS - 1, range.last.col),
                )
            } else {
                (
                    CellRef::new(range.first.row, 0),
                    CellRef::new(range.last.row, aster_sheets::MAX_COLUMNS - 1),
                )
            };
            tab.view.select(first);
            tab.view.extend_to(last);
            tab.change_lines(columns, !delete)
        }
        _ => Ok(()),
    };
    if let Err(refusal) = result
        && let Some(tab) = shell.active_sheet()
    {
        tab.refusal = Some(refusal);
    }
    after_sheet_change(ui, shell, Vec::new());
}

// --- The format painter and zoom ---

/// The painter button or menu item.
fn toggle_painter(ui: &AppWindow, shell: &mut Shell) {
    if shell.run(Command::FormatPainter) {
        refresh_toolbar(ui, shell);
        refresh_status(ui, shell);
    }
}

/// A pointer release that ends a selection: the painter, if held, paints.
pub(crate) fn pointer_released(ui: &AppWindow, shell: &mut Shell) -> bool {
    let Some(tab) = shell.active_sheet() else {
        return false;
    };
    if tab.painter.is_none() || tab.view.is_editing() {
        return false;
    }
    let changes = tab.paint_apply();
    after_sheet_change(ui, shell, changes);
    refresh_toolbar(ui, shell);
    true
}

/// Esc puts the painter down.
pub(crate) fn escape(ui: &AppWindow, shell: &mut Shell) -> bool {
    let Some(tab) = shell.active_sheet() else {
        return false;
    };
    if !tab.paint_stop() {
        return false;
    }
    refresh_toolbar(ui, shell);
    refresh_status(ui, shell);
    true
}

/// Zoom the sheet: 1 in, -1 out, 0 back to 100.
fn zoom(ui: &AppWindow, shell: &mut Shell, step: i32) {
    let command = match step {
        1 => Command::ZoomIn,
        -1 => Command::ZoomOut,
        _ => Command::ZoomReset,
    };
    if shell.run(command) {
        refresh_toolbar(ui, shell);
        after_sheet_change(ui, shell, Vec::new());
    }
}

// --- The context menu ---

/// The rows of the cell context menu that are for pasting, cells and links
/// (the caller has the rest and puts these after them).
pub(crate) fn context_rows(ui: &AppWindow, shell: &mut Shell) -> Vec<ContextEntry> {
    let words = shell.language.cells_strings();
    let can = ui.get_can_save();
    let Some(tab) = shell.active_sheet() else {
        return Vec::new();
    };
    let has_link = tab.active_link().is_some();
    let row = |label: &str, action: i32, enabled: bool| ContextEntry {
        label: label.into(),
        action,
        enabled,
        rule: false,
    };
    let rule = ContextEntry {
        label: SharedString::new(),
        action: 0,
        enabled: false,
        rule: true,
    };
    let mut rows = vec![
        rule.clone(),
        row(words.menu_paste_special, 4000 + PASTE_SPECIAL, can),
        row(words.menu_paste_values, 4000 + PASTE_VALUES, can),
        row(words.menu_paste_formats, 4000 + PASTE_FORMATS, can),
        row(words.menu_paste_transpose, 4000 + PASTE_TRANSPOSED, can),
        rule.clone(),
        row(words.menu_insert_cells, 4000 + INSERT_CELLS, can),
        row(words.menu_delete_cells, 4000 + DELETE_CELLS, can),
        rule,
    ];
    if has_link {
        rows.push(row(words.menu_link_edit, 4000 + EDIT_LINK, can));
        rows.push(row(words.menu_link_open, 4000 + OPEN_LINK, true));
        rows.push(row(words.menu_link_remove, 4000 + REMOVE_LINK, can));
    } else {
        rows.push(row(words.menu_link, 4000 + INSERT_LINK, can));
    }
    rows
}

fn context_run(ui: &AppWindow, shell: &mut Shell, row: i32) {
    match row {
        PASTE_SPECIAL => open_paste_special(ui, shell),
        PASTE_VALUES => quick_paste(ui, shell, PasteWhat::Values, false),
        PASTE_FORMATS => quick_paste(ui, shell, PasteWhat::Formats, false),
        PASTE_TRANSPOSED => quick_paste(ui, shell, PasteWhat::All, true),
        INSERT_CELLS => open_cells_dialog(ui, shell, false),
        DELETE_CELLS => open_cells_dialog(ui, shell, true),
        EDIT_LINK | INSERT_LINK => open_link_dialog(ui, shell),
        OPEN_LINK => {
            let at = shell.active_sheet().map(|tab| tab.view.selected());
            if let Some(at) = at {
                follow_link(ui, shell, at);
            }
        }
        REMOVE_LINK => remove_link(ui, shell),
        _ => {}
    }
}

/// Show the painter's state in the menu and the link on the status bar.
pub(crate) fn sync(ui: &AppWindow, shell: &mut Shell) {
    let state = ui.global::<CellsState>();
    let painter = shell
        .active_sheet()
        .and_then(|tab| tab.painter.as_ref().map(|p| if p.sticky { 2 } else { 1 }))
        .unwrap_or(0);
    state.set_painter(painter);
}

pub(crate) fn connect(ui: &AppWindow, shell: &Rc<RefCell<Shell>>) {
    let state = ui.global::<CellsState>();
    macro_rules! wire {
        ($on:ident, |$ui:ident, $shell:ident $(, $arg:ident)*| $body:block) => {{
            let shell = shell.clone();
            let weak = ui.as_weak();
            state.$on(move |$($arg),*| {
                let (Some($ui), Ok(mut $shell)) = (weak.upgrade(), shell.try_borrow_mut()) else {
                    return;
                };
                let $shell = &mut *$shell;
                $body
            });
        }};
    }
    wire!(on_paste_special, |ui, shell| {
        open_paste_special(&ui, shell);
    });
    wire!(on_paste_values, |ui, shell| {
        quick_paste(&ui, shell, PasteWhat::Values, false);
    });
    wire!(on_paste_formats, |ui, shell| {
        quick_paste(&ui, shell, PasteWhat::Formats, false);
    });
    wire!(on_paste_transposed, |ui, shell| {
        quick_paste(&ui, shell, PasteWhat::All, true);
    });
    wire!(on_ps_accept, |ui, shell| {
        accept_paste_special(&ui, shell);
    });
    wire!(on_ps_cancel, |ui, shell| {
        ui.global::<CellsState>().set_ps_open(false);
        ui.invoke_focus_document();
        let _ = shell;
    });
    wire!(on_toggle_painter, |ui, shell, _sticky| {
        toggle_painter(&ui, shell);
    });
    wire!(on_insert_link, |ui, shell| {
        open_link_dialog(&ui, shell);
    });
    wire!(on_edit_link, |ui, shell| {
        open_link_dialog(&ui, shell);
    });
    wire!(on_remove_link, |ui, shell| {
        remove_link(&ui, shell);
    });
    wire!(on_open_link, |ui, shell| {
        let at = shell.active_sheet().map(|tab| tab.view.selected());
        if let Some(at) = at {
            follow_link(&ui, shell, at);
        }
    });
    wire!(on_lk_accept, |ui, shell| {
        accept_link(&ui, shell);
    });
    wire!(on_lk_cancel, |ui, shell| {
        ui.global::<CellsState>().set_lk_open(false);
        ui.invoke_focus_document();
        let _ = shell;
    });
    wire!(on_insert_cells, |ui, shell| {
        open_cells_dialog(&ui, shell, false);
    });
    wire!(on_delete_cells, |ui, shell| {
        open_cells_dialog(&ui, shell, true);
    });
    wire!(on_ic_accept, |ui, shell| {
        accept_cells_dialog(&ui, shell);
    });
    wire!(on_ic_cancel, |ui, shell| {
        ui.global::<CellsState>().set_ic_open(false);
        ui.invoke_focus_document();
        let _ = shell;
    });
    wire!(on_zoom, |ui, shell, step| {
        zoom(&ui, shell, step);
    });
    wire!(on_context, |ui, shell, row| {
        context_run(&ui, shell, row);
    });
}
