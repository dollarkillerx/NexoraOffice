//! Copying and pasting text with its looks and links.
//!
//! [`SlideView::copy`] and [`SlideView::paste`] move plain text, which is
//! what the system clipboard takes. Next to them the window keeps a
//! [`TextClip`] of the same copy: [`SlideView::copy_text_rich`] makes it,
//! [`SlideView::paste_text_rich`] puts it back with the runs' looks and links
//! and the paragraphs' properties. A paste of the window's own clip is used
//! only while the system clipboard still holds the clip's text; anything else
//! on the clipboard is pasted as plain text.

use aster_slides::clip::TextClip;

use super::{Selection, tables};
use crate::slide_view::SlideView;

impl SlideView {
    /// Whether text is selected that [`SlideView::copy_text_rich`] can take.
    pub fn can_copy_text_rich(&self) -> bool {
        matches!(&self.selection, Selection::Text { anchor, caret, .. } if anchor != caret)
    }

    /// The selected text as a clip (its runs and paragraphs as they are,
    /// without where they were read from), `None` when no text is selected.
    /// Nothing changes; for a cut the window then calls `copy(true)` (which
    /// takes the text out in one step) or `delete`.
    pub fn copy_text_rich(&mut self) -> Option<TextClip> {
        let Selection::Text {
            shape,
            anchor,
            caret,
            ..
        } = self.selection
        else {
            return None;
        };
        if anchor == caret {
            return None;
        }
        let body = self.body(shape)?;
        let paragraphs = body.fragment(anchor, caret);
        let text = body.text_in(anchor, caret);
        Some(TextClip::new(paragraphs, text, self.clip_id()))
    }

    /// Whether the clip can go in at the caret (or over the selected text,
    /// or over the text of a selected shape).
    pub fn can_paste_text_rich(&self, clip: &TextClip) -> bool {
        if clip.is_empty() || self.count() == 0 || self.strip_focus || self.is_composing() {
            return false;
        }
        match &self.selection {
            Selection::Text { .. } => true,
            Selection::Shape(shape) => self
                .presentation
                .slides
                .get(self.current)
                .and_then(|s| s.shapes.get(*shape))
                .is_some_and(|s| s.takes_text() && s.table.is_none()),
            _ => false,
        }
    }

    /// Put the clip in at the caret, replacing the selected text (with a
    /// shape selected: all its text). One step of undo. Links to slides of
    /// another presentation are left off (the text stays); links to slides
    /// that are gone too. `false` when nothing was pasted.
    pub fn paste_text_rich(&mut self, clip: &TextClip) -> bool {
        self.commit_preedit();
        if !self.can_paste_text_rich(clip) || !self.begin_typing() {
            return false;
        }
        let Selection::Text { shape, cell, .. } = self.selection else {
            return false;
        };
        let ids: std::collections::HashSet<u64> =
            self.presentation.slides.iter().map(|s| s.id).collect();
        let keep = |id: u64| ids.contains(&id);
        let clip = if clip.from_view == self.clip_id() {
            clip.clone().without_slide_links(Some(&keep))
        } else {
            clip.clone().without_slide_links(None)
        };
        self.goal_x = None;
        self.edit(None, move |slide, selection, _| {
            let Selection::Text { anchor, caret, .. } = selection.clone() else {
                return false;
            };
            let Some(body) = tables::text_of_mut(slide, shape, cell) else {
                return false;
            };
            let at = body.delete(anchor, caret);
            let at = body.insert_fragment(at, &clip.paragraphs);
            *selection = Selection::Text {
                shape,
                cell,
                anchor: at,
                caret: at,
            };
            true
        })
    }
}
