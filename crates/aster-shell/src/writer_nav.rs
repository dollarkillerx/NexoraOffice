//! Moving around a Word document by its structure, in the window: tables of
//! contents (the Format menu's submenu and its dialog), bookmarks, and links
//! to a bookmark of the same document.
//!
//! The work is the view's (`aster_surface::doc_view`, its `toc.rs` and
//! `bookmarks.rs`). This module asks it what the menu may offer, opens the
//! dialogs, carries the commands out and tells the user, in their language,
//! why a command was refused.

use aster_shell::i18n::{self, Strings};
use aster_shell::tabs::TabId;
use aster_shell::writer_tab::DocTab;
use aster_surface::doc_view::{BookmarkError, BookmarkInfo, TocError};
use slint::SharedString;

use super::writer_ui::{after_edit, after_move};
use super::{AppWindow, Shell, model, show_dialog};

/// Tell the menu what the structure items may do.
pub(crate) fn sync(ui: &AppWindow, tab: &DocTab) {
    ui.set_doc_has_toc(tab.view.has_toc());
}

/// No Word document in front.
pub(crate) fn clear(ui: &AppWindow) {
    ui.set_doc_has_toc(false);
}

// --- Tables of contents ---

/// The levels the quick "insert" item lists.
const QUICK_LEVELS: std::ops::RangeInclusive<u8> = 1..=3;

/// What the table of contents dialog was opened with.
pub(crate) struct TocState {
    tab: TabId,
}

/// The words for a table of contents that was refused, in the interface
/// language.
pub(crate) fn toc_message(strings: &Strings, error: &TocError) -> String {
    match error {
        TocError::NoHeadings => strings.toc_err_no_headings.to_owned(),
        TocError::NotSupported(switch) => {
            i18n::fill(strings.toc_err_switch, "switch", &format!("\\{switch}"))
        }
        TocError::NotSupportedLayout => strings.toc_err_layout.to_owned(),
        TocError::NoToc => strings.toc_err_no_toc.to_owned(),
        TocError::NotInBody => strings.toc_err_not_body.to_owned(),
        TocError::InsideToc => strings.toc_err_inside.to_owned(),
    }
}

/// A message dialog (OK only) saying why a table of contents was refused.
fn toc_refused(ui: &AppWindow, shell: &mut Shell, error: &TocError) {
    let strings = shell.language.strings();
    show_dialog(
        ui,
        shell,
        2,
        strings.format_toc.to_owned(),
        toc_message(strings, error),
    );
}

/// Why a table of contents cannot be put in where the caret is, when the
/// view refuses for a reason the user can do something about: the caret is
/// in a table of contents, or not in the body. `None` while an input method
/// composes (nothing is said then) and where it can be done.
fn insert_refusal(tab: &DocTab) -> Option<TocError> {
    let view = &tab.view;
    if view.is_composing() || view.can_insert_toc() {
        return None;
    }
    if view.toc_at_caret() {
        return Some(TocError::InsideToc);
    }
    view.caret()
        .filter(|at| !at.path.story.is_body())
        .map(|_| TocError::NotInBody)
}

/// The Format menu's table of contents codes: 118 a table of the first three
/// levels at the caret, 119 the dialog that asks for the levels, 120 update
/// the one at the caret (or the first), 121 update every one.
pub(crate) fn toc_command(ui: &AppWindow, shell: &mut Shell, code: i32) {
    match code {
        119 => open_toc_dialog(ui, shell),
        118 => insert_toc(ui, shell, QUICK_LEVELS),
        120 | 121 => update_tocs(ui, shell, code == 121),
        _ => {}
    }
}

fn insert_toc(ui: &AppWindow, shell: &mut Shell, levels: std::ops::RangeInclusive<u8>) {
    let Some(tab) = shell.active_doc() else {
        return;
    };
    if let Some(error) = insert_refusal(tab) {
        toc_refused(ui, shell, &error);
        return;
    }
    match tab.view.insert_toc(levels) {
        Ok(true) => {
            after_edit(ui, shell);
            ui.invoke_focus_document();
        }
        Ok(false) => ui.invoke_focus_document(),
        Err(error) => toc_refused(ui, shell, &error),
    }
}

fn update_tocs(ui: &AppWindow, shell: &mut Shell, all: bool) {
    let Some(tab) = shell.active_doc() else {
        return;
    };
    let result = if all {
        tab.view.update_all_tocs().map(|count| count > 0)
    } else {
        tab.view.update_toc()
    };
    match result {
        Ok(true) => {
            after_edit(ui, shell);
            ui.invoke_focus_document();
        }
        Ok(false) => ui.invoke_focus_document(),
        Err(error) => toc_refused(ui, shell, &error),
    }
}

/// Open the table of contents dialog, levels 1 to 3 to start with. Not where
/// it cannot be done at all (an input method composes); where it is refused
/// for a reason, the reason is told at once instead.
fn open_toc_dialog(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.doc(id) else {
        return;
    };
    if tab.view.is_composing() {
        return;
    }
    if let Some(error) = insert_refusal(tab) {
        toc_refused(ui, shell, &error);
        return;
    }
    ui.set_toc_first("1".into());
    ui.set_toc_last("3".into());
    ui.set_toc_problem(Default::default());
    shell.doc_toc = Some(TocState { tab: id });
    ui.set_toc_open(true);
}

/// The levels a form says: whole numbers from 1 to 9, the first not above
/// the last.
pub(crate) fn levels_of(first: &str, last: &str) -> Option<std::ops::RangeInclusive<u8>> {
    let level = |text: &str| {
        text.trim()
            .parse::<u8>()
            .ok()
            .filter(|n| (1..=9).contains(n))
    };
    let (first, last) = (level(first)?, level(last)?);
    (first <= last).then_some(first..=last)
}

/// OK in the table of contents dialog. Levels that are not whole numbers
/// from 1 to 9 keep the dialog open and say so; otherwise it closes, and a
/// refusal of the table itself is told in a message.
pub(crate) fn accept_toc(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(levels) = levels_of(ui.get_toc_first().as_str(), ui.get_toc_last().as_str()) else {
        ui.set_toc_problem(strings.toc_err_levels.into());
        return;
    };
    let Some(state) = shell.doc_toc.take() else {
        return;
    };
    ui.set_toc_open(false);
    if shell.tabs.active_id() != Some(state.tab) {
        return;
    }
    insert_toc(ui, shell, levels);
}

/// Cancel in the table of contents dialog.
pub(crate) fn cancel_toc(ui: &AppWindow, shell: &mut Shell) {
    ui.set_toc_open(false);
    shell.doc_toc = None;
    ui.invoke_focus_document();
}

// --- Bookmarks ---

/// What the Bookmarks dialog was opened with, and what its list shows.
pub(crate) struct BookmarkState {
    tab: TabId,
    /// The names in the order of the rows.
    names: Vec<String>,
}

/// The words for a name that is not allowed, in the interface language.
pub(crate) fn bookmark_message(strings: &Strings, error: &BookmarkError) -> String {
    match error {
        BookmarkError::Empty => strings.bm_err_empty.to_owned(),
        BookmarkError::BadStart => strings.bm_err_start.to_owned(),
        BookmarkError::BadCharacter => strings.bm_err_char.to_owned(),
        BookmarkError::TooLong => i18n::fill(
            strings.bm_err_long,
            "max",
            &aster_writer::edit::bookmark::MAX_NAME.to_string(),
        ),
        BookmarkError::NoRange => strings.bm_err_range.to_owned(),
        // One between blocks of the file cannot be replaced or removed.
        BookmarkError::BetweenBlocks => strings.bm_err_between.to_owned(),
    }
}

/// A row of the list: the name, and the page it starts on.
fn bookmark_row(strings: &Strings, info: &BookmarkInfo) -> String {
    let place = match info.page {
        Some(page) => i18n::fill(strings.bm_page, "n", &(page + 1).to_string()),
        None => strings.bm_elsewhere.to_owned(),
    };
    format!("{}  ·  {place}", info.name)
}

/// The list made again from the document, the row of the name in the field
/// marked.
fn refresh_bookmarks(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(state) = shell.doc_bookmarks.as_ref() else {
        return;
    };
    let id = state.tab;
    let hidden = ui.get_bm_hidden() == 1;
    let Some(tab) = shell.doc(id) else {
        return;
    };
    let infos = tab.view.bookmarks(hidden);
    let rows: Vec<SharedString> = infos
        .iter()
        .map(|info| bookmark_row(strings, info).into())
        .collect();
    let typed = ui.get_bm_name();
    let selected = infos
        .iter()
        .position(|info| info.name.to_lowercase() == typed.trim().to_lowercase())
        .map_or(-1, |index| index as i32);
    if let Some(state) = shell.doc_bookmarks.as_mut() {
        state.names = infos.into_iter().map(|info| info.name).collect();
    }
    ui.set_bm_rows(model(rows));
    ui.set_bm_selected(selected);
}

/// Open the Bookmarks dialog. Not while an input method composes.
pub(crate) fn open_bookmarks(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.doc(id) else {
        return;
    };
    if tab.view.is_composing() {
        return;
    }
    shell.doc_bookmarks = Some(BookmarkState {
        tab: id,
        names: Vec::new(),
    });
    ui.set_bm_name(SharedString::new());
    ui.set_bm_hidden(0);
    ui.set_bm_problem(SharedString::new());
    refresh_bookmarks(ui, shell);
    ui.set_bm_open(true);
}

/// A row was clicked: its name goes in the field.
pub(crate) fn bookmark_row_chosen(ui: &AppWindow, shell: &mut Shell, index: i32) {
    let Some(name) = shell
        .doc_bookmarks
        .as_ref()
        .and_then(|state| usize::try_from(index).ok().and_then(|i| state.names.get(i)))
        .cloned()
    else {
        return;
    };
    ui.set_bm_name(name.into());
    ui.set_bm_problem(SharedString::new());
    ui.set_bm_selected(index);
}

/// The check box for the hidden bookmarks was switched.
pub(crate) fn bookmark_hidden_edited(ui: &AppWindow, shell: &mut Shell) {
    refresh_bookmarks(ui, shell);
}

/// The name in the field, cut at its ends.
fn typed_name(ui: &AppWindow) -> String {
    ui.get_bm_name().trim().to_owned()
}

/// Add: the bookmark goes over the selection (at the caret when nothing is
/// selected). A name that is not allowed is said under the field. A name
/// that exists is moved here, and the dialog says so. One step of undo.
pub(crate) fn add_bookmark(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(id) = shell.doc_bookmarks.as_ref().map(|state| state.tab) else {
        return;
    };
    let name = typed_name(ui);
    let Some(tab) = shell.doc(id) else {
        return;
    };
    let existed = tab.view.document().bookmark(&name).is_some();
    match tab.view.add_bookmark(&name) {
        Err(error) => ui.set_bm_problem(bookmark_message(strings, &error).into()),
        Ok(false) => ui.set_bm_problem(strings.bm_err_range.into()),
        Ok(true) => {
            ui.set_bm_problem(if existed {
                i18n::fill(strings.bm_moved, "name", &name).into()
            } else {
                SharedString::new()
            });
            ui.set_bm_name(name.into());
            after_edit(ui, shell);
            refresh_bookmarks(ui, shell);
        }
    }
}

/// Delete: the bookmark of the name in the field goes, the text stays.
pub(crate) fn remove_bookmark(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(id) = shell.doc_bookmarks.as_ref().map(|state| state.tab) else {
        return;
    };
    let name = typed_name(ui);
    let Some(tab) = shell.doc(id) else {
        return;
    };
    // One between blocks of the file is listed but cannot be removed.
    let fixed = tab
        .view
        .bookmarks(true)
        .iter()
        .any(|info| info.between_blocks && info.name.eq_ignore_ascii_case(&name));
    if fixed {
        ui.set_bm_problem(bookmark_message(strings, &BookmarkError::BetweenBlocks).into());
        return;
    }
    if tab.view.remove_bookmark(&name) {
        ui.set_bm_problem(SharedString::new());
        ui.set_bm_name(SharedString::new());
        after_edit(ui, shell);
        refresh_bookmarks(ui, shell);
    } else {
        ui.set_bm_problem(i18n::fill(strings.notice_bookmark_missing, "name", &name).into());
    }
}

/// Go To: the dialog closes and the caret goes to the bookmark (its text is
/// selected). A name there is no bookmark of is said under the field.
pub(crate) fn go_to_bookmark(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(id) = shell.doc_bookmarks.as_ref().map(|state| state.tab) else {
        return;
    };
    let name = typed_name(ui);
    let Some(tab) = shell.doc(id) else {
        return;
    };
    if tab.view.go_to_bookmark(&name) {
        ui.set_bm_open(false);
        shell.doc_bookmarks = None;
        after_move(ui, shell);
        ui.invoke_focus_document();
    } else {
        ui.set_bm_problem(i18n::fill(strings.notice_bookmark_missing, "name", &name).into());
    }
}

/// Close the Bookmarks dialog.
pub(crate) fn close_bookmarks(ui: &AppWindow, shell: &mut Shell) {
    ui.set_bm_open(false);
    shell.doc_bookmarks = None;
    ui.invoke_focus_document();
}

// --- Links inside the document ---

/// A bookmark was picked in the link dialog: the address becomes `#name`.
pub(crate) fn link_bookmark_chosen(ui: &AppWindow, shell: &mut Shell, index: i32) {
    let Some(id) = shell.doc_link_for else {
        return;
    };
    let Some(tab) = shell.doc(id) else {
        return;
    };
    let name = usize::try_from(index)
        .ok()
        .and_then(|i| tab.view.bookmarks(false).into_iter().nth(i))
        .map(|bookmark| bookmark.name);
    if let Some(name) = name {
        ui.set_link_address(format!("#{name}").into());
    }
}
