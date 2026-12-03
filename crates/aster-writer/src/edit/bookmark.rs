//! Bookmarks: finding them, adding, moving and removing them.
//!
//! A bookmark is two markers, [`Annotation::BookmarkStart`] (with the name)
//! and [`Annotation::BookmarkEnd`], joined by an id. They are in the text of
//! any story (body, table cells, headers and footers, notes, text boxes);
//! the two are in the same story. Markers take no part in the text: typing,
//! deleting and joining paragraphs keep them where the text was, so a
//! bookmark survives edits around and inside it, and when all of its text is
//! deleted it stays as an empty bookmark at the place.
//!
//! **Names** compare without regard to case, as in Word. A name starts with a
//! letter or `_`, has only letters, digits and `_` and is at most
//! [`MAX_NAME`] characters long. A name that starts with `_` is hidden: Word
//! keeps such bookmarks for itself (`_Toc…` for the table of contents) and
//! does not list them.
//!
//! **Between blocks.** A bookmark Word writes between two paragraphs, or
//! between the rows or cells of a table (outside any paragraph), is read as
//! if it stood at the start of the paragraph that follows it
//! ([`Paragraph::lead`]): it is listed, can be jumped to and linked to. It
//! stays where it is in the file, so it cannot be changed here: removing
//! it does nothing and a new bookmark of the same name is refused
//! ([`BookmarkError::BetweenBlocks`]). One whose paragraph is deleted stays
//! in the file but is no longer in the model.

use std::collections::HashMap;

use super::{ends, merge_runs, split_run};
use crate::track::{Annotation, story_ids};
use crate::{Document, Inline, Paragraph, Pos, Run, StoryId};

/// The longest name, in characters.
pub const MAX_NAME: usize = 40;

/// A bookmark and where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bookmark {
    /// As the file spells it.
    pub name: String,
    /// What its two markers share.
    pub id: i64,
    /// The story it is in.
    pub story: StoryId,
    /// Where it starts and ends, in reading order; equal for an empty
    /// bookmark (a place), or one whose end the file does not have.
    pub start: Pos,
    pub end: Pos,
    /// The name starts with `_`: Word's own, not listed to people.
    pub hidden: bool,
    /// One of its markers stands between blocks in the file
    /// ([`Paragraph::lead`]): it cannot be changed here.
    pub between_blocks: bool,
}

/// Why a name or a range cannot be a bookmark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BookmarkError {
    /// The name is empty.
    Empty,
    /// It starts with something that is not a letter or `_` (a digit, say).
    BadStart,
    /// It has a character that is not a letter, digit or `_` (a space, say).
    BadCharacter,
    /// It is longer than [`MAX_NAME`] characters.
    TooLong,
    /// The range is not in one story or not in the document.
    NoRange,
    /// A bookmark of that name stands between blocks of the file and cannot
    /// be moved or replaced here.
    BetweenBlocks,
}

/// Whether `name` can be a bookmark's name.
pub fn check_name(name: &str) -> Result<(), BookmarkError> {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return Err(BookmarkError::Empty);
    };
    if !(first.is_alphabetic() || first == '_') {
        return Err(BookmarkError::BadStart);
    }
    if !chars.all(|c| c.is_alphanumeric() || c == '_') {
        return Err(BookmarkError::BadCharacter);
    }
    if name.chars().count() > MAX_NAME {
        return Err(BookmarkError::TooLong);
    }
    Ok(())
}

/// Two names are the same bookmark's.
pub fn same_name(a: &str, b: &str) -> bool {
    a == b || a.to_lowercase() == b.to_lowercase()
}

fn marker(p: &Paragraph, annotation: Annotation) -> Run {
    let mut run = Run::object(Inline::Marker, p.base.clone());
    run.annotation = Some(annotation);
    run
}

/// The highest bookmark id of the document's markers (starts and ends, in
/// every story); -1 where there are none.
pub fn max_bookmark_id(doc: &Document) -> i64 {
    let mut max = -1;
    for story in story_ids(doc) {
        for (_, p) in doc.paragraphs_in(story) {
            let marks = p
                .lead
                .iter()
                .chain(p.runs.iter().filter_map(|r| r.annotation.as_ref()));
            for annotation in marks {
                if let Annotation::BookmarkStart { id, .. } | Annotation::BookmarkEnd(id) =
                    annotation
                {
                    max = max.max(*id);
                }
            }
        }
    }
    max
}

impl Document {
    /// Every bookmark, hidden ones too, story by story (the body first) and
    /// in reading order. Two bookmarks may have one name in a file; both
    /// are listed.
    pub fn bookmarks(&self) -> Vec<Bookmark> {
        let mut out: Vec<Bookmark> = Vec::new();
        for story in story_ids(self) {
            let mut open: HashMap<i64, usize> = HashMap::new();
            for (path, p) in self.paragraphs_in(story) {
                let mut offset = 0;
                // The markers before the paragraph are at its start, then the
                // runs' own.
                let all: Vec<(Option<&Annotation>, usize)> = p
                    .lead
                    .iter()
                    .map(|a| (Some(a), 0))
                    .chain(p.runs.iter().map(|r| (r.annotation.as_ref(), r.text.len())))
                    .collect();
                for (n, (annotation, len)) in all.into_iter().enumerate() {
                    let from_lead = n < p.lead.len();
                    match annotation {
                        Some(Annotation::BookmarkStart { id, name }) => {
                            let at = Pos::new(path.clone(), offset);
                            open.insert(*id, out.len());
                            out.push(Bookmark {
                                name: name.to_string(),
                                id: *id,
                                story,
                                start: at.clone(),
                                end: at,
                                hidden: name.starts_with('_'),
                                between_blocks: from_lead,
                            });
                        }
                        Some(Annotation::BookmarkEnd(id)) => {
                            if let Some(index) = open.remove(id) {
                                out[index].end = Pos::new(path.clone(), offset);
                                out[index].between_blocks |= from_lead;
                            }
                        }
                        _ => {}
                    }
                    offset += len;
                }
            }
        }
        out
    }

    /// The bookmark called `name` (without regard to case); the first when
    /// a file has several.
    pub fn bookmark(&self, name: &str) -> Option<Bookmark> {
        self.bookmarks()
            .into_iter()
            .find(|bookmark| same_name(&bookmark.name, name))
    }
}

/// Add the bookmark `name` over the text from `from` to `to` (either order;
/// equal for an empty bookmark at a place). A bookmark with that name (any
/// case) is moved here. Both ends must be in one story. Fails with the
/// reason when the name is not allowed or the range is not in the document;
/// the document is then as it was.
pub fn add_bookmark(
    doc: &mut Document,
    name: &str,
    from: &Pos,
    to: &Pos,
) -> Result<(), BookmarkError> {
    check_name(name)?;
    let (f, t) = ends(doc, from, to).ok_or(BookmarkError::NoRange)?;
    if doc
        .bookmarks()
        .iter()
        .any(|b| b.between_blocks && same_name(&b.name, name))
    {
        return Err(BookmarkError::BetweenBlocks);
    }
    let id = max_bookmark_id(doc)
        .checked_add(1)
        .ok_or(BookmarkError::NoRange)?;
    remove_named(doc, name);
    put_markers(doc, name, id, &f, &t)
}

/// Put the two markers of the bookmark `name` with id `id` in, around the
/// range `f` to `t` (in order, on boundaries, in one story).
pub(super) fn put_markers(
    doc: &mut Document,
    name: &str,
    id: i64,
    f: &Pos,
    t: &Pos,
) -> Result<(), BookmarkError> {
    if f.path == t.path && f.offset == t.offset {
        let p = doc.paragraph_mut(&f.path).ok_or(BookmarkError::NoRange)?;
        let at = split_run(p, f.offset);
        let marks = [
            marker(
                p,
                Annotation::BookmarkStart {
                    id,
                    name: name.into(),
                },
            ),
            marker(p, Annotation::BookmarkEnd(id)),
        ];
        for (k, run) in marks.into_iter().enumerate() {
            p.runs.insert(at + k, run);
        }
    } else {
        // The end first: the start's place is before it in the text.
        let p = doc.paragraph_mut(&t.path).ok_or(BookmarkError::NoRange)?;
        let at = split_run(p, t.offset);
        let end = marker(p, Annotation::BookmarkEnd(id));
        p.runs.insert(at, end);
        let p = doc.paragraph_mut(&f.path).ok_or(BookmarkError::NoRange)?;
        let at = split_run(p, f.offset);
        let start = marker(
            p,
            Annotation::BookmarkStart {
                id,
                name: name.into(),
            },
        );
        p.runs.insert(at, start);
    }
    Ok(())
}

/// Take the bookmark `name` (any case) out: its two markers. `false` when
/// there is no such bookmark, or it stands between blocks of the file (see
/// the module documentation). The text is not touched.
pub fn remove_bookmark(doc: &mut Document, name: &str) -> bool {
    remove_named(doc, name)
}

fn remove_named(doc: &mut Document, name: &str) -> bool {
    let found: Vec<Bookmark> = doc
        .bookmarks()
        .into_iter()
        .filter(|bookmark| same_name(&bookmark.name, name) && !bookmark.between_blocks)
        .collect();
    for bookmark in &found {
        remove_markers(doc, bookmark);
    }
    !found.is_empty()
}

/// The two markers of `bookmark` out of the paragraphs they are in.
fn remove_markers(doc: &mut Document, bookmark: &Bookmark) {
    let mine = |run: &Run| match &run.annotation {
        Some(Annotation::BookmarkStart { id, .. } | Annotation::BookmarkEnd(id)) => {
            *id == bookmark.id
        }
        _ => false,
    };
    let paths: Vec<_> = doc
        .paragraphs_in(bookmark.story)
        .into_iter()
        .filter(|(_, p)| p.runs.iter().any(mine))
        .map(|(path, _)| path)
        .collect();
    for path in paths {
        if let Some(p) = doc.paragraph_mut(&path) {
            p.runs.retain(|run| !mine(run));
            merge_runs(p);
        }
    }
}

/// What Word does when text is typed over a selection that holds the whole
/// text of a bookmark (or several): those bookmarks are deleted along with
/// the text they were on, rather than left empty before the new text.
/// Takes out every bookmark that starts and ends within `from` to `to` (in
/// one story; a bookmark between blocks of the file is left alone) and
/// returns how many. The text is not touched. Table-of-contents updates
/// make the `_Toc` bookmarks of headings again where they are missing.
///
/// Typing over, Delete, Backspace and cut call this before they take the text
/// out (not while the deletion is tracked); the document calls that leave a
/// bookmark empty in place (a plain [`super::delete`]) do not.
pub fn remove_covered(doc: &mut Document, from: &Pos, to: &Pos) -> usize {
    let Some((f, t)) = ends(doc, from, to) else {
        return 0;
    };
    if f == t {
        return 0;
    }
    let covered: Vec<Bookmark> = doc
        .bookmarks()
        .into_iter()
        .filter(|b| b.story == f.path.story && !b.between_blocks)
        .filter(|b| b.start >= f && b.end <= t)
        .collect();
    for bookmark in &covered {
        remove_markers(doc, bookmark);
    }
    covered.len()
}

/// Put right a bookmark whose end has come to stand before its start (what
/// moving the markers of removed cells to one place can do): the end moves
/// to just after the start, so that the bookmark is empty there rather than
/// unpaired. Bookmarks that are in order are not touched.
pub(super) fn repair_order(doc: &mut Document) {
    for story in story_ids(doc) {
        let mut ends_seen: HashMap<i64, crate::Path> = HashMap::new();
        let mut fixes: Vec<(i64, crate::Path, crate::Path)> = Vec::new();
        for (path, p) in doc.paragraphs_in(story) {
            for run in &p.runs {
                match &run.annotation {
                    Some(Annotation::BookmarkEnd(id)) => {
                        ends_seen.insert(*id, path.clone());
                    }
                    Some(Annotation::BookmarkStart { id, .. }) => {
                        if let Some(end) = ends_seen.remove(id) {
                            fixes.push((*id, end, path.clone()));
                        }
                    }
                    _ => {}
                }
            }
        }
        for (id, end_path, start_path) in fixes {
            let Some(end_run) = doc.paragraph_mut(&end_path).and_then(|p| {
                let at = p
                    .runs
                    .iter()
                    .position(|r| r.annotation == Some(Annotation::BookmarkEnd(id)))?;
                Some(p.runs.remove(at))
            }) else {
                continue;
            };
            if let Some(p) = doc.paragraph_mut(&start_path)
                && let Some(at) = p.runs.iter().position(|r| {
                    matches!(&r.annotation, Some(Annotation::BookmarkStart { id: i, .. }) if *i == id)
                })
            {
                p.runs.insert(at + 1, end_run);
            }
        }
    }
}
