//! Recording changes and writing comments through the view.

use std::sync::Arc;

use aster_writer::{
    Annotation, Block, Comment, Document, Margins, Paragraph, Path, Pos, Run, RunLook, Section,
    Story,
};

use super::*;
use crate::text_surface::ImeEvent;

fn look() -> RunLook {
    RunLook {
        size: 10.0,
        ..RunLook::default()
    }
}

fn para(s: &str) -> Block {
    Block::paragraph(Paragraph {
        runs: vec![Run::text(s, look())],
        base: look(),
        mark: look(),
        ..Paragraph::default()
    })
}

fn pos(block: usize, offset: usize) -> Pos {
    Pos::new(Path::body(block), offset)
}

fn section() -> Arc<Section> {
    Arc::new(Section {
        page: (6_000, 4_000),
        margins: Margins {
            top: 400,
            right: 400,
            bottom: 400,
            left: 400,
            header: 200,
            footer: 200,
            gutter: 0,
        },
        ..Section::default()
    })
}

fn view_of(document: Document) -> DocView {
    let mut view = DocView::new(document);
    view.resize(600, 500, 1.0);
    view.set_zoom(Zoom::Percent(100.0));
    view.set_reviewer("Rae Reviewer", "RR");
    view.set_review_date(Some("2024-07-01T12:00:00Z"));
    view
}

fn tracking_view() -> DocView {
    view_of(Document {
        body: Story {
            blocks: vec![para("one two three"), para("second")],
            part: None,
        },
        last_section: section(),
        ..Document::default()
    })
}

fn plain(view: &DocView) -> Vec<String> {
    view.document()
        .paragraphs()
        .iter()
        .map(|(_, p)| p.text())
        .collect()
}

#[test]
fn the_switch_is_an_edit_with_one_step_of_undo() {
    let mut view = tracking_view();
    assert!(!view.is_tracking());
    assert!(!view.set_tracking(false));
    assert!(view.set_tracking(true));
    assert!(view.is_tracking());
    assert!(view.is_modified());
    assert!(view.undo());
    assert!(!view.is_tracking());
    assert!(!view.is_modified());
    assert!(view.redo());
    assert!(view.is_tracking());
}

#[test]
fn typing_and_deleting_are_recorded_for_the_reviewer_and_undone() {
    let mut view = tracking_view();
    view.set_tracking(true);
    view.set_selection(pos(0, 3), pos(0, 3));
    assert!(view.type_text("XY"));
    assert_eq!(plain(&view)[0], "oneXY two three");
    let changes = view.changes();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].author.as_deref(), Some("Rae Reviewer"));
    assert_eq!(changes[0].date.as_deref(), Some("2024-07-01T12:00:00Z"));
    // Backspace over the typed text removes it (it is the reviewer's own);
    // over other text it is a deletion.
    assert!(view.backspace(Unit::Cluster));
    assert_eq!(plain(&view)[0], "oneX two three");
    assert!(view.backspace(Unit::Cluster));
    assert!(view.backspace(Unit::Cluster));
    assert_eq!(plain(&view)[0], "on two three");
    assert_eq!(view.changes().len(), 1);
    assert_eq!(view.caret(), Some(&pos(0, 2)));
    // The caret goes over the deleted text: Delete takes the next character
    // after it, leaving one deletion.
    assert!(view.delete_forward(Unit::Cluster));
    assert_eq!(plain(&view)[0], "ontwo three");
    assert_eq!(view.changes().len(), 1);
    // Undo steps back through all of it.
    while view.undo() {}
    assert_eq!(plain(&view)[0], "one two three");
    assert!(!view.has_tracked_changes());
}

#[test]
fn enter_cut_and_paste_are_recorded() {
    let mut view = tracking_view();
    view.set_tracking(true);
    view.set_selection(pos(0, 3), pos(0, 3));
    assert!(view.enter());
    assert_eq!(plain(&view), ["one", " two three", "second"]);
    assert!(
        view.document()
            .paragraph(&Path::body(0))
            .unwrap()
            .changes
            .inserted_mark
            .is_some()
    );
    view.set_selection(pos(2, 0), pos(2, 3));
    let (cut, _) = view.cut().unwrap();
    assert_eq!(cut, "sec");
    assert_eq!(plain(&view)[2], "ond");
    assert!(view.paste_text("Q"));
    assert_eq!(plain(&view)[2], "Qond");
    // Everything rejected: the original again.
    assert!(view.reject_all_changes());
    assert_eq!(plain(&view), ["one two three", "second"]);
}

#[test]
fn nothing_is_recorded_while_tracking_is_off_and_composing_is_refused() {
    let mut view = tracking_view();
    view.set_selection(pos(0, 3), pos(0, 3));
    assert!(view.type_text("X"));
    assert!(!view.has_tracked_changes());
    view.set_tracking(true);
    assert!(view.ime(ImeEvent::Preedit {
        text: "ab".into(),
        cursor: None
    }));
    // While composing the switch and the comments are refused.
    assert!(!view.set_tracking(false));
    assert!(view.add_comment("no").is_none());
    assert!(!view.can_add_comment());
    assert!(view.ime(ImeEvent::Commit("cd".into())));
    assert_eq!(view.changes().len(), 1);
}

#[test]
fn a_comment_is_added_on_the_selection_and_on_the_word_at_the_caret() {
    let mut view = tracking_view();
    assert!(view.can_add_comment());
    view.set_selection(pos(0, 4), pos(0, 7));
    let id = view.add_comment("a note\nin two lines").unwrap();
    let comments = view.comments();
    assert_eq!(comments.len(), 1);
    let c = &comments[0];
    assert_eq!(c.id, id);
    assert_eq!(c.author, "Rae Reviewer");
    assert_eq!(c.initials, "RR");
    assert_eq!(c.date.as_deref(), Some("2024-07-01T12:00:00Z"));
    assert_eq!(c.text, "a note\nin two lines");
    assert_eq!(c.range, Some((pos(0, 4), pos(0, 7))));
    assert!(c.can_edit && c.can_delete);
    // The selection is as it was, and the text is the same.
    assert_eq!(view.selected_text(), "two");
    assert_eq!(plain(&view)[0], "one two three");
    // A caret in a word: the word. At the end of a word: that word.
    view.set_selection(pos(0, 9), pos(0, 9));
    let second = view.add_comment("word").unwrap();
    let c = view
        .comments()
        .into_iter()
        .find(|c| c.id == second)
        .unwrap();
    assert_eq!(c.range, Some((pos(0, 8), pos(0, 13))));
    view.set_selection(pos(1, 6), pos(1, 6));
    let third = view.add_comment("end of word").unwrap();
    let c = view.comments().into_iter().find(|c| c.id == third).unwrap();
    assert_eq!(c.range, Some((pos(1, 0), pos(1, 6))));
    // One step of undo each.
    assert!(view.undo());
    assert_eq!(view.comments().len(), 2);
    assert!(view.undo());
    assert!(view.undo());
    assert!(view.comments().is_empty());
    assert!(!view.is_modified());
}

#[test]
fn a_caret_between_words_gets_a_comment_on_the_place() {
    let mut view = view_of(Document {
        body: Story {
            blocks: vec![para("one  two")],
            part: None,
        },
        last_section: section(),
        ..Document::default()
    });
    view.set_selection(pos(0, 4), pos(0, 4));
    let id = view.add_comment("here").unwrap();
    let c = view.comments().into_iter().find(|c| c.id == id).unwrap();
    assert_eq!(c.range, Some((pos(0, 4), pos(0, 4))));
}

fn commented() -> Document {
    let mut document = Document {
        body: Story {
            blocks: vec![para("one two three")],
            part: None,
        },
        last_section: section(),
        ..Document::default()
    };
    document.comments = vec![Arc::new(Comment {
        id: 7,
        author: "Dee".into(),
        initials: "D".into(),
        date: None,
        paragraphs: vec!["first".into(), "second".into()],
        rich: false,
    })];
    document
}

#[test]
fn comments_are_edited_and_deleted_with_one_step_of_undo() {
    let mut view = view_of(commented());
    assert!(view.edit_comment(7, "changed"));
    assert_eq!(view.comments()[0].text, "changed");
    assert!(!view.edit_comment(7, "changed"));
    assert!(!view.edit_comment(99, "x"));
    assert!(view.undo());
    assert_eq!(view.comments()[0].text, "first\nsecond");
    assert!(view.delete_comment(7));
    assert!(view.comments().is_empty());
    assert!(view.undo());
    assert_eq!(view.comments().len(), 1);
    assert!(!view.delete_comment(99));
}

#[test]
fn a_comment_with_more_than_text_is_not_edited_but_can_go() {
    let mut document = commented();
    document.comments = vec![Arc::new(Comment {
        rich: true,
        ..(*document.comments[0]).clone()
    })];
    let mut view = view_of(document);
    let c = &view.comments()[0];
    assert!(!c.can_edit && c.can_delete);
    assert!(!view.edit_comment(7, "x"));
    assert!(view.delete_comment(7));
}

/// Carets next to the start of an underlined run differ by a pixel or two
/// from the one before it (side bearings); the shift this guards against is
/// the width of the struck word.
fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 4.0
}

fn caret_x(view: &DocView) -> f64 {
    view.caret_rect().expect("a caret").0
}

/// Compose `text` at the caret of a view that tracks: the caret's x at the
/// start and at the end of the composing text, then the caret's x after the
/// text is committed; the composing text must be drawn where it lands.
fn compose_then_commit(view: &mut DocView, text: &str) -> (f64, f64, f64, f64) {
    let before = caret_x(view);
    view.ime(ImeEvent::Preedit {
        text: text.into(),
        cursor: Some((0, 0)),
    });
    let start = caret_x(view);
    view.ime(ImeEvent::Preedit {
        text: text.into(),
        cursor: Some((text.len(), text.len())),
    });
    let end = caret_x(view);
    assert!(view.ime(ImeEvent::Commit(text.into())));
    (before, start, end, caret_x(view))
}

#[test]
fn composing_text_next_to_a_tracked_deletion_is_drawn_where_it_lands() {
    // The deletion ends the paragraph, starts it, or is in the middle; after
    // Backspace (or Delete) the caret is at its edge, and the text typed
    // lands before it.
    for (text, caret_at, backspaces, deletes) in [
        ("Second point", 12, 5, 0),
        ("Second point more", 12, 5, 0),
        ("pointer", 5, 5, 0),
        ("Second point", 7, 0, 5),
    ] {
        let mut view = view_of(Document {
            body: Story {
                blocks: vec![para(text)],
                part: None,
            },
            last_section: section(),
            ..Document::default()
        });
        view.set_tracking(true);
        view.set_selection(pos(0, caret_at), pos(0, caret_at));
        for _ in 0..backspaces {
            assert!(view.backspace(Unit::Cluster));
        }
        for _ in 0..deletes {
            assert!(view.delete_forward(Unit::Cluster));
        }
        let (before, start, end, after) = compose_then_commit(&mut view, "你好");
        assert!(near(before, start), "{text}: starts where the caret was");
        assert!(end > start, "{text}");
        assert_eq!(end, after, "{text}: the caret is where it will be");
        // The struck text is after the committed text, not before it.
        let p = view.document().paragraph(&Path::body(0)).unwrap();
        let first_text = p.runs.iter().position(|r| r.text.contains("你好")).unwrap();
        let struck = p
            .runs
            .iter()
            .position(|r| matches!(r.annotation, Some(Annotation::Deleted(_))))
            .unwrap();
        assert!(first_text < struck, "{text}");
        // A second composition at the new caret: the same.
        let (before, start, end, after) = compose_then_commit(&mut view, "吗");
        assert!(near(before, start), "{text}: second, start");
        assert_eq!(end, after, "{text}: second, caret");
        assert!(plain(&view)[0].contains("你好吗"), "{text}");
    }
}
