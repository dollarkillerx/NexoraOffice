//! Paragraph borders and shading for the selection: what they are (with
//! mixed parts reported) and one command that sets any of them. See
//! [`aster_writer::edit::para_border`] for the lines, styles and limits.
//!
//! The command is one step of undo, does nothing while an input method
//! composes, and while changes are tracked it is a paragraph formatting
//! change (`w:pPrChange`) like the other paragraph settings.

use aster_writer::edit::{self, ParaBorderError, ParaBorderPatch, ParaBorderState, record};

use super::DocView;

impl DocView {
    /// Whether [`DocView::set_paragraph_borders`] can be used now: there is a
    /// selection or caret in a paragraph and nothing is composing or being
    /// dragged.
    pub fn can_set_paragraph_borders(&self) -> bool {
        self.compose.is_none()
            && self.new_marginal.is_none()
            && !self.is_dragging()
            && self.look_ends().is_some()
    }

    /// The borders and the shading of the paragraphs of the selection (the
    /// caret's paragraph for a caret); every part mixed when there is no
    /// selection.
    pub fn paragraph_borders(&self) -> ParaBorderState {
        let Some((from, to)) = self.look_ends() else {
            return ParaBorderState::default();
        };
        edit::para_border::border_state(&self.document, &from, &to)
    }

    /// Set the parts of `patch` that are set on every paragraph of the
    /// selection, as one step of undo. `Ok(true)` when something changed;
    /// `Ok(false)` when nothing did (the paragraphs already had it, or the
    /// command cannot be used now); `Err` with the line and the number that
    /// is out of range, changing nothing, whatever else holds.
    pub fn set_paragraph_borders(
        &mut self,
        patch: ParaBorderPatch,
    ) -> Result<bool, ParaBorderError> {
        edit::para_border::validate(&patch)?;
        if !self.can_set_paragraph_borders() {
            return Ok(false);
        }
        let who = self.recorder();
        Ok(self.apply(None, true, |document, selection| {
            let (from, to) = selection.ordered();
            let mut changed = false;
            record::format(document, who.as_ref(), &from, &to, |d| {
                changed = matches!(
                    edit::para_border::set_borders(d, &from, &to, &patch),
                    Ok(true)
                );
            });
            changed.then(|| selection.clone())
        }))
    }
}
