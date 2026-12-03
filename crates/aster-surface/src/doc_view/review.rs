//! Tracked changes and comments in the view: showing them or not, listing
//! the comments and finding the one under a point, stepping from change to
//! change, accepting and rejecting.
//!
//! Changes are shown as Word shows them (see `aster_layout`): inserted text
//! underlined and deleted text struck through in a colour for each author,
//! a bar in the margin beside every line with a change, commented text on a
//! light background with a mark in the right margin. Switching markup off
//! lays the document out as if every change was accepted. The setting is the
//! view's, not the document's: it is not saved and undo does not touch it.
//!
//! **Recording.** With change tracking on ([`DocView::set_tracking`]) what
//! the user types, pastes and deletes is recorded as tracked changes by the
//! reviewer ([`DocView::set_reviewer`], [`DocView::set_review_date`]; the
//! view reads neither the clock nor the user's name, the shell supplies
//! both). Formatting, tables, pictures and the assistant's edits are not
//! recorded (see `aster_writer::edit::record`). Switching tracking on or
//! off, adding, changing and deleting comments, accepting and rejecting are
//! edits like any other, one step of undo, refused while an input method
//! composes.

use std::cell::RefCell;
use std::sync::Arc;

use aster_layout::Rect as PageRect;
use aster_writer::edit::{self, Selection};
use aster_writer::track::ChangeInfo;
use aster_writer::{Pos, Reviewer};

use super::DocView;

/// A comment and where it is.
#[derive(Clone, Debug, PartialEq)]
pub struct CommentInfo {
    /// What the document's markers refer to.
    pub id: i64,
    pub author: String,
    pub initials: String,
    /// As the file has it (`2024-05-01T09:30:00Z`).
    pub date: Option<String>,
    /// The comment's text, paragraphs on lines of their own.
    pub text: String,
    /// The text it is about: the two ends (equal when the text has gone).
    /// `None` for a comment no text refers to.
    pub range: Option<(Pos, Pos)>,
    /// The page the text starts on, and a rectangle of the first line of it
    /// on that page, in the page's points (a narrow one at the place when the
    /// range is empty). `None` when the text is not laid out on a page.
    pub page: Option<usize>,
    pub anchor: Option<PageRect>,
    /// The colour of the comment's author on the pages.
    pub color: [u8; 4],
    /// Its text can be changed here: it is plain text (a comment with
    /// pictures, tables or links in it is left as the file has it) and no
    /// input method is composing.
    pub can_edit: bool,
    /// It can be deleted (not while an input method composes). Deleting the
    /// first comment of a thread deletes its replies.
    pub can_delete: bool,
    /// The id of the first comment of the thread this one answers; `None`
    /// for a comment that starts a thread. Replies follow their first
    /// comment in [`DocView::comments`].
    pub parent: Option<i64>,
    /// The thread is marked resolved (the same for all its comments).
    pub resolved: bool,
    /// It can be answered (not while an input method composes).
    pub can_reply: bool,
}

/// What the view remembers between calls, for what is worked out from the
/// document: valid for one revision of it and one setting of markup.
#[derive(Default)]
pub(super) struct Review {
    cache: RefCell<Option<Cached>>,
    /// Who edits are recorded for, and comments are by.
    name: String,
    initials: String,
    /// The date the next change or comment gets, as the caller last said.
    date: Option<String>,
}

impl Review {
    /// The reviewer changes are recorded for; Word's "Author" when no name
    /// is known.
    pub(super) fn reviewer(&self) -> Reviewer {
        let name = if self.name.trim().is_empty() {
            "Author"
        } else {
            self.name.trim()
        };
        Reviewer::new(name, self.date.as_deref())
    }
}

struct Cached {
    revision: u64,
    markup: bool,
    comments: Arc<Vec<CommentInfo>>,
    changes: bool,
}

impl DocView {
    /// Tracked changes and comments are shown on the pages.
    pub fn show_markup(&self) -> bool {
        self.layouter.markup()
    }

    /// Show or hide tracked changes and comments. Hidden, the pages are
    /// those of the document with every change accepted. Returns whether it
    /// changed.
    pub fn set_show_markup(&mut self, on: bool) -> bool {
        if self.layouter.markup() == on {
            return false;
        }
        self.layouter.set_markup(on);
        let anchor = self.anchor();
        self.relayout();
        self.restore(anchor);
        self.shots.clear();
        self.band = None;
        self.clamp();
        self.touch();
        true
    }

    fn reviewed(&self) -> Arc<Vec<CommentInfo>> {
        self.review_cache().0
    }

    /// The comments and whether there are changes, worked out once for each
    /// revision of the document.
    fn review_cache(&self) -> (Arc<Vec<CommentInfo>>, bool) {
        let markup = self.layouter.markup();
        if let Some(c) = &*self.review.cache.borrow()
            && c.revision == self.revision
            && c.markup == markup
        {
            return (c.comments.clone(), c.changes);
        }
        let comments = Arc::new(self.collect_comments());
        let changes = self.document.has_changes();
        *self.review.cache.borrow_mut() = Some(Cached {
            revision: self.revision,
            markup,
            comments: comments.clone(),
            changes,
        });
        (comments, changes)
    }

    fn collect_comments(&self) -> Vec<CommentInfo> {
        let anchors = self.document.comment_anchors();
        let mut out: Vec<CommentInfo> = Vec::new();
        for anchor in &anchors {
            let Some(comment) = self.document.comment(anchor.id) else {
                continue;
            };
            let (page, rect) = self.anchor_rect(&anchor.start, &anchor.end);
            out.push(CommentInfo {
                id: comment.id,
                author: comment.author.clone(),
                initials: comment.initials.clone(),
                date: comment.date.clone(),
                text: comment.text(),
                range: Some((anchor.start.clone(), anchor.end.clone())),
                page,
                anchor: rect,
                color: self.layout.author_color(&comment.author),
                can_edit: self.can_edit_comment(comment.id),
                can_delete: self.compose.is_none(),
                parent: self.document.comment_parent(comment.id),
                resolved: self.document.comment_resolved(comment.id),
                can_reply: self.can_reply_comment(comment.id),
            });
        }
        // Comments no text refers to come last.
        for comment in &self.document.comments {
            if out.iter().any(|c| c.id == comment.id) {
                continue;
            }
            out.push(CommentInfo {
                id: comment.id,
                author: comment.author.clone(),
                initials: comment.initials.clone(),
                date: comment.date.clone(),
                text: comment.text(),
                range: None,
                page: None,
                anchor: None,
                color: self.layout.author_color(&comment.author),
                can_edit: self.can_edit_comment(comment.id),
                can_delete: self.compose.is_none(),
                parent: self.document.comment_parent(comment.id),
                resolved: self.document.comment_resolved(comment.id),
                can_reply: self.can_reply_comment(comment.id),
            });
        }
        // A reply follows the first comment of its thread.
        let has = |id: i64, list: &[CommentInfo]| list.iter().any(|c| c.id == id);
        let mut ordered: Vec<CommentInfo> = Vec::with_capacity(out.len());
        for c in out
            .iter()
            .filter(|c| c.parent.is_none_or(|p| !has(p, &out)))
        {
            ordered.push(c.clone());
            ordered.extend(out.iter().filter(|r| r.parent == Some(c.id)).cloned());
        }
        ordered
    }

    /// The page the range starts on and its first rectangle there.
    fn anchor_rect(&self, start: &Pos, end: &Pos) -> (Option<usize>, Option<PageRect>) {
        if start != end
            && let Some((page, rect)) = self.layout.selection(start, end).into_iter().next()
        {
            return (Some(page), Some(rect));
        }
        match self.layout.caret(start) {
            Some(caret) => (
                Some(caret.page),
                Some(PageRect::new(
                    caret.x,
                    caret.top,
                    caret.x + 1.0,
                    caret.top + caret.height,
                )),
            ),
            None => (None, None),
        }
    }

    /// The document's comments in the order of their text, with where each
    /// is on the pages.
    pub fn comments(&self) -> Vec<CommentInfo> {
        (*self.reviewed()).clone()
    }

    /// The document has tracked changes (to accept or reject, and to step
    /// through).
    pub fn has_tracked_changes(&self) -> bool {
        self.review_cache().1
    }

    /// The comment whose text or mark in the margin is under a point of the
    /// window (physical pixels); of nested ranges the innermost.
    pub fn comment_at(&self, x: f64, y: f64) -> Option<i64> {
        if !self.is_over_page(x, y) {
            return None;
        }
        let (page, px, py) = self.locate(x, y);
        let comments = self.reviewed();
        let margin = self.layout.page_info(page).map(|info| info.margin);
        let mut found: Option<&CommentInfo> = None;
        for comment in comments.iter() {
            let Some((start, end)) = &comment.range else {
                continue;
            };
            let on_text = start != end
                && self
                    .layout
                    .selection(start, end)
                    .iter()
                    .any(|(p, rect)| *p == page && rect.contains(px, py));
            // The mark is a few points right of the margin, on the first line.
            let on_mark = comment.page == Some(page)
                && margin.is_some_and(|m| px >= m.x1)
                && comment
                    .anchor
                    .is_some_and(|a| py >= a.y0 - 2.0 && py <= a.y1 + 2.0);
            if on_text || on_mark {
                // A later start is nested inside an earlier one.
                if found
                    .and_then(|f| f.range.as_ref())
                    .is_none_or(|(s, _)| s <= start)
                {
                    found = Some(comment);
                }
            }
        }
        found.map(|c| c.id)
    }

    /// Select the text of a comment and scroll to it. A comment whose text
    /// has gone has the caret put where it was.
    pub fn go_to_comment(&mut self, id: i64) -> bool {
        let Some((start, end)) = self
            .reviewed()
            .iter()
            .find(|c| c.id == id)
            .and_then(|c| c.range.clone())
        else {
            return false;
        };
        self.select_and_show(start, end)
    }

    /// Select the text between two places and bring it into view: the view
    /// scrolls only when the text is not all in the window already.
    fn select_and_show(&mut self, start: Pos, end: Pos) -> bool {
        if self.compose.is_none() && self.in_window(&start, &end) {
            return self.set_selection(start, end);
        }
        let moved = self.go_to(&start);
        let selected = self.set_selection(start, end);
        moved || selected
    }

    /// Whether the lines from `start` to `end` are wholly in the window.
    fn in_window(&self, start: &Pos, end: &Pos) -> bool {
        let rows = |pos: &Pos| {
            let caret = self
                .layout
                .caret_on(self.page_for(pos.path.story), pos)
                .or_else(|| self.layout.caret(pos))?;
            let top =
                self.page_rect(caret.page).y0 + f64::from(caret.top) * self.pixels_per_point();
            Some((top, top + f64::from(caret.height) * self.pixels_per_point()))
        };
        match (rows(start), rows(end)) {
            (Some((top, _)), Some((_, bottom))) => top >= 0.0 && bottom <= f64::from(self.height),
            _ => false,
        }
    }

    /// Every change in reading order.
    pub fn changes(&self) -> Vec<ChangeInfo> {
        self.document.changes()
    }

    /// Select the next change after the selection, and scroll to it; after
    /// the last, the first. `false` when there are no changes.
    pub fn next_change(&mut self) -> bool {
        self.step_change(true)
    }

    /// The change before the selection; before the first, the last.
    pub fn previous_change(&mut self) -> bool {
        self.step_change(false)
    }

    fn step_change(&mut self, forward: bool) -> bool {
        let changes = self.document.changes();
        let Some(sel) = self.selection_value() else {
            return false;
        };
        let (from, to) = sel.ordered();
        // After (or before) the selection as a whole: by where the change
        // starts, then where it ends.
        let key = |c: &ChangeInfo| (c.start.clone(), c.end.clone());
        let now = (from, to);
        let found = if forward {
            changes.iter().find(|c| key(c) > now).or(changes.first())
        } else {
            changes
                .iter()
                .rev()
                .find(|c| key(c) < now)
                .or(changes.last())
        };
        let Some((start, end)) = found.map(key) else {
            return false;
        };
        self.select_and_show(start, end)
    }

    /// Accept the changes the selection touches (those at the caret when
    /// there is no selection). One step of undo. `false` when there was
    /// nothing to accept.
    pub fn accept_changes(&mut self) -> bool {
        self.apply(None, true, |document, selection| {
            let (from, to) = selection.ordered();
            (edit::accept_in(document, &from, &to) > 0).then(|| settled(document, selection))
        })
    }

    /// Reject the changes the selection touches. A change of formatting
    /// whose old formatting the file did not give stays as it is.
    pub fn reject_changes(&mut self) -> bool {
        self.apply(None, true, |document, selection| {
            let (from, to) = selection.ordered();
            (edit::reject_in(document, &from, &to) > 0).then(|| settled(document, selection))
        })
    }

    /// Accept every change in the document.
    pub fn accept_all_changes(&mut self) -> bool {
        self.apply(None, true, |document, selection| {
            (edit::accept_all(document) > 0)
                .then(|| Selection::caret(edit::nearest_pos(document, &selection.focus)))
        })
    }

    /// Reject every change in the document.
    pub fn reject_all_changes(&mut self) -> bool {
        self.apply(None, true, |document, selection| {
            (edit::reject_all(document) > 0)
                .then(|| Selection::caret(edit::nearest_pos(document, &selection.focus)))
        })
    }

    // --- Recording ---

    /// Change tracking is on: what is typed and deleted is recorded.
    pub fn is_tracking(&self) -> bool {
        self.document.settings.track_changes
    }

    /// Turn change tracking on or off (the document's own switch, saved with
    /// it). One step of undo. `false` when nothing changed or an input
    /// method is composing.
    pub fn set_tracking(&mut self, on: bool) -> bool {
        if self.document.settings.track_changes == on {
            return false;
        }
        self.apply(None, true, |document, selection| {
            document.settings.track_changes = on;
            Some(selection.clone())
        })
    }

    /// Who edits are recorded for and comments are by: the name and the
    /// initials. Not an edit; it takes effect with the next one.
    pub fn set_reviewer(&mut self, name: &str, initials: &str) {
        self.review.name = name.to_owned();
        self.review.initials = initials.to_owned();
    }

    /// The reviewer's name and initials as last set.
    pub fn reviewer(&self) -> (&str, &str) {
        (&self.review.name, &self.review.initials)
    }

    /// The date the next recorded change or comment is made at, as the file
    /// format writes it (`2024-05-01T09:30:00Z`; the shell reads the clock).
    /// `None` records no date. Not an edit.
    pub fn set_review_date(&mut self, date: Option<&str>) {
        self.review.date = date.map(str::to_owned);
    }

    // --- Comments ---

    /// A comment can be added now: the selection (or caret) is in the body,
    /// and nothing is composing or being dragged.
    pub fn can_add_comment(&self) -> bool {
        self.compose.is_none()
            && !self.is_dragging()
            && self.new_marginal.is_none()
            && self
                .sel
                .as_ref()
                .is_some_and(|sel| edit::can_comment(&self.document, &sel.anchor, &sel.focus))
    }

    /// Add a comment on the selection, by the reviewer and at the date last
    /// set. With only a caret it is about the word the caret is in or at the
    /// end of (as in Word), or about the place when it is in none. The
    /// selection stays. One step of undo. Returns the comment's id, or
    /// `None` when there is nowhere to put one.
    pub fn add_comment(&mut self, text: &str) -> Option<i64> {
        if !self.can_add_comment() {
            return None;
        }
        let sel = self.selection_value()?;
        let (from, to) = sel.ordered();
        let (from, to) = if from == to {
            self.word_range_at(&from)
        } else {
            (from, to)
        };
        let reviewer = self.review.reviewer();
        let initials = self.review.initials.clone();
        let mut made = None;
        self.apply(None, true, |document, selection| {
            made = edit::add_comment(
                document,
                &from,
                &to,
                &reviewer.author,
                &initials,
                reviewer.date.as_deref(),
                text,
            );
            made.map(|_| selection.clone())
        });
        made
    }

    /// The word the caret is in, or ends; the caret itself when it is in
    /// none.
    fn word_range_at(&self, at: &Pos) -> (Pos, Pos) {
        let Some(paragraph) = self.document.paragraph(&at.path) else {
            return (at.clone(), at.clone());
        };
        let text = paragraph.text();
        let before = text
            .get(..at.offset)
            .and_then(|head| head.char_indices().next_back())
            .map(|(i, _)| i);
        for probe in [Some(at.offset), before].into_iter().flatten() {
            let (start, end) = self.unit_range(&Pos::new(at.path.clone(), probe), 2);
            let word = text.get(start.offset..end.offset).unwrap_or("");
            if start != end
                && at.offset >= start.offset
                && at.offset <= end.offset
                && word.chars().any(char::is_alphanumeric)
            {
                return (start, end);
            }
        }
        (at.clone(), at.clone())
    }

    /// The comment's text can be changed (it exists, has plain text only,
    /// and nothing is composing).
    pub fn can_edit_comment(&self, id: i64) -> bool {
        self.compose.is_none() && edit::can_edit_comment(&self.document, id)
    }

    /// Change the text of a comment. One step of undo. `false` when it
    /// cannot be changed or the text is the same.
    pub fn edit_comment(&mut self, id: i64, text: &str) -> bool {
        if !self.can_edit_comment(id) {
            return false;
        }
        self.apply(None, true, |document, selection| {
            edit::set_comment_text(document, id, text).then(|| selection.clone())
        })
    }

    /// A reply can be made to the comment (any comment of a thread).
    pub fn can_reply_comment(&self, id: i64) -> bool {
        self.compose.is_none() && edit::can_reply_comment(&self.document, id)
    }

    /// Answer a comment, by the reviewer and at the date last set. The reply
    /// is anchored on the first comment's range and joins its thread. One
    /// step of undo. Returns the reply's id.
    pub fn reply_comment(&mut self, id: i64, text: &str) -> Option<i64> {
        if !self.can_reply_comment(id) {
            return None;
        }
        let reviewer = self.review.reviewer();
        let initials = self.review.initials.clone();
        let mut made = None;
        self.apply(None, true, |document, selection| {
            made = edit::reply_comment(
                document,
                id,
                &reviewer.author,
                &initials,
                reviewer.date.as_deref(),
                text,
            );
            made.map(|_| selection.clone())
        });
        made
    }

    /// Mark the thread of the comment resolved or open again. One step of
    /// undo. `false` when it already was so, or there is no such comment.
    pub fn set_comment_resolved(&mut self, id: i64, resolved: bool) -> bool {
        if self.compose.is_some() {
            return false;
        }
        self.apply(None, true, |document, selection| {
            edit::set_comment_resolved(document, id, resolved).then(|| selection.clone())
        })
    }

    /// Delete a comment, its range marks and its reference with it (and the
    /// replies, when it is the first comment of a thread). One step of undo.
    pub fn delete_comment(&mut self, id: i64) -> bool {
        if self.compose.is_some() {
            return false;
        }
        self.apply(None, true, |document, selection| {
            edit::delete_comment(document, id).then(|| selection.clone())
        })
    }
}

/// The selection after changes were resolved: where its ends were, or the
/// nearest place that is still there (a rejected column or table, a merge
/// taken back).
fn settled(document: &aster_writer::Document, selection: &Selection) -> Selection {
    Selection {
        anchor: edit::nearest_pos(document, &selection.anchor),
        focus: edit::nearest_pos(document, &selection.focus),
    }
}
