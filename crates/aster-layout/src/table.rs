//! Tables: grid, rows, cells and what is drawn for them.
//!
//! A table is laid out as a whole into rows of known height; the flow then
//! decides which rows go on which page. A row is put on a page as one or
//! more slices (`Slice`): a row that is taller than a page is cut between
//! lines of its cells.

use aster_writer::{Align, Border, CellAlign, Path, RowHeight, Table, TextDir, VMerge};

use crate::cx::{Cx, EmitCtx, Entry, Layer, Out, Paths, Stack, border_color, rule_style};
use crate::display::{Item, MarkItem, MarkKind, Rect, Rgba, RuleStyle};
use crate::query::{GridRow, TableGrid};
use crate::shape::pt;
use crate::turned::{origin_in, turn_of};

/// Most grid columns taken from a table.
const MAX_COLUMNS: usize = 1_000;
/// A row is never taller than this, points.
const MAX_ROW: f32 = 50_000.0;
/// Opacity (of 255) of the tint over the cells of a tracked inserted or
/// deleted row.
const TRACKED_ROW_TINT: u8 = 0x30;
/// The bar of a change of formatting, as for a paragraph's.
const FORMAT_BAR: Rgba = [0x60, 0x60, 0x60, 0xff];

pub(crate) struct RowLayout {
    pub top: f32,
    pub height: f32,
    pub exact: bool,
    pub cant_split: bool,
    pub header: bool,
    /// A row inserted or deleted with change tracking, with markup shown:
    /// its author's colour and whether it was deleted.
    pub tracked: Option<(Rgba, bool)>,
    /// The colour of a change bar beside the row: it was inserted or deleted
    /// as a row, or its row, a cell or its table (first row) has a tracked
    /// change of properties.
    pub bar: Option<Rgba>,
}

pub(crate) struct CellLayout {
    pub row0: usize,
    /// Rows it covers.
    pub rows: usize,
    pub col0: usize,
    pub cols: usize,
    pub stack: Stack,
    /// Left, top, right, bottom.
    pub margins: [f32; 4],
    /// Content shift down for the vertical alignment.
    pub voff: f32,
    pub shading: Option<Rgba>,
    pub borders: [Option<Border>; 4],
    /// A cell inserted or deleted with change tracking, with markup shown:
    /// its author's colour and whether it was deleted.
    pub tint: Option<(Rgba, bool)>,
    /// The colour of a tracked change of the cell's properties or merge.
    pub format_bar: Option<Rgba>,
    align: CellAlign,
    /// Its row and its place in the row's cells.
    at: (usize, usize),
    /// The way the text runs in it. When it is not horizontal the stack is
    /// laid out as a turned block (`turned.rs`) whose lines are `line_len`
    /// long and `voff` is how far the lines are moved from the side they
    /// start at, across the cell.
    pub direction: TextDir,
    pub line_len: f32,
    /// The cell has text, a table or a drawing.
    filled: bool,
}

pub(crate) struct TableLayout {
    /// Where the table is in its story, when it can be pointed at.
    pub path: Option<Path>,
    /// Left edge relative to the container's left.
    pub x: f32,
    /// Grid lines relative to the table's left edge.
    pub cols: Vec<f32>,
    pub rows: Vec<RowLayout>,
    pub cells: Vec<CellLayout>,
    /// The cell at each grid position of each row.
    pub owner: Vec<Vec<Option<usize>>>,
}

/// A part of a row put on a page: `c0..c1` of its height.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Slice {
    pub row: usize,
    pub c0: f32,
    pub c1: f32,
    pub repeat: bool,
}

impl TableLayout {
    pub fn height(&self) -> f32 {
        self.rows.last().map_or(0.0, |row| row.top + row.height)
    }

    /// Rows at the top marked as headers.
    pub fn header_rows(&self) -> usize {
        self.rows.iter().take_while(|row| row.header).count()
    }

    /// Where a row may be cut next after `c0`, no further than `target`
    /// (in the row's own height): not through a line of any cell.
    pub fn cut(&self, row: usize, c0: f32, target: f32) -> f32 {
        let layout = &self.rows[row];
        if target >= layout.height - 0.01 {
            return layout.height;
        }
        let pieces = self.pieces_of_row(row);
        let mut cut = target;
        loop {
            let mut moved = false;
            for &(top, bottom) in &pieces {
                if top < cut && bottom > cut + 0.01 && top > c0 + 0.01 {
                    cut = top;
                    moved = true;
                }
            }
            if !moved {
                break;
            }
        }
        if cut <= c0 + 0.01 {
            // Nothing fits: take the first line of whatever comes next.
            cut = pieces
                .iter()
                .filter(|(top, bottom)| *top >= c0 - 0.01 && *bottom > c0 + 0.01)
                .map(|(_, bottom)| *bottom)
                .fold(f32::INFINITY, f32::min);
            if !cut.is_finite() {
                cut = layout.height;
            }
        }
        cut.min(layout.height)
    }

    /// The lines of a row's cells as `(top, bottom)` in the row's height.
    pub(crate) fn pieces_of_row(&self, row: usize) -> Vec<(f32, f32)> {
        let layout = &self.rows[row];
        let mut out = Vec::new();
        for ci in self.owner[row].iter().flatten() {
            let cell = &self.cells[*ci];
            if cell.col0 > 0 && self.owner[row][cell.col0 - 1] == Some(*ci) {
                continue;
            }
            let group = layout.top - self.rows[cell.row0].top;
            if cell.direction.is_vertical() {
                // A turned cell is not cut through: it is one piece.
                out.push((
                    cell.margins[1] - group,
                    cell.margins[1] + cell.line_len - group,
                ));
                continue;
            }
            let base = cell.margins[1] + cell.voff - group;
            for (top, bottom) in cell.stack.pieces() {
                out.push((base + top, base + bottom));
            }
        }
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.dedup();
        out
    }
}

impl Stack {
    /// The units content can be cut between: lines and rows of nested
    /// tables, as `(top, bottom)`.
    pub fn pieces(&self) -> Vec<(f32, f32)> {
        let mut out = Vec::new();
        for entry in &self.entries {
            match entry {
                Entry::Para(p) => {
                    for line in p.shaped.paragraph.lines() {
                        out.push((p.top + line.top, p.top + line.top + line.height));
                    }
                }
                Entry::Table(table, _, top) => {
                    for (r, row) in table.rows.iter().enumerate() {
                        let at = top + row.top;
                        let inner = table.pieces_of_row(r);
                        if inner.is_empty() {
                            out.push((at, at + row.height));
                        }
                        out.extend(inner.into_iter().map(|(a, b)| (at + a, at + b)));
                    }
                }
            }
        }
        out
    }
}

fn resolve(a: Option<&Border>, b: Option<&Border>) -> Option<Border> {
    match (a, b) {
        (Some(a), Some(b)) => Some(if b.width > a.width { *b } else { *a }),
        (Some(a), None) => Some(*a),
        (None, Some(b)) => Some(*b),
        (None, None) => None,
    }
}

impl Cx<'_> {
    pub fn layout_table(
        &mut self,
        table: &Table,
        path: Option<&Path>,
        width: f32,
        depth: u8,
    ) -> TableLayout {
        let width = width.max(1.0);
        // The grid: as given, widened for rows that have more columns.
        let mut need = 0usize;
        for row in &table.rows {
            let mut n = row.grid_before as usize + row.grid_after as usize;
            for cell in &row.cells {
                n += cell.span.max(1) as usize;
            }
            need = need.max(n.min(MAX_COLUMNS));
        }
        let mut widths: Vec<f32> = table
            .columns
            .iter()
            .take(MAX_COLUMNS)
            .map(|w| pt(*w).max(0.0))
            .collect();
        if widths.len() < need {
            let each = if widths.iter().sum::<f32>() > 0.0 {
                widths.iter().sum::<f32>() / widths.len() as f32
            } else {
                width / need.max(1) as f32
            };
            widths.resize(need, each);
        }
        if widths.iter().sum::<f32>() <= 0.0 {
            let each = width / widths.len().max(1) as f32;
            widths.iter_mut().for_each(|w| *w = each);
        }
        let ncols = widths.len();
        let mut cols = Vec::with_capacity(ncols + 1);
        let mut at = 0.0;
        cols.push(0.0);
        for w in &widths {
            at += w;
            cols.push(at);
        }
        let total = at;

        let props = &table.props;
        let margin = pt(props.cell_margins[0]).max(0.0);
        let x = match props.align {
            Align::Center => (width - total) / 2.0 + pt(props.indent),
            Align::Right => width - total + pt(props.indent),
            _ => pt(props.indent) - margin,
        };

        let nrows = table.rows.len();
        let mut owner: Vec<Vec<Option<usize>>> = vec![vec![None; ncols]; nrows];
        let mut cells: Vec<CellLayout> = Vec::new();
        // Cells to lay out turned: the cell, its row and its place in it.
        let mut turned: Vec<(usize, usize, usize)> = Vec::new();
        for (r, row) in table.rows.iter().enumerate() {
            let mut col = (row.grid_before as usize).min(ncols);
            for (c, cell) in row.cells.iter().enumerate() {
                if col >= ncols {
                    break;
                }
                let span = (cell.span.max(1) as usize).min(ncols - col);
                let continued = (cell.merge == VMerge::Continue && r > 0)
                    .then(|| owner[r - 1][col])
                    .flatten()
                    .filter(|&ci| cells[ci].col0 == col && cells[ci].cols == span);
                let id = if let Some(start) = continued {
                    cells[start].rows += 1;
                    if let Some(table_path) = path {
                        // What the covered cell shows is the start cell's: a
                        // place in it is a place there.
                        let (sr, sc) = cells[start].at;
                        let mut key = table_path.steps.clone();
                        key.extend([r as u32, c as u32]);
                        self.redirects
                            .push((table_path.with_steps(key), table_path.cell_block(sr, sc, 0)));
                    }
                    start
                } else {
                    let [ml, mt, mr, mb] = cell.margins.map(|m| pt(m).max(0.0));
                    // The borders' own width is part of the row: half of each
                    // lies inside it.
                    let border = |side: usize| cell.borders[side].map_or(0.0, |b| b.width.max(0.0));
                    let (mt, mb) = (mt + border(1) / 2.0, mb + border(3) / 2.0);
                    let inner = (cols[col + span] - cols[col] - ml - mr).max(1.0);
                    let paths = match path {
                        Some(table_path) => Paths::Cell(table_path.clone(), r, c),
                        None => Paths::None,
                    };
                    let outer = self.background;
                    self.background = cell.shading.or(outer);
                    // A cell whose text runs down or up the page is laid out
                    // once the rows have their heights; nothing is turned
                    // inside what is turned already.
                    let direction = if self.turned || self.vsection {
                        TextDir::Horizontal
                    } else {
                        cell.direction
                    };
                    let stack = if direction.is_vertical() {
                        turned.push((cells.len(), r, c));
                        Stack {
                            entries: Vec::new(),
                            height: 0.0,
                        }
                    } else {
                        self.layout_stack(&cell.blocks, &paths, inner, depth)
                    };
                    self.background = outer;
                    cells.push(CellLayout {
                        row0: r,
                        rows: 1,
                        col0: col,
                        cols: span,
                        stack,
                        margins: [ml, mt, mr, mb],
                        voff: 0.0,
                        shading: cell.shading,
                        borders: cell.borders,
                        tint: self.markup.as_ref().and_then(|m| {
                            let t = &cell.track;
                            t.deleted
                                .as_ref()
                                .map(|c| (m.color(&c.author), true))
                                .or_else(|| {
                                    t.inserted.as_ref().map(|c| (m.color(&c.author), false))
                                })
                        }),
                        // As a paragraph's change of formatting: a grey bar;
                        // a merge has the author's colour.
                        format_bar: self.markup.as_ref().and_then(|m| {
                            let t = &cell.track;
                            if t.was.as_ref().is_some_and(|w| !w.rejected) {
                                Some(FORMAT_BAR)
                            } else {
                                t.merged
                                    .as_ref()
                                    .filter(|w| !w.rejected)
                                    .map(|w| m.color(&w.change.author))
                            }
                        }),
                        align: cell.align,
                        at: (r, c),
                        direction,
                        line_len: 0.0,
                        filled: has_content(&cell.blocks),
                    });
                    cells.len() - 1
                };
                for slot in &mut owner[r][col..col + span] {
                    *slot = Some(id);
                }
                col += span;
            }
        }

        // Row heights: what the cells that are in one row need, then what
        // the cells merged over several rows still lack.
        let mut heights = vec![0.0f32; nrows];
        for cell in &cells {
            if cell.rows == 1 && !cell.direction.is_vertical() {
                let need = cell.stack.height + cell.margins[1] + cell.margins[3];
                heights[cell.row0] = heights[cell.row0].max(need);
            }
        }
        for (r, row) in table.rows.iter().enumerate() {
            heights[r] = match row.height {
                RowHeight::Auto => heights[r],
                RowHeight::AtLeast(v) => heights[r].max(pt(v)),
                RowHeight::Exactly(v) => pt(v).max(0.0),
            }
            .min(MAX_ROW);
        }
        // The text of a turned cell in a row that has no height of its own
        // and no other text sets the row: its longest paragraph on one line,
        // as far as the page is tall.
        for &(index, r, c) in &turned {
            let (rows, filled, margins) = {
                let cell = &cells[index];
                (cell.rows, cell.filled, cell.margins)
            };
            if rows != 1 || !matches!(table.rows[r].height, RowHeight::Auto) {
                continue;
            }
            let others = cells.iter().any(|o| {
                o.row0 <= r && r < o.row0 + o.rows && !o.direction.is_vertical() && o.filled
            });
            if others || !filled {
                continue;
            }
            let longest = self.one_line(&table.rows[r].cells[c].blocks);
            let cap = self.max_object.max(1.0);
            let need = (longest + margins[1] + margins[3]).min(cap);
            heights[r] = heights[r].max(need).min(MAX_ROW);
        }
        for cell in &cells {
            if cell.rows > 1 && !cell.direction.is_vertical() {
                let need = cell.stack.height + cell.margins[1] + cell.margins[3];
                let have: f32 = heights[cell.row0..cell.row0 + cell.rows].iter().sum();
                if need > have {
                    let last = cell.row0 + cell.rows - 1;
                    if !matches!(table.rows[last].height, RowHeight::Exactly(_)) {
                        heights[last] += (need - have).min(MAX_ROW);
                    }
                }
            }
        }
        let mut rows = Vec::with_capacity(nrows);
        let mut top = 0.0;
        for (r, row) in table.rows.iter().enumerate() {
            let tracked = self.markup.as_ref().and_then(|markup| {
                row.deleted
                    .as_ref()
                    .map(|change| (markup.color(&change.author), true))
                    .or_else(|| {
                        row.inserted
                            .as_ref()
                            .map(|change| (markup.color(&change.author), false))
                    })
            });
            // Row and table changes of formatting have the grey bar of a
            // paragraph's.
            let bar = self.markup.as_ref().and_then(|_| {
                let formatted = row.track.was.as_ref().is_some_and(|w| !w.rejected)
                    || row.track.ex_was.as_ref().is_some_and(|w| !w.rejected)
                    || (r == 0
                        && (table.track.was.as_ref().is_some_and(|w| !w.rejected)
                            || table.track.grid_was.as_ref().is_some_and(|w| !w.rejected)));
                formatted.then_some(FORMAT_BAR)
            });
            let bar = tracked.map(|(color, _)| color).or(bar);
            rows.push(RowLayout {
                bar,
                top,
                height: heights[r],
                exact: matches!(row.height, RowHeight::Exactly(_)),
                // A row with a turned cell is not cut through (unless it is
                // taller than a page).
                cant_split: row.cant_split
                    || cells
                        .iter()
                        .any(|c| c.direction.is_vertical() && c.row0 <= r && r < c.row0 + c.rows),
                header: row.header,
                tracked,
            });
            top += heights[r];
        }
        // Turned cells, now that the height of their lines is known.
        for &(index, r, c) in &turned {
            let (group, margins, span) = {
                let cell = &cells[index];
                let last = &rows[cell.row0 + cell.rows - 1];
                (
                    last.top + last.height - rows[cell.row0].top,
                    cell.margins,
                    cols[cell.col0 + cell.cols] - cols[cell.col0],
                )
            };
            let line_len = (group - margins[1] - margins[3]).max(1.0);
            let inner = (span - margins[0] - margins[2]).max(1.0);
            let paths = match path {
                Some(table_path) => Paths::Cell(table_path.clone(), r, c),
                None => Paths::None,
            };
            let shading = cells[index].shading;
            let outer = self.background;
            self.background = shading.or(outer);
            let stack = self.layout_turned(&table.rows[r].cells[c].blocks, &paths, line_len, depth);
            self.background = outer;
            let cell = &mut cells[index];
            cell.stack = stack;
            cell.line_len = line_len;
            // How far the lines are moved from the side they start at.
            let room = inner - cell.stack.height;
            cell.voff = match cell.align {
                CellAlign::Top => 0.0,
                CellAlign::Center => room / 2.0,
                CellAlign::Bottom => room,
            }
            .max(0.0);
        }
        for cell in &mut cells {
            if cell.direction.is_vertical() {
                continue;
            }
            let group = rows[cell.row0 + cell.rows - 1].top
                + rows[cell.row0 + cell.rows - 1].height
                - rows[cell.row0].top;
            let room = group - cell.margins[1] - cell.margins[3] - cell.stack.height;
            cell.voff = match cell.align {
                CellAlign::Top => 0.0,
                CellAlign::Center => room / 2.0,
                CellAlign::Bottom => room,
            }
            .max(0.0);
        }
        TableLayout {
            path: path.cloned(),
            x,
            cols,
            rows,
            cells,
            owner,
        }
    }

    /// Draw rows `from..to` of a table nested in a stack.
    #[allow(clippy::too_many_arguments)]
    pub fn emit_nested_table(
        &mut self,
        table: &TableLayout,
        ox: f32,
        oy: f32,
        s0: f32,
        s1: f32,
        ec: &EmitCtx,
        out: &mut Out<'_>,
    ) {
        // Rows, or the parts of them, that lie in `s0..s1`.
        let slices: Vec<Slice> = table
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| {
                (row.top >= s0 && row.top < s1)
                    || (row.top < s0 && row.top + row.height > s0 + 0.01)
            })
            .map(|(r, row)| Slice {
                row: r,
                c0: (s0 - row.top).max(0.0).min(row.height),
                c1: (s1 - row.top).min(row.height).max(0.0),
                repeat: false,
            })
            .filter(|s| s.c1 > s.c0 || s.c0 == 0.0)
            .collect();
        if let Some(first) = slices.first() {
            let y = oy + table.rows[first.row].top + first.c0;
            self.emit_row_slices(table, &slices, ox, y, ec, out);
        }
    }

    /// Put slices of rows on the page one under the other from `y_start`;
    /// returns the height they take.
    pub fn emit_row_slices(
        &mut self,
        table: &TableLayout,
        slices: &[Slice],
        ox: f32,
        y_start: f32,
        ec: &EmitCtx,
        out: &mut Out<'_>,
    ) -> f32 {
        let ncols = table.cols.len().saturating_sub(1);
        let mut y = y_start;
        let mut tops = Vec::with_capacity(slices.len() + 1);
        for slice in slices {
            tops.push(y);
            let row = &table.rows[slice.row];
            let (y_top, y_bot) = (y, y + (slice.c1 - slice.c0));
            let mut c = 0;
            // The left and right edge of the cells of the row, for the line
            // through a deleted row.
            let mut edges: Option<(f32, f32)> = None;
            let mut bar = row.bar;
            // Where the end-of-row mark goes (with formatting marks): the
            // baseline and size of the first line of the row's first cell.
            let mut row_mark: Option<(f32, f32)> = None;
            while c < ncols {
                let Some(ci) = table.owner[slice.row][c] else {
                    c += 1;
                    continue;
                };
                let cell = &table.cells[ci];
                c = cell.col0 + cell.cols;
                let (x0, x1) = (
                    ox + table.cols[cell.col0],
                    ox + table.cols[cell.col0 + cell.cols],
                );
                let rect = Rect::new(x0, y_top, x1, y_bot);
                if let Some(color) = cell.shading {
                    out.layers.shade.push(Item::Fill { rect, color });
                }
                if let Some((color, deleted)) = cell.tint {
                    out.layers.shade.push(Item::Fill {
                        rect,
                        color: [color[0], color[1], color[2], TRACKED_ROW_TINT],
                    });
                    if deleted {
                        out.layers.rules.push(Item::Rule {
                            from: (x0, y_top),
                            to: (x1, y_bot),
                            width: 1.0,
                            color,
                            style: RuleStyle::Single,
                        });
                    }
                }
                if let Some(color) = cell.format_bar.or(cell.tint.map(|t| t.0)) {
                    bar = bar.or(Some(color));
                }
                if let Some((color, _)) = row.tracked {
                    // A light tint of the author's colour over the shading.
                    out.layers.shade.push(Item::Fill {
                        rect,
                        color: [color[0], color[1], color[2], TRACKED_ROW_TINT],
                    });
                    edges = Some(edges.map_or((x0, x1), |(a, b)| (a.min(x0), b.max(x1))));
                }
                if cell.stack.entries.is_empty() {
                    continue;
                }
                let group = row.top - table.rows[cell.row0].top;
                let (c0g, c1g) = (group + slice.c0, group + slice.c1);
                if cell.direction.is_vertical() {
                    // The cell's text runs down or up the page: the block is
                    // put as a whole and clipped to the cell.
                    let (turn, upright) = turn_of(cell.direction);
                    let content = Rect::new(
                        x0 + cell.margins[0],
                        y_top - c0g + cell.margins[1],
                        (x1 - cell.margins[2]).max(x0 + cell.margins[0]),
                        y_top - c0g + cell.margins[1] + cell.line_len,
                    );
                    let origin = origin_in(turn, content, cell.voff);
                    let cell_ec = EmitCtx {
                        bounds: Some(rect),
                        column: content,
                        repeat: ec.repeat || slice.repeat,
                        cell_end: true,
                        ..*ec
                    };
                    out.layers.body.push(Item::PushClip(rect));
                    self.emit_turned(
                        &cell.stack,
                        turn,
                        upright,
                        origin,
                        cell.line_len,
                        content.x1 - content.x0,
                        &cell_ec,
                        out,
                    );
                    out.layers.body.push(Item::PopClip);
                    continue;
                }
                let shift = cell.margins[1] + cell.voff;
                let s0 = if c0g <= 0.01 {
                    f32::NEG_INFINITY
                } else {
                    c0g - shift
                };
                let last_of_group = slice.row + 1 == cell.row0 + cell.rows;
                let s1 = if last_of_group && slice.c1 >= row.height - 0.01 {
                    f32::INFINITY
                } else {
                    c1g - shift
                };
                let content_y = y_top - c0g + shift;
                let offset = if s0.is_finite() { s0 } else { 0.0 };
                if self.lay.marks
                    && row_mark.is_none()
                    && c0g <= 0.01
                    && cell.row0 == slice.row
                    && let Some(Entry::Para(p)) = cell.stack.entries.first()
                    && let Some(line) = p.shaped.paragraph.lines().first()
                {
                    row_mark = Some((
                        content_y + p.top + line.baseline,
                        (line.height / 1.2).clamp(6.0, 24.0),
                    ));
                }
                let clip = row.exact || slice.c0 > 0.01 || slice.c1 < row.height - 0.01;
                if clip {
                    out.layers.body.push(Item::PushClip(rect));
                }
                let inner = Rect::new(
                    x0 + cell.margins[0],
                    y_top,
                    (x1 - cell.margins[2]).max(x0 + cell.margins[0]),
                    y_bot,
                );
                let cell_ec = EmitCtx {
                    bounds: Some(rect),
                    column: inner,
                    repeat: ec.repeat || slice.repeat,
                    cell_end: true,
                    ..*ec
                };
                self.emit_stack(
                    &cell.stack,
                    x0 + cell.margins[0],
                    content_y + offset,
                    s0,
                    s1,
                    &cell_ec,
                    out,
                );
                if clip {
                    out.layers.body.push(Item::PopClip);
                }
            }
            if let Some((baseline, size)) = row_mark {
                out.layers.body.push(Item::Mark(MarkItem {
                    kind: MarkKind::CellEnd,
                    x: ox + table.cols[ncols] + 1.0,
                    baseline,
                    width: size * 0.6,
                    size,
                    label: None,
                }));
            }
            if let Some(color) = bar
                && ec.depth == 0
                && !self.turned
            {
                let x = (ec.margin.x0 - 5.0).max(1.5);
                out.layers.rules.push(Item::Rule {
                    from: (x, y_top),
                    to: (x, y_bot),
                    width: 1.5,
                    color,
                    style: RuleStyle::Single,
                });
            }
            if let (Some((color, true)), Some((left, right))) = (row.tracked, edges) {
                let mid = (y_top + y_bot) / 2.0;
                out.layers.rules.push(Item::Rule {
                    from: (left, mid),
                    to: (right, mid),
                    width: 1.0,
                    color,
                    style: RuleStyle::Single,
                });
            }
            y = y_bot;
        }
        tops.push(y);
        if ec.record
            && let Some(path) = &table.path
            && !slices.is_empty()
        {
            let columns = (0..=ncols).map(|g| ox + table.cols[g]).collect();
            let rows = slices
                .iter()
                .enumerate()
                .map(|(i, slice)| {
                    let owners = &table.owner[slice.row];
                    let edges = (0..=ncols)
                        .map(|g| {
                            let left = if g > 0 { owners[g - 1] } else { None };
                            let right = if g < ncols { owners[g] } else { None };
                            left != right
                        })
                        .collect();
                    // The cell ends here unless a merge goes on below.
                    let ends = owners
                        .iter()
                        .map(|owner| {
                            owner.is_some_and(|ci| {
                                let cell = &table.cells[ci];
                                slice.row + 1 == cell.row0 + cell.rows
                            })
                        })
                        .collect();
                    let height = table.rows[slice.row].height;
                    GridRow {
                        row: slice.row,
                        top: tops[i],
                        bottom: tops[i + 1],
                        height,
                        starts: slice.c0 <= 0.01,
                        finishes: slice.c1 >= height - 0.01,
                        repeat: slice.repeat,
                        edges,
                        ends,
                    }
                })
                .collect();
            out.grids.push(TableGrid {
                table: path.clone(),
                page: ec.page,
                columns,
                rows,
            });
        }

        // Borders: each edge once, from the cells on both sides of it.
        let cell_border = |ci: Option<usize>, side: usize| -> Option<&Border> {
            ci.and_then(|ci| table.cells[ci].borders[side].as_ref())
        };
        for (i, slice) in slices.iter().enumerate() {
            let owners = &table.owner[slice.row];
            let (y0, y1) = (tops[i], tops[i + 1]);
            for g in 0..=ncols {
                let left = if g > 0 { owners[g - 1] } else { None };
                let right = if g < ncols { owners[g] } else { None };
                if left.is_some() && left == right {
                    continue;
                }
                if let Some(b) = resolve(cell_border(left, 2), cell_border(right, 0)) {
                    self.rule(
                        out,
                        &b,
                        (ox + table.cols[g], y0 - b.width / 2.0),
                        (ox + table.cols[g], y1 + b.width / 2.0),
                    );
                }
            }
        }
        for i in 0..=slices.len() {
            let above = i
                .checked_sub(1)
                .map(|j| (slices[j], &table.owner[slices[j].row]));
            let below = slices.get(i).map(|s| (*s, &table.owner[s.row]));
            // Not at an edge that is only a cut through a row.
            if let Some((s, _)) = &below
                && i == 0
                && s.c0 > 0.01
            {
                continue;
            }
            if let Some((s, _)) = &above
                && i == slices.len()
                && s.c1 < table.rows[s.row].height - 0.01
            {
                continue;
            }
            let y = tops[i];
            let mut c = 0;
            while c < ncols {
                let a = above.as_ref().and_then(|(_, owners)| owners[c]);
                let b = below.as_ref().and_then(|(_, owners)| owners[c]);
                let internal = a.is_some() && a == b;
                // A merged cell continuing past the page edge has no edge.
                let a_goes_on = i == slices.len()
                    && a.is_some_and(|ci| {
                        let cell = &table.cells[ci];
                        slices[i - 1].row + 1 < cell.row0 + cell.rows
                    });
                let border = if internal || a_goes_on {
                    None
                } else {
                    resolve(cell_border(a, 3), cell_border(b, 1))
                };
                let mut end = c + 1;
                while end < ncols {
                    let a2 = above.as_ref().and_then(|(_, owners)| owners[end]);
                    let b2 = below.as_ref().and_then(|(_, owners)| owners[end]);
                    let border2 =
                        if (a2.is_some() && a2 == b2) || (a2.is_some() && a2 == a && a_goes_on) {
                            None
                        } else {
                            resolve(cell_border(a2, 3), cell_border(b2, 1))
                        };
                    if border2 != border {
                        break;
                    }
                    end += 1;
                }
                if let Some(b) = border {
                    self.rule(
                        out,
                        &b,
                        (ox + table.cols[c] - b.width / 2.0, y),
                        (ox + table.cols[end] + b.width / 2.0, y),
                    );
                }
                c = end;
            }
        }
        y - y_start
    }

    fn rule(&self, out: &mut Out<'_>, border: &Border, from: (f32, f32), to: (f32, f32)) {
        out.layers.rules.push(Item::Rule {
            from,
            to,
            width: border.width.max(0.25),
            color: border_color(border),
            style: rule_style(border.style),
        });
    }
}

/// Whether blocks have text, a table or a drawing.
fn has_content(blocks: &[aster_writer::Block]) -> bool {
    blocks.iter().any(|block| match block {
        aster_writer::Block::Paragraph(p) => p
            .runs
            .iter()
            .any(|run| !run.text.is_empty() || !matches!(run.kind, aster_writer::Inline::Text)),
        aster_writer::Block::Table(_) => true,
    })
}

impl Cx<'_> {
    /// How long the longest paragraph of `blocks` is set on one line.
    fn one_line(&mut self, blocks: &[aster_writer::Block]) -> f32 {
        let mut longest = 0.0f32;
        for block in blocks {
            if let aster_writer::Block::Paragraph(p) = block {
                let shaped = self.shaped(p, 20_000.0);
                longest = longest.max(shaped.paragraph.width() + pt(p.props.indent_left));
            }
        }
        longest
    }
}

#[allow(dead_code)]
fn _layer_used(_: Layer) {}
