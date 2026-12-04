//! Cells on the clipboard.
//!
//! A range of cells is copied as a [`CellClip`] (the cells with their text and
//! looks; its `text` is what goes on the system clipboard, tab between cells
//! and a line break between rows). The window keeps the clip as it keeps a
//! [`aster_slides::clip::ShapeClip`] and gives it back to paste when the
//! system clipboard still holds the clip's text.
//!
//! Paste puts the cells from the anchor cell on (the caret's cell, the first
//! cell of the selected range, the first cell when the table is selected as a
//! shape), growing the table by rows and columns where the range does not fit;
//! into a selected range whose size is a multiple of the clip's it repeats
//! the clip to fill it. With no table selected it makes a new table of the
//! range. Text with tabs and line breaks pasted into a table goes one field
//! to a cell the same way (see [`SlideView::paste_into_cells`]). Each paste is
//! one step of undo and restores the selection with undo.

use aster_slides::clip::CellClip;
use aster_slides::edit::TextPos;
use aster_slides::table::{fit_frame, new_table_shape};
use aster_slides::table_cells::{CellsPasteError, parse_fields};
use aster_slides::{CellRange, Table};

use super::{Selection, SlideView};

impl SlideView {
    /// Whether [`SlideView::copy_cells`] has a range of cells to take.
    pub fn can_copy_cells(&self) -> bool {
        !self.strip_focus
            && matches!(self.selection, Selection::Cells { .. })
            && self.target().is_some()
    }

    /// The cells selected as a clip for the window's clipboard; with `cut`
    /// their text is cleared (the table keeps its shape; one step of undo).
    /// `None` unless a range of cells is selected.
    pub fn copy_cells(&mut self, cut: bool) -> Option<CellClip> {
        self.commit_preedit();
        if !self.can_copy_cells() {
            return None;
        }
        let (shape, range) = self.target()?;
        let table = self.table_of(shape)?;
        let whole =
            range.first == (0, 0) && range.last == (table.rows.len() - 1, table.columns.len() - 1);
        let clip = CellClip::new(
            table.extract(range),
            whole,
            table.range_text(range),
            self.clip_id(),
        );
        if cut {
            self.clear_cells();
        }
        Some(clip)
    }

    /// Whether [`SlideView::paste_cells`] could put the clip somewhere: on a
    /// slide (in the cells of a table, or as a new table).
    pub fn can_paste_cells(&self, clip: &CellClip) -> bool {
        self.count() > 0 && !self.strip_focus && !clip.table.rows.is_empty() && !self.presenting
    }

    /// Where a paste goes in the table with the selection: its shape, the
    /// anchor cell, and the range the clip fills.
    fn paste_target(&self) -> Option<(usize, (usize, usize), Option<CellRange>)> {
        match self.selection {
            Selection::Cells { .. } => {
                let (shape, range) = self.target()?;
                Some((shape, range.first, Some(range)))
            }
            Selection::Text {
                shape,
                cell: Some(cell),
                ..
            } => Some((shape, cell, None)),
            Selection::Shape(shape) if self.is_table(shape) => Some((shape, (0, 0), None)),
            _ => None,
        }
    }

    /// Paste the cells of the clip: into the table with the selection from
    /// its anchor cell (see the module's text), else as a new table in the
    /// middle of the slide. `Ok(true)` when something was pasted; an error
    /// (the window explains it) leaves everything as it was: the pasted
    /// range would cut a merged cell of the table, or make a table of more
    /// than 75 rows or columns.
    pub fn paste_cells(&mut self, clip: &CellClip) -> Result<bool, CellsPasteError> {
        self.commit_preedit();
        if !self.can_paste_cells(clip) {
            return Ok(false);
        }
        let mut error = None;
        let done = match self.paste_target() {
            Some((shape, at, fill)) => {
                let cells = clip.table.clone();
                self.edit(None, |slide, selection, _| {
                    let Some(found) = slide.shapes.get_mut(shape) else {
                        return false;
                    };
                    let Some(table) = found.table.as_mut() else {
                        return false;
                    };
                    match table.paste_cells(at, &cells, fill) {
                        Ok(range) => {
                            fit_frame(found);
                            *selection = cells_selection(shape, range);
                            true
                        }
                        Err(e) => {
                            error = Some(e);
                            false
                        }
                    }
                })
            }
            None => {
                let (whole, cells) = (clip.whole_table, clip.table.clone());
                self.edit(None, |slide, selection, (w, h)| {
                    let mut table = Table::from_cells(&cells, whole);
                    if !fit_into(&mut table, (w * 9 / 10, h * 9 / 10)) {
                        error = Some(CellsPasteError::Empty);
                        return false;
                    }
                    slide.shapes.push(new_table_shape(table, (w, h)));
                    *selection = Selection::Shape(slide.shapes.len() - 1);
                    true
                })
            }
        };
        match error {
            Some(error) => Err(error),
            None => Ok(done),
        }
    }

    /// Whether text pasted here goes into cells: the selection is in a table
    /// and the text has tabs, or (with cells or the table selected rather than
    /// a caret in a cell's text) several lines. Text that does not is typed
    /// as ever.
    pub(in crate::slide_view) fn pastes_as_cells(&self, text: &str) -> bool {
        let Some((_, _, fill)) = self.paste_target() else {
            return false;
        };
        let rows = parse_fields(text);
        let tabs = rows.iter().any(|row| row.len() > 1);
        let caret = matches!(self.selection, Selection::Text { .. });
        let _ = fill;
        tabs || (!caret && rows.len() > 1)
    }

    /// Paste tab-separated text into the table with the selection: one field
    /// to a cell, one line to a row, from the anchor cell on (the first cell
    /// of a selected range, which is not filled), growing the table. A cell a
    /// merged cell covers is skipped. `Ok(false)` when the selection is not
    /// in a table or there is no text.
    pub fn paste_cells_text(&mut self, text: &str) -> Result<bool, CellsPasteError> {
        self.commit_preedit();
        let Some((shape, at, _)) = self.paste_target() else {
            return Ok(false);
        };
        let text = text.to_owned();
        let mut error = None;
        let done = self.edit(None, |slide, selection, _| {
            let Some(found) = slide.shapes.get_mut(shape) else {
                return false;
            };
            let Some(table) = found.table.as_mut() else {
                return false;
            };
            match table.paste_text(at, &text) {
                Ok(range) => {
                    fit_frame(found);
                    *selection = cells_selection(shape, range);
                    true
                }
                Err(e) => {
                    error = Some(e);
                    false
                }
            }
        });
        match error {
            Some(CellsPasteError::Empty) | None => Ok(done),
            Some(error) => Err(error),
        }
    }

    /// The text paste of [`SlideView::paste`] when it is for cells; `None`
    /// when the text is for typing.
    pub(in crate::slide_view) fn paste_into_cells(&mut self, text: &str) -> Option<bool> {
        if !self.pastes_as_cells(text) {
            return None;
        }
        Some(self.paste_cells_text(text).unwrap_or(false))
    }
}

/// The selection after cells were pasted: the cells, or the caret in the one
/// cell.
fn cells_selection(shape: usize, range: CellRange) -> Selection {
    if range.first == range.last {
        Selection::Text {
            shape,
            cell: Some(range.first),
            anchor: TextPos::default(),
            caret: TextPos::default(),
        }
    } else {
        Selection::Cells {
            shape,
            anchor: range.first,
            head: range.last,
        }
    }
}

/// Scale the columns and rows so that the table is at most `room` EMU; false
/// for a table with nothing in it.
fn fit_into(table: &mut Table, room: (i64, i64)) -> bool {
    let (width, height) = table.size();
    if width <= 0 || height <= 0 {
        return false;
    }
    let scale = (room.0 as f64 / width as f64)
        .min(room.1 as f64 / height as f64)
        .min(1.0);
    if scale < 1.0 {
        for width in &mut table.columns {
            *width = ((*width as f64) * scale).round().max(1.0) as i64;
        }
        for row in &mut table.rows {
            row.height = ((row.height as f64) * scale).round().max(1.0) as i64;
        }
    }
    true
}
