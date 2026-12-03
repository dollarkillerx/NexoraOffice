//! Character styles, multilevel lists, table styles and the Define List
//! Levels dialog of a Word document, in the window: the Format menu's items
//! for them and what they say when the view refuses.
//!
//! The work is the view's (`aster_surface::doc_view`: `char_style.rs`,
//! `list_levels.rs`, `table_style.rs`). This module asks it what the menus
//! may offer, writes the check marks, carries the commands out, opens the
//! levels dialog and tells the user in their language what was refused. The
//! view refuses every command while an input method composes.
//!
//! Format codes: 202 no character style, 203 to 222 the character style at
//! that place of the submenu (at most [`SLOTS`]), 223 the Styles dialog on its
//! character styles, 224 to 228 a multilevel preset (the order of
//! `MultilevelPreset::ALL`), 229 a level deeper, 230 a level shallower, 231
//! the levels dialog, 232 the table's default style, 233 to 252 the table
//! style at that place of the submenu, 253 to 258 a look switch (header row,
//! total row, first column, last column, banded rows, banded columns).

use aster_shell::dialog_forms;
use aster_shell::i18n::{self, Strings};
use aster_shell::list_forms::{self, LevelForm};
use aster_shell::style_forms;
use aster_shell::tabs::TabId;
use aster_shell::writer_tab::{DocNotice, DocTab, shown_style_name};
use aster_surface::doc_view::{LevelDialog, MultilevelPreset};
use aster_writer::{Align, NumberFormat, Suffix};
use slint::{Model, ModelRc, SharedString};

use super::writer_ui::after_edit;
use super::{AppWindow, Shell, model, refresh_status};

/// The styles each submenu lists, at most.
pub(crate) const SLOTS: usize = 20;

/// The names for the slots of a submenu: shown in the interface language.
fn names(strings: &Strings, styles: &[(String, String)]) -> Vec<SharedString> {
    styles
        .iter()
        .take(SLOTS)
        .map(|(_, name)| SharedString::from(shown_style_name(strings, name.clone())))
        .collect()
}

/// Put `now` in the model `shown` is, unless it holds just that already (the
/// menu is rebuilt when the model changes).
fn put(
    shown: ModelRc<SharedString>,
    now: Vec<SharedString>,
    set: impl FnOnce(ModelRc<SharedString>),
) {
    let same = shown.row_count() == now.len()
        && now
            .iter()
            .enumerate()
            .all(|(i, name)| shown.row_data(i).as_ref() == Some(name));
    if !same {
        set(model(now));
    }
}

/// No text of the selection has a character style (a caret: the text it is in
/// has none). `DocView::character_style` is `None` for that and for different
/// styles alike, so this looks at the runs.
fn selection_has_no_character_style(view: &aster_surface::doc_view::DocView) -> bool {
    match view.selection() {
        None => true,
        Some((from, to)) => {
            let blocks = aster_writer::edit::fragment(view.document(), from, to);
            aster_writer::paragraphs_of(&blocks)
                .iter()
                .all(|(_, paragraph)| {
                    paragraph
                        .runs
                        .iter()
                        .all(|run| run.text.is_empty() || run.style.is_none())
                })
        }
    }
}

/// Tell the menus what the commands of this module may do.
pub(crate) fn sync(ui: &AppWindow, strings: &Strings, tab: &DocTab) {
    let view = &tab.view;
    let composing = view.is_composing();
    // Character styles.
    ui.set_doc_can_char_style(!composing && view.can_apply_character_style());
    let styles = if composing {
        Vec::new()
    } else {
        view.character_styles()
    };
    put(ui.get_doc_char_styles(), names(strings, &styles), |m| {
        ui.set_doc_char_styles(m)
    });
    ui.set_doc_char_more(styles.len() > SLOTS);
    let current = if composing {
        None
    } else {
        view.character_style()
    };
    ui.set_doc_char_style(match current {
        Some(id) => styles
            .iter()
            .take(SLOTS)
            .position(|(other, _)| *other == id)
            .map_or(-2, |i| i as i32),
        // The view says "none" for no style and for different ones; only
        // the first is marked.
        None if !composing && selection_has_no_character_style(view) => -1,
        None => -2,
    });
    // Multilevel lists.
    ui.set_doc_can_ml(!composing && view.can_edit_styles());
    ui.set_doc_can_level_in(view.can_change_list_level(1));
    ui.set_doc_can_level_out(view.can_change_list_level(-1));
    ui.set_doc_can_levels(!composing && view.list_levels().is_some());
    // Table styles.
    let can_table = view.can_style_table();
    ui.set_doc_can_table_style(can_table);
    let state = if can_table {
        view.table_style_state()
    } else {
        None
    };
    let styles = state.as_ref().map(|s| s.styles.clone()).unwrap_or_default();
    put(ui.get_doc_table_styles(), names(strings, &styles), |m| {
        ui.set_doc_table_styles(m)
    });
    ui.set_doc_table_style(match &state {
        None => -2,
        Some(state) => match &state.style {
            None => -1,
            Some(id) => styles
                .iter()
                .take(SLOTS)
                .position(|(other, _)| other == id)
                .map_or(-2, |i| i as i32),
        },
    });
    ui.set_doc_tl(state.as_ref().map_or(0, |s| list_forms::look_bits(&s.look)));
}

/// No Word document in front: nothing can be done.
pub(crate) fn clear(ui: &AppWindow) {
    ui.set_doc_can_char_style(false);
    ui.set_doc_char_styles(model(Vec::new()));
    ui.set_doc_char_more(false);
    ui.set_doc_char_style(-1);
    ui.set_doc_can_ml(false);
    ui.set_doc_can_level_in(false);
    ui.set_doc_can_level_out(false);
    ui.set_doc_can_levels(false);
    ui.set_doc_can_table_style(false);
    ui.set_doc_table_styles(model(Vec::new()));
    ui.set_doc_table_style(-2);
    ui.set_doc_tl(0);
}

/// The check marks the submenus are bound to.
pub(crate) fn sync_marks(ui: &AppWindow) {
    let v = ui.get_doc_char_style();
    ui.set_mark_cs_none(v == -1);
    ui.set_mark_cs_0(v == 0);
    ui.set_mark_cs_1(v == 1);
    ui.set_mark_cs_2(v == 2);
    ui.set_mark_cs_3(v == 3);
    ui.set_mark_cs_4(v == 4);
    ui.set_mark_cs_5(v == 5);
    ui.set_mark_cs_6(v == 6);
    ui.set_mark_cs_7(v == 7);
    ui.set_mark_cs_8(v == 8);
    ui.set_mark_cs_9(v == 9);
    ui.set_mark_cs_10(v == 10);
    ui.set_mark_cs_11(v == 11);
    ui.set_mark_cs_12(v == 12);
    ui.set_mark_cs_13(v == 13);
    ui.set_mark_cs_14(v == 14);
    ui.set_mark_cs_15(v == 15);
    ui.set_mark_cs_16(v == 16);
    ui.set_mark_cs_17(v == 17);
    ui.set_mark_cs_18(v == 18);
    ui.set_mark_cs_19(v == 19);
    let v = ui.get_doc_table_style();
    ui.set_mark_ts_none(v == -1);
    ui.set_mark_ts_0(v == 0);
    ui.set_mark_ts_1(v == 1);
    ui.set_mark_ts_2(v == 2);
    ui.set_mark_ts_3(v == 3);
    ui.set_mark_ts_4(v == 4);
    ui.set_mark_ts_5(v == 5);
    ui.set_mark_ts_6(v == 6);
    ui.set_mark_ts_7(v == 7);
    ui.set_mark_ts_8(v == 8);
    ui.set_mark_ts_9(v == 9);
    ui.set_mark_ts_10(v == 10);
    ui.set_mark_ts_11(v == 11);
    ui.set_mark_ts_12(v == 12);
    ui.set_mark_ts_13(v == 13);
    ui.set_mark_ts_14(v == 14);
    ui.set_mark_ts_15(v == 15);
    ui.set_mark_ts_16(v == 16);
    ui.set_mark_ts_17(v == 17);
    ui.set_mark_ts_18(v == 18);
    ui.set_mark_ts_19(v == 19);
    let bits = ui.get_doc_tl();
    ui.set_mark_tl_0(bits & 1 != 0);
    ui.set_mark_tl_1(bits & 2 != 0);
    ui.set_mark_tl_2(bits & 4 != 0);
    ui.set_mark_tl_3(bits & 8 != 0);
    ui.set_mark_tl_4(bits & 16 != 0);
    ui.set_mark_tl_5(bits & 32 != 0);
}

/// The Format menu's codes of this module (see the module's words). The view
/// refuses what does not apply (and while an input method composes); nothing
/// changes then, and what it refused for a reason the user can act on is said
/// in the status bar.
pub(crate) fn command(ui: &AppWindow, shell: &mut Shell, code: i32) {
    match code {
        223 => return super::writer_styles::open_styles(ui, shell, 1),
        231 => return open_levels(ui, shell),
        _ => {}
    }
    let strings = shell.language.strings();
    let Some(tab) = shell.active_doc() else {
        return;
    };
    let style_error = |error| style_forms::style_message(strings, error, "");
    let table_error = |error| list_forms::table_message(strings, error);
    let outcome: Result<bool, String> = match code {
        202 => tab.view.apply_character_style(None).map_err(style_error),
        203..=222 => match tab.view.character_styles().get((code - 203) as usize) {
            Some((id, _)) => tab
                .view
                .apply_character_style(Some(id))
                .map_err(style_error),
            None => Ok(false),
        },
        224..=228 => match MultilevelPreset::ALL.get((code - 224) as usize) {
            Some(preset) => tab
                .view
                .apply_multilevel_preset(*preset)
                .map_err(|error| list_forms::level_message(strings, error, 0)),
            None => Ok(false),
        },
        229 => Ok(tab.view.change_list_level(1)),
        230 => Ok(tab.view.change_list_level(-1)),
        232 => tab.view.set_table_style(None).map_err(table_error),
        233..=252 => match tab.view.table_styles().get((code - 233) as usize) {
            Some((id, _)) => tab.view.set_table_style(Some(id)).map_err(table_error),
            None => Ok(false),
        },
        253..=258 => match tab.view.table_style_state() {
            Some(state) => match list_forms::flip_look(&state.look, (code - 253) as u32) {
                Some(change) => tab.view.set_table_look(&change).map_err(table_error),
                None => Ok(false),
            },
            None => Ok(false),
        },
        _ => Ok(false),
    };
    match outcome {
        Ok(true) => after_edit(ui, shell),
        Ok(false) => {}
        Err(words) => {
            if let Some(tab) = shell.active_doc() {
                tab.notice = Some(DocNotice::Refused(words));
            }
            refresh_status(ui, shell);
        }
    }
    ui.invoke_focus_document();
}

// --- The Define List Levels dialog ---

/// What the levels dialog was opened with, and what it shows.
pub(crate) struct LevelsState {
    tab: TabId,
    /// The level whose fields are shown, 0 to 8.
    selected: usize,
    /// What the fields showed when the level was loaded.
    shown: LevelForm,
    /// The number style as the dialog has it now.
    format: NumberFormat,
    /// The styles behind the rows of the style list.
    formats: Vec<NumberFormat>,
}

fn text(value: &str) -> SharedString {
    value.into()
}

/// A row of the list of levels: the level and what its first item shows.
fn level_row(level: &LevelDialog) -> String {
    format!("{}    {}", u32::from(level.level) + 1, level.sample)
}

/// Open the dialog on the list at the caret, on its first level. Not where
/// the caret is in no list item, and not while an input method composes.
pub(crate) fn open_levels(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.doc(id) else {
        return;
    };
    if tab.view.is_composing() || tab.view.list_levels().is_none() {
        return;
    }
    // The dialog opens on the level of the item the caret is in.
    let level = tab
        .view
        .caret()
        .and_then(|at| tab.view.document().paragraph(&at.path))
        .and_then(|paragraph| paragraph.props.list)
        .map_or(0, |list| usize::from(list.level).min(8));
    shell.doc_levels = Some(LevelsState {
        tab: id,
        selected: level,
        shown: LevelForm::of(&LevelDialog {
            level: 0,
            format: NumberFormat::Decimal,
            text: String::new(),
            start: 1,
            restart_after_higher: true,
            align: Align::Left,
            number_position: 0.0,
            text_indent: 0.0,
            suffix: Suffix::Tab,
            linked_style: None,
            sample: String::new(),
        }),
        format: NumberFormat::Decimal,
        formats: Vec::new(),
    });
    ui.set_ll_problem(SharedString::new());
    ui.set_ll_info(SharedString::new());
    load_level(ui, shell, level);
    ui.set_ll_open(true);
}

/// Show level `index` (0 to 8) in the fields, and the list of levels made
/// again from the document. Edits not applied are lost.
fn load_level(ui: &AppWindow, shell: &mut Shell, index: usize) {
    let strings = shell.language.strings();
    let Some(id) = shell.doc_levels.as_ref().map(|state| state.tab) else {
        return;
    };
    let Some(tab) = shell.doc(id) else {
        return;
    };
    let Some(levels) = tab.view.list_levels() else {
        // The caret left the list: nothing to edit.
        level_close(ui, shell);
        return;
    };
    let Some(level) = levels.get(index) else {
        return;
    };
    let form = LevelForm::of(level);
    let formats = list_forms::format_rows(&level.format);
    ui.set_ll_rows(model(levels.iter().map(|l| text(&level_row(l))).collect()));
    ui.set_ll_selected(index as i32);
    ui.set_ll_format_name(text(&list_forms::format_name(strings, &level.format)));
    ui.set_ll_format_open(false);
    ui.set_ll_format_rows(model(
        formats
            .iter()
            .map(|f| text(&list_forms::format_name(strings, f)))
            .collect(),
    ));
    ui.set_ll_pattern(text(&form.pattern));
    ui.set_ll_start(text(&form.start));
    ui.set_ll_restart(form.restart);
    ui.set_ll_align(form.align);
    ui.set_ll_position(text(&form.position));
    ui.set_ll_indent(text(&form.indent));
    ui.set_ll_follow(form.follow);
    if let Some(state) = shell.doc_levels.as_mut() {
        state.selected = index;
        state.format = level.format.clone();
        state.formats = formats;
        state.shown = form;
    }
}

/// A level of the list was clicked: its fields are shown (edits not applied
/// are lost).
pub(crate) fn level_row_chosen(ui: &AppWindow, shell: &mut Shell, index: i32) {
    let Some(index) = usize::try_from(index).ok().filter(|i| *i < 9) else {
        return;
    };
    if shell.doc_levels.is_none() {
        return;
    }
    ui.set_ll_problem(SharedString::new());
    ui.set_ll_info(SharedString::new());
    load_level(ui, shell, index);
}

/// The number style button: the list of styles opens, or closes again.
pub(crate) fn level_format_toggle(ui: &AppWindow) {
    ui.set_ll_format_open(!ui.get_ll_format_open());
}

/// A number style of the list was chosen. Nothing is sent until Apply.
pub(crate) fn level_format_chosen(ui: &AppWindow, shell: &mut Shell, index: i32) {
    let strings = shell.language.strings();
    let Some(state) = shell.doc_levels.as_mut() else {
        return;
    };
    let Some(format) = usize::try_from(index)
        .ok()
        .and_then(|i| state.formats.get(i))
        .cloned()
    else {
        return;
    };
    ui.set_ll_format_name(text(&list_forms::format_name(strings, &format)));
    ui.set_ll_format_open(false);
    state.format = format;
}

/// Apply: what was changed in the fields goes to the level, and to every list
/// of the same definition. A field that is wrong keeps the dialog as it is
/// and is named. One step of undo.
pub(crate) fn level_apply(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(state) = shell.doc_levels.as_ref() else {
        return;
    };
    let (id, selected) = (state.tab, state.selected);
    let form = LevelForm {
        format: state.format.clone(),
        pattern: ui.get_ll_pattern().to_string(),
        start: ui.get_ll_start().to_string(),
        restart: ui.get_ll_restart(),
        align: ui.get_ll_align(),
        position: ui.get_ll_position().to_string(),
        indent: ui.get_ll_indent().to_string(),
        follow: ui.get_ll_follow(),
    };
    let problem = |ui: &AppWindow, words: String| {
        ui.set_ll_info(SharedString::new());
        ui.set_ll_problem(text(&words));
    };
    let change = match form.to_change(&state.shown) {
        Ok(change) => change,
        Err(error) => {
            return problem(ui, dialog_forms::message(strings, error));
        }
    };
    let Some(tab) = shell.doc(id) else {
        return;
    };
    match tab.view.set_list_level(selected as u8, &change) {
        Err(error) => problem(
            ui,
            list_forms::level_message(strings, error, selected as u8),
        ),
        Ok(changed) => {
            ui.set_ll_problem(SharedString::new());
            ui.set_ll_info(if changed {
                text(&i18n::fill(
                    strings.ll_applied,
                    "level",
                    &(selected + 1).to_string(),
                ))
            } else {
                text(strings.style_unchanged)
            });
            if changed {
                after_edit(ui, shell);
                load_level(ui, shell, selected);
            }
        }
    }
}

/// OK: what was typed is applied, and the dialog closes unless the entries
/// were refused (then the reason is on its line).
pub(crate) fn level_ok(ui: &AppWindow, shell: &mut Shell) {
    level_apply(ui, shell);
    if ui.get_ll_problem().is_empty() {
        level_close(ui, shell);
    }
}

/// Cancel, Escape, and OK once it has applied: the dialog closes; edits not
/// applied are lost.
pub(crate) fn level_close(ui: &AppWindow, shell: &mut Shell) {
    ui.set_ll_open(false);
    shell.doc_levels = None;
    ui.invoke_focus_document();
}
