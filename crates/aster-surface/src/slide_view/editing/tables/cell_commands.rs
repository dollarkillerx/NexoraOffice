//! Commands on the cells of a table that go beyond text: the lines around
//! cells, margins, the direction of the text, the table's options and style,
//! and selecting a row, a column or all cells.
//!
//! They act on what [`SlideView::target_all`] gives: the cell with the caret,
//! the range of cells selected, or all of the table when the table is
//! selected as a shape. Each one commits a composition first (as the other
//! commands do), is one step of undo, and has a query the menu can ask
//! without changing anything.

use aster_slides::{
    CellDirection, CellRange, EdgeKind, EdgeState, Edges, Outline, TableOption, TableStyleChoice,
};

use super::{Selection, SlideView};

/// The margins the selected cells share, EMU; `None` for a side where they
/// differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct CellMargins {
    pub left: Option<i64>,
    pub right: Option<i64>,
    pub top: Option<i64>,
    pub bottom: Option<i64>,
}

impl SlideView {
    // --- Lines ---

    /// Whether [`SlideView::set_cell_borders`] has cells to act on.
    pub fn can_set_cell_borders(&self) -> bool {
        self.target_all().is_some()
    }

    /// Put `line` (`None` for "no line", which hides the table style's line
    /// too) on the `edges` of the cells selected (all of the table when it
    /// is selected as a shape). A line between two cells is written on both;
    /// a merged cell has the edges of its whole area. `Edges::EVERY` with
    /// `None` is "no border". False when nothing changed.
    pub fn set_cell_borders(&mut self, edges: Edges, line: Option<Outline>) -> bool {
        self.commit_preedit();
        let Some((shape, range)) = self.target_all() else {
            return false;
        };
        self.edit(None, move |slide, _, _| {
            let Some(table) = slide.shapes.get_mut(shape).and_then(|s| s.table.as_mut()) else {
                return false;
            };
            table.set_borders(range, edges, line)
        })
    }

    /// What the edges of one kind of the selection show: `None` when no
    /// cells are selected or the selection has no such edge (the lines
    /// between rows of one row); else no line, one line for all, or mixed.
    pub fn cell_border_state(&self, kind: EdgeKind) -> Option<EdgeState> {
        let (shape, range) = self.target_all()?;
        self.table_of(shape)?.edge_state(range, kind)
    }

    /// [`SlideView::cell_border_state`] for every kind of edge.
    pub fn cell_border_states(&self) -> Vec<(EdgeKind, Option<EdgeState>)> {
        EdgeKind::ALL
            .into_iter()
            .map(|kind| (kind, self.cell_border_state(kind)))
            .collect()
    }

    // --- Margins and text direction ---

    pub fn can_set_cell_margins(&self) -> bool {
        self.target_all().is_some()
    }

    /// The margins the selected cells share.
    pub fn cell_margins(&self) -> Option<CellMargins> {
        let (shape, range) = self.target_all()?;
        let [left, top, right, bottom] = self.table_of(shape)?.margins_of(range);
        Some(CellMargins {
            left,
            right,
            top,
            bottom,
        })
    }

    /// Set the margins of the cells selected, EMU (0 to two inches); `None`
    /// leaves a side as it is. False when nothing changed.
    pub fn set_cell_margins(
        &mut self,
        left: Option<i64>,
        right: Option<i64>,
        top: Option<i64>,
        bottom: Option<i64>,
    ) -> bool {
        self.commit_preedit();
        let Some((shape, range)) = self.target_all() else {
            return false;
        };
        self.edit(None, move |slide, _, _| {
            let Some(table) = slide.shapes.get_mut(shape).and_then(|s| s.table.as_mut()) else {
                return false;
            };
            table.set_margins(range, [left, top, right, bottom])
        })
    }

    pub fn can_set_cell_text_direction(&self) -> bool {
        self.target_all().is_some()
    }

    /// The direction the selected cells' text runs; `None` where they differ
    /// or no cells are selected. The view draws only horizontal text in
    /// cells: the other directions are kept and saved.
    pub fn cell_text_direction(&self) -> Option<CellDirection> {
        let (shape, range) = self.target_all()?;
        self.table_of(shape)?.direction_of(range)
    }

    pub fn set_cell_text_direction(&mut self, direction: CellDirection) -> bool {
        self.commit_preedit();
        let Some((shape, range)) = self.target_all() else {
            return false;
        };
        self.edit(None, move |slide, _, _| {
            let Some(table) = slide.shapes.get_mut(shape).and_then(|s| s.table.as_mut()) else {
                return false;
            };
            table.set_direction(range, direction)
        })
    }

    // --- Options and style ---

    /// Whether the table options can be switched: the selection is in a
    /// table.
    pub fn can_set_table_option(&self) -> bool {
        self.target_all().is_some()
    }

    /// Whether an option of the table with the selection is on; `None`
    /// outside a table.
    pub fn table_option(&self, option: TableOption) -> Option<bool> {
        let (shape, _) = self.target_all()?;
        Some(self.table_of(shape)?.option(option))
    }

    /// Switch an option (header row, total row, banded rows, first column,
    /// last column, banded columns). The cells take the look the style gives
    /// their places. False when it was as asked.
    pub fn set_table_option(&mut self, option: TableOption, on: bool) -> bool {
        self.commit_preedit();
        let Some((shape, _)) = self.target_all() else {
            return false;
        };
        self.edit(None, move |slide, _, _| {
            let Some(table) = slide.shapes.get_mut(shape).and_then(|s| s.table.as_mut()) else {
                return false;
            };
            table.set_option(option, on)
        })
    }

    /// The styles the table with the selection can be given: those its file
    /// lists, by name, with the colours of a swatch. Empty when the file has
    /// no style but the one in use (a table made here, or a file that
    /// leaves PowerPoint's default out of `tableStyles.xml`).
    pub fn table_styles(&self) -> Vec<TableStyleChoice> {
        let Some((shape, _)) = self.target_all() else {
            return Vec::new();
        };
        self.table_of(shape)
            .map(|table| table.style_choices().to_vec())
            .unwrap_or_default()
    }

    /// The id of the style the table with the selection has.
    pub fn table_style_id(&self) -> Option<String> {
        let (shape, _) = self.target_all()?;
        self.table_of(shape)?.style_id.clone()
    }

    pub fn can_set_table_style(&self) -> bool {
        !self.table_styles().is_empty()
    }

    /// Give the table the style `id` of [`SlideView::table_styles`]. False
    /// when it has it already or there is no such style.
    pub fn set_table_style(&mut self, id: &str) -> bool {
        self.commit_preedit();
        let Some((shape, _)) = self.target_all() else {
            return false;
        };
        let id = id.to_owned();
        self.edit(None, move |slide, _, _| {
            let Some(table) = slide.shapes.get_mut(shape).and_then(|s| s.table.as_mut()) else {
                return false;
            };
            table.set_style(&id)
        })
    }

    // --- Selecting ---

    /// Whether a row, a column or the cells of a table can be selected: the
    /// caret is in a cell, or cells or the table are selected.
    pub fn can_select_table_cells(&self) -> bool {
        self.target_all().is_some()
    }

    /// Select the rows of the cell with the caret (or of the range).
    pub fn select_table_row(&mut self) -> bool {
        self.select_cells_with(|range, table| {
            (
                (range.first.0, 0),
                (range.last.0, table.columns.len().saturating_sub(1)),
            )
        })
    }

    /// Select the columns of the cell with the caret (or of the range).
    pub fn select_table_column(&mut self) -> bool {
        self.select_cells_with(|range, table| {
            (
                (0, range.first.1),
                (table.rows.len().saturating_sub(1), range.last.1),
            )
        })
    }

    /// Select all cells of the table.
    pub fn select_table_cells(&mut self) -> bool {
        self.select_cells_with(|_, table| {
            (
                (0, 0),
                (
                    table.rows.len().saturating_sub(1),
                    table.columns.len().saturating_sub(1),
                ),
            )
        })
    }

    fn select_cells_with(
        &mut self,
        corners: impl FnOnce(CellRange, &aster_slides::Table) -> ((usize, usize), (usize, usize)),
    ) -> bool {
        self.commit_preedit();
        let Some((shape, range)) = self.target_all() else {
            return false;
        };
        let Some(table) = self.table_of(shape) else {
            return false;
        };
        let (anchor, head) = corners(range, table);
        let selection = Selection::Cells {
            shape,
            anchor,
            head,
        };
        if self.selection == selection {
            return false;
        }
        self.selection = selection;
        self.goal_x = None;
        self.touch();
        true
    }
}
