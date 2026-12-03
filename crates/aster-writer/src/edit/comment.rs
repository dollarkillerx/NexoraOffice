//! Adding, changing and removing comments.
//!
//! A comment is an entry of [`Document::comments`] and, in the text, three
//! markers: where its range starts, where it ends and the reference that
//! follows the end ([`Annotation`]). Comments live in the body, in the cells
//! of tables, in footnotes and endnotes and in text boxes, but not in headers
//! and footers (Word does not allow them there); a range that crosses
//! paragraphs is marked at its two ends. Markers never take part in the
//! text, so adding or removing a comment never changes it.
//!
//! **Threads.** A reply is a comment of its own, anchored on the range of the
//! first comment of its thread; [`Document::threads`] says which comments are
//! replies (always to the first comment, also when the reply was to another
//! reply) and whether the thread is resolved. Resolving works on the whole
//! thread; deleting the first comment deletes its replies, deleting a reply
//! only it.

use std::sync::Arc;

use crate::track::{Annotation, Thread, story_ids};
use crate::{Comment, Document, Inline, Paragraph, Path, Pos, Run};

use super::{ends, merge_runs, split_run};

/// The comment ids the document has: in its list and in its markers.
fn max_comment_id(doc: &Document) -> i64 {
    let mut max = doc.comments.iter().map(|c| c.id).max().unwrap_or(-1);
    for story in story_ids(doc) {
        for (_, p) in doc.paragraphs_in(story) {
            for run in &p.runs {
                if let Some(
                    Annotation::CommentStart(id)
                    | Annotation::CommentEnd(id)
                    | Annotation::CommentReference(id),
                ) = run.annotation
                {
                    max = max.max(id);
                }
            }
        }
    }
    max
}

fn marker(p: &Paragraph, annotation: Annotation) -> Run {
    let mut run = Run::object(Inline::Marker, p.base.clone());
    run.annotation = Some(annotation);
    run
}

/// Whether a comment can be made on this range: both ends in one story that
/// can have comments (the body, a note or a text box; not a header or
/// footer), in places that exist.
pub fn can_comment(doc: &Document, from: &Pos, to: &Pos) -> bool {
    !from.path.story.is_marginal()
        && from.path.story == to.path.story
        && ends(doc, from, to).is_some()
        && doc.paragraph(&from.path).is_some()
}

/// Add a comment about the text from `from` to `to` (equal for a comment at
/// a place). The comment is by `author` (`initials`) at `date` and says
/// `text`, a paragraph for each line. Returns its id, or `None` when the
/// range is not in the body.
pub fn add_comment(
    doc: &mut Document,
    from: &Pos,
    to: &Pos,
    author: &str,
    initials: &str,
    date: Option<&str>,
    text: &str,
) -> Option<i64> {
    if !can_comment(doc, from, to) {
        return None;
    }
    let (f, t) = ends(doc, from, to)?;
    let id = max_comment_id(doc).checked_add(1)?;
    let start = |p: &Paragraph| marker(p, Annotation::CommentStart(id));
    let end = |p: &Paragraph| marker(p, Annotation::CommentEnd(id));
    let reference = |p: &Paragraph| marker(p, Annotation::CommentReference(id));
    if f.path == t.path && f.offset == t.offset {
        let p = doc.paragraph_mut(&f.path)?;
        let at = split_run(p, f.offset);
        let marks = [start(p), end(p), reference(p)];
        for (k, run) in marks.into_iter().enumerate() {
            p.runs.insert(at + k, run);
        }
    } else {
        // The end first: the start's place is before it in the text.
        let p = doc.paragraph_mut(&t.path)?;
        let at = split_run(p, t.offset);
        let marks = [end(p), reference(p)];
        for (k, run) in marks.into_iter().enumerate() {
            p.runs.insert(at + k, run);
        }
        let p = doc.paragraph_mut(&f.path)?;
        let at = split_run(p, f.offset);
        let run = start(p);
        p.runs.insert(at, run);
    }
    doc.comments.push(Arc::new(Comment {
        id,
        author: author.to_owned(),
        initials: initials.to_owned(),
        date: date.map(str::to_owned),
        paragraphs: lines(text),
        rich: false,
    }));
    Some(id)
}

fn lines(text: &str) -> Vec<String> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    text.split('\n').map(str::to_owned).collect()
}

/// Whether the comment's text can be changed here: it is there and has
/// nothing in it but plain text.
pub fn can_edit_comment(doc: &Document, id: i64) -> bool {
    doc.comment(id).is_some_and(|c| !c.rich)
}

/// Change the text of a comment. `false` when there is no such comment, it
/// has more than plain text, or the text is what it was.
pub fn set_comment_text(doc: &mut Document, id: i64, text: &str) -> bool {
    let paragraphs = lines(text);
    let Some(slot) = doc.comments.iter_mut().find(|c| c.id == id) else {
        return false;
    };
    if slot.rich || slot.paragraphs == paragraphs {
        return false;
    }
    let mut comment = (**slot).clone();
    comment.paragraphs = paragraphs;
    *slot = Arc::new(comment);
    true
}

/// Remove a comment: its entry and the markers in the text. The first
/// comment of a thread takes its replies with it; a reply goes alone. `false`
/// when there was nothing to remove.
pub fn delete_comment(doc: &mut Document, id: i64) -> bool {
    let ids = if doc.comment_parent(id).is_none() {
        doc.thread_ids(id)
    } else {
        vec![id]
    };
    let mut found = false;
    for id in ids {
        found |= delete_one(doc, id);
    }
    // A thread whose first comment is gone has no replies left to describe.
    doc.threads
        .retain(|t| doc.comments.iter().any(|c| c.id == t.id));
    found
}

fn delete_one(doc: &mut Document, id: i64) -> bool {
    let before = doc.comments.len();
    doc.comments.retain(|c| c.id != id);
    doc.threads.retain(|t| t.id != id);
    let mut found = doc.comments.len() != before;
    let is_mine = |run: &Run| {
        matches!(
            run.annotation,
            Some(
                Annotation::CommentStart(i)
                    | Annotation::CommentEnd(i)
                    | Annotation::CommentReference(i)
            ) if i == id
        )
    };
    for story in story_ids(doc) {
        let paths: Vec<_> = doc
            .paragraphs_in(story)
            .into_iter()
            .filter(|(_, p)| p.runs.iter().any(is_mine))
            .map(|(path, _)| path)
            .collect();
        for path in paths {
            if let Some(p) = doc.paragraph_mut(&path) {
                p.runs.retain(|run| !is_mine(run));
                // The pieces the markers had cut the text into are one again.
                merge_runs(p);
                found = true;
            }
        }
    }
    found
}

/// Where the markers of a comment are: the start, the end and the reference,
/// each as a paragraph and the index of its run.
#[derive(Default)]
struct Spots {
    start: Option<(Path, usize)>,
    end: Option<(Path, usize)>,
    reference: Option<(Path, usize)>,
}

fn spots_of(doc: &Document, id: i64) -> Spots {
    let mut out = Spots::default();
    for story in story_ids(doc) {
        for (path, p) in doc.paragraphs_in(story) {
            for (i, run) in p.runs.iter().enumerate() {
                let (slot, found) = match run.annotation {
                    Some(Annotation::CommentStart(n)) => (&mut out.start, n),
                    Some(Annotation::CommentEnd(n)) => (&mut out.end, n),
                    Some(Annotation::CommentReference(n)) => (&mut out.reference, n),
                    _ => continue,
                };
                if found == id && slot.is_none() {
                    *slot = Some((path.clone(), i));
                }
            }
        }
    }
    out
}

/// A reply to the comment can be made: it exists and its text is marked
/// somewhere.
pub fn can_reply_comment(doc: &Document, id: i64) -> bool {
    doc.comment(id).is_some() && {
        let spots = spots_of(doc, doc.thread_root(id));
        spots.start.is_some() || spots.end.is_some() || spots.reference.is_some()
    }
}

/// Answer the comment `id` (any comment of a thread): the reply is by
/// `author` (`initials`) at `date` and says `text`. It is anchored on the
/// range of the first comment of the thread and belongs to that thread, also
/// when `id` is itself a reply. Returns the reply's id, or `None` when there
/// is no such comment or no place for it.
pub fn reply_comment(
    doc: &mut Document,
    id: i64,
    author: &str,
    initials: &str,
    date: Option<&str>,
    text: &str,
) -> Option<i64> {
    doc.comment(id)?;
    let root = doc.thread_root(id);
    let spots = spots_of(doc, root);
    let new = max_comment_id(doc).checked_add(1)?;
    // After the first comment's reference (or its end), and after its start.
    let tail = spots.reference.clone().or(spots.end.clone());
    let mut inserts: Vec<((Path, usize), Vec<Annotation>)> = Vec::new();
    match (spots.start, tail) {
        (Some(start), Some(tail)) => {
            inserts.push((start, vec![Annotation::CommentStart(new)]));
            inserts.push((
                tail,
                vec![
                    Annotation::CommentEnd(new),
                    Annotation::CommentReference(new),
                ],
            ));
        }
        (None, Some(spot)) | (Some(spot), None) => {
            inserts.push((
                spot,
                vec![
                    Annotation::CommentStart(new),
                    Annotation::CommentEnd(new),
                    Annotation::CommentReference(new),
                ],
            ));
        }
        (None, None) => return None,
    }
    // The later place first, so that the earlier index is still good.
    inserts.sort_by(|a, b| b.0.cmp(&a.0));
    for ((path, index), marks) in inserts {
        let p = doc.paragraph_mut(&path)?;
        for (k, annotation) in marks.into_iter().enumerate() {
            let run = marker(p, annotation);
            let at = (index + 1 + k).min(p.runs.len());
            p.runs.insert(at, run);
        }
    }
    doc.comments.push(Arc::new(Comment {
        id: new,
        author: author.to_owned(),
        initials: initials.to_owned(),
        date: date.map(str::to_owned),
        paragraphs: lines(text),
        rich: false,
    }));
    doc.threads.push(Thread {
        id: new,
        parent: Some(root),
        resolved: doc.comment_resolved(root),
    });
    Some(new)
}

/// Mark the thread the comment is in resolved or not. `false` when there is
/// no such comment or the thread is that already.
pub fn set_comment_resolved(doc: &mut Document, id: i64, resolved: bool) -> bool {
    if doc.comment(id).is_none() {
        return false;
    }
    let root = doc.thread_root(id);
    if doc.comment_resolved(root) == resolved {
        return false;
    }
    for member in doc.thread_ids(id) {
        match doc.threads.iter_mut().find(|t| t.id == member) {
            Some(thread) => thread.resolved = resolved,
            None => doc.threads.push(Thread {
                id: member,
                parent: None,
                resolved,
            }),
        }
    }
    // Only replies and resolved threads have an entry.
    doc.threads.retain(|t| t.parent.is_some() || t.resolved);
    // In the order of the comments, as a file read gives them.
    let order: Vec<i64> = doc.comments.iter().map(|c| c.id).collect();
    doc.threads
        .sort_by_key(|t| order.iter().position(|&id| id == t.id));
    true
}
