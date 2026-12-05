//! The Format Cells dialog, the number buttons, Clear, the column width and
//! row height commands, the autofit double click and the status bar's
//! statistics of a workbook, on the screen. What they do to the workbook is
//! in `office/sheet_cells.rs`; what the dialog holds is in
//! `sheet_cells_form.rs`; this file moves between those and the window.

use std::cell::RefCell;

use aster_sheets::numfmt::Category;
use aster_shell::office::{ClearKind, MAX_COLUMN_CHARS, MAX_ROW_POINTS, SizeKind, SizeRefusal};
use aster_shell::sheet_cells_form::{CellsForm, FormError};
use aster_shell::toolbar::Command;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::{AppWindow, CellForm, ContextEntry, ContextForm, Prompt, Shell};

thread_local! {
    /// The dialog's form while it is open.
    static FORM: RefCell<Option<CellsForm>> = const { RefCell::new(None) };
}

/// Whether the dialog is open.
pub(crate) fn is_open() -> bool {
    FORM.with(|form| form.borrow().is_some())
}

fn set_text(current: SharedString, new: &str, set: impl FnOnce(SharedString)) {
    // A field the user is typing in is left alone when nothing changed.
    if current.as_str() != new {
        set(new.into());
    }
}

/// Put the form on the screen.
fn push(ui: &AppWindow, shell: &Shell, form: &CellsForm) {
    let strings = shell.language.cell_strings();
    let g = ui.global::<CellForm>();
    let f = &form.fields;
    g.set_page(form.page);
    g.set_category(f.category);
    set_text(g.get_decimals(), &f.decimals, |t| g.set_decimals(t));
    g.set_thousands(i32::from(f.thousands));
    g.set_negative(f.negative);
    g.set_symbol(f.symbol);
    g.set_kind(f.kind);
    set_text(g.get_code(), &f.code, |t| g.set_code(t));
    g.set_halign(f.halign);
    set_text(g.get_indent(), &f.indent, |t| g.set_indent(t));
    g.set_valign(f.valign);
    g.set_wrap(f.wrap);
    g.set_shrink(f.shrink);
    g.set_merge(f.merge);
    set_text(g.get_degrees(), &f.degrees, |t| g.set_degrees(t));
    g.set_stacked(f.stacked);
    g.set_can_merge(form.can_merge());
    let category = form.category();
    g.set_has_decimals(category.is_some_and(Category::has_decimals));
    g.set_has_thousands(category.is_some_and(Category::has_thousands));
    g.set_has_symbols(category.is_some_and(Category::has_symbols));
    g.set_has_negatives(category.is_some_and(|c| c.negative_styles() > 0));
    g.set_has_types(category.is_some_and(|c| c.has_types() || c == Category::Custom));
    g.set_is_custom(category == Some(Category::Custom));
    g.set_sample(form.sample().into());
    let hint = match category {
        None => strings.hint_mixed,
        Some(Category::General) => strings.hint_general,
        Some(Category::Text) => strings.hint_text,
        Some(Category::Custom) => strings.hint_custom,
        _ => "",
    };
    g.set_hint(hint.into());
    let strings_model = |rows: Vec<String>| {
        ModelRc::new(VecModel::from(
            rows.into_iter().map(SharedString::from).collect::<Vec<_>>(),
        ))
    };
    let negatives = form.negative_rows();
    g.set_negatives(strings_model(
        negatives.iter().map(|(text, _)| text.clone()).collect(),
    ));
    g.set_negative_red(ModelRc::new(VecModel::from(
        negatives.iter().map(|(_, red)| *red).collect::<Vec<_>>(),
    )));
    g.set_symbols(strings_model(form.symbol_rows()));
    g.set_types(strings_model(form.type_rows()));
}

/// Read what the user changed in the window's fields.
fn pull(ui: &AppWindow, form: &mut CellsForm) {
    let g = ui.global::<CellForm>();
    let f = &mut form.fields;
    f.decimals = g.get_decimals().to_string();
    f.thousands = g.get_thousands() == 1;
    f.negative = g.get_negative();
    f.symbol = g.get_symbol();
    f.kind = g.get_kind();
    f.code = g.get_code().to_string();
    f.halign = g.get_halign();
    f.indent = g.get_indent().to_string();
    f.valign = g.get_valign();
    f.wrap = g.get_wrap();
    f.shrink = g.get_shrink();
    f.merge = g.get_merge();
    f.degrees = g.get_degrees().to_string();
    f.stacked = g.get_stacked();
}

/// Change the form from the window's fields, then show it again.
fn with_form(ui: &AppWindow, shell: &Shell, change: impl FnOnce(&mut CellsForm)) {
    FORM.with(|cell| {
        let mut slot = cell.borrow_mut();
        let Some(form) = slot.as_mut() else {
            return;
        };
        pull(ui, form);
        change(form);
        ui.global::<CellForm>().set_problem(SharedString::new());
        push(ui, shell, form);
    });
}

/// Finish an operation on the workbook: what saving and the window show
/// follows, also when no cell changed (a size, a note, a merge).
fn finish(ui: &AppWindow, shell: &mut Shell, changes: Vec<aster_sheets::Change>) {
    if shell.sync_modified() {
        super::refresh_tabs(ui, shell);
    }
    super::after_sheet_change(ui, shell, changes);
}

/// Commit what is being typed in a cell; false when an input method is
/// composing, which is not interrupted.
fn settle(shell: &mut Shell) -> Option<Vec<aster_sheets::Change>> {
    let language = shell.language.tag();
    let tab = shell.active_sheet()?;
    if tab.view.is_composing() {
        return None;
    }
    Some(if tab.view.is_editing() {
        tab.commit(language)
    } else {
        Vec::new()
    })
}

/// Open the Format Cells dialog on the selection.
pub(crate) fn open_dialog(ui: &AppWindow, shell: &mut Shell, page: i32) {
    if ui.get_dialog_kind() != 0 || is_open() || shell.prompt.is_some() {
        return;
    }
    if !ui.get_can_save() {
        return;
    }
    let Some(changes) = settle(shell) else {
        return;
    };
    let language = shell.language.tag();
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    tab.recalc(&changes);
    let Some(mut form) = tab.cells_form(language) else {
        return;
    };
    form.page = page;
    shell.leave_active_document();
    ui.global::<CellForm>().set_problem(SharedString::new());
    push(ui, shell, &form);
    FORM.with(|slot| *slot.borrow_mut() = Some(form));
    ui.global::<CellForm>().set_open(true);
    super::present(ui, shell);
}

fn close(ui: &AppWindow) {
    FORM.with(|slot| *slot.borrow_mut() = None);
    ui.global::<CellForm>().set_open(false);
    ui.invoke_focus_document();
}

/// Return: apply, or say what is wrong and stay.
fn accept(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.cell_strings();
    let edit = FORM.with(|cell| {
        let mut slot = cell.borrow_mut();
        let form = slot.as_mut()?;
        pull(ui, form);
        Some((form.edit(), form.page))
    });
    let Some((edit, page)) = edit else {
        return;
    };
    match edit {
        Err(error) => {
            let (text, on) = match error {
                FormError::Decimals => (strings.err_decimals, 0),
                FormError::Code => (strings.err_code, 0),
                FormError::Indent => (strings.err_indent, 1),
                FormError::Degrees => (strings.err_degrees, 1),
            };
            ui.global::<CellForm>().set_problem(text.into());
            if on != page {
                FORM.with(|cell| {
                    if let Some(form) = cell.borrow_mut().as_mut() {
                        form.page = on;
                    }
                });
                ui.global::<CellForm>().set_page(on);
            }
        }
        Ok((patch, merge)) => {
            close(ui);
            let Some(tab) = shell.active_sheet() else {
                return;
            };
            let changes = tab.apply_cells_form(&patch, merge);
            finish(ui, shell, changes);
        }
    }
}

/// Everything the menus, the context menu and the keys ask of this area
/// (the numbers are the ones `CellForm.menu` is called with).
pub(crate) fn menu(ui: &AppWindow, shell: &mut Shell, action: i32) {
    match action {
        0 => open_dialog(ui, shell, 0),
        1 => run_command(ui, shell, Command::Currency),
        2 => run_command(ui, shell, Command::Percent),
        3 => run_command(ui, shell, Command::Comma),
        4 => run_command(ui, shell, Command::DecimalMore),
        5 => run_command(ui, shell, Command::DecimalLess),
        6 => size_prompt(ui, shell, SizeKind::ColumnWidth),
        7 => size_prompt(ui, shell, SizeKind::RowHeight),
        8 | 9 => autofit_selection(ui, shell, action == 8),
        10 => size_prompt(ui, shell, SizeKind::DefaultWidth),
        20 => clear(ui, shell, ClearKind::All),
        21 => clear(ui, shell, ClearKind::Formats),
        22 => clear(ui, shell, ClearKind::Contents),
        23 => clear(ui, shell, ClearKind::Comments),
        _ => {}
    }
}

/// A toolbar command, run as a click on its button would.
fn run_command(ui: &AppWindow, shell: &mut Shell, command: Command) {
    if ui.get_dialog_kind() != 0 || is_open() {
        return;
    }
    if shell.run(command) {
        super::refresh_toolbar(ui, shell);
        super::after_edit(ui, shell, true);
    }
}

fn clear(ui: &AppWindow, shell: &mut Shell, kind: ClearKind) {
    if ui.get_dialog_kind() != 0 || is_open() {
        return;
    }
    let Some(mut changes) = settle(shell) else {
        return;
    };
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    changes.extend(tab.clear(kind));
    finish(ui, shell, changes);
}

fn autofit_selection(ui: &AppWindow, shell: &mut Shell, columns: bool) {
    if ui.get_dialog_kind() != 0 || is_open() {
        return;
    }
    let Some(changes) = settle(shell) else {
        return;
    };
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    let (first, last) = tab.selected_lines(columns);
    match tab.autofit(columns, first, last) {
        Ok(_) => {}
        Err(SizeRefusal::TooMany) => {
            tab.refusal = None;
        }
    }
    finish(ui, shell, changes);
}

/// The one-line question for a width or a height.
fn size_prompt(ui: &AppWindow, shell: &mut Shell, kind: SizeKind) {
    if ui.get_dialog_kind() != 0 || is_open() || shell.prompt.is_some() {
        return;
    }
    let Some(changes) = settle(shell) else {
        return;
    };
    let strings = shell.language.cell_strings();
    let Some(id) = shell.tabs.active().map(|tab| tab.id) else {
        return;
    };
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    let current = match kind {
        SizeKind::ColumnWidth => tab.column_chars(tab.view.selected().col),
        SizeKind::RowHeight => tab.row_points(tab.view.selected().row),
        SizeKind::DefaultWidth => tab.default_width_chars(),
    };
    let (title, label) = match kind {
        SizeKind::ColumnWidth => (strings.title_column_width, strings.label_column_width),
        SizeKind::RowHeight => (strings.title_row_height, strings.label_row_height),
        SizeKind::DefaultWidth => (strings.title_default_width, strings.label_column_width),
    };
    tab.recalc(&changes);
    super::show_prompt(
        ui,
        shell,
        Prompt::CellSize(id, kind),
        title.to_owned(),
        label.to_owned(),
        shown_number(current),
    );
}

/// 8.43, 15, 12.5: two decimals at most, none that are zero.
fn shown_number(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// A number as typed, with a comma or a point for the decimals.
fn parse_number(text: &str) -> Option<f64> {
    let value: f64 = text.trim().replace(',', ".").parse().ok()?;
    value.is_finite().then_some(value)
}

/// The answer to a width or height question.
pub(crate) fn accept_size(
    ui: &AppWindow,
    shell: &mut Shell,
    id: aster_shell::tabs::TabId,
    kind: SizeKind,
) {
    let strings = shell.language.cell_strings();
    let typed = ui.get_prompt_text().to_string();
    let (max, wrong) = match kind {
        SizeKind::RowHeight => (MAX_ROW_POINTS, strings.err_height),
        _ => (MAX_COLUMN_CHARS, strings.err_width),
    };
    let Some(value) = parse_number(&typed).filter(|v| *v > 0.0 && *v <= max) else {
        ui.set_prompt_problem(wrong.into());
        return;
    };
    let Some(super::Content::Sheet(tab)) = shell.contents.get_mut(&id) else {
        super::hide_prompt(ui, shell);
        return;
    };
    let done = match kind {
        SizeKind::ColumnWidth => tab.set_selected_size(true, value),
        SizeKind::RowHeight => tab.set_selected_size(false, value),
        SizeKind::DefaultWidth => Ok(tab.set_default_width(value)),
    };
    match done {
        Err(SizeRefusal::TooMany) => ui.set_prompt_problem(strings.err_too_many.into()),
        Ok(_) => {
            super::hide_prompt(ui, shell);
            finish(ui, shell, Vec::new());
        }
    }
}

/// A key with the platform's command key held, on a workbook: Cmd+1 opens
/// the dialog, Cmd+Shift+5 is the percent style. Returns whether it was one.
pub(crate) fn shortcut(ui: &AppWindow, shell: &mut Shell, text: &str, shift: bool) -> bool {
    match (text, shift) {
        ("1", false) => open_dialog(ui, shell, 0),
        ("%", _) | ("5", true) => run_command(ui, shell, Command::Percent),
        _ => return false,
    }
    true
}

/// A double click at a point (physical pixels): on the edge of a column or
/// row header, fit it (or all the selected ones) to its cells.
pub(crate) fn double_click(ui: &AppWindow, shell: &mut Shell, x: f64, y: f64) -> bool {
    let Some(tab) = shell.active_sheet() else {
        return false;
    };
    if tab.view.is_editing() || is_open() {
        return false;
    }
    let Some(edge) = tab.view.resize_hit(x, y) else {
        return false;
    };
    let _ = tab.autofit_edge(edge);
    finish(ui, shell, Vec::new());
    true
}

/// The right click on a cell: Cut, Copy, Paste, Format Cells and Clear
/// Contents. A cell outside the selection becomes the selection first.
pub(crate) fn context_requested(ui: &AppWindow, shell: &mut Shell, x: f32, y: f32) {
    if ui.get_dialog_kind() != 0 || is_open() || shell.prompt.is_some() {
        return;
    }
    let scale = f64::from(ui.window().scale_factor());
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    if tab.view.is_editing() {
        return;
    }
    let Some(aster_surface::sheet_view::Hit::Cell(at)) =
        tab.view.hit(f64::from(x) * scale, f64::from(y) * scale)
    else {
        return;
    };
    if !tab.view.selection().contains(at) {
        tab.view.select(at);
    }
    super::after_sheet_change(ui, shell, Vec::new());
    let strings = shell.language.strings();
    let words = shell.language.cell_strings();
    let editable = ui.get_can_save();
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
        row(strings.menu_cut, 1, editable),
        row(strings.menu_copy, 2, true),
        row(strings.menu_paste, 3, editable),
        rule.clone(),
        row(words.menu_format_cells, 800, editable),
        row(words.clear_contents, 822, editable),
    ];
    rows.extend(super::sheet_clip_ui::context_rows(ui, shell));
    let form = ui.global::<ContextForm>();
    form.set_entries(ModelRc::new(VecModel::from(rows)));
    form.set_x(x);
    form.set_y(y);
    ui.invoke_show_context();
}

/// The statistics line of the selection for the status bar, or empty.
pub(crate) fn stats_text(shell: &mut Shell) -> String {
    let words = shell.language.cell_strings();
    let Some(tab) = shell.active_sheet() else {
        return String::new();
    };
    if tab.view.is_editing() {
        return String::new();
    }
    match tab.selection_stats() {
        Some(stats) => format!(
            "{}: {}  {}: {}  {}: {}",
            words.stat_average,
            stats.average,
            words.stat_count,
            stats.count,
            words.stat_sum,
            stats.sum
        ),
        None => String::new(),
    }
}

/// Wire the dialog's callbacks.
pub(crate) fn connect(ui: &AppWindow, shell: &std::rc::Rc<std::cell::RefCell<Shell>>) {
    let form = ui.global::<CellForm>();
    macro_rules! wire {
        ($on:ident, |$ui:ident, $shell:ident $(, $arg:ident)*| $body:block) => {{
            let shell = shell.clone();
            let weak = ui.as_weak();
            form.$on(move |$($arg),*| {
                let (Some($ui), Ok(mut $shell)) = (weak.upgrade(), shell.try_borrow_mut()) else {
                    return;
                };
                let $shell = &mut *$shell;
                $body
            });
        }};
    }
    wire!(on_page_chosen, |ui, shell, index| {
        with_form(&ui, shell, |form| form.page = index);
    });
    wire!(on_category_chosen, |ui, shell, index| {
        with_form(&ui, shell, |form| form.set_category(index));
    });
    wire!(on_kind_chosen, |ui, shell, index| {
        with_form(&ui, shell, |form| form.set_kind(index));
    });
    wire!(on_edited, |ui, shell| {
        with_form(&ui, shell, CellsForm::code_typed);
    });
    wire!(on_accept, |ui, shell| {
        accept(&ui, shell);
    });
    wire!(on_cancel, |ui, _shell| {
        close(&ui);
    });
    wire!(on_menu, |ui, shell, action| {
        menu(&ui, shell, action);
    });
}
