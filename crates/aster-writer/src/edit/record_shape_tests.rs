//! Merged and split cells while tracking.

use super::table_tests::{assert_valid, cell_texts, cpos, labelled, table_at, with_table};
use super::*;
use crate::track::{ChangeKind, Reviewer};

fn ann() -> Reviewer {
    Reviewer::new("Ann", Some("2024-05-01T09:30:00Z"))
}

fn bob() -> Reviewer {
    Reviewer::new("Bob", Some("2024-05-02T10:00:00Z"))
}

fn doc3() -> Document {
    with_table(labelled(3, 3))
}

fn kinds(d: &Document) -> Vec<ChangeKind> {
    d.changes().into_iter().map(|c| c.kind).collect()
}

/// The tracked edit accepted is the plain edit; rejected it is the original;
/// the change is listed once.
fn check(
    original: &Document,
    kind: ChangeKind,
    tracked: impl Fn(&mut Document, Option<&Reviewer>),
) -> Document {
    let mut plain = original.clone();
    tracked(&mut plain, None);
    assert!(!same_content(&plain, original), "the edit did nothing");
    let mut d = original.clone();
    tracked(&mut d, Some(&ann()));
    assert_valid(&d);
    assert_eq!(kinds(&d), [kind], "{:?}", d.changes());
    let mut accepted = d.clone();
    assert_eq!(accept_all(&mut accepted), 1);
    assert!(same_content(&accepted, &plain));
    assert!(!accepted.has_changes());
    let mut rejected = d.clone();
    assert_eq!(reject_all(&mut rejected), 1);
    assert!(same_content(&rejected, original));
    assert!(!rejected.has_changes());
    d
}

#[test]
fn merging_cells_side_by_side_is_one_change() {
    let original = doc3();
    let d = check(&original, ChangeKind::CellsMerged, |d, who| {
        record::merge_cells(d, who, &cpos(1, 0, 0, 0), &cpos(1, 0, 1, 0));
    });
    assert_eq!(table_at(&d, 1).rows[0].cells.len(), 2);
    assert_eq!(table_at(&d, 1).rows[0].cells[0].span, 2);
}

#[test]
fn merging_a_block_of_cells_is_one_change_over_all_its_rows() {
    let original = doc3();
    let d = check(&original, ChangeKind::CellsMerged, |d, who| {
        record::merge_cells(d, who, &cpos(1, 0, 0, 0), &cpos(1, 1, 1, 0));
    });
    let t = table_at(&d, 1);
    assert!(t.rows[0].track.shape.is_some() && t.rows[1].track.shape.is_some());
    assert!(t.rows[2].track.shape.is_none());
    // Resolving at one place takes the whole merge.
    let mut one = d.clone();
    assert_eq!(accept_in(&mut one, &cpos(1, 1, 0, 0), &cpos(1, 1, 0, 0)), 1);
    assert!(!one.has_changes());
}

#[test]
fn merging_cells_one_above_the_other_is_recorded() {
    let original = doc3();
    check(&original, ChangeKind::CellsMerged, |d, who| {
        record::merge_cells(d, who, &cpos(1, 0, 1, 0), &cpos(1, 2, 1, 0));
    });
}

#[test]
fn taking_a_merge_apart_and_splitting_a_cell_are_recorded() {
    let mut merged = doc3();
    merge_cells(&mut merged, &cpos(1, 0, 0, 0), &cpos(1, 1, 1, 0));
    check(&merged, ChangeKind::CellsSplit, |d, who| {
        record::unmerge_cell(d, who, &cpos(1, 0, 0, 0));
    });
    let original = doc3();
    let d = check(&original, ChangeKind::CellsSplit, |d, who| {
        record::split_cell(d, who, &cpos(1, 1, 1, 0), 2, 1);
    });
    assert_eq!(table_at(&d, 1).columns.len(), 4);
    assert!(table_at(&d, 1).track.grid_was.is_some());
}

#[test]
fn rejecting_a_merge_puts_the_text_of_every_cell_back() {
    let original = doc3();
    let mut d = original.clone();
    record::merge_cells(&mut d, Some(&ann()), &cpos(1, 0, 0, 0), &cpos(1, 1, 1, 0));
    assert_eq!(cell_texts(table_at(&d, 1))[0][0], "r0c0|r0c1|r1c0|r1c1");
    // Typing in the merged cell is kept by the rejection.
    let at = cpos(1, 0, 0, 0);
    record::insert_text(&mut d, Some(&ann()), &at, "x", None);
    let mut inserted = d.clone();
    reject_all(&mut inserted);
    let texts = cell_texts(table_at(&inserted, 1));
    assert_eq!(texts[2], ["r2c0", "r2c1", "r2c2"]);
    assert_eq!(texts[0].len(), 3);
}

#[test]
fn another_reviewer_cannot_merge_over_a_merge_and_open_cell_changes_refuse() {
    let mut d = doc3();
    record::merge_cells(&mut d, Some(&ann()), &cpos(1, 0, 0, 0), &cpos(1, 0, 1, 0));
    assert!(!record::can_merge_cells(
        &d,
        Some(&bob()),
        &cpos(1, 0, 0, 0),
        &cpos(1, 0, 1, 0)
    ));
    // Untracked it is allowed anywhere.
    assert!(record::can_merge_cells(
        &d,
        None,
        &cpos(1, 0, 0, 0),
        &cpos(1, 0, 1, 0)
    ));
    // A cell with a change of its own.
    let mut e = doc3();
    record::insert_columns(
        &mut e,
        Some(&ann()),
        &cpos(1, 0, 0, 0),
        &cpos(1, 0, 0, 0),
        true,
    );
    assert!(!record::can_merge_cells(
        &e,
        Some(&ann()),
        &cpos(1, 1, 1, 0),
        &cpos(1, 1, 2, 0)
    ));
    let before = e.clone();
    record::merge_cells(&mut e, Some(&ann()), &cpos(1, 1, 1, 0), &cpos(1, 1, 2, 0));
    assert!(same_content(&e, &before));
    // More than one row is not split while tracking.
    let d = doc3();
    assert!(!record::can_split_cell(
        &d,
        Some(&ann()),
        &cpos(1, 0, 0, 0),
        2,
        2
    ));
    assert!(record::can_split_cell(&d, None, &cpos(1, 0, 0, 0), 2, 2));
    assert!(record::can_split_cell(
        &d,
        Some(&ann()),
        &cpos(1, 0, 0, 0),
        2,
        1
    ));
}
