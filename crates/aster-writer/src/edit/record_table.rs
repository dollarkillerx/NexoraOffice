//! Table rows and pictures while tracking.
//!
//! - **A row inserted** is marked inserted ([`Row::inserted`], `w:ins` in
//!   `w:trPr`), and so is the mark of every paragraph in its cells (Word
//!   writes both, and the layout draws the margin bar for the paragraph
//!   marks). Rejecting the change removes the row, accepting it keeps it.
//! - **A row deleted** stays and is marked deleted ([`Row::deleted`]); the
//!   text in its cells becomes deleted text and the marks of its paragraphs
//!   are deleted. Accepting removes the row, rejecting brings it and its
//!   text back. A row the same reviewer inserted while tracking is really
//!   removed.
//! - **A picture inserted** is an insertion of its object character, like
//!   typed text; **a picture deleted** stays as a tracked deletion that
//!   holds the drawing ([`crate::Deleted::runs`]).
//!
//! Columns, merges, splits, cell looks, page setup, section breaks and text
//! box objects are not recorded: they are made as without tracking.

use std::sync::Arc;

use crate::track::Reviewer;
use crate::{Block, Document, Path, Pos, Row, paragraphs_of};

use super::record::Tracker;
use super::table::covered;

/// The path of every paragraph in the cells of row `row` of the table at
/// `table`, in reading order.
fn row_paragraphs(table: &Path, row: &Row, r: usize) -> Vec<Path> {
    let mut out = Vec::new();
    for (c, cell) in row.cells.iter().enumerate() {
        for (inner, _) in paragraphs_of(&cell.blocks) {
            let mut steps = table.steps.clone();
            steps.extend([r as u32, c as u32]);
            steps.extend(inner.steps);
            out.push(table.with_steps(steps));
        }
    }
    out
}

fn table_rows(doc: &Document, table: &Path) -> Option<usize> {
    doc.block(table)?.as_table().map(|t| t.rows.len())
}

/// Add rows as [`super::insert_rows`] does; with `who` the new rows and the
/// marks of their paragraphs are tracked insertions.
pub fn insert_rows(
    doc: &mut Document,
    who: Option<&Reviewer>,
    from: &Pos,
    to: &Pos,
    above: bool,
) -> Pos {
    let Some(who) = who else {
        return super::insert_rows(doc, from, to, above);
    };
    let Some(sel) = covered(doc, from, to) else {
        return from.clone();
    };
    let Some(before) = table_rows(doc, &sel.table) else {
        return from.clone();
    };
    let at = if above { sel.rows.0 } else { sel.rows.1 + 1 };
    let caret = super::insert_rows(doc, from, to, above);
    let Some(after) = table_rows(doc, &sel.table) else {
        return caret;
    };
    let mut tracker = Tracker::new(doc, who);
    for r in at..at + after.saturating_sub(before) {
        let paths = match doc.block(&sel.table).and_then(Block::as_table) {
            Some(t) if r < t.rows.len() => row_paragraphs(&sel.table, &t.rows[r], r),
            _ => continue,
        };
        let row_change = tracker.change();
        let marks: Vec<_> = paths.iter().map(|_| tracker.change()).collect();
        if let Some(Block::Table(t)) = doc.block_mut(&sel.table) {
            Arc::make_mut(t).rows[r].inserted = Some(row_change);
        }
        for (path, change) in paths.iter().zip(marks) {
            if let Some(p) = doc.paragraph_mut(path) {
                p.changes.inserted_mark = Some(change);
            }
        }
    }
    caret
}

/// Delete the rows the selection covers as [`super::delete_rows`] does; with
/// `who` they are marked deleted with their text, except rows the reviewer
/// inserted, which go. The caret goes to the first cell of the row after the
/// last one covered (the last row when there is none).
pub fn delete_rows(doc: &mut Document, who: Option<&Reviewer>, from: &Pos, to: &Pos) -> Pos {
    let Some(who) = who else {
        return super::delete_rows(doc, from, to);
    };
    let Some(sel) = covered(doc, from, to) else {
        return from.clone();
    };
    let Some(count) = table_rows(doc, &sel.table) else {
        return from.clone();
    };
    let last = sel.rows.1.min(count.saturating_sub(1));
    let mut own: Vec<usize> = Vec::new();
    let mut tracker = Tracker::new(doc, who);
    for r in sel.rows.0..=last {
        let (paths, state) = match doc.block(&sel.table).and_then(Block::as_table) {
            Some(t) if r < t.rows.len() => {
                let row = &t.rows[r];
                (row_paragraphs(&sel.table, row, r), (row.inserted.clone(), row.deleted.is_some()))
            }
            _ => continue,
        };
        if state.1 {
            continue;
        }
        if state.0.as_ref().is_some_and(|c| c.author == who.author) {
            own.push(r);
            continue;
        }
        let row_change = tracker.change();
        for path in &paths {
            let len = doc.paragraph(path).map_or(0, |p| p.len());
            super::record::delete(
                doc,
                Some(who),
                &Pos::new(path.clone(), 0),
                &Pos::new(path.clone(), len),
            );
            let change = tracker.change();
            if let Some(p) = doc.paragraph_mut(path) {
                p.changes.deleted_mark = Some(change);
            }
        }
        if let Some(Block::Table(t)) = doc.block_mut(&sel.table) {
            Arc::make_mut(t).rows[r].deleted = Some(row_change);
        }
    }
    // Rows made by the reviewer go, the last first so the numbers hold.
    for r in own.into_iter().rev() {
        let Some(Block::Table(t)) = doc.block(&sel.table) else {
            break;
        };
        let Some(first) = t.rows.get(r) else {
            continue;
        };
        if first.cells.is_empty() {
            continue;
        }
        let at = Pos::new(sel.table.cell_block(r, 0, 0), 0);
        if doc.paragraph(&at.path).is_some() {
            super::delete_rows(doc, &at, &at);
        }
    }
    // The caret: the row after the covered ones.
    let Some(Block::Table(t)) = doc.block(&sel.table) else {
        return from.clone();
    };
    let row = (last + 1).min(t.rows.len().saturating_sub(1));
    let at = Pos::new(sel.table.cell_block(row, 0, 0), 0);
    if doc.paragraph(&at.path).is_some() {
        at
    } else {
        from.clone()
    }
}
