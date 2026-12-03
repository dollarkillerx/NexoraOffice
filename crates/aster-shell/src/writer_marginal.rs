//! Headers, footers and page numbers of a Word document in the window: the
//! Format menu's "Header and Footer" submenu, the page number items and the
//! Page Number Format dialog, and the words the status bar says of the
//! header or footer being edited.
//!
//! The commands themselves are the view's (`aster_surface::doc_view`, its
//! `header_footer.rs`); they act on the caret's section, are refused while
//! an input method composes, and each is one step of undo. This module asks
//! the view what the menu may offer and carries the commands out.

use aster_shell::i18n::{self, Strings};
use aster_shell::writer_tab::DocTab;
use aster_surface::doc_view::{HeaderFooterOptions, MarginalPlace};
use aster_writer::{MarginalKind, MarginalSlot};

use super::writer_ui::after_edit;
use super::{AppWindow, Shell};

/// Tell the menu what the header and footer items may do.
pub(crate) fn sync(ui: &AppWindow, tab: &DocTab) {
    let view = &tab.view;
    let options = view.header_footer_options();
    ui.set_doc_hf_title_page(options.as_ref().is_some_and(|o| o.title_page));
    ui.set_doc_hf_odd_even(options.as_ref().is_some_and(|o| o.odd_even));
    ui.set_doc_hf_linked(
        options
            .as_ref()
            .and_then(|o| o.editing)
            .is_some_and(|place| place.linked),
    );
    ui.set_doc_can_hf_title_page(view.can_set_title_page());
    ui.set_doc_can_hf_odd_even(view.can_set_different_odd_even());
    ui.set_doc_can_hf_link(view.can_link_to_previous() || view.can_unlink());
    ui.set_doc_can_remove_header(view.can_remove_marginal(MarginalKind::Header));
    ui.set_doc_can_remove_footer(view.can_remove_marginal(MarginalKind::Footer));
}

/// No Word document in front: nothing can be done.
pub(crate) fn clear(ui: &AppWindow) {
    ui.set_doc_hf_title_page(false);
    ui.set_doc_hf_odd_even(false);
    ui.set_doc_hf_linked(false);
    ui.set_doc_can_hf_title_page(false);
    ui.set_doc_can_hf_odd_even(false);
    ui.set_doc_can_hf_link(false);
    ui.set_doc_can_remove_header(false);
    ui.set_doc_can_remove_footer(false);
}

/// The check marks the menu items are bound to.
pub(crate) fn sync_marks(ui: &AppWindow) {
    ui.set_mark_hf_title_page(ui.get_doc_hf_title_page());
    ui.set_mark_hf_odd_even(ui.get_doc_hf_odd_even());
    ui.set_mark_hf_link(ui.get_doc_hf_linked());
}

/// The Format menu's header and footer codes: 110 a first page of its own,
/// 111 odd and even pages, 112 link to or unlink from the section before,
/// 113 and 114 take the header or footer out. The view refuses what does not
/// apply (and while an input method composes); nothing changes then.
pub(crate) fn command(ui: &AppWindow, shell: &mut Shell, code: i32) {
    let Some(tab) = shell.active_doc() else {
        return;
    };
    let view = &mut tab.view;
    let Some(options) = view.header_footer_options() else {
        return;
    };
    let done = match code {
        110 => view.set_title_page(!options.title_page),
        111 => view.set_different_odd_even(!options.odd_even),
        112 => match options.editing {
            Some(place) if place.linked => view.unlink(),
            Some(_) => view.link_to_previous(),
            None => false,
        },
        113 => view.remove_marginal(MarginalKind::Header),
        114 => view.remove_marginal(MarginalKind::Footer),
        _ => false,
    };
    if done {
        after_edit(ui, shell);
    }
    ui.invoke_focus_document();
}

/// What the status bar says of the header or footer being edited, or `None`
/// in the body: which one it is (first page's, even pages', the ordinary),
/// with more than one section the section, and when it is the same as the
/// section before's, that.
pub(crate) fn place_text(strings: &Strings, options: &HeaderFooterOptions) -> Option<String> {
    let place = options.editing?;
    let name = match (place.kind, place.slot) {
        (MarginalKind::Header, MarginalSlot::Default) => strings.story_header,
        (MarginalKind::Header, MarginalSlot::First) => strings.story_header_first,
        (MarginalKind::Header, MarginalSlot::Even) => strings.story_header_even,
        (MarginalKind::Footer, MarginalSlot::Default) => strings.story_footer,
        (MarginalKind::Footer, MarginalSlot::First) => strings.story_footer_first,
        (MarginalKind::Footer, MarginalSlot::Even) => strings.story_footer_even,
    };
    let mut text = name.to_owned();
    if options.section_count > 1 {
        text.push_str(" · ");
        text.push_str(&i18n::fill(
            strings.story_in_section,
            "n",
            &(options.section + 1).to_string(),
        ));
    }
    if place.linked {
        text.push_str(" · ");
        text.push_str(strings.story_same_as_previous);
    }
    Some(text)
}

/// What the status bar's text of the header or footer depends on, to tell
/// when it has to be made again: the strip, the section and how many there
/// are. `None` in the body.
pub(crate) fn shown_key(tab: &DocTab) -> Option<(MarginalPlace, usize, usize)> {
    let options = tab.view.header_footer_options()?;
    Some((options.editing?, options.section, options.section_count))
}

/// The words for the header or footer being edited, if the caret is in one.
pub(crate) fn status_place(strings: &Strings, tab: &DocTab) -> Option<String> {
    place_text(strings, &tab.view.header_footer_options()?)
}

/// The caret is in a header or footer that is the same as the section
/// before's and cannot be made its own: it holds a graphic the copy would
/// lose. The status bar says why.
pub(crate) fn unlink_refused(tab: &DocTab) -> bool {
    let view = &tab.view;
    !view.is_composing()
        && view
            .header_footer_options()
            .and_then(|o| o.editing)
            .is_some_and(|place| place.linked)
        && !view.can_unlink()
}
