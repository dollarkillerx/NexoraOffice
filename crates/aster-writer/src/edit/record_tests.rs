//! Editing with change tracking on, and comments.

use std::sync::Arc;

use super::*;
use crate::track::{ChangeKind, Reviewer};
use crate::{Annotation, Block, Comment, Story};

fn look() -> RunLook {
    RunLook::default()
}

fn plain(text: &str) -> Run {
    Run::text(text, look())
}

fn doc(texts: &[&str]) -> Document {
    Document {
        body: Story {
            blocks: texts
                .iter()
                .map(|t| {
                    Block::paragraph(Paragraph {
                        runs: if t.is_empty() { vec![] } else { vec![plain(t)] },
                        ..Paragraph::default()
                    })
                })
                .collect(),
            part: None,
        },
        ..Document::default()
    }
}

fn at(block: usize, offset: usize) -> Pos {
    Pos::new(Path::body(block), offset)
}

fn ann() -> Reviewer {
    Reviewer::new("Ann", Some("2024-05-01T09:30:00Z"))
}

fn bob() -> Reviewer {
    Reviewer::new("Bob", Some("2024-05-02T10:00:00Z"))
}

fn texts(d: &Document) -> Vec<String> {
    d.paragraphs().iter().map(|(_, p)| p.text()).collect()
}

fn rejected(d: &Document) -> Vec<String> {
    let mut c = d.clone();
    reject_all(&mut c);
    texts(&c)
}

fn accepted(d: &Document) -> Vec<String> {
    let mut c = d.clone();
    accept_all(&mut c);
    texts(&c)
}

fn deleted_text(p: &Paragraph) -> Vec<String> {
    p.runs
        .iter()
        .filter_map(|r| match &r.annotation {
            Some(Annotation::Deleted(d)) => Some(d.runs.iter().map(|r| r.text.as_str()).collect()),
            _ => None,
        })
        .collect()
}

fn body(d: &Document, block: usize) -> &Paragraph {
    d.paragraph(&Path::body(block)).unwrap()
}

#[test]
fn typing_is_a_tracked_insertion_and_continues() {
    let mut d = doc(&["hello world"]);
    let who = ann();
    let mut pos = at(0, 5);
    for c in [",", " ", "dear"] {
        pos = record::insert_text(&mut d, Some(&who), &pos, c, None);
    }
    assert_eq!(texts(&d), ["hello, dear world"]);
    let ins: Vec<_> = body(&d, 0)
        .runs
        .iter()
        .filter(|r| matches!(r.annotation, Some(Annotation::Inserted(_))))
        .collect();
    assert_eq!(ins.len(), 1);
    assert_eq!(ins[0].text, ", dear");
    let changes = d.changes();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].kind, ChangeKind::Inserted);
    assert_eq!(changes[0].author.as_deref(), Some("Ann"));
    assert_eq!(rejected(&d), ["hello world"]);
    assert_eq!(accepted(&d), ["hello, dear world"]);
}

#[test]
fn typing_with_no_reviewer_is_not_recorded() {
    let mut d = doc(&["abc"]);
    record::insert_text(&mut d, None, &at(0, 1), "X", None);
    assert!(!d.has_changes());
    assert_eq!(texts(&d), ["aXbc"]);
}

#[test]
fn text_typed_in_another_reviewers_insertion_is_a_new_insertion() {
    let mut d = doc(&["abcdef"]);
    record::insert_text(&mut d, Some(&ann()), &at(0, 3), "XY", None);
    record::insert_text(&mut d, Some(&bob()), &at(0, 4), "Z", None);
    assert_eq!(texts(&d), ["abcXZYdef"]);
    let authors: Vec<_> = d
        .changes()
        .iter()
        .map(|c| c.author.clone().unwrap().to_string())
        .collect();
    assert_eq!(authors, ["Ann", "Bob", "Ann"]);
    let ids: Vec<i64> = body(&d, 0)
        .runs
        .iter()
        .filter_map(|r| match &r.annotation {
            Some(Annotation::Inserted(c)) => Some(c.id),
            _ => None,
        })
        .collect();
    assert_eq!(ids.len(), 3);
    assert_ne!(ids[0], ids[1]);
    assert_eq!(rejected(&d), ["abcdef"]);
}

#[test]
fn deleting_text_keeps_it_as_a_tracked_deletion() {
    let mut d = doc(&["one two three"]);
    let caret = record::delete(&mut d, Some(&ann()), &at(0, 4), &at(0, 8));
    assert_eq!(caret, at(0, 4));
    assert_eq!(texts(&d), ["one three"]);
    assert_eq!(deleted_text(body(&d, 0)), ["two "]);
    assert_eq!(rejected(&d), ["one two three"]);
    assert_eq!(accepted(&d), ["one three"]);
}

#[test]
fn deleting_your_own_insertion_removes_it_outright() {
    let mut d = doc(&["abc"]);
    let who = ann();
    record::insert_text(&mut d, Some(&who), &at(0, 3), "XYZ", None);
    record::delete(&mut d, Some(&who), &at(0, 4), &at(0, 6));
    assert_eq!(texts(&d), ["abcX"]);
    assert!(deleted_text(body(&d, 0)).is_empty());
    // Over a mixture: the original text is a deletion, the insertion goes.
    record::delete(&mut d, Some(&who), &at(0, 2), &at(0, 4));
    assert_eq!(texts(&d), ["ab"]);
    assert_eq!(deleted_text(body(&d, 0)), ["c"]);
    assert_eq!(rejected(&d), ["abc"]);
}

#[test]
fn deleting_another_reviewers_insertion_is_a_deletion_inside_it() {
    let mut d = doc(&["abc"]);
    record::insert_text(&mut d, Some(&ann()), &at(0, 3), "XYZ", None);
    record::delete(&mut d, Some(&bob()), &at(0, 4), &at(0, 5));
    assert_eq!(texts(&d), ["abcXZ"]);
    // Everything rejected: Ann's insertion goes, with what was deleted in it.
    assert_eq!(rejected(&d), ["abc"]);
    // The caret in Ann's insertion rejects it, and the deletion with it.
    let mut c = d.clone();
    let caret = at(0, 4);
    assert_eq!(reject_in(&mut c, &caret, &caret), 2);
    assert_eq!(texts(&c), ["abc"]);
    // Only Bob's deletion: with Ann's runs no longer insertions there is
    // nothing else to touch, and rejecting brings Y back as her insertion.
    let mut e = doc(&["abc"]);
    record::insert_text(&mut e, Some(&ann()), &at(0, 3), "XYZ", None);
    record::delete(&mut e, Some(&bob()), &at(0, 4), &at(0, 5));
    let p = e.paragraph_mut(&Path::body(0)).unwrap();
    for run in &mut p.runs {
        if matches!(run.annotation, Some(Annotation::Inserted(_))) {
            run.annotation = None;
        }
    }
    reject_in(&mut e, &at(0, 0), &at(0, 5));
    assert_eq!(texts(&e), ["abcXYZ"]);
    let p = e.paragraph(&Path::body(0)).unwrap();
    assert!(p.runs.iter().any(|r| matches!(&r.annotation, Some(Annotation::Inserted(c)) if &*c.author == "Ann" && r.text == "Y")));
    assert_eq!(accepted(&d), ["abcXZ"]);
}

#[test]
fn backspace_goes_over_deleted_text() {
    let mut d = doc(&["abcdef"]);
    let who = ann();
    let mut caret = at(0, 4);
    for _ in 0..2 {
        caret = record::delete_backward(&mut d, Some(&who), &caret);
    }
    assert_eq!(caret, at(0, 2));
    assert_eq!(texts(&d), ["abef"]);
    // One deletion marker: the two were joined.
    assert_eq!(deleted_text(body(&d, 0)), ["cd"]);
    // Delete forward from there skips what is deleted.
    let caret = record::delete_forward(&mut d, Some(&who), &caret);
    assert_eq!(caret, at(0, 2));
    assert_eq!(texts(&d), ["abf"]);
    assert_eq!(deleted_text(body(&d, 0)), ["cde"]);
    assert_eq!(rejected(&d), ["abcdef"]);
}

#[test]
fn enter_marks_the_mark_inserted_and_reject_joins() {
    let mut d = doc(&["abcdef"]);
    let at_new = record::split_paragraph(&mut d, Some(&ann()), &at(0, 3));
    assert_eq!(at_new, at(1, 0));
    assert_eq!(texts(&d), ["abc", "def"]);
    assert!(body(&d, 0).changes.inserted_mark.is_some());
    assert!(body(&d, 1).changes.is_none());
    assert_eq!(rejected(&d), ["abcdef"]);
    assert_eq!(accepted(&d), ["abc", "def"]);
}

#[test]
fn typing_with_newlines_inserts_paragraphs() {
    let mut d = doc(&["abcdef"]);
    let end = record::insert_text(&mut d, Some(&ann()), &at(0, 3), "X\nY\nZ", None);
    assert_eq!(texts(&d), ["abcX", "Y", "Zdef"]);
    assert_eq!(end, at(2, 1));
    let kinds: Vec<_> = d.changes().iter().map(|c| c.kind).collect();
    assert_eq!(
        kinds,
        [
            ChangeKind::Inserted,
            ChangeKind::MarkInserted,
            ChangeKind::Inserted,
            ChangeKind::MarkInserted,
            ChangeKind::Inserted
        ]
    );
    assert_eq!(rejected(&d), ["abcdef"]);
    assert_eq!(accepted(&d), ["abcX", "Y", "Zdef"]);
}

#[test]
fn backspace_at_the_start_deletes_the_previous_mark() {
    let mut d = doc(&["abc", "def"]);
    let who = ann();
    let caret = record::delete_backward(&mut d, Some(&who), &at(1, 0));
    assert_eq!(caret, at(0, 3));
    assert_eq!(texts(&d), ["abc", "def"]);
    assert!(body(&d, 0).changes.deleted_mark.is_some());
    // A second Backspace at the start only moves across the deleted mark.
    let caret = record::delete_backward(&mut d, Some(&who), &at(1, 0));
    assert_eq!(caret, at(0, 3));
    assert_eq!(d.changes().len(), 1);
    assert_eq!(rejected(&d), ["abc", "def"]);
    assert_eq!(accepted(&d), ["abcdef"]);
    // Delete at the end does the same the other way round.
    let mut d = doc(&["abc", "def"]);
    let caret = record::delete_forward(&mut d, Some(&who), &at(0, 3));
    assert_eq!(caret, at(0, 3));
    assert!(body(&d, 0).changes.deleted_mark.is_some());
    let caret = record::delete_forward(&mut d, Some(&who), &at(0, 3));
    assert_eq!(caret, at(1, 0));
}

#[test]
fn deleting_your_own_paragraph_mark_joins_for_real() {
    let mut d = doc(&["abcdef"]);
    let who = ann();
    record::split_paragraph(&mut d, Some(&who), &at(0, 3));
    let caret = record::delete_backward(&mut d, Some(&who), &at(1, 0));
    assert_eq!(caret, at(0, 3));
    assert_eq!(texts(&d), ["abcdef"]);
    assert!(!d.has_changes());
}

#[test]
fn deleting_across_paragraphs_marks_the_marks() {
    let mut d = doc(&["one two", "three", "four five"]);
    record::delete(&mut d, Some(&ann()), &at(0, 4), &at(2, 5));
    assert_eq!(texts(&d), ["one ", "", "five"]);
    assert!(body(&d, 0).changes.deleted_mark.is_some());
    assert!(body(&d, 1).changes.deleted_mark.is_some());
    assert!(body(&d, 2).changes.deleted_mark.is_none());
    assert_eq!(rejected(&d), ["one two", "three", "four five"]);
    assert_eq!(accepted(&d), ["one five"]);
}

#[test]
fn typing_over_a_selection_replaces_it() {
    let mut d = doc(&["one two three"]);
    let who = ann();
    let at_start = record::delete(&mut d, Some(&who), &at(0, 4), &at(0, 7));
    record::insert_text(&mut d, Some(&who), &at_start, "2", None);
    assert_eq!(texts(&d), ["one 2 three"]);
    assert_eq!(rejected(&d), ["one two three"]);
    assert_eq!(accepted(&d), ["one 2 three"]);
}

#[test]
fn pasting_a_fragment_is_an_insertion() {
    let mut d = doc(&["abc", "xyz"]);
    let blocks = fragment(&d, &at(1, 0), &at(1, 3));
    let two = vec![blocks[0].clone(), blocks[0].clone()];
    let end = record::insert_fragment(&mut d, Some(&ann()), &at(0, 1), &two);
    assert_eq!(texts(&d), ["axyz", "xyzbc", "xyz"]);
    assert_eq!(end, at(1, 3));
    assert_eq!(rejected(&d), ["abc", "xyz"]);
}

#[test]
fn objects_are_removed_and_markers_stay() {
    let mut d = doc(&["ab"]);
    {
        let p = d.paragraph_mut(&Path::body(0)).unwrap();
        let mut marker = Run::object(Inline::Marker, look());
        marker.annotation = Some(Annotation::CommentStart(1));
        p.runs.insert(1, marker);
        p.runs.insert(0, Run::object(Inline::Tab, look()));
    }
    record::delete(&mut d, Some(&ann()), &at(0, 0), &at(0, 3));
    let p = body(&d, 0);
    assert_eq!(p.text(), "");
    assert!(
        p.runs
            .iter()
            .any(|r| matches!(r.annotation, Some(Annotation::CommentStart(1))))
    );
    assert_eq!(rejected(&d), ["\tab"]);
}

#[test]
fn ids_are_above_every_id_in_the_document() {
    let mut d = doc(&["abc"]);
    d.paragraph_mut(&Path::body(0))
        .unwrap()
        .changes
        .inserted_mark = Some(Arc::new(crate::Change {
        id: 41,
        author: Arc::from("Zed"),
        date: None,
        moved: false,
    }));
    record::insert_text(&mut d, Some(&ann()), &at(0, 0), "x", None);
    assert_eq!(record::max_change_id(&d), 42);
}

// --- comments ---------------------------------------------------------------

#[test]
fn a_comment_is_added_to_a_range_and_found() {
    let mut d = doc(&["one two three"]);
    let id = add_comment(
        &mut d,
        &at(0, 4),
        &at(0, 7),
        "Dee",
        "D",
        Some("2024-05-01T09:30:00Z"),
        "check this\nplease",
    )
    .unwrap();
    assert_eq!(id, 0);
    assert_eq!(texts(&d), ["one two three"]);
    let anchors = d.comment_anchors();
    assert_eq!(anchors.len(), 1);
    assert_eq!(
        (anchors[0].start.clone(), anchors[0].end.clone()),
        (at(0, 4), at(0, 7))
    );
    let c = d.comment(id).unwrap();
    assert_eq!(c.paragraphs, ["check this", "please"]);
    assert_eq!(c.initials, "D");
    // Another comment gets another id; on a point, and across paragraphs.
    let mut d2 = doc(&["abc", "def"]);
    let a = add_comment(&mut d2, &at(0, 3), &at(0, 3), "X", "X", None, "point").unwrap();
    let b = add_comment(&mut d2, &at(0, 1), &at(1, 2), "X", "X", None, "span").unwrap();
    assert_eq!((a, b), (0, 1));
    let anchors = d2.comment_anchors();
    assert_eq!(anchors.len(), 2);
    let span = anchors.iter().find(|x| x.id == b).unwrap();
    assert_eq!((span.start.clone(), span.end.clone()), (at(0, 1), at(1, 2)));
    let point = anchors.iter().find(|x| x.id == a).unwrap();
    assert_eq!(
        (point.start.clone(), point.end.clone()),
        (at(0, 3), at(0, 3))
    );
}

#[test]
fn a_comment_at_the_end_of_a_paragraph_has_its_markers_in_order() {
    let mut d = doc(&["abc"]);
    let id = add_comment(&mut d, &at(0, 3), &at(0, 3), "X", "X", None, "t").unwrap();
    let marks: Vec<_> = body(&d, 0)
        .runs
        .iter()
        .filter_map(|r| r.annotation.clone())
        .collect();
    assert_eq!(
        marks,
        [
            Annotation::CommentStart(id),
            Annotation::CommentEnd(id),
            Annotation::CommentReference(id)
        ]
    );
}

#[test]
fn a_comment_can_be_changed_and_deleted() {
    let mut d = doc(&["one two"]);
    let id = add_comment(&mut d, &at(0, 0), &at(0, 3), "Dee", "D", None, "first").unwrap();
    assert!(set_comment_text(&mut d, id, "second"));
    assert!(!set_comment_text(&mut d, id, "second"));
    assert!(!set_comment_text(&mut d, id + 5, "x"));
    assert_eq!(d.comment(id).unwrap().text(), "second");
    assert!(delete_comment(&mut d, id));
    assert!(d.comments.is_empty());
    assert!(d.comment_anchors().is_empty());
    assert!(body(&d, 0).runs.iter().all(|r| r.annotation.is_none()));
    assert!(!delete_comment(&mut d, id));
    // Rich comments are not edited.
    let id = add_comment(&mut d, &at(0, 0), &at(0, 3), "Dee", "D", None, "x").unwrap();
    d.comments[0] = Arc::new(Comment {
        rich: true,
        ..(*d.comments[0]).clone()
    });
    assert!(!can_edit_comment(&d, id));
    assert!(!set_comment_text(&mut d, id, "y"));
}

#[test]
fn comments_are_for_the_body() {
    let mut d = doc(&["abc"]);
    let there = Pos::new(Path::in_story(crate::StoryId::Footnote(1), 0), 0);
    assert!(add_comment(&mut d, &there, &there, "X", "X", None, "t").is_none());
}
