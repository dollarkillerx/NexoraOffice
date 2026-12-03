//! Bookmarks between blocks (kept as `Paragraph::lead`), and typing over the
//! whole text of a bookmark.

use super::bookmark::max_bookmark_id;
use super::*;
use crate::track::Annotation;
use crate::{Story, StoryId};

fn para(text: &str) -> Paragraph {
    Paragraph {
        runs: vec![Run::text(text, RunLook::default())],
        ..Paragraph::default()
    }
}

fn doc_of(paragraphs: Vec<Paragraph>) -> Document {
    Document {
        body: Story {
            blocks: paragraphs.into_iter().map(Block::paragraph).collect(),
            part: None,
        },
        ..Document::default()
    }
}

fn at(block: usize, offset: usize) -> Pos {
    Pos::new(Path::body(block), offset)
}

fn start(id: i64, name: &str) -> Annotation {
    Annotation::BookmarkStart {
        id,
        name: name.into(),
    }
}

/// Three paragraphs; a bookmark `Between` stands before the second and ends
/// before the third, `_Toc1` stands before the third and ends in it.
fn sample() -> Document {
    let mut doc = doc_of(vec![para("one"), para("two"), para("three")]);
    doc.paragraph_mut(&at(1, 0).path).unwrap().lead = vec![start(7, "Between")];
    let third = doc.paragraph_mut(&at(2, 0).path).unwrap();
    third.lead = vec![Annotation::BookmarkEnd(7), start(8, "_Toc1")];
    let mut end = Run::object(Inline::Marker, RunLook::default());
    end.annotation = Some(Annotation::BookmarkEnd(8));
    third.runs.push(end);
    doc
}

#[test]
fn bookmarks_between_blocks_are_listed_where_the_next_paragraph_starts() {
    let doc = sample();
    let all = doc.bookmarks();
    assert_eq!(all.len(), 2);
    let between = doc.bookmark("between").unwrap();
    assert_eq!(
        (between.start.clone(), between.end.clone()),
        (at(1, 0), at(2, 0))
    );
    assert!(between.between_blocks && !between.hidden);
    let toc = doc.bookmark("_Toc1").unwrap();
    assert_eq!(toc.start, at(2, 0));
    assert_eq!(toc.end, at(2, 5));
    assert!(toc.hidden && toc.between_blocks);
    assert_eq!(max_bookmark_id(&doc), 8);
}

#[test]
fn a_bookmark_between_blocks_is_not_changed_here() {
    let mut doc = sample();
    let before = doc.clone();
    assert!(!remove_bookmark(&mut doc, "Between"));
    assert_eq!(
        add_bookmark(&mut doc, "BETWEEN", &at(0, 0), &at(0, 3)),
        Err(BookmarkError::BetweenBlocks)
    );
    assert_eq!(doc, before);
    // Another name is free.
    assert_eq!(add_bookmark(&mut doc, "Mine", &at(0, 0), &at(0, 3)), Ok(()));
    assert_eq!(doc.bookmarks().len(), 3);
}

#[test]
fn splitting_a_paragraph_keeps_the_markers_before_its_first_half_only() {
    let mut doc = sample();
    split_paragraph(&mut doc, &at(2, 2));
    assert_eq!(doc.paragraph(&at(2, 0).path).unwrap().lead.len(), 2);
    assert!(doc.paragraph(&at(3, 0).path).unwrap().lead.is_empty());
    // Pasted copies carry none.
    let copy = fragment(&doc, &at(1, 0), &at(2, 3));
    assert!(
        copy.iter()
            .filter_map(Block::as_paragraph)
            .all(|p| p.lead.is_empty())
    );
}

fn doc_with_bookmark() -> Document {
    let mut doc = doc_of(vec![para("a word here")]);
    add_bookmark(&mut doc, "Word", &at(0, 2), &at(0, 6)).unwrap();
    doc
}

#[test]
fn typing_over_the_whole_text_of_a_bookmark_deletes_it() {
    let mut doc = doc_with_bookmark();
    assert_eq!(remove_covered(&mut doc, &at(0, 2), &at(0, 6)), 1);
    assert!(doc.bookmarks().is_empty());
    assert_eq!(doc.plain_text(), "a word here");
    // A selection that is wider takes it too, in either order.
    let mut doc = doc_with_bookmark();
    assert_eq!(remove_covered(&mut doc, &at(0, 11), &at(0, 0)), 1);
    assert!(doc.bookmarks().is_empty());
}

#[test]
fn a_selection_of_part_of_the_bookmark_or_inside_it_leaves_it() {
    for (from, to) in [(2, 5), (3, 6), (3, 4), (0, 4), (4, 11)] {
        let mut doc = doc_with_bookmark();
        assert_eq!(remove_covered(&mut doc, &at(0, from), &at(0, to)), 0);
        assert_eq!(doc.bookmarks().len(), 1);
    }
    // A caret covers nothing.
    let mut doc = doc_with_bookmark();
    assert_eq!(remove_covered(&mut doc, &at(0, 3), &at(0, 3)), 0);
}

#[test]
fn an_empty_bookmark_inside_the_selection_goes_too_but_not_between_blocks() {
    let mut doc = doc_of(vec![para("abcdef"), para("ghi")]);
    add_bookmark(&mut doc, "Place", &at(0, 3), &at(0, 3)).unwrap();
    doc.paragraph_mut(&at(1, 0).path).unwrap().lead =
        vec![start(40, "Lead"), Annotation::BookmarkEnd(40)];
    assert_eq!(remove_covered(&mut doc, &at(0, 0), &at(1, 3)), 1);
    let names: Vec<_> = doc.bookmarks().into_iter().map(|b| b.name).collect();
    assert_eq!(names, ["Lead"]);
    // A selection in another story reaches nothing here.
    let mut doc = doc_with_bookmark();
    let elsewhere = Pos::new(Path::in_story(StoryId::Footnote(1), 0), 0);
    assert_eq!(remove_covered(&mut doc, &elsewhere, &elsewhere), 0);
}
