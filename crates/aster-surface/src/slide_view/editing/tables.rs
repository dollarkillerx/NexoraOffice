//! Editing tables on the slide: the caret in a cell, ranges of cells,
//! rows, columns, merges, fills, resizing by the lines between cells, and
//! inserting a new table.
//!
//! A cell's text is edited like a text box's: `Selection::Text` carries
//! `cell: Some((row, column))` and every edit goes through [`text_of`] and
//! [`text_of_mut`]. A range of cells is `Selection::Cells`; merged cells are
//! always inside a range whole. Pointer: a press in a cell puts the caret
//! there, a drag into another cell selects a range, a press on a line
//! between columns or rows drags it, a press on the top or left edge of the
//! table moves it. Tab and the arrow keys move between cells.
//!
//! Every command refuses while an input method composes (it commits the
//! composition first, as the other commands do), is one step of undo, and
//! has a `can_…` query.
//!
//! Beyond text, `cell_commands` has the lines around cells, margins, the
//! direction of the text, the table's options and style, and selecting a row,
//! a column or all cells; `cell_clip` copies and pastes ranges of cells and
//! text with tabs. A table's rows grow with its text ([`grow_to_rows`]); the
//! rows that grew since the file was read have the height they are drawn at
//! when saved, and resizing a table by its handles scales it from the table
//! the drag began with.

use std::sync::{Arc, OnceLock};

use aster_slides::edit::TextPos;
use aster_slides::table::{MAX_TABLE_SIDE, NEW_ROW_HEIGHT, TableStyle, new_table_shape};
use aster_slides::{
    Anchor, CellRange, EMU_PER_POINT, Fill, Frame, Paragraph, Rgba, Shape, Slide, Table, TextBody,
};
use vello_cpu::kurbo::{Point, Rect, Stroke};

use super::{
    CaretMove, Change, Cursor, Drag, Selection, SlideView, Step, TextFormat, TextLook,
    look_of_range,
};
use crate::slide_view::{LaidShape, color, lay_out_table};

/// A cell: row and column.
pub(super) type Cell = (usize, usize);

/// The least size of a column or a row dragged smaller, EMU.
const LEAST: i64 = 45_720;

static EMPTY: OnceLock<TextBody> = OnceLock::new();

/// The text of a shape, or of a cell of its table.
pub(super) fn text_of(shape: &Shape, cell: Option<Cell>) -> Option<&TextBody> {
    match cell {
        None => shape.text.as_ref(),
        Some((r, c)) => {
            let found = shape.table.as_ref()?.rows.get(r)?.cells.get(c)?;
            Some(
                found
                    .text
                    .as_ref()
                    .unwrap_or_else(|| EMPTY.get_or_init(TextBody::default)),
            )
        }
    }
}

/// The text to edit: a cell without a body gets one.
pub(super) fn text_of_mut(
    slide: &mut Slide,
    shape: usize,
    cell: Option<Cell>,
) -> Option<&mut TextBody> {
    let shape = slide.shapes.get_mut(shape)?;
    match cell {
        None => shape.text.as_mut(),
        Some((r, c)) => {
            let table = shape.table.as_mut()?;
            let base = table.base_levels.clone();
            let found = table.rows.get_mut(r)?.cells.get_mut(c)?;
            let body = found.text.get_or_insert_with(|| TextBody {
                levels: base,
                ..TextBody::default()
            });
            body.ensure_paragraph();
            Some(body)
        }
    }
}

/// Typing in different cells is not one step of undo.
pub(super) fn typing_key(shape: usize, cell: Option<Cell>) -> usize {
    match cell {
        None => shape,
        Some((r, c)) => {
            shape ^ (r + 1).wrapping_mul(0x9E37_79B1) ^ (c + 1).wrapping_mul(0x85EB_CA6B)
        }
    }
}

/// A cell's rectangle (from the frame's top-left) placed in the frame's.
pub(super) fn inside(frame: Rect, cell: Rect) -> Rect {
    cell + frame.origin().to_vec2()
}

/// Scale a table's columns and rows from one frame to another.
pub(super) fn scale(table: &mut Table, from: Frame, to: Frame) {
    if from.width <= 0 || from.height <= 0 {
        return;
    }
    let (sx, sy) = (
        to.width as f64 / from.width as f64,
        to.height as f64 / from.height as f64,
    );
    for width in &mut table.columns {
        *width = ((*width as f64) * sx).round().max(1.0) as i64;
    }
    for row in &mut table.rows {
        row.height = ((row.height as f64) * sy).round().max(1.0) as i64;
    }
}

/// What a point of a table is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Zone {
    /// The top and left edges: a drag moves the table.
    Move,
    /// The line right of column `i` (the last is the table's edge).
    Column(usize),
    /// The line below row `i`.
    Row(usize),
    Cell(Cell),
}

/// The zone of `rel` (from the frame's top-left) in a table laid out as
/// `grid` (column and row lines); `None` away from the table.
fn zone_of(
    table: &Table,
    grid: &(Vec<f64>, Vec<f64>),
    rel: (f64, f64),
    reach: f64,
) -> Option<Zone> {
    let (xs, ys) = grid;
    let (width, height) = (*xs.last()?, *ys.last()?);
    if rel.0 < -reach || rel.0 > width + reach || rel.1 < -reach || rel.1 > height + reach {
        return None;
    }
    if rel.1 <= reach * 0.5 || rel.0 <= reach * 0.5 {
        return Some(Zone::Move);
    }
    let nearest = |lines: &[f64], at: f64| {
        lines
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, line)| (i - 1, (at - line).abs()))
            .filter(|(_, distance)| *distance <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
    };
    let column = nearest(xs, rel.0).filter(|_| rel.1 <= height);
    let row = nearest(ys, rel.1).filter(|_| rel.0 <= width);
    match (column, row) {
        (Some(c), Some(r)) if c.1 <= r.1 => return Some(Zone::Column(c.0)),
        (Some(_), Some(r)) => return Some(Zone::Row(r.0)),
        (Some(c), None) => return Some(Zone::Column(c.0)),
        (None, Some(r)) => return Some(Zone::Row(r.0)),
        (None, None) => {}
    }
    Some(Zone::Cell(cell_in(table, grid, rel)))
}

/// The cell (the top left one of a merged cell) at `rel`, clamped to the
/// table.
fn cell_in(table: &Table, (xs, ys): &(Vec<f64>, Vec<f64>), rel: (f64, f64)) -> Cell {
    let pick = |lines: &[f64], at: f64| {
        lines
            .partition_point(|line| *line <= at)
            .saturating_sub(1)
            .min(lines.len().saturating_sub(2))
    };
    let (c, r) = (pick(xs, rel.0), pick(ys, rel.1));
    table.merge_origin((
        r.min(table.rows.len().saturating_sub(1)),
        c.min(table.columns.len().saturating_sub(1)),
    ))
}

/// The cells of `range` that show something (not those a merged cell
/// covers), row by row.
pub(in crate::slide_view) fn origins(table: &Table, range: CellRange) -> Vec<Cell> {
    let mut out = Vec::new();
    for r in range.first.0..=range.last.0 {
        for c in range.first.1..=range.last.1 {
            if table.cell((r, c)).is_some_and(|cell| !cell.merged) {
                out.push((r, c));
            }
        }
    }
    out
}

/// The look of a whole text, as the toolbar shows it.
pub(super) fn body_look(body: &TextBody) -> Option<TextLook> {
    // The first character's look, the whole text's spacing and font.
    look_of_range(body, TextPos::default(), body.end())
}

/// The rows of a table are as high as they are drawn when its text made them
/// taller, and so is its frame. A row grows only for what happened since the
/// file was read: a row that already needed more room as read (our fonts
/// are not the ones that made the file) keeps the height the file gave it,
/// so that saving does not rewrite every row of a table nobody changed.
/// What is written for a row that grew is the height it is drawn at. Rows do
/// not shrink again when text goes. Returns whether anything grew.
pub(super) fn grow_to_rows(shaper: &mut aster_text::Shaper, shape: &mut Shape) -> bool {
    let Some(table) = shape.table.as_ref() else {
        return false;
    };
    let per_emu = 1.0 / EMU_PER_POINT;
    let heights = |ys: &[f64]| -> Vec<i64> {
        ys.windows(2)
            .map(|w| ((w[1] - w[0]) / per_emu).round() as i64)
            .collect()
    };
    let (_, _, ys) = lay_out_table(shaper, table, per_emu);
    let drawn_rows = heights(&ys);
    let drawn = ys.last().map_or(0, |y| (y / per_emu).round() as i64);
    // How the rows were drawn as read, when some now need more than they have.
    let as_read: Option<Vec<i64>> = table
        .source
        .as_ref()
        .filter(|_| {
            drawn_rows
                .iter()
                .zip(&table.rows)
                .any(|(drawn, row)| *drawn > row.height)
        })
        .map(|source| heights(&lay_out_table(shaper, &source.original, per_emu).2));
    let mut grew = false;
    if let Some(table) = shape.table.as_mut() {
        for (row, drawn) in table.rows.iter_mut().zip(&drawn_rows) {
            if *drawn <= row.height {
                continue;
            }
            let before = row
                .origin
                .and_then(|o| as_read.as_ref()?.get(o as usize).copied());
            if before.is_some_and(|before| *drawn <= before + 1) {
                continue;
            }
            row.height = *drawn;
            grew = true;
        }
    }
    if drawn > shape.frame.height {
        shape.frame.height = drawn;
        grew = true;
    }
    grew
}

impl SlideView {
    fn slide_shape(&self, shape: usize) -> Option<&Shape> {
        self.presentation
            .slides
            .get(self.current)?
            .shapes
            .get(shape)
    }

    pub(super) fn is_table(&self, shape: usize) -> bool {
        self.slide_shape(shape).is_some_and(|s| s.table.is_some())
    }

    fn table_of(&self, shape: usize) -> Option<&Table> {
        self.slide_shape(shape)?.table.as_ref()
    }

    /// The table laid out as drawn.
    fn table_layout(&mut self, shape: usize) -> Option<LaidShape> {
        let page = self.page_rect();
        let laid = self.laid_slide(self.current, page);
        laid.shapes.iter().find(|s| s.index == shape).cloned()
    }

    /// A cell's rectangle in physical pixels from the table frame's top
    /// left.
    pub(super) fn cell_rect(&mut self, shape: usize, at: Cell) -> Option<Rect> {
        let origin = self.table_of(shape)?.merge_origin(at);
        let laid = self.table_layout(shape)?;
        laid.cells.iter().find(|c| c.at == origin).map(|c| c.rect)
    }

    /// The table laid out under the pointer, without laying anything out
    /// that has not been (for the pointer's look).
    fn cached_layout(&self, shape: usize) -> Option<&LaidShape> {
        let page = self.page_rect();
        let key = (self.current, page.width().round() as u32);
        self.laid
            .get(&key)?
            .shapes
            .iter()
            .find(|s| s.index == shape)
    }

    /// Where a point is in the table under it: the shape and the zone.
    /// The table whose cells (or edge) lie under a point.
    pub(super) fn table_at(&mut self, point: Point) -> Option<usize> {
        self.zone_at(point).map(|(shape, _)| shape)
    }

    fn zone_at(&mut self, point: Point) -> Option<(usize, Zone)> {
        let shape = self.shape_at(point)?;
        let table = self.table_of(shape)?.clone();
        let laid = self.table_layout(shape)?;
        let grid = laid.grid?;
        let (rect, transform) = self.placed(self.slide_shape(shape)?);
        let local = transform.inverse() * point;
        let rel = (local.x - rect.x0, local.y - rect.y0);
        let zone = zone_of(&table, &grid, rel, 4.0 * self.s())?;
        Some((shape, zone))
    }

    // --- The pointer ---

    pub(super) fn table_press(&mut self, x: f64, y: f64, shift: bool, clicks: u32) -> Option<bool> {
        let point = Point::new(x, y);
        let (shape, zone) = self.zone_at(point)?;
        match zone {
            Zone::Move => {
                self.commit_preedit();
                let was_selected = self.selection.shape() == Some(shape);
                self.leave_text();
                self.selection = Selection::Shape(shape);
                self.drag = Some(Drag::Pending {
                    shape,
                    from: point,
                    was_selected,
                    text_at: None,
                });
                self.touch();
                Some(true)
            }
            Zone::Column(index) | Zone::Row(index) => {
                self.commit_preedit();
                let rows = matches!(zone, Zone::Row(_));
                if self.selection.shape() != Some(shape) {
                    self.selection = Selection::Shape(shape);
                }
                self.drag = Some(Drag::Border {
                    shape,
                    rows,
                    index,
                    from: point,
                    before: Box::new(self.presentation.slides[self.current].clone()),
                });
                self.touch();
                Some(true)
            }
            Zone::Cell(cell) => {
                self.commit_preedit();
                let anchor = match self.selection {
                    Selection::Text {
                        shape: s,
                        cell: Some(c),
                        ..
                    } if s == shape => Some(c),
                    Selection::Cells {
                        shape: s, anchor, ..
                    } if s == shape => Some(anchor),
                    _ => None,
                };
                if let (true, Some(anchor)) = (shift, anchor) {
                    self.selection = Selection::Cells {
                        shape,
                        anchor,
                        head: cell,
                    };
                    self.drag = Some(Drag::Cells {
                        shape,
                        from: anchor,
                        clicks: 1,
                        origin: Default::default(),
                    });
                    self.touch();
                    return Some(true);
                }
                let at = self
                    .text_at_in(shape, Some(cell), point)
                    .unwrap_or_default();
                let body = text_of(self.slide_shape(shape)?, Some(cell))
                    .cloned()
                    .unwrap_or_default();
                let (anchor, caret) = match clicks {
                    2 => body.word_at(at),
                    n if n >= 3 => (
                        TextPos::new(at.para, 0),
                        TextPos::new(
                            at.para,
                            body.paragraphs.get(at.para).map_or(0, Paragraph::len),
                        ),
                    ),
                    _ => (at, at),
                };
                self.selection = Selection::Text {
                    shape,
                    cell: Some(cell),
                    anchor,
                    caret,
                };
                self.drag = Some(Drag::Cells {
                    shape,
                    from: cell,
                    clicks,
                    origin: (anchor, caret),
                });
                self.touch();
                Some(true)
            }
        }
    }

    pub(super) fn table_drag(&mut self, drag: &Drag, point: Point, _shift: bool) -> Option<bool> {
        match drag {
            Drag::Cells {
                shape,
                from,
                clicks,
                origin,
            } => {
                let table = self.table_of(*shape)?.clone();
                let laid = self.table_layout(*shape)?;
                let grid = laid.grid?;
                let (rect, transform) = self.placed(self.slide_shape(*shape)?);
                let local = transform.inverse() * point;
                let cell = cell_in(&table, &grid, (local.x - rect.x0, local.y - rect.y0));
                let selection = if cell == *from {
                    if *clicks >= 2 {
                        return Some(false);
                    }
                    let at = self.text_at_in(*shape, Some(*from), point)?;
                    Selection::Text {
                        shape: *shape,
                        cell: Some(*from),
                        anchor: origin.0,
                        caret: at,
                    }
                } else {
                    Selection::Cells {
                        shape: *shape,
                        anchor: *from,
                        head: cell,
                    }
                };
                if selection == self.selection {
                    return Some(false);
                }
                self.selection = selection;
                self.touch();
                Some(true)
            }
            Drag::Border {
                shape,
                rows,
                index,
                from,
                before,
            } => {
                let (_, per) = self.page();
                let delta = if *rows {
                    (point.y - from.y) / per
                } else {
                    (point.x - from.x) / per
                }
                .round() as i64;
                let mut slide = (**before).clone();
                let found = slide.shapes.get_mut(*shape)?;
                let table = found.table.as_mut()?;
                if *rows {
                    // The row's own height as drawn, then the change.
                    let drawn = self.drawn_row_height(*shape, *index, before)?;
                    let row = table.rows.get_mut(*index)?;
                    row.height = (drawn + delta).max(LEAST);
                } else {
                    let widths = &mut table.columns;
                    let last = *index + 1 >= widths.len();
                    let own = *widths.get(*index)?;
                    if last {
                        widths[*index] = (own + delta).max(LEAST);
                    } else {
                        let next = widths[*index + 1];
                        let d = delta.clamp(-(own - LEAST).max(0), (next - LEAST).max(0));
                        widths[*index] = own + d;
                        widths[*index + 1] = next - d;
                    }
                }
                aster_slides::table::fit_frame(found);
                let current = self.current;
                if self.presentation.slides[current] == slide {
                    return Some(false);
                }
                Arc::make_mut(&mut self.presentation).slides[current] = slide;
                self.forget(Some(current));
                Some(true)
            }
            _ => None,
        }
    }

    /// The height of a row as it was drawn when the drag began, EMU.
    fn drawn_row_height(&mut self, shape: usize, row: usize, slide: &Slide) -> Option<i64> {
        let found = slide.shapes.get(shape)?;
        let per_emu = 1.0 / EMU_PER_POINT;
        let (_, _, ys) = lay_out_table(&mut self.shaper, found.table.as_ref()?, per_emu);
        let height = ys.get(row + 1)? - ys.get(row)?;
        Some((height / per_emu).round() as i64)
    }

    pub(super) fn table_release(&mut self, drag: &Drag) -> Option<bool> {
        match drag {
            Drag::Cells { .. } => Some(false),
            Drag::Border { before, .. } => {
                let index = self.current;
                let after = self.presentation.slides[index].clone();
                if after == **before {
                    return Some(false);
                }
                let selection = self.selection.clone();
                self.push(Step {
                    change: Change::Slide(index, before.clone(), Box::new(after)),
                    before: (index, selection.clone()),
                    after: (index, selection),
                    typing: None,
                });
                Some(true)
            }
            _ => None,
        }
    }

    pub(super) fn table_cursor(&self, x: f64, y: f64) -> Option<Cursor> {
        let point = Point::new(x, y);
        let shape = self.shape_at(point)?;
        let table = self.table_of(shape)?;
        let grid = self.cached_layout(shape)?.grid.as_ref()?;
        let (rect, transform) = self.placed(self.slide_shape(shape)?);
        let local = transform.inverse() * point;
        let rel = (local.x - rect.x0, local.y - rect.y0);
        Some(match zone_of(table, grid, rel, 4.0 * self.s())? {
            Zone::Move => Cursor::Move,
            Zone::Column(_) => Cursor::ResizeX,
            Zone::Row(_) => Cursor::ResizeY,
            Zone::Cell(_) => Cursor::Text,
        })
    }

    // --- Keys ---

    /// The cell next to `from` in a direction, over merged cells; `None` at
    /// the table's edge.
    fn neighbour(&self, shape: usize, from: Cell, (dr, dc): (i64, i64)) -> Option<Cell> {
        let table = self.table_of(shape)?;
        let cell = table.cell(from)?;
        let r = if dr > 0 {
            from.0 + cell.span.1.max(1) as usize
        } else {
            from.0.checked_sub(usize::from(dr < 0))?
        };
        let c = if dc > 0 {
            from.1 + cell.span.0.max(1) as usize
        } else {
            from.1.checked_sub(usize::from(dc < 0))?
        };
        if r >= table.rows.len() || c >= table.columns.len() {
            return None;
        }
        Some(table.merge_origin((r, c)))
    }

    fn select_cell_text(&mut self, shape: usize, cell: Cell, at_end: bool) {
        let end = text_of(self.slide_shape(shape).expect("a shape"), Some(cell))
            .map(TextBody::end)
            .unwrap_or_default();
        let (anchor, caret) = if at_end {
            (end, end)
        } else {
            (TextPos::default(), end)
        };
        self.selection = Selection::Text {
            shape,
            cell: Some(cell),
            anchor,
            caret,
        };
        self.goal_x = None;
        self.touch();
    }

    /// Tab: the next cell with its text selected; Shift+Tab: the one
    /// before. Tab in the last cell adds a row.
    pub(super) fn table_tab(&mut self, shift: bool) -> Option<bool> {
        let (shape, from) = match self.selection {
            Selection::Text {
                shape,
                cell: Some(cell),
                ..
            } => (shape, cell),
            Selection::Cells { shape, anchor, .. } => (shape, anchor),
            _ => return None,
        };
        self.commit_preedit();
        let table = self.table_of(shape)?;
        let (rows, cols) = (table.rows.len(), table.columns.len());
        let mut at = from;
        loop {
            at = if shift {
                if at.1 > 0 {
                    (at.0, at.1 - 1)
                } else if at.0 > 0 {
                    (at.0 - 1, cols - 1)
                } else {
                    return Some(false);
                }
            } else if at.1 + 1 < cols {
                (at.0, at.1 + 1)
            } else if at.0 + 1 < rows {
                (at.0 + 1, 0)
            } else {
                // Past the last cell: a row more.
                if rows >= MAX_TABLE_SIDE {
                    return Some(false);
                }
                let done = self.edit(None, move |slide, selection, _| {
                    let Some(found) = slide.shapes.get_mut(shape) else {
                        return false;
                    };
                    let Some(table) = found.table.as_mut() else {
                        return false;
                    };
                    if !table.insert_row(rows, rows - 1) {
                        return false;
                    }
                    aster_slides::table::fit_frame(found);
                    *selection = Selection::Text {
                        shape,
                        cell: Some((rows, 0)),
                        anchor: TextPos::default(),
                        caret: TextPos::default(),
                    };
                    true
                });
                return Some(done);
            };
            if self.table_of(shape)?.cell(at).is_some_and(|c| !c.merged) {
                break;
            }
        }
        self.select_cell_text(shape, at, false);
        Some(true)
    }

    /// An arrow key at the edge of a cell's text goes into the next cell;
    /// with Shift it selects cells. With cells selected it moves them.
    pub(super) fn table_arrow(&mut self, direction: CaretMove, extend: bool) -> Option<bool> {
        let step = match direction {
            CaretMove::Left | CaretMove::WordLeft => (0, -1),
            CaretMove::Right | CaretMove::WordRight => (0, 1),
            CaretMove::Up => (-1, 0),
            CaretMove::Down => (1, 0),
            _ => return None,
        };
        match self.selection.clone() {
            Selection::Cells {
                shape,
                anchor,
                head,
            } => {
                self.commit_preedit();
                let next = self.neighbour(shape, head, step)?;
                if extend {
                    self.selection = Selection::Cells {
                        shape,
                        anchor,
                        head: next,
                    };
                } else {
                    self.select_cell_text(shape, next, step.0 < 0 || step.1 < 0);
                }
                self.touch();
                Some(true)
            }
            Selection::Text {
                shape,
                cell: Some(cell),
                anchor,
                caret,
            } => {
                let body = self.body(shape)?.clone();
                // The key follows the screen: in a cell whose text runs down
                // the page the end of the text is reached by other keys.
                let logical =
                    Self::arrow_for_screen(self.text_direction_of(shape, Some(cell)), direction);
                let at_edge = match logical {
                    CaretMove::Left | CaretMove::WordLeft => {
                        caret == TextPos::default() && (extend || anchor == caret)
                    }
                    CaretMove::Right | CaretMove::WordRight => {
                        caret == body.end() && (extend || anchor == caret)
                    }
                    _ => {
                        (extend || anchor == caret)
                            && self
                                .vertical(shape, Some(cell), caret, logical == CaretMove::Down)
                                .is_none()
                    }
                };
                if !at_edge {
                    return None;
                }
                self.commit_preedit();
                let Some(next) = self.neighbour(shape, cell, step) else {
                    return Some(false);
                };
                if extend {
                    self.selection = Selection::Cells {
                        shape,
                        anchor: cell,
                        head: next,
                    };
                    self.touch();
                } else {
                    self.select_cell_text(shape, next, step.0 < 0 || step.1 < 0);
                    if let Selection::Text { anchor, caret, .. } = &mut self.selection {
                        *anchor = *caret;
                    }
                }
                Some(true)
            }
            _ => None,
        }
    }

    // --- Typing, deleting and formatting cells ---

    pub(super) fn begin_typing_in_cells(&mut self) -> bool {
        let (shape, cell) = match self.selection {
            Selection::Cells {
                shape,
                anchor,
                head,
            } => {
                let first = (anchor.0.min(head.0), anchor.1.min(head.1));
                (
                    shape,
                    self.table_of(shape)
                        .map_or(first, |t| t.merge_origin(first)),
                )
            }
            Selection::Shape(shape) => (shape, (0, 0)),
            _ => return false,
        };
        if self.table_of(shape).and_then(|t| t.cell(cell)).is_none() {
            return false;
        }
        self.select_cell_text(shape, cell, false);
        true
    }

    /// The cells a look command (fill, anchor) acts on in the selection:
    /// the cell with the caret or the range; with whole tables selected (one
    /// shape, or several) all the cells of each.
    pub(in crate::slide_view) fn cell_ranges(&self) -> Vec<(usize, CellRange)> {
        if let Some(found) = self.target() {
            return vec![found];
        }
        self.selection
            .shapes()
            .into_iter()
            .filter_map(|shape| {
                let table = self.table_of(shape)?;
                let last = (
                    table.rows.len().checked_sub(1)?,
                    table.columns.len().checked_sub(1)?,
                );
                Some((shape, CellRange::new((0, 0), last)))
            })
            .collect()
    }

    /// The cells commands act on: the cell with the caret, or the range.
    fn target(&self) -> Option<(usize, CellRange)> {
        let (shape, range) = match self.selection {
            Selection::Text {
                shape,
                cell: Some(cell),
                ..
            } => (shape, CellRange::new(cell, cell)),
            Selection::Cells {
                shape,
                anchor,
                head,
            } => (shape, CellRange::new(anchor, head)),
            _ => return None,
        };
        let table = self.table_of(shape)?;
        Some((shape, table.widen(range)))
    }

    /// As [`Self::target`], and with the whole table selected all of it.
    fn target_all(&self) -> Option<(usize, CellRange)> {
        if let Some(found) = self.target() {
            return Some(found);
        }
        let shape = match &self.selection {
            Selection::Shape(shape) => *shape,
            // A group (or several objects) with exactly one table in it: the
            // commands on one table act on that table.
            Selection::Objects { shapes, .. } => {
                let mut tables = shapes
                    .iter()
                    .copied()
                    .filter(|&s| self.table_of(s).is_some());
                let only = tables.next()?;
                if tables.next().is_some() {
                    return None;
                }
                only
            }
            _ => return None,
        };
        let table = self.table_of(shape)?;
        let last = (
            table.rows.len().checked_sub(1)?,
            table.columns.len().checked_sub(1)?,
        );
        Some((shape, CellRange::new((0, 0), last)))
    }

    /// Delete clears the text of the cells selected.
    pub(super) fn clear_cells(&mut self) -> bool {
        let Some((shape, range)) = self.target() else {
            return false;
        };
        self.edit(None, move |slide, _, _| {
            let Some(table) = slide.shapes.get_mut(shape).and_then(|s| s.table.as_mut()) else {
                return false;
            };
            let mut changed = false;
            for (r, c) in origins(table, range) {
                let Some(body) = table.cell_mut((r, c)).and_then(|c| c.text.as_mut()) else {
                    continue;
                };
                if body.is_empty() && body.paragraphs.len() <= 1 {
                    continue;
                }
                let levels = body.level_looks();
                let mut paragraph = Paragraph::new_at(0, &levels);
                if let Some(first) = body.paragraphs.first() {
                    paragraph.end = first.end.clone();
                    paragraph.end_size = first.end_size;
                    paragraph.align = first.align;
                }
                body.paragraphs = vec![paragraph];
                changed = true;
            }
            changed
        })
    }

    /// The look of the cells of a selected range, or of the table's (the
    /// first cell's, with spacing and font `None` where the cells differ);
    /// `None` when no cells are selected.
    pub(super) fn cells_look(&self) -> Option<Option<TextLook>> {
        let (shape, range) = match self.selection {
            Selection::Cells { .. } => self.target()?,
            Selection::Shape(shape) if self.is_table(shape) => self.target_all()?,
            _ => return None,
        };
        Some(self.table_look(shape, range))
    }

    /// The look of the texts of the cells of `range` in a table.
    pub(super) fn table_look(&self, shape: usize, range: CellRange) -> Option<TextLook> {
        let table = self.table_of(shape)?;
        super::merge_looks(origins(table, range).into_iter().filter_map(|at| {
            table
                .cell(at)
                .and_then(|c| c.text.as_ref())
                .and_then(body_look)
        }))
    }

    /// A format on selected cells: on the text of each, as one step.
    pub(super) fn format_cells(&mut self, format: &TextFormat) -> Option<bool> {
        let (shape, range) = match self.selection {
            Selection::Cells { .. } => self.target()?,
            Selection::Shape(shape) if self.is_table(shape) => self.target_all()?,
            _ => return None,
        };
        let saved = self.selection.clone();
        let table = self.table_of(shape)?;
        let cells = origins(table, range);
        let looks: Vec<Option<TextLook>> = cells
            .iter()
            .map(|at| {
                table
                    .cell(*at)
                    .and_then(|c| c.text.as_ref())
                    .and_then(body_look)
            })
            .collect();
        let toggled = |look: &TextLook| match format {
            TextFormat::Bold => Some(look.bold),
            TextFormat::Italic => Some(look.italic),
            TextFormat::Underline => Some(look.underline),
            TextFormat::Strike => Some(look.strike),
            TextFormat::Bullets => Some(look.bullets),
            TextFormat::Numbering => Some(look.numbered),
            TextFormat::Superscript => Some(look.superscript),
            TextFormat::Subscript => Some(look.subscript),
            _ => None,
        };
        let first = looks.iter().flatten().next().and_then(toggled);
        let depth = self.history.undo.len();
        for (at, look) in cells.into_iter().zip(looks) {
            // A toggle sets every cell to what the first one becomes.
            if let (Some(first), Some(look)) = (first, look.as_ref().and_then(toggled))
                && first != look
            {
                continue;
            }
            let Some(end) = self
                .table_of(shape)
                .and_then(|t| t.cell(at))
                .and_then(|c| c.text.as_ref())
                .map(TextBody::end)
            else {
                continue;
            };
            self.selection = Selection::Text {
                shape,
                cell: Some(at),
                anchor: TextPos::default(),
                caret: end,
            };
            self.format(format.clone());
        }
        self.selection = saved.clone();
        // The steps of the cells become one.
        Some(self.join_steps(depth, saved))
    }

    // --- Drawing ---

    /// The table being edited laid out with the cell's composition.
    pub(super) fn edited_table_layout(&mut self, shape: usize, at: Cell) -> Option<LaidShape> {
        let mut laid = self.table_layout(shape)?;
        let edited = self.text_layout(shape, Some(at))?;
        let origin = self.table_of(shape)?.merge_origin(at);
        if let Some(cell) = laid.cells.iter_mut().find(|c| c.at == origin) {
            cell.texts = edited.texts;
        }
        Some(laid)
    }

    /// The highlight over the cells selected.
    pub(super) fn draw_cell_selection(&mut self, page: Rect) {
        let _ = page;
        let Selection::Cells { shape, .. } = self.selection else {
            return;
        };
        let Some((_, range)) = self.target() else {
            return;
        };
        let Some(laid) = self.table_layout(shape) else {
            return;
        };
        let Some(found) = self.slide_shape(shape) else {
            return;
        };
        let (frame, transform) = self.placed(found);
        let mut highlight = self.style.accent;
        highlight[3] = 0x50;
        let s = self.s();
        for cell in laid.cells.iter().filter(|c| range.contains(c.at)) {
            let rect = inside(frame, cell.rect);
            self.ctx.set_transform(transform);
            self.ctx.set_paint(color(highlight));
            self.ctx.fill_rect(&rect);
            self.ctx.set_paint(color(self.style.accent));
            self.ctx.set_stroke(Stroke::new(s.max(1.0)));
            self.ctx.stroke_rect(&rect);
        }
        self.ctx.set_transform(vello_cpu::kurbo::Affine::IDENTITY);
    }

    /// The frame is as high as the rows are drawn when the text made them
    /// taller, and the rows that grew have their drawn heights (see
    /// [`grow_to_rows`]).
    pub(super) fn grow_table(&mut self, index: usize, shape: usize) {
        let Some(found) = self.presentation.slides[index].shapes.get(shape) else {
            return;
        };
        let mut grown = found.clone();
        if grow_to_rows(&mut self.shaper, &mut grown) {
            let slide = &mut Arc::make_mut(&mut self.presentation).slides[index];
            slide.shapes[shape] = grown;
        }
    }

    // --- Commands ---

    /// Whether the selection is in a table: its cells, or the table.
    pub fn in_table(&self) -> bool {
        self.target_all().is_some()
    }

    /// Insert a table of `rows` by `columns` in the middle of the slide,
    /// in PowerPoint's default style, and put the caret in its first cell.
    /// False when a number is not 1 to 75 or there is no slide.
    pub fn insert_table(&mut self, rows: usize, columns: usize) -> bool {
        self.commit_preedit();
        if !self.can_insert_table()
            || !(1..=MAX_TABLE_SIDE).contains(&rows)
            || !(1..=MAX_TABLE_SIDE).contains(&columns)
        {
            return false;
        }
        self.edit(None, move |slide, selection, (w, h)| {
            let look = slide.look.clone();
            let style = TableStyle::medium_style_2(look.accent, look.on_accent, [0, 0, 0, 0xFF]);
            let width = w * 4 / 5;
            // As high as the rows ask, at most four fifths of the slide.
            let height = (rows as i64 * NEW_ROW_HEIGHT).min(h * 4 / 5);
            let Some(table) = Table::new_table(rows, columns, (width, height), style, &look) else {
                return false;
            };
            let mut shape = new_table_shape(table, (w, h));
            shape.frame = super::place::free_frame(slide, shape.frame, (w, h));
            slide.shapes.push(shape);
            *selection = Selection::Text {
                shape: slide.shapes.len() - 1,
                cell: Some((0, 0)),
                anchor: TextPos::default(),
                caret: TextPos::default(),
            };
            true
        })
    }

    pub fn can_insert_table(&self) -> bool {
        self.count() > 0 && !self.presenting
    }

    pub fn can_insert_table_row(&self) -> bool {
        self.target().is_some_and(|(shape, _)| {
            self.table_of(shape)
                .is_some_and(|t| t.rows.len() < MAX_TABLE_SIDE)
        })
    }

    pub fn can_insert_table_column(&self) -> bool {
        self.target().is_some_and(|(shape, _)| {
            self.table_of(shape)
                .is_some_and(|t| t.columns.len() < MAX_TABLE_SIDE)
        })
    }

    /// A row above the first row of the cells selected, or below the last.
    pub fn insert_table_row(&mut self, below: bool) -> bool {
        self.commit_preedit();
        let Some((shape, range)) = self.target().filter(|_| self.can_insert_table_row()) else {
            return false;
        };
        let reference = if below { range.last.0 } else { range.first.0 };
        let at = if below { reference + 1 } else { reference };
        let column = range.first.1;
        self.edit(None, move |slide, selection, _| {
            let Some(found) = slide.shapes.get_mut(shape) else {
                return false;
            };
            let Some(table) = found.table.as_mut() else {
                return false;
            };
            if !table.insert_row(at, reference) {
                return false;
            }
            aster_slides::table::fit_frame(found);
            let row = if below { reference } else { reference + 1 };
            *selection = Selection::Text {
                shape,
                cell: Some((row, column)),
                anchor: TextPos::default(),
                caret: TextPos::default(),
            };
            true
        })
    }

    /// A column left of the first column of the cells selected, or right
    /// of the last.
    pub fn insert_table_column(&mut self, right: bool) -> bool {
        self.commit_preedit();
        let Some((shape, range)) = self.target().filter(|_| self.can_insert_table_column()) else {
            return false;
        };
        let reference = if right { range.last.1 } else { range.first.1 };
        let at = if right { reference + 1 } else { reference };
        let row = range.first.0;
        self.edit(None, move |slide, selection, _| {
            let Some(found) = slide.shapes.get_mut(shape) else {
                return false;
            };
            let Some(table) = found.table.as_mut() else {
                return false;
            };
            if !table.insert_column(at, reference) {
                return false;
            }
            aster_slides::table::fit_frame(found);
            let column = if right { reference } else { reference + 1 };
            *selection = Selection::Text {
                shape,
                cell: Some((row, column)),
                anchor: TextPos::default(),
                caret: TextPos::default(),
            };
            true
        })
    }

    pub fn can_delete_table_rows(&self) -> bool {
        self.target().is_some()
    }

    pub fn can_delete_table_columns(&self) -> bool {
        self.target().is_some()
    }

    /// Delete the rows of the cells selected; all of them delete the table.
    pub fn delete_table_rows(&mut self) -> bool {
        self.delete_lines(true)
    }

    /// Delete the columns of the cells selected.
    pub fn delete_table_columns(&mut self) -> bool {
        self.delete_lines(false)
    }

    fn delete_lines(&mut self, rows: bool) -> bool {
        self.commit_preedit();
        let Some((shape, range)) = self.target() else {
            return false;
        };
        let (first, last) = if rows {
            (range.first.0, range.last.0)
        } else {
            (range.first.1, range.last.1)
        };
        let keep = if rows { range.first.1 } else { range.first.0 };
        self.edit(None, move |slide, selection, _| {
            let Some(found) = slide.shapes.get_mut(shape) else {
                return false;
            };
            let Some(table) = found.table.as_mut() else {
                return false;
            };
            let count = if rows {
                table.rows.len()
            } else {
                table.columns.len()
            };
            if first == 0 && last + 1 >= count {
                slide.shapes.remove(shape);
                *selection = Selection::None;
                return true;
            }
            let done = if rows {
                table.delete_rows(first, last)
            } else {
                table.delete_columns(first, last)
            };
            if !done {
                return false;
            }
            aster_slides::table::fit_frame(found);
            let table = found.table.as_ref().expect("a table");
            let cell = if rows {
                (
                    first.min(table.rows.len() - 1),
                    keep.min(table.columns.len() - 1),
                )
            } else {
                (
                    keep.min(table.rows.len() - 1),
                    first.min(table.columns.len() - 1),
                )
            };
            *selection = Selection::Text {
                shape,
                cell: Some(table.merge_origin(cell)),
                anchor: TextPos::default(),
                caret: TextPos::default(),
            };
            true
        })
    }

    /// With cells selected, select all cells of the table (Cmd+A).
    pub(super) fn select_all_cells(&mut self) -> bool {
        let Selection::Cells { shape, .. } = self.selection else {
            return false;
        };
        let Some(table) = self.slide_shape(shape).and_then(|s| s.table.as_ref()) else {
            return false;
        };
        let (rows, columns) = (table.rows.len(), table.columns.len());
        if rows == 0 || columns == 0 {
            return false;
        }
        let all = Selection::Cells {
            shape,
            anchor: (0, 0),
            head: (rows - 1, columns - 1),
        };
        if self.selection == all {
            return false;
        }
        self.selection = all;
        self.touch();
        true
    }

    pub fn can_merge_cells(&self) -> bool {
        let Some((shape, range)) = self.target() else {
            return false;
        };
        let Some(table) = self.table_of(shape) else {
            return false;
        };
        range.first != range.last
            && !table.cell(range.first).is_some_and(|c| {
                c.span
                    == (
                        (range.last.1 - range.first.1 + 1) as u32,
                        (range.last.0 - range.first.0 + 1) as u32,
                    )
            })
    }

    /// Merge the cells selected into one; their text joins.
    pub fn merge_cells(&mut self) -> bool {
        self.commit_preedit();
        let Some((shape, range)) = self.target().filter(|_| self.can_merge_cells()) else {
            return false;
        };
        self.edit(None, move |slide, selection, _| {
            let Some(table) = slide.shapes.get_mut(shape).and_then(|s| s.table.as_mut()) else {
                return false;
            };
            if !table.merge(range) {
                return false;
            }
            let end = table
                .cell(range.first)
                .and_then(|c| c.text.as_ref())
                .map(TextBody::end)
                .unwrap_or_default();
            *selection = Selection::Text {
                shape,
                cell: Some(range.first),
                anchor: end,
                caret: end,
            };
            true
        })
    }

    pub fn can_split_cell(&self) -> bool {
        self.target().is_some_and(|(shape, range)| {
            self.table_of(shape)
                .is_some_and(|t| t.is_merged(range.first))
        })
    }

    /// Split the merged cell with the caret (or the first of the range)
    /// into its cells.
    pub fn split_cell(&mut self) -> bool {
        self.commit_preedit();
        let Some((shape, range)) = self.target().filter(|_| self.can_split_cell()) else {
            return false;
        };
        self.edit(None, move |slide, selection, _| {
            let Some(table) = slide.shapes.get_mut(shape).and_then(|s| s.table.as_mut()) else {
                return false;
            };
            let at = table.merge_origin(range.first);
            if !table.split(at) {
                return false;
            }
            *selection = Selection::Text {
                shape,
                cell: Some(at),
                anchor: TextPos::default(),
                caret: TextPos::default(),
            };
            true
        })
    }

    /// With cells, or the table, selected.
    pub fn can_format_cells(&self) -> bool {
        self.target_all().is_some()
    }

    /// Fill the cells selected (or all, with the table selected):
    /// `Some(Some(color))`, `Some(None)` for no fill, `None` for what the
    /// table's style gives.
    pub fn set_cell_fill(&mut self, fill: Option<Option<Rgba>>) -> bool {
        self.commit_preedit();
        let Some((shape, range)) = self.target_all() else {
            return false;
        };
        let fill = fill.map(|inner| inner.map(Fill::Solid));
        self.edit(None, move |slide, _, _| {
            let Some(table) = slide.shapes.get_mut(shape).and_then(|s| s.table.as_mut()) else {
                return false;
            };
            table.set_fill(range, fill)
        })
    }

    /// Anchor the text of the cells selected (or all) at the top, middle
    /// or bottom.
    pub fn set_cell_anchor(&mut self, anchor: Anchor) -> bool {
        self.commit_preedit();
        let Some((shape, range)) = self.target_all() else {
            return false;
        };
        self.edit(None, move |slide, _, _| {
            let Some(table) = slide.shapes.get_mut(shape).and_then(|s| s.table.as_mut()) else {
                return false;
            };
            table.set_anchor(range, anchor)
        })
    }

    pub fn can_distribute_rows(&self) -> bool {
        self.target_all()
            .is_some_and(|(shape, _)| self.table_of(shape).is_some_and(|t| t.rows.len() > 1))
    }

    pub fn can_distribute_columns(&self) -> bool {
        self.target_all()
            .is_some_and(|(shape, _)| self.table_of(shape).is_some_and(|t| t.columns.len() > 1))
    }

    /// Make the rows selected equally high (a single row: all rows).
    pub fn distribute_table_rows(&mut self) -> bool {
        self.distribute_cells(true)
    }

    /// Make the columns selected equally wide (a single column: all).
    pub fn distribute_table_columns(&mut self) -> bool {
        self.distribute_cells(false)
    }

    fn distribute_cells(&mut self, rows: bool) -> bool {
        self.commit_preedit();
        let Some((shape, range)) = self.target_all() else {
            return false;
        };
        self.edit(None, move |slide, _, _| {
            let Some(found) = slide.shapes.get_mut(shape) else {
                return false;
            };
            let Some(table) = found.table.as_mut() else {
                return false;
            };
            let (first, last, count) = if rows {
                (range.first.0, range.last.0, table.rows.len())
            } else {
                (range.first.1, range.last.1, table.columns.len())
            };
            let (first, last) = if first == last {
                (0, count - 1)
            } else {
                (first, last)
            };
            let done = if rows {
                table.distribute_rows(first, last)
            } else {
                table.distribute_columns(first, last)
            };
            if done {
                aster_slides::table::fit_frame(found);
            }
            done
        })
    }
}

mod cell_clip;
mod cell_commands;
pub use cell_commands::CellMargins;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_batch3;
#[cfg(test)]
mod tests_cell_looks;
