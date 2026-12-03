//! Splitting a merged cell directly into columns and rows.
//!
//! A merged cell covers `span` grid columns and `height` rows (a vertical
//! merge: a start cell and the cells that continue it). Cut into `columns`
//! by `rows` pieces:
//!
//! - **Columns.** Each piece is an equal share of the cell's whole width
//!   (the last one takes the rounding remainder), as in Word. Every grid line
//!   the cell had stays, so the other rows keep their widths; the lines
//!   between the pieces that fall inside an old grid column cut it in two
//!   (or more), and the cells of the other rows over that column grow by the
//!   grid columns added. A line between pieces that is within a twelfth of an
//!   inch of an old line is moved onto it, not to make a sliver of a grid
//!   column (the pieces then differ by that little). No split is made that
//!   would leave a piece narrower than that.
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

/// The grid a cell of the old grid columns `old` is cut into `n` equal
/// pieces over: the widths of the new grid columns, how many new ones each
/// old column became, and how many each piece covers.
///
/// A piece is a `n`-th of the cell's whole width (the last takes the rounding
/// remainder). Every line the old grid had stays, so the cells of the other
/// rows keep their widths; the lines between the pieces that fall in an old
/// column are new ones. A piece line within [`MIN_SPLIT_PIECE`] of an old
/// line is moved onto it instead of making a sliver of a grid column (the
/// pieces then differ by that little). `None` when a piece would come under
/// [`MIN_SPLIT_PIECE`].
fn even_pieces(old: &[Twips], n: usize) -> Option<(Vec<Twips>, Vec<usize>, Vec<usize>)> {
    let total: Twips = old.iter().sum();
    let each = total / n as Twips;
    if each < MIN_SPLIT_PIECE {
        return None;
    }
    // Where the old lines are, from 0 to the total.
    let mut lines = vec![0 as Twips];
    for w in old {
        lines.push(lines.last().copied().unwrap_or(0) + w);
    }
    // The lines between the pieces, snapped to old lines that are close.
    let mut cuts: Vec<Twips> = vec![0];
    for i in 1..n as Twips {
        let mut at = i * each;
        if let Some(&near) = lines
            .iter()
            .min_by_key(|l| (**l - at).abs())
            .filter(|l| (**l - at).abs() < MIN_SPLIT_PIECE)
        {
            at = near;
        }
        cuts.push(at);
    }
    cuts.push(total);
    if cuts.windows(2).any(|w| w[1] - w[0] < MIN_SPLIT_PIECE) {
        return None;
    }
    // New grid columns: each old column cut at the piece lines inside it.
    let mut widths = Vec::new();
    let mut parts = Vec::new();
    let mut starts = Vec::new();
    let mut from = 0;
    for w in old {
        let to = from + w;
        let mut inside: Vec<Twips> = cuts[1..n]
            .iter()
            .copied()
            .filter(|c| *c > from && *c < to)
            .collect();
        inside.dedup();
        let inside_count = inside.len();
        let mut left = from;
        for c in inside.into_iter().chain(std::iter::once(to)) {
            starts.push(left);
            widths.push(c - left);
            left = c;
        }
        parts.push(inside_count + 1);
        from = to;
    }
    let mut spans = vec![0usize; n];
    for s in &starts {
        let piece = (0..n).rev().find(|i| *s >= cuts[*i]).unwrap_or(0);
        spans[piece] += 1;
    }
    if spans.iter().any(|s| *s == 0) {
        return None;
    }
    Some((widths, parts, spans))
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
    let (widths, parts, spans) = even_pieces(old, columns)?;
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

    // The cells of the other rows over the grid columns that were cut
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
    #[allow(clippy::needless_range_loop)] // `r` is also the row's number in the plan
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
