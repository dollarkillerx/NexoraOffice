//! A caret stands for the word it touches: the character formats, the
//! older formats, change of case and the link command change the same
//! range, and the state queries read it.

use std::sync::Arc;

use aster_slides::edit::TextPos;
use aster_slides::link::LinkKind;
use aster_slides::{Caps, CaseChange};

use super::*;
use crate::slide_view::SlideView;

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

/// A text box with `text`, the caret at byte `offset` of it.
fn view_with(text: &str, offset: usize) -> SlideView {
    let source = aster_ooxml::pptx_save::blank::presentation(&NAMES);
    let mut view = SlideView::new(Arc::new(aster_ooxml::pptx::read(source).unwrap()));
    view.resize(1600, 1000, 1.0);
    view.render();
    view.go_to(0);
    assert!(view.insert_shape(NewShape::TextBox));
    assert!(view.type_text(text));
    let shape = view.selection().shape().unwrap();
    let at = TextPos::new(0, offset);
    view.selection = Selection::Text {
        shape,
        cell: None,
        anchor: at,
        caret: at,
    };
    view
}

/// The text of the runs that satisfy `f`, joined.
fn runs_with(view: &SlideView, f: impl Fn(&aster_slides::Run) -> bool) -> String {
    let shape = view.selection().shape().unwrap();
    view.presentation().slides[0].shapes[shape]
        .text
        .as_ref()
        .unwrap()
        .paragraphs
        .iter()
        .flat_map(|p| p.runs.iter())
        .filter(|r| f(r))
        .map(|r| r.text.as_str())
        .collect()
}

#[test]
fn every_command_hits_the_word_before_a_space() {
    // The caret is right after "example" in "example more".
    let mut view = view_with("example more", 7);
    assert!(view.format(TextFormat::Bold));
    assert_eq!(runs_with(&view, |r| r.bold), "example");
    assert!(view.format(TextFormat::Italic));
    assert_eq!(runs_with(&view, |r| r.italic), "example");
    assert!(view.format(TextFormat::Underline));
    assert_eq!(runs_with(&view, |r| r.underline), "example");
    assert!(view.format(TextFormat::Size(30.0)));
    assert_eq!(runs_with(&view, |r| r.size == 30.0), "example");

    // The formats of the third batch.
    assert!(view.set_strike(Strike::Double));
    assert_eq!(runs_with(&view, |r| r.strike), "example");
    assert!(view.set_caps(Caps::All));
    assert_eq!(runs_with(&view, |r| r.caps == Caps::All), "example");
    assert!(view.set_char_spacing(3.0));
    assert_eq!(runs_with(&view, |r| r.spacing == 3.0), "example");

    // Change of case and the link.
    let mut view = view_with("example more", 7);
    assert!(view.change_case(CaseChange::Upper));
    assert_eq!(runs_with(&view, |_| true), "EXAMPLE more");
    let mut view = view_with("example more", 7);
    let link = LinkKind::address("example.com/a").unwrap();
    assert!(view.set_link(Some(link), None));
    assert_eq!(runs_with(&view, |r| r.link.is_some()), "example");
}

#[test]
fn the_state_queries_read_what_the_commands_change() {
    // "bold more": the caret after "bold" asks for the look of "bold".
    let mut view = view_with("bold more", 4);
    assert!(view.format(TextFormat::Bold));
    assert!(view.look().unwrap().bold);
    // The same caret one step on, at the space, is after the bold word too;
    // a caret inside "more" is not bold.
    let shape = view.selection().shape().unwrap();
    for (offset, bold) in [(0, true), (2, true), (4, true), (6, false), (9, false)] {
        let at = TextPos::new(0, offset);
        view.selection = Selection::Text {
            shape,
            cell: None,
            anchor: at,
            caret: at,
        };
        assert_eq!(view.look().unwrap().bold, bold, "offset {offset}");
    }
    // Underline of the word with the caret at its end shows in the state.
    let at = TextPos::new(0, 9);
    view.selection = Selection::Text {
        shape,
        cell: None,
        anchor: at,
        caret: at,
    };
    assert!(view.set_strike(Strike::Single));
    assert_eq!(view.char_state().unwrap().strike, Some(Strike::Single));
    let at = TextPos::new(0, 4);
    view.selection = Selection::Text {
        shape,
        cell: None,
        anchor: at,
        caret: at,
    };
    assert_eq!(view.char_state().unwrap().strike, Some(Strike::None));
}

#[test]
fn a_caret_without_a_word_changes_nothing_and_is_one_undo_step() {
    // Between two spaces, and after a full stop: no word, no change.
    for (text, offset) in [("a  b", 2), ("end. next", 4)] {
        let mut view = view_with(text, offset);
        let _ = view.format(TextFormat::Bold);
        assert_eq!(runs_with(&view, |r| r.bold), "", "{text}");
        assert!(!view.change_case(CaseChange::Upper));
        assert_eq!(runs_with(&view, |_| true), text);
    }
    // One undo step undoes the format of a word.
    let mut view = view_with("example more", 7);
    assert!(view.format(TextFormat::Bold));
    assert!(view.undo());
    assert_eq!(runs_with(&view, |r| r.bold), "");
}

#[test]
fn a_caret_at_the_end_of_the_text_and_next_to_chinese() {
    let mut view = view_with("你好 end", 9);
    assert!(view.format(TextFormat::Bold));
    assert_eq!(runs_with(&view, |r| r.bold), "end");
    let mut view = view_with("你好 end", 3);
    assert!(view.format(TextFormat::Bold));
    assert_eq!(runs_with(&view, |r| r.bold), "你好");
}
