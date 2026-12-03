//! Tracked changes and comments.
//!
//! **What is kept.** A document read from a file knows which of its text was
//! inserted or deleted with change tracking on, by whom and when, and which
//! text its comments are about. With [`crate::Settings::track_changes`] on,
//! the editing functions of [`crate::edit::record`] record what the user
//! types and deletes in the same representation; the ordinary functions of
//! [`crate::edit`] never do, they only keep what is there coherent.
//!
//! **How it is represented.** Everything hangs off [`Run::annotation`], so
//! that code that does not care about changes sees the same runs as before:
//!
//! - Text inside an insertion (`w:ins`, and the destination of a move) is
//!   ordinary text, in the paragraph's text, with
//!   [`Annotation::Inserted`].
//! - A deletion (`w:del`, and the source of a move) is one zero-width
//!   [`Inline::Marker`] run with [`Annotation::Deleted`], which holds the
//!   removed text as runs of its own. That text is not part of the
//!   paragraph's text: offsets, find, counting and plain text see the
//!   document as if every change was accepted. Layout shows it by
//!   translating between the two, as it does for a page number.
//! - The two ends of a comment's range and the run that refers to the comment
//!   are markers with [`Annotation::CommentStart`], [`Annotation::CommentEnd`]
//!   and [`Annotation::CommentReference`]. Markers are never removed by
//!   edits, so a comment keeps its place with its text; when all the text of
//!   a range is deleted the two ends are next to each other and the comment
//!   stays where the text was.
//! - A paragraph's own changes (its mark inserted or deleted, formatting
//!   changed) are [`Paragraph::changes`].
//!
//! - Bookmarks and fields are markers too: [`Annotation::BookmarkStart`] and
//!   [`Annotation::BookmarkEnd`], and for fields [`Annotation::FieldBegin`],
//!   [`Annotation::FieldCode`], [`Annotation::FieldSeparate`] and
//!   [`Annotation::FieldEnd`] (see [`crate::edit::bookmark`] and
//!   [`crate::edit::toc`]). Their bytes are kept as they were read.
//!
//! Comments themselves (author, initials, date, text) are
//! [`Document::comments`]; see [`crate::edit::add_comment`].

use std::collections::HashMap;
use std::sync::Arc;

use crate::{Block, Document, Inline, ParaProps, Paragraph, Path, Pos, Run, RunLook, StoryId};

/// Who made a tracked change, and when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// The file's `w:id`.
    pub id: i64,
    pub author: Arc<str>,
    /// As the file has it (`2024-05-01T09:30:00Z`), if it has a date.
    pub date: Option<Arc<str>>,
    /// Part of a move (`w:moveFrom`, `w:moveTo`) rather than a plain
    /// insertion or deletion.
    pub moved: bool,
}

/// A deletion: the text that was taken out, to show and to bring back.
#[derive(Clone, Debug, PartialEq)]
pub struct Deleted {
    pub change: Change,
    /// What was deleted: text, tabs and line breaks, in order. Pictures and
    /// other things that cannot be shown are not here (the file's own bytes
    /// keep them).
    pub runs: Vec<Run>,
    /// The base look of the paragraph the runs' looks are relative to (what
    /// they had of it follows the paragraph when its style changes, and a
    /// deletion can move to another paragraph).
    pub base: RunLook,
    /// The deleted text was somebody's tracked insertion (`w:del` inside
    /// `w:ins`). Rejecting the deletion brings it back as that insertion;
    /// rejecting everything makes it go.
    pub inside: Option<Arc<Change>>,
}

impl Deleted {
    /// The deleted runs as they look in a paragraph whose base look is `base`.
    pub fn shown(&self, base: &RunLook) -> Vec<Run> {
        let mut runs = self.runs.clone();
        if self.base != *base {
            for run in &mut runs {
                crate::edit::rebase_look(&mut run.look, &self.base, base);
            }
        }
        runs
    }

    /// The same change and the same text, whatever the looks.
    pub fn same_text(&self, other: &Deleted) -> bool {
        self.change == other.change
            && self.runs.len() == other.runs.len()
            && self
                .runs
                .iter()
                .zip(&other.runs)
                .all(|(a, b)| a.text == b.text && crate::edit::same_kind(&a.kind, &b.kind))
    }
}

/// What a run is besides plain text.
#[derive(Clone, Debug, PartialEq)]
pub enum Annotation {
    /// The run is inside a tracked insertion.
    Inserted(Arc<Change>),
    /// A marker standing for a tracked deletion.
    Deleted(Arc<Deleted>),
    /// A marker: where the text of the comment with this id starts.
    CommentStart(i64),
    /// Where it ends.
    CommentEnd(i64),
    /// The mark in the text that refers to the comment.
    CommentReference(i64),
    /// A marker: where the bookmark `name` starts (`w:bookmarkStart`). The
    /// id pairs it with its end; see [`crate::edit::bookmark`].
    BookmarkStart { id: i64, name: Arc<str> },
    /// Where the bookmark with this id ends (`w:bookmarkEnd`).
    BookmarkEnd(i64),
    /// A marker: a field starts (`w:fldChar` of type `begin`).
    FieldBegin,
    /// Where the code of a field ends and its result starts (`separate`).
    FieldSeparate,
    /// Where a field ends (`end`).
    FieldEnd,
    /// A marker: the text of the code of a field, or a piece of it
    /// (`w:instrText`).
    FieldCode(Arc<str>),
}

impl Annotation {
    /// The tracked change this is, if it is one.
    pub fn change(&self) -> Option<&Change> {
        match self {
            Annotation::Inserted(change) => Some(change),
            Annotation::Deleted(deleted) => Some(&deleted.change),
            _ => None,
        }
    }
}

/// The tracked changes a paragraph carries itself.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ParaChanges {
    /// Its mark was inserted: rejecting the change joins it to the next
    /// paragraph.
    pub inserted_mark: Option<Arc<Change>>,
    /// Its mark was deleted: accepting the change joins it to the next one.
    pub deleted_mark: Option<Arc<Change>>,
    /// The formatting of the paragraph, its mark or one of its runs was
    /// changed (`w:pPrChange`, `w:rPrChange`). Only known as a fact.
    pub formatting: bool,
    /// What the formatting of the paragraph and its mark was before the
    /// change, when the file said (`w:pPrChange`, and `w:rPrChange` in the
    /// mark's properties); rejecting the change puts it back.
    pub was: Option<Arc<ParaWas>>,
}

/// The formatting a paragraph had before a tracked change of it.
#[derive(Clone, Debug, PartialEq)]
pub struct ParaWas {
    /// Its properties, final like [`Paragraph::props`].
    pub props: Option<ParaProps>,
    /// The look of its mark.
    pub mark: Option<RunLook>,
    /// Who changed the properties and when (`w:pPrChange`); `None` when the
    /// file gave no record of it.
    pub change: Option<Arc<Change>>,
    /// The same for the look of the mark (`w:rPrChange` in the mark's
    /// properties).
    pub mark_change: Option<Arc<Change>>,
}

/// The formatting a run had before a tracked change of it.
#[derive(Clone, Debug, PartialEq)]
pub struct RunWas {
    pub look: RunLook,
    pub style: Option<Arc<str>>,
    /// Who changed the formatting and when (`w:rPrChange`); `None` when the
    /// file gave no record of it.
    pub change: Option<Arc<Change>>,
}

/// Who the changes the editor records are by, and when: supplied by the
/// caller (the model reads neither the clock nor the user's name).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reviewer {
    pub author: Arc<str>,
    /// As the file format has dates (`2024-05-01T09:30:00Z`); changes are
    /// written without a date when there is none.
    pub date: Option<Arc<str>>,
}

impl Reviewer {
    pub fn new(author: &str, date: Option<&str>) -> Self {
        Self {
            author: Arc::from(author),
            date: date.map(Arc::from),
        }
    }
}

impl ParaChanges {
    pub fn is_none(&self) -> bool {
        *self == ParaChanges::default()
    }
}

/// A comment of `word/comments.xml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    /// What the markers in the text refer to.
    pub id: i64,
    pub author: String,
    pub initials: String,
    /// As the file has it, if it has one.
    pub date: Option<String>,
    /// The text of the comment, a string for each paragraph.
    pub paragraphs: Vec<String>,
    /// The comment in the file has something besides plain text (a picture,
    /// a table, a field, a link): rewriting its text would lose that, so it
    /// is not edited here.
    pub rich: bool,
}

/// What a comment is in its thread, kept beside [`Comment`] (in
/// [`Document::threads`]) for the comments that are replies or whose thread
/// is resolved; every other comment starts an unresolved thread of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    /// The comment's id.
    pub id: i64,
    /// For a reply: the id of the first comment of its thread (Word keeps
    /// every reply of a thread under the first comment, also a reply to a
    /// reply). `None` for the first comment.
    pub parent: Option<i64>,
    /// The thread is resolved (`w15:done` in `commentsExtended.xml`). Every
    /// comment of a resolved thread has it.
    pub resolved: bool,
}

impl Comment {
    /// All of the comment's text, paragraphs on lines of their own.
    pub fn text(&self) -> String {
        self.paragraphs.join("\n")
    }
}

/// What kind of change a [`ChangeInfo`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Inserted,
    /// Zero-width in the text: the deleted text is not in it.
    Deleted,
    /// The paragraph's mark was inserted.
    MarkInserted,
    /// The paragraph's mark was deleted.
    MarkDeleted,
    /// Formatting of the paragraph or something in it changed.
    Formatting,
    /// A table cell was inserted (`w:cellIns`); the entry is at the cell's
    /// first place.
    CellInserted,
    /// A table cell was deleted (`w:cellDel`).
    CellDeleted,
    /// Table cells were merged (`w:cellMerge`).
    CellMerged,
    /// The properties of a cell changed (`w:tcPrChange`).
    CellFormatting,
    /// The properties of a table row changed (`w:trPrChange`,
    /// `w:tblPrExChange`); at the row's first place.
    RowFormatting,
    /// A table row was inserted and only the row says so (its paragraphs
    /// have no change of their own); at the row's first place.
    RowInserted,
    /// The same for a deleted row.
    RowDeleted,
    /// The properties or the grid of a table changed (`w:tblPrChange`,
    /// `w:tblGridChange`); at the table's first place.
    TableFormatting,
    /// The properties of a section changed (`w:sectPrChange`); the entry
    /// covers the last paragraph of the section.
    SectionFormatting,
    /// Cells of a table were merged (horizontally, vertically or both); at
    /// the first cell of the first row it touches. The rows of one merge are
    /// one change.
    CellsMerged,
    /// A cell of a table was split into several.
    CellsSplit,
    /// A whole table was inserted (every row is an insertion by one author
    /// at one date); at the table's first place.
    TableInserted,
    /// A whole table was deleted (every row is a deletion by one author at
    /// one date); at the table's first place.
    TableDeleted,
}

/// A change in the text, for stepping through them and listing them.
#[derive(Clone, Debug, PartialEq)]
pub struct ChangeInfo {
    pub kind: ChangeKind,
    pub start: Pos,
    /// The same as `start` for a deletion; for a change of the paragraph's
    /// mark both are the end of the paragraph; for formatting the runs whose
    /// formatting changed (neighbours with the same change are one entry),
    /// or the paragraph's start and end for a change of the paragraph's own
    /// formatting.
    pub end: Pos,
    pub author: Option<Arc<str>>,
    pub date: Option<Arc<str>>,
}

/// Where a comment's text is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommentAnchor {
    pub id: i64,
    /// Both in the same story; equal for a comment on no text. When the two
    /// ends are in different paragraphs the range runs through every
    /// paragraph between.
    pub start: Pos,
    pub end: Pos,
}

/// The paragraph's offset at each of its runs: where run `i` starts.
fn starts(p: &Paragraph) -> impl Iterator<Item = (usize, &Run)> {
    let mut at = 0;
    p.runs.iter().map(move |run| {
        let start = at;
        at += run.text.len();
        (start, run)
    })
}

/// Every story of the document: the body, headers and footers, footnotes,
/// endnotes, then the text boxes.
pub fn story_ids(doc: &Document) -> Vec<StoryId> {
    doc.all_stories()
}

impl Document {
    /// Some text of the document is a tracked insertion or deletion, or some
    /// paragraph has a tracked change of its own.
    pub fn has_changes(&self) -> bool {
        crate::track_table::has_table_changes(self)
            || story_ids(self).into_iter().any(|story| {
                self.paragraphs_in(story).iter().any(|(_, p)| {
                    !p.changes.is_none()
                        || p.runs.iter().any(|run| {
                            matches!(
                                run.annotation,
                                Some(Annotation::Inserted(_) | Annotation::Deleted(_))
                            )
                        })
                })
            })
    }

    /// The comment with this id.
    pub fn comment(&self, id: i64) -> Option<&Comment> {
        self.comments.iter().find(|c| c.id == id).map(|c| &**c)
    }

    /// What the comment with this id is in its thread, if it is a reply or
    /// its thread is resolved.
    pub fn thread(&self, id: i64) -> Option<&Thread> {
        self.threads.iter().find(|t| t.id == id)
    }

    /// For a reply, the id of the first comment of its thread.
    pub fn comment_parent(&self, id: i64) -> Option<i64> {
        self.thread(id).and_then(|t| t.parent)
    }

    /// The comment's thread is resolved.
    pub fn comment_resolved(&self, id: i64) -> bool {
        self.thread(id).is_some_and(|t| t.resolved)
    }

    /// The first comment of the thread the comment is in (itself when it
    /// starts one).
    pub fn thread_root(&self, id: i64) -> i64 {
        self.comment_parent(id).unwrap_or(id)
    }

    /// The ids of the comments of the thread: the first comment, then the
    /// replies in the order of [`Document::comments`].
    pub fn thread_ids(&self, id: i64) -> Vec<i64> {
        let root = self.thread_root(id);
        let mut out = vec![root];
        out.extend(
            self.comments
                .iter()
                .map(|c| c.id)
                .filter(|c| *c != root && self.comment_parent(*c) == Some(root)),
        );
        out
    }

    /// The authors of the changes and comments, in the order they first
    /// appear (the body first, then headers, footers and notes, then
    /// authors of comments that are in no text). Layout gives each a colour
    /// by this order.
    pub fn authors(&self) -> Vec<Arc<str>> {
        let mut out: Vec<Arc<str>> = Vec::new();
        let mut add = |name: &Arc<str>| {
            if !out.contains(name) {
                out.push(name.clone());
            }
        };
        fn walk(doc: &Document, blocks: &[Block], add: &mut dyn FnMut(&Arc<str>)) {
            for block in blocks {
                match block {
                    Block::Paragraph(p) => {
                        if let Some(was) = p.section.as_ref().and_then(|s| s.was.as_ref()) {
                            add(&was.change.author);
                        }
                        let c = &p.changes;
                        let was = c.was.as_deref();
                        for change in [&c.inserted_mark, &c.deleted_mark]
                            .into_iter()
                            .chain(was.map(|w| &w.change))
                            .chain(was.map(|w| &w.mark_change))
                            .flatten()
                        {
                            add(&change.author);
                        }
                        for run in &p.runs {
                            if let Some(change) = run.was.as_ref().and_then(|w| w.change.as_ref()) {
                                add(&change.author);
                            }
                            match &run.annotation {
                                Some(Annotation::CommentStart(id)) => {
                                    if let Some(comment) = doc.comment(*id) {
                                        add(&Arc::from(comment.author.as_str()));
                                    }
                                }
                                Some(annotation) => {
                                    if let Some(change) = annotation.change() {
                                        add(&change.author);
                                    }
                                }
                                None => {}
                            }
                        }
                    }
                    Block::Table(t) => {
                        for change in crate::track_table::table_changes_of(t) {
                            add(&change.author);
                        }
                        for row in &t.rows {
                            for change in [&row.inserted, &row.deleted].into_iter().flatten() {
                                add(&change.author);
                            }
                            for change in crate::track_table::row_changes_of(row) {
                                add(&change.author);
                            }
                            if let Some(shape) = &row.track.shape {
                                add(&shape.change.author);
                            }
                            for cell in &row.cells {
                                for change in crate::track_table::cell_changes_of(cell) {
                                    add(&change.author);
                                }
                                walk(doc, &cell.blocks, add);
                            }
                        }
                    }
                }
            }
        }
        for story in story_ids(self) {
            if let Some(blocks) = self.story_blocks(story) {
                walk(self, blocks, &mut add);
            }
        }
        if let Some(was) = &self.last_section.was {
            add(&was.change.author);
        }
        for comment in &self.comments {
            add(&Arc::from(comment.author.as_str()));
        }
        out
    }

    /// Every tracked change in reading order, a change that continues over
    /// several runs as one entry. Stories after the body follow in the
    /// order of [`story_ids`].
    pub fn changes(&self) -> Vec<ChangeInfo> {
        let mut out = Vec::new();
        for story in story_ids(self) {
            let first = out.len();
            for (path, p) in self.paragraphs_in(story) {
                paragraph_changes(&path, p, &mut out);
            }
            if crate::track_table::table_changes(self, story, &mut out) {
                // Reading order: the entries of tables and sections go
                // where their places are (the sort is stable, and what
                // sorts equal stays after the entry of the table).
                out[first..].sort_by(|a, b| a.start.cmp(&b.start));
            }
        }
        out
    }

    /// Where each comment's text is. A comment with no range markers is
    /// where its reference is; one with neither is left out.
    pub fn comment_anchors(&self) -> Vec<CommentAnchor> {
        #[derive(Default)]
        struct Found {
            start: Option<Pos>,
            end: Option<Pos>,
            reference: Option<Pos>,
        }
        let mut found: Vec<(i64, Found)> = Vec::new();
        for story in story_ids(self) {
            for (path, p) in self.paragraphs_in(story) {
                for (at, run) in starts(p) {
                    let (id, which) = match run.annotation {
                        Some(Annotation::CommentStart(id)) => (id, 0),
                        Some(Annotation::CommentEnd(id)) => (id, 1),
                        Some(Annotation::CommentReference(id)) => (id, 2),
                        _ => continue,
                    };
                    let index = match found.iter().position(|(i, _)| *i == id) {
                        Some(index) => index,
                        None => {
                            found.push((id, Found::default()));
                            found.len() - 1
                        }
                    };
                    let slot = match which {
                        0 => &mut found[index].1.start,
                        1 => &mut found[index].1.end,
                        _ => &mut found[index].1.reference,
                    };
                    slot.get_or_insert_with(|| Pos::new(path.clone(), at));
                }
            }
        }
        let mut out = Vec::new();
        for (id, f) in found {
            let (start, end) = match (f.start, f.end, f.reference) {
                (Some(s), Some(e), _) if s.path.story == e.path.story && s <= e => (s, e),
                (Some(s), Some(e), _) if s.path.story == e.path.story => (e, s),
                (Some(s), _, _) => (s.clone(), s),
                (None, Some(e), _) => (e.clone(), e),
                (None, None, Some(r)) => (r.clone(), r),
                _ => continue,
            };
            out.push(CommentAnchor { id, start, end });
        }
        // Reading order: a note at the place of its reference in the body, a
        // text box at its anchor; what is in a note or a box follows the text
        // before the reference or anchor and comes before what follows it.
        let notes = self.note_reference_places();
        let mut keyed: Vec<(ReadingKey, CommentAnchor)> = out
            .into_iter()
            .map(|a| (self.reading_key(&a.start, &notes, 0), a))
            .collect();
        keyed.sort_by(|(ka, a), (kb, b)| {
            ka.cmp(kb).then(a.start.cmp(&b.start)).then(a.id.cmp(&b.id))
        });
        keyed.into_iter().map(|(_, a)| a).collect()
    }

    /// Where the first reference to each footnote (`false`) and endnote
    /// (`true`) is in the body.
    fn note_reference_places(&self) -> HashMap<(bool, i32), Pos> {
        let mut found: HashMap<(bool, i32), Pos> = HashMap::new();
        if self.footnotes.notes.is_empty() && self.endnotes.notes.is_empty() {
            return found;
        }
        for (path, p) in self.paragraphs_in(StoryId::Body) {
            for (at, run) in starts(p) {
                let key = match run.kind {
                    Inline::Footnote(id) => (false, id),
                    Inline::Endnote(id) => (true, id),
                    _ => continue,
                };
                found
                    .entry(key)
                    .or_insert_with(|| Pos::new(path.clone(), at));
            }
        }
        found
    }

    /// Where a place is in the reading order of the body: the place in the
    /// body it comes after (itself, or the reference of its note, or the
    /// anchor of its text box) and, inside a note or box, the places in
    /// those. A place that has no such place (a header, a note nothing
    /// refers to) comes after all the others.
    fn reading_key(&self, pos: &Pos, notes: &HashMap<(bool, i32), Pos>, depth: u8) -> ReadingKey {
        let last = || (1, pos.clone(), Vec::new());
        if depth > 8 {
            return last();
        }
        let host = match pos.path.story {
            StoryId::Body => return (0, pos.clone(), Vec::new()),
            StoryId::Marginal(_) => return last(),
            StoryId::Footnote(id) => notes.get(&(false, id)).cloned(),
            StoryId::Endnote(id) => notes.get(&(true, id)).cloned(),
            story @ StoryId::TextBox(_) => self
                .text_box_site(story)
                .map(|site| Pos::new(site.host, site.offset)),
        };
        let Some(host) = host else {
            return last();
        };
        let (group, at, mut chain) = self.reading_key(&host, notes, depth + 1);
        if group != 0 {
            return last();
        }
        chain.push(pos.clone());
        (0, at, chain)
    }
}

/// How a place sorts in reading order: 0 for places that are in the body or
/// follow from it, then the body place and the places inside notes and boxes
/// on the way; 1 for the rest.
type ReadingKey = (u8, Pos, Vec<Pos>);

fn paragraph_changes(path: &Path, p: &Paragraph, out: &mut Vec<ChangeInfo>) {
    let first = out.len();
    let end_of_paragraph = Pos::new(path.clone(), p.len());
    // The insertion being followed: its id, where it starts and ends, who.
    let mut open: Option<(i64, usize, usize, Arc<Change>)> = None;
    fn close(
        open: &mut Option<(i64, usize, usize, Arc<Change>)>,
        path: &Path,
        out: &mut Vec<ChangeInfo>,
    ) {
        if let Some((_, from, to, change)) = open.take() {
            out.push(ChangeInfo {
                kind: ChangeKind::Inserted,
                start: Pos::new(path.clone(), from),
                end: Pos::new(path.clone(), to),
                author: Some(change.author.clone()),
                date: change.date.clone(),
            });
        }
    }
    for (at, run) in starts(p) {
        match &run.annotation {
            Some(Annotation::Inserted(change)) if !run.text.is_empty() => {
                let end = at + run.text.len();
                match &mut open {
                    Some((id, _, to, _)) if *id == change.id => *to = end,
                    _ => {
                        close(&mut open, path, out);
                        open = Some((change.id, at, end, change.clone()));
                    }
                }
            }
            Some(Annotation::Deleted(deleted)) => {
                // A deletion inside an insertion does not end it.
                out.push(ChangeInfo {
                    kind: ChangeKind::Deleted,
                    start: Pos::new(path.clone(), at),
                    end: Pos::new(path.clone(), at),
                    author: Some(deleted.change.author.clone()),
                    date: deleted.change.date.clone(),
                });
            }
            // Zero-width things do not interrupt an insertion.
            _ if run.text.is_empty() => {}
            _ => close(&mut open, path, out),
        }
    }
    close(&mut open, path, out);
    for (kind, change) in [
        (ChangeKind::MarkInserted, &p.changes.inserted_mark),
        (ChangeKind::MarkDeleted, &p.changes.deleted_mark),
    ] {
        if let Some(change) = change {
            out.push(ChangeInfo {
                kind,
                start: end_of_paragraph.clone(),
                end: end_of_paragraph.clone(),
                author: Some(change.author.clone()),
                date: change.date.clone(),
            });
        }
    }
    // Formatting of the runs: neighbours with the same change are one entry,
    // covering those runs only.
    let run_level = p.runs.iter().any(|run| run.was.is_some());
    type Group = Option<(Option<i64>, usize, usize, Option<Arc<Change>>)>;
    let flush = |group: &mut Group, out: &mut Vec<ChangeInfo>| {
        if let Some((_, from, to, change)) = group.take() {
            out.push(ChangeInfo {
                kind: ChangeKind::Formatting,
                start: Pos::new(path.clone(), from),
                end: Pos::new(path.clone(), to),
                author: change.as_ref().map(|c| c.author.clone()),
                date: change.and_then(|c| c.date.clone()),
            });
        }
    };
    let mut group: Group = None;
    for (at, run) in starts(p) {
        if run.text.is_empty() {
            continue;
        }
        let end = at + run.text.len();
        match &run.was {
            Some(was) => {
                let key = was.change.as_ref().map(|c| c.id);
                match &mut group {
                    Some((id, _, to, _)) if *id == key => *to = end,
                    _ => {
                        flush(&mut group, out);
                        group = Some((key, at, end, was.change.clone()));
                    }
                }
            }
            None => flush(&mut group, out),
        }
    }
    flush(&mut group, out);
    // The paragraph's own formatting change (or the bare fact that
    // something was changed, when no run says what): the whole paragraph.
    if p.changes.formatting && (p.changes.was.is_some() || !run_level) {
        // Who, if the paragraph's own record says.
        let by = p
            .changes
            .was
            .as_ref()
            .and_then(|w| w.change.clone().or_else(|| w.mark_change.clone()));
        out.push(ChangeInfo {
            kind: ChangeKind::Formatting,
            start: Pos::new(path.clone(), 0),
            end: end_of_paragraph,
            author: by.as_ref().map(|c| c.author.clone()),
            date: by.and_then(|c| c.date.clone()),
        });
    }
    // Reading order within the paragraph.
    out[first..].sort_by(|a, b| a.start.cmp(&b.start));
}

/// The run is the place of a tracked deletion.
pub fn is_deletion(run: &Run) -> bool {
    matches!(run.annotation, Some(Annotation::Deleted(_))) && matches!(run.kind, Inline::Marker)
}
