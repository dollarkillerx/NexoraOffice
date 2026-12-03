//! The table as a whole: its alignment between the margins, and sizes set
//! over a block of cells or the whole table.
//!
//! **Which cells.** Like the looks of cells (see `look.rs`), a command takes
//! a [`BorderScope`]: [`BorderScope::Cells`] the block of cells the selection
//! from `from` to `to` covers (the one cell the caret is in when it is not a
//! block), [`BorderScope::Table`] every cell of the table the first
//! position is in (the innermost one).
//!
//! **Alignment.** [`set_table_align`] puts the table left, in the middle or
//! right between the margins. The indent only counts for a left table.
//!
//! **Distributing.** [`distribute_columns`] gives the grid columns the block
//! covers one width each, the width they had together shared equally (the
//! twips that do not divide go to the first columns), so the table does not
//! change in width. [`distribute_rows`] gives the rows of the block the same
//! height: as high as the rows now are on average (the caller says how high
//! they are together, since the model does not know what the content
//! needs), as an "at least" height so that a row with more content still
//! grows.
//!
//! **Exact sizes.** [`set_columns_width`] gives every grid column of the
//! block one width, held as [`set_column_width`] does; the table changes in
//! width. Row heights are set by [`set_row_height`](super::set_row_height).

use super::look::target;
use super::shape::MIN_COLUMN;
use super::*;
use crate::{Align, RowHeight};

/// How the table the position is in sits between the margins; `None`
/// outside tables.
pub fn table_align(doc: &Document, at: &Pos) -> Option<Align> {
    let cp = cell_at(doc, at)?;
    Some(table_of(doc, &cp.table)?.props.align)
}

/// Put the table `at` is in (the innermost) left, centre or right. Only
/// those three are tables' own; any other alignment is refused (false), as
/// is a position outside tables. Returns whether anything changed.
pub fn set_table_align(doc: &mut Document, at: &Pos, align: Align) -> bool {
    if !matches!(align, Align::Left | Align::Center | Align::Right) {
        return false;
    }
    let Some(cp) = cell_at(doc, at) else {
        return false;
    };
    if table_of(doc, &cp.table).is_none_or(|t| t.props.align == align) {
        return false;
    }
    let Some(table) = table_mut(doc, &cp.table) else {
        return false;
    };
    table.props.align = align;
    true
}

/// The widths (twips) of the grid columns of the block of `scope`, in
/// order; `None` outside tables.
pub fn column_widths(
    doc: &Document,
    from: &Pos,
    to: &Pos,
    scope: BorderScope,
) -> Option<Vec<Twips>> {
    let b = target(doc, from, to, scope)?;
    let table = table_of(doc, &b.table)?;
    let end = b.columns.1.min(table.columns.len());
    table.columns.get(b.columns.0..end).map(<[Twips]>::to_vec)
}

/// The heights of the rows of the block of `scope`, in order; `None`
/// outside tables.
pub fn row_heights(
    doc: &Document,
    from: &Pos,
    to: &Pos,
    scope: BorderScope,
) -> Option<Vec<RowHeight>> {
    let b = target(doc, from, to, scope)?;
    let table = table_of(doc, &b.table)?;
    let end = (b.rows.1 + 1).min(table.rows.len());
    table
        .rows
        .get(b.rows.0..end)
        .map(|rows| rows.iter().map(|r| r.height).collect())
}

/// The path of the table the block of `scope` is in, with the rows it
/// covers (`first..=last`): for the caller that has to ask the layout how
/// high they are.
pub fn block_rows(
    doc: &Document,
    from: &Pos,
    to: &Pos,
    scope: BorderScope,
) -> Option<(Path, usize, usize)> {
    let b = target(doc, from, to, scope)?;
    let table = table_of(doc, &b.table)?;
    let last = b.rows.1.min(table.rows.len().checked_sub(1)?);
    Some((b.table, b.rows.0, last))
}

/// Make the grid columns of the block of `scope` equally wide (see the
/// module documentation). Nothing to do for fewer than two columns.
/// Returns whether anything changed.
pub fn distribute_columns(doc: &mut Document, from: &Pos, to: &Pos, scope: BorderScope) -> bool {
    let Some(b) = target(doc, from, to, scope) else {
        return false;
    };
    let Some(table) = table_of(doc, &b.table) else {
        return false;
    };
    let end = b.columns.1.min(table.columns.len());
    let start = b.columns.0.min(end);
    let n = end - start;
    if n < 2 {
        return false;
    }
    let total: Twips = table.columns[start..end].iter().sum();
    let each = total / n as Twips;
    let extra = (total - each * n as Twips) as usize;
    let wanted: Vec<Twips> = (0..n).map(|i| each + Twips::from(i < extra)).collect();
    if table.columns[start..end] == wanted[..] {
        return false;
    }
    let Some(table) = table_mut(doc, &b.table) else {
        return false;
    };
    table.columns[start..end].copy_from_slice(&wanted);
    true
}

/// Make the rows of the block of `scope` equally high: each at least
/// `total / rows` twips, where `total` is how high the rows are together now
/// (see the module documentation). Nothing to do for fewer than two rows.
/// Returns whether anything changed.
pub fn distribute_rows(
    doc: &mut Document,
    from: &Pos,
    to: &Pos,
    scope: BorderScope,
    total: Twips,
) -> bool {
    let Some((table, first, last)) = block_rows(doc, from, to, scope) else {
        return false;
    };
    let n = last + 1 - first;
    if n < 2 {
        return false;
    }
    let each = (total.max(0) / n as Twips).clamp(0, MAX_ROW_HEIGHT);
    let height = RowHeight::AtLeast(each);
    let Some(t) = table_mut(doc, &table) else {
        return false;
    };
    let mut changed = false;
    for row in &mut t.rows[first..=last] {
        if row.height != height {
            row.height = height;
            changed = true;
        }
    }
    changed
}

/// Give every grid column of the block of `scope` the width `width`
/// (twips; held as [`set_column_width`] does, so a column may end up
/// narrower or wider than asked where the limits say so). Returns whether
/// anything changed.
pub fn set_columns_width(
    doc: &mut Document,
    from: &Pos,
    to: &Pos,
    scope: BorderScope,
    width: Twips,
) -> bool {
    let Some(b) = target(doc, from, to, scope) else {
        return false;
    };
    let Some(before) = table_of(doc, &b.table).map(|t| t.columns.clone()) else {
        return false;
    };
    let width = width.max(MIN_COLUMN);
    let end = b.columns.1.min(before.len());
    for (column, old) in before.iter().enumerate().take(end).skip(b.columns.0) {
        if *old != width {
            set_column_width(doc, &b.table, column, width);
        }
    }
    table_of(doc, &b.table).is_some_and(|t| t.columns != before)
}

#[cfg(test)]
#[path = "whole_tests.rs"]
mod tests;
