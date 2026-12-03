//! Editing with change tracking on: what the user types, pastes and deletes
//! is recorded as tracked changes ([`crate::track`]) for a [`Reviewer`].
//!
//! Every function takes `Option<&Reviewer>`: with `None` it is the ordinary
//! function of [`crate::edit`], so that a caller has one code path.
//!
//! - **Inserted text** (typed, pasted, a tab, a line break) is marked
//!   [`Annotation::Inserted`]; text typed into or next to an insertion by
//!   the same reviewer continues it. Splitting a paragraph marks the mark
//!   that ends its first half as inserted, the way Word does.
//! - **Deleted text** is not removed: it becomes a zero-width marker that
//!   holds the text ([`Annotation::Deleted`]). Text that is an insertion by
//!   the same reviewer is removed outright, as in Word. Text that is
//!   another reviewer's insertion is deleted inside it
//!   ([`crate::Deleted::inside`]). Joining paragraphs marks the mark of the
//!   first one deleted ([`crate::ParaChanges::deleted_mark`]); a mark the
//!   same reviewer inserted is really joined. Neighbouring deletions of one
//!   reviewer made here are one marker.
//! - **Objects**: pictures, shapes, charts and text boxes are kept in a
//!   deletion like text (the marker holds the drawing; it is laid out,
//!   tinted and struck through, and the text of a deleted box cannot be
//!   edited). Making one is a tracked insertion.
//! - **Tables and sections**: [`insert_table`] (one change for the whole
//!   table), [`merge_cells`], [`unmerge_cell`] and [`split_cell`]
//!   (`record_shape`), [`insert_section_break`] and [`remove_section_break`]
//!   (`record_page`), rows, columns and the properties of tables, cells,
//!   rows and sections (`record_table`, `record_cells`). A combination that
//!   cannot be represented is refused by the matching `can_*` function (see
//!   `record_shape` for the list).
//! - **Links**: linked text typed is an insertion ([`insert_link`]); a link
//!   put on text that is there is not recorded (the file format has no
//!   record for it; see `record_link`).
//! - **Not recorded**: notes, page numbers, rubies and page or column
//!   breaks (deleting them removes them; inserting them is recorded only
//!   where this module wraps the ordinary insertion), a range that covers a
//!   table deletes the text in it and keeps the table, and what the
//!   assistant's tools do except where they call these functions.
//!
//! Where the caret goes: back or forward over deleted text is free, since
//! the text is zero-width: the next Backspace deletes the character before
//! the deletion. Backspace at the start of a paragraph whose predecessor's
//! mark is deleted already, or Delete at the end of such a paragraph, only
//! moves the caret across the mark.

use std::sync::Arc;

use crate::track::{Annotation, Change, Deleted, Reviewer, story_ids};
use crate::{Block, Break, Document, Inline, Paragraph, Path, Pos, Run, RunLook};

use super::{ends, locate, merge_runs, paths_between, snap, split_run};

pub use super::record_cells::{delete_columns, insert_columns, insert_text_box, tracked};
pub use super::record_format::format;
pub use super::record_link::insert_link;
pub use super::record_page::{
    can_insert_section_break, insert_section_break, insert_table, remove_section_break,
};
pub use super::record_shape::{
    can_merge_cells, can_split_cell, can_unmerge_cell, merge_cells, split_cell, unmerge_cell,
};
pub use super::record_table::{delete_blocks, delete_rows, insert_rows};
pub use super::record_table_delete::{can_delete_table, delete_table};
pub use super::shapes::insert_shape_recorded as insert_shape;

/// Hands out change ids above every one the document has.
pub(super) struct Tracker<'a> {
    who: &'a Reviewer,
    next: i64,
}

impl<'a> Tracker<'a> {
    pub(super) fn new(doc: &Document, who: &'a Reviewer) -> Self {
        Self {
            who,
            next: max_change_id(doc).saturating_add(1),
        }
    }

    pub(super) fn change(&mut self) -> Arc<Change> {
        let id = self.next;
        self.next = self.next.saturating_add(1);
        Arc::new(Change {
            id,
            author: self.who.author.clone(),
            date: self.who.date.clone(),
            moved: false,
        })
    }
}

/// The highest change id in the document (0 when it has none).
pub fn max_change_id(doc: &Document) -> i64 {
    let mut max = 0;
    for story in story_ids(doc) {
        for (_, p) in doc.paragraphs_in(story) {
            for change in [&p.changes.inserted_mark, &p.changes.deleted_mark]
                .into_iter()
                .flatten()
            {
                max = max.max(change.id);
            }
            if let Some(was) = &p.changes.was {
                for change in [&was.change, &was.mark_change].into_iter().flatten() {
                    max = max.max(change.id);
                }
            }
            for run in &p.runs {
                if let Some(change) = run.was.as_ref().and_then(|w| w.change.as_ref()) {
                    max = max.max(change.id);
                }
                match &run.annotation {
                    Some(Annotation::Inserted(change)) => max = max.max(change.id),
                    Some(Annotation::Deleted(deleted)) => {
                        max = max.max(deleted.change.id);
                        if let Some(inside) = &deleted.inside {
                            max = max.max(inside.id);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    max.max(crate::track_table::max_change_id(doc))
}

/// Type `text` at `at`; the text is a tracked insertion.
pub fn insert_text(
    doc: &mut Document,
    who: Option<&Reviewer>,
    at: &Pos,
    text: &str,
    look: Option<&RunLook>,
) -> Pos {
    let Some(who) = who else {
        return super::insert_text(doc, at, text, look);
    };
    let Some(start) = locate(doc, at) else {
        return at.clone();
    };
    let end = super::insert_text(doc, &start, text, look);
    mark_inserted(doc, who, &start, &end);
    end
}

/// A line, page or column break at `at`, recorded.
pub fn insert_break(doc: &mut Document, who: Option<&Reviewer>, at: &Pos, kind: Break) -> Pos {
    let Some(who) = who else {
        return super::insert_break(doc, at, kind);
    };
    let Some(start) = locate(doc, at) else {
        return at.clone();
    };
    let end = super::insert_break(doc, &start, kind);
    mark_inserted(doc, who, &start, &end);
    end
}

/// A picture at `at` ([`super::insert_picture`]); with `who` it is a tracked
/// insertion.
pub fn insert_picture(
    doc: &mut Document,
    who: Option<&Reviewer>,
    at: &Pos,
    image: Arc<[u8]>,
    size: (i64, i64),
    alt: Option<String>,
) -> Result<Pos, super::PictureError> {
    let Some(who) = who else {
        return super::insert_picture(doc, at, image, size, alt);
    };
    let start = locate(doc, at).unwrap_or_else(|| at.clone());
    let end = super::insert_picture(doc, &start, image, size, alt)?;
    mark_inserted(doc, who, &start, &end);
    Ok(end)
}

/// Enter at `at`: the paragraph is cut and the mark that ends the first half
/// is a tracked insertion.
pub fn split_paragraph(doc: &mut Document, who: Option<&Reviewer>, at: &Pos) -> Pos {
    let Some(who) = who else {
        return super::split_paragraph(doc, at);
    };
    let Some(start) = locate(doc, at) else {
        return at.clone();
    };
    let end = super::split_paragraph(doc, &start);
    mark_inserted(doc, who, &start, &end);
    end
}

/// Paste what [`super::fragment`] made; the pasted text and paragraph marks
/// are tracked insertions.
pub fn insert_fragment(
    doc: &mut Document,
    who: Option<&Reviewer>,
    at: &Pos,
    blocks: &[Block],
) -> Pos {
    let Some(who) = who else {
        return super::insert_fragment(doc, at, blocks);
    };
    let Some(start) = locate(doc, at) else {
        return at.clone();
    };
    let end = super::insert_fragment(doc, &start, blocks);
    mark_inserted(doc, who, &start, &end);
    end
}

/// What was put between `from` and `to` is a tracked insertion: its text,
/// and the marks of the paragraphs it starts (all but the last).
pub(super) fn mark_inserted(doc: &mut Document, who: &Reviewer, from: &Pos, to: &Pos) {
    if from == to || from.path.story != to.path.story || *to < *from {
        return;
    }
    let mut tracker = Tracker::new(doc, who);
    let mut change: Option<Arc<Change>> = None;
    let paths = paths_between(doc, &from.path, &to.path);
    for path in &paths {
        let last = *path == to.path;
        let Some(p) = doc.paragraph_mut(path) else {
            continue;
        };
        let a = if *path == from.path { from.offset } else { 0 };
        let b = if last { to.offset } else { p.len() };
        mark_text(p, a, b, who, &mut tracker, &mut change);
        if !last && p.changes.inserted_mark.is_none() {
            let c = change.get_or_insert_with(|| tracker.change()).clone();
            p.changes.inserted_mark = Some(c);
        }
    }
}

/// The text `a..b` of the paragraph is inserted: split the runs there and
/// give the text that is not an insertion by `who` the change.
fn mark_text(
    p: &mut Paragraph,
    a: usize,
    b: usize,
    who: &Reviewer,
    tracker: &mut Tracker<'_>,
    change: &mut Option<Arc<Change>>,
) {
    let a = snap(p, a, false);
    let b = snap(p, b, true).max(a);
    if a == b {
        return;
    }
    split_run(p, b);
    split_run(p, a);
    let mut start = 0;
    for run in &mut p.runs {
        let end = start + run.text.len();
        if !run.text.is_empty() && start >= a && end <= b {
            let mine = matches!(&run.annotation,
                Some(Annotation::Inserted(c)) if c.author == who.author);
            if !mine {
                let c = change.get_or_insert_with(|| tracker.change()).clone();
                run.annotation = Some(Annotation::Inserted(c));
                if !super::only_in_file(run) {
                    run.source = None;
                }
            }
        }
        start = end;
    }
    merge_runs(p);
}

// ---------------------------------------------------------------------------
// Deleting
// ---------------------------------------------------------------------------

/// Delete the range: text becomes tracked deletions, paragraph marks inside
/// it are deleted; text and marks that are the reviewer's own insertions go.
/// The caret's place is the start of the range.
pub fn delete(doc: &mut Document, who: Option<&Reviewer>, from: &Pos, to: &Pos) -> Pos {
    let Some(who) = who else {
        return super::delete(doc, from, to);
    };
    let Some((f, t)) = ends(doc, from, to) else {
        return from.clone();
    };
    if f == t {
        return f;
    }
    let refs = super::story::refs_between(doc, &f.path, &t.path);
    let mut tracker = Tracker::new(doc, who);
    let paths = paths_between(doc, &f.path, &t.path);
    // Marks that were the reviewer's own insertion are really removed.
    let mut joins: Vec<Path> = Vec::new();
    for (i, path) in paths.iter().enumerate() {
        let last = *path == t.path;
        let Some(p) = doc.paragraph_mut(path) else {
            continue;
        };
        let a = if *path == f.path { f.offset } else { 0 };
        let b = if last { t.offset } else { p.len() };
        delete_text(p, a, b, who, &mut tracker);
        if last || !next_in_container(path, paths.get(i + 1)) {
            continue;
        }
        if p.changes.deleted_mark.is_some() {
            continue;
        }
        let own = p
            .changes
            .inserted_mark
            .as_ref()
            .is_some_and(|c| c.author == who.author);
        if own {
            joins.push(path.clone());
        } else {
            p.changes.deleted_mark = Some(tracker.change());
        }
    }
    let mut joined = false;
    for path in joins.into_iter().rev() {
        joined |= super::track::join_with_next(doc, &path);
    }
    if joined {
        doc.renumber();
    }
    super::story::drop_lost_notes(doc, &refs);
    f
}

/// `next` is the paragraph right after `path` in the same container.
fn next_in_container(path: &Path, next: Option<&Path>) -> bool {
    let Some(next) = next else {
        return false;
    };
    let n = path.steps.len();
    n > 0
        && next.steps.len() == n
        && path.story == next.story
        && path.steps[..n - 1] == next.steps[..n - 1]
        && path.steps[n - 1].checked_add(1) == Some(next.steps[n - 1])
}

/// A run of text that is being deleted, in one marker.
struct Group {
    runs: Vec<Run>,
    inside: Option<Arc<Change>>,
    link: Option<Arc<crate::Link>>,
}

/// A run that can be shown and brought back in a deletion: text, tabs and
/// line breaks, and pictures, shapes, groups and charts.
pub(super) fn keepable(run: &Run) -> bool {
    match &run.kind {
        Inline::Text | Inline::Tab | Inline::Break(Break::Line) => true,
        // Text boxes too: the box stays in the deletion, laid out, and its
        // text is not editable there.
        Inline::Drawing(_) => true,
        _ => false,
    }
}

fn delete_text(p: &mut Paragraph, a: usize, b: usize, who: &Reviewer, tracker: &mut Tracker<'_>) {
    let a = snap(p, a, false);
    let b = snap(p, b, true).max(a);
    if a == b {
        return;
    }
    split_run(p, b);
    split_run(p, a);
    let base = p.base.clone();
    let mut out: Vec<Run> = Vec::with_capacity(p.runs.len() + 2);
    let mut group: Option<Group> = None;
    let mut start = 0;
    let flush = |group: &mut Option<Group>, out: &mut Vec<Run>, tracker: &mut Tracker<'_>| {
        if let Some(g) = group.take() {
            out.push(deletion_marker(g, &base, tracker.change()));
        }
    };
    for run in std::mem::take(&mut p.runs) {
        let end = start + run.text.len();
        let inside = !run.text.is_empty() && start >= a && end <= b;
        start = end;
        if !inside {
            // A marker in the middle of a deletion stays where it is.
            flush(&mut group, &mut out, tracker);
            out.push(run);
            continue;
        }
        let other = match &run.annotation {
            Some(Annotation::Inserted(c)) if c.author == who.author => continue,
            Some(Annotation::Inserted(c)) => Some(c.clone()),
            _ => None,
        };
        if !keepable(&run) {
            // Pictures, notes, fields: removed outright, not recorded.
            continue;
        }
        let same = group.as_ref().is_some_and(|g| {
            g.inside.as_ref().map(|c| c.id) == other.as_ref().map(|c| c.id) && g.link == run.link
        });
        if !same {
            flush(&mut group, &mut out, tracker);
            group = Some(Group {
                runs: Vec::new(),
                inside: other,
                link: run.link.clone(),
            });
        }
        let mut kept = run;
        // A picture keeps where it was read from: its bytes are what is
        // written for it.
        if !matches!(kept.kind, Inline::Drawing(_)) {
            kept.source = None;
        }
        kept.annotation = None;
        kept.was = None;
        if let Some(g) = &mut group {
            match g.runs.last_mut() {
                Some(last) if last.is_text() && kept.is_text() && last.same_look(&kept) => {
                    last.text.push_str(&kept.text);
                }
                _ => g.runs.push(kept),
            }
        }
    }
    flush(&mut group, &mut out, tracker);
    p.runs = out;
    join_deletions(p);
    merge_runs(p);
}

fn deletion_marker(group: Group, base: &RunLook, change: Arc<Change>) -> Run {
    let mut marker = Run::object(Inline::Marker, base.clone());
    marker.link = group.link;
    marker.annotation = Some(Annotation::Deleted(Arc::new(Deleted {
        change: (*change).clone(),
        runs: group.runs,
        base: base.clone(),
        inside: group.inside,
    })));
    marker
}

/// Deletion markers made here that follow each other, by one reviewer, are
/// one.
fn join_deletions(p: &mut Paragraph) {
    let mut i = 0;
    while i + 1 < p.runs.len() {
        let joined = match (&p.runs[i], &p.runs[i + 1]) {
            (a, b) if a.source.is_none() && b.source.is_none() && a.link == b.link => {
                match (&a.annotation, &b.annotation) {
                    (Some(Annotation::Deleted(x)), Some(Annotation::Deleted(y)))
                        if x.change.author == y.change.author
                            && !x.change.moved
                            && !y.change.moved
                            && x.base == y.base
                            && x.inside.as_ref().map(|c| c.id)
                                == y.inside.as_ref().map(|c| c.id) =>
                    {
                        let mut runs = x.runs.clone();
                        for run in &y.runs {
                            match runs.last_mut() {
                                Some(last)
                                    if last.is_text() && run.is_text() && last.same_look(run) =>
                                {
                                    last.text.push_str(&run.text);
                                }
                                _ => runs.push(run.clone()),
                            }
                        }
                        Some(Deleted {
                            change: x.change.clone(),
                            runs,
                            base: x.base.clone(),
                            inside: x.inside.clone(),
                        })
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        match joined {
            Some(deleted) => {
                p.runs[i].annotation = Some(Annotation::Deleted(Arc::new(deleted)));
                p.runs.remove(i + 1);
            }
            None => i += 1,
        }
    }
}

/// Backspace: the character before the caret is deleted; at the start of a
/// paragraph the mark of the one before is deleted, or the caret goes
/// across a mark that is deleted already.
pub fn delete_backward(doc: &mut Document, who: Option<&Reviewer>, at: &Pos) -> Pos {
    let Some(who) = who else {
        return super::delete_backward(doc, at);
    };
    let Some(at) = locate(doc, at) else {
        return at.clone();
    };
    let Some(p) = doc.paragraph(&at.path) else {
        return at;
    };
    if at.offset > 0 {
        let text = p.text();
        let before = text[..at.offset]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i);
        return delete(doc, Some(who), &Pos::new(at.path.clone(), before), &at);
    }
    // Leaving a list is a change of formatting: not recorded.
    if p.props.list.is_some() {
        return super::delete_backward(doc, &at);
    }
    let index = at.path.steps.last().copied().unwrap_or(0) as usize;
    if index == 0 {
        return at;
    }
    let mut previous = at.path.clone();
    *previous.steps.last_mut().expect("a path has steps") -= 1;
    match doc.paragraph(&previous) {
        Some(prev) => {
            let end = Pos::new(previous, prev.len());
            if prev.changes.deleted_mark.is_some() {
                return end;
            }
            delete(doc, Some(who), &end, &at)
        }
        None => at,
    }
}

/// Delete: the character after the caret; at the end of a paragraph its
/// mark, or the caret goes across a mark that is deleted already. Returns
/// the caret's place.
pub fn delete_forward(doc: &mut Document, who: Option<&Reviewer>, at: &Pos) -> Pos {
    let Some(who) = who else {
        return super::delete_forward(doc, at);
    };
    let Some(at) = locate(doc, at) else {
        return at.clone();
    };
    let Some(p) = doc.paragraph(&at.path) else {
        return at;
    };
    if at.offset < p.len() {
        let text = p.text();
        let after = text[at.offset..]
            .chars()
            .next()
            .map_or(at.offset, |c| at.offset + c.len_utf8());
        delete(doc, Some(who), &at, &Pos::new(at.path.clone(), after));
        return at;
    }
    let mut next = at.path.clone();
    *next.steps.last_mut().expect("a path has steps") += 1;
    if doc.paragraph(&next).is_none() {
        return at;
    }
    if p.changes.deleted_mark.is_some() {
        return Pos::new(next, 0);
    }
    delete(doc, Some(who), &at, &Pos::new(next, 0));
    at
}
