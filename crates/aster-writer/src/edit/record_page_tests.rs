//! Whole tables and section breaks while tracking.

use super::*;
use crate::track::{ChangeKind, Reviewer};
use crate::{Paragraph, Run, RunLook, SectionStart, Story};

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

/// The tracked edit, accepted and rejected, is the plain edit and the
/// original; it is listed as `kinds` says.
fn check(
    original: &Document,
    kinds_of: &[ChangeKind],
    edit: impl Fn(&mut Document, Option<&Reviewer>),
) -> Document {
    let mut plain = original.clone();
    edit(&mut plain, None);
    assert!(!same_content(&plain, original), "the edit did nothing");
    let mut d = original.clone();
    edit(&mut d, Some(&ann()));
    assert_eq!(kinds(&d), kinds_of, "{:?}", d.changes());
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
fn a_table_between_paragraphs_is_one_change() {
    let original = doc_of(&["alpha", "beta"]);
    let d = check(&original, &[ChangeKind::TableInserted], |d, who| {
        record::insert_table(d, who, &Pos::new(Path::body(1), 0), 2, 3, 6000);
    });
    assert!(d.body.blocks.iter().any(|b| b.as_table().is_some()));
}

#[test]
fn a_table_in_the_middle_of_a_paragraph_cuts_and_rejoins_it() {
    let original = doc_of(&["alpha", "beta"]);
    check(&original, &[ChangeKind::TableInserted], |d, who| {
        record::insert_table(d, who, &Pos::new(Path::body(0), 2), 2, 2, 6000);
    });
}

#[test]
fn accepting_one_cell_of_a_new_table_takes_the_whole_table() {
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
    let mut accepted = d.clone();
    assert_eq!(accept_in(&mut accepted, &caret, &caret), 1);
    assert!(!accepted.has_changes());
    let mut rejected = d.clone();
    assert_eq!(reject_in(&mut rejected, &caret, &caret), 1);
    assert!(same_content(&rejected, &original));
}

#[test]
fn a_section_break_is_one_change_and_rejecting_restores_the_section() {
    let original = doc_of(&["alpha", "beta"]);
    let d = check(&original, &[ChangeKind::MarkInserted], |d, who| {
        record::insert_section_break(
            d,
            who,
            &Pos::new(Path::body(0), 2),
            SectionStart::Continuous,
        );
    });
    assert_eq!(d.sections().len(), 2);
}

#[test]
fn a_table_and_a_section_break_in_the_same_paragraph_reject_to_the_original() {
    let original = doc_of(&["alpha", "beta"]);
    let both = |d: &mut Document, who: Option<&Reviewer>| {
        record::insert_section_break(
            d,
            who,
            &Pos::new(Path::body(0), 1),
            SectionStart::Continuous,
        );
        record::insert_table(d, who, &Pos::new(Path::body(1), 2), 2, 2, 6000);
    };
    let mut plain = original.clone();
    both(&mut plain, None);
    let mut d = original.clone();
    both(&mut d, Some(&ann()));
    let mut accepted = d.clone();
    accept_all(&mut accepted);
    assert!(same_content(&accepted, &plain));
    let mut rejected = d.clone();
    reject_all(&mut rejected);
    assert_eq!(rejected.paragraphs().len(), original.paragraphs().len());
    assert!(same_content(&rejected, &original));
}

#[test]
fn a_taken_out_section_break_is_a_deleted_mark() {
    let mut original = doc_of(&["alpha", "beta"]);
    insert_section_break(
        &mut original,
        &Pos::new(Path::body(0), 5),
        SectionStart::NextPage,
    );
    let mut d = original.clone();
    assert!(record::remove_section_break(
        &mut d,
        Some(&ann()),
        &Path::body(0)
    ));
    assert_eq!(kinds(&d), [ChangeKind::MarkDeleted]);
    let mut rejected = d.clone();
    assert_eq!(reject_all(&mut rejected), 1);
    assert!(same_content(&rejected, &original));
    let mut accepted = d.clone();
    assert_eq!(accept_all(&mut accepted), 1);
    assert_eq!(accepted.sections().len(), 1);
}
