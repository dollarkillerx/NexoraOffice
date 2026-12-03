//! Table rows and pictures while tracking.

use std::sync::Arc;

use super::table_tests::{cell_texts, cpos, doc_of, labelled, pos, table_at, with_table};
use super::*;
use crate::track::{ChangeKind, Reviewer};
use crate::{Annotation, DrawingContent, Inline};

fn ann() -> Reviewer {
    Reviewer::new("Ann", Some("2024-05-01T09:30:00Z"))
}

fn bob() -> Reviewer {
    Reviewer::new("Bob", Some("2024-05-02T10:00:00Z"))
}

fn doc3() -> Document {
    with_table(labelled(3, 2))
}

fn flags(d: &Document) -> Vec<(bool, bool)> {
    table_at(d, 1)
        .rows
        .iter()
        .map(|r| (r.inserted.is_some(), r.deleted.is_some()))
        .collect()
}

#[test]
fn an_inserted_row_is_marked_with_its_paragraph_marks_and_resolved() {
    let original = doc3();
    let mut d = original.clone();
    let caret = record::insert_rows(
        &mut d,
        Some(&ann()),
        &cpos(1, 0, 0, 0),
        &cpos(1, 0, 0, 0),
        false,
    );
    assert_eq!(caret.path, Path::body(1).cell_block(1, 0, 0));
    assert_eq!(
        flags(&d),
        [
            (false, false),
            (true, false),
            (false, false),
            (false, false)
        ]
    );
    let row = &table_at(&d, 1).rows[1];
    let by = row.inserted.as_ref().unwrap();
    assert_eq!(&*by.author, "Ann");
    assert_eq!(by.date.as_deref(), Some("2024-05-01T09:30:00Z"));
    for cell in 0..2 {
        let p = d.paragraph(&Path::body(1).cell_block(1, cell, 0)).unwrap();
        assert!(p.changes.inserted_mark.is_some());
    }
    // The row the new one was copied from does not carry its flags over.
    assert_eq!(flags(&d)[0], (false, false));
    assert_eq!(
        d.changes()
            .iter()
            .filter(|c| c.kind == ChangeKind::MarkInserted)
            .count(),
        2
    );
    // Accepting gives what the same edit gives untracked.
    let mut plain = original.clone();
    insert_rows(&mut plain, &cpos(1, 0, 0, 0), &cpos(1, 0, 0, 0), false);
    let mut accepted = d.clone();
    assert!(accept_all(&mut accepted) >= 1);
    assert!(same_content(&accepted, &plain));
    assert!(
        table_at(&accepted, 1)
            .rows
            .iter()
            .all(|r| r.inserted.is_none())
    );
    // Rejecting removes the row.
    assert!(reject_all(&mut d) >= 1);
    assert!(same_content(&d, &original));
}

#[test]
fn a_deleted_row_stays_with_its_text_marked_deleted() {
    let original = doc3();
    let mut d = original.clone();
    record::delete_rows(&mut d, Some(&ann()), &cpos(1, 1, 0, 0), &cpos(1, 1, 1, 0));
    assert_eq!(table_at(&d, 1).rows.len(), 3);
    assert_eq!(flags(&d), [(false, false), (false, true), (false, false)]);
    // The row's text is deleted text: not in the paragraphs' text, kept in
    // the markers.
    let p = d.paragraph(&Path::body(1).cell_block(1, 0, 0)).unwrap();
    assert_eq!(p.text(), "");
    assert!(p.runs.iter().any(
        |r| matches!(&r.annotation, Some(Annotation::Deleted(x)) if x.runs[0].text == "r1c0")
    ));
    assert!(p.changes.deleted_mark.is_some());

    let mut plain = original.clone();
    delete_rows(&mut plain, &cpos(1, 1, 0, 0), &cpos(1, 1, 1, 0));
    let mut accepted = d.clone();
    assert!(accept_all(&mut accepted) >= 1);
    assert_eq!(
        cell_texts(table_at(&accepted, 1)),
        cell_texts(table_at(&plain, 1))
    );
    assert!(same_content(&accepted, &plain));

    assert!(reject_all(&mut d) >= 1);
    assert!(same_content(&d, &original));
    assert_eq!(cell_texts(table_at(&d, 1))[1], ["r1c0", "r1c1"]);
}

#[test]
fn accepting_and_rejecting_in_a_range_touch_only_the_rows_in_it() {
    let original = doc3();
    let mut d = original.clone();
    record::delete_rows(&mut d, Some(&ann()), &cpos(1, 0, 0, 0), &cpos(1, 0, 0, 0));
    record::delete_rows(&mut d, Some(&ann()), &cpos(1, 2, 0, 0), &cpos(1, 2, 0, 0));
    assert_eq!(flags(&d), [(false, true), (false, false), (false, true)]);
    // Rejecting with the caret in the last row brings back only that row.
    let mut one = d.clone();
    assert_eq!(reject_in(&mut one, &cpos(1, 2, 0, 0), &cpos(1, 2, 0, 0)), 1);
    assert_eq!(flags(&one), [(false, true), (false, false), (false, false)]);
    assert_eq!(cell_texts(table_at(&one, 1))[2], ["r2c0", "r2c1"]);
    // Accepting with a selection over rows 1 and 2 removes the last row.
    let mut two = d.clone();
    assert!(accept_in(&mut two, &cpos(1, 1, 0, 0), &cpos(1, 2, 1, 2)) >= 1);
    assert_eq!(table_at(&two, 1).rows.len(), 2);
    assert_eq!(flags(&two), [(false, true), (false, false)]);
}

#[test]
fn a_row_the_reviewer_inserted_is_removed_when_deleted() {
    let original = doc3();
    let mut d = original.clone();
    let who = ann();
    record::insert_rows(
        &mut d,
        Some(&who),
        &cpos(1, 0, 0, 0),
        &cpos(1, 0, 0, 0),
        false,
    );
    record::delete_rows(&mut d, Some(&who), &cpos(1, 1, 0, 0), &cpos(1, 1, 0, 0));
    assert!(same_content(&d, &original));
    // Somebody else's inserted row is marked deleted.
    record::insert_rows(
        &mut d,
        Some(&ann()),
        &cpos(1, 0, 0, 0),
        &cpos(1, 0, 0, 0),
        false,
    );
    record::delete_rows(&mut d, Some(&bob()), &cpos(1, 1, 0, 0), &cpos(1, 1, 0, 0));
    assert_eq!(table_at(&d, 1).rows.len(), 4);
    assert_eq!(flags(&d)[1], (true, true));
    // Rejecting everything removes it; accepting everything too.
    let mut rejected = d.clone();
    reject_all(&mut rejected);
    assert!(same_content(&rejected, &original));
    let mut accepted = d.clone();
    accept_all(&mut accepted);
    assert!(same_content(&accepted, &original));
}

#[test]
fn deleting_every_row_keeps_the_table_until_accepted() {
    let original = doc3();
    let mut d = original.clone();
    record::delete_rows(&mut d, Some(&ann()), &cpos(1, 0, 0, 0), &cpos(1, 2, 0, 0));
    assert_eq!(flags(&d), [(false, true), (false, true), (false, true)]);
    let mut rejected = d.clone();
    reject_all(&mut rejected);
    assert!(same_content(&rejected, &original));
    let mut accepted = d.clone();
    accept_all(&mut accepted);
    assert!(accepted.body.blocks.iter().all(|b| b.as_table().is_none()));
}

#[test]
fn without_a_reviewer_rows_are_edited_as_before() {
    let mut a = doc3();
    let mut b = doc3();
    record::insert_rows(&mut a, None, &cpos(1, 0, 0, 0), &cpos(1, 0, 0, 0), true);
    insert_rows(&mut b, &cpos(1, 0, 0, 0), &cpos(1, 0, 0, 0), true);
    assert!(same_content(&a, &b));
    record::delete_rows(&mut a, None, &cpos(1, 1, 0, 0), &cpos(1, 1, 0, 0));
    delete_rows(&mut b, &cpos(1, 1, 0, 0), &cpos(1, 1, 0, 0));
    assert!(same_content(&a, &b));
}

fn png() -> Arc<[u8]> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend([0; 20]);
    Arc::from(bytes)
}

fn pictures(d: &Document) -> usize {
    d.paragraphs()
        .iter()
        .flat_map(|(_, p)| p.runs.iter())
        .filter(|r| matches!(&r.kind, Inline::Drawing(_)))
        .count()
}

#[test]
fn an_inserted_picture_is_a_tracked_insertion() {
    let original = doc_of(&["abcd"]);
    let mut d = original.clone();
    let end = record::insert_picture(
        &mut d,
        Some(&ann()),
        &pos(0, 2),
        png(),
        (1_000_000, 500_000),
        None,
    )
    .unwrap();
    assert_eq!(end.offset, 2 + crate::OBJECT.len());
    let run = d
        .paragraph(&Path::body(0))
        .unwrap()
        .runs
        .iter()
        .find(|r| matches!(r.kind, Inline::Drawing(_)))
        .unwrap();
    assert!(matches!(&run.annotation, Some(Annotation::Inserted(c)) if &*c.author == "Ann"));
    assert_eq!(d.changes().len(), 1);
    let mut accepted = d.clone();
    accept_all(&mut accepted);
    assert_eq!(pictures(&accepted), 1);
    assert!(
        accepted
            .paragraph(&Path::body(0))
            .unwrap()
            .changes
            .is_none()
    );
    reject_all(&mut d);
    assert!(same_content(&d, &original));
}

#[test]
fn blocks_deleted_while_tracking_stay_until_accepted() {
    let original = doc_of(&["p0", "p1", "p2", "p3"]);
    let mut d = original.clone();
    let caret = record::delete_blocks(&mut d, &ann(), 1, 2);
    assert_eq!(caret, pos(1, 0));
    assert_eq!(d.body.blocks.len(), 4);
    assert_eq!(d.paragraph(&Path::body(1)).unwrap().text(), "");
    assert!(d.has_changes());
    let mut accepted = d.clone();
    accept_all(&mut accepted);
    let texts: Vec<String> = accepted
        .paragraphs()
        .iter()
        .map(|(_, p)| p.text())
        .collect();
    assert_eq!(texts, ["p0", "p3"]);
    reject_all(&mut d);
    assert!(same_content(&d, &original));
    // The last paragraph keeps its mark: only its text is deleted.
    let mut d = original.clone();
    record::delete_blocks(&mut d, &ann(), 3, 3);
    assert_eq!(d.body.blocks.len(), 4);
    let mut accepted = d.clone();
    accept_all(&mut accepted);
    assert_eq!(accepted.paragraph(&Path::body(3)).unwrap().text(), "");
}

#[test]
fn a_table_deleted_with_the_blocks_around_it_is_a_tracked_deletion() {
    let original = doc3();
    let mut d = original.clone();
    record::delete_blocks(&mut d, &ann(), 0, 2);
    assert_eq!(flags(&d), [(false, true), (false, true), (false, true)]);
    let mut rejected = d.clone();
    reject_all(&mut rejected);
    assert!(same_content(&rejected, &original));
    accept_all(&mut d);
    assert!(d.body.blocks.iter().all(|b| b.as_table().is_none()));
}

#[test]
fn a_deleted_picture_stays_as_a_tracked_deletion() {
    let mut base = doc_of(&["abcd"]);
    insert_picture(&mut base, &pos(0, 2), png(), (1_000_000, 500_000), None).unwrap();
    let mut d = base.clone();
    record::delete(
        &mut d,
        Some(&ann()),
        &pos(0, 1),
        &pos(0, 2 + crate::OBJECT.len() + 1),
    );
    let p = d.paragraph(&Path::body(0)).unwrap();
    assert_eq!(p.text(), "ad");
    let held = p
        .runs
        .iter()
        .find_map(|r| match &r.annotation {
            Some(Annotation::Deleted(x)) => Some(x.clone()),
            _ => None,
        })
        .unwrap();
    assert!(held.runs.iter().any(|r| matches!(
        &r.kind,
        Inline::Drawing(x) if matches!(x.content, DrawingContent::Picture(_))
    )));
    let mut accepted = d.clone();
    accept_all(&mut accepted);
    assert_eq!(pictures(&accepted), 0);
    assert_eq!(accepted.paragraph(&Path::body(0)).unwrap().text(), "ad");
    reject_all(&mut d);
    assert_eq!(pictures(&d), 1);
    assert!(same_content(&d, &base));
}
