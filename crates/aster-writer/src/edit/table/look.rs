//! The look of cells: background shading, borders and where the content sits
//! in a cell.
//!
//! **Which cells.** Everything here acts on the cells the selection from
//! `from` to `to` covers: the block of cells between the two ends when they
//! are in different cells of one table (see [`cell_range`], widened over
//! merged cells), or the one cell the caret is in (the whole of it when it is
//! merged). [`BorderScope::Table`] takes every cell of the table the first
//! position is in instead, for the borders.
//!
//! **Borders.** A cell's borders are final values (see [`Cell::borders`]):
//! what the table style, the table's own lines and the cell add up to, so
//! changing them here writes the result as the cell's own borders. A preset
//! of [`BorderPreset`] says which lines of the block it sets, all with one
//! width and colour (a single line): `All` every line, `Outside` the lines
//! around the block only (what is inside stays as it is), `Inside` the lines
//! between its cells only, `None` takes every line away. The cells beside the
//! block share its outer lines: for `All`, `Outside` and `None` the side of
//! each neighbour that touches the block is set too, so that the line looks
//! the same from both sides. A neighbour that is a continuing cell of a
//! vertical merge also gets the line in its first cell, which is the one the
//! layout draws the merged cell's lines from.
//!
//! **Questions.** [`cell_look`] says what the cells have, for the check marks
//! of a menu: `None` for a value that is not the same in every cell.

use super::shape::{CellRange, cell_range, cell_starting, grow_rect, merge_rows};
use super::*;
use crate::{CellAlign, Rgba};

/// The thinnest and the widest border [`set_cell_borders`] makes, in points.
pub const MIN_BORDER: f32 = 0.25;
pub const MAX_BORDER: f32 = 6.0;

/// Which lines of a block of cells a border command sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorderPreset {
    All,
    None,
    Outside,
    Inside,
}

/// What a border command acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BorderScope {
    /// The selected cells.
    Cells,
    /// The whole table.
    Table,
}

/// A line: width in points and colour (`None` for automatic, the text
/// colour).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BorderLook {
    pub width: f32,
    pub color: Option<Rgba>,
}

impl Default for BorderLook {
    fn default() -> Self {
        Self {
            width: 0.5,
            color: None,
        }
    }
}

/// Which presets are fully in place on the cells (the lines are there; their
/// width and colour do not matter).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BorderState {
    pub all: bool,
    pub none: bool,
    pub outside: bool,
    pub inside: bool,
}

/// What the selected cells look like.
#[derive(Clone, Debug, PartialEq)]
pub struct CellLook {
    /// `Some(None)`: no shading in any cell; `None`: not the same in all.
    pub shading: Option<Option<Rgba>>,
    pub align: Option<CellAlign>,
    /// For the selected cells ([`BorderScope::Cells`]).
    pub borders: BorderState,
}

/// The block of cells a command acts on.
pub(super) struct Block4 {
    pub(super) table: Path,
    pub(super) rows: (usize, usize),
    pub(super) columns: (usize, usize),
}

pub(super) fn target(doc: &Document, from: &Pos, to: &Pos, scope: BorderScope) -> Option<Block4> {
    match scope {
        BorderScope::Table => {
            let cp = cell_at(doc, from)?;
            let table = table_of(doc, &cp.table)?;
            Some(Block4 {
                table: cp.table,
                rows: (0, table.rows.len().checked_sub(1)?),
                columns: (0, table.columns.len()),
            })
        }
        BorderScope::Cells => {
            if let Some(CellRange {
                table,
                rows,
                columns,
            }) = cell_range(doc, from, to)
            {
                return Some(Block4 {
                    table,
                    rows,
                    columns,
                });
            }
            let cp = cell_at(doc, from)?;
            let t = table_of(doc, &cp.table)?;
            let rect = grow_rect(t, (cp.row, cp.row), (cp.column, cp.column + cp.span.max(1)));
            let (rows, columns) = match rect {
                Some(r) => (r.rows, r.columns),
                None => ((cp.row, cp.row), (cp.column, cp.column + cp.span.max(1))),
            };
            Some(Block4 {
                table: cp.table,
                rows,
                columns,
            })
        }
    }
}

/// The cells of `row` as (index, first grid column, end grid column).
fn spans(row: &Row) -> Vec<(usize, usize, usize)> {
    let mut at = row.grid_before as usize;
    row.cells
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let (start, end) = (at, at + c.span.max(1) as usize);
            at = end;
            (i, start, end)
        })
        .collect()
}

/// The cells inside the block, with the lines that are on its edge.
/// Left, top, right, bottom.
fn inside_cells(table: &Table, b: &Block4) -> Vec<(usize, usize, [bool; 4])> {
    let mut out = Vec::new();
    for (r, row) in table
        .rows
        .iter()
        .enumerate()
        .take(b.rows.1 + 1)
        .skip(b.rows.0)
    {
        for (i, start, end) in spans(row) {
            if end <= b.columns.0 || start >= b.columns.1 {
                continue;
            }
            out.push((
                r,
                i,
                [
                    start <= b.columns.0,
                    r == b.rows.0,
                    end >= b.columns.1,
                    r == b.rows.1,
                ],
            ));
        }
    }
    out
}

fn line(look: &BorderLook) -> Border {
    Border {
        style: BorderStyle::Single,
        width: look.width.clamp(MIN_BORDER, MAX_BORDER),
        color: look.color,
        space: 0.0,
    }
}

/// Shade the selected cells with `fill` (`None` takes the shading away).
/// Returns whether anything changed.
pub fn set_cell_shading(doc: &mut Document, from: &Pos, to: &Pos, fill: Option<Rgba>) -> bool {
    set_shading(doc, from, to, BorderScope::Cells, fill)
}

/// Shade the cells of `scope` (the selected cells, or every cell of the
/// table the first position is in) with `fill` (`None` takes the shading
/// away). Returns whether anything changed.
pub fn set_shading(
    doc: &mut Document,
    from: &Pos,
    to: &Pos,
    scope: BorderScope,
    fill: Option<Rgba>,
) -> bool {
    let Some(b) = target(doc, from, to, scope) else {
        return false;
    };
    let Some(table) = table_of(doc, &b.table) else {
        return false;
    };
    let wanted: Vec<(usize, usize)> = inside_cells(table, &b)
        .into_iter()
        .filter(|(r, i, _)| table.rows[*r].cells[*i].shading != fill)
        .map(|(r, i, _)| (r, i))
        .collect();
    if wanted.is_empty() {
        return false;
    }
    let Some(table) = table_mut(doc, &b.table) else {
        return false;
    };
    for (r, i) in wanted {
        table.rows[r].cells[i].shading = fill;
        table.rows[r].cells[i].own.shading = true;
    }
    true
}

/// Put the content of the selected cells at the top, the middle or the
/// bottom. Returns whether anything changed.
pub fn set_cell_align(doc: &mut Document, from: &Pos, to: &Pos, align: CellAlign) -> bool {
    let Some(b) = target(doc, from, to, BorderScope::Cells) else {
        return false;
    };
    let Some(table) = table_of(doc, &b.table) else {
        return false;
    };
    let wanted: Vec<(usize, usize)> = inside_cells(table, &b)
        .into_iter()
        .filter(|(r, i, _)| table.rows[*r].cells[*i].align != align)
        .map(|(r, i, _)| (r, i))
        .collect();
    if wanted.is_empty() {
        return false;
    }
    let Some(table) = table_mut(doc, &b.table) else {
        return false;
    };
    for (r, i) in wanted {
        table.rows[r].cells[i].align = align;
    }
    true
}

/// Set the lines of `preset` on the cells of `scope` (see the module
/// documentation), drawn as `look`. Returns whether anything changed.
pub fn set_cell_borders(
    doc: &mut Document,
    from: &Pos,
    to: &Pos,
    scope: BorderScope,
    preset: BorderPreset,
    look: &BorderLook,
) -> bool {
    let Some(b) = target(doc, from, to, scope) else {
        return false;
    };
    let Some(table) = table_of(doc, &b.table) else {
        return false;
    };
    let value = (preset != BorderPreset::None).then(|| line(look));
    let mut plan: Vec<(usize, usize, usize)> = Vec::new();
    for (r, i, edge) in inside_cells(table, &b) {
        for (side, on_edge) in edge.iter().enumerate() {
            let sets = match preset {
                BorderPreset::All | BorderPreset::None => true,
                BorderPreset::Outside => *on_edge,
                BorderPreset::Inside => !*on_edge,
            };
            if sets {
                plan.push((r, i, side));
            }
        }
    }
    // The neighbours beside the block share its outer lines.
    if matches!(
        preset,
        BorderPreset::All | BorderPreset::None | BorderPreset::Outside
    ) {
        let total = table.columns.len();
        for (r, row) in table
            .rows
            .iter()
            .enumerate()
            .take(b.rows.1 + 1)
            .skip(b.rows.0)
        {
            for (i, start, end) in spans(row) {
                if b.columns.0 > 0 && end == b.columns.0 {
                    plan.push((r, i, 2));
                }
                if b.columns.1 < total && start == b.columns.1 {
                    plan.push((r, i, 0));
                }
            }
        }
        let touching = |row: &Row, side: usize, plan: &mut Vec<(usize, usize, usize)>, r: usize| {
            for (i, start, end) in spans(row) {
                if end > b.columns.0 && start < b.columns.1 {
                    plan.push((r, i, side));
                }
            }
        };
        if b.rows.0 > 0 {
            touching(&table.rows[b.rows.0 - 1], 3, &mut plan, b.rows.0 - 1);
        }
        if b.rows.1 + 1 < table.rows.len() {
            touching(&table.rows[b.rows.1 + 1], 1, &mut plan, b.rows.1 + 1);
        }
    }
    // The layout draws the lines of a vertically merged cell from its first
    // cell (Word reads the bottom of the last row, so a file may say more per
    // row): where a line of a continuing cell is set, the first cell's is set
    // too.
    let starts: Vec<(usize, usize, usize)> = plan
        .iter()
        .filter_map(|(r, i, side)| {
            let column = spans(&table.rows[*r]).get(*i)?.1;
            if table.rows[*r].cells[*i].merge != VMerge::Continue {
                return None;
            }
            let (top, _) = merge_rows(table, *r, column);
            let (start, _) = cell_starting(&table.rows[top], column)?;
            Some((top, start, *side))
        })
        .collect();
    plan.extend(starts);
    plan.sort_unstable();
    plan.dedup();
    let differs = |table: &Table, (r, i, side): &(usize, usize, usize)| {
        table.rows[*r].cells[*i].borders[*side] != value
    };
    plan.retain(|p| differs(table, p));
    if plan.is_empty() {
        return false;
    }
    let Some(table) = table_mut(doc, &b.table) else {
        return false;
    };
    for (r, i, side) in plan {
        table.rows[r].cells[i].borders[side] = value;
        table.rows[r].cells[i].own.borders[side] = true;
    }
    true
}

/// Which presets are in place on the cells of `scope`.
pub fn border_state(
    doc: &Document,
    from: &Pos,
    to: &Pos,
    scope: BorderScope,
) -> Option<BorderState> {
    let b = target(doc, from, to, scope)?;
    let table = table_of(doc, &b.table)?;
    let (mut all, mut none) = (true, true);
    let (mut outside, mut inside) = (true, true);
    let mut any_inside = false;
    for (r, i, edge) in inside_cells(table, &b) {
        let cell = &table.rows[r].cells[i];
        for (side, on_edge) in edge.iter().enumerate() {
            let set = cell.borders[side].is_some();
            all &= set;
            none &= !set;
            if *on_edge {
                outside &= set;
            } else {
                any_inside = true;
                inside &= set;
            }
        }
    }
    Some(BorderState {
        all,
        none,
        outside,
        inside: inside && any_inside,
    })
}

/// What the selected cells look like, for the check marks of a menu.
pub fn cell_look(doc: &Document, from: &Pos, to: &Pos) -> Option<CellLook> {
    cell_look_in(doc, from, to, BorderScope::Cells)
}

/// The same for the cells of `scope`: the whole table with
/// [`BorderScope::Table`].
pub fn cell_look_in(doc: &Document, from: &Pos, to: &Pos, scope: BorderScope) -> Option<CellLook> {
    let b = target(doc, from, to, scope)?;
    let table = table_of(doc, &b.table)?;
    let cells = inside_cells(table, &b);
    let first = cells.first().map(|(r, i, _)| &table.rows[*r].cells[*i])?;
    let same =
        |f: &dyn Fn(&Cell) -> bool| cells.iter().all(|(r, i, _)| f(&table.rows[*r].cells[*i]));
    Some(CellLook {
        shading: same(&|c| c.shading == first.shading).then_some(first.shading),
        align: same(&|c| c.align == first.align).then_some(first.align),
        borders: border_state(doc, from, to, scope)?,
    })
}

#[cfg(test)]
#[path = "look_tests.rs"]
mod tests;
