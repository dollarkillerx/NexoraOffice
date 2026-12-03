//! Tests of the places where the parts of Writer batch 7 meet.

use super::*;
use crate::track::{ChangeKind, Reviewer};
use crate::{Paragraph, Run, RunLook, Story};

fn ann() -> Reviewer {
    Reviewer::new("Ann", Some("2024-05-01T09:30:00Z"))
}

fn doc_of(texts: &[&str]) -> Document {
    Document {
        body: Story {
            blocks: texts
                .iter()
                .map(|t| {
                    Block::paragraph(Paragraph {
                        runs: vec![Run::text(*t, RunLook::default())],
                        ..Paragraph::default()
                    })
                })
                .collect(),
            part: None,
        },
        ..Document::default()
    }
}

fn kinds(d: &Document) -> Vec<ChangeKind> {
    d.changes().into_iter().map(|c| c.kind).collect()
}

/// "alpha", a 2 by 2 table with a word in each cell, "beta".
fn doc_with_table() -> Document {
    let mut d = doc_of(&["alpha", "beta"]);
    record::insert_table(&mut d, None, &Pos::new(Path::body(1), 0), 2, 2, 6000);
    for (r, c, word) in [
        (0, 0, "one"),
        (0, 1, "two"),
        (1, 0, "three"),
        (1, 1, "four"),
    ] {
        let at = Pos::new(Path::body(1).cell_block(r, c, 0), 0);
        insert_text(&mut d, &at, word, None);
    }
    d
}

fn cell(r: usize, c: usize) -> Pos {
    Pos::new(Path::body(1).cell_block(r, c, 0), 0)
}

#[test]
fn a_table_deleted_while_tracking_is_one_change_that_accepts_and_rejects_whole() {
    let original = doc_with_table();
    assert!(record::can_delete_table(
        &original,
        Some(&ann()),
        &cell(0, 1)
    ));
    let mut d = original.clone();
    let caret = record::delete_table(&mut d, Some(&ann()), &cell(1, 1));
    assert!(d.body.blocks[1].as_table().is_some(), "the table stays");
    assert!(d.paragraph(&caret.path).is_some());
    // One entry for the user, wherever the text and marks are.
    assert_eq!(kinds(&d), [ChangeKind::TableDeleted]);
    assert!(
        d.body.blocks[1]
            .as_table()
            .unwrap()
            .rows
            .iter()
            .all(|r| r.deleted.is_some())
    );
    // Accepting from one cell removes the whole table.
    let mut accepted = d.clone();
    assert!(accept_in(&mut accepted, &cell(1, 0), &cell(1, 0)) > 0);
    assert!(accepted.body.blocks.iter().all(|b| b.as_table().is_none()));
    assert!(!accepted.has_changes());
    let texts: Vec<String> = accepted
        .paragraphs()
        .iter()
        .map(|(_, p)| p.text())
        .collect();
    assert_eq!(texts, ["alpha", "beta"]);
    // Rejecting from another cell brings back every row and word.
    let mut rejected = d.clone();
    assert!(reject_in(&mut rejected, &cell(0, 1), &cell(0, 1)) > 0);
    assert!(same_content(&rejected, &original));
    assert!(!rejected.has_changes());
    // A selection over a part of the table takes all of it too.
    let mut rejected = d.clone();
    assert!(reject_in(&mut rejected, &cell(0, 0), &cell(0, 1)) > 0);
    assert!(same_content(&rejected, &original));
    // Accept all and reject all.
    let mut accepted = d.clone();
    accept_all(&mut accepted);
    assert!(accepted.body.blocks.iter().all(|b| b.as_table().is_none()));
    let mut rejected = d.clone();
    reject_all(&mut rejected);
    assert!(same_content(&rejected, &original));
    // A range in the paragraph before the table leaves the table alone.
    let mut other = d.clone();
    accept_in(
        &mut other,
        &Pos::new(Path::body(0), 0),
        &Pos::new(Path::body(0), 3),
    );
    assert!(other.body.blocks[1].as_table().is_some());
    assert_eq!(kinds(&other), [ChangeKind::TableDeleted]);
    // Without tracking the table is simply gone.
    let mut plain = original.clone();
    record::delete_table(&mut plain, None, &cell(0, 0));
    assert!(plain.body.blocks.iter().all(|b| b.as_table().is_none()));
}

#[test]
fn a_table_with_something_a_deletion_cannot_keep_is_not_deleted_while_tracking() {
    let mut original = doc_with_table();
    // A footnote reference in a cell.
    let at = cell(1, 0);
    let note = {
        let p = original.paragraph_mut(&at.path).unwrap();
        let mut run = Run::object(Inline::Footnote(1), RunLook::default());
        run.text = crate::OBJECT.to_owned();
        p.runs.push(run);
        p.len()
    };
    assert!(note > 0);
    assert!(!record::can_delete_table(
        &original,
        Some(&ann()),
        &cell(0, 0)
    ));
    assert!(record::can_delete_table(&original, None, &cell(0, 0)));
    let mut d = original.clone();
    let caret = record::delete_table(&mut d, Some(&ann()), &cell(0, 0));
    assert_eq!(caret, cell(0, 0));
    assert!(same_content(&d, &original));
    assert!(!d.has_changes());
}

#[test]
fn a_table_the_reviewer_made_is_removed_outright_when_deleted_while_tracking() {
    let original = doc_of(&["alpha", "beta"]);
    let mut d = original.clone();
    let caret = record::insert_table(
        &mut d,
        Some(&ann()),
        &Pos::new(Path::body(1), 0),
        2,
        2,
        6000,
    );
    record::delete_table(&mut d, Some(&ann()), &caret);
    assert!(d.body.blocks.iter().all(|b| b.as_table().is_none()));
    assert!(same_content(&d, &original));
    assert!(!d.has_changes());
}

#[test]
fn text_typed_into_a_new_table_stays_inside_its_one_change() {
    let original = doc_of(&["alpha", "beta"]);
    let mut d = original.clone();
    let caret = record::insert_table(
        &mut d,
        Some(&ann()),
        &Pos::new(Path::body(1), 0),
        2,
        2,
        6000,
    );
    let end = record::insert_text(&mut d, Some(&ann()), &caret, "cell one", None);
    assert_eq!(end.offset, 8);
    // The table's change is the only entry: the text and the paragraph marks
    // in its cells belong to it and are not listed again.
    assert_eq!(kinds(&d), [ChangeKind::TableInserted]);
    // Accepting or rejecting from the typed text takes every hidden change.
    let mut accepted = d.clone();
    assert!(accept_in(&mut accepted, &caret, &end) > 0);
    assert!(!accepted.has_changes());
    assert!(accepted.body.blocks.iter().any(|b| b.as_table().is_some()));
    let mut rejected = d.clone();
    assert!(reject_in(&mut rejected, &caret, &end) > 0);
    assert!(same_content(&rejected, &original));
    assert!(!rejected.has_changes());
    // Accept all and reject all agree.
    let mut accepted = d.clone();
    accept_all(&mut accepted);
    assert!(!accepted.has_changes());
    let mut rejected = d.clone();
    reject_all(&mut rejected);
    assert!(same_content(&rejected, &original));
}
