//! The caret and hidden text with the formatting marks off (see
//! `doc_view/hidden_caret.rs`), and what changes with them on.

use super::*;

fn hidden_look() -> RunLook {
    RunLook {
        hidden: true,
        ..look()
    }
}

/// "fox " (0..4), hidden "SECRET " (4..11), "jumps" (11..16).
fn fox() -> Document {
    doc(vec![Block::paragraph(Paragraph {
        runs: vec![
            Run::text("fox ", look()),
            Run::text("SECRET ", hidden_look()),
            Run::text("jumps", look()),
        ],
        base: look(),
        mark: look(),
        ..Paragraph::default()
    })])
}

fn at(view: &DocView) -> usize {
    view.caret().unwrap().offset
}

fn text(view: &DocView) -> String {
    view.document().paragraph(&Path::body(0)).unwrap().text()
}

fn caret_at(view: &mut DocView, offset: usize) {
    view.set_selection(pos(0, offset), pos(0, offset));
}

#[test]
fn the_caret_steps_over_a_hidden_stretch_in_one_move() {
    let mut view = view_of(fox());
    caret_at(&mut view, 11);
    assert!(view.move_caret(Move::Left, false));
    assert_eq!(at(&view), 4);
    assert!(view.move_caret(Move::Right, false));
    assert_eq!(at(&view), 11);
    // Words, too.
    caret_at(&mut view, 16);
    view.move_caret(Move::WordLeft, false);
    assert_eq!(at(&view), 11);
    view.move_caret(Move::WordLeft, false);
    assert!(at(&view) == 4 || at(&view) == 0, "{}", at(&view));
    caret_at(&mut view, 0);
    view.move_caret(Move::WordRight, false);
    assert!(at(&view) == 4 || at(&view) == 11, "{}", at(&view));
    // Home and End are outside, a click inside goes to an edge.
    view.move_caret(Move::LineEnd, false);
    assert_eq!(at(&view), 16);
    caret_at(&mut view, 7);
    assert!(at(&view) == 4 || at(&view) == 11);
    // A selection shrinks to the edges.
    view.set_selection(pos(0, 1), pos(0, 8));
    let sel = view.selection().unwrap();
    assert_eq!((sel.0.offset, sel.1.offset), (1, 4));
}

#[test]
fn with_the_marks_on_the_caret_goes_through_hidden_text() {
    let mut view = view_of(fox());
    assert!(view.set_show_marks(true));
    caret_at(&mut view, 11);
    view.move_caret(Move::Left, false);
    assert_eq!(at(&view), 10);
    caret_at(&mut view, 7);
    assert_eq!(at(&view), 7);
}

#[test]
fn text_typed_at_the_edges_of_hidden_text_is_not_hidden() {
    for offset in [4, 11] {
        let mut view = view_of(fox());
        caret_at(&mut view, offset);
        assert!(view.type_text("x"));
        let p = view.document().paragraph(&Path::body(0)).unwrap();
        let typed = p.runs.iter().find(|r| r.text.contains('x')).unwrap();
        assert!(!typed.look.hidden, "typed at {offset}: {:?}", p.runs);
        // The hidden words are still hidden.
        assert!(
            p.runs
                .iter()
                .any(|r| r.look.hidden && r.text.contains("SECRET"))
        );
        // And the caret is after the new letter.
        assert_eq!(at(&view), offset + 1);
    }
}

#[test]
fn turning_the_marks_off_puts_a_caret_out_of_hidden_text() {
    let mut view = view_of(fox());
    assert!(view.set_show_marks(true));
    caret_at(&mut view, 7);
    assert!(view.set_show_marks(false));
    assert!(at(&view) == 4 || at(&view) == 11);
    // Typing inside, while the marks are on, stays hidden.
    let mut view = view_of(fox());
    assert!(view.set_show_marks(true));
    caret_at(&mut view, 7);
    assert!(view.type_text("Q"));
    let p = view.document().paragraph(&Path::body(0)).unwrap();
    assert!(
        p.runs
            .iter()
            .find(|r| r.text.contains('Q'))
            .unwrap()
            .look
            .hidden
    );
}

#[test]
fn backspace_and_delete_next_to_hidden_text_delete_nothing_hidden() {
    let mut view = view_of(fox());
    caret_at(&mut view, 11);
    // Next to the stretch: the caret steps over it, nothing is deleted.
    assert!(view.backspace(Unit::Cluster));
    assert_eq!(text(&view), "fox SECRET jumps");
    assert_eq!(at(&view), 4);
    // The next press deletes the shown character before it.
    assert!(view.backspace(Unit::Cluster));
    assert_eq!(text(&view), "foxSECRET jumps");
    assert_eq!(at(&view), 3);

    let mut view = view_of(fox());
    caret_at(&mut view, 4);
    assert!(view.delete_forward(Unit::Cluster));
    assert_eq!(text(&view), "fox SECRET jumps");
    assert_eq!(at(&view), 11);
    assert!(view.delete_forward(Unit::Cluster));
    assert_eq!(text(&view), "fox SECRET umps");

    // A word delete stops at the edge of the stretch.
    let mut view = view_of(fox());
    caret_at(&mut view, 16);
    assert!(view.backspace(Unit::Word));
    assert_eq!(text(&view), "fox SECRET ");

    // With the marks on it is plain text: one character at a time.
    let mut view = view_of(fox());
    assert!(view.set_show_marks(true));
    caret_at(&mut view, 11);
    assert!(view.backspace(Unit::Cluster));
    assert_eq!(text(&view), "fox SECRETjumps");
}
