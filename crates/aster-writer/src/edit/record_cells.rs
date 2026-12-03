//! The properties of tables, cells, rows and sections, and columns, while
//! tracking.
//!
//! - **Properties.** [`tracked`] runs an ordinary edit and then compares the
//!   tables and the sections of the document with what they were: a cell
//!   whose borders, shading, margins, vertical alignment or width (the
//!   column's) changed gets a `w:tcPrChange` record ([`CellWas`]), a row
//!   whose height, header or splitting changed a `w:trPrChange`
//!   ([`RowWas`]), a table whose alignment, indent, style, margins or layout
//!   changed a `w:tblPrChange` ([`TableWas`]; the old borders are not in it:
//!   cell borders are recorded per cell), a section whose page setup changed
//!   a `w:sectPrChange` ([`SectionWas`]). The record keeps the properties as
//!   they were before the first change; a second change by the same reviewer
//!   keeps it, another reviewer's record is replaced. A table whose shape
//!   changed (cells or rows came or went, were merged or split) is left
//!   alone here: those edits have their own functions ([`super::record_shape`]
//!   for merges and splits, [`super::record::insert_rows`] and the column
//!   functions below).
//! - **Columns.** [`insert_columns`] marks every new cell inserted
//!   (`w:cellIns`); [`delete_columns`] keeps the cells of the columns and
//!   marks them deleted (`w:cellDel`) with their text deleted text, except
//!   cells the same reviewer inserted, which go. A column that a merged cell
//!   crosses is deleted without a record, and deleting every column of a
//!   table deletes its rows as [`super::record::delete_rows`] does.
//! - **Text boxes.** [`insert_text_box`] is a tracked insertion of the
//!   object, like a picture.

use std::sync::Arc;

use crate::track::Reviewer;
use crate::track_table::walk_tables;
use crate::{
    Block, CellValues, CellWas, Document, Path, Pos, RowWas, Section, SectionWas, StoryId, Table,
    TableWas, Twips, paragraphs_of,
};

use super::record::Tracker;
use super::table::covered;
use super::track_table::remove_cells;

/// What the tables and sections were before an edit.
pub(super) struct Before {
    pub(super) tables: Vec<(Path, Arc<Table>)>,
    sections: Vec<(Path, Arc<Section>)>,
    last: Arc<Section>,
}

impl Before {
    pub(super) fn take(doc: &Document) -> Self {
        let mut tables = Vec::new();
        for story in crate::track::story_ids(doc) {
            let Some(blocks) = doc.story_blocks(story) else {
                continue;
            };
            let mut paths = Vec::new();
            walk_tables(story, blocks, &mut Vec::new(), &mut |path, _| {
                paths.push(path.clone());
            });
            for path in paths {
                if let Some(Block::Table(table)) = doc.block(&path) {
                    tables.push((path, table.clone()));
                }
            }
        }
        let sections = doc
            .paragraphs_in(StoryId::Body)
            .into_iter()
            .filter_map(|(path, p)| p.section.clone().map(|s| (path, s)))
            .collect();
        Self {
            tables,
            sections,
            last: doc.last_section.clone(),
        }
    }
}

/// Run `edit`, an ordinary edit of the document; with `who` the changes it
/// made to the properties of tables, cells, rows and sections are recorded
/// (see the module documentation). `None` is the ordinary edit.
pub fn tracked<R>(
    doc: &mut Document,
    who: Option<&Reviewer>,
    edit: impl FnOnce(&mut Document) -> R,
) -> R {
    let Some(who) = who else {
        return edit(doc);
    };
    let before = Before::take(doc);
    let out = edit(doc);
    record(doc, who, &before);
    out
}

/// The shape of a table, for telling whether the edit only changed
/// properties: the same cells, spans and merges in the same rows.
fn same_shape(a: &Table, b: &Table) -> bool {
    a.columns.len() == b.columns.len()
        && a.rows.len() == b.rows.len()
        && a.rows.iter().zip(&b.rows).all(|(r, s)| {
            r.cells.len() == s.cells.len()
                && r.cells
                    .iter()
                    .zip(&s.cells)
                    .all(|(c, d)| c.span == d.span && c.merge == d.merge)
        })
}

/// The record that stays: the reviewer's own open one, else `new`.
fn mine(who: &Reviewer, change: Option<&crate::Change>, rejected: bool) -> bool {
    !rejected && change.is_some_and(|c| c.author == who.author)
}

fn record(doc: &mut Document, who: &Reviewer, before: &Before) {
    let mut tracker = Tracker::new(doc, who);
    for (path, old) in &before.tables {
        let Some(Block::Table(now)) = doc.block(path) else {
            continue;
        };
        if Arc::ptr_eq(now, old) || !same_shape(old, now) || **now == **old {
            continue;
        }
        let now = now.clone();
        let Some(Block::Table(table)) = doc.block_mut(path) else {
            continue;
        };
        let table = Arc::make_mut(table);
        // The table's own properties.
        if now.props != old.props {
            let keep = table
                .track
                .was
                .as_ref()
                .is_some_and(|w| mine(who, Some(&w.change), w.rejected));
            if !keep {
                table.track.was = Some(Arc::new(TableWas {
                    change: tracker.change(),
                    props: old.props.clone(),
                    borders: old
                        .rows
                        .iter()
                        .flat_map(|r| r.cells.iter().map(|c| c.borders))
                        .collect(),
                    rejected: false,
                }));
            }
        }
        for (r, (orow, row)) in old.rows.iter().zip(table.rows.iter_mut()).enumerate() {
            if row.height != orow.height
                || row.header != orow.header
                || row.cant_split != orow.cant_split
                || row.grid_before != orow.grid_before
                || row.grid_after != orow.grid_after
            {
                let keep = row
                    .track
                    .was
                    .as_ref()
                    .is_some_and(|w| mine(who, Some(&w.change), w.rejected));
                if !keep {
                    row.track.was = Some(Arc::new(RowWas {
                        change: tracker.change(),
                        height: orow.height,
                        header: orow.header,
                        cant_split: orow.cant_split,
                        grid_before: orow.grid_before,
                        grid_after: orow.grid_after,
                        rejected: false,
                    }));
                }
            }
            let mut column = orow.grid_before as usize;
            for (c, (ocell, cell)) in orow.cells.iter().zip(row.cells.iter_mut()).enumerate() {
                let span = ocell.span.max(1) as usize;
                let width = |t: &Table| -> Twips { t.columns.iter().skip(column).take(span).sum() };
                let (old_width, new_width) = (width(old), width(&now));
                column += span;
                let widened = old_width != new_width;
                if !(widened
                    || cell.borders != ocell.borders
                    || cell.shading != ocell.shading
                    || cell.margins != ocell.margins
                    || cell.align != ocell.align)
                {
                    continue;
                }
                let _ = (r, c);
                let keep = cell
                    .track
                    .was
                    .as_ref()
                    .is_some_and(|w| mine(who, Some(&w.change), w.rejected));
                if keep {
                    if widened
                        && let Some(was) = cell.track.was.as_mut()
                        && was.values.width.is_none()
                    {
                        Arc::make_mut(was).values.width = Some(old_width);
                    }
                    continue;
                }
                cell.track.was = Some(Arc::new(CellWas {
                    change: tracker.change(),
                    values: CellValues {
                        span: ocell.span,
                        merge: ocell.merge,
                        borders: ocell.borders,
                        shading: ocell.shading,
                        margins: ocell.margins,
                        align: ocell.align,
                        width: widened.then_some(old_width),
                    },
                    rejected: false,
                }));
            }
        }
    }
    // Sections: by the paragraph that carries them, and the last one.
    for (path, old) in &before.sections {
        let Some(section) = doc.paragraph(path).and_then(|p| p.section.as_ref()) else {
            continue;
        };
        if let Some(was) = changed_section(who, old, section, &mut tracker)
            && let Some(p) = doc.paragraph_mut(path)
            && let Some(section) = p.section.as_mut()
        {
            Arc::make_mut(section).was = Some(was);
        }
    }
    if let Some(was) = changed_section(who, &before.last, &doc.last_section, &mut tracker) {
        Arc::make_mut(&mut doc.last_section).was = Some(was);
    }
}

/// The record for a section that is not what it was, unless the reviewer's
/// own one stays.
fn changed_section(
    who: &Reviewer,
    old: &Section,
    now: &Section,
    tracker: &mut Tracker<'_>,
) -> Option<Arc<SectionWas>> {
    let was = SectionWas::of(old, tracker.change());
    if was.same_as(now) {
        return None;
    }
    let keep = now
        .was
        .as_ref()
        .is_some_and(|w| mine(who, Some(&w.change), w.rejected));
    if keep {
        return None;
    }
    Some(Arc::new(was))
}

// ---------------------------------------------------------------------------
// Columns
// ---------------------------------------------------------------------------

/// Add columns as [`super::insert_columns`] does; with `who` every new cell is
/// a tracked insertion (`w:cellIns`).
pub fn insert_columns(
    doc: &mut Document,
    who: Option<&Reviewer>,
    from: &Pos,
    to: &Pos,
    left: bool,
) -> Pos {
    let Some(who) = who else {
        return super::insert_columns(doc, from, to, left);
    };
    let Some(sel) = covered(doc, from, to) else {
        return from.clone();
    };
    let Some(old) = doc.block(&sel.table).and_then(Block::as_table) else {
        return from.clone();
    };
    let grid = old.columns.len();
    let old_columns = old.columns.clone();
    let at = if left { sel.columns.0 } else { sel.columns.1 }.min(grid);
    let caret = super::insert_columns(doc, from, to, left);
    let Some(now) = doc.block(&sel.table).and_then(Block::as_table) else {
        return caret;
    };
    let count = now.columns.len().saturating_sub(grid);
    if count == 0 {
        return caret;
    }
    let mut tracker = Tracker::new(doc, who);
    let Some(Block::Table(table)) = doc.block_mut(&sel.table) else {
        return caret;
    };
    let table = Arc::make_mut(table);
    // The grid as it was, for rejecting (what the view's width fit does to
    // the grid afterwards is not a change of its own).
    if table.track.grid_was.as_ref().is_none_or(|w| w.rejected) {
        table.track.grid_was = Some(Arc::new(crate::GridWas {
            change: tracker.change(),
            columns: old_columns,
            rejected: false,
        }));
    }
    let mut added: Vec<(usize, [Option<crate::Border>; 4])> = Vec::new();
    let mut flat = 0;
    for row in &mut table.rows {
        let mut column = row.grid_before as usize;
        for cell in &mut row.cells {
            let span = cell.span.max(1) as usize;
            // A new cell is one column wide and starts in the new columns.
            if span == 1 && column >= at && column < at + count && cell.source.is_none() {
                cell.track.inserted = Some(tracker.change());
                added.push((flat, cell.borders));
            }
            column += span;
            flat += 1;
        }
    }
    // The old borders of a table's change are one entry for each cell: the
    // new cells have the borders they have.
    if let Some(was) = table.track.was.as_mut() {
        let was = Arc::make_mut(was);
        if was.borders.len() + added.len() == flat {
            for (at, borders) in added {
                was.borders.insert(at, borders);
            }
        }
    }
    caret
}

/// Delete columns as [`super::delete_columns`] does; with `who` the cells of
/// the columns stay, marked deleted (`w:cellDel`) with their text deleted
/// text. Cells the reviewer inserted go.
pub fn delete_columns(doc: &mut Document, who: Option<&Reviewer>, from: &Pos, to: &Pos) -> Pos {
    let Some(who) = who else {
        return super::delete_columns(doc, from, to);
    };
    let Some(sel) = covered(doc, from, to) else {
        return from.clone();
    };
    let Some(table) = doc.block(&sel.table).and_then(Block::as_table) else {
        return from.clone();
    };
    let grid = table.columns.len();
    let (c0, c1) = (sel.columns.0.min(grid), sel.columns.1.min(grid));
    if c0 == 0 && c1 >= grid {
        // Every column: every row.
        let last = table.rows.len().saturating_sub(1);
        let (Some(a), Some(b)) = (
            super::row_start(doc, &sel.table, 0),
            super::row_start(doc, &sel.table, last),
        ) else {
            return from.clone();
        };
        return super::record::delete_rows(doc, Some(who), &a, &b);
    }
    // The cells of the columns, and whether a cell crosses their edge.
    let mut cells: Vec<(usize, usize)> = Vec::new();
    for (r, row) in table.rows.iter().enumerate() {
        let mut column = row.grid_before as usize;
        for (c, cell) in row.cells.iter().enumerate() {
            let span = cell.span.max(1) as usize;
            let (start, end) = (column, column + span);
            column = end;
            if end <= c0 || start >= c1 {
                continue;
            }
            if start < c0 || end > c1 {
                return super::delete_columns(doc, from, to);
            }
            cells.push((r, c));
        }
    }
    let mut tracker = Tracker::new(doc, who);
    let mut own: Vec<(usize, usize)> = Vec::new();
    for (r, c) in cells {
        let Some(table) = doc.block(&sel.table).and_then(Block::as_table) else {
            break;
        };
        let cell = &table.rows[r].cells[c];
        if cell.track.deleted.is_some() {
            continue;
        }
        if cell
            .track
            .inserted
            .as_ref()
            .is_some_and(|i| i.author == who.author)
        {
            own.push((r, c));
            continue;
        }
        let paths: Vec<Path> = paragraphs_of(&cell.blocks)
            .into_iter()
            .map(|(inner, _)| {
                let mut steps = sel.table.steps.clone();
                steps.extend([r as u32, c as u32]);
                steps.extend(inner.steps);
                sel.table.with_steps(steps)
            })
            .collect();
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
            Arc::make_mut(t).rows[r].cells[c].track.deleted = Some(tracker.change());
        }
    }
    if !own.is_empty() {
        // The cells go, and so do their entries in the old borders of the
        // table's change.
        if let Some(Block::Table(t)) = doc.block_mut(&sel.table) {
            let t = Arc::make_mut(t);
            let total: usize = t.rows.iter().map(|r| r.cells.len()).sum();
            let offsets: Vec<usize> = t
                .rows
                .iter()
                .scan(0, |n, r| {
                    let at = *n;
                    *n += r.cells.len();
                    Some(at)
                })
                .collect();
            if let Some(was) = t.track.was.as_mut()
                && was.borders.len() == total
            {
                let was = Arc::make_mut(was);
                let mut gone: Vec<usize> = own.iter().map(|&(r, c)| offsets[r] + c).collect();
                gone.sort_unstable();
                for at in gone.into_iter().rev() {
                    was.borders.remove(at);
                }
            }
        }
        remove_cells(doc, &sel.table, own);
    }
    from.clone()
}

// ---------------------------------------------------------------------------
// Text boxes
// ---------------------------------------------------------------------------

/// Put a new text box at `at` as [`super::insert_text_box`] does; with `who` it
/// is a tracked insertion of the object, like a picture.
pub fn insert_text_box(doc: &mut Document, who: Option<&Reviewer>, at: &Pos) -> Option<StoryId> {
    let Some(who) = who else {
        return super::insert_text_box(doc, at);
    };
    let story = super::insert_text_box(doc, at)?;
    // The object character is the one the box was put at.
    let site = doc.text_box_site(story)?;
    let len = doc
        .paragraph(&site.host)
        .and_then(|p| p.runs.get(site.run))
        .map_or(0, |run| run.text.len());
    let (from, to) = (
        Pos::new(site.host.clone(), site.offset),
        Pos::new(site.host, site.offset + len),
    );
    super::record::mark_inserted(doc, who, &from, &to);
    Some(story)
}
