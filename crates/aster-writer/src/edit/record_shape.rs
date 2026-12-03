//! Merging and splitting cells while tracking.
//!
//! The ordinary edit ([`super::merge_cells`], [`super::split_cell`],
//! [`super::unmerge_cell`]) is made and then every row whose cells came out
//! differently (another number of cells, other spans or vertical merges) gets
//! a record of the cells it had ([`crate::RowShape`]): the whole old cells
//! with their content, one [`crate::Change`] for the whole edit. A split that
//! refines the grid also records the old grid ([`crate::GridWas`], with the
//! same change). Accepting drops the records, so the result is what the same
//! edit gives untracked; rejecting puts the old cells back, and the text of
//! the cells a merge swallowed goes back where it came from (see
//! [`super::track_shape`]).
//!
//! **Refused while tracking** (the `can_…` queries say false, the commands do
//! nothing, rather than applying the edit untracked):
//! - cells of the rows the edit touches that carry a tracked change of their
//!   own (inserted, deleted, merged or changed properties), rows that are
//!   tracked as inserted or deleted, and cells that hold a nested table;
//! - rows that already carry another reviewer's merge or split;
//! - splitting a merged cell, and splitting a plain cell into more than one
//!   row (it would add rows);
//! - splitting a cell into several columns in a table whose grid has a
//!   tracked change of its own already.
//!
//! The edit of the same reviewer on rows that carry their record keeps the
//! first record: rejecting gives back the cells before the first edit.

use std::sync::Arc;

use crate::track::Reviewer;
use crate::{Block, Document, GridWas, Pos, Row, RowShape, Table};

use super::record::Tracker;
use super::record_cells::Before;

/// A table's rows `from..=to` can take a tracked merge or split by `who`.
fn rows_ok(table: &Table, rows: std::ops::RangeInclusive<usize>, who: &Reviewer) -> bool {
    rows.into_iter().all(|r| {
        let Some(row) = table.rows.get(r) else {
            return false;
        };
        row.inserted.is_none()
            && row.deleted.is_none()
            && row
                .track
                .shape
                .as_ref()
                .is_none_or(|s| s.rejected || s.change.author == who.author)
            && row.cells.iter().all(|cell| {
                cell.track.open().is_empty() && cell.blocks.iter().all(|b| b.as_table().is_none())
            })
    })
}

fn table_of<'a>(doc: &'a Document, path: &crate::Path) -> Option<&'a Table> {
    doc.block(path).and_then(Block::as_table)
}

/// [`super::can_merge_cells`], and with `who` also that the merge can be
/// recorded (see the module documentation).
pub fn can_merge_cells(doc: &Document, who: Option<&Reviewer>, from: &Pos, to: &Pos) -> bool {
    if !super::can_merge_cells(doc, from, to) {
        return false;
    }
    let Some(who) = who else { return true };
    super::table::merge_extent(doc, from, to).is_some_and(|(path, r0, r1)| {
        table_of(doc, &path).is_some_and(|t| rows_ok(t, r0..=r1, who))
    })
}

/// [`super::can_unmerge_cell`], and with `who` also that it can be recorded.
pub fn can_unmerge_cell(doc: &Document, who: Option<&Reviewer>, at: &Pos) -> bool {
    if !super::can_unmerge_cell(doc, at) {
        return false;
    }
    let Some(who) = who else { return true };
    super::cell_at(doc, at).is_some_and(|cp| {
        table_of(doc, &cp.table).is_some_and(|t| rows_ok(t, 0..=t.rows.len() - 1, who))
    })
}

/// [`super::can_split_cell`], and with `who` also that it can be recorded.
pub fn can_split_cell(
    doc: &Document,
    who: Option<&Reviewer>,
    at: &Pos,
    columns: usize,
    rows: usize,
) -> bool {
    if !super::can_split_cell(doc, at, columns, rows) {
        return false;
    }
    let Some(who) = who else { return true };
    if rows != 1 {
        return false;
    }
    let Some((path, _, plain)) = super::table::split_site(doc, at) else {
        return false;
    };
    let Some(table) = table_of(doc, &path) else {
        return false;
    };
    plain
        && rows_ok(table, 0..=table.rows.len() - 1, who)
        && (columns <= 1 || table.track.grid_was.as_ref().is_none_or(|w| w.rejected))
}

/// Merge the cells as [`super::merge_cells`] does; with `who` the rows it
/// changes are recorded. Nothing is done where
/// [`can_merge_cells`] is false.
pub fn merge_cells(doc: &mut Document, who: Option<&Reviewer>, from: &Pos, to: &Pos) -> Pos {
    let Some(who) = who else {
        return super::merge_cells(doc, from, to);
    };
    if !can_merge_cells(doc, Some(who), from, to) {
        return from.clone();
    }
    reshape(doc, who, |d| super::merge_cells(d, from, to))
}

/// Take a merged cell apart as [`super::unmerge_cell`] does; with `who` the
/// rows it changes are recorded.
pub fn unmerge_cell(doc: &mut Document, who: Option<&Reviewer>, at: &Pos) -> Pos {
    let Some(who) = who else {
        return super::unmerge_cell(doc, at);
    };
    if !can_unmerge_cell(doc, Some(who), at) {
        return at.clone();
    }
    reshape(doc, who, |d| super::unmerge_cell(d, at))
}

/// Cut a cell as [`super::split_cell`] does; with `who` the rows it changes
/// and the grid are recorded.
pub fn split_cell(
    doc: &mut Document,
    who: Option<&Reviewer>,
    at: &Pos,
    columns: usize,
    rows: usize,
) -> Pos {
    let Some(who) = who else {
        return super::split_cell(doc, at, columns, rows);
    };
    if !can_split_cell(doc, Some(who), at, columns, rows) {
        return at.clone();
    }
    reshape(doc, who, |d| super::split_cell(d, at, columns, rows))
}

/// The cells of the rows came out differently.
fn shape_differs(old: &Row, now: &Row) -> bool {
    old.cells.len() != now.cells.len()
        || old
            .cells
            .iter()
            .zip(&now.cells)
            .any(|(a, b)| a.span != b.span || a.merge != b.merge)
}

fn reshape<R>(doc: &mut Document, who: &Reviewer, edit: impl FnOnce(&mut Document) -> R) -> R {
    let before = Before::take(doc);
    let out = edit(doc);
    let mut tracker = Tracker::new(doc, who);
    let mut change = None;
    for (path, old) in &before.tables {
        let Some(Block::Table(now)) = doc.block(path) else {
            continue;
        };
        if Arc::ptr_eq(now, old) || now.rows.len() != old.rows.len() {
            continue;
        }
        let rows: Vec<usize> = (0..old.rows.len())
            .filter(|&r| shape_differs(&old.rows[r], &now.rows[r]))
            .collect();
        if rows.is_empty() {
            continue;
        }
        let change = change.get_or_insert_with(|| tracker.change()).clone();
        let columns_changed = now.columns != old.columns;
        let Some(Block::Table(table)) = doc.block_mut(path) else {
            continue;
        };
        let table = Arc::make_mut(table);
        for r in rows {
            let after: Vec<Vec<Block>> = table.rows[r]
                .cells
                .iter()
                .map(|c| c.blocks.clone())
                .collect();
            let row = &mut table.rows[r];
            row.track.shape = Some(match row.track.shape.take().filter(|s| !s.rejected) {
                // The first record stays: it has the cells before the first
                // edit.
                Some(first) => Arc::new(RowShape {
                    after,
                    ..(*first).clone()
                }),
                None => Arc::new(RowShape {
                    change: change.clone(),
                    cells: old.rows[r].cells.clone(),
                    grid_before: old.rows[r].grid_before,
                    grid_after: old.rows[r].grid_after,
                    grid: old.columns.clone(),
                    after,
                    rejected: false,
                }),
            });
        }
        if columns_changed && table.track.grid_was.as_ref().is_none_or(|w| w.rejected) {
            table.track.grid_was = Some(Arc::new(GridWas {
                change: change.clone(),
                columns: old.columns.clone(),
                rejected: false,
            }));
        }
    }
    out
}
