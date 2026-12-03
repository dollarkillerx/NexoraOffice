//! Bookmarks in the view: listing them, adding one over the selection,
//! removing one, going to one, and following a link to one.
//!
//! Adding and removing are edits like any other: one step of undo, refused
//! while an input method composes. Going to a bookmark moves the selection
//! (the caret for an empty bookmark) and scrolls there; it works in any
//! story the bookmark is in.

use aster_writer::Pos;
use aster_writer::edit::{self, BookmarkError, Selection};

use super::DocView;

/// A bookmark and where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BookmarkInfo {
    /// As the file spells it.
    pub name: String,
    /// Its name starts with `_`: Word's own (`_Toc…`), not offered to people.
    pub hidden: bool,
    /// It covers no text: a place.
    pub empty: bool,
    /// Where it starts and ends.
    pub range: (Pos, Pos),
    /// The page (counting from 0) its start is laid out on; `None` for one
    /// in a header, footer or note that is not on a page of its own, or not
    /// laid out.
    pub page: Option<usize>,
    /// It stands between blocks of the file (see
    /// [`aster_writer::edit::bookmark`]): it can be listed and gone to but
    /// not removed or moved.
    pub between_blocks: bool,
}

impl DocView {
    /// The bookmarks in reading order (the body first, then headers and
    /// footers, notes and text boxes); the hidden ones only with
    /// `include_hidden`.
    pub fn bookmarks(&self, include_hidden: bool) -> Vec<BookmarkInfo> {
        self.document
            .bookmarks()
            .into_iter()
            .filter(|bookmark| include_hidden || !bookmark.hidden)
            .map(|bookmark| BookmarkInfo {
                page: self.layout.page_of(&bookmark.start),
                empty: bookmark.start == bookmark.end,
                between_blocks: bookmark.between_blocks,
                hidden: bookmark.hidden,
                name: bookmark.name,
                range: (bookmark.start, bookmark.end),
            })
            .collect()
    }

    /// Whether a bookmark can be added now: there is a selection or a caret
    /// and no input method is composing.
    pub fn can_add_bookmark(&self) -> bool {
        self.compose.is_none() && !self.is_dragging() && self.sel.is_some()
    }

    /// Add the bookmark `name` over the selection (an empty bookmark at the
    /// caret when nothing is selected). A bookmark that has the name (any
    /// case) is moved here. `Ok(true)` when it was added, `Ok(false)` when
    /// nothing could be done now (see [`DocView::can_add_bookmark`]), and
    /// the reason as an error when the name is not allowed (see
    /// [`BookmarkError`]).
    pub fn add_bookmark(&mut self, name: &str) -> Result<bool, BookmarkError> {
        edit::bookmark::check_name(name)?;
        if !self.can_add_bookmark() {
            return Ok(false);
        }
        let Some(sel) = self.selection_value() else {
            return Ok(false);
        };
        let (from, to) = sel.ordered();
        let mut failure = None;
        let done = self.apply(None, true, |document, selection| {
            match edit::add_bookmark(document, name, &from, &to) {
                Ok(()) => Some(Selection::new(
                    selection.anchor.clone(),
                    selection.focus.clone(),
                )),
                Err(error) => {
                    failure = Some(error);
                    None
                }
            }
        });
        match failure {
            Some(error) => Err(error),
            None => Ok(done),
        }
    }

    /// Remove the bookmark `name` (any case); the text stays. `false` when
    /// there is none or an input method is composing.
    pub fn remove_bookmark(&mut self, name: &str) -> bool {
        if self.compose.is_some() || self.document.bookmark(name).is_none() {
            return false;
        }
        self.apply(None, true, |document, selection| {
            edit::remove_bookmark(document, name).then(|| selection.clone())
        })
    }

    /// Select the text of the bookmark `name` (any case), or put the caret
    /// at it when it is empty, and scroll there. Works in whatever story
    /// the bookmark is in. `false` when there is no such bookmark or an
    /// input method is composing.
    pub fn go_to_bookmark(&mut self, name: &str) -> bool {
        if self.compose.is_some() {
            return false;
        }
        let Some(bookmark) = self.document.bookmark(name) else {
            return false;
        };
        // The start is scrolled to first, so that the beginning of a long
        // bookmark is what shows.
        self.go_to(&bookmark.start);
        if bookmark.start != bookmark.end {
            self.set_selection(bookmark.start, bookmark.end);
        }
        true
    }

    /// Follow a link inside the document: `#name` goes to the bookmark as
    /// [`DocView::go_to_bookmark`] does. `false` for any other target (a
    /// web address, a file) and for a bookmark that is not there, so that
    /// the caller can say so or hand the target on.
    pub fn follow_internal_link(&mut self, target: &str) -> bool {
        match target.strip_prefix('#') {
            Some(name) if !name.is_empty() => self.go_to_bookmark(name),
            _ => false,
        }
    }
}
