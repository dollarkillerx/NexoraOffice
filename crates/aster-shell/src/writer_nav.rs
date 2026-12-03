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
use aster_surface::doc_view::TocError;

use super::writer_ui::after_edit;
use super::{AppWindow, Shell, show_dialog};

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
        119 => return open_toc_dialog(ui, shell),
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
