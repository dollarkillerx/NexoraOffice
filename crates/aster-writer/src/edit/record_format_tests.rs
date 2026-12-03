//! Recording changes of formatting while tracking.

use std::sync::Arc;

use super::*;
use crate::track::Reviewer;
use crate::{Annotation, Block, Story};

fn plain(text: &str) -> Run {
    Run::text(text, RunLook::default())
}

fn doc(texts: &[&str]) -> Document {
    Document {
        body: Story {
            blocks: texts
                .iter()
                .map(|t| {
                    Block::paragraph(Paragraph {
                        runs: vec![plain(t)],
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

fn bold() -> RunPatch {
    RunPatch {
        bold: Some(true),
        ..RunPatch::default()
    }
}

fn italic() -> RunPatch {
    RunPatch {
        italic: Some(true),
        ..RunPatch::default()
    }
}

fn format_runs(d: &mut Document, who: Option<&Reviewer>, from: &Pos, to: &Pos, p: &RunPatch) {
    record::format(d, who, from, to, |d| apply_run_patch(d, from, to, p));
}

fn texts(d: &Document) -> Vec<String> {
    d.paragraphs().iter().map(|(_, p)| p.text()).collect()
}

fn body(d: &Document, block: usize) -> &Paragraph {
    d.paragraph(&Path::body(block)).unwrap()
}

#[test]
fn without_a_reviewer_formatting_is_not_recorded() {
    let mut d = doc(&["hello world"]);
    format_runs(&mut d, None, &at(0, 0), &at(0, 5), &bold());
    assert!(body(&d, 0).changes.is_none());
    assert!(body(&d, 0).runs.iter().all(|r| r.was.is_none()));
}

#[test]
fn bold_is_recorded_with_the_look_before_and_accepted_or_rejected() {
    let original = doc(&["hello world"]);
    let mut d = original.clone();
    format_runs(&mut d, Some(&ann()), &at(0, 0), &at(0, 5), &bold());
    let p = body(&d, 0);
    assert!(p.changes.formatting);
    assert_eq!(p.runs.len(), 2);
    assert!(p.runs[0].look.bold);
    let was = p.runs[0].was.as_ref().expect("recorded");
    assert!(!was.look.bold);
    let by = was.change.as_ref().unwrap();
    assert_eq!(&*by.author, "Ann");
    assert_eq!(by.date.as_deref(), Some("2024-05-01T09:30:00Z"));
    assert!(p.runs[1].was.is_none());
    let listed = d.changes();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].kind, crate::track::ChangeKind::Formatting);
    assert_eq!(listed[0].author.as_deref(), Some("Ann"));

    let mut accepted = d.clone();
    assert_eq!(accept_all(&mut accepted), 1);
    let p = body(&accepted, 0);
    assert!(p.changes.is_none() && p.runs[0].look.bold && p.runs[0].was.is_none());
    let mut plain_edit = original.clone();
    apply_run_patch(&mut plain_edit, &at(0, 0), &at(0, 5), &bold());
    assert!(same_content(&accepted, &plain_edit));

    assert_eq!(reject_all(&mut d), 1);
    assert!(same_content(&d, &original));
    assert_eq!(body(&d, 0).runs.len(), 1);
}

#[test]
fn a_second_change_by_the_same_reviewer_keeps_the_first_before() {
    let original = doc(&["hello world"]);
    let mut d = original.clone();
    let who = ann();
    format_runs(&mut d, Some(&who), &at(0, 0), &at(0, 5), &bold());
    format_runs(&mut d, Some(&who), &at(0, 0), &at(0, 11), &italic());
    let p = body(&d, 0);
    // The bold word keeps what it was before the bold; the rest has the
    // before of the italic.
    let first = p.runs[0].was.as_ref().unwrap();
    assert!(!first.look.bold && !first.look.italic);
    let id = first.change.as_ref().unwrap().id;
    assert!(p.runs[0].look.bold && p.runs[0].look.italic);
    assert!(p.runs[1].look.italic && !p.runs[1].look.bold);
    assert_ne!(
        p.runs[1].was.as_ref().unwrap().change.as_ref().unwrap().id,
        0
    );
    assert_eq!(first.change.as_ref().unwrap().id, id);
    reject_all(&mut d);
    assert!(same_content(&d, &original));
}

#[test]
fn another_reviewer_replaces_the_record() {
    let mut d = doc(&["hello world"]);
    format_runs(&mut d, Some(&ann()), &at(0, 0), &at(0, 5), &bold());
    format_runs(&mut d, Some(&bob()), &at(0, 0), &at(0, 5), &italic());
    let p = body(&d, 0);
    let was = p.runs[0].was.as_ref().unwrap();
    assert!(was.look.bold && !was.look.italic);
    assert_eq!(&*was.change.as_ref().unwrap().author, "Bob");
    reject_all(&mut d);
    let p = body(&d, 0);
    assert!(p.runs[0].look.bold && !p.runs[0].look.italic);
}

#[test]
fn ids_of_formatting_records_do_not_repeat_an_existing_id() {
    let mut d = doc(&["hello world"]);
    format_runs(&mut d, Some(&ann()), &at(0, 0), &at(0, 5), &bold());
    record::insert_text(&mut d, Some(&ann()), &at(0, 11), "!", None);
    let used = record::max_change_id(&d);
    let formatting = body(&d, 0).runs[0]
        .was
        .as_ref()
        .unwrap()
        .change
        .as_ref()
        .unwrap()
        .id;
    assert!(used >= formatting);
    let inserted = body(&d, 0)
        .runs
        .iter()
        .find_map(|r| match &r.annotation {
            Some(Annotation::Inserted(c)) => Some(c.id),
            _ => None,
        })
        .unwrap();
    assert_ne!(inserted, formatting);
}

#[test]
fn text_the_reviewer_inserted_is_not_recorded_as_formatted() {
    let mut d = doc(&["hello"]);
    let who = ann();
    let end = record::insert_text(&mut d, Some(&who), &at(0, 5), " world", None);
    format_runs(&mut d, Some(&who), &at(0, 5), &end, &bold());
    let p = body(&d, 0);
    assert!(p.runs.iter().all(|r| r.was.is_none()));
    assert!(!p.changes.formatting);
    assert!(p.runs.iter().any(|r| r.look.bold));
    // The same text inserted by somebody else is recorded.
    let mut d = doc(&["hello"]);
    let end = record::insert_text(&mut d, Some(&bob()), &at(0, 5), " world", None);
    format_runs(&mut d, Some(&ann()), &at(0, 5), &end, &bold());
    assert!(body(&d, 0).runs.iter().any(|r| r.was.is_some()));
}

#[test]
fn paragraph_formatting_is_recorded_and_rejected() {
    let original = doc(&["one", "two", "three"]);
    let mut d = original.clone();
    record::format(&mut d, Some(&ann()), &at(0, 0), &at(1, 1), |d| {
        set_align(d, &at(0, 0), &at(1, 1), crate::Align::Center);
        change_indent(d, &at(0, 0), &at(1, 1), 1);
    });
    for i in 0..2 {
        let p = body(&d, i);
        assert!(p.changes.formatting, "{i}");
        let was = p.changes.was.as_ref().unwrap();
        assert_eq!(was.props.as_ref().unwrap().align, crate::Align::Left);
        assert_eq!(&*was.change.as_ref().unwrap().author, "Ann");
        assert_eq!(p.props.align, crate::Align::Center);
    }
    assert!(body(&d, 2).changes.is_none());
    let listed = d.changes();
    assert_eq!(listed.len(), 2);

    // A second change by the same reviewer keeps the first before.
    record::format(&mut d, Some(&ann()), &at(0, 0), &at(0, 0), |d| {
        set_align(d, &at(0, 0), &at(0, 0), crate::Align::Right);
    });
    assert_eq!(
        body(&d, 0)
            .changes
            .was
            .as_ref()
            .unwrap()
            .props
            .as_ref()
            .unwrap()
            .align,
        crate::Align::Left
    );
    let mut accepted = d.clone();
    accept_all(&mut accepted);
    assert!(body(&accepted, 0).changes.is_none());
    assert_eq!(body(&accepted, 0).props.align, crate::Align::Right);

    reject_all(&mut d);
    assert!(same_content(&d, &original));
}

#[test]
fn a_list_and_a_style_are_paragraph_changes() {
    let original = doc(&["one", "two"]);
    let mut d = original.clone();
    record::format(&mut d, Some(&ann()), &at(0, 0), &at(1, 0), |d| {
        set_list(d, &at(0, 0), &at(1, 0), Some(ListKind::Bullet));
    });
    assert!(body(&d, 0).props.list.is_some());
    assert!(
        body(&d, 0)
            .changes
            .was
            .as_ref()
            .unwrap()
            .props
            .as_ref()
            .unwrap()
            .list
            .is_none()
    );
    let mut accepted = d.clone();
    accept_all(&mut accepted);
    assert!(body(&accepted, 0).props.list.is_some() && body(&accepted, 0).changes.is_none());
    reject_all(&mut d);
    // (The list definition made for it stays in the document's numbering.)
    for i in 0..2 {
        assert_eq!(body(&d, i), body(&original, i));
    }
}

#[test]
fn a_paragraph_made_of_the_reviewers_own_insertion_is_not_recorded() {
    let mut d = doc(&["one", "two"]);
    let who = ann();
    let end = record::insert_text(&mut d, Some(&who), &at(0, 3), "\nnew\n", None);
    assert_eq!(texts(&d), ["one", "new", "", "two"]);
    let _ = end;
    record::format(&mut d, Some(&who), &at(1, 0), &at(1, 3), |d| {
        set_align(d, &at(1, 0), &at(1, 3), crate::Align::Center);
    });
    assert!(body(&d, 1).changes.was.is_none());
    assert!(!body(&d, 1).changes.formatting);
    // The first paragraph's mark is inserted but its text is not: recorded.
    record::format(&mut d, Some(&who), &at(0, 0), &at(0, 0), |d| {
        set_align(d, &at(0, 0), &at(0, 0), crate::Align::Center);
    });
    assert!(body(&d, 0).changes.was.is_some());
}

#[test]
fn a_mark_look_change_is_recorded() {
    let mut d = Document {
        body: Story {
            blocks: vec![Block::paragraph(Paragraph::default())],
            part: None,
        },
        ..Document::default()
    };
    let original = d.clone();
    format_runs(&mut d, Some(&ann()), &at(0, 0), &at(0, 0), &bold());
    let p = body(&d, 0);
    assert!(p.mark.bold);
    let was = p.changes.was.as_ref().unwrap();
    assert!(!was.mark.as_ref().unwrap().bold && was.props.is_none());
    assert!(was.mark_change.is_some());
    reject_all(&mut d);
    assert!(same_content(&d, &original));
    let _ = Arc::new(0);
}
