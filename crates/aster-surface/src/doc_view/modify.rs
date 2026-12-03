//! Changing the document through the view: typing, Enter, deleting, Tab,
//! cut, copy and paste, undo and redo, and replace. Every change goes
//! through [`DocView::apply`]: the operation runs on a copy of the document,
//! the step is noted for undo, and the pages are laid out again.

use std::time::{Duration, Instant};

use aster_writer::edit::{self, Selection, StepKind, record};
use aster_writer::{Block, Break, Document, Path, Pos, Reviewer};

use super::compose::with_paragraph;
use super::hidden_caret::Clip;
use super::text::{
    floor_boundary, next_cluster, previous_cluster, sanitized, word_after, word_before,
};
use super::{DocView, Sel};

/// A pause this long ends a step of typing.
pub(super) const PAUSE: Duration = Duration::from_millis(1500);

/// How far one deletion goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// A grapheme cluster.
    Cluster,
    Word,
    /// To the start (Backspace) or end (Delete) of the line.
    Line,
}

impl DocView {
    // --- State ---

    /// The document differs from what it was when it was read or last
    /// saved. Undoing back to that state makes it so again that it is not
    /// modified. Comparing is cheap when most blocks are the very ones that
    /// were saved (they are shared), and is done once for a revision.
    pub fn is_modified(&self) -> bool {
        if self.revision == self.saved_revision {
            return false;
        }
        let Some(saved) = &self.saved else {
            return true;
        };
        if let Some((revision, modified)) = self.modified.get()
            && revision == self.revision
        {
            return modified;
        }
        let modified = !edit::same_content(&self.document, saved);
        self.modified.set(Some((self.revision, modified)));
        modified
    }

    /// Bumped by every change to the document, undo and redo included.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// What is in the document now is what the file holds.
    pub fn mark_saved(&mut self) {
        self.saved_revision = self.revision;
        self.saved = Some(self.document.clone());
    }

    /// The file holds `document`, which the view had at `revision`: what
    /// was written while edits went on. The view is modified exactly when
    /// it differs from `document`. Nothing else changes: the history stays.
    pub fn mark_saved_as(&mut self, document: Document, revision: u64) {
        self.saved_revision = revision;
        self.saved = Some(document);
        self.modified.set(None);
    }

    /// The document counts as changed (it came back from a recovery record).
    pub fn mark_unsaved(&mut self) {
        self.revision += 1;
        self.saved = None;
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    pub(super) fn selection_value(&self) -> Option<Selection> {
        self.sel
            .as_ref()
            .map(|sel| Selection::new(sel.anchor.clone(), sel.focus.clone()))
    }

    /// Make sure there is a paragraph to put the caret in: a file can have
    /// a body with none. Returns whether there is a caret afterwards.
    pub(super) fn ensure_paragraph(&mut self) -> bool {
        if self.sel.is_some() {
            return true;
        }
        if with_paragraph(&mut self.document) {
            self.relayout();
            self.sel = self.document.start().map(|start| Sel {
                anchor: start.clone(),
                focus: start,
            });
            self.touch();
        }
        self.sel.is_some()
    }

    /// Carry out an edit made by something other than the keyboard (the
    /// assistant): `edit` changes a copy of the document and says where the
    /// selection goes, or `None` when it changed nothing. One step of undo
    /// that never joins the typing around it; a step that leaves the
    /// document as it was is not made. Returns whether the document changed
    /// (false while an input method is composing or a picture is being
    /// resized).
    pub fn edit_document(
        &mut self,
        edit: impl FnOnce(&mut Document, &Selection) -> Option<Selection>,
    ) -> bool {
        self.apply(None, true, edit)
    }

    /// Like [`DocView::edit_document`], for an edit that is recorded as a
    /// tracked change when change tracking is on: `edit` gets `Some(who)`
    /// while the document's tracking switch is on (the reviewer and date are
    /// the caller's, not the view's) and `None` while it is off, and passes
    /// it on to the `edit::record::*` functions. The caller builds `who`
    /// with [`aster_writer::Reviewer::new`] (the author's name and the
    /// date, as the file format writes it).
    pub fn edit_document_as(
        &mut self,
        who: &Reviewer,
        edit: impl FnOnce(&mut Document, &Selection, Option<&Reviewer>) -> Option<Selection>,
    ) -> bool {
        let who = self.document.settings.track_changes.then(|| who.clone());
        self.apply(None, true, |document, selection| {
            edit(document, selection, who.as_ref())
        })
    }

    /// Like [`DocView::edit_document_as`], for the reviewer and date the
    /// view has (`set_reviewer`, `set_review_date`), as typing uses.
    pub fn edit_document_recorded(
        &mut self,
        edit: impl FnOnce(&mut Document, &Selection, Option<&Reviewer>) -> Option<Selection>,
    ) -> bool {
        let who = self.recorder();
        self.apply(None, true, |document, selection| {
            edit(document, selection, who.as_ref())
        })
    }

    /// Carry out an edit. `edit` changes a copy of the document and says
    /// where the selection goes, or `None` when it changed nothing. With
    /// `check`, an edit that leaves the document as it was is not a step.
    pub(super) fn apply(
        &mut self,
        kind: Option<StepKind>,
        check: bool,
        edit: impl FnOnce(&mut Document, &Selection) -> Option<Selection>,
    ) -> bool {
        // A drag that is going on finishes first.
        if self.compose.is_some() || self.is_dragging() || !self.ensure_paragraph() {
            return false;
        }
        let Some(old_selection) = self.selection_value() else {
            return false;
        };
        let before = self.document.clone();
        let mut document = before.clone();
        // Entered but not made yet: the header or footer is made now, and the
        // edit is made in it. What undo goes back to is the document without
        // it and the selection in the body.
        let mut selection = old_selection.clone();
        let mut base = None;
        if let Some(new) = self.new_marginal.clone() {
            let Some(story) = edit::ensure_marginal(&mut document, new.section, new.kind, new.slot)
            else {
                return false;
            };
            let Some(start) = document.story_start(story) else {
                return false;
            };
            selection = Selection::caret(start);
            base = Some(document.clone());
        }
        let Some(after) = edit(&mut document, &selection) else {
            return false;
        };
        // A note whose last reference the edit took away goes with it.
        edit::drop_notes_without_references(&before, &mut document);
        // Making the story is not a change a no-op edit may make.
        if check && document == base.unwrap_or_else(|| before.clone()) {
            return false;
        }
        if self.last_edit.is_some_and(|at| at.elapsed() > PAUSE) {
            self.history.seal();
        }
        self.history.record(&before, &old_selection, &after, kind);
        self.new_marginal = None;
        self.document = document;
        self.last_edit = Some(Instant::now());
        self.revision += 1;
        self.pending = None;
        self.goal_x = None;
        let fixed = (
            sanitized(&self.document, after.anchor),
            sanitized(&self.document, after.focus),
        );
        self.sel = match fixed {
            (Some(anchor), Some(focus)) => Some(Sel { anchor, focus }),
            _ => self.document.start().map(|start| Sel {
                anchor: start.clone(),
                focus: start,
            }),
        };
        self.keep_page();
        self.relayout();
        // Text boxes that fit their text have the height they are drawn with.
        self.sync_fitted_heights(&before);
        self.press = None;
        self.touch();
        self.reveal_caret();
        true
    }

    /// After the caret has moved by an edit or by undo: the page matters
    /// for headers and footers only, and they are on the page the caret was
    /// (or the first showing them).
    fn keep_page(&mut self) {
        if !self
            .sel
            .as_ref()
            .is_some_and(|s| s.focus.path.story.is_marginal())
        {
            self.page = None;
            self.body_sel = None;
        }
    }

    /// The caret after the selection is taken out (a caret stays).
    pub(super) fn clear_range(
        document: &mut Document,
        selection: &Selection,
        who: Option<&Reviewer>,
    ) -> Pos {
        let (from, to) = selection.ordered();
        if selection.is_caret() {
            from
        } else {
            // Taking out all the text of a bookmark takes the bookmark out
            // too, as Word does (typing over it, Delete, Backspace, cut);
            // not while the deletion is tracked: the text stays then.
            if who.is_none() {
                edit::remove_covered(document, &from, &to);
            }
            record::delete(document, who, &from, &to)
        }
    }

    /// Who the edits are recorded for: the reviewer, while change tracking
    /// is on; `None` when it is off.
    pub(super) fn recorder(&self) -> Option<Reviewer> {
        self.document
            .settings
            .track_changes
            .then(|| self.review.reviewer())
    }

    // --- Typing ---

    /// Type text: it replaces the selection. With only a caret it takes
    /// the look chosen for it, if any. Returns whether the document changed.
    pub fn type_text(&mut self, text: &str) -> bool {
        if text.is_empty() {
            return false;
        }
        // While an input method is composing, keys, typed text and commands
        // wait for it to end, as in the Markdown editor; only a commit
        // enters composed text.
        if self.compose.is_some() {
            return false;
        }
        // A text box that is selected is typed into, at the end of its text.
        self.enter_selected_text_box();

        let pending = self.pending.clone();
        let kind = if self.has_selection() {
            None
        } else {
            Some(StepKind::Typing)
        };
        let who = self.recorder();
        // With marks off, text typed next to hidden text is not hidden (the
        // run it would continue may be one).
        let marks = self.show_marks();
        self.apply(kind, false, |document, selection| {
            let at = Self::clear_range(document, selection, who.as_ref());
            let continues_hidden = !marks
                && document
                    .paragraph(&at.path)
                    .is_some_and(|p| p.look_at(at.offset).hidden);
            let look = (pending.is_some() || continues_hidden).then(|| {
                let mut look = document
                    .paragraph(&at.path)
                    .map(|p| p.look_at(at.offset).clone())
                    .unwrap_or_default();
                if continues_hidden {
                    look.hidden = false;
                }
                if let Some(patch) = &pending {
                    patch.apply(&mut look);
                }
                look
            });
            let end = record::insert_text(document, who.as_ref(), &at, text, look.as_ref());
            Some(Selection::caret(end))
        })
    }

    /// Enter: the selection goes and the paragraph is split.
    pub fn enter(&mut self) -> bool {
        // While an input method is composing, keys, typed text and commands
        // wait for it to end, as in the Markdown editor; only a commit
        // enters composed text.
        if self.compose.is_some() {
            return false;
        }
        if self.new_marginal.is_some() {
            return false;
        }
        // Enter on a selected text box goes into it and starts nothing.
        if self.enter_selected_text_box() {
            return true;
        }
        let who = self.recorder();
        self.apply(None, false, |document, selection| {
            let at = Self::clear_range(document, selection, who.as_ref());
            Some(Selection::caret(record::split_paragraph(
                document,
                who.as_ref(),
                &at,
            )))
        })
    }

    /// A line, page or column break. A page or column break has no meaning
    /// in a header, a footer, a note or a text box: false there.
    pub fn insert_break(&mut self, kind: Break) -> bool {
        if kind != Break::Line && !self.active_story().is_body() {
            return false;
        }
        // While an input method is composing, keys, typed text and commands
        // wait for it to end, as in the Markdown editor; only a commit
        // enters composed text.
        if self.compose.is_some() {
            return false;
        }
        if self.new_marginal.is_some() {
            return false;
        }
        let who = self.recorder();
        self.apply(None, false, |document, selection| {
            let at = Self::clear_range(document, selection, who.as_ref());
            Some(Selection::caret(record::insert_break(
                document,
                who.as_ref(),
                &at,
                kind,
            )))
        })
    }

    /// Backspace: the selection if there is one, else back by `unit`; at
    /// the start of a paragraph it leaves its list or joins the paragraph
    /// before.
    pub fn backspace(&mut self, unit: Unit) -> bool {
        // While an input method is composing, keys, typed text and commands
        // wait for it to end, as in the Markdown editor; only a commit
        // enters composed text.
        if self.compose.is_some() {
            return false;
        }
        // Deleting is for text that is there.
        if self.new_marginal.is_some() {
            return false;
        }
        let Some(sel) = self.sel.clone() else {
            return false;
        };
        let focus = sel.focus.clone();
        let page = self.page_for(focus.path.story);
        let target = if sel.anchor != sel.focus {
            None
        } else {
            let text = self
                .document
                .paragraph(&focus.path)
                .map(|p| p.text())
                .unwrap_or_default();
            let at = floor_boundary(&text, focus.offset);
            match unit {
                Unit::Cluster if at > 0 => Some(previous_cluster(&text, at)),
                Unit::Word => word_before(&text, at),
                Unit::Line => self
                    .layout
                    .line_start_on(page, &focus)
                    .filter(|start| start.path == focus.path && start.offset < at)
                    .map(|start| start.offset),
                _ => None,
            }
        };
        // Hidden text (marks off) is not deleted by a key: the range stops
        // at its edge, and next to it the caret only steps over it.
        let target = match target {
            Some(t) if sel.anchor == sel.focus => match self.clip_backward(&focus, t) {
                Clip::To(t) => Some(t),
                Clip::Skip(to) => {
                    let moved = self.set_sel(
                        Pos::new(focus.path.clone(), to),
                        Pos::new(focus.path.clone(), to),
                    );
                    return self.reveal_caret() || moved;
                }
            },
            other => other,
        };
        let kind = (unit == Unit::Cluster && target.is_some()).then_some(StepKind::DeleteBackward);
        let who = self.recorder();
        self.apply(kind, false, |document, selection| {
            if !selection.is_caret() {
                return Some(Selection::caret(Self::clear_range(
                    document,
                    selection,
                    who.as_ref(),
                )));
            }
            let at = selection.focus.clone();
            let pos = match target {
                Some(offset) => {
                    let from = Pos::new(at.path.clone(), offset);
                    if who.is_none() {
                        edit::remove_covered(document, &from, &at);
                    }
                    record::delete(document, who.as_ref(), &from, &at)
                }
                None => record::delete_backward(document, who.as_ref(), &at),
            };
            Some(Selection::caret(pos))
        })
    }

    /// Delete: the selection, else forward by `unit`; at the end of a
    /// paragraph the next one is joined.
    pub fn delete_forward(&mut self, unit: Unit) -> bool {
        // While an input method is composing, keys, typed text and commands
        // wait for it to end, as in the Markdown editor; only a commit
        // enters composed text.
        if self.compose.is_some() {
            return false;
        }
        if self.new_marginal.is_some() {
            return false;
        }
        let Some(sel) = self.sel.clone() else {
            return false;
        };
        let focus = sel.focus.clone();
        let page = self.page_for(focus.path.story);
        let target = if sel.anchor != sel.focus {
            None
        } else {
            let text = self
                .document
                .paragraph(&focus.path)
                .map(|p| p.text())
                .unwrap_or_default();
            let at = floor_boundary(&text, focus.offset);
            match unit {
                Unit::Cluster if at < text.len() => Some(next_cluster(&text, at)),
                Unit::Word => word_after(&text, at),
                Unit::Line => self
                    .layout
                    .line_end_on(page, &focus)
                    .filter(|end| end.path == focus.path && end.offset > at)
                    .map(|end| end.offset),
                _ => None,
            }
        };
        let target = match target {
            Some(t) if sel.anchor == sel.focus => match self.clip_forward(&focus, t) {
                Clip::To(t) => Some(t),
                Clip::Skip(to) => {
                    let moved = self.set_sel(
                        Pos::new(focus.path.clone(), to),
                        Pos::new(focus.path.clone(), to),
                    );
                    return self.reveal_caret() || moved;
                }
            },
            other => other,
        };
        let kind = (unit == Unit::Cluster && target.is_some()).then_some(StepKind::DeleteForward);
        let who = self.recorder();
        self.apply(kind, false, |document, selection| {
            if !selection.is_caret() {
                return Some(Selection::caret(Self::clear_range(
                    document,
                    selection,
                    who.as_ref(),
                )));
            }
            let at = selection.focus.clone();
            let caret = match target {
                Some(offset) => {
                    let to = Pos::new(at.path.clone(), offset);
                    if who.is_none() {
                        edit::remove_covered(document, &at, &to);
                    }
                    record::delete(document, who.as_ref(), &at, &to);
                    at
                }
                None => record::delete_forward(document, who.as_ref(), &at),
            };
            Some(Selection::caret(caret))
        })
    }

    /// Tab: in a list item at its start the item goes a level in (Shift
    /// out); in a table to the next cell (the previous with Shift), and in
    /// the last cell a row is added below and the caret goes into it; else a
    /// tab character (Shift does nothing).
    pub fn tab(&mut self, shift: bool) -> bool {
        // While an input method is composing, keys, typed text and commands
        // wait for it to end, as in the Markdown editor; only a commit
        // enters composed text.
        if self.compose.is_some() {
            return false;
        }
        let Some(sel) = self.sel.clone() else {
            return false;
        };
        if self.compose.is_some() {
            return false;
        }
        // In a header or footer not made yet a tab is a tab; the lists and
        // tables are the body's.
        if self.new_marginal.is_some() {
            return !shift && self.type_text("\t");
        }
        let focus = sel.focus.clone();
        let at_start_of_item = sel.anchor == sel.focus
            && focus.offset == 0
            && self
                .document
                .paragraph(&focus.path)
                .is_some_and(|p| p.props.list.is_some());
        if at_start_of_item {
            let delta = if shift { -1 } else { 1 };
            let who = self.recorder();
            return self.apply(None, true, |document, selection| {
                let (from, to) = selection.ordered();
                record::format(document, who.as_ref(), &from, &to, |d| {
                    edit::change_level(d, &from, &to, delta)
                });
                Some(selection.clone())
            });
        }
        if focus.path.in_cell().is_some() {
            return match self.cell_neighbour(&focus.path, !shift) {
                Some(target) => self.set_selection(target.clone(), target),
                None if !shift => self.add_row_after_last_cell(),
                None => false,
            };
        }
        if shift {
            return false;
        }
        self.type_text("\t")
    }

    /// The start of the paragraph in the cell after (or before) the one
    /// `path` is in, in reading order; merged-over cells are skipped.
    fn cell_neighbour(&self, path: &Path, forward: bool) -> Option<Pos> {
        let (table_path, row, cell, _) = path.in_cell()?;
        let table = self.document.block(&table_path)?.as_table()?;
        let mut cells = Vec::new();
        for (r, row) in table.rows.iter().enumerate() {
            for (c, cell) in row.cells.iter().enumerate() {
                if cell.merge != aster_writer::VMerge::Continue {
                    cells.push((r, c));
                }
            }
        }
        let here = cells.iter().position(|&rc| rc == (row, cell))?;
        let next = if forward {
            here.checked_add(1)?
        } else {
            here.checked_sub(1)?
        };
        let &(r, c) = cells.get(next)?;
        let target = &table.rows[r].cells[c];
        let (inner, _) = aster_writer::paragraphs_of(&target.blocks)
            .into_iter()
            .next()?;
        let mut steps = table_path.steps.clone();
        steps.extend([r as u32, c as u32]);
        steps.extend(inner.steps);
        Some(Pos::new(table_path.with_steps(steps), 0))
    }

    // --- Clipboard ---

    /// What a copy keeps besides the text: the selected paragraphs with
    /// their formatting, for pasting into a Writer document.
    pub fn selected_fragment(&self) -> Option<Vec<Block>> {
        let (a, b) = self.selection()?;
        let blocks = edit::fragment(&self.document, a, b);
        (!blocks.is_empty()).then_some(blocks)
    }

    /// Take the selection out and give it: its text and its fragment.
    pub fn cut(&mut self) -> Option<(String, Option<Vec<Block>>)> {
        // While an input method is composing, keys, typed text and commands
        // wait for it to end, as in the Markdown editor; only a commit
        // enters composed text.
        if self.compose.is_some() {
            return None;
        }
        if !self.has_selection() {
            return None;
        }
        let text = self.selected_text();
        let fragment = self.selected_fragment();
        let who = self.recorder();
        self.apply(None, false, |document, selection| {
            Some(Selection::caret(Self::clear_range(
                document,
                selection,
                who.as_ref(),
            )))
        });
        Some((text, fragment))
    }

    /// Paste plain text: it replaces the selection; line breaks start
    /// paragraphs, tabs are tabs.
    pub fn paste_text(&mut self, text: &str) -> bool {
        // While an input method is composing, keys, typed text and commands
        // wait for it to end, as in the Markdown editor; only a commit
        // enters composed text.
        if self.compose.is_some() {
            return false;
        }
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if text.is_empty() {
            return false;
        }
        let who = self.recorder();
        self.apply(None, false, |document, selection| {
            let at = Self::clear_range(document, selection, who.as_ref());
            Some(Selection::caret(record::insert_text(
                document,
                who.as_ref(),
                &at,
                &text,
                None,
            )))
        })
    }

    /// Paste what [`DocView::selected_fragment`] gave, formatting and all.
    pub fn paste_fragment(&mut self, blocks: &[Block]) -> bool {
        // While an input method is composing, keys, typed text and commands
        // wait for it to end, as in the Markdown editor; only a commit
        // enters composed text.
        if self.compose.is_some() {
            return false;
        }
        if blocks.is_empty() {
            return false;
        }
        let who = self.recorder();
        self.apply(None, false, |document, selection| {
            let at = Self::clear_range(document, selection, who.as_ref());
            Some(Selection::caret(record::insert_fragment(
                document,
                who.as_ref(),
                &at,
                blocks,
            )))
        })
    }

    /// Paste a fragment that was copied in another document: what that
    /// document's file alone holds and this saver cannot write is left out
    /// first ([`edit::for_other_document`]). Returns whether anything was
    /// pasted and how many objects were left out; `(false, 0)` while an input
    /// method composes (the command is refused). A fragment with nothing left
    /// pastes nothing and does not touch the selection.
    pub fn paste_foreign_fragment(&mut self, blocks: &[Block]) -> (bool, usize) {
        if self.compose.is_some() {
            return (false, 0);
        }
        let made = edit::for_other_document(blocks);
        let pasted = self.paste_fragment(&made.blocks);
        (pasted, made.removed)
    }

    // --- Undo ---

    pub fn undo(&mut self) -> bool {
        // While an input method is composing, keys, typed text and commands
        // wait for it to end, as in the Markdown editor; only a commit
        // enters composed text.
        if self.compose.is_some() || self.is_dragging() {
            return false;
        }

        match self.history.undo(&self.document) {
            Some((document, selection)) => {
                self.restore_step(document, selection);
                true
            }
            None => false,
        }
    }

    pub fn redo(&mut self) -> bool {
        // While an input method is composing, keys, typed text and commands
        // wait for it to end, as in the Markdown editor; only a commit
        // enters composed text.
        if self.compose.is_some() || self.is_dragging() {
            return false;
        }

        match self.history.redo(&self.document) {
            Some((document, selection)) => {
                self.restore_step(document, selection);
                true
            }
            None => false,
        }
    }

    fn restore_step(&mut self, document: Document, selection: Selection) {
        self.document = document;
        self.revision += 1;
        self.pending = None;
        self.goal_x = None;
        let fix = |pos: Pos| sanitized(&self.document, pos);
        self.sel = match (fix(selection.anchor), fix(selection.focus)) {
            (Some(anchor), Some(focus)) => Some(Sel { anchor, focus }),
            _ => self.document.start().map(|start| Sel {
                anchor: start.clone(),
                focus: start,
            }),
        };
        self.find = None;
        self.new_marginal = None;
        self.keep_page();
        self.relayout();
        self.press = None;
        self.touch();
        self.reveal_caret();
    }

    /// End the step of typing that is going on: the next typed text is a
    /// step of its own.
    pub fn seal_history(&mut self) {
        self.history.seal();
    }

    // --- Replace ---

    /// Replace the current match of the search with `with`. One step of
    /// undo. The search is made again afterwards.
    pub fn replace_current(&mut self, with: &str) -> bool {
        // While an input method is composing, keys, typed text and commands
        // wait for it to end, as in the Markdown editor; only a commit
        // enters composed text.
        if self.compose.is_some() {
            return false;
        }
        let Some((start, end)) = self
            .current_hit()
            .and_then(|i| self.hit(i))
            .map(|(a, b)| (a.clone(), b.clone()))
        else {
            return false;
        };
        let query = self.find_query().cloned();
        let with = with.replace(['\n', '\r'], " ");
        let who = self.recorder();
        let done = self.apply(None, false, |document, _| {
            let look = look_for(document, &start);
            record::delete(document, who.as_ref(), &start, &end);
            let at = record::insert_text(document, who.as_ref(), &start, &with, look.as_ref());
            Some(Selection::caret(at))
        });
        if done && let Some(query) = query {
            self.set_find(query);
            if let Some(next) = self.current_hit() {
                self.go_to_hit(next);
            }
        }
        done
    }

    /// Replace every match with `with`, as one step of undo. Returns how
    /// many there were.
    pub fn replace_all(&mut self, with: &str) -> usize {
        // While an input method is composing, keys, typed text and commands
        // wait for it to end, as in the Markdown editor; only a commit
        // enters composed text.
        if self.compose.is_some() {
            return 0;
        }
        let matches: Vec<(Pos, Pos)> = (0..self.hit_count())
            .filter_map(|i| self.hit(i).map(|(a, b)| (a.clone(), b.clone())))
            .collect();
        if matches.is_empty() {
            return 0;
        }
        let query = self.find_query().cloned();
        let with = with.replace(['\n', '\r'], " ");
        let count = matches.len();
        let who = self.recorder();
        let done = self.apply(None, false, |document, selection| {
            // From the last to the first: places before are not moved.
            for (start, end) in matches.iter().rev() {
                let look = look_for(document, start);
                record::delete(document, who.as_ref(), start, end);
                record::insert_text(document, who.as_ref(), start, &with, look.as_ref());
            }
            Some(Selection::caret(selection.focus.clone()))
        });
        if let Some(query) = query {
            self.set_find(query);
        }
        if done { count } else { 0 }
    }
}

/// The look of the first character of the match at `start`, so that the
/// replacement looks like what it replaces.
fn look_for(document: &Document, start: &Pos) -> Option<aster_writer::RunLook> {
    let paragraph = document.paragraph(&start.path)?;
    let text = paragraph.text();
    let at = floor_boundary(&text, start.offset);
    let first = text[at..].chars().next().map_or(0, char::len_utf8);
    Some(paragraph.look_at(at + first).clone())
}
