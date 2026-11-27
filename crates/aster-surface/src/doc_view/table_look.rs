//! The look of table cells and of paragraphs in the view: shading, borders
//! and vertical alignment of cells, and the space round paragraphs.
//!
//! Each command is one step of undo, does nothing while an input method
//! composes, and works in the story the caret is in (cells of a table in a
//! header, a footer or a note too). What a table command acts on is the
//! selection: the block of cells between its ends, or the cell the caret is
//! in; the borders can also act on the whole table. The `can_` questions and
//! the `*_state` queries are for enabling menu items and putting check
//! marks in them.

use aster_writer::edit::{
    self, BorderLook, BorderPreset, BorderScope, BorderState, CellLook, SpacingState,
};
use aster_writer::{CellAlign, Pos, Twips};

use super::DocView;
use crate::text_surface::Rgba8;

/// Twips in a point.
const TWIPS_PT: f32 = 20.0;

/// What the paragraphs of the selection have of space and page breaks.
/// Points; `None` where the paragraphs differ.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ParagraphSpacing {
    pub before: Option<f32>,
    pub after: Option<f32>,
    pub page_break_before: Option<bool>,
}

fn points(twips: Option<Twips>) -> Option<f32> {
    twips.map(|t| t as f32 / TWIPS_PT)
}

fn twips(points: f32) -> Twips {
    if points.is_finite() {
        (points.clamp(0.0, edit::MAX_SPACING as f32 / TWIPS_PT) * TWIPS_PT).round() as Twips
    } else {
        0
    }
}

impl DocView {
    /// The ends of the selection (or the caret twice), in reading order.
    fn look_ends(&self) -> Option<(Pos, Pos)> {
        let sel = self.sel.as_ref()?;
        Some(if sel.anchor <= sel.focus {
            (sel.anchor.clone(), sel.focus.clone())
        } else {
            (sel.focus.clone(), sel.anchor.clone())
        })
    }

    /// The caret is in a table cell and nothing is composing: the cell
    /// commands below can be used.
    pub fn can_style_cells(&self) -> bool {
        if self.compose.is_some() || self.new_marginal.is_some() {
            return false;
        }
        self.look_ends()
            .is_some_and(|(from, _)| edit::cell_at(&self.document, &from).is_some())
    }

    /// What the selected cells look like, for the check marks of a menu;
    /// `None` outside tables.
    pub fn cell_look(&self) -> Option<CellLook> {
        let (from, to) = self.look_ends()?;
        edit::cell_look(&self.document, &from, &to)
    }

    /// Which border presets are in place on the selected cells, or on the
    /// whole table (`scope`).
    pub fn border_state(&self, scope: BorderScope) -> Option<BorderState> {
        let (from, to) = self.look_ends()?;
        edit::border_state(&self.document, &from, &to, scope)
    }

    /// Shade the selected cells with `fill` (`None` takes the shading away).
    /// One step of undo. False where nothing changed.
    pub fn set_cell_shading(&mut self, fill: Option<Rgba8>) -> bool {
        if !self.can_style_cells() {
            return false;
        }
        self.apply(None, true, |document, selection| {
            let (from, to) = selection.ordered();
            edit::set_cell_shading(document, &from, &to, fill).then(|| selection.clone())
        })
    }

    /// Put the content of the selected cells at the top, the middle or the
    /// bottom. One step of undo. False where nothing changed.
    pub fn set_cell_align(&mut self, align: CellAlign) -> bool {
        if !self.can_style_cells() {
            return false;
        }
        self.apply(None, true, |document, selection| {
            let (from, to) = selection.ordered();
            edit::set_cell_align(document, &from, &to, align).then(|| selection.clone())
        })
    }

    /// Set the lines `preset` names on the selected cells or the whole table
    /// (`scope`), as single lines `width` points wide (held to 0.25 to 6)
    /// of `color` (`None` for the text colour). One step of undo. False
    /// where nothing changed.
    pub fn set_cell_borders(
        &mut self,
        scope: BorderScope,
        preset: BorderPreset,
        width: f32,
        color: Option<Rgba8>,
    ) -> bool {
        if !self.can_style_cells() {
            return false;
        }
        let look = BorderLook {
            width: if width.is_finite() { width } else { 0.5 },
            color,
        };
        self.apply(None, true, |document, selection| {
            let (from, to) = selection.ordered();
            edit::set_cell_borders(document, &from, &to, scope, preset, &look)
                .then(|| selection.clone())
        })
    }

    // --- Paragraphs ---

    /// The space before and after the paragraphs of the selection (points)
    /// and whether they start a page, for the dialog and menu.
    pub fn paragraph_spacing(&self) -> ParagraphSpacing {
        let Some((from, to)) = self.look_ends() else {
            return ParagraphSpacing::default();
        };
        let SpacingState {
            before,
            after,
            page_break_before,
        } = edit::spacing_state(&self.document, &from, &to);
        ParagraphSpacing {
            before: points(before),
            after: points(after),
            page_break_before,
        }
    }

    /// Set the space before the paragraphs of the selection, in points
    /// (0 to 1584). One step of undo; false where nothing changed.
    pub fn set_space_before(&mut self, points: f32) -> bool {
        let space = twips(points);
        self.paragraph_edit(move |d, f, t| edit::set_space_before(d, f, t, space))
    }

    /// The same for the space after.
    pub fn set_space_after(&mut self, points: f32) -> bool {
        let space = twips(points);
        self.paragraph_edit(move |d, f, t| edit::set_space_after(d, f, t, space))
    }

    /// Make the paragraphs of the selection start on a new page (or not).
    /// Only in the body: a page break has no meaning in a header, a footer
    /// or a note. One step of undo; false where nothing changed.
    pub fn set_page_break_before(&mut self, on: bool) -> bool {
        if !self.active_story().is_body() {
            return false;
        }
        self.paragraph_edit(move |d, f, t| edit::set_page_break_before(d, f, t, on))
    }
}
