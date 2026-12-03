//! Page setup, section breaks and endnotes in the view.
//!
//! Each command is one step of undo, does nothing while an input method
//! composes (the `can_` questions say no then), and works on the body only:
//! the page setup is of the section the caret is in, a break cuts the
//! paragraph at the caret (the selection is replaced), and the caret has to
//! be in a paragraph of the body that is not in a table. See
//! [`aster_writer::edit`] (`page.rs`) for what a setup holds, the limits it is
//! held to and what a section break makes.

use aster_writer::edit::{
    self, PageScope, PageSetup, PageSetupError, SectionBreak, record, validate_page_setup,
};

use super::DocView;

impl DocView {
    /// The caret is in a place where page setup, section breaks and
    /// endnotes apply: in the body, with nothing composing.
    fn in_plain_body(&self) -> bool {
        self.compose.is_none() && self.new_marginal.is_none() && self.active_story().is_body()
    }

    /// The index (in the document's sections, first to last) of the section
    /// the caret is in; `None` outside the body.
    pub fn current_section(&self) -> Option<usize> {
        let pos = self.caret_pos()?;
        edit::section_at(&self.document, &pos.path)
    }

    /// How many sections the document has.
    pub fn section_count(&self) -> usize {
        self.document.sections().len()
    }

    /// What the Page Setup dialog shows for the section the caret is in, in
    /// twips; `None` outside the body.
    pub fn page_setup(&self) -> Option<PageSetup> {
        edit::page_setup(&self.document, self.current_section()?)
    }

    /// What the dialog shows for the section with this index.
    pub fn page_setup_of(&self, section: usize) -> Option<PageSetup> {
        edit::page_setup(&self.document, section)
    }

    /// Whether [`DocView::set_page_setup`] can be used now.
    pub fn can_set_page_setup(&self) -> bool {
        self.in_plain_body()
    }

    /// Give the section `scope` names (see [`DocView::current_section`]) or
    /// every section the page setup `setup`. One step of undo. `Ok(true)`
    /// when something changed, `Ok(false)` when nothing did (the sections
    /// already had it, an input method is composing, or the caret is not in
    /// the body); `Err` with the reason when the setup is out of limits,
    /// whatever else holds, and nothing changes then.
    pub fn set_page_setup(
        &mut self,
        scope: PageScope,
        setup: PageSetup,
    ) -> Result<bool, PageSetupError> {
        validate_page_setup(&setup)?;
        if !self.in_plain_body() {
            return Ok(false);
        }
        if let PageScope::Section(index) = scope
            && index >= self.section_count()
        {
            return Err(PageSetupError::NoSuchSection);
        }
        let who = self.recorder();
        Ok(self.apply(None, true, |document, selection| {
            matches!(
                edit::record::tracked(document, who.as_ref(), |d| edit::set_page_setup(
                    d, scope, &setup
                )),
                Ok(true)
            )
            .then(|| selection.clone())
        }))
    }

    /// A section break can be made at the caret: it is in a paragraph of
    /// the body that is not in a table, and nothing is composing.
    pub fn can_insert_section_break(&self) -> bool {
        self.in_plain_body()
            && self
                .caret_pos()
                .is_some_and(|pos| pos.path.steps.len() == 1)
    }

    /// A section break at the caret (the selection goes first): the text
    /// before it ends a new section like the one the caret is in, the text
    /// after it goes on in that one, starting as `start` says (a next-page
    /// break, a continuous one, or one that starts on an even or odd page).
    /// The caret goes to the start of the text after the break. One step of
    /// undo. False where [`DocView::can_insert_section_break`] is.
    pub fn insert_section_break(&mut self, start: SectionBreak) -> bool {
        if !self.can_insert_section_break() {
            return false;
        }
        let who = self.recorder();
        self.apply(None, true, |document, selection| {
            let at = Self::clear_range(document, selection, who.as_ref());
            record::insert_section_break(document, who.as_ref(), &at, start)
        })
    }

    /// There is a section break to take out at the caret: the paragraph the
    /// caret is in ends a section (carries a section break), or, if it does
    /// not, the body paragraph directly before it does. The second case is
    /// the caret right after inserting a break, in the first paragraph of the
    /// new section.
    pub fn has_section_break(&self) -> bool {
        self.in_plain_body()
            && self
                .caret_pos()
                .is_some_and(|pos| edit::section_break_for(&self.document, &pos.path).is_some())
    }

    /// Take out the section break at the caret (see
    /// [`DocView::has_section_break`]): the text before it joins the section
    /// after it. One step of undo, the selection kept. False where
    /// [`DocView::has_section_break`] is.
    pub fn remove_section_break(&mut self) -> bool {
        if !self.has_section_break() {
            return false;
        }
        let who = self.recorder();
        self.apply(None, true, |document, selection| {
            record::remove_section_break(document, who.as_ref(), &selection.focus.path)
                .then(|| selection.clone())
        })
    }

    /// An endnote can be made at the caret (the same as a footnote: in the
    /// body, with nothing composing).
    pub fn can_insert_endnote(&self) -> bool {
        self.in_plain_body()
    }

    /// An endnote at the caret: the reference goes in the text and the caret
    /// goes into the new note, which is in the document's endnotes. The
    /// selection is replaced. One step of undo.
    pub fn insert_endnote(&mut self) -> bool {
        if !self.can_insert_endnote() {
            return false;
        }
        let who = self.recorder();
        self.apply(None, false, |document, selection| {
            let at = Self::clear_range(document, selection, who.as_ref());
            edit::insert_endnote(document, &at)
        })
    }
}
