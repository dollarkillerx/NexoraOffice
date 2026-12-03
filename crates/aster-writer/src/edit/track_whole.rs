//! Accepting and rejecting a table made while tracking
//! ([`crate::track_table::whole_inserted`]).
//!
//! The table is one change: a range that touches any of its paragraphs takes
//! all of it. Accepted, the table stays and everything in it is resolved
//! (typed text, marks). Rejected, the table goes with what was typed in it,
//! and where the insertion had cut a paragraph in two, the two halves are
//! joined again.

use std::sync::Arc;

use crate::track_table::{walk_tables, whole_inserted};
use crate::{Block, Document, Path, Pos, StoryId};

use super::track::{join_with_next, resolve_at};
use super::track_table::{cell_paragraphs, overlaps, span_of};

type Range = Option<(Pos, Pos)>;

/// The range, taken out to cover every wholly deleted table it touches
/// ([`crate::track_table::whole_deleted`]): such a table is one change, so a
/// range in one of its cells resolves all of it, and the rows and text in it
/// are then resolved as they are for any deleted rows. Positions in other
/// blocks are not added: a table is a stretch of the story of its own.
pub(super) fn widen(doc: &Document, range: Range) -> Range {
    let (mut from, mut to) = range?;
    let story = from.path.story;
    let mut spans: Vec<(Pos, Pos)> = Vec::new();
    if let Some(blocks) = doc.story_blocks(story) {
        walk_tables(story, blocks, &mut Vec::new(), &mut |path, table| {
            if crate::track_table::whole_deleted(table).is_none() {
                return;
            }
            let paths: Vec<Path> = table
                .rows
                .iter()
                .enumerate()
                .flat_map(|(r, row)| {
                    row.cells
                        .iter()
                        .enumerate()
                        .flat_map(move |(c, cell)| cell_paragraphs(path, r, c, &cell.blocks))
                })
                .collect();
            spans.extend(span_of(doc, &paths));
        });
    }
    // A table the widening reaches can reach another: a few rounds.
    for _ in 0..4 {
        let mut grew = false;
        for (a, b) in &spans {
            let touched = if from == to {
                from >= *a && from <= *b
            } else {
                from < *b && *a < to
            };
            if touched {
                if *a < from {
                    from = a.clone();
                    grew = true;
                }
                if *b > to {
                    to = b.clone();
                    grew = true;
                }
            }
        }
        if !grew {
            break;
        }
    }
    Some((from, to))
}

/// Resolve the whole inserted tables of `story` that the range touches. How
/// many changes that were.
pub(super) fn resolve(doc: &mut Document, story: StoryId, range: &Range, accept: bool) -> usize {
    let mut tables: Vec<Path> = Vec::new();
    if let Some(blocks) = doc.story_blocks(story) {
        walk_tables(story, blocks, &mut Vec::new(), &mut |path, table| {
            if whole_inserted(table).is_some() {
                tables.push(path.clone());
            }
        });
    }
    let mut count = 0;
    // The last table first: removing one does not move another.
    for path in tables.into_iter().rev() {
        count += resolve_one(doc, &path, range, accept);
    }
    count
}

fn resolve_one(doc: &mut Document, path: &Path, range: &Range, accept: bool) -> usize {
    let Some(table) = doc.block(path).and_then(Block::as_table) else {
        return 0;
    };
    let Some(change) = whole_inserted(table) else {
        return 0;
    };
    let paths: Vec<Path> = table
        .rows
        .iter()
        .enumerate()
        .flat_map(|(r, row)| {
            row.cells
                .iter()
                .enumerate()
                .flat_map(move |(c, cell)| cell_paragraphs(path, r, c, &cell.blocks))
        })
        .collect();
    let hit = match span_of(doc, &paths) {
        Some((a, b)) => overlaps(range, &a, &b),
        None => range.is_none(),
    };
    if !hit {
        return 0;
    }
    // The paragraph the table cut, when its mark belongs to this change.
    let before = path.steps.last().filter(|&&last| last > 0).map(|&last| {
        let mut steps = path.steps.clone();
        *steps.last_mut().expect("a path has steps") = last - 1;
        path.with_steps(steps)
    });
    let cut = before.filter(|p| {
        doc.paragraph(p)
            .and_then(|p| p.changes.inserted_mark.as_ref())
            .is_some_and(|c| c.id == change.id)
    });
    if accept {
        for p in paths.iter().rev() {
            let (_, join) = resolve_at(doc, &None, p, true);
            if join {
                join_with_next(doc, p);
            }
        }
        if let Some(Block::Table(t)) = doc.block_mut(path) {
            for row in &mut Arc::make_mut(t).rows {
                row.inserted = None;
            }
        }
        if let Some(cut) = &cut {
            resolve_at(doc, &None, cut, true);
        }
    } else {
        // Removing a table puts an empty paragraph at the end when the
        // story would end with a table; where it already did (a table was
        // there before the new one), that paragraph is not part of the
        // original.
        let ended_with_table = doc.siblings_mut(path).is_some_and(|siblings| {
            let index = path.steps.last().map_or(0, |&i| i as usize);
            index + 1 < siblings.len() && siblings.last().is_some_and(|b| b.as_table().is_some())
        });
        super::table::remove_table(doc, path);
        if ended_with_table && let Some(siblings) = doc.siblings_mut(path) {
            siblings.pop();
        }
        if let Some(cut) = &cut {
            let (_, join) = resolve_at(doc, &None, cut, false);
            if join {
                join_with_next(doc, cut);
            }
        }
    }
    1
}
