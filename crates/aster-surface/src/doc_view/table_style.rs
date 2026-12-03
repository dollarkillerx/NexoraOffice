//! Table styles in the view: the styles to offer, the style and the look
//! switches of the table the caret is in, giving a table another style and
//! setting its switches.
//!
//! The commands act on the table the selection starts in (the innermost
//! one). Each is one step of undo and does nothing (`Ok(false)`) while an
//! input method composes. They are not recorded as tracked changes. A
//! document made here has no table styles: the list is empty and a style is
//! refused with [`TableStyleError::UnknownStyle`].

use std::sync::Arc;

use aster_writer::edit::{self, LookPatch};

use super::DocView;

pub use aster_writer::edit::{LookPatch as TableLookChange, TableStyleError};
pub use aster_writer::table_style::TableLook;

/// What the table style list and the check boxes show.
#[derive(Clone, Debug, PartialEq)]
pub struct TableStyleDialog {
    /// The table's own style (`None` where it has none).
    pub style: Option<String>,
    /// The style in effect: the table's own, or the document's default one.
    pub effective: Option<String>,
    /// The six switches.
    pub look: TableLook,
    /// The styles to choose from, best first: id and name.
    pub styles: Vec<(String, String)>,
}

impl DocView {
    /// The caret is in a table, nothing is composing, and the document has
    /// table styles: the table style commands can be used.
    pub fn can_style_table(&self) -> bool {
        if self.compose.is_some() || self.new_marginal.is_some() {
            return false;
        }
        self.document.table_styles.get().is_some()
            && self
                .look_ends()
                .is_some_and(|(from, _)| edit::cell_at(&self.document, &from).is_some())
    }

    /// The table styles of the document to offer, best first: id and name.
    pub fn table_styles(&self) -> Vec<(String, String)> {
        edit::table_styles(&self.document)
            .into_iter()
            .map(|s| (s.id.to_string(), s.name))
            .collect()
    }

    /// The style and the switches of the table the selection starts in;
    /// `None` outside tables.
    pub fn table_style_state(&self) -> Option<TableStyleDialog> {
        let (from, _) = self.look_ends()?;
        let state = edit::table_style_of(&self.document, &from)?;
        Some(TableStyleDialog {
            style: state.style.map(|s| s.to_string()),
            effective: state.effective.map(|s| s.to_string()),
            look: state.look,
            styles: state
                .offered
                .into_iter()
                .map(|s| (s.id.to_string(), s.name))
                .collect(),
        })
    }

    /// Give the table the style `id` (`None` for the document's default
    /// one). `Ok(false)` where it has it, nothing can be changed (see
    /// [`DocView::can_style_table`]) or an input method composes. `Err`:
    /// `NotInTable`, `UnknownStyle`.
    pub fn set_table_style(&mut self, id: Option<&str>) -> Result<bool, TableStyleError> {
        let Some((from, _)) = self.look_ends() else {
            return Ok(false);
        };
        // The errors are given before the composing check, as for the
        // other style commands.
        if edit::cell_at(&self.document, &from).is_none() {
            return Err(TableStyleError::NotInTable);
        }
        if let Some(id) = id
            && !self
                .document
                .styles
                .get(id)
                .is_some_and(|s| s.kind == aster_writer::StyleKind::Table)
        {
            return Err(TableStyleError::UnknownStyle);
        }
        if !self.can_style_table() {
            return if self.document.table_styles.get().is_none() {
                Err(TableStyleError::UnknownStyle)
            } else {
                Ok(false)
            };
        }
        let id: Option<Arc<str>> = id.map(Arc::from);
        Ok(self.apply(None, true, |document, selection| {
            let (from, _) = selection.ordered();
            matches!(
                edit::set_table_style(document, &from, id.as_deref()),
                Ok(true)
            )
            .then(|| selection.clone())
        }))
    }

    /// Set the look switches of the table. `Ok(false)` where they are as
    /// asked, nothing can be changed or an input method composes. `Err`:
    /// `NotInTable`, `UnknownStyle` (the document has no table styles).
    pub fn set_table_look(&mut self, change: &LookPatch) -> Result<bool, TableStyleError> {
        let Some((from, _)) = self.look_ends() else {
            return Ok(false);
        };
        if edit::cell_at(&self.document, &from).is_none() {
            return Err(TableStyleError::NotInTable);
        }
        if self.document.table_styles.get().is_none() {
            return Err(TableStyleError::UnknownStyle);
        }
        if !self.can_style_table() {
            return Ok(false);
        }
        let change = *change;
        Ok(self.apply(None, true, |document, selection| {
            let (from, _) = selection.ordered();
            matches!(edit::set_table_look(document, &from, &change), Ok(true))
                .then(|| selection.clone())
        }))
    }
}
