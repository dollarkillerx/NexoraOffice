//! Styles, bullets and numbering, tab stops and clearing formatting of a
//! Word document, in the window: the Format menu's items for them, the
//! Styles and Tabs dialogs, and the question that sets a numbering value.
//!
//! The work is the view's (`aster_surface::doc_view`, its `style_list.rs`).
//! This module asks it what the menu may offer, opens the dialogs on what it
//! says, carries the commands out and tells the user, in their language, what
//! was refused. A style change is one step of undo and not a tracked change;
//! lists, tab stops and clearing formatting are tracked while tracking is on.
//! The view refuses every one of them while an input method composes.

use aster_shell::dialog_forms::{self, ParaForm};
use aster_shell::i18n::{self, Strings};
use aster_shell::page_form::points_text;
use aster_shell::style_forms::{
    self, StyleForm, TAB_ALIGNS, TAB_LEADERS, check_stops, default_tab_of, put_stop, tab_message,
    tab_row, tab_stop_of,
};
use aster_shell::tabs::TabId;
use aster_shell::toolbar::Command;
use aster_shell::writer_tab::{DocTab, shown_style_name};
use aster_surface::doc_view::{ListKind, StyleError, TabStopDialog};
use slint::SharedString;

use super::writer_ui::after_edit;
use super::{AppWindow, Prompt, Shell, hide_prompt, model, show_prompt};

/// The numbering values a list item may be set to.
const MIN_NUMBER: u32 = 1;
const MAX_NUMBER: u32 = aster_writer::edit::list::MAX_NUMBER;

/// Tell the menu what the commands of this module may do.
pub(crate) fn sync(ui: &AppWindow, tab: &DocTab) {
    let view = &tab.view;
    let composing = view.is_composing();
    let kind = if composing { None } else { view.list_kind() };
    ui.set_doc_list_kind(
        kind.and_then(|kind| ListKind::ALL.iter().position(|other| *other == kind))
            .map_or(-1, |index| index as i32),
    );
    // The list can be taken off where every paragraph is an item of a
    // bulleted list, or every one an item of a numbered one.
    let look = tab.look();
    ui.set_doc_can_list_off(!composing && (look.bullets || look.numbering));
    let state = view.numbering_state();
    ui.set_doc_can_restart(state.can_restart);
    ui.set_doc_can_continue(state.can_continue);
    ui.set_doc_can_set_value(state.can_set_value);
    ui.set_doc_can_styles(view.can_edit_styles());
}

/// No Word document in front: nothing can be done.
pub(crate) fn clear(ui: &AppWindow) {
    ui.set_doc_list_kind(-1);
    ui.set_doc_can_list_off(false);
    ui.set_doc_can_restart(false);
    ui.set_doc_can_continue(false);
    ui.set_doc_can_set_value(false);
    ui.set_doc_can_styles(false);
}

/// The check marks the list kind items are bound to.
pub(crate) fn sync_marks(ui: &AppWindow) {
    let kind = ui.get_doc_list_kind();
    ui.set_mark_list_0(kind == 0);
    ui.set_mark_list_1(kind == 1);
    ui.set_mark_list_2(kind == 2);
    ui.set_mark_list_3(kind == 3);
    ui.set_mark_list_4(kind == 4);
    ui.set_mark_list_5(kind == 5);
    ui.set_mark_list_6(kind == 6);
    ui.set_mark_list_7(kind == 7);
    ui.set_mark_list_8(kind == 8);
    ui.set_mark_list_9(kind == 9);
    ui.set_mark_list_10(kind == 10);
    ui.set_mark_list_11(kind == 11);
    ui.set_mark_list_12(kind == 12);
    ui.set_mark_list_13(kind == 13);
}

/// The Format menu's codes: 123 the Styles dialog, 124 the Tabs dialog, 125
/// clear formatting, 126 take the list off, 127 restart numbering, 128
/// continue it, 129 set the value of the item, 130 to 143 a list of the kind
/// at that place of `ListKind::ALL`. The view refuses what does not apply
/// (and while an input method composes); nothing changes then.
pub(crate) fn command(ui: &AppWindow, shell: &mut Shell, code: i32) {
    match code {
        123 => return open_styles(ui, shell, 0),
        124 => return open_tabs(ui, shell),
        129 => return ask_number(ui, shell),
        _ => {}
    }
    let Some(tab) = shell.active_doc() else {
        return;
    };
    let done = match code {
        125 => tab.view.clear_formatting(),
        126 => {
            let look = tab.look();
            if look.bullets {
                tab.run(Command::BulletList)
            } else if look.numbering {
                tab.run(Command::NumberedList)
            } else {
                false
            }
        }
        127 => tab.view.restart_numbering(),
        128 => tab.view.continue_numbering(),
        130..=143 => ListKind::ALL
            .get((code - 130) as usize)
            .is_some_and(|kind| tab.view.set_list_kind(*kind)),
        _ => false,
    };
    if done {
        after_edit(ui, shell);
    }
    ui.invoke_focus_document();
}

// --- Setting a number ---

/// Ask for the number the item at the caret gets.
fn ask_number(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.doc(id) else {
        return;
    };
    let state = tab.view.numbering_state();
    if !state.can_set_value {
        return;
    }
    let label = i18n::fill(
        &i18n::fill(strings.numval_label, "min", &MIN_NUMBER.to_string()),
        "max",
        &MAX_NUMBER.to_string(),
    );
    show_prompt(
        ui,
        shell,
        Prompt::DocNumber(id),
        strings.numval_title.to_owned(),
        label,
        state.number.unwrap_or(MIN_NUMBER).to_string(),
    );
}

/// The number as typed: a whole number from 1 to 32767.
pub(crate) fn number_of(text: &str) -> Option<u32> {
    text.trim()
        .parse::<u32>()
        .ok()
        .filter(|n| (MIN_NUMBER..=MAX_NUMBER).contains(n))
}

/// OK in the question: the item gets the number and those after it count on
/// from it. A text that is not a whole number from 1 to 32767 keeps the
/// question open and says so.
pub(crate) fn accept_number(ui: &AppWindow, shell: &mut Shell, id: TabId) {
    let strings = shell.language.strings();
    let Some(n) = number_of(ui.get_prompt_text().as_str()) else {
        let text = i18n::fill(
            &i18n::fill(strings.numval_invalid, "min", &MIN_NUMBER.to_string()),
            "max",
            &MAX_NUMBER.to_string(),
        );
        ui.set_prompt_problem(text.into());
        return;
    };
    hide_prompt(ui, shell);
    if shell.tabs.active_id() != Some(id) {
        return;
    }
    if shell
        .doc(id)
        .is_some_and(|tab| tab.view.set_number_value(n))
    {
        after_edit(ui, shell);
    }
    ui.invoke_focus_document();
}

// --- The Styles dialog ---

/// The two lists the Styles dialog switches between.
const PARAGRAPH: i32 = 0;
const CHARACTER: i32 = 1;

/// What the Styles dialog was opened with, and what it shows.
pub(crate) struct StylesState {
    tab: TabId,
    /// The list shown: [`PARAGRAPH`] or [`CHARACTER`] styles.
    kind: i32,
    /// The ids of the rows of the list.
    ids: Vec<String>,
    /// The row marked: the style being edited, or in the new style form the
    /// one the new style is based on.
    selected: usize,
    /// What the fields showed when the style was loaded.
    shown: StyleForm,
    /// The style of the next paragraph as the dialog has it now.
    next: Option<String>,
    /// The style this one is based on as the dialog has it now (in the new
    /// style form: the style the new one is based on).
    based: Option<String>,
    /// What it was when the style was loaded.
    shown_based: Option<String>,
    /// The styles behind the rows of the "based on" list; row 0 is none.
    choices: Vec<Option<String>>,
    /// Making a new style.
    making: bool,
    /// A click on the list chooses the style of the next paragraph.
    picking: bool,
}

fn text(value: &str) -> SharedString {
    value.into()
}

/// The words for a style id: its name in the interface language, or the
/// default's words for none.
fn style_words(strings: &Strings, tab: &mut DocTab, id: Option<&str>) -> String {
    match id.and_then(|id| tab.view.style_name(id)) {
        Some(name) => shown_style_name(strings, name),
        None => strings.style_default_base.to_owned(),
    }
}

/// The rows of the list of `kind`, and the ids behind them.
fn style_rows(strings: &Strings, tab: &DocTab, kind: i32) -> (Vec<String>, Vec<String>) {
    let styles = if kind == CHARACTER {
        tab.view.character_styles()
    } else {
        tab.view.paragraph_styles()
    };
    styles
        .into_iter()
        .map(|(id, name)| (id, shown_style_name(strings, name)))
        .unzip()
}

/// The style being edited, or in the new style form the one marked.
fn current_style(state: &StylesState) -> Option<String> {
    state.ids.get(state.selected).cloned()
}

/// Open the Styles dialog on the style of the paragraph at the caret (the
/// character styles when `kind` is [`CHARACTER`]: then on the style of the
/// text at the caret, or the new style form when the document has none). Not
/// while an input method composes.
pub(crate) fn open_styles(ui: &AppWindow, shell: &mut Shell, kind: i32) {
    let strings = shell.language.strings();
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.doc(id) else {
        return;
    };
    if !tab.view.can_edit_styles() {
        return;
    }
    let kind = if kind == CHARACTER {
        CHARACTER
    } else {
        PARAGRAPH
    };
    let (ids, names) = style_rows(strings, tab, kind);
    if ids.is_empty() && kind == PARAGRAPH {
        return;
    }
    let at_caret = if kind == CHARACTER {
        tab.view
            .character_style()
            .and_then(|style| ids.iter().position(|id| *id == style))
            .unwrap_or(0)
    } else {
        tab.view
            .format_state()
            .style
            .map(|style| {
                if style.is_empty() {
                    tab.view.default_style_id()
                } else {
                    style
                }
            })
            .and_then(|style| ids.iter().position(|id| *id == style))
            .unwrap_or(0)
    };
    let empty = ids.is_empty();
    ui.set_sty_rows(model(names.into_iter().map(SharedString::from).collect()));
    ui.set_sty_kind(kind);
    ui.set_sty_mode(0);
    ui.set_sty_pick(false);
    ui.set_sty_based_open(false);
    ui.set_sty_new_name(SharedString::new());
    ui.set_sty_from_caret(1);
    clear_messages(ui);
    shell.doc_styles = Some(StylesState {
        tab: id,
        kind,
        ids,
        selected: at_caret,
        shown: StyleForm::default(),
        next: None,
        based: None,
        shown_based: None,
        choices: Vec::new(),
        making: false,
        picking: false,
    });
    if empty {
        // No character style yet: the form for a new one.
        style_new(ui, shell);
    } else {
        load_style(ui, shell, at_caret);
    }
    ui.set_sty_open(true);
}

fn clear_messages(ui: &AppWindow) {
    ui.set_sty_problem(SharedString::new());
    ui.set_sty_name_problem(SharedString::new());
    ui.set_sty_info(SharedString::new());
}

/// Rows for the "based on" list: none, then `ids` (names in the interface
/// language).
fn set_based_rows(
    ui: &AppWindow,
    shell: &mut Shell,
    choices: Vec<(String, String)>,
) -> Vec<Option<String>> {
    let strings = shell.language.strings();
    let mut rows = vec![SharedString::from(strings.style_none_choice)];
    let mut ids = vec![None];
    for (id, name) in choices {
        rows.push(text(&shown_style_name(strings, name)));
        ids.push(Some(id));
    }
    ui.set_sty_based_rows(model(rows));
    ids
}

/// Show the style at row `index` in the fields. Edits not applied are lost.
fn load_style(ui: &AppWindow, shell: &mut Shell, index: usize) {
    let strings = shell.language.strings();
    let Some(state) = shell.doc_styles.as_ref() else {
        return;
    };
    let (id, kind, style_id) = (state.tab, state.kind, state.ids.get(index).cloned());
    let Some(style_id) = style_id else {
        return;
    };
    let Some(tab) = shell.doc(id) else {
        return;
    };
    // The style as the view says it: its name, parent, the parents it may
    // have, the fields, and for a character style the paragraph style it is
    // linked to.
    let (name, based_on, choices, form, linked) = if kind == CHARACTER {
        let Some(style) = tab.view.character_style_format(&style_id) else {
            ui.set_sty_problem(text(&style_forms::style_message(
                strings,
                StyleError::UnknownStyle,
                "",
            )));
            return;
        };
        let linked = style
            .linked
            .as_ref()
            .map(|(_, name)| {
                i18n::fill(
                    strings.style_linked,
                    "name",
                    &shown_style_name(strings, name.clone()),
                )
            })
            .unwrap_or_default();
        let form = StyleForm::of_char(&style);
        (
            style.name,
            style.based_on,
            style.based_on_choices,
            form,
            linked,
        )
    } else {
        let Some(style) = tab.view.style_format(&style_id) else {
            ui.set_sty_problem(text(&style_forms::style_message(
                strings,
                StyleError::UnknownStyle,
                "",
            )));
            return;
        };
        let form = StyleForm::of(&style);
        (
            style.name,
            style.based_on,
            style.based_on_choices,
            form,
            String::new(),
        )
    };
    let based_words = style_words(strings, tab, based_on.as_deref());
    let next_name = match form.next.as_deref() {
        Some(next) => style_words(strings, tab, Some(next)),
        None => strings.style_same.to_owned(),
    };
    let choice_ids = set_based_rows(ui, shell, choices);
    ui.set_sty_selected(index as i32);
    ui.set_sty_name(text(&shown_style_name(strings, name)));
    ui.set_sty_based_on(text(&based_words));
    ui.set_sty_based_open(false);
    ui.set_sty_linked(text(&linked));
    ui.set_sty_next_name(text(&next_name));
    ui.set_sty_font(text(&form.font));
    ui.set_sty_east_font(text(&form.east_asian_font));
    ui.set_sty_size(text(&form.size));
    ui.set_sty_bold(form.bold);
    ui.set_sty_italic(form.italic);
    ui.set_sty_underline(form.underline);
    ui.set_sty_strike(form.strike);
    ui.set_sty_highlight(text(&form.highlight));
    ui.set_sty_color(text(&form.color));
    ui.set_sty_align(form.align);
    ui.set_sty_left(text(&form.para.left));
    ui.set_sty_right(text(&form.para.right));
    ui.set_sty_special(form.para.special);
    ui.set_sty_by(text(&form.para.by));
    ui.set_sty_before(text(&form.para.before));
    ui.set_sty_after(text(&form.para.after));
    ui.set_sty_line(form.para.line);
    ui.set_sty_line_value(text(&form.para.line_value));
    ui.set_sty_keep_next(form.para.keep_next);
    ui.set_sty_page_break(form.para.page_break);
    if let Some(state) = shell.doc_styles.as_mut() {
        state.selected = index;
        state.next = form.next.clone();
        state.shown = form;
        state.based = based_on.clone();
        state.shown_based = based_on;
        state.choices = choice_ids;
        state.picking = false;
    }
    ui.set_sty_pick(false);
}

/// The fields as the dialog holds them now.
fn style_form(ui: &AppWindow, state: &StylesState) -> StyleForm {
    StyleForm {
        font: ui.get_sty_font().to_string(),
        east_asian_font: ui.get_sty_east_font().to_string(),
        size: ui.get_sty_size().to_string(),
        bold: ui.get_sty_bold(),
        italic: ui.get_sty_italic(),
        underline: ui.get_sty_underline(),
        strike: ui.get_sty_strike(),
        highlight: ui.get_sty_highlight().to_string(),
        color: ui.get_sty_color().to_string(),
        align: ui.get_sty_align(),
        para: ParaForm {
            left: ui.get_sty_left().to_string(),
            right: ui.get_sty_right().to_string(),
            special: ui.get_sty_special(),
            by: ui.get_sty_by().to_string(),
            before: ui.get_sty_before().to_string(),
            after: ui.get_sty_after().to_string(),
            line: ui.get_sty_line(),
            line_value: ui.get_sty_line_value().to_string(),
            keep_next: ui.get_sty_keep_next(),
            keep_lines: state.shown.para.keep_lines,
            widow: state.shown.para.widow,
            page_break: ui.get_sty_page_break(),
        },
        next: state.next.clone(),
    }
}

/// The toolbar's list of styles, the outline and the menus show what a style
/// change did.
fn after_style_edit(ui: &AppWindow, shell: &mut Shell) {
    if let Some(tab) = shell.active_doc() {
        // The toolbar lists the styles: have it made again.
        tab.shown_look = None;
    }
    after_edit(ui, shell);
}

/// The list made again from the document, `select` marked.
fn reload_rows(ui: &AppWindow, shell: &mut Shell, select: Option<&str>) {
    let strings = shell.language.strings();
    let Some((id, kind)) = shell.doc_styles.as_ref().map(|s| (s.tab, s.kind)) else {
        return;
    };
    let Some(tab) = shell.doc(id) else {
        return;
    };
    let (ids, names) = style_rows(strings, tab, kind);
    ui.set_sty_rows(model(names.into_iter().map(SharedString::from).collect()));
    if let Some(state) = shell.doc_styles.as_mut() {
        let at = select
            .and_then(|select| ids.iter().position(|id| id == select))
            .unwrap_or_else(|| state.selected.min(ids.len().saturating_sub(1)));
        state.ids = ids;
        state.selected = at;
    }
}

/// The tab above the list: paragraph styles (0) or character styles (1).
/// Edits not applied are lost, and a new style form being filled is left.
pub(crate) fn style_kind_chosen(ui: &AppWindow, shell: &mut Shell, kind: i32) {
    let strings = shell.language.strings();
    let Some(state) = shell.doc_styles.as_ref() else {
        return;
    };
    let kind = if kind == CHARACTER {
        CHARACTER
    } else {
        PARAGRAPH
    };
    if state.kind == kind {
        return;
    }
    let id = state.tab;
    let Some(tab) = shell.doc(id) else {
        return;
    };
    let (ids, names) = style_rows(strings, tab, kind);
    let at = if kind == CHARACTER {
        tab.view
            .character_style()
            .and_then(|style| ids.iter().position(|id| *id == style))
    } else {
        None
    }
    .unwrap_or(0);
    let empty = ids.is_empty();
    ui.set_sty_rows(model(names.into_iter().map(SharedString::from).collect()));
    ui.set_sty_kind(kind);
    ui.set_sty_mode(0);
    ui.set_sty_pick(false);
    ui.set_sty_based_open(false);
    clear_messages(ui);
    if let Some(state) = shell.doc_styles.as_mut() {
        state.kind = kind;
        state.ids = ids;
        state.selected = at;
        state.making = false;
        state.picking = false;
    }
    if empty {
        style_new(ui, shell);
    } else {
        load_style(ui, shell, at);
    }
}

/// A row of the list was clicked: in the new style form it is the style to
/// base the new one on; while the style of the next paragraph is being
/// picked, that style; otherwise the style whose fields are shown.
pub(crate) fn style_row_chosen(ui: &AppWindow, shell: &mut Shell, index: i32) {
    let strings = shell.language.strings();
    let Some(state) = shell.doc_styles.as_ref() else {
        return;
    };
    let Some(index) = usize::try_from(index).ok().filter(|i| *i < state.ids.len()) else {
        return;
    };
    if state.making {
        let chosen = state.ids[index].clone();
        let tab = state.tab;
        let name = shell
            .doc(tab)
            .map(|tab| style_words(strings, tab, Some(&chosen)))
            .unwrap_or_default();
        if let Some(state) = shell.doc_styles.as_mut() {
            state.selected = index;
            state.based = Some(chosen);
        }
        ui.set_sty_selected(index as i32);
        ui.set_sty_based_on(text(&name));
        ui.set_sty_based_open(false);
        return;
    }
    if state.picking {
        let chosen = state.ids[index].clone();
        // The style itself is the same as none.
        let next = (index != state.selected).then_some(chosen.clone());
        let tab = state.tab;
        let words = match &next {
            Some(id) => shell
                .doc(tab)
                .map(|tab| style_words(strings, tab, Some(id)))
                .unwrap_or_default(),
            None => strings.style_same.to_owned(),
        };
        if let Some(state) = shell.doc_styles.as_mut() {
            state.next = next;
            state.picking = false;
        }
        ui.set_sty_pick(false);
        ui.set_sty_next_name(text(&words));
        return;
    }
    clear_messages(ui);
    load_style(ui, shell, index);
}

/// The "based on" button: the list of the styles it may be based on opens,
/// or closes again.
pub(crate) fn style_based_toggle(ui: &AppWindow) {
    ui.set_sty_based_open(!ui.get_sty_based_open());
}

/// A style of the "based on" list was chosen (row 0 is none). Nothing is sent
/// until Apply (or, in the new style form, Create).
pub(crate) fn style_based_chosen(ui: &AppWindow, shell: &mut Shell, index: i32) {
    let strings = shell.language.strings();
    let Some(state) = shell.doc_styles.as_ref() else {
        return;
    };
    let Some(choice) = usize::try_from(index)
        .ok()
        .and_then(|i| state.choices.get(i))
        .cloned()
    else {
        return;
    };
    let tab = state.tab;
    let words = shell
        .doc(tab)
        .map(|tab| style_words(strings, tab, choice.as_deref()))
        .unwrap_or_default();
    if let Some(state) = shell.doc_styles.as_mut() {
        state.based = choice;
    }
    ui.set_sty_based_on(text(&words));
    ui.set_sty_based_open(false);
}

/// The button of the next paragraph's style: the next click on the list picks
/// it.
pub(crate) fn style_pick_next(ui: &AppWindow, shell: &mut Shell) {
    let Some(state) = shell.doc_styles.as_mut() else {
        return;
    };
    if state.kind != PARAGRAPH {
        return;
    }
    state.picking = !state.picking;
    ui.set_sty_pick(state.picking);
}

/// The line spacing kind was chosen: the value field is emptied for the named
/// kinds and gets a start value for the others.
pub(crate) fn style_line_picked(ui: &AppWindow, shell: &mut Shell, old: i32, new: i32) {
    let Some(state) = shell.doc_styles.as_ref() else {
        return;
    };
    let typed = ui.get_sty_line_value().to_string();
    ui.set_sty_line_value(text(&dialog_forms::line_value_after_pick(
        &state.shown.para,
        old,
        new,
        &typed,
    )));
}

/// Apply: what was changed in the fields goes to the style (and its parent,
/// when another was chosen); the paragraphs, text and styles that take their
/// look from it follow. A field that is wrong keeps the dialog as it is and
/// is named. One step of undo.
pub(crate) fn style_apply(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(state) = shell.doc_styles.as_ref() else {
        return;
    };
    if state.making {
        return;
    }
    let Some(style_id) = current_style(state) else {
        return;
    };
    let (id, selected, kind) = (state.tab, state.selected, state.kind);
    let parent = (state.based != state.shown_based).then(|| state.based.clone());
    let form = style_form(ui, state);
    let shown = state.shown.clone();
    let problem = |ui: &AppWindow, words: String| {
        ui.set_sty_info(SharedString::new());
        ui.set_sty_problem(text(&words));
    };
    let result = if kind == CHARACTER {
        let mut change = match form.to_char_change(&shown) {
            Ok(change) => change,
            Err(error) => return problem(ui, dialog_forms::message(strings, error)),
        };
        change.based_on = parent;
        match shell.doc(id) {
            Some(tab) => tab.view.modify_character_style(&style_id, &change),
            None => return,
        }
    } else {
        let mut change = match form.to_change(&shown) {
            Ok(change) => change,
            Err(error) => return problem(ui, dialog_forms::message(strings, error)),
        };
        change.based_on = parent;
        match shell.doc(id) {
            Some(tab) => tab.view.modify_style(&style_id, &change),
            None => return,
        }
    };
    match result {
        Err(error) => problem(ui, style_forms::style_message(strings, error, "")),
        Ok(changed) => {
            ui.set_sty_problem(SharedString::new());
            let name = ui.get_sty_name();
            ui.set_sty_info(if changed {
                text(&i18n::fill(strings.style_applied, "name", &name))
            } else {
                text(strings.style_unchanged)
            });
            if changed {
                after_style_edit(ui, shell);
                load_style(ui, shell, selected);
            }
        }
    }
}

/// Update to match selection: the style takes the formatting of the paragraph
/// (or, for a character style, the text) at the caret. One step of undo.
pub(crate) fn style_update(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(state) = shell.doc_styles.as_ref() else {
        return;
    };
    if state.making {
        return;
    }
    let Some(style_id) = current_style(state) else {
        return;
    };
    let (id, selected, kind) = (state.tab, state.selected, state.kind);
    let Some(tab) = shell.doc(id) else {
        return;
    };
    let result = if kind == CHARACTER {
        tab.view.update_character_style_from_selection(&style_id)
    } else {
        tab.view.update_style_from_selection(&style_id)
    };
    match result {
        Err(error) => {
            ui.set_sty_info(SharedString::new());
            ui.set_sty_problem(text(&style_forms::style_message(strings, error, "")));
        }
        Ok(changed) => {
            ui.set_sty_problem(SharedString::new());
            let name = ui.get_sty_name();
            ui.set_sty_info(if changed {
                text(&i18n::fill(strings.style_updated, "name", &name))
            } else {
                text(strings.style_unchanged)
            });
            if changed {
                after_style_edit(ui, shell);
                load_style(ui, shell, selected);
            }
        }
    }
}

/// New Style: the form for a name. A paragraph style starts based on the
/// style marked in the list; a character style on none. The "based on"
/// button lists the styles it may be based on.
pub(crate) fn style_new(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(state) = shell.doc_styles.as_ref() else {
        return;
    };
    let (id, kind) = (state.tab, state.kind);
    let base = if kind == PARAGRAPH {
        current_style(state)
    } else {
        None
    };
    let Some(tab) = shell.doc(id) else {
        return;
    };
    let words = style_words(strings, tab, base.as_deref());
    let (ids, names) = style_rows(strings, tab, kind);
    let choices = set_based_rows(ui, shell, ids.into_iter().zip(names).collect());
    if let Some(state) = shell.doc_styles.as_mut() {
        state.making = true;
        state.picking = false;
        state.based = base;
        state.choices = choices;
    }
    clear_messages(ui);
    ui.set_sty_pick(false);
    ui.set_sty_based_open(false);
    ui.set_sty_based_on(text(&words));
    ui.set_sty_new_name(SharedString::new());
    ui.set_sty_from_caret(1);
    ui.set_sty_mode(1);
}

/// Back from the new style form to the styles.
pub(crate) fn style_back(ui: &AppWindow, shell: &mut Shell) {
    let Some(state) = shell.doc_styles.as_mut() else {
        return;
    };
    state.making = false;
    let selected = state.selected;
    let empty = state.ids.is_empty();
    clear_messages(ui);
    ui.set_sty_based_open(false);
    if empty {
        // Nothing to go back to: the dialog closes.
        style_close(ui, shell);
        return;
    }
    ui.set_sty_mode(0);
    load_style(ui, shell, selected);
}

/// Create: the new style, with the name typed, based on the style chosen
/// (or none), with the formatting of the paragraph (or text) at the caret
/// when the box is on (the paragraph or text then has the style). A name
/// that is empty, too long or taken is said under the field. One step of
/// undo.
pub(crate) fn style_create(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(state) = shell.doc_styles.as_ref() else {
        return;
    };
    if !state.making {
        return;
    }
    let (id, kind, base) = (state.tab, state.kind, state.based.clone());
    let name = ui.get_sty_new_name().trim().to_owned();
    let from_caret = ui.get_sty_from_caret() == 1;
    let Some(tab) = shell.doc(id) else {
        return;
    };
    let result = if kind == CHARACTER {
        tab.view
            .add_character_style(&name, base.as_deref(), from_caret)
    } else {
        tab.view.add_style(&name, base.as_deref(), from_caret)
    };
    match result {
        Err(error) => {
            let words = text(&style_forms::style_message(strings, error, &name));
            clear_messages(ui);
            match error {
                StyleError::EmptyName | StyleError::NameTooLong | StyleError::NameTaken => {
                    ui.set_sty_name_problem(words)
                }
                _ => ui.set_sty_problem(words),
            }
        }
        Ok(made) => {
            after_style_edit(ui, shell);
            reload_rows(ui, shell, Some(&made));
            if let Some(state) = shell.doc_styles.as_mut() {
                state.making = false;
            }
            ui.set_sty_mode(0);
            clear_messages(ui);
            let selected = shell.doc_styles.as_ref().map_or(0, |state| state.selected);
            load_style(ui, shell, selected);
            ui.set_sty_info(text(&i18n::fill(strings.style_made, "name", &name)));
        }
    }
}

/// OK: what was typed is applied to the chosen style, and the dialog closes
/// unless the entries were refused (then the reason is on its line).
pub(crate) fn style_ok(ui: &AppWindow, shell: &mut Shell) {
    style_apply(ui, shell);
    if ui.get_sty_problem().is_empty() {
        style_close(ui, shell);
    }
}

/// Cancel, Escape, and OK once it has applied: the dialog closes; edits not
/// applied are lost.
pub(crate) fn style_close(ui: &AppWindow, shell: &mut Shell) {
    ui.set_sty_open(false);
    shell.doc_styles = None;
    ui.invoke_focus_document();
}

// --- The Tabs dialog ---

/// What the Tabs dialog was opened with, and the list it holds.
pub(crate) struct TabsState {
    tab: TabId,
    /// The stops as the dialog has them now, in order of position.
    list: Vec<TabStopDialog>,
    /// The list was changed in the dialog (what a list that started empty
    /// because the paragraphs differ needs to know).
    touched: bool,
    /// The default distance as the dialog showed it.
    default_shown: String,
}

/// Open the Tabs dialog on the tab stops of the selected paragraphs. Where
/// they differ the list starts empty and says so; the stops set then replace
/// them all. Not while an input method composes.
pub(crate) fn open_tabs(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.doc(id) else {
        return;
    };
    if !tab.view.can_edit_styles() {
        return;
    }
    let stops = tab.view.tab_stops();
    let default_shown = points_text(tab.view.default_tab());
    ui.set_tstop_mixed(stops.is_none());
    ui.set_tstop_position(SharedString::new());
    ui.set_tstop_align(0);
    ui.set_tstop_leader(0);
    ui.set_tstop_default(text(&default_shown));
    ui.set_tstop_problem(SharedString::new());
    shell.doc_tabs = Some(TabsState {
        tab: id,
        list: stops.unwrap_or_default(),
        touched: false,
        default_shown,
    });
    show_tab_rows(ui, shell, None);
    ui.set_tstop_open(true);
}

/// The rows made again from the list, the stop at `selected` marked.
fn show_tab_rows(ui: &AppWindow, shell: &Shell, selected: Option<usize>) {
    let strings = shell.language.strings();
    let Some(state) = shell.doc_tabs.as_ref() else {
        return;
    };
    let rows: Vec<SharedString> = state
        .list
        .iter()
        .map(|stop| text(&tab_row(strings, stop)))
        .collect();
    ui.set_tstop_rows(model(rows));
    ui.set_tstop_selected(selected.map_or(-1, |index| index as i32));
}

/// A row was clicked: its stop goes in the fields.
pub(crate) fn tab_row_chosen(ui: &AppWindow, shell: &mut Shell, index: i32) {
    let Some(stop) = shell
        .doc_tabs
        .as_ref()
        .and_then(|state| usize::try_from(index).ok().and_then(|i| state.list.get(i)))
        .copied()
    else {
        return;
    };
    ui.set_tstop_position(text(&points_text(stop.position)));
    ui.set_tstop_align(
        TAB_ALIGNS
            .iter()
            .position(|a| *a == stop.align)
            .map_or(0, |i| i as i32),
    );
    ui.set_tstop_leader(
        TAB_LEADERS
            .iter()
            .position(|l| *l == stop.leader)
            .map_or(0, |i| i as i32),
    );
    ui.set_tstop_problem(SharedString::new());
    ui.set_tstop_selected(index);
}

/// The index of the stop at the position typed, if there is one.
fn stop_at(list: &[TabStopDialog], position: f32) -> Option<usize> {
    list.iter()
        .position(|s| (s.position - position).abs() < 0.025)
}

/// Add: the stop the fields say is put in the list (it replaces the one at
/// that position). A position that is not a number or out of range, two stops
/// too close and too many are said in the dialog.
pub(crate) fn tab_add(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let stop = match tab_stop_of(
        ui.get_tstop_position().as_str(),
        ui.get_tstop_align(),
        ui.get_tstop_leader(),
    ) {
        Ok(stop) => stop,
        Err(problem) => {
            ui.set_tstop_problem(text(&dialog_forms::message(strings, problem)));
            return;
        }
    };
    let Some(state) = shell.doc_tabs.as_mut() else {
        return;
    };
    if let Err(error) = put_stop(&mut state.list, stop) {
        ui.set_tstop_problem(text(&tab_message(strings, error)));
        return;
    }
    state.touched = true;
    let at = stop_at(&state.list, stop.position);
    ui.set_tstop_problem(SharedString::new());
    show_tab_rows(ui, shell, at);
}

/// Remove: the stop marked in the list, or else the one at the position
/// typed, leaves the list.
pub(crate) fn tab_remove(ui: &AppWindow, shell: &mut Shell) {
    let Some(state) = shell.doc_tabs.as_mut() else {
        return;
    };
    let marked = usize::try_from(ui.get_tstop_selected())
        .ok()
        .filter(|i| *i < state.list.len());
    let typed = aster_shell::page_form::parse_points(ui.get_tstop_position().as_str())
        .and_then(|position| stop_at(&state.list, position));
    if let Some(at) = marked.or(typed) {
        state.list.remove(at);
        state.touched = true;
    }
    ui.set_tstop_problem(SharedString::new());
    show_tab_rows(ui, shell, None);
}

/// Clear All: the list is emptied.
pub(crate) fn tab_clear(ui: &AppWindow, shell: &mut Shell) {
    let Some(state) = shell.doc_tabs.as_mut() else {
        return;
    };
    state.list.clear();
    state.touched = true;
    ui.set_tstop_problem(SharedString::new());
    show_tab_rows(ui, shell, None);
}

/// OK: the stops and the default distance are set on the paragraphs (the
/// stops only when the list was changed, or where the paragraphs differed
/// and it was). Both are checked before either is set, and together they are
/// one step of undo.
pub(crate) fn tab_accept(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(state) = shell.doc_tabs.as_ref() else {
        return;
    };
    let id = state.tab;
    let typed = ui.get_tstop_default();
    let default = if typed.trim() == state.default_shown.trim() {
        None
    } else {
        match default_tab_of(typed.as_str()) {
            Ok(value) => Some(value),
            Err(problem) => {
                ui.set_tstop_problem(text(&dialog_forms::message(strings, problem)));
                return;
            }
        }
    };
    if state.touched
        && let Err(error) = check_stops(&state.list)
    {
        ui.set_tstop_problem(text(&tab_message(strings, error)));
        return;
    }
    let (touched, list) = (state.touched, state.list.clone());
    let Some(tab) = shell.doc(id) else {
        ui.set_tstop_open(false);
        shell.doc_tabs = None;
        return;
    };
    let changed = match tab
        .view
        .set_tabs(touched.then_some(list.as_slice()), default)
    {
        Ok(done) => done,
        Err(error) => {
            ui.set_tstop_problem(text(&tab_message(strings, error)));
            return;
        }
    };
    ui.set_tstop_open(false);
    shell.doc_tabs = None;
    if changed {
        after_edit(ui, shell);
    }
    ui.invoke_focus_document();
}

/// Cancel.
pub(crate) fn tab_cancel(ui: &AppWindow, shell: &mut Shell) {
    ui.set_tstop_open(false);
    shell.doc_tabs = None;
    ui.invoke_focus_document();
}
