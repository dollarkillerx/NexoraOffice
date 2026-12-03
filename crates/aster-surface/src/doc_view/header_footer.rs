//! Options of headers and footers, the numbering of pages and page-number
//! fields in the view.
//!
//! These commands work for the section of the caret: the section the caret
//! is in while it is in the body, or the section of the page being edited
//! while it is in a header or footer (a header or footer that is only
//! entered, not made yet, included). They are refused (`false`, `None`, the
//! `can_` questions say no) in any other story (a note, a text box of the
//! body), and while an input method composes. Each is one step of undo; undo
//! brings back the selection the command was given in. What they do to the
//! model is in [`aster_writer::edit`] (`marginal.rs`, `page_number.rs`).
//!
//! The caret that is in a header or footer stays in the strip it was in: in
//! the story the page now shows there, or, where the page now shows none,
//! in a header or footer that is not made yet.

use aster_writer::edit::{self, PageNumbering, PageNumberingError, Selection};
use aster_writer::{Document, MarginalKind, MarginalSlot, PageField};

use super::DocView;

/// The header or footer being edited: which it is, and how it is tied to
/// the section before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MarginalPlace {
    pub kind: MarginalKind,
    /// Which of the section's headers (or footers) the page shows: the
    /// first page's, an even page's, or the ordinary one.
    pub slot: MarginalSlot,
    /// The section shows what the section before it shows ("same as
    /// previous"). The first section never does.
    pub linked: bool,
    /// The section can be linked to the one before: it is not the first.
    pub can_link: bool,
    /// The header or footer exists (a strip that was entered but has not
    /// been written in yet shows `false`).
    pub exists: bool,
}

/// What the header and footer options of the menu and the status bar show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeaderFooterOptions {
    /// The section, counted from 0 in the order of the document.
    pub section: usize,
    pub section_count: usize,
    /// The section's first page has headers and footers of its own.
    pub title_page: bool,
    /// Even pages have headers and footers of their own (a setting of the
    /// whole document).
    pub odd_even: bool,
    /// The header or footer the caret is in; `None` while the caret is in
    /// the body.
    pub editing: Option<MarginalPlace>,
}

/// Where the commands apply.
#[derive(Clone, Copy)]
struct Context {
    section: usize,
    /// The page of the strip being edited, or the page the caret is on.
    page: Option<usize>,
    /// The strip the caret is in and what it shows.
    editing: Option<(MarginalKind, MarginalSlot)>,
    /// The slot the page under the caret shows (the ordinary one when that
    /// is not known).
    slot: MarginalSlot,
}

impl DocView {
    fn options_context(&self) -> Option<Context> {
        if self.compose.is_some() {
            return None;
        }
        if let Some(new) = &self.new_marginal {
            return Some(Context {
                section: new.section,
                page: Some(new.page),
                editing: Some((new.kind, new.slot)),
                slot: new.slot,
            });
        }
        if self.in_marginal() {
            let page = self.marginal_page()?;
            let info = self.layout.page_info(page)?;
            let kind = self.marginal_kind()?;
            return Some(Context {
                section: info.section,
                page: Some(page),
                editing: Some((kind, info.slot)),
                slot: info.slot,
            });
        }
        if !self.active_story().is_body() {
            return None;
        }
        let section = self.current_section()?;
        let page = self.caret_geometry().map(|c| c.page);
        let slot = page
            .and_then(|p| self.layout.page_info(p))
            .filter(|info| info.section == section)
            .map_or(MarginalSlot::Default, |info| info.slot);
        Some(Context {
            section,
            page,
            editing: None,
            slot,
        })
    }

    /// The options of the section the caret is in (see the module
    /// documentation); `None` where they do not apply.
    pub fn header_footer_options(&self) -> Option<HeaderFooterOptions> {
        let ctx = self.options_context()?;
        let doc = &self.document;
        let editing = ctx.editing.map(|(kind, slot)| MarginalPlace {
            kind,
            slot,
            linked: edit::is_linked(doc, ctx.section, kind, slot),
            can_link: edit::can_link(doc, ctx.section),
            exists: edit::has_marginal(doc, ctx.section, kind, slot) && self.new_marginal.is_none(),
        });
        Some(HeaderFooterOptions {
            section: ctx.section,
            section_count: self.section_count(),
            title_page: edit::title_page(doc, ctx.section)?,
            odd_even: edit::different_odd_even(doc),
            editing,
        })
    }

    /// Run `change` on a copy of the document as one step of undo; `false`
    /// when it changes nothing. The selection stays where it is, except
    /// that a caret in a header or footer goes back to the strip it was in.
    fn marginal_command(&mut self, change: impl FnOnce(&mut Document, &Context) -> bool) -> bool {
        let Some(ctx) = self.options_context() else {
            return false;
        };
        // A strip that is only entered is not made by these commands: the
        // body selection is the one the edit is given.
        let entered = self.new_marginal.take();
        let in_strip = ctx.editing.is_some();
        let back = if in_strip && entered.is_none() {
            self.body_sel
                .clone()
                .map(|s| Selection::new(s.anchor, s.focus))
                .or_else(|| self.document.start().map(Selection::caret))
        } else {
            None
        };
        let done = self.apply(None, true, |document, selection| {
            change(document, &ctx).then(|| back.clone().unwrap_or_else(|| selection.clone()))
        });
        if !done {
            self.new_marginal = entered;
            return false;
        }
        if let (Some((kind, _)), Some(page)) = (ctx.editing, ctx.page) {
            self.new_marginal = None;
            self.enter_marginal(page, kind, None);
        }
        true
    }

    // --- Different first page, odd and even ---

    /// "Different first page" can be turned on or off for the section.
    pub fn can_set_title_page(&self) -> bool {
        self.options_context().is_some()
    }

    /// Turn "different first page" of the section on or off. False where
    /// [`DocView::can_set_title_page`] is, or when it is so already.
    pub fn set_title_page(&mut self, on: bool) -> bool {
        // What lives in the section's properties is recorded while tracking
        // (one change of the section); the strips themselves are not.
        let who = self.recorder();
        self.marginal_command(|document, ctx| {
            edit::record::tracked(document, who.as_ref(), |d| {
                edit::set_title_page(d, ctx.section, on)
            })
        })
    }

    /// "Different odd and even pages" can be turned on or off.
    pub fn can_set_different_odd_even(&self) -> bool {
        self.options_context().is_some()
    }

    /// Turn "different odd and even pages" on or off for the whole document.
    pub fn set_different_odd_even(&mut self, on: bool) -> bool {
        self.marginal_command(|document, _| edit::set_different_odd_even(document, on))
    }

    // --- Link to previous ---

    /// The header or footer being edited can be made the same as the one in
    /// the section before: the caret is in one, and its section is not the
    /// first and has one of its own.
    pub fn can_link_to_previous(&self) -> bool {
        let Some(ctx) = self.options_context() else {
            return false;
        };
        ctx.editing.is_some_and(|(kind, slot)| {
            edit::can_link(&self.document, ctx.section)
                && !edit::is_linked(&self.document, ctx.section, kind, slot)
        })
    }

    /// Make the header or footer being edited the same as the section
    /// before has (the section's own is taken away). False where
    /// [`DocView::can_link_to_previous`] is.
    pub fn link_to_previous(&mut self) -> bool {
        if !self.can_link_to_previous() {
            return false;
        }
        self.marginal_command(|document, ctx| {
            ctx.editing.is_some_and(|(kind, slot)| {
                edit::link_to_previous(document, ctx.section, kind, slot)
            })
        })
    }

    /// The header or footer being edited is the section before's, shown
    /// again, and can be given a copy of its own (not when it holds a shape or
    /// other graphic that a copy would lose when saved).
    pub fn can_unlink(&self) -> bool {
        let Some(ctx) = self.options_context() else {
            return false;
        };
        ctx.editing
            .is_some_and(|(kind, slot)| edit::can_unlink(&self.document, ctx.section, kind, slot))
    }

    /// Give the header or footer being edited a copy of its own, so that
    /// changes to it no longer change the earlier section's. False where
    /// [`DocView::can_unlink`] is.
    pub fn unlink(&mut self) -> bool {
        if !self.can_unlink() {
            return false;
        }
        self.marginal_command(|document, ctx| {
            ctx.editing
                .is_some_and(|(kind, slot)| edit::unlink(document, ctx.section, kind, slot))
        })
    }

    // --- Remove ---

    /// The section shows a header (or footer) on the page under the caret,
    /// which can be removed.
    pub fn can_remove_marginal(&self, kind: MarginalKind) -> bool {
        let Some(ctx) = self.options_context() else {
            return false;
        };
        edit::can_remove_marginal(&self.document, ctx.section, kind, ctx.slot)
    }

    /// Remove the header (or footer) the section shows on the page under the
    /// caret: the one of the slot the page takes. The section then shows
    /// none there; see [`aster_writer::edit`] (`marginal.rs`) for how a later
    /// section is made to show none. False where
    /// [`DocView::can_remove_marginal`] is.
    pub fn remove_marginal(&mut self, kind: MarginalKind) -> bool {
        self.marginal_command(|document, ctx| {
            edit::remove_marginal(document, ctx.section, kind, ctx.slot)
        })
    }

    /// The same as `remove_marginal(MarginalKind::Header)`.
    pub fn remove_header(&mut self) -> bool {
        self.remove_marginal(MarginalKind::Header)
    }

    /// The same as `remove_marginal(MarginalKind::Footer)`.
    pub fn remove_footer(&mut self) -> bool {
        self.remove_marginal(MarginalKind::Footer)
    }

    // --- Page numbers ---

    /// How the pages of the section are numbered; `None` where the commands
    /// do not apply.
    pub fn page_numbering(&self) -> Option<PageNumbering> {
        edit::page_numbering(&self.document, self.options_context()?.section)
    }

    /// The numbering of the section can be set.
    pub fn can_set_page_numbering(&self) -> bool {
        self.options_context().is_some()
    }

    /// Set the numbering of the section. `Ok(true)` when something changed,
    /// `Ok(false)` when nothing did (the section has it, or the command does
    /// not apply); `Err` with the reason when it is refused (a start over
    /// [`edit::MAX_PAGE_START`], or a format that is not one of
    /// [`edit::PAGE_NUMBER_FORMATS`] and not the one the section has).
    pub fn set_page_numbering(
        &mut self,
        numbering: PageNumbering,
    ) -> Result<bool, PageNumberingError> {
        let Some(ctx) = self.options_context() else {
            return Ok(false);
        };
        let mut probe = self.document.clone();
        edit::set_page_numbering(&mut probe, ctx.section, &numbering)?;
        let who = self.recorder();
        Ok(self.marginal_command(|document, ctx| {
            edit::record::tracked(document, who.as_ref(), |d| {
                matches!(
                    edit::set_page_numbering(d, ctx.section, &numbering),
                    Ok(true)
                )
            })
        }))
    }

    /// A page-number field can be put at the caret: in any story, while
    /// nothing composes.
    pub fn can_insert_page_field(&self) -> bool {
        self.compose.is_none()
    }

    /// A field at the caret that shows the page number, the number of pages
    /// or the number of pages of the section, in any story; the selection is
    /// replaced. One step of undo. In a header or footer that is not made
    /// yet, it is made.
    pub fn insert_page_field(&mut self, field: PageField) -> bool {
        if !self.can_insert_page_field() {
            return false;
        }
        let who = self.recorder();
        self.apply(None, false, |document, selection| {
            let at = Self::clear_range(document, selection, who.as_ref());
            Some(Selection::caret(edit::insert_page_number(
                document, &at, field,
            )))
        })
    }
}
