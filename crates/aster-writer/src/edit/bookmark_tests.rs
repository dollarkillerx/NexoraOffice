//! Bookmarks: names, adding, moving, removing, and what edits do to them.

use std::sync::Arc;

use super::bookmark::{MAX_NAME, check_name, max_bookmark_id};
use super::*;
use crate::{Note, Story};

fn look() -> RunLook {
    RunLook::default()
}

fn text_para(text: &str) -> Paragraph {
    Paragraph {
        runs: vec![Run::text(text, look())],
        ..Paragraph::default()
    }
}

fn doc_of(texts: &[&str]) -> Document {
    Document {
        body: Story {
            blocks: texts
                .iter()
                .map(|t| Block::paragraph(text_para(t)))
                .collect(),
            part: None,
        },
        ..Document::default()
    }
}

fn at(block: usize, offset: usize) -> Pos {
    Pos::new(Path::body(block), offset)
}

#[test]
fn names_follow_word() {
    assert_eq!(check_name("Intro_2"), Ok(()));
    assert_eq!(check_name("_Toc123"), Ok(()));
    assert_eq!(check_name("章节一"), Ok(()));
    assert_eq!(check_name(""), Err(BookmarkError::Empty));
    assert_eq!(check_name("1a"), Err(BookmarkError::BadStart));
    assert_eq!(check_name("a b"), Err(BookmarkError::BadCharacter));
    assert_eq!(check_name("a-b"), Err(BookmarkError::BadCharacter));
    assert_eq!(check_name(&"a".repeat(MAX_NAME)), Ok(()));
    assert_eq!(
        check_name(&"a".repeat(MAX_NAME + 1)),
        Err(BookmarkError::TooLong)
    );
}

#[test]
fn a_bookmark_is_found_with_its_range() {
    let mut doc = doc_of(&["Hello world", "second"]);
    add_bookmark(&mut doc, "Greeting", &at(0, 6), &at(0, 11)).unwrap();
    let all = doc.bookmarks();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].name, "Greeting");
    assert_eq!(all[0].start, at(0, 6));
    assert_eq!(all[0].end, at(0, 11));
    assert!(!all[0].hidden);
    // The text is as it was.
    assert_eq!(doc.plain_text(), "Hello world\nsecond");
    // Either order, over paragraphs.
    add_bookmark(&mut doc, "Both", &at(1, 3), &at(0, 2)).unwrap();
    let both = doc.bookmark("both").unwrap();
    assert_eq!((both.start.clone(), both.end.clone()), (at(0, 2), at(1, 3)));
    assert_eq!(both.story, StoryId::Body);
}

#[test]
fn a_caret_gives_an_empty_bookmark() {
    let mut doc = doc_of(&["Hello world"]);
    add_bookmark(&mut doc, "Here", &at(0, 5), &at(0, 5)).unwrap();
    let here = doc.bookmark("Here").unwrap();
    assert_eq!(here.start, here.end);
    assert_eq!(here.start, at(0, 5));
}

#[test]
fn names_compare_without_case_and_a_name_that_exists_is_moved() {
    let mut doc = doc_of(&["alpha beta"]);
    add_bookmark(&mut doc, "Spot", &at(0, 0), &at(0, 5)).unwrap();
    add_bookmark(&mut doc, "SPOT", &at(0, 6), &at(0, 10)).unwrap();
    let all = doc.bookmarks();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].name, "SPOT");
    assert_eq!((all[0].start.offset, all[0].end.offset), (6, 10));
    assert!(doc.bookmark("spot").is_some());
}

#[test]
fn bad_names_and_ranges_change_nothing() {
    let mut doc = doc_of(&["alpha"]);
    add_bookmark(&mut doc, "Keep", &at(0, 0), &at(0, 2)).unwrap();
    let before = doc.clone();
    assert_eq!(
        add_bookmark(&mut doc, "9x", &at(0, 0), &at(0, 2)),
        Err(BookmarkError::BadStart)
    );
    assert_eq!(
        add_bookmark(&mut doc, "Keep", &at(7, 0), &at(0, 2)),
        Err(BookmarkError::NoRange)
    );
    let other = Pos::new(Path::in_story(StoryId::Marginal(3), 0), 0);
    assert_eq!(
        add_bookmark(&mut doc, "Keep", &at(0, 0), &other),
        Err(BookmarkError::NoRange)
    );
    assert_eq!(doc, before);
}

#[test]
fn removing_takes_the_markers_and_not_the_text() {
    let mut doc = doc_of(&["alpha beta"]);
    add_bookmark(&mut doc, "Spot", &at(0, 2), &at(0, 7)).unwrap();
    assert!(remove_bookmark(&mut doc, "spot"));
    assert!(doc.bookmarks().is_empty());
    assert!(!remove_bookmark(&mut doc, "spot"));
    assert_eq!(doc.plain_text(), "alpha beta");
    // The text runs are whole again.
    let p = doc.paragraph(&Path::body(0)).unwrap();
    assert_eq!(p.runs.len(), 1);
}

#[test]
fn hidden_names_are_flagged() {
    let mut doc = doc_of(&["alpha"]);
    add_bookmark(&mut doc, "_Toc100", &at(0, 0), &at(0, 5)).unwrap();
    add_bookmark(&mut doc, "Shown", &at(0, 0), &at(0, 5)).unwrap();
    let all = doc.bookmarks();
    assert!(all.iter().find(|b| b.name == "_Toc100").unwrap().hidden);
    assert!(!all.iter().find(|b| b.name == "Shown").unwrap().hidden);
}

#[test]
fn ids_do_not_repeat() {
    let mut doc = doc_of(&["alpha", "beta"]);
    add_bookmark(&mut doc, "One", &at(0, 0), &at(0, 2)).unwrap();
    add_bookmark(&mut doc, "Two", &at(1, 0), &at(1, 2)).unwrap();
    add_bookmark(&mut doc, "Three", &at(0, 3), &at(0, 4)).unwrap();
    let mut ids: Vec<i64> = doc.bookmarks().iter().map(|b| b.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 3);
    assert_eq!(max_bookmark_id(&doc), *ids.last().unwrap());
}

#[test]
fn a_bookmark_survives_edits_around_and_inside_it() {
    let mut doc = doc_of(&["alpha beta gamma"]);
    add_bookmark(&mut doc, "Mid", &at(0, 6), &at(0, 10)).unwrap();
    // Typing before it moves it along.
    insert_text(&mut doc, &at(0, 0), "XX", None);
    let b = doc.bookmark("Mid").unwrap();
    assert_eq!((b.start.offset, b.end.offset), (8, 12));
    // Typing inside it.
    insert_text(&mut doc, &at(0, 10), "--", None);
    let b = doc.bookmark("Mid").unwrap();
    assert_eq!((b.start.offset, b.end.offset), (8, 14));
    // Deleting a piece of it.
    delete(&mut doc, &at(0, 9), &at(0, 11));
    let b = doc.bookmark("Mid").unwrap();
    assert_eq!((b.start.offset, b.end.offset), (8, 12));
    // Deleting all of its text leaves an empty bookmark at the place.
    delete(&mut doc, &at(0, 7), &at(0, 13));
    let b = doc.bookmark("Mid").unwrap();
    assert_eq!(b.start, b.end);
    assert_eq!(doc.plain_text(), "XXalphagamma");
}

#[test]
fn a_bookmark_over_paragraphs_survives_a_join() {
    let mut doc = doc_of(&["alpha", "beta"]);
    add_bookmark(&mut doc, "Span", &at(0, 2), &at(1, 2)).unwrap();
    delete(&mut doc, &at(0, 5), &at(1, 0));
    let b = doc.bookmark("Span").unwrap();
    assert_eq!(b.start, at(0, 2));
    assert_eq!(b.end, at(0, 7));
}

#[test]
fn bookmarks_are_in_any_story() {
    let mut doc = doc_of(&["body"]);
    doc.marginals.push(Arc::new(Story {
        blocks: vec![Block::paragraph(text_para("header text"))],
        part: None,
    }));
    doc.footnotes.notes.push(Note {
        id: 1,
        blocks: vec![Block::paragraph(text_para("note text"))],
    });
    let header = |o| Pos::new(Path::in_story(StoryId::Marginal(0), 0), o);
    let note = |o| Pos::new(Path::in_story(StoryId::Footnote(1), 0), o);
    add_bookmark(&mut doc, "InHeader", &header(0), &header(6)).unwrap();
    add_bookmark(&mut doc, "InNote", &note(1), &note(4)).unwrap();
    let h = doc.bookmark("inheader").unwrap();
    assert_eq!(h.story, StoryId::Marginal(0));
    assert_eq!((h.start, h.end), (header(0), header(6)));
    let n = doc.bookmark("innote").unwrap();
    assert_eq!(n.story, StoryId::Footnote(1));
    // A range over two stories is refused.
    assert_eq!(
        add_bookmark(&mut doc, "Across", &at(0, 0), &note(2)),
        Err(BookmarkError::NoRange)
    );
    // Removing one leaves the other.
    assert!(remove_bookmark(&mut doc, "InHeader"));
    assert!(doc.bookmark("InNote").is_some());
}

#[test]
fn a_bookmark_does_not_change_what_the_text_says() {
    let mut doc = doc_of(&["alpha beta"]);
    let before = doc.plain_text();
    add_bookmark(&mut doc, "Spot", &at(0, 2), &at(0, 7)).unwrap();
    assert_eq!(doc.plain_text(), before);
    assert_eq!(doc.paragraph(&Path::body(0)).unwrap().len(), before.len());
}
