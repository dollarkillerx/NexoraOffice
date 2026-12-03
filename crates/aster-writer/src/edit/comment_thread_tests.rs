//! Replies, resolved threads and comments in notes.

use std::sync::Arc;

use super::*;
use crate::{Annotation, Block, MarginalKind, Note, Story};

fn para(text: &str) -> Paragraph {
    Paragraph {
        runs: vec![Run::text(text, crate::RunLook::default())],
        ..Paragraph::default()
    }
}

fn doc() -> Document {
    let mut first = para("one two three");
    first
        .runs
        .push(Run::object(Inline::Footnote(1), crate::RunLook::default()));
    Document {
        body: Story {
            blocks: vec![Block::paragraph(first), Block::paragraph(para("second"))],
            part: None,
        },
        marginals: vec![Arc::new(Story {
            blocks: vec![Block::paragraph(para("head"))],
            part: None,
        })],
        footnotes: crate::Notes {
            notes: vec![Note {
                id: 1,
                blocks: vec![Block::paragraph(para("note text"))],
            }],
            part: None,
        },
        ..Document::default()
    }
}

fn at(block: usize, offset: usize) -> Pos {
    Pos::new(Path::body(block), offset)
}

fn marks(d: &Document, path: &Path) -> Vec<Annotation> {
    d.paragraph(path)
        .unwrap()
        .runs
        .iter()
        .filter_map(|r| r.annotation.clone())
        .collect()
}

fn first(d: &mut Document) -> i64 {
    add_comment(d, &at(0, 4), &at(0, 7), "Dee", "D", None, "root").unwrap()
}

#[test]
fn a_reply_follows_its_first_comment_in_the_same_range() {
    let mut d = doc();
    let root = first(&mut d);
    let reply = reply_comment(
        &mut d,
        root,
        "Eve",
        "E",
        Some("2024-05-02T10:00:00Z"),
        "a\nb",
    )
    .unwrap();
    assert_ne!(reply, root);
    assert_eq!(d.comment(reply).unwrap().paragraphs, ["a", "b"]);
    assert_eq!(d.comment_parent(reply), Some(root));
    assert!(!d.comment_resolved(reply));
    assert_eq!(d.comment_parent(root), None);
    // The markers: both starts, then the text, then both ends and references.
    assert_eq!(
        marks(&d, &Path::body(0)),
        [
            Annotation::CommentStart(root),
            Annotation::CommentStart(reply),
            Annotation::CommentEnd(root),
            Annotation::CommentReference(root),
            Annotation::CommentEnd(reply),
            Annotation::CommentReference(reply),
        ]
    );
    // The text did not change and the anchors cover the same range.
    assert!(
        d.paragraph(&Path::body(0))
            .unwrap()
            .text()
            .starts_with("one two three")
    );
    let anchors = d.comment_anchors();
    let a = anchors.iter().find(|x| x.id == root).unwrap();
    let b = anchors.iter().find(|x| x.id == reply).unwrap();
    assert_eq!(
        (a.start.clone(), a.end.clone()),
        (b.start.clone(), b.end.clone())
    );
}

#[test]
fn a_reply_to_a_reply_joins_the_first_comments_thread() {
    let mut d = doc();
    let root = first(&mut d);
    let r1 = reply_comment(&mut d, root, "Eve", "E", None, "one").unwrap();
    let r2 = reply_comment(&mut d, r1, "Fay", "F", None, "two").unwrap();
    assert_eq!(d.comment_parent(r2), Some(root));
    assert_eq!(d.thread_ids(r2), [root, r1, r2]);
    assert!(can_reply_comment(&d, r2));
    assert!(!can_reply_comment(&d, 99));
    assert!(reply_comment(&mut d, 99, "X", "X", None, "t").is_none());
}

#[test]
fn resolving_works_on_the_whole_thread_and_back() {
    let mut d = doc();
    let root = first(&mut d);
    let r1 = reply_comment(&mut d, root, "Eve", "E", None, "one").unwrap();
    assert!(set_comment_resolved(&mut d, r1, true));
    assert!(d.comment_resolved(root) && d.comment_resolved(r1));
    assert!(
        !set_comment_resolved(&mut d, root, true),
        "already resolved"
    );
    // A reply added to a resolved thread is resolved too.
    let r2 = reply_comment(&mut d, root, "Fay", "F", None, "two").unwrap();
    assert!(d.comment_resolved(r2));
    assert!(set_comment_resolved(&mut d, root, false));
    assert!(!d.comment_resolved(root) && !d.comment_resolved(r1) && !d.comment_resolved(r2));
    // Back to the plain state: only replies have entries.
    assert!(d.threads.iter().all(|t| t.parent.is_some()));
    assert!(!set_comment_resolved(&mut d, 99, true));
    // A comment without replies can be resolved and has an entry.
    let lone = add_comment(&mut d, &at(1, 0), &at(1, 3), "Dee", "D", None, "x").unwrap();
    assert!(set_comment_resolved(&mut d, lone, true));
    assert!(d.comment_resolved(lone));
    assert!(set_comment_resolved(&mut d, lone, false));
    assert!(d.thread(lone).is_none());
}

#[test]
fn deleting_the_first_comment_deletes_its_replies_but_a_reply_goes_alone() {
    let mut d = doc();
    let root = first(&mut d);
    let r1 = reply_comment(&mut d, root, "Eve", "E", None, "one").unwrap();
    let r2 = reply_comment(&mut d, root, "Fay", "F", None, "two").unwrap();
    assert!(delete_comment(&mut d, r1));
    assert!(d.comment(r1).is_none() && d.comment(r2).is_some() && d.comment(root).is_some());
    assert_eq!(d.thread_ids(root), [root, r2]);
    assert!(!marks(&d, &Path::body(0)).contains(&Annotation::CommentStart(r1)));
    assert!(delete_comment(&mut d, root));
    assert!(d.comments.is_empty());
    assert!(d.threads.is_empty());
    assert!(marks(&d, &Path::body(0)).is_empty());
    assert_eq!(
        d.paragraph(&Path::body(0)).unwrap().runs.len(),
        2,
        "text runs merged back"
    );
}

#[test]
fn comments_can_be_made_in_notes_but_not_in_headers() {
    let mut d = doc();
    let note = |o| Pos::new(Path::in_story(StoryId::Footnote(1), 0), o);
    let head = |o| Pos::new(Path::in_story(StoryId::Marginal(0), 0), o);
    assert!(can_comment(&d, &note(0), &note(4)));
    assert!(!can_comment(&d, &head(0), &head(2)));
    assert!(!can_comment(&d, &note(0), &at(0, 2)), "two stories");
    let id = add_comment(&mut d, &note(0), &note(4), "Dee", "D", None, "in the note").unwrap();
    assert_eq!(
        marks(&d, &Path::in_story(StoryId::Footnote(1), 0)),
        [
            Annotation::CommentStart(id),
            Annotation::CommentEnd(id),
            Annotation::CommentReference(id)
        ]
    );
    let reply = reply_comment(&mut d, id, "Eve", "E", None, "yes").unwrap();
    assert!(
        marks(&d, &Path::in_story(StoryId::Footnote(1), 0))
            .contains(&Annotation::CommentStart(reply))
    );
    assert!(set_comment_text(&mut d, reply, "yes, really"));
    assert!(delete_comment(&mut d, id));
    assert!(marks(&d, &Path::in_story(StoryId::Footnote(1), 0)).is_empty());
    assert!(add_comment(&mut d, &head(0), &head(2), "Dee", "D", None, "no").is_none());
    let _ = MarginalKind::Header;
}
