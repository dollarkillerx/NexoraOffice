//! Nested text boxes number the boxes of a story in pre-order: what is kept
//! across an edit by a box's number or anchor must follow.

use std::sync::Arc;

use super::*;
use crate::track::{ChangeKind, Reviewer};
use crate::{Drawing, DrawingContent, Inline, OBJECT, Paragraph, Run, RunLook, Story, TextBox};

fn ann() -> Reviewer {
    Reviewer::new("Ann", Some("2024-05-01T09:30:00Z"))
}

fn boxed(blocks: Vec<Block>) -> Run {
    let content = DrawingContent::TextBox(TextBox {
        blocks,
        fill: None,
        line: None,
        insets: [0; 4],
        autofit: false,
        shape: None,
        direction: Default::default(),
    });
    Run::object(
        Inline::Drawing(Arc::new(Drawing {
            size: (1_800_000, 900_000),
            content,
            float: None,
            alt: None,
            vml: false,
        })),
        RunLook::default(),
    )
}

fn para(runs: Vec<Run>) -> Block {
    Block::paragraph(Paragraph {
        runs,
        ..Paragraph::default()
    })
}

fn text(s: &str) -> Run {
    Run::text(s, RunLook::default())
}

/// "head [A] tail" where A holds "inner [B]!" and B holds "deep", then
/// "second [C]" where C holds "third".
fn nested() -> Document {
    let b = boxed(vec![para(vec![text("deep")])]);
    let a = boxed(vec![para(vec![text("inner "), b, text("!")])]);
    let c = boxed(vec![para(vec![text("third")])]);
    Document {
        body: Story {
            blocks: vec![
                para(vec![text("head "), a, text(" tail")]),
                para(vec![text("second "), c]),
            ],
            part: None,
        },
        ..Document::default()
    }
}

/// The text of each box, in the order of the numbers.
fn boxes(d: &Document) -> Vec<String> {
    d.text_box_sites()
        .iter()
        .map(|site| {
            d.paragraphs_in(site.id)
                .iter()
                .map(|(_, p)| p.text())
                .collect::<Vec<_>>()
                .join("/")
                .replace(OBJECT, "")
        })
        .collect()
}

fn type_in_box(d: &mut Document, nth: usize, word: &str) {
    let story = d.text_box_sites()[nth].id;
    let at = d.story_start(story).unwrap();
    insert_text(d, &at, word, None);
}

#[test]
fn boxes_in_boxes_are_numbered_in_pre_order_and_typing_goes_into_each() {
    let mut d = nested();
    assert_eq!(boxes(&d), ["inner !", "deep", "third"]);
    for (nth, word) in [(0, "1"), (1, "2"), (2, "3")] {
        type_in_box(&mut d, nth, word);
    }
    assert_eq!(boxes(&d), ["1inner !", "2deep", "3third"]);
}

#[test]
fn deleting_the_first_box_while_tracking_renumbers_nothing_that_is_kept() {
    let mut original = nested();
    for (nth, word) in [(0, "1"), (1, "2"), (2, "3")] {
        type_in_box(&mut original, nth, word);
    }
    // A comment in the inner box and a bookmark in the last one.
    let deep = original.text_box_sites()[1].id;
    let from = original.story_start(deep).unwrap();
    let to = Pos::new(from.path.clone(), 3);
    let comment = add_comment(&mut original, &from, &to, "Bob", "B", None, "note");
    assert!(comment.is_some(), "a comment can be put in a nested box");
    let third = original.text_box_sites()[2].id;
    let from = original.story_start(third).unwrap();
    let to = Pos::new(from.path.clone(), 3);
    assert!(add_bookmark(&mut original, "Mine", &from, &to).is_ok());

    // Delete box A (the first) with tracking.
    let mut d = original.clone();
    let site = d.text_box_sites()[0].clone();
    record::delete(
        &mut d,
        Some(&ann()),
        &Pos::new(site.host.clone(), site.offset),
        &Pos::new(site.host.clone(), site.offset + OBJECT.len()),
    );
    // Box A is held by the deletion; the one after it is the first now.
    assert_eq!(boxes(&d), ["3third"]);
    assert!(d.changes().iter().any(|c| c.kind == ChangeKind::Deleted));
    // The bookmark in the box that is left follows the number.
    let marks = d.bookmarks();
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].story, d.text_box_sites()[0].id);
    // Typing into the box that is left.
    let mut typed = d.clone();
    type_in_box(&mut typed, 0, "Z");
    assert_eq!(boxes(&typed), ["Z3third"]);
    // Rejecting puts all three back, with what was typed into the last.
    let mut expected = original.clone();
    type_in_box(&mut expected, 2, "Z");
    let mut rejected = typed.clone();
    reject_all(&mut rejected);
    assert_eq!(boxes(&rejected), ["1inner !", "2deep", "Z3third"]);
    assert!(same_content(&rejected, &expected));
    assert!(!rejected.has_changes());
    assert_eq!(
        rejected.bookmarks()[0].story,
        rejected.text_box_sites()[2].id
    );
    assert_eq!(rejected.comment_anchors().len(), 1);
    assert_eq!(
        rejected.comment_anchors()[0].start.path.story,
        rejected.text_box_sites()[1].id
    );
    // Accepting takes A and B away for good; C is the only box.
    let mut accepted = typed.clone();
    accept_all(&mut accepted);
    assert_eq!(boxes(&accepted), ["Z3third"]);
    assert!(!accepted.has_changes());
    assert!(accepted.comment_anchors().is_empty());
    assert_eq!(
        accepted.bookmarks()[0].story,
        accepted.text_box_sites()[0].id
    );
}
