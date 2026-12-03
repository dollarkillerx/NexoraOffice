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
use aster_shell::tabs::TabId;
use aster_shell::writer_tab::{DocTab, Place};
use aster_surface::doc_view::{
    HeaderFooterOptions, MAX_PAGE_START, MarginalPlace, PAGE_NUMBER_FORMATS, PageNumbering,
    PageNumberingError,
};
use aster_writer::{MarginalKind, MarginalSlot, NumberFormat, PageField};
use slint::SharedString;

use super::writer_ui::{after_edit, after_move};
use super::{AppWindow, Shell, model};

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
    ui.set_doc_can_page_field(view.can_insert_page_field());
    ui.set_doc_can_page_numbering(view.can_set_page_numbering());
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
    ui.set_doc_can_page_field(false);
    ui.set_doc_can_page_numbering(false);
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

// --- Page numbers ---

/// What the Page Number Format dialog was opened with.
pub(crate) struct NumberState {
    tab: TabId,
    section: usize,
    /// The numbering the section had: a format that is not one of the
    /// dialog's stays unless another is chosen.
    base: PageNumbering,
    /// Whether the section's format is not one of the dialog's.
    other: bool,
}

/// How a format is written in the dialog's list.
fn format_sample(format: &NumberFormat) -> &'static str {
    match format {
        NumberFormat::LowerLetter => "a, b, c",
        NumberFormat::UpperLetter => "A, B, C",
        NumberFormat::LowerRoman => "i, ii, iii",
        NumberFormat::UpperRoman => "I, II, III",
        _ => "1, 2, 3",
    }
}

/// The menu's page number items: 43 the page number (the old code), 115 the
/// number of pages, 116 the pages in the section, 117 the format dialog.
pub(crate) fn page_item(ui: &AppWindow, shell: &mut Shell, code: i32) {
    let field = match code {
        115 => PageField::PageCount,
        116 => PageField::SectionPages,
        117 => return open_number_dialog(ui, shell),
        _ => PageField::Page,
    };
    // A page number makes no sense in a note.
    let done = shell.active_doc().is_some_and(|tab| {
        !matches!(tab.place(), Place::Footnote | Place::Endnote)
            && tab.view.insert_page_field(field)
    });
    if done {
        after_edit(ui, shell);
    }
    ui.invoke_focus_document();
}

/// Open the Page Number Format dialog on the numbering of the caret's
/// section. Not where the view refuses (a note, a text box, composing).
fn open_number_dialog(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.doc(id) else {
        return;
    };
    if !tab.view.can_set_page_numbering() {
        return;
    }
    let (Some(base), Some(options)) = (tab.view.page_numbering(), tab.view.header_footer_options())
    else {
        return;
    };
    let mut formats: Vec<SharedString> = PAGE_NUMBER_FORMATS
        .iter()
        .map(|format| format_sample(format).into())
        .collect();
    let chosen = PAGE_NUMBER_FORMATS.iter().position(|f| *f == base.format);
    let other = chosen.is_none();
    if other {
        formats.push(strings.pn_other_format.into());
    }
    ui.set_pn_section(if options.section_count > 1 {
        i18n::fill(
            strings.story_in_section,
            "n",
            &(options.section + 1).to_string(),
        )
        .into()
    } else {
        SharedString::new()
    });
    ui.set_pn_formats(model(formats));
    ui.set_pn_format(chosen.unwrap_or(PAGE_NUMBER_FORMATS.len()) as i32);
    ui.set_pn_mode(i32::from(base.start.is_some()));
    ui.set_pn_start(base.start.unwrap_or(1).to_string().into());
    ui.set_pn_problem(SharedString::new());
    shell.doc_numbering = Some(NumberState {
        tab: id,
        section: options.section,
        base,
        other,
    });
    ui.set_pn_open(true);
}

/// A format of the list was chosen. The last entry, when there is one, is
/// the file's own format: it can be chosen back.
pub(crate) fn number_format_chosen(ui: &AppWindow, shell: &mut Shell, index: i32) {
    let Some(state) = &shell.doc_numbering else {
        return;
    };
    let count = PAGE_NUMBER_FORMATS.len() + usize::from(state.other);
    if usize::try_from(index).is_ok_and(|i| i < count) {
        ui.set_pn_format(index);
    }
}

/// "Continue" or "Start at" chosen.
pub(crate) fn number_mode_chosen(ui: &AppWindow, shell: &mut Shell, index: i32) {
    if shell.doc_numbering.is_some() {
        ui.set_pn_mode(i32::from(index == 1));
    }
}

/// The words for a problem of the form.
fn problem(strings: &Strings, error: &PageNumberingError) -> String {
    match error {
        PageNumberingError::Start => i18n::fill(
            &i18n::fill(strings.pn_err_start, "field", strings.pn_start_at),
            "max",
            &MAX_PAGE_START.to_string(),
        ),
        PageNumberingError::Format | PageNumberingError::NoSuchSection => {
            strings.pn_err_format.to_owned()
        }
    }
}

/// The numbering a form says: the format chosen and the start (`None` to go
/// on after the section before). `Err` is the field that is wrong.
pub(crate) fn numbering_of(
    format_index: usize,
    base: &PageNumbering,
    mode: i32,
    start: &str,
) -> Result<PageNumbering, PageNumberingError> {
    let format = PAGE_NUMBER_FORMATS
        .get(format_index)
        .cloned()
        .unwrap_or_else(|| base.format.clone());
    let start = if mode == 1 {
        let number: u32 = start
            .trim()
            .parse()
            .map_err(|_| PageNumberingError::Start)?;
        if number > MAX_PAGE_START {
            return Err(PageNumberingError::Start);
        }
        Some(number)
    } else {
        None
    };
    Ok(PageNumbering { format, start })
}

/// OK in the Page Number Format dialog. A start that is not a whole number
/// from 0 to the limit keeps the dialog open and names the field; otherwise
/// the numbering of the section is set, one step of undo.
pub(crate) fn accept_number(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(state) = shell.doc_numbering.as_ref() else {
        return;
    };
    let (id, section) = (state.tab, state.section);
    let numbering = match numbering_of(
        ui.get_pn_format().max(0) as usize,
        &state.base,
        ui.get_pn_mode(),
        ui.get_pn_start().as_str(),
    ) {
        Ok(numbering) => numbering,
        Err(error) => {
            ui.set_pn_problem(problem(strings, &error).into());
            return;
        }
    };
    let Some(tab) = shell.doc(id) else {
        ui.set_pn_open(false);
        shell.doc_numbering = None;
        return;
    };
    // The dialog is for the section it was opened for; the caret cannot
    // have moved to another meanwhile (the dialog holds the keyboard).
    let in_place = tab
        .view
        .header_footer_options()
        .is_some_and(|options| options.section == section);
    if !in_place {
        ui.set_pn_open(false);
        shell.doc_numbering = None;
        return;
    }
    match tab.view.set_page_numbering(numbering) {
        Err(error) => ui.set_pn_problem(problem(strings, &error).into()),
        Ok(changed) => {
            ui.set_pn_open(false);
            shell.doc_numbering = None;
            if changed {
                after_edit(ui, shell);
            } else {
                after_move(ui, shell);
            }
            ui.invoke_focus_document();
        }
    }
}

/// Cancel in the Page Number Format dialog.
pub(crate) fn cancel_number(ui: &AppWindow, shell: &mut Shell) {
    ui.set_pn_open(false);
    shell.doc_numbering = None;
    ui.invoke_focus_document();
}
