//! The dialogs of a Word document that are forms of fields: Paragraph, Font,
//! Borders and Shading, and Row Height and Column Width, and the table
//! commands of the Format menu that go with them (table alignment, even
//! columns and rows), and the formatting marks switch.
//!
//! What the fields hold and how they become what the view takes is in
//! `aster_shell::dialog_forms`; this module opens the dialogs on what the
//! view says, reads the fields back, and keeps a dialog open (saying which
//! field is wrong) until the form is taken.

use aster_shell::dialog_forms::{
    self, BordersForm, CropForm, CropProblem, FontForm, ParaForm, Problem, SizesForm,
};
use aster_shell::tabs::TabId;
use aster_shell::toolbar::PALETTE;
use aster_shell::writer_tab::{DocTab, mark_labels};
use aster_surface::doc_view::{Align, BorderLook, BorderScope, DocView};
use aster_writer::edit;
use slint::SharedString;

use super::writer_ui::{after_edit, after_move, sync_flags};
use super::{AppWindow, Shell, model};

/// What the Paragraph dialog was opened with.
pub(crate) struct ParaState {
    tab: TabId,
    shown: ParaForm,
}

/// What the Font dialog was opened with.
pub(crate) struct FontState {
    tab: TabId,
    shown: FontForm,
}

/// What the Borders and Shading dialog was opened with, and the cells it is
/// for.
pub(crate) struct BordersState {
    tab: TabId,
    scope: BorderScope,
    shown: BordersForm,
}

/// What the Row Height and Column Width dialog was opened with.
pub(crate) struct SizesState {
    tab: TabId,
    scope: BorderScope,
    shown: SizesForm,
}

fn text(value: &str) -> SharedString {
    value.into()
}

/// The words for `problem` in the interface language, for a dialog's line.
fn said(shell: &Shell, problem: Problem) -> SharedString {
    dialog_forms::message(shell.language.strings(), problem).into()
}

// --- Paragraph ---

/// Open the Paragraph dialog on the selected paragraphs: a value they do not
/// share starts blank (a box shows a dash), and only what the user sets is
/// applied. Not while an input method composes.
pub(crate) fn open_paragraph(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.doc(id) else {
        return;
    };
    if tab.view.is_composing() {
        return;
    }
    let shown = ParaForm::of(&tab.view.paragraph_format());
    ui.set_para_left(text(&shown.left));
    ui.set_para_right(text(&shown.right));
    ui.set_para_special(shown.special);
    ui.set_para_by(text(&shown.by));
    ui.set_para_before(text(&shown.before));
    ui.set_para_after(text(&shown.after));
    ui.set_para_line(shown.line);
    ui.set_para_line_value(text(&shown.line_value));
    ui.set_para_keep_next(shown.keep_next);
    ui.set_para_keep_lines(shown.keep_lines);
    ui.set_para_widow(shown.widow);
    ui.set_para_break(shown.page_break);
    ui.set_para_break_allowed(tab.view.active_story().is_body());
    ui.set_para_problem(SharedString::new());
    shell.doc_para = Some(ParaState { tab: id, shown });
    ui.set_para_open(true);
}

fn para_form(ui: &AppWindow) -> ParaForm {
    ParaForm {
        left: ui.get_para_left().to_string(),
        right: ui.get_para_right().to_string(),
        special: ui.get_para_special(),
        by: ui.get_para_by().to_string(),
        before: ui.get_para_before().to_string(),
        after: ui.get_para_after().to_string(),
        line: ui.get_para_line(),
        line_value: ui.get_para_line_value().to_string(),
        keep_next: ui.get_para_keep_next(),
        keep_lines: ui.get_para_keep_lines(),
        widow: ui.get_para_widow(),
        page_break: ui.get_para_break(),
    }
}

/// OK in the Paragraph dialog. A field that was changed must be a number
/// within the limits (otherwise the dialog stays open and names the field);
/// a field left as it was, or emptied, changes nothing. The changes together
/// are one step of undo.
pub(crate) fn accept_paragraph(ui: &AppWindow, shell: &mut Shell) {
    let Some(state) = shell.doc_para.as_ref() else {
        return;
    };
    let id = state.tab;
    let patch = match para_form(ui).to_patch(&state.shown) {
        Ok(patch) => patch,
        Err(problem) => return ui.set_para_problem(said(shell, problem)),
    };
    let Some(tab) = shell.doc(id) else {
        ui.set_para_open(false);
        shell.doc_para = None;
        return;
    };
    match tab.view.set_paragraph_format(patch) {
        Err(error) => {
            let problem = dialog_forms::paragraph_problem(error);
            ui.set_para_problem(said(shell, problem));
        }
        Ok(changed) => {
            ui.set_para_open(false);
            shell.doc_para = None;
            if changed {
                after_edit(ui, shell);
            }
            ui.invoke_focus_document();
        }
    }
}

/// The line spacing kind was chosen in the Paragraph dialog: the value field
/// is emptied for the named kinds and gets a start value for the others.
pub(crate) fn paragraph_line_picked(ui: &AppWindow, shell: &mut Shell, old: i32, new: i32) {
    let Some(state) = shell.doc_para.as_ref() else {
        return;
    };
    let typed = ui.get_para_line_value().to_string();
    ui.set_para_line_value(text(&dialog_forms::line_value_after_pick(
        &state.shown,
        old,
        new,
        &typed,
    )));
}

pub(crate) fn cancel_paragraph(ui: &AppWindow, shell: &mut Shell) {
    ui.set_para_open(false);
    shell.doc_para = None;
    ui.invoke_focus_document();
}

// --- Font ---

/// Open the Font dialog on the selected text (the text typed next at a
/// caret).
pub(crate) fn open_font(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.doc(id) else {
        return;
    };
    if tab.view.is_composing() {
        return;
    }
    let shown = FontForm::of(&tab.view.character_format());
    ui.set_font_sup(shown.superscript);
    ui.set_font_sub(shown.subscript);
    ui.set_font_small(shown.small_caps);
    ui.set_font_all(shown.all_caps);
    ui.set_font_double(shown.double_strike);
    ui.set_font_hidden(shown.hidden);
    ui.set_font_spacing(text(&shown.spacing));
    ui.set_font_raise(text(&shown.raise));
    ui.set_font_problem(SharedString::new());
    shell.doc_font = Some(FontState { tab: id, shown });
    ui.set_font_open(true);
}

fn font_form(ui: &AppWindow) -> FontForm {
    FontForm {
        superscript: ui.get_font_sup(),
        subscript: ui.get_font_sub(),
        small_caps: ui.get_font_small(),
        all_caps: ui.get_font_all(),
        double_strike: ui.get_font_double(),
        hidden: ui.get_font_hidden(),
        spacing: ui.get_font_spacing().to_string(),
        raise: ui.get_font_raise().to_string(),
    }
}

/// OK in the Font dialog: only what was changed is applied, one step of
/// undo.
pub(crate) fn accept_font(ui: &AppWindow, shell: &mut Shell) {
    let Some(state) = shell.doc_font.as_ref() else {
        return;
    };
    let id = state.tab;
    let patch = match font_form(ui).to_patch(&state.shown) {
        Ok(patch) => patch,
        Err(problem) => return ui.set_font_problem(said(shell, problem)),
    };
    let Some(tab) = shell.doc(id) else {
        ui.set_font_open(false);
        shell.doc_font = None;
        return;
    };
    match tab.view.set_character_format(patch) {
        Err(error) => {
            let problem = match error.0 {
                aster_surface::doc_view::CharacterField::Script => Problem::Script,
                aster_surface::doc_view::CharacterField::Spacing => Problem::Range(
                    dialog_forms::Label::Spacing,
                    -aster_surface::doc_view::MAX_CHAR_SPACING,
                    aster_surface::doc_view::MAX_CHAR_SPACING,
                    true,
                ),
                _ => Problem::Range(
                    dialog_forms::Label::Raise,
                    -aster_surface::doc_view::MAX_RAISE,
                    aster_surface::doc_view::MAX_RAISE,
                    true,
                ),
            };
            ui.set_font_problem(said(shell, problem));
        }
        Ok(changed) => {
            ui.set_font_open(false);
            shell.doc_font = None;
            if changed {
                after_edit(ui, shell);
            }
            ui.invoke_focus_document();
        }
    }
}

pub(crate) fn cancel_font(ui: &AppWindow, shell: &mut Shell) {
    ui.set_font_open(false);
    shell.doc_font = None;
    ui.invoke_focus_document();
}

// --- Whole table ---

/// What a table command acts on: the selected cells, or the whole table
/// when the selection is inside one cell.
fn selection_scope(view: &DocView) -> BorderScope {
    let one_cell = view.selection().is_none_or(|(from, to)| {
        match (
            edit::cell_at(view.document(), from),
            edit::cell_at(view.document(), to),
        ) {
            (Some(a), Some(b)) => a.table == b.table && a.row == b.row && a.cell == b.cell,
            _ => true,
        }
    });
    if one_cell {
        BorderScope::Table
    } else {
        BorderScope::Cells
    }
}

/// Whether the two distribute commands have two or more columns, and two or
/// more rows, to act on (in the scope the commands use), for the menu.
pub(crate) fn can_distribute(view: &DocView) -> (bool, bool) {
    let scope = selection_scope(view);
    (
        view.can_distribute_columns(scope),
        view.can_distribute_rows(scope),
    )
}

/// The Format menu's table commands that need no dialog: 100 to 102 put the
/// table left, in the middle or right, 103 and 104 make the columns and the
/// rows equal (the selected cells', the whole table's when the selection is
/// one cell).
pub(crate) fn table_command(ui: &AppWindow, shell: &mut Shell, code: i32) {
    let Some(tab) = shell.active_doc() else {
        return;
    };
    let scope = selection_scope(&tab.view);
    let done = match code {
        100 => tab.view.set_table_align(Align::Left),
        101 => tab.view.set_table_align(Align::Center),
        102 => tab.view.set_table_align(Align::Right),
        103 => tab.view.distribute_columns(scope),
        _ => tab.view.distribute_rows(scope),
    };
    if done {
        after_edit(ui, shell);
    }
    ui.invoke_focus_document();
}

// --- Borders and shading ---

pub(crate) fn palette_model() -> slint::ModelRc<slint::Color> {
    model(
        PALETTE
            .iter()
            .map(|c| slint::Color::from_rgb_u8(c[0], c[1], c[2]))
            .collect(),
    )
}

fn fill_borders(ui: &AppWindow, form: &BordersForm) {
    ui.set_bs_preset(form.preset);
    ui.set_bs_width(text(&form.width));
    ui.set_bs_color(text(&form.color));
    ui.set_bs_shading(form.shading);
    ui.set_bs_shading_color(text(&form.shading_color));
    ui.set_bs_problem(SharedString::new());
}

/// Open the Borders and Shading dialog for the selected cells, showing what
/// they have (a state they do not share starts with nothing chosen).
pub(crate) fn open_borders(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.doc(id) else {
        return;
    };
    if !tab.view.can_style_cells() {
        return;
    }
    let scope = BorderScope::Cells;
    let Some(look) = tab.view.cell_look_of(scope) else {
        return;
    };
    let shown = BordersForm::of(&look);
    fill_borders(ui, &shown);
    ui.set_bs_scope(0);
    ui.set_bs_palette(palette_model());
    shell.doc_borders = Some(BordersState {
        tab: id,
        scope,
        shown,
    });
    ui.set_bs_open(true);
}

/// "Selected cells" or "Whole table" chosen: the fields show what that
/// scope has now (what was typed is dropped).
pub(crate) fn borders_scope_chosen(ui: &AppWindow, shell: &mut Shell, index: i32) {
    let Some(state) = shell.doc_borders.as_ref() else {
        return;
    };
    let id = state.tab;
    let scope = if index == 1 {
        BorderScope::Table
    } else {
        BorderScope::Cells
    };
    let Some(look) = shell.doc(id).and_then(|tab| tab.view.cell_look_of(scope)) else {
        return;
    };
    let shown = BordersForm::of(&look);
    fill_borders(ui, &shown);
    ui.set_bs_scope(i32::from(scope == BorderScope::Table));
    if let Some(state) = shell.doc_borders.as_mut() {
        state.scope = scope;
        state.shown = shown;
    }
}

/// A swatch of the palette clicked: its colour goes in the line colour
/// (`target` 0) or the shading colour (1), and a shading colour chooses
/// "colour".
pub(crate) fn borders_swatch(ui: &AppWindow, shell: &mut Shell, target: i32, index: i32) {
    if shell.doc_borders.is_none() {
        return;
    }
    let Some(color) = usize::try_from(index).ok().and_then(|i| PALETTE.get(i)) else {
        return;
    };
    let hex = text(&dialog_forms::hex_text(*color));
    if target == 0 {
        ui.set_bs_color(hex);
    } else {
        ui.set_bs_shading_color(hex);
        ui.set_bs_shading(1);
    }
}

/// OK in the Borders and Shading dialog: the borders and the shading asked
/// for are made together, one step of undo.
pub(crate) fn accept_borders(ui: &AppWindow, shell: &mut Shell) {
    let Some(state) = shell.doc_borders.as_ref() else {
        return;
    };
    let (id, scope) = (state.tab, state.scope);
    let form = BordersForm {
        preset: ui.get_bs_preset(),
        width: ui.get_bs_width().to_string(),
        color: ui.get_bs_color().to_string(),
        shading: ui.get_bs_shading(),
        shading_color: ui.get_bs_shading_color().to_string(),
    };
    let change = match form.to_change(&state.shown) {
        Ok(change) => change,
        Err(problem) => return ui.set_bs_problem(said(shell, problem)),
    };
    ui.set_bs_open(false);
    shell.doc_borders = None;
    let changed = shell.doc(id).is_some_and(|tab| {
        tab.view.can_style_cells()
            && tab.view.edit_document(|document, selection| {
                let (from, to) = selection.ordered();
                let mut done = false;
                if let Some((preset, width, color)) = change.borders {
                    let look = BorderLook { width, color };
                    done |= edit::set_cell_borders(document, &from, &to, scope, preset, &look);
                }
                if let Some(fill) = change.shading {
                    done |= edit::set_shading(document, &from, &to, scope, fill);
                }
                done.then(|| selection.clone())
            })
    });
    if changed {
        after_edit(ui, shell);
    }
    ui.invoke_focus_document();
}

pub(crate) fn cancel_borders(ui: &AppWindow, shell: &mut Shell) {
    ui.set_bs_open(false);
    shell.doc_borders = None;
    ui.invoke_focus_document();
}

// --- Row height and column width ---

fn fill_sizes(ui: &AppWindow, form: &SizesForm) {
    ui.set_sz_column(text(&form.column));
    ui.set_sz_rule(form.rule);
    ui.set_sz_height(text(&form.height));
    ui.set_sz_problem(SharedString::new());
}

/// Open the Row Height and Column Width dialog for the selected cells.
pub(crate) fn open_sizes(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.doc(id) else {
        return;
    };
    if !tab.view.can_style_cells() {
        return;
    }
    let scope = BorderScope::Cells;
    let Some(sizes) = tab.view.cell_sizes(scope) else {
        return;
    };
    let shown = SizesForm::of(&sizes);
    fill_sizes(ui, &shown);
    ui.set_sz_scope(0);
    shell.doc_sizes = Some(SizesState {
        tab: id,
        scope,
        shown,
    });
    ui.set_sz_open(true);
}

pub(crate) fn sizes_scope_chosen(ui: &AppWindow, shell: &mut Shell, index: i32) {
    let Some(state) = shell.doc_sizes.as_ref() else {
        return;
    };
    let id = state.tab;
    let scope = if index == 1 {
        BorderScope::Table
    } else {
        BorderScope::Cells
    };
    let Some(sizes) = shell.doc(id).and_then(|tab| tab.view.cell_sizes(scope)) else {
        return;
    };
    let shown = SizesForm::of(&sizes);
    fill_sizes(ui, &shown);
    ui.set_sz_scope(i32::from(scope == BorderScope::Table));
    if let Some(state) = shell.doc_sizes.as_mut() {
        state.scope = scope;
        state.shown = shown;
    }
}

/// OK in the Row Height and Column Width dialog: only what was changed is
/// applied; the column width and the row height are two steps of undo when
/// both were changed.
pub(crate) fn accept_sizes(ui: &AppWindow, shell: &mut Shell) {
    let Some(state) = shell.doc_sizes.as_ref() else {
        return;
    };
    let (id, scope) = (state.tab, state.scope);
    let form = SizesForm {
        column: ui.get_sz_column().to_string(),
        rule: ui.get_sz_rule(),
        height: ui.get_sz_height().to_string(),
    };
    let change = match form.to_change(&state.shown) {
        Ok(change) => change,
        Err(problem) => return ui.set_sz_problem(said(shell, problem)),
    };
    ui.set_sz_open(false);
    shell.doc_sizes = None;
    // Width and height together are one step of undo.
    let changed = shell
        .doc(id)
        .is_some_and(|tab| tab.view.set_cell_sizes(scope, change.column, change.row));
    if changed {
        after_edit(ui, shell);
    }
    ui.invoke_focus_document();
}

pub(crate) fn cancel_sizes(ui: &AppWindow, shell: &mut Shell) {
    ui.set_sz_open(false);
    shell.doc_sizes = None;
    ui.invoke_focus_document();
}

// --- Crop Picture ---

/// The Crop Picture dialog is open for this tab.
pub(crate) struct CropState {
    tab: TabId,
}

/// Open the Crop Picture dialog on the selected picture's crop. Not unless a
/// picture is selected, and not while an input method composes.
pub(crate) fn open_crop(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.doc(id) else {
        return;
    };
    if tab.view.is_composing() {
        return;
    }
    let Some(crop) = tab.view.picture_crop() else {
        return;
    };
    let shown = CropForm::of(crop);
    ui.set_crop_left(text(&shown.left));
    ui.set_crop_top(text(&shown.top));
    ui.set_crop_right(text(&shown.right));
    ui.set_crop_bottom(text(&shown.bottom));
    ui.set_crop_problem(SharedString::new());
    shell.doc_crop = Some(CropState { tab: id });
    ui.set_crop_open(true);
}

/// OK in the Crop Picture dialog. A field that is not a number from 0 to 95
/// keeps the dialog open and is named, and so does a pair of opposite sides
/// that together cut off 95 percent or more; empty fields are 0. A crop that
/// is the one in place changes nothing. One step of undo.
pub(crate) fn accept_crop(ui: &AppWindow, shell: &mut Shell) {
    let Some(state) = shell.doc_crop.as_ref() else {
        return;
    };
    let id = state.tab;
    let form = CropForm {
        left: ui.get_crop_left().to_string(),
        top: ui.get_crop_top().to_string(),
        right: ui.get_crop_right().to_string(),
        bottom: ui.get_crop_bottom().to_string(),
    };
    let crop = match form.to_crop() {
        Ok(crop) => crop,
        Err(problem) => return ui.set_crop_problem(crop_said(shell, problem)),
    };
    let Some(tab) = shell.doc(id) else {
        ui.set_crop_open(false);
        shell.doc_crop = None;
        return;
    };
    let unchanged = tab.view.picture_crop() == Some(crop);
    if !unchanged && !tab.view.set_picture_crop(crop) {
        return ui.set_crop_problem(crop_said(shell, CropProblem::Refused));
    }
    ui.set_crop_open(false);
    shell.doc_crop = None;
    if !unchanged {
        after_edit(ui, shell);
    }
    ui.invoke_focus_document();
}

pub(crate) fn cancel_crop(ui: &AppWindow, shell: &mut Shell) {
    ui.set_crop_open(false);
    shell.doc_crop = None;
    ui.invoke_focus_document();
}

fn crop_said(shell: &Shell, problem: CropProblem) -> SharedString {
    dialog_forms::crop_message(shell.language.strings(), problem).into()
}

// --- Formatting marks ---

/// Show or hide formatting marks in every Word document, open now or opened
/// later (an application setting, kept for the session), with the words on
/// the dotted lines of breaks in the interface language.
pub(crate) fn set_marks(ui: &AppWindow, shell: &mut Shell, on: bool) {
    shell.show_marks = on;
    shell.save_settings();
    shell.apply_marks();
    sync_flags(ui, shell);
    after_move(ui, shell);
}

/// The Format menu's switch (code 67): the other way round.
pub(crate) fn toggle_marks(ui: &AppWindow, shell: &mut Shell) {
    let on = !shell.show_marks;
    // A Word document that is composing keeps its marks as they are until
    // the composition ends; the switch itself is not an edit.
    if shell
        .active_doc()
        .is_some_and(|tab| tab.view.is_composing())
    {
        return;
    }
    set_marks(ui, shell, on);
    ui.invoke_focus_document();
}

/// Tell a tab the application's marks setting, the words for its breaks and
/// the words its charts write.
pub(crate) fn apply_marks_to(tab: &mut DocTab, on: bool, strings: &aster_shell::i18n::Strings) {
    tab.view.set_mark_labels(mark_labels(strings));
    tab.set_chart_words(strings);
    tab.view.set_show_marks(on);
}
