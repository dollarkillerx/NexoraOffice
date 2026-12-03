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

#[derive(Clone, Debug, PartialEq, Default)]
pub struct RowTrack {
    pub was: Option<Arc<RowWas>>,
    pub ex_was: Option<Arc<RowExWas>>,
}

impl RowTrack {
    /// The same open changes (rejected records are no changes).
    pub fn same_open(&self, other: &RowTrack) -> bool {
        let was = |t: &RowTrack| t.was.as_deref().filter(|w| !w.rejected).cloned();
        let ex = |t: &RowTrack| t.ex_was.as_deref().filter(|w| !w.rejected).cloned();
        was(self) == was(other) && ex(self) == ex(other)
    }

    pub fn is_none(&self) -> bool {
        *self == RowTrack::default()
    }

    pub fn open(&self) -> bool {
        self.was.as_ref().is_some_and(|w| !w.rejected)
            || self.ex_was.as_ref().is_some_and(|w| !w.rejected)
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
    pub footnote_format: Option<NumberFormat>,
    pub endnote_format: Option<NumberFormat>,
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
            footnote_format: section.footnote_format.clone(),
            endnote_format: section.endnote_format.clone(),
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
            && self.footnote_format == section.footnote_format
            && self.endnote_format == section.endnote_format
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
        section.footnote_format = self.footnote_format.clone();
        section.endnote_format = self.endnote_format.clone();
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
    if let Some(w) = table.track.grid_was.as_ref().filter(|w| !w.rejected) {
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
        for (path, p) in doc.paragraphs_in(StoryId::Body) {
            if let Some(was) = p
                .section
                .as_ref()
                .and_then(|s| s.was.as_ref())
                .filter(|w| !w.rejected)
            {
                out.push(section_entry(&path, p.len(), &was.change));
            }
        }
        if let Some(was) = doc.last_section.was.as_ref().filter(|w| !w.rejected)
            && let Some((path, p)) = doc.paragraphs_in(StoryId::Body).into_iter().next_back()
        {
            out.push(section_entry(&path, p.len(), &was.change));
        }
    }
    out.len() > before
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
