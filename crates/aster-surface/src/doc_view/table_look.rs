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

use aster_writer::edit::record;
use aster_writer::edit::{
    self, BorderLook, BorderPreset, BorderScope, BorderState, CellLook, SpacingState,
};
use aster_writer::{Align, CellAlign, Pos, RowHeight, Twips};

use super::DocView;
use crate::text_surface::Rgba8;

/// Twips in a point.
const TWIPS_PT: f32 = 20.0;

/// How the height of a row is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowRule {
    /// As high as the content needs.
    Auto,
    AtLeast,
    Exactly,
}

/// The sizes of the cells of a scope, in points, for the dialog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellSizes {
    /// The width of the grid columns the cells cover; `None` where they
    /// differ.
    pub column_width: Option<f32>,
    /// How the rows' height is held; `None` where the rows differ in rule
    /// or height. With the rule, `row_height` is the number (0 for `Auto`).
    pub row_rule: Option<RowRule>,
    pub row_height: Option<f32>,
}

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
    pub(super) fn look_ends(&self) -> Option<(Pos, Pos)> {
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
        let who = self.recorder();
        self.apply(None, true, |document, selection| {
            let (from, to) = selection.ordered();
            record::tracked(document, who.as_ref(), |d| {
                edit::set_cell_shading(d, &from, &to, fill)
            })
            .then(|| selection.clone())
        })
    }

    /// Put the content of the selected cells at the top, the middle or the
    /// bottom. One step of undo. False where nothing changed.
    pub fn set_cell_align(&mut self, align: CellAlign) -> bool {
        if !self.can_style_cells() {
            return false;
        }
        let who = self.recorder();
        self.apply(None, true, |document, selection| {
            let (from, to) = selection.ordered();
            record::tracked(document, who.as_ref(), |d| {
                edit::set_cell_align(d, &from, &to, align)
            })
            .then(|| selection.clone())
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
        let who = self.recorder();
        self.apply(None, true, |document, selection| {
            let (from, to) = selection.ordered();
            record::tracked(document, who.as_ref(), |d| {
                edit::set_cell_borders(d, &from, &to, scope, preset, &look)
            })
            .then(|| selection.clone())
        })
    }

    // --- The whole table ---

    /// What the cells of `scope` look like (the selected cells, or the whole
    /// table the caret is in), for the check marks of a menu: the shading
    /// (`Some(None)` for none in any cell, `None` where cells differ), the
    /// vertical alignment, and for each border preset whether the cells
    /// have it now (see [`BorderState`]: false for every preset where the
    /// cells differ). `None` outside tables.
    pub fn cell_look_of(&self, scope: BorderScope) -> Option<CellLook> {
        let (from, to) = self.look_ends()?;
        edit::cell_look_in(&self.document, &from, &to, scope)
    }

    /// Shade the cells of `scope` with `fill`, any colour (`None` takes the
    /// shading away). One step of undo. False where nothing changed.
    pub fn set_shading(&mut self, scope: BorderScope, fill: Option<Rgba8>) -> bool {
        if !self.can_style_cells() {
            return false;
        }
        let who = self.recorder();
        self.apply(None, true, |document, selection| {
            let (from, to) = selection.ordered();
            record::tracked(document, who.as_ref(), |d| {
                edit::set_shading(d, &from, &to, scope, fill)
            })
            .then(|| selection.clone())
        })
    }

    /// How the table the caret is in sits between the margins; `None`
    /// outside tables.
    pub fn table_align(&self) -> Option<Align> {
        let (from, _) = self.look_ends()?;
        edit::table_align(&self.document, &from)
    }

    /// Put the table the caret is in left, in the middle or right (any other
    /// alignment is refused). One step of undo. False where nothing changed.
    pub fn set_table_align(&mut self, align: Align) -> bool {
        if !self.can_style_cells() {
            return false;
        }
        let who = self.recorder();
        self.apply(None, true, |document, selection| {
            let (from, _) = selection.ordered();
            record::tracked(document, who.as_ref(), |d| {
                edit::set_table_align(d, &from, align)
            })
            .then(|| selection.clone())
        })
    }

    /// There are two or more grid columns in `scope` to make equally wide:
    /// [`DocView::distribute_columns`] has something to act on (it may
    /// still change nothing if they are even already).
    pub fn can_distribute_columns(&self, scope: BorderScope) -> bool {
        self.can_style_cells()
            && self
                .look_ends()
                .and_then(|(from, to)| edit::column_widths(&self.document, &from, &to, scope))
                .is_some_and(|widths| widths.len() >= 2)
    }

    /// There are two or more rows in `scope` to make equally high.
    pub fn can_distribute_rows(&self, scope: BorderScope) -> bool {
        self.can_style_cells()
            && self
                .look_ends()
                .and_then(|(from, to)| edit::row_heights(&self.document, &from, &to, scope))
                .is_some_and(|heights| heights.len() >= 2)
    }

    /// Make the columns of `scope` equally wide: the grid columns the
    /// selected cells cover (two or more of them) or all of the table's,
    /// sharing the width they have together. One step of undo. False where
    /// nothing changed.
    pub fn distribute_columns(&mut self, scope: BorderScope) -> bool {
        if !self.can_style_cells() {
            return false;
        }
        self.apply(None, true, |document, selection| {
            let (from, to) = selection.ordered();
            edit::distribute_columns(document, &from, &to, scope).then(|| selection.clone())
        })
    }

    /// Make the rows of `scope` (two or more) equally high: each at least
    /// as high as the rows are on average now, as laid out. One step of
    /// undo. False where nothing changed.
    pub fn distribute_rows(&mut self, scope: BorderScope) -> bool {
        if !self.can_style_cells() {
            return false;
        }
        let Some((from, to)) = self.look_ends() else {
            return false;
        };
        let Some((table, first, last)) = edit::block_rows(&self.document, &from, &to, scope) else {
            return false;
        };
        let mut total = 0.0_f32;
        for page in 0..self.page_count() {
            for grid in self.layout.table_grids(page).filter(|g| g.table == table) {
                total += grid
                    .rows
                    .iter()
                    .filter(|r| r.starts && !r.repeat && (first..=last).contains(&r.row))
                    .map(|r| r.height)
                    .sum::<f32>();
            }
        }
        let total = (total * TWIPS_PT).round().clamp(0.0, 1.0e9) as Twips;
        self.apply(None, true, |document, selection| {
            let (from, to) = selection.ordered();
            edit::distribute_rows(document, &from, &to, scope, total).then(|| selection.clone())
        })
    }

    /// The sizes the cells of `scope` have, for the dialog; `None` outside
    /// tables.
    pub fn cell_sizes(&self, scope: BorderScope) -> Option<CellSizes> {
        let (from, to) = self.look_ends()?;
        let widths = edit::column_widths(&self.document, &from, &to, scope)?;
        let heights = edit::row_heights(&self.document, &from, &to, scope)?;
        let first = widths.first().copied();
        let column_width = first
            .filter(|w| widths.iter().all(|x| x == w))
            .map(|w| w as f32 / TWIPS_PT);
        let rule_of = |h: &RowHeight| match h {
            RowHeight::Auto => (RowRule::Auto, 0),
            RowHeight::AtLeast(t) => (RowRule::AtLeast, *t),
            RowHeight::Exactly(t) => (RowRule::Exactly, *t),
        };
        let first_row = heights.first().map(rule_of);
        let same_row = first_row.filter(|f| heights.iter().all(|h| rule_of(h) == *f));
        Some(CellSizes {
            column_width,
            row_rule: same_row.map(|(rule, _)| rule),
            row_height: same_row.map(|(_, t)| t as f32 / TWIPS_PT),
        })
    }

    /// Give every grid column of `scope` the width `width` points (at least a
    /// sixth of an inch; the table changes in width, up to 22 inches). One
    /// step of undo. False where nothing changed or `width` is not a number.
    pub fn set_column_width(&mut self, scope: BorderScope, width: f32) -> bool {
        self.set_cell_sizes(scope, Some(width), None)
    }

    /// Give every row of `scope` the height rule `rule` with `height` points
    /// (ignored for [`RowRule::Auto`]; held to 0 to 1584, and at least 1 for
    /// an exact one). One step of undo. False where nothing changed or
    /// `height` is not a number.
    pub fn set_row_height(&mut self, scope: BorderScope, rule: RowRule, height: f32) -> bool {
        self.set_cell_sizes(scope, None, Some((rule, height)))
    }

    /// The column width (points) and the row height rule with its height
    /// (points) of `scope`, either or both, as ONE step of undo (the Row
    /// Height and Column Width dialog). All or nothing: when either part is
    /// refused (a width or height that is not a number, cells that cannot be
    /// styled) nothing is changed. False where nothing changed.
    pub fn set_cell_sizes(
        &mut self,
        scope: BorderScope,
        column: Option<f32>,
        row: Option<(RowRule, f32)>,
    ) -> bool {
        if !self.can_style_cells()
            || column.is_some_and(|w| !w.is_finite())
            || row.is_some_and(|(_, h)| !h.is_finite())
        {
            return false;
        }
        let width = column.map(|w| (w * TWIPS_PT).round().clamp(0.0, 1.0e6) as Twips);
        let wanted = row.map(|(rule, height)| {
            let t = (height * TWIPS_PT).round().clamp(0.0, 1.0e6) as Twips;
            match rule {
                RowRule::Auto => RowHeight::Auto,
                RowRule::AtLeast => RowHeight::AtLeast(t),
                RowRule::Exactly => RowHeight::Exactly(t),
            }
        });
        let Some((from, to)) = self.look_ends() else {
            return false;
        };
        // The rows the heights are for, found before the widths change.
        let rows = if wanted.is_some() {
            let Some((table, first, last)) = edit::block_rows(&self.document, &from, &to, scope)
            else {
                return false;
            };
            let (Some(a), Some(b)) = (
                edit::row_start(&self.document, &table, first),
                edit::row_start(&self.document, &table, last),
            ) else {
                return false;
            };
            Some((a, b))
        } else {
            None
        };
        if width.is_none() && rows.is_none() {
            return false;
        }
        let who = self.recorder();
        self.apply(None, true, |document, selection| {
            let (from, to) = selection.ordered();
            record::tracked(document, who.as_ref(), |document| {
                if let Some(width) = width
                    && !edit::set_columns_width(document, &from, &to, scope, width)
                    && rows.is_none()
                {
                    return None;
                }
                if let (Some((a, b)), Some(wanted)) = (&rows, wanted)
                    && !edit::set_row_height(document, a, b, wanted)
                    && width.is_none()
                {
                    return None;
                }
                Some(selection.clone())
            })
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
