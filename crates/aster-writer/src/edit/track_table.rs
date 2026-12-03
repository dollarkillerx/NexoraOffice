//! Accepting and rejecting the tracked changes of tables, cells and
//! sections (see [`crate::track_table`]).
//!
//! - **Cell inserted** (`w:cellIns`): accepted, the record goes; rejected,
//!   the cell is removed. **Cell deleted** (`w:cellDel`): accepted, the cell
//!   is removed; rejected, the record goes. A cell that stays has its
//!   paragraphs resolved the same way, as a row does. A cell is removed with
//!   its content; when every cell of some grid columns is removed, those
//!   columns go from the grid; otherwise the cells after it in its row move
//!   one place left (the row skips the columns at its end), as Word's
//!   "shift cells left" does. A row with no cell left goes, and the table
//!   with it when no row is left.
//! - **Cell merged** (`w:cellMerge`): accepted, the record goes; rejected,
//!   the cell has the vertical merge it had.
//! - **Properties changed** (`w:tcPrChange`, `w:trPrChange`,
//!   `w:tblPrChange`, `w:tblGridChange`, `w:sectPrChange`): accepted, the
//!   record goes; rejected, the old properties the model holds come back and
//!   the record stays with `rejected` set, which saving takes as the order
//!   to put back what the file's bytes hold of the old properties as well.
//!   Where putting an old value back would make the table invalid (a column
//!   span that no longer adds up, a grid of another size) that value stays
//!   as it is.
//!
//! What a range touches: a cell change is touched by a range that overlaps
//! one of the cell's paragraphs, a row's by one that overlaps the row, a
//! table's by one that overlaps the table. A section change is touched by a
//! range that overlaps the last paragraph of the section (where the change
//! is listed).

use std::sync::Arc;

use crate::track_table::{CellChangeKind, walk_tables};
use crate::{Block, Document, Path, Pos, Run, StoryId, paragraphs_of};

use super::collect_markers;
use super::story::{NoteRef, drop_lost_notes, refs_in_block};
use super::table::{rehome, remove_table, repair_merges};
use super::track::{join_with_next, resolve_at};

type Range = Option<(Pos, Pos)>;

/// The range reaches the stretch `a..b`: a caret in it or at its edge, a
/// selection that overlaps it.
pub(super) fn overlaps(range: &Range, a: &Pos, b: &Pos) -> bool {
    match range {
        None => true,
        Some((from, to)) => from <= b && a <= to,
    }
}

/// The paths of the paragraphs of a cell.
pub(super) fn cell_paragraphs(table: &Path, r: usize, c: usize, blocks: &[Block]) -> Vec<Path> {
    paragraphs_of(blocks)
        .into_iter()
        .map(|(inner, _)| {
            let mut steps = table.steps.clone();
            steps.extend([r as u32, c as u32]);
            steps.extend(inner.steps);
            table.with_steps(steps)
        })
        .collect()
}

/// The first place and the last place of the paragraphs `paths`.
pub(super) fn span_of(doc: &Document, paths: &[Path]) -> Option<(Pos, Pos)> {
    let first = paths.first()?;
    let last = paths.last()?;
    let end = doc.paragraph(last).map_or(0, |p| p.len());
    Some((Pos::new(first.clone(), 0), Pos::new(last.clone(), end)))
}

/// Resolve the table, row and cell changes of `story` that the range
/// touches, and the section changes when it is the body. How many changes
/// that were.
pub(super) fn resolve(doc: &mut Document, story: StoryId, range: &Range, accept: bool) -> usize {
    let mut tables: Vec<Path> = Vec::new();
    if let Some(blocks) = doc.story_blocks(story) {
        walk_tables(story, blocks, &mut Vec::new(), &mut |path, _| {
            tables.push(path.clone());
        });
    }
    let mut count = 0;
    // The last table first: what is removed from one does not move another.
    for path in tables.into_iter().rev() {
        count += resolve_table(doc, &path, range, accept);
    }
    if story == StoryId::Body {
        count += resolve_sections(doc, range, accept);
    }
    count
}

fn resolve_table(doc: &mut Document, path: &Path, range: &Range, accept: bool) -> usize {
    // Merged and split cells first: they change the cells of rows.
    let shapes = super::track_shape::resolve(doc, path, range, accept);
    let Some(table) = doc.block(path).and_then(Block::as_table) else {
        return shapes;
    };
    let busy = table.track.open()
        || table.rows.iter().any(|row| {
            row.track.open() || row.cells.iter().any(|cell| !cell.track.open().is_empty())
        });
    if !busy {
        return shapes;
    }
    // Which of the table's records the range touches.
    let all: Vec<Path> = table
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
    let table_hit = match span_of(doc, &all) {
        Some((a, b)) => overlaps(range, &a, &b),
        None => range.is_none(),
    };
    let mut row_hit = Vec::new();
    // For each row, each cell: (touched, the paths of its paragraphs).
    let mut cell_hit: Vec<Vec<(bool, Vec<Path>)>> = Vec::new();
    for (r, row) in table.rows.iter().enumerate() {
        let mut row_paths: Vec<Path> = Vec::new();
        let mut cells = Vec::new();
        for (c, cell) in row.cells.iter().enumerate() {
            let paths = cell_paragraphs(path, r, c, &cell.blocks);
            let hit = match span_of(doc, &paths) {
                Some((a, b)) => overlaps(range, &a, &b),
                None => range.is_none(),
            };
            row_paths.extend(paths.iter().cloned());
            cells.push((hit, paths));
        }
        row_hit.push(match span_of(doc, &row_paths) {
            Some((a, b)) => overlaps(range, &a, &b),
            None => range.is_none(),
        });
        cell_hit.push(cells);
    }
    // A range that touches one cell of a column operation takes every cell of
    // it: the table is never left with a ragged row.
    for group in crate::track_table::cell_groups(table) {
        if group.cells.iter().any(|(r, c)| cell_hit[*r][*c].0) {
            for (r, c) in &group.cells {
                cell_hit[*r][*c].0 = true;
            }
        }
    }

    let mut count = shapes;
    let mut remove: Vec<(usize, usize)> = Vec::new();
    let mut resolve_paths: Vec<Path> = Vec::new();
    let mut widths: Vec<(usize, crate::Twips)> = Vec::new();
    let mut grid_restore: Option<Arc<crate::GridWas>> = None;
    let Some(Block::Table(t)) = doc.block_mut(path) else {
        return shapes;
    };
    let t = Arc::make_mut(t);

    // The table's own records.
    if table_hit {
        if t.track.was.as_ref().is_some_and(|w| !w.rejected) {
            if accept {
                t.track.was = None;
            } else if let Some(was) = t.track.was.take() {
                t.props = was.props.clone();
                let cells: usize = t.rows.iter().map(|r| r.cells.len()).sum();
                if was.borders.len() == cells {
                    for (cell, borders) in t
                        .rows
                        .iter_mut()
                        .flat_map(|r| r.cells.iter_mut())
                        .zip(&was.borders)
                    {
                        cell.borders = *borders;
                    }
                }
                let mut was = (*was).clone();
                was.rejected = true;
                t.track.was = Some(Arc::new(was));
            }
            count += 1;
        }
        if t.track.grid_was.as_ref().is_some_and(|w| !w.rejected) {
            if accept {
                t.track.grid_was = None;
                count += 1;
            } else {
                // Put back once the cells of columns that were put in have
                // gone (below): the old grid has fewer columns. When other
                // inserted columns stay it is not rejected yet: it still is
                // the grid before them.
                grid_restore = t.track.grid_was.clone();
            }
        }
    }

    let grid = t.columns.len();
    for (r, row) in t.rows.iter_mut().enumerate() {
        // The row's records.
        if row_hit[r] {
            if row.track.was.as_ref().is_some_and(|w| !w.rejected) {
                if accept {
                    row.track.was = None;
                } else if let Some(was) = row.track.was.take() {
                    row.height = was.height;
                    row.header = was.header;
                    row.cant_split = was.cant_split;
                    let cells: usize = row.cells.iter().map(|c| c.span.max(1) as usize).sum();
                    if was.grid_before as usize + cells + was.grid_after as usize == grid {
                        row.grid_before = was.grid_before;
                        row.grid_after = was.grid_after;
                    }
                    let mut was = (*was).clone();
                    was.rejected = true;
                    row.track.was = Some(Arc::new(was));
                }
                count += 1;
            }
            if row.track.ex_was.as_ref().is_some_and(|w| !w.rejected) {
                if accept {
                    row.track.ex_was = None;
                } else if let Some(was) = row.track.ex_was.take() {
                    let mut was = (*was).clone();
                    was.rejected = true;
                    row.track.ex_was = Some(Arc::new(was));
                }
                count += 1;
            }
        }
        // The cells'.
        let spans: Vec<u32> = row.cells.iter().map(|c| c.span).collect();
        let mut column = row.grid_before as usize;
        let mut span_changed = false;
        for (c, cell) in row.cells.iter_mut().enumerate() {
            let at = column;
            column += spans[c].max(1) as usize;
            let (hit, paths) = &cell_hit[r][c];
            if !*hit || cell.track.open().is_empty() {
                continue;
            }
            let mut stays = false;
            let mut goes = false;
            for (kind, _) in cell.track.open() {
                count += 1;
                match (kind, accept) {
                    (CellChangeKind::Inserted, true) | (CellChangeKind::Deleted, false) => {
                        stays = true;
                    }
                    (CellChangeKind::Inserted, false) | (CellChangeKind::Deleted, true) => {
                        goes = true;
                    }
                    _ => {}
                }
            }
            let track = &mut cell.track;
            if accept {
                track.inserted = None;
                track.deleted = None;
                track.merged = None;
                track.was = None;
            } else {
                if track.inserted.is_none() {
                    // Rejecting rejects a deletion too: the cell stays.
                    track.deleted = None;
                }
                if let Some(merged) = track.merged.take().filter(|m| !m.rejected) {
                    cell.merge = merged.original;
                    let mut merged = (*merged).clone();
                    merged.rejected = true;
                    track.merged = Some(Arc::new(merged));
                }
                if let Some(was) = track.was.take().filter(|w| !w.rejected) {
                    let v = &was.values;
                    cell.borders = v.borders;
                    cell.shading = v.shading;
                    cell.margins = v.margins;
                    cell.align = v.align;
                    cell.merge = v.merge;
                    if v.span.max(1) != cell.span.max(1) {
                        cell.span = v.span.max(1);
                        span_changed = true;
                    }
                    if let Some(width) = v.width {
                        widths.push((at, width));
                    }
                    let mut was = (*was).clone();
                    was.rejected = true;
                    track.was = Some(Arc::new(was));
                }
                if goes {
                    track.inserted = None;
                    track.deleted = None;
                }
            }
            if goes {
                remove.push((r, c));
            } else if stays {
                resolve_paths.extend(paths.iter().cloned());
            }
        }
        // A restored span that makes the row's sum wrong is given up.
        if span_changed {
            let sum: usize = row.cells.iter().map(|c| c.span.max(1) as usize).sum();
            if row.grid_before as usize + sum + row.grid_after as usize != grid {
                for (cell, span) in row.cells.iter_mut().zip(&spans) {
                    cell.span = *span;
                }
            }
        }
    }
    // Widths the cells had: where the column is one cell wide.
    for (column, width) in widths {
        if column < t.columns.len() && t.track.grid_was.is_none() {
            t.columns[column] = width;
        }
    }
    repair_merges(t);

    // The cells that stay have their paragraphs resolved the same way.
    for path in resolve_paths.iter().rev() {
        let (_, join) = resolve_at(doc, &None, path, accept);
        if join {
            join_with_next(doc, path);
        }
    }
    if !remove.is_empty() {
        remove_cells(doc, path, remove);
    }
    if let Some(was) = grid_restore
        && let Some(Block::Table(t)) = doc.block_mut(path)
    {
        let t = Arc::make_mut(t);
        let inserted_left = t
            .rows
            .iter()
            .any(|r| r.cells.iter().any(|c| c.track.inserted.is_some()));
        if !inserted_left {
            if was.columns.len() == t.columns.len() {
                t.columns = was.columns.clone();
            }
            let mut done = (*was).clone();
            done.rejected = true;
            t.track.grid_was = Some(Arc::new(done));
            count += 1;
        }
    }
    count
}

/// Take the cells `(row, cell)` out of the table at `path` with what is in
/// them.
pub(super) fn remove_cells(doc: &mut Document, path: &Path, remove: Vec<(usize, usize)>) {
    let Some(table) = doc.block(path).and_then(Block::as_table) else {
        return;
    };
    // Grid columns every cell of which is removed.
    let grid = table.columns.len();
    let mut covered = vec![0usize; grid];
    let mut gone = vec![0usize; grid];
    for (r, row) in table.rows.iter().enumerate() {
        let mut column = row.grid_before as usize;
        for (c, cell) in row.cells.iter().enumerate() {
            let span = cell.span.max(1) as usize;
            let marked = remove.contains(&(r, c));
            for g in column..(column + span).min(grid) {
                covered[g] += 1;
                if marked {
                    gone[g] += 1;
                }
            }
            column += span;
        }
    }
    let columns: Vec<bool> = (0..grid)
        .map(|g| covered[g] > 0 && covered[g] == gone[g])
        .collect();
    if columns.iter().all(|c| *c) && grid > 0 {
        // Nothing is left of the table.
        remove_table(doc, path);
        return;
    }
    let mut moved: Vec<Run> = Vec::new();
    let mut notes: Vec<NoteRef> = Vec::new();
    let dropped = columns.iter().filter(|c| **c).count();
    let dropped_before = |n: usize| -> usize { (0..n.min(grid)).filter(|g| columns[*g]).count() };
    let Some(Block::Table(t)) = doc.block_mut(path) else {
        return;
    };
    let t = Arc::make_mut(t);
    // The cells go; the ones after them in their row move left, and the row
    // skips the columns at its end that are left over. A cell is in a column
    // that goes as a whole only when every cell of the column is removed, so
    // the cells that stay never cover such a column.
    for (r, row) in t.rows.iter_mut().enumerate() {
        let before = row.grid_before as usize;
        let mut kept = Vec::with_capacity(row.cells.len());
        for (c, cell) in std::mem::take(&mut row.cells).into_iter().enumerate() {
            if remove.contains(&(r, c)) {
                for block in &cell.blocks {
                    collect_markers(block, &mut moved);
                    refs_in_block(block, &mut notes);
                }
            } else {
                kept.push(cell);
            }
        }
        row.cells = kept;
        row.grid_before = (before - dropped_before(before)) as u32;
        let sum: usize = row.cells.iter().map(|c| c.span.max(1) as usize).sum();
        row.grid_after = (grid - dropped).saturating_sub(row.grid_before as usize + sum) as u32;
    }
    if dropped > 0 {
        t.columns = t
            .columns
            .iter()
            .zip(&columns)
            .filter(|(_, gone)| !**gone)
            .map(|(w, _)| *w)
            .collect();
    }
    // A row with no cell goes.
    let first_gone = remove.iter().min().copied().unwrap_or((0, 0));
    let emptied_before = t.rows[..first_gone.0.min(t.rows.len())]
        .iter()
        .filter(|row| row.cells.is_empty())
        .count();
    t.rows.retain(|row| !row.cells.is_empty());
    let empty = t.rows.is_empty();
    repair_merges(t);
    if empty {
        remove_table(doc, path);
    } else {
        // The markers go where the same cells' removal without tracking
        // puts them: into the cell that took the place of the first removed.
        let row = (first_gone.0 - emptied_before.min(first_gone.0)).min(t.rows.len() - 1);
        let cell = first_gone.1.min(t.rows[row].cells.len().saturating_sub(1));
        let target = cell_paragraphs(path, row, cell, &t.rows[row].cells[cell].blocks);
        if let Some(first) = target.into_iter().next() {
            rehome(doc, &Pos::new(first, 0), moved);
        }
    }
    drop_lost_notes(doc, &notes);
    doc.renumber();
}

/// Resolve the section changes the range touches (those whose last
/// paragraph it reaches).
fn resolve_sections(doc: &mut Document, range: &Range, accept: bool) -> usize {
    let mut count = 0;
    // The record of a break made here goes with the break's mark.
    let made = super::track_section::open_marks(doc);
    let paragraphs: Vec<(Path, usize, bool)> = doc
        .paragraphs_in(StoryId::Body)
        .iter()
        .map(|(path, p)| {
            (
                path.clone(),
                p.len(),
                p.section
                    .as_ref()
                    .and_then(|s| s.was.as_ref())
                    .is_some_and(|w| !w.rejected && !made.contains(&w.change.id)),
            )
        })
        .collect();
    for (path, len, open) in &paragraphs {
        if !*open {
            continue;
        }
        if !overlaps(
            range,
            &Pos::new(path.clone(), 0),
            &Pos::new(path.clone(), *len),
        ) {
            continue;
        }
        if let Some(p) = doc.paragraph_mut(path)
            && let Some(section) = p.section.as_mut()
        {
            resolve_section(Arc::make_mut(section), accept);
            count += 1;
        }
    }
    // A body with no paragraph has none to point at: only "everything"
    // reaches the change then.
    let reached = match paragraphs.last() {
        Some((path, len, _)) => overlaps(
            range,
            &Pos::new(path.clone(), 0),
            &Pos::new(path.clone(), *len),
        ),
        None => range.is_none(),
    };
    if doc
        .last_section
        .was
        .as_ref()
        .is_some_and(|w| !w.rejected && !made.contains(&w.change.id))
        && reached
    {
        resolve_section(Arc::make_mut(&mut doc.last_section), accept);
        count += 1;
    }
    count
}

pub(super) fn resolve_section(section: &mut crate::Section, accept: bool) {
    let Some(was) = section.was.take() else {
        return;
    };
    if accept {
        return;
    }
    was.restore(section);
    let mut was = (*was).clone();
    was.rejected = true;
    section.was = Some(Arc::new(was));
}
