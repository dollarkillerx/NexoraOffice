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
