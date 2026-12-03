//! Tracked changes of tables, cells and sections.
//!
//! Besides inserted and deleted rows ([`crate::Row::inserted`],
//! [`crate::Row::deleted`]) a file can say that a *cell* was inserted
//! (`w:cellIns`), deleted (`w:cellDel`) or merged (`w:cellMerge`), and that
//! the properties of a cell, a row, a table or a section were changed
//! (`w:tcPrChange`, `w:trPrChange`, `w:tblPrChange`, `w:tblPrExChange`,
//! `w:tblGridChange`, `w:sectPrChange`). They are kept in the records of this
//! module, in the field `track` of the cell, row and table and in
//! [`crate::Section::was`].
//!
//! A change of properties keeps who made it and the properties as they were
//! *as the model has them* (final: what the table style adds is in them, as
//! in [`crate::Cell`]). The properties the model has no field for stay in the
//! file's own bytes: saving takes them from the original element when a
//! change is rejected.
//!
//! **Rejected records.** Rejecting a change of properties puts the old
//! values back into the model and leaves the record behind with
//! `rejected` set, so that saving knows to put back the old bytes of what the
//! model does not hold as well. Such a record is no change any more: it is
//! not listed, counted or drawn. Accepting simply removes the record.

use std::sync::Arc;

use crate::{
    Border, CellAlign, Change, Columns, DocGrid, Margins, NumberFormat, Rgba, RowHeight,
    SectionStart, TableProps, Twips, VMerge,
};

/// What a cell's properties were before a tracked change of them
/// (`w:tcPrChange`).
#[derive(Clone, Debug, PartialEq)]
pub struct CellValues {
    /// Grid columns it covered.
    pub span: u32,
    pub merge: VMerge,
    pub borders: [Option<Border>; 4],
    pub shading: Option<Rgba>,
    pub margins: [Twips; 4],
    pub align: CellAlign,
    /// Its width in twips, if the file said (`w:tcW` in twips).
    pub width: Option<Twips>,
}

/// A tracked change of a cell's properties.
#[derive(Clone, Debug, PartialEq)]
pub struct CellWas {
    pub change: Arc<Change>,
    pub values: CellValues,
    /// The change was rejected: the model has the old values already.
    pub rejected: bool,
}

/// A tracked merge of the cell (`w:cellMerge`): what its vertical merge was
/// and is.
#[derive(Clone, Debug, PartialEq)]
pub struct CellMerge {
    pub change: Arc<Change>,
    /// The merge state it has now, as the file says (`w:vMerge`).
    pub now: VMerge,
    /// The state it had before (`w:vMergeOrig`).
    pub original: VMerge,
    pub rejected: bool,
}

/// The tracked changes of one cell.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct CellTrack {
    /// The cell was inserted (`w:cellIns`): rejecting the change removes it.
    pub inserted: Option<Arc<Change>>,
    /// The cell was deleted (`w:cellDel`): accepting the change removes it.
    pub deleted: Option<Arc<Change>>,
    pub merged: Option<Arc<CellMerge>>,
    pub was: Option<Arc<CellWas>>,
}

impl CellTrack {
    pub fn is_none(&self) -> bool {
        *self == CellTrack::default()
    }

    /// Every change that is still open, with its kind.
    pub fn open(&self) -> Vec<(CellChangeKind, &Arc<Change>)> {
        let mut out = Vec::new();
        if let Some(c) = &self.inserted {
            out.push((CellChangeKind::Inserted, c));
        }
        if let Some(c) = &self.deleted {
            out.push((CellChangeKind::Deleted, c));
        }
        if let Some(m) = self.merged.as_ref().filter(|m| !m.rejected) {
            out.push((CellChangeKind::Merged, &m.change));
        }
        if let Some(w) = self.was.as_ref().filter(|w| !w.rejected) {
            out.push((CellChangeKind::Properties, &w.change));
        }
        out
    }
}

impl CellTrack {
    /// The same open changes (rejected records are no changes).
    pub fn same_open(&self, other: &CellTrack) -> bool {
        let merged = |t: &CellTrack| t.merged.as_deref().filter(|m| !m.rejected).cloned();
        let was = |t: &CellTrack| t.was.as_deref().filter(|w| !w.rejected).cloned();
        self.inserted == other.inserted
            && self.deleted == other.deleted
            && merged(self) == merged(other)
            && was(self) == was(other)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellChangeKind {
    Inserted,
    Deleted,
    Merged,
    Properties,
}

/// What a row's properties were before a tracked change (`w:trPrChange`).
#[derive(Clone, Debug, PartialEq)]
pub struct RowWas {
    pub change: Arc<Change>,
    pub height: RowHeight,
    pub header: bool,
    pub cant_split: bool,
    pub grid_before: u32,
    pub grid_after: u32,
    pub rejected: bool,
}

/// A tracked change of a row's table-property exceptions (`w:tblPrExChange`).
/// The model has none of those properties: the old element is in the file's
/// bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct RowExWas {
    pub change: Arc<Change>,
    pub rejected: bool,
}

/// The cells a row had before a tracked merge or split of cells: the whole
/// row as it was, so that rejecting the change puts it back as it was (the
/// text of the cells a merge swallowed goes back where it came from).
///
/// In a file the old cells follow the row's cells as extra `w:tc` elements
/// that carry `w:cellDel` and lie beyond the grid (see the saver).
#[derive(Clone, Debug, PartialEq)]
pub struct RowShape {
    pub change: Arc<Change>,
    /// The row's cells before the change, in order, with the content they
    /// had.
    pub cells: Vec<Cell>,
    pub grid_before: u32,
    pub grid_after: u32,
    /// The table's grid the old cells were in (the widths of its columns).
    pub grid: Vec<Twips>,
    /// The content of the row's cells as the edit made them (one entry for
    /// each cell now). Rejecting puts the old content back as it was when the
    /// content is still that; otherwise what is in the cells now is shared
    /// out again (see [`crate::edit::track`]). Not read from files.
    pub after: Vec<Vec<Block>>,
    /// The change was rejected: the model has the old cells already.
    pub rejected: bool,
}

impl RowShape {
    /// The same change and the same old cells, whatever their bytes.
    pub fn alike(&self, other: &RowShape) -> bool {
        self.change == other.change
            && self.grid_before == other.grid_before
            && self.grid_after == other.grid_after
            && self.cells.len() == other.cells.len()
            && self.cells.iter().zip(&other.cells).all(|(a, b)| {
                a.span == b.span
                    && a.merge == b.merge
                    && a.borders == b.borders
                    && a.shading == b.shading
                    && a.margins == b.margins
                    && a.align == b.align
                    && crate::edit::same_blocks(&unlabelled(&a.blocks), &unlabelled(&b.blocks))
            })
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct RowTrack {
    pub was: Option<Arc<RowWas>>,
    pub ex_was: Option<Arc<RowExWas>>,
    /// Cells of the row were merged or split (see [`RowShape`]).
    pub shape: Option<Arc<RowShape>>,
}

impl RowTrack {
    /// The same open changes (rejected records are no changes).
    pub fn same_open(&self, other: &RowTrack) -> bool {
        let was = |t: &RowTrack| t.was.as_deref().filter(|w| !w.rejected).cloned();
        let ex = |t: &RowTrack| t.ex_was.as_deref().filter(|w| !w.rejected).cloned();
        fn shape(t: &RowTrack) -> Option<&RowShape> {
            t.shape.as_deref().filter(|w| !w.rejected)
        }
        was(self) == was(other)
            && ex(self) == ex(other)
            && match (shape(self), shape(other)) {
                (None, None) => true,
                (Some(a), Some(b)) => a.alike(b),
                _ => false,
            }
    }

    pub fn is_none(&self) -> bool {
        *self == RowTrack::default()
    }

    pub fn open(&self) -> bool {
        self.was.as_ref().is_some_and(|w| !w.rejected)
            || self.ex_was.as_ref().is_some_and(|w| !w.rejected)
            || self.shape.as_ref().is_some_and(|w| !w.rejected)
    }
}

/// What a table's properties were before a tracked change (`w:tblPrChange`).
#[derive(Clone, Debug, PartialEq)]
pub struct TableWas {
    pub change: Arc<Change>,
    /// Style, alignment, indent, margins and layout as they were.
    pub props: TableProps,
    /// The borders each cell had under the old table properties, one entry
    /// for each cell in reading order (rows, then cells), or none when the
    /// file said nothing different.
    pub borders: Vec<[Option<Border>; 4]>,
    pub rejected: bool,
}

/// A tracked change of a table's grid (`w:tblGridChange`).
#[derive(Clone, Debug, PartialEq)]
pub struct GridWas {
    pub change: Arc<Change>,
    pub columns: Vec<Twips>,
    pub rejected: bool,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct TableTrack {
    pub was: Option<Arc<TableWas>>,
    pub grid_was: Option<Arc<GridWas>>,
}

impl TableTrack {
    /// The same open changes (rejected records are no changes).
    pub fn same_open(&self, other: &TableTrack) -> bool {
        // The old borders are one entry for each cell as the table was read:
        // cells put in since have entries of the reader's making and the
        // model's own differ, so they are not compared.
        let was = |t: &TableTrack| {
            t.was.as_deref().filter(|w| !w.rejected).map(|w| TableWas {
                borders: Vec::new(),
                ..w.clone()
            })
        };
        let grid = |t: &TableTrack| t.grid_was.as_deref().filter(|w| !w.rejected).cloned();
        was(self) == was(other) && grid(self) == grid(other)
    }

    pub fn is_none(&self) -> bool {
        *self == TableTrack::default()
    }

    pub fn open(&self) -> bool {
        self.was.as_ref().is_some_and(|w| !w.rejected)
            || self.grid_was.as_ref().is_some_and(|w| !w.rejected)
    }
}

/// What a section's properties were before a tracked change of them
/// (`w:sectPrChange`): the page setup and the rest of what the model holds.
/// Headers and footers are not in it (the old `w:sectPr` does not name them).
#[derive(Clone, Debug, PartialEq)]
pub struct SectionWas {
    pub change: Arc<Change>,
    pub page: (Twips, Twips),
    pub margins: Margins,
    pub columns: Columns,
    pub start: SectionStart,
    pub title_page: bool,
    pub page_number_start: Option<u32>,
    pub page_number_format: NumberFormat,
    pub grid: Option<DocGrid>,
    pub vertical_align: CellAlign,
    pub vertical_text: bool,
    pub direction: crate::TextDir,
    pub footnote_format: Option<NumberFormat>,
    pub endnote_format: Option<NumberFormat>,
    pub page_borders: Option<crate::PageBorders>,
    pub rejected: bool,
}

impl SectionWas {
    /// What `section` has now, recorded as the old values of a change by
    /// `change`.
    pub fn of(section: &crate::Section, change: Arc<Change>) -> Self {
        Self {
            change,
            page: section.page,
            margins: section.margins,
            columns: section.columns.clone(),
            start: section.start,
            title_page: section.title_page,
            page_number_start: section.page_number_start,
            page_number_format: section.page_number_format.clone(),
            grid: section.grid,
            vertical_align: section.vertical_align,
            vertical_text: section.vertical_text,
            direction: section.direction,
            footnote_format: section.footnote_format.clone(),
            endnote_format: section.endnote_format.clone(),
            page_borders: section.page_borders.clone(),
            rejected: false,
        }
    }

    /// The same values as `section` has.
    pub fn same_as(&self, section: &crate::Section) -> bool {
        self.page == section.page
            && self.margins == section.margins
            && self.columns == section.columns
            && self.start == section.start
            && self.title_page == section.title_page
            && self.page_number_start == section.page_number_start
            && self.page_number_format == section.page_number_format
            && self.grid == section.grid
            && self.vertical_align == section.vertical_align
            && self.vertical_text == section.vertical_text
            && self.direction == section.direction
            && self.footnote_format == section.footnote_format
            && self.endnote_format == section.endnote_format
            && self.page_borders == section.page_borders
    }

    /// Put the old values into `section`.
    pub fn restore(&self, section: &mut crate::Section) {
        section.page = self.page;
        section.margins = self.margins;
        section.columns = self.columns.clone();
        section.start = self.start;
        section.title_page = self.title_page;
        section.page_number_start = self.page_number_start;
        section.page_number_format = self.page_number_format.clone();
        section.grid = self.grid;
        section.vertical_align = self.vertical_align;
        section.vertical_text = self.vertical_text;
        section.direction = self.direction;
        section.footnote_format = self.footnote_format.clone();
        section.endnote_format = self.endnote_format.clone();
        section.page_borders = self.page_borders.clone();
    }
}

// ---------------------------------------------------------------------------
// Listing
// ---------------------------------------------------------------------------

use crate::track::{ChangeInfo, ChangeKind};
use crate::{Block, Cell, Document, Path, Pos, Row, StoryId, Table, paragraphs_of};

/// The open changes of a table's own properties and grid.
pub fn table_changes_of(table: &Table) -> Vec<&Arc<Change>> {
    let mut out = Vec::new();
    if let Some(w) = table.track.was.as_ref().filter(|w| !w.rejected) {
        out.push(&w.change);
    }
    // The grid of a split of cells is part of that change.
    if let Some(w) = table.track.grid_was.as_ref().filter(|w| !w.rejected)
        && !table
            .rows
            .iter()
            .any(|r| open_shape(r).is_some_and(|s| s.change.id == w.change.id))
    {
        out.push(&w.change);
    }
    out
}

/// The open changes of a row's properties (not the row's insertion and
/// deletion).
pub fn row_changes_of(row: &Row) -> Vec<&Arc<Change>> {
    let mut out = Vec::new();
    if let Some(w) = row.track.was.as_ref().filter(|w| !w.rejected) {
        out.push(&w.change);
    }
    if let Some(w) = row.track.ex_was.as_ref().filter(|w| !w.rejected) {
        out.push(&w.change);
    }
    out
}

/// The open changes of a cell.
pub fn cell_changes_of(cell: &Cell) -> Vec<&Arc<Change>> {
    cell.track.open().into_iter().map(|(_, c)| c).collect()
}

/// Every table of the blocks, outer ones first, with its path (the blocks
/// are the story's own).
pub(crate) fn walk_tables<'a>(
    story: StoryId,
    blocks: &'a [Block],
    prefix: &mut Vec<u32>,
    visit: &mut dyn FnMut(&Path, &'a Table),
) {
    for (i, block) in blocks.iter().enumerate() {
        prefix.push(i as u32);
        if let Block::Table(table) = block {
            visit(
                &Path {
                    story,
                    steps: prefix.clone(),
                },
                table,
            );
            for (r, row) in table.rows.iter().enumerate() {
                for (c, cell) in row.cells.iter().enumerate() {
                    prefix.extend([r as u32, c as u32]);
                    walk_tables(story, &cell.blocks, prefix, visit);
                    prefix.truncate(prefix.len() - 2);
                }
            }
        }
        prefix.pop();
    }
}

/// The first place in a cell: the start of its first paragraph.
pub fn cell_first_pos(table: &Path, row: usize, cell: usize, c: &Cell) -> Option<Pos> {
    let (inner, _) = paragraphs_of(&c.blocks).into_iter().next()?;
    let mut steps = table.steps.clone();
    steps.extend([row as u32, cell as u32]);
    steps.extend(inner.steps);
    Some(Pos::new(table.with_steps(steps), 0))
}

/// The first place of a row (its first cell with a paragraph).
pub fn row_first_pos(table: &Path, index: usize, row: &Row) -> Option<Pos> {
    row.cells
        .iter()
        .enumerate()
        .find_map(|(c, cell)| cell_first_pos(table, index, c, cell))
}

fn row_has(row: &Row, test: &dyn Fn(&crate::Paragraph) -> bool) -> bool {
    row.cells
        .iter()
        .any(|cell| paragraphs_of(&cell.blocks).iter().any(|(_, p)| test(p)))
}

fn text_has(p: &crate::Paragraph, deleted: bool) -> bool {
    use crate::track::Annotation;
    p.runs.iter().any(|run| match &run.annotation {
        Some(Annotation::Inserted(_)) => !deleted,
        Some(Annotation::Deleted(_)) => deleted,
        _ => false,
    })
}

/// A row that is tracked as inserted (`false`) or deleted (`true`) and whose
/// paragraphs say nothing of it themselves: it is listed on its own.
pub fn row_stands_alone(row: &Row, deleted: bool) -> bool {
    let tracked = if deleted {
        row.deleted.is_some()
    } else {
        row.inserted.is_some()
    };
    tracked
        && !row_has(row, &|p| {
            let mark = if deleted {
                p.changes.deleted_mark.is_some()
            } else {
                p.changes.inserted_mark.is_some()
            };
            mark || text_has(p, deleted)
        })
}

/// Add the entries of the tables and sections of `story`. Whether there
/// were any.
pub(crate) fn table_changes(doc: &Document, story: StoryId, out: &mut Vec<ChangeInfo>) -> bool {
    let before = out.len();
    let entry = |kind, at: Pos, change: &Arc<Change>| ChangeInfo {
        kind,
        end: at.clone(),
        start: at,
        author: Some(change.author.clone()),
        date: change.date.clone(),
    };
    let mut hidden: Vec<(Path, Arc<str>, Option<Arc<str>>)> = Vec::new();
    // Marks of paragraphs that were cut for a table made here.
    let mut hidden_marks: Vec<(Path, Arc<str>, Option<Arc<str>>)> = Vec::new();
    if let Some(blocks) = doc.story_blocks(story) {
        walk_tables(story, blocks, &mut Vec::new(), &mut |path, table| {
            let first = table
                .rows
                .iter()
                .enumerate()
                .find_map(|(r, row)| row_first_pos(path, r, row));
            if let Some(first) = &first {
                for change in table_changes_of(table) {
                    out.push(entry(ChangeKind::TableFormatting, first.clone(), change));
                }
            }
            // A table that is all insertion is one change; so is one that
            // is all deletion.
            let whole = whole_inserted(table);
            let whole_gone = whole_deleted(table);
            if let (Some(change), Some(first)) = (&whole_gone, &first) {
                out.push(entry(ChangeKind::TableDeleted, first.clone(), change));
                for (r, row) in table.rows.iter().enumerate() {
                    for (c, cell) in row.cells.iter().enumerate() {
                        for (inner, _) in paragraphs_of(&cell.blocks) {
                            let mut steps = path.steps.clone();
                            steps.extend([r as u32, c as u32]);
                            steps.extend(inner.steps);
                            hidden.push((
                                path.with_steps(steps),
                                change.author.clone(),
                                change.date.clone(),
                            ));
                        }
                    }
                }
            }
            if let Some(change) = &whole {
                if let Some(first) = &first {
                    out.push(entry(ChangeKind::TableInserted, first.clone(), change));
                }
                for (r, row) in table.rows.iter().enumerate() {
                    for (c, cell) in row.cells.iter().enumerate() {
                        for (inner, _) in paragraphs_of(&cell.blocks) {
                            let mut steps = path.steps.clone();
                            steps.extend([r as u32, c as u32]);
                            steps.extend(inner.steps);
                            hidden.push((
                                path.with_steps(steps),
                                change.author.clone(),
                                change.date.clone(),
                            ));
                        }
                    }
                }
                // The paragraph the table cut keeps its mark in this change.
                if let Some(&last) = path.steps.last()
                    && last > 0
                {
                    let mut steps = path.steps.clone();
                    *steps.last_mut().expect("a path has steps") = last - 1;
                    let before = path.with_steps(steps);
                    if doc
                        .paragraph(&before)
                        .and_then(|p| p.changes.inserted_mark.as_ref())
                        .is_some_and(|c| c.id == change.id)
                    {
                        hidden_marks.push((before, change.author.clone(), change.date.clone()));
                    }
                }
            }
            // The cells of one column operation are listed once, at the first.
            let followers: Vec<(CellChangeKind, usize, usize)> = cell_groups(table)
                .iter()
                .flat_map(|g| g.cells.iter().skip(1).map(|(r, c)| (g.kind, *r, *c)))
                .collect();
            // The text inside such a cell is part of the same operation.
            for group in cell_groups(table) {
                for (r, c) in &group.cells {
                    let cell = &table.rows[*r].cells[*c];
                    let change = match group.kind {
                        CellChangeKind::Inserted => &cell.track.inserted,
                        _ => &cell.track.deleted,
                    };
                    let Some(change) = change else { continue };
                    for (inner, _) in paragraphs_of(&cell.blocks) {
                        let mut steps = path.steps.clone();
                        steps.extend([*r as u32, *c as u32]);
                        steps.extend(inner.steps);
                        hidden.push((
                            path.with_steps(steps),
                            change.author.clone(),
                            change.date.clone(),
                        ));
                    }
                }
            }
            for group in shape_groups(table) {
                let first = group.rows[0];
                if let Some(at) = row_first_pos(path, first, &table.rows[first])
                    && let Some(shape) = open_shape(&table.rows[first])
                {
                    let kind = if group.merged {
                        ChangeKind::CellsMerged
                    } else {
                        ChangeKind::CellsSplit
                    };
                    out.push(entry(kind, at, &shape.change));
                }
            }
            for (r, row) in table.rows.iter().enumerate() {
                let Some(at) = row_first_pos(path, r, row) else {
                    continue;
                };
                for change in row_changes_of(row) {
                    out.push(entry(ChangeKind::RowFormatting, at.clone(), change));
                }
                for (deleted, kind) in [
                    (false, ChangeKind::RowInserted),
                    (true, ChangeKind::RowDeleted),
                ] {
                    let change = if deleted { &row.deleted } else { &row.inserted };
                    if let Some(change) = change
                        && (if deleted {
                            whole_gone.is_none()
                        } else {
                            whole.is_none()
                        })
                        && row_stands_alone(row, deleted)
                    {
                        out.push(entry(kind, at.clone(), change));
                    }
                }
                for (c, cell) in row.cells.iter().enumerate() {
                    let Some(at) = cell_first_pos(path, r, c, cell) else {
                        continue;
                    };
                    for (kind, change) in cell.track.open() {
                        if followers.contains(&(kind, r, c)) {
                            continue;
                        }
                        let kind = match kind {
                            CellChangeKind::Inserted => ChangeKind::CellInserted,
                            CellChangeKind::Deleted => ChangeKind::CellDeleted,
                            CellChangeKind::Merged => ChangeKind::CellMerged,
                            CellChangeKind::Properties => ChangeKind::CellFormatting,
                        };
                        out.push(entry(kind, at.clone(), change));
                    }
                }
            }
        });
    }
    if story == StoryId::Body {
        // A break made here: the record of the section after it goes with
        // the inserted mark of the break, one change.
        let made: Vec<i64> = doc
            .paragraphs_in(StoryId::Body)
            .iter()
            .filter(|(_, p)| p.section.is_some())
            .filter_map(|(_, p)| p.changes.inserted_mark.as_ref().map(|c| c.id))
            .collect();
        for (path, p) in doc.paragraphs_in(StoryId::Body) {
            if let Some(was) = p
                .section
                .as_ref()
                .and_then(|s| s.was.as_ref())
                .filter(|w| !w.rejected && !made.contains(&w.change.id))
            {
                out.push(section_entry(&path, p.len(), &was.change));
            }
        }
        if let Some(was) = doc
            .last_section
            .was
            .as_ref()
            .filter(|w| !w.rejected && !made.contains(&w.change.id))
            && let Some((path, p)) = doc.paragraphs_in(StoryId::Body).into_iter().next_back()
        {
            out.push(section_entry(&path, p.len(), &was.change));
        }
    }
    let added = out.len() > before;
    if !hidden_marks.is_empty() {
        out.retain(|e| {
            !(e.kind == ChangeKind::MarkInserted
                && hidden_marks.iter().any(|(p, author, date)| {
                    e.start.path == *p && e.author.as_ref() == Some(author) && e.date == *date
                }))
        });
    }
    if !hidden.is_empty() {
        out.retain(|e| {
            let text = matches!(
                e.kind,
                ChangeKind::Inserted
                    | ChangeKind::Deleted
                    | ChangeKind::MarkInserted
                    | ChangeKind::MarkDeleted
            );
            !(text
                && hidden.iter().any(|(p, author, date)| {
                    e.start.path == *p && e.author.as_ref() == Some(author) && e.date == *date
                }))
        });
    }
    added
}

fn section_entry(path: &Path, len: usize, change: &Arc<Change>) -> ChangeInfo {
    ChangeInfo {
        kind: ChangeKind::SectionFormatting,
        start: Pos::new(path.clone(), 0),
        end: Pos::new(path.clone(), len),
        author: Some(change.author.clone()),
        date: change.date.clone(),
    }
}

/// Some table, row, cell or section has a tracked change of its own.
pub(crate) fn has_table_changes(doc: &Document) -> bool {
    if doc.last_section.was.as_ref().is_some_and(|w| !w.rejected) {
        return true;
    }
    if doc.body.blocks.iter().any(|b| match b {
        Block::Paragraph(p) => p
            .section
            .as_ref()
            .and_then(|s| s.was.as_ref())
            .is_some_and(|w| !w.rejected),
        Block::Table(_) => false,
    }) {
        return true;
    }
    let mut found = false;
    for story in crate::track::story_ids(doc) {
        if let Some(blocks) = doc.story_blocks(story) {
            walk_tables(story, blocks, &mut Vec::new(), &mut |_, table| {
                found |= table.track.open()
                    || table.rows.iter().any(|row| {
                        row.inserted.is_some()
                            || row.deleted.is_some()
                            || row.track.open()
                            || row.cells.iter().any(|cell| !cell.track.open().is_empty())
                    });
            });
        }
        if found {
            return true;
        }
    }
    false
}

/// The highest change id of the records of tables and sections (0 when
/// there are none).
pub fn max_change_id(doc: &Document) -> i64 {
    let mut max = 0;
    let mut see = |c: &Change| max = max.max(c.id);
    for story in crate::track::story_ids(doc) {
        if let Some(blocks) = doc.story_blocks(story) {
            walk_tables(story, blocks, &mut Vec::new(), &mut |_, table| {
                for change in [
                    table.track.was.as_ref().map(|w| &w.change),
                    table.track.grid_was.as_ref().map(|w| &w.change),
                ]
                .into_iter()
                .flatten()
                {
                    see(change);
                }
                for row in &table.rows {
                    for change in [&row.inserted, &row.deleted].into_iter().flatten() {
                        see(change);
                    }
                    for change in [
                        row.track.was.as_ref().map(|w| &w.change),
                        row.track.ex_was.as_ref().map(|w| &w.change),
                        row.track.shape.as_ref().map(|w| &w.change),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        see(change);
                    }
                    for cell in &row.cells {
                        let t = &cell.track;
                        for change in [
                            t.inserted.as_ref(),
                            t.deleted.as_ref(),
                            t.merged.as_ref().map(|m| &m.change),
                            t.was.as_ref().map(|w| &w.change),
                        ]
                        .into_iter()
                        .flatten()
                        {
                            see(change);
                        }
                    }
                }
            });
        }
    }
    for (_, p) in doc.paragraphs_in(StoryId::Body) {
        if let Some(was) = p.section.as_ref().and_then(|s| s.was.as_ref()) {
            see(&was.change);
        }
    }
    if let Some(was) = &doc.last_section.was {
        see(&was.change);
    }
    max
}

// ---------------------------------------------------------------------------
// Cells of one column operation
// ---------------------------------------------------------------------------

/// The cells of one tracked column operation: inserted (or deleted) cells in
/// adjacent rows, in the same grid column (same start and same span), by the
/// same author at the same date. The model keeps one record for each cell
/// because the file has one element for each; to the user they are one change.
#[derive(Clone, Debug, PartialEq)]
pub struct CellGroup {
    /// `CellChangeKind::Inserted` or `CellChangeKind::Deleted`.
    pub kind: CellChangeKind,
    /// The grid column the cells start in, and how many columns they cover.
    pub column: usize,
    pub span: usize,
    /// `(row, cell)` of every member, the rows ascending and adjacent.
    pub cells: Vec<(usize, usize)>,
}

/// The groups of inserted and deleted cells of a table, in the order of their
/// first cell. A cell no neighbour in the rows above or below joins is a group
/// of one.
pub fn cell_groups(table: &Table) -> Vec<CellGroup> {
    struct Open {
        key: (CellChangeKind, usize, usize, Arc<str>, Option<Arc<str>>),
        last_row: usize,
        group: CellGroup,
    }
    let mut groups: Vec<Open> = Vec::new();
    for (r, row) in table.rows.iter().enumerate() {
        let mut column = row.grid_before as usize;
        for (c, cell) in row.cells.iter().enumerate() {
            let at = column;
            let span = cell.span.max(1) as usize;
            column += span;
            for (kind, change) in [
                (CellChangeKind::Inserted, &cell.track.inserted),
                (CellChangeKind::Deleted, &cell.track.deleted),
            ] {
                let Some(change) = change else { continue };
                let key = (kind, at, span, change.author.clone(), change.date.clone());
                match groups
                    .iter_mut()
                    .rev()
                    .find(|g| g.key == key && r > 0 && g.last_row == r - 1)
                {
                    Some(open) => {
                        open.last_row = r;
                        open.group.cells.push((r, c));
                    }
                    None => groups.push(Open {
                        key,
                        last_row: r,
                        group: CellGroup {
                            kind,
                            column: at,
                            span,
                            cells: vec![(r, c)],
                        },
                    }),
                }
            }
        }
    }
    groups.into_iter().map(|g| g.group).collect()
}

/// The inserted or deleted cell (the whole column operation it belongs to,
/// listed as [`table_changes`] lists it) that holds both places, when they are
/// in the same cell. Of nested tables the innermost cell that is tracked wins.
pub fn cell_change_at(doc: &Document, from: &Pos, to: &Pos) -> Option<ChangeInfo> {
    if from.path.story != to.path.story {
        return None;
    }
    let story = from.path.story;
    let blocks = doc.story_blocks(story)?;
    let mut found: Option<(usize, ChangeInfo)> = None;
    walk_tables(story, blocks, &mut Vec::new(), &mut |path, table| {
        let n = path.steps.len();
        let inside = |pos: &Pos| pos.path.steps.len() >= n + 2 && pos.path.steps[..n] == path.steps;
        if !inside(from) || !inside(to) {
            return;
        }
        let (r, c) = (from.path.steps[n] as usize, from.path.steps[n + 1] as usize);
        // A table made here, or a merge or split of cells, is one change
        // wherever in it the places are (a merge: in the rows it touched).
        let own = |kind: ChangeKind, at: Option<Pos>, change: &Arc<Change>| {
            at.map(|at| ChangeInfo {
                kind,
                end: at.clone(),
                start: at,
                author: Some(change.author.clone()),
                date: change.date.clone(),
            })
        };
        let table_level = if let Some((kind, change)) = whole_inserted(table)
            .map(|c| (ChangeKind::TableInserted, c))
            .or_else(|| whole_deleted(table).map(|c| (ChangeKind::TableDeleted, c)))
        {
            let first = table
                .rows
                .iter()
                .enumerate()
                .find_map(|(i, row)| row_first_pos(path, i, row));
            own(kind, first, &change)
        } else {
            let in_rows = |pos: &Pos| pos.path.steps[n] as usize;
            shape_groups(table)
                .into_iter()
                .find(|g| g.rows.contains(&in_rows(from)) && g.rows.contains(&in_rows(to)))
                .and_then(|g| {
                    let first = g.rows[0];
                    let shape = open_shape(&table.rows[first])?;
                    let kind = if g.merged {
                        ChangeKind::CellsMerged
                    } else {
                        ChangeKind::CellsSplit
                    };
                    own(
                        kind,
                        row_first_pos(path, first, &table.rows[first]),
                        &shape.change,
                    )
                })
        };
        if let Some(info) = table_level {
            if found.as_ref().is_none_or(|(depth, _)| n >= *depth) {
                found = Some((n, info));
            }
            return;
        }
        if (to.path.steps[n] as usize, to.path.steps[n + 1] as usize) != (r, c) {
            return;
        }
        let Some(cell) = table.rows.get(r).and_then(|row| row.cells.get(c)) else {
            return;
        };
        if cell.track.inserted.is_none() && cell.track.deleted.is_none() {
            return;
        }
        // Inserted first when a cell has both (rejecting takes the cell away).
        let wanted = if cell.track.inserted.is_some() {
            CellChangeKind::Inserted
        } else {
            CellChangeKind::Deleted
        };
        let Some(group) = cell_groups(table)
            .into_iter()
            .find(|g| g.kind == wanted && g.cells.contains(&(r, c)))
        else {
            return;
        };
        let (fr, fc) = group.cells[0];
        let Some(first) = table
            .rows
            .get(fr)
            .and_then(|row| row.cells.get(fc))
            .and_then(|cell| cell_first_pos(path, fr, fc, cell))
        else {
            return;
        };
        let change = if wanted == CellChangeKind::Inserted {
            &cell.track.inserted
        } else {
            &cell.track.deleted
        };
        let Some(change) = change else { return };
        let info = ChangeInfo {
            kind: match wanted {
                CellChangeKind::Inserted => ChangeKind::CellInserted,
                _ => ChangeKind::CellDeleted,
            },
            end: first.clone(),
            start: first,
            author: Some(change.author.clone()),
            date: change.date.clone(),
        };
        // Outer tables come first: a later (inner) hit replaces it.
        if found.as_ref().is_none_or(|(depth, _)| n >= *depth) {
            found = Some((n, info));
        }
    });
    found.map(|(_, info)| info)
}

// ---------------------------------------------------------------------------
// Merged and split cells
// ---------------------------------------------------------------------------

/// The rows of one tracked merge or split of cells: adjacent rows with an
/// open [`RowShape`] by the same author at the same date. To the user they
/// are one change.
#[derive(Clone, Debug, PartialEq)]
pub struct ShapeGroup {
    /// The rows, ascending and adjacent.
    pub rows: Vec<usize>,
    /// Cells were merged (otherwise split).
    pub merged: bool,
}

fn open_shape(row: &Row) -> Option<&RowShape> {
    row.track.shape.as_deref().filter(|s| !s.rejected)
}

/// How many cells are vertically merged.
fn merged_count(cells: &[Cell]) -> usize {
    cells.iter().filter(|c| c.merge != VMerge::None).count()
}

/// The groups of rows with a merge or a split of cells, in order.
pub fn shape_groups(table: &Table) -> Vec<ShapeGroup> {
    let mut out: Vec<(ShapeGroup, Arc<Change>, usize, usize, usize, usize)> = Vec::new();
    for (r, row) in table.rows.iter().enumerate() {
        let Some(shape) = open_shape(row) else {
            continue;
        };
        let counts = (
            shape.cells.len(),
            row.cells.len(),
            merged_count(&shape.cells),
            merged_count(&row.cells),
        );
        match out.last_mut() {
            Some((group, change, a, b, c, d))
                if group.rows.last() == Some(&(r.wrapping_sub(1)))
                    && change.author == shape.change.author
                    && change.date == shape.change.date =>
            {
                group.rows.push(r);
                *a += counts.0;
                *b += counts.1;
                *c += counts.2;
                *d += counts.3;
            }
            _ => out.push((
                ShapeGroup {
                    rows: vec![r],
                    merged: false,
                },
                shape.change.clone(),
                counts.0,
                counts.1,
                counts.2,
                counts.3,
            )),
        }
    }
    out.into_iter()
        .map(|(mut group, _, old, now, old_v, now_v)| {
            group.merged = old > now || (old == now && now_v > old_v);
            group
        })
        .collect()
}

/// The group of rows with a merge or split that holds row `r`.
pub fn shape_group_of(table: &Table, r: usize) -> Option<ShapeGroup> {
    shape_groups(table)
        .into_iter()
        .find(|g| g.rows.contains(&r))
}

/// The change of a table whose rows are all inserted by one author at one
/// date and none of them deleted: such a table is one change to the user (a
/// table made while tracking), not one per row.
pub fn whole_inserted(table: &Table) -> Option<Arc<Change>> {
    let first = table.rows.first()?.inserted.as_ref()?;
    table
        .rows
        .iter()
        .all(|row| {
            row.deleted.is_none()
                && row
                    .inserted
                    .as_ref()
                    .is_some_and(|c| c.author == first.author && c.date == first.date)
        })
        .then(|| first.clone())
}

/// The change of a table whose rows are all deleted by one author at one
/// date: such a table is one change to the user (a table deleted while
/// tracking), not one per row.
pub fn whole_deleted(table: &Table) -> Option<Arc<Change>> {
    let first = table.rows.first()?.deleted.as_ref()?;
    table
        .rows
        .iter()
        .all(|row| {
            row.deleted
                .as_ref()
                .is_some_and(|c| c.author == first.author && c.date == first.date)
        })
        .then(|| first.clone())
}

/// `blocks` without the list labels the paragraphs in them were given: the
/// cells a merge or split record keeps are not in the document's numbering,
/// so their labels say nothing and are not compared.
pub(crate) fn unlabelled(blocks: &[Block]) -> Vec<Block> {
    blocks
        .iter()
        .map(|block| match block {
            Block::Paragraph(p) if p.label.is_some() => {
                let mut p = p.clone();
                Arc::make_mut(&mut p).label = None;
                Block::Paragraph(p)
            }
            Block::Table(t) => {
                let mut t = t.clone();
                for row in &mut Arc::make_mut(&mut t).rows {
                    for cell in &mut row.cells {
                        cell.blocks = unlabelled(&cell.blocks);
                    }
                }
                Block::Table(t)
            }
            other => other.clone(),
        })
        .collect()
}
