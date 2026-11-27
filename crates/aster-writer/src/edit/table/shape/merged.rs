//! Splitting a merged cell directly into columns and rows.
//!
//! A merged cell covers `span` grid columns and `height` rows (a vertical
//! merge: a start cell and the cells that continue it). Cut into `columns`
//! by `rows` pieces:
//!
//! - **Columns.** With as many pieces as the cell has grid columns, each
//!   piece takes one grid column and the grid does not change. With fewer
//!   pieces the grid columns are shared out as evenly as possible (the first
//!   pieces take the extra ones), again without changing the grid. With more
//!   pieces new grid lines are made: the widest grid column of the cell is
//!   halved (the first half gets the odd twip) until there are as many grid
//!   columns as pieces, so every line the cell had stays. The cells of the
//!   other rows over a halved column grow by the grid columns added.
//! - **Rows.** With as many pieces as the cell has rows, each row gets its
//!   own cells. With fewer, the rows are shared out as evenly as possible
//!   and the pieces of a group stay merged downwards. With more, new rows
//!   are put in after the last row of the cell, copied from it; the other
//!   cells of that row are merged downwards over them.
//!
//! The content stays in the top left piece; the other pieces are empty with
//! the look of the cell's first paragraph and the cell's borders, shading
//! and margins.

use super::super::*;
use super::{MIN_SPLIT_PIECE, blank_like, cell_starting, merge_rows};

/// How a merged cell is cut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct MergedPlan {
    pub cell: CellPos,
    /// The first and last row of the cell.
    pub rows: (usize, usize),
    /// Grid columns each piece covers, left to right.
    pub spans: Vec<usize>,
    /// The widths the cell's old grid columns come to (the same ones where
    /// no line is made).
    pub widths: Vec<Twips>,
    /// For each old grid column of the cell, how many new ones it became.
    pub parts: Vec<usize>,
    /// Rows each group of pieces covers, top to bottom.
    pub heights: Vec<usize>,
    /// Rows to add after the cell's last row.
    pub new_rows: usize,
}

/// Share `total` out over `parts`: the first ones get the extra.
fn share(total: usize, parts: usize) -> Vec<usize> {
    (0..parts)
        .map(|i| total / parts + usize::from(i < total % parts))
        .collect()
}

/// The widths of `widths` once the widest is halved until there are `n`.
/// Also how many new columns each old one became. `None` when a half would
/// be under [`MIN_SPLIT_PIECE`].
fn halve(widths: &[Twips], n: usize) -> Option<(Vec<Twips>, Vec<usize>)> {
    // Each entry: width and the old column it came from.
    let mut cols: Vec<(Twips, usize)> = widths.iter().copied().zip(0..).collect();
    while cols.len() < n {
        let (at, &(width, from)) = cols
            .iter()
            .enumerate()
            .rev()
            .max_by_key(|(_, (w, _))| *w)
            .map(|(i, c)| (i, c))?;
        let second = width / 2;
        if second < MIN_SPLIT_PIECE {
            return None;
        }
        cols[at] = (width - second, from);
        cols.insert(at + 1, (second, from));
    }
    let mut parts = vec![0; widths.len()];
    for (_, from) in &cols {
        parts[*from] += 1;
    }
    Some((cols.into_iter().map(|(w, _)| w).collect(), parts))
}

/// The cut of the merged cell `cp` into `columns` by `rows`, if it can be
/// made.
pub(super) fn plan(table: &Table, cp: &CellPos, columns: usize, rows: usize) -> Option<MergedPlan> {
    let (top, bottom) = merge_rows(table, cp.row, cp.column);
    let span = cp.span;
    let height = bottom - top + 1;
    // Every row of the cell has it at the same place.
    for r in top..=bottom {
        let (_, cell) = cell_starting(table.rows.get(r)?, cp.column)?;
        if cell.span.max(1) as usize != span {
            return None;
        }
    }
    let old: &[Twips] = table.columns.get(cp.column..cp.column + span)?;
    let (widths, parts, spans) = if columns >= span {
        if columns == span {
            (old.to_vec(), vec![1; span], vec![1; columns])
        } else {
            let (widths, parts) = halve(old, columns)?;
            (widths, parts, vec![1; columns])
        }
    } else {
        (old.to_vec(), vec![1; span], share(span, columns))
    };
    let new_rows = rows.saturating_sub(height);
    let heights = if rows >= height {
        vec![1; rows]
    } else {
        share(height, rows)
    };
    let grown = widths.len() - span;
    if table.columns.len() + grown > super::super::MAX_COLUMNS
        || table.rows.len() + new_rows > super::super::MAX_ROWS
    {
        return None;
    }
    Some(MergedPlan {
        cell: cp.clone(),
        rows: (top, bottom),
        spans,
        widths,
        parts,
        heights,
        new_rows,
    })
}

/// The vertical merge of a piece in row `row` (counting from the cell's
/// top) when the groups of rows are `heights`.
fn merge_of(heights: &[usize], row: usize) -> VMerge {
    let mut at = 0;
    for h in heights {
        if row < at + h {
            return match (*h, row == at) {
                (1, _) => VMerge::None,
                (_, true) => VMerge::Start,
                _ => VMerge::Continue,
            };
        }
        at += h;
    }
    VMerge::None
}

/// Cut the merged cell as planned. `fresh` is the empty paragraph the
/// pieces start with. Returns the row and cell index of the first piece.
pub(super) fn cut(
    doc: &mut Document,
    plan: &MergedPlan,
    fresh: &Paragraph,
) -> Option<(usize, usize)> {
    let cp = &plan.cell;
    let table = table_mut(doc, &cp.table)?;
    let (top, bottom) = plan.rows;
    let span = cp.span;
    let pieces = plan.spans.len();

    // The cells of the other rows over the grid columns that were halved
    // grow by the columns added.
    if plan.widths.len() > span {
        let total = table.columns.len();
        let mut cols_of = vec![1usize; total];
        for (k, parts) in plan.parts.iter().enumerate() {
            if let Some(slot) = cols_of.get_mut(cp.column + k) {
                *slot = *parts;
            }
        }
        let count = |from: usize, to: usize| -> u32 {
            cols_of[from.min(total)..to.min(total)]
                .iter()
                .sum::<usize>() as u32
        };
        for (r, row) in table.rows.iter_mut().enumerate() {
            if (top..=bottom).contains(&r) {
                continue;
            }
            let before = row.grid_before as usize;
            let after = row.grid_after as usize;
            let mut at = before;
            for cell in &mut row.cells {
                let s = cell.span.max(1) as usize;
                cell.span = count(at, at + s).max(1);
                at += s;
            }
            row.grid_before = count(0, before);
            row.grid_after = count(total.saturating_sub(after), total);
        }
        table
            .columns
            .splice(cp.column..cp.column + span, plan.widths.iter().copied());
    }

    // The rows of the cell: each gets its pieces.
    let mut first = None;
    for r in top..=bottom {
        let Some((i, _)) = cell_starting(&table.rows[r], cp.column) else {
            continue;
        };
        let merge = merge_of(&plan.heights, r - top);
        let row = &mut table.rows[r];
        let original = row.cells[i].clone();
        let made: Vec<Cell> = plan
            .spans
            .iter()
            .enumerate()
            .map(|(j, piece_span)| {
                if j == 0 {
                    Cell {
                        span: *piece_span as u32,
                        merge,
                        ..original.clone()
                    }
                } else {
                    blank_like(&original, fresh.clone(), *piece_span as u32, merge)
                }
            })
            .collect();
        row.cells.splice(i..=i, made);
        if r == top {
            first = Some((top, i));
        }
    }

    // New rows after the last row of the cell: its pieces go on in each,
    // the other cells are merged downwards over all of them.
    if plan.new_rows > 0
        && let Some((i0, _)) = cell_starting(&table.rows[bottom], cp.column)
    {
        let cut_cells = i0..i0 + pieces;
        let template = table.rows[bottom].clone();
        let new_cells: Vec<Cell> = template
            .cells
            .iter()
            .enumerate()
            .map(|(i, c)| {
                if cut_cells.contains(&i) {
                    blank_like(c, fresh.clone(), c.span, VMerge::None)
                } else {
                    blank_like(c, blank_paragraph_of(c, fresh), c.span, VMerge::Continue)
                }
            })
            .collect();
        for (i, c) in table.rows[bottom].cells.iter_mut().enumerate() {
            if !cut_cells.contains(&i) && c.merge == VMerge::None {
                c.merge = VMerge::Start;
            }
        }
        let row = Row {
            cells: new_cells,
            header: false,
            source: None,
            ..template
        };
        for k in 0..plan.new_rows {
            table.rows.insert(bottom + 1 + k, row.clone());
        }
    }
    repair_merges(table);
    first
}

/// An empty paragraph like the first of `cell`, or `fresh` where it has
/// none.
fn blank_paragraph_of(cell: &Cell, fresh: &Paragraph) -> Paragraph {
    match paragraphs_of(&cell.blocks).first() {
        Some((_, p)) => Paragraph {
            props: p.props.clone(),
            base: p.base.clone(),
            mark: p.mark.clone(),
            ..Paragraph::default()
        },
        None => fresh.clone(),
    }
}
