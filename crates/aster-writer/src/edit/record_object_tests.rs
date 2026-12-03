//! Text boxes and pictures made and deleted while tracking.

use super::*;
use crate::edit::table_tests::{doc_of, pos};
use crate::track::{ChangeKind, Reviewer};
use crate::{OBJECT, Run};

fn ann() -> Reviewer {
    Reviewer::new("Ann", Some("2024-05-01T09:30:00Z"))
}

fn png() -> Arc<[u8]> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend([0; 20]);
    Arc::from(bytes)
}

fn kinds(d: &Document) -> Vec<ChangeKind> {
    d.changes().into_iter().map(|c| c.kind).collect()
}

fn with_box() -> Document {
    let mut doc = doc_of(&["abcd", "second"]);
    insert_text_box(&mut doc, &pos(0, 2)).expect("a box");
    doc
}

fn with_picture() -> Document {
    let mut doc = doc_of(&["abcd", "second"]);
    insert_picture(&mut doc, &pos(0, 2), png(), (1_000_000, 500_000), None).unwrap();
    doc
}

fn object_end() -> Pos {
    pos(0, 2 + OBJECT.len())
}

fn deleted_marker(doc: &Document) -> Option<&Run> {
    doc.paragraph(&Path::body(0))?
        .runs
        .iter()
        .find(|run| matches!(run.annotation, Some(crate::Annotation::Deleted(_))))
}

fn check_delete(original: &Document) {
    let mut plain = original.clone();
    delete(&mut plain, &pos(0, 2), &object_end());
    assert!(!same_content(&plain, original));
    let mut d = original.clone();
    record::delete(&mut d, Some(&ann()), &pos(0, 2), &object_end());
    assert_eq!(kinds(&d), [ChangeKind::Deleted], "{:?}", d.changes());
    assert!(deleted_marker(&d).is_some());
    // Not a live box any more: nothing to edit.
    assert!(d.text_box_sites().is_empty());
    let mut accepted = d.clone();
    assert_eq!(accept_all(&mut accepted), 1);
    assert!(same_content(&accepted, &plain));
    assert!(!accepted.has_changes());
    let mut rejected = d.clone();
    assert_eq!(reject_all(&mut rejected), 1);
    assert!(same_content(&rejected, original));
    assert!(!rejected.has_changes());
    assert_eq!(
        rejected.text_box_sites().len(),
        original.text_box_sites().len()
    );
}

#[test]
fn deleting_a_text_box_is_a_tracked_deletion() {
    check_delete(&with_box());
}

#[test]
fn deleting_a_picture_is_a_tracked_deletion() {
    check_delete(&with_picture());
}

#[test]
fn linked_text_typed_while_tracking_is_an_insertion_and_a_link_put_on_text_is_not_recorded() {
    let link = || crate::Link {
        target: "https://example.org".into(),
        tooltip: None,
    };
    let original = doc_of(&["abcd", "second"]);
    let mut plain = original.clone();
    record::insert_link(&mut plain, None, &pos(0, 2), "site", link());
    let mut d = original.clone();
    record::insert_link(&mut d, Some(&ann()), &pos(0, 2), "site", link());
    assert_eq!(kinds(&d), [ChangeKind::Inserted]);
    let mut accepted = d.clone();
    assert_eq!(accept_all(&mut accepted), 1);
    assert!(same_content(&accepted, &plain));
    let mut rejected = d.clone();
    assert_eq!(reject_all(&mut rejected), 1);
    assert!(same_content(&rejected, &original));
    // A link on text that is there is an ordinary edit.
    let mut linked = original.clone();
    set_link(&mut linked, &pos(0, 0), &pos(0, 4), Some(link()));
    assert!(!same_content(&linked, &original));
    assert!(!linked.has_changes());
}

#[test]
fn a_text_box_and_a_picture_made_while_tracking_are_one_insertion_each() {
    for make in [
        (|d: &mut Document, who: Option<&Reviewer>| {
            record::insert_text_box(d, who, &pos(0, 2));
        }) as fn(&mut Document, Option<&Reviewer>),
        |d, who| {
            record::insert_picture(d, who, &pos(0, 2), png(), (1_000_000, 500_000), None).unwrap();
        },
    ] {
        let original = doc_of(&["abcd", "second"]);
        let mut plain = original.clone();
        make(&mut plain, None);
        let mut d = original.clone();
        make(&mut d, Some(&ann()));
        assert_eq!(kinds(&d), [ChangeKind::Inserted], "{:?}", d.changes());
        let mut accepted = d.clone();
        assert_eq!(accept_all(&mut accepted), 1);
        assert!(same_content(&accepted, &plain));
        let mut rejected = d.clone();
        assert_eq!(reject_all(&mut rejected), 1);
        assert!(same_content(&rejected, &original));
    }
}
