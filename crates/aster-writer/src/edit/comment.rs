//! Adding, changing and removing comments.
//!
//! A comment is an entry of [`Document::comments`] and, in the text, three
//! markers: where its range starts, where it ends and the reference that
//! follows the end ([`Annotation`]). Comments live in the body (and in the
//! cells of tables in it); a range that crosses paragraphs is marked at its
//! two ends. Markers never take part in the text, so adding or removing a
//! comment never changes it.

use std::sync::Arc;

use crate::track::{Annotation, story_ids};
use crate::{Comment, Document, Inline, Paragraph, Pos, Run};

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

/// Whether a comment can be made on this range: both ends in the body, in
/// places that exist.
pub fn can_comment(doc: &Document, from: &Pos, to: &Pos) -> bool {
    from.path.story.is_body()
        && to.path.story.is_body()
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

/// Remove a comment: its entry and the markers in the text. `false` when it
/// had neither.
pub fn delete_comment(doc: &mut Document, id: i64) -> bool {
    let before = doc.comments.len();
    doc.comments.retain(|c| c.id != id);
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
