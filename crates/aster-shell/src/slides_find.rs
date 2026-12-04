//! The find bar of a presentation: Find, Find Next and Previous, the match
//! count, match case and whole words, Replace and Replace All, and the
//! matches in the notes.
//!
//! The search is the view's (`SlideView::find`, `replace`, `replace_all`).
//! The bar's state is `SlidesTab::find`; this module writes it into the
//! window's find properties (the bar is shared with the other kinds of
//! document) and carries the bar's actions out.
//!
//! A match in a shape is selected in it, on its slide. A match in the notes
//! makes its slide the current one, opens the notes panel and selects the
//! range in the panel's text field; stepping (next, previous, replace) also
//! never gives the field the keyboard: the keyboard stays in the find field,
//! so that the next Return goes on to the next match instead of typing into
//! the notes. A text field draws its selection also while it has no focus (it
//! only loses it when it loses the focus), so the match stays visible; the
//! status bar says the match is in the notes.
//!
//! The bar says where the search stands ("3 of 12", from
//! `SlideView::match_position`); when it stands at no match (nothing found
//! yet, or the selection is elsewhere) it says how many there are
//! ("Found 12").

use aster_shell::i18n;
use aster_shell::office::SlideNotice;
use aster_surface::slide_view::MatchPlace;

use super::slides_ui::after_change;
use super::{AppWindow, Shell, group_digits, refresh_find, refresh_status};

/// What the find bar of a presentation is asked to do.
pub(crate) enum FindAction {
    Open,
    /// The bar with its replace row.
    OpenReplace,
    /// The first line of the selected text becomes the query.
    OpenWithSelection,
    Query(String),
    Replacement(String),
    ToggleCase,
    ToggleWholeWord,
    Step(bool),
    ReplaceOne,
    ReplaceAll,
    Close,
}

/// Push the find bar's state into the window. False when the tab in front is
/// not a presentation.
pub(crate) fn refresh_bar(ui: &AppWindow, shell: &mut Shell) -> bool {
    let strings = shell.language.strings();
    let Some(tab) = shell.active_slides() else {
        return false;
    };
    if tab.find.open && !tab.find.query.is_empty() {
        tab.find.matches = tab.view.match_count(&tab.find.query, tab.find.options);
    }
    let find = &tab.find;
    ui.set_find_open(find.open);
    ui.set_find_replace(find.replace_open);
    ui.set_find_case(find.options.case_sensitive);
    ui.set_find_whole(find.options.whole_word);
    ui.set_find_regex(false);
    ui.set_find_error(false);
    ui.set_find_busy(false);
    ui.set_find_whole_cell(false);
    ui.set_find_workbook(false);
    // "3 of 12" when the search stands at a match, else "Found 12".
    let at = if find.query.is_empty() || find.matches == 0 {
        None
    } else {
        tab.view.match_position(&find.query, find.options)
    };
    let find = &tab.find;
    let position = if find.query.is_empty() {
        String::new()
    } else if find.matches == 0 {
        strings.find_none.to_owned()
    } else if let Some((index, count)) = at {
        let text = i18n::fill(strings.find_position, "index", &group_digits(index));
        i18n::fill(&text, "count", &group_digits(count))
    } else {
        i18n::fill(strings.find_found, "count", &group_digits(find.matches))
    };
    ui.set_find_position(position.into());
    let can_replace = find.matches > 0 && tab.view.can_find() && !tab.view.is_composing();
    ui.set_find_no_replace(!can_replace);
    if ui.get_find_query().as_str() != find.query {
        ui.set_find_query(find.query.as_str().into());
    }
    if ui.get_find_replacement().as_str() != find.replacement {
        ui.set_find_replacement(find.replacement.as_str().into());
    }
    true
}

/// Carry out a find bar action. False when the tab in front is not a
/// presentation (nothing was done).
pub(crate) fn find(ui: &AppWindow, shell: &mut Shell, action: FindAction) -> bool {
    let Some(tab) = shell.active_slides() else {
        return false;
    };
    match action {
        FindAction::Open => tab.find.open = true,
        FindAction::OpenReplace => {
            tab.find.open = true;
            tab.find.replace_open = true;
        }
        FindAction::OpenWithSelection => {
            let text = tab.view.copy(false).unwrap_or_default();
            if let Some(line) = text.lines().map(str::trim).find(|line| !line.is_empty()) {
                tab.find.query = line.to_owned();
            }
            tab.find.open = true;
        }
        FindAction::Query(text) => {
            tab.find.query = text;
            // Typing goes to the first match from where the selection is.
            if !tab.find.query.is_empty() {
                step(ui, shell, true);
            }
        }
        FindAction::Replacement(text) => tab.find.replacement = text,
        FindAction::ToggleCase => tab.find.options.case_sensitive ^= true,
        FindAction::ToggleWholeWord => tab.find.options.whole_word ^= true,
        FindAction::Step(forward) => {
            step(ui, shell, forward);
            return true;
        }
        FindAction::ReplaceOne => {
            replace_one(ui, shell);
            return true;
        }
        FindAction::ReplaceAll => {
            replace_all(ui, shell);
            return true;
        }
        FindAction::Close => tab.find.open = false,
    }
    refresh_find(ui, shell);
    refresh_status(ui, shell);
    true
}

/// Go to the next or previous match of the query. A match in the notes is
/// selected there, the keyboard is not moved.
fn step(ui: &AppWindow, shell: &mut Shell, forward: bool) {
    let Some(tab) = shell.active_slides() else {
        return;
    };
    let (query, options) = (tab.find.query.clone(), tab.find.options);
    let found = if query.is_empty() {
        None
    } else {
        tab.view.find(&query, options, forward)
    };
    let notes = match found {
        Some(found) => {
            after_change(ui, shell);
            match found.place {
                MatchPlace::Notes { start, end } => Some((start, end)),
                MatchPlace::Shape { .. } => None,
            }
        }
        None => None,
    };
    if let Some((start, end)) = notes {
        if let Some(tab) = shell.active_slides() {
            tab.notice = Some(SlideNotice::MatchInNotes);
            tab.find.notes_marked = true;
        }
        ui.set_notes_expanded(true);
        ui.set_notes_select_end(i32::try_from(end).unwrap_or(i32::MAX));
        ui.set_notes_select_start(i32::try_from(start).unwrap_or(i32::MAX));
    } else {
        unmark_notes(ui, shell);
    }
    refresh_find(ui, shell);
    refresh_status(ui, shell);
}

/// The search no longer stands at a match in the notes: take away the
/// selection it left in the notes panel.
fn unmark_notes(ui: &AppWindow, shell: &mut Shell) {
    if let Some(tab) = shell.active_slides()
        && std::mem::take(&mut tab.find.notes_marked)
    {
        ui.set_notes_select_end(0);
        ui.set_notes_select_start(0);
    }
}

/// Replace the match the search is at (or go to the first when there is
/// none), then go to the next.
fn replace_one(ui: &AppWindow, shell: &mut Shell) {
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if tab.view.is_composing() {
        return;
    }
    if !tab.view.can_replace() {
        step(ui, shell, true);
        return;
    }
    let with = tab.find.replacement.clone();
    if tab.view.replace(&with) {
        after_change(ui, shell);
    }
    step(ui, shell, true);
}

/// Replace every match in the presentation, as one step of undo, and say
/// how many.
fn replace_all(ui: &AppWindow, shell: &mut Shell) {
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if tab.view.is_composing() || tab.find.query.is_empty() {
        return;
    }
    let (query, with, options) = (
        tab.find.query.clone(),
        tab.find.replacement.clone(),
        tab.find.options,
    );
    let count = tab.view.replace_all(&query, &with, options);
    if count > 0 {
        after_change(ui, shell);
    }
    if let Some(tab) = shell.active_slides() {
        tab.notice = Some(SlideNotice::Replaced(count));
    }
    unmark_notes(ui, shell);
    refresh_find(ui, shell);
    refresh_status(ui, shell);
}
