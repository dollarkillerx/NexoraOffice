//! Accepting and rejecting tracked merges and splits of cells
//! ([`crate::RowShape`]).
//!
//! - **Accepted**: the records of the rows go; the cells are as they are.
//! - **Rejected**: every row of the change gets the cells it had back, with
//!   their spans, merges and looks. The text goes back where it came from:
//!   when the cells still hold what the edit left in them, each old cell gets
//!   its old content as it was; when something was typed or deleted in them
//!   since, all that is in the cells now goes into the first old cell that
//!   had content and the others are empty (nothing is lost). The grid goes
//!   back as well when the change refined it.
//!
//! A range that touches one row of a change takes all its rows (the table is
//! never left with half of a merge).

use std::sync::Arc;

use crate::track_table::{shape_groups, unlabelled};
use crate::{Block, Document, Inline, Paragraph, Path, Pos, Row, RowShape};

use super::same_blocks;
use super::table::repair_merges;
use super::track_table::{cell_paragraphs, overlaps, span_of};

type Range = Option<(Pos, Pos)>;

/// The cell has no text and no object (markers do not count).
fn is_blank(blocks: &[Block]) -> bool {
    blocks.iter().all(|block| match block {
        Block::Paragraph(p) => p
            .runs
            .iter()
            .all(|r| matches!(r.kind, Inline::Marker) || (r.is_text() && r.text.is_empty())),
        Block::Table(_) => false,
    })
}

/// An empty paragraph like the first one of `blocks`.
fn emptied(blocks: &[Block]) -> Block {
    let first = blocks.iter().find_map(Block::as_paragraph);
    let mut p: Paragraph = first.cloned().unwrap_or_default();
    p.runs.clear();
    p.source = None;
    p.section = None;
    p.changes = Default::default();
    p.label = None;
    Block::paragraph(p)
}

/// The row's cells as they were, with the content they hold now put into
/// them.
fn restored(row: &Row, shape: &RowShape) -> Vec<crate::Cell> {
    let mut cells: Vec<crate::Cell> = shape
        .cells
        .iter()
        .cloned()
        .map(|mut c| {
            c.track.deleted = None;
            c
        })
        .collect();
    let unchanged = row.cells.len() == shape.after.len()
        && row
            .cells
            .iter()
            .zip(&shape.after)
            .all(|(c, a)| same_blocks(&unlabelled(&c.blocks), &unlabelled(a)));
    if unchanged || shape.cells.is_empty() {
        return cells;
    }
    // Something was edited since: everything that is in the cells goes into
    // the first old cell that had content.
    let mut content: Vec<Block> = Vec::new();
    for cell in &row.cells {
        if !is_blank(&cell.blocks) {
            content.extend(cell.blocks.iter().cloned());
        }
    }
    let target = cells.iter().position(|c| !is_blank(&c.blocks)).unwrap_or(0);
    for (i, cell) in cells.iter_mut().enumerate() {
        if i == target {
            if !content.is_empty() {
                if content.last().is_some_and(|b| b.as_table().is_some()) {
                    content.push(emptied(&cell.blocks));
                }
                cell.blocks = std::mem::take(&mut content);
            }
        } else if !is_blank(&cell.blocks) {
            cell.blocks = vec![emptied(&cell.blocks)];
        }
    }
    cells
}

/// Resolve the merges and splits of the table at `path` that the range
/// touches. How many changes that were.
pub(super) fn resolve(doc: &mut Document, path: &Path, range: &Range, accept: bool) -> usize {
    let Some(table) = doc.block(path).and_then(Block::as_table) else {
        return 0;
    };
    let mut hit: Vec<Vec<usize>> = Vec::new();
    for group in shape_groups(table) {
        let paths: Vec<Path> = group
            .rows
            .iter()
            .flat_map(|&r| {
                table.rows[r]
                    .cells
                    .iter()
                    .enumerate()
                    .flat_map(move |(c, cell)| cell_paragraphs(path, r, c, &cell.blocks))
            })
            .collect();
        let touched = match span_of(doc, &paths) {
            Some((a, b)) => overlaps(range, &a, &b),
            None => range.is_none(),
        };
        if touched {
            hit.push(group.rows);
        }
    }
    if hit.is_empty() {
        return 0;
    }
    let Some(Block::Table(t)) = doc.block_mut(path) else {
        return 0;
    };
    let t = Arc::make_mut(t);
    let mut changes: Vec<i64> = Vec::new();
    for rows in &hit {
        for &r in rows {
            let Some(shape) = t.rows[r].track.shape.take() else {
                continue;
            };
            changes.push(shape.change.id);
            if !accept {
                let cells = restored(&t.rows[r], &shape);
                let row = &mut t.rows[r];
                row.cells = cells;
                row.grid_before = shape.grid_before;
                row.grid_after = shape.grid_after;
            }
        }
    }
    // The grid of a split goes with its cells, once no row of the change is
    // left.
    if let Some(was) = t.track.grid_was.as_ref().filter(|w| !w.rejected)
        && changes.contains(&was.change.id)
        && !t.rows.iter().any(|r| {
            r.track
                .shape
                .as_ref()
                .is_some_and(|s| !s.rejected && s.change.id == was.change.id)
        })
    {
        if !accept && was.columns.len() != t.columns.len() {
            t.columns = was.columns.clone();
        }
        t.track.grid_was = None;
    }
    repair_merges(t);
    doc.renumber();
    hit.len()
}

// ---------------------------------------------------------------------------
// Where the caret goes
// ---------------------------------------------------------------------------

/// The place in the document nearest to `pos` that exists. A position that
/// is good stays; one whose cell, row or table has gone (a rejected column or
/// table, a merge taken back) goes to the nearest cell that is still there or,
/// when the whole table is gone, to the paragraph that took its place (the one
/// after it, or the last of the story). For the selection after a change was
/// accepted or rejected.
pub fn nearest_pos(doc: &Document, pos: &Pos) -> Pos {
    if let Some(p) = doc.paragraph(&pos.path) {
        let mut offset = pos.offset.min(p.len());
        let text = p.text();
        while offset > 0 && !text.is_char_boundary(offset) {
            offset -= 1;
        }
        return Pos::new(pos.path.clone(), offset);
    }
    let story = pos.path.story;
    let Some(blocks) = doc.story_blocks(story) else {
        return Pos::new(Path::body(0), 0);
    };
    let mut steps: Vec<u32> = Vec::new();
    if nearest_in(blocks, &pos.path.steps, &mut steps).is_some() {
        let path = Path { story, steps };
        if doc.paragraph(&path).is_some() {
            return Pos::new(path, 0);
        }
    }
    // Nothing near: the start of the story.
    let first = crate::paragraphs_of(blocks).into_iter().next();
    match first {
        Some((path, _)) => Pos::new(
            Path {
                story,
                steps: path.steps,
            },
            0,
        ),
        None => Pos::new(Path::body(0), 0),
    }
}

/// Walk `wanted` into `blocks`, clamping each step to what exists; the steps
/// taken go to `out`. Whether the path was followed exactly.
fn nearest_in(blocks: &[Block], wanted: &[u32], out: &mut Vec<u32>) -> Option<bool> {
    let last = blocks.len().checked_sub(1)?;
    let (i, mut exact) = match wanted.first() {
        Some(&i) if (i as usize) <= last => (i as usize, true),
        _ => (last, false),
    };
    out.push(i as u32);
    match &blocks[i] {
        Block::Paragraph(_) => Some(exact && wanted.len() == 1),
        Block::Table(table) => {
            if table.rows.is_empty() {
                return None;
            }
            let (r, c) = match (wanted.get(1), wanted.get(2)) {
                (Some(&r), Some(&c)) => {
                    let rr = (r as usize).min(table.rows.len() - 1);
                    let row = &table.rows[rr];
                    if row.cells.is_empty() {
                        return None;
                    }
                    let cc = (c as usize).min(row.cells.len() - 1);
                    exact &= rr == r as usize && cc == c as usize;
                    (rr, cc)
                }
                _ => {
                    exact = false;
                    (0, 0)
                }
            };
            out.extend([r as u32, c as u32]);
            let rest: &[u32] = if wanted.len() > 3 { &wanted[3..] } else { &[] };
            let inner = nearest_in(&table.rows[r].cells[c].blocks, rest, out)?;
            Some(exact && inner)
        }
    }
}
