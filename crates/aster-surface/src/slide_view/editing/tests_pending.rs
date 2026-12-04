//! A character format chosen where the caret touches no word waits for the
//! next typed text (see `pending.rs`).

use std::sync::Arc;

use aster_slides::Run;
use aster_slides::edit::TextPos;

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
    if !text.is_empty() {
        assert!(view.type_text(text));
    }
    place(&mut view, offset);
    view
}

fn place(view: &mut SlideView, offset: usize) {
    let shape = view.selection().shape().unwrap();
    let at = TextPos::new(0, offset);
    view.selection = Selection::Text {
        shape,
        cell: None,
        anchor: at,
        caret: at,
    };
}

fn runs(view: &SlideView) -> Vec<Run> {
    let shape = view.selection().shape().unwrap();
    view.presentation().slides[0].shapes[shape]
        .text
        .as_ref()
        .unwrap()
        .paragraphs[0]
        .runs
        .clone()
}

fn text_with(view: &SlideView, f: impl Fn(&Run) -> bool) -> String {
    runs(view)
        .iter()
        .filter(|r| f(r))
        .map(|r| r.text.as_str())
        .collect()
}

fn whole(view: &SlideView) -> String {
    runs(view).iter().map(|r| r.text.as_str()).collect()
}

#[test]
fn bold_after_a_space_applies_to_the_next_typed_text_only() {
    let mut view = view_with("one ", 4);
    let depth = view.depth();
    assert!(!view.has_pending_format());
    assert!(view.format(TextFormat::Bold));
    // Nothing is written yet: no step, no change to the runs.
    assert_eq!(view.depth(), depth);
    assert_eq!(text_with(&view, |r| r.bold), "");
    assert!(view.has_pending_format());
    // The state query shows it.
    assert!(view.look().unwrap().bold);
    assert!(view.type_text("two"));
    assert_eq!(whole(&view), "one two");
    assert_eq!(text_with(&view, |r| r.bold), "two");
    assert!(!view.has_pending_format());
    // The caret is in the bold word now, and the next text goes on in bold as
    // usual.
    assert!(view.type_text("er"));
    assert_eq!(text_with(&view, |r| r.bold), "twoer");
}

#[test]
fn the_toggle_works_on_the_pending_format() {
    let mut view = view_with("one ", 4);
    assert!(view.format(TextFormat::Bold));
    assert!(view.format(TextFormat::Bold));
    assert!(!view.look().unwrap().bold);
    assert!(view.type_text("x"));
    assert_eq!(text_with(&view, |r| r.bold), "");
}

#[test]
fn several_formats_add_up_and_the_typed_text_undoes() {
    let mut view = view_with("one ", 4);
    assert!(view.format(TextFormat::Bold));
    assert!(view.format(TextFormat::Italic));
    assert!(view.format(TextFormat::Size(40.0)));
    assert!(view.format(TextFormat::Color(Some([255, 0, 0, 255]))));
    assert!(view.format(TextFormat::Font("Courier New".into())));
    let look = view.look().unwrap();
    assert!(look.bold && look.italic);
    assert_eq!(look.size, 40.0);
    assert_eq!(look.color, Some([255, 0, 0, 255]));
    assert_eq!(look.font.as_deref(), Some("Courier New"));
    assert!(view.type_text("new"));
    let typed: Vec<Run> = runs(&view).into_iter().filter(|r| r.bold).collect();
    assert_eq!(typed.len(), 1);
    let run = &typed[0];
    assert_eq!(run.text, "new");
    assert!(run.italic);
    assert_eq!(run.size, 40.0);
    assert_eq!(run.color, Some([255, 0, 0, 255]));
    assert_eq!(run.font.as_deref(), Some("Courier New"));
    // The typing joins the typing before it (the usual rule): one undo.
    assert!(view.undo());
    assert!(!whole(&view).contains("new"));
}

#[test]
fn moving_the_caret_or_selecting_another_shape_drops_it() {
    let mut view = view_with("one two ", 8);
    assert!(view.format(TextFormat::Italic));
    assert!(view.has_pending_format());
    assert!(view.move_caret(CaretMove::Left, false));
    assert!(view.move_caret(CaretMove::Right, false));
    assert!(!view.has_pending_format());
    assert!(!view.look().unwrap().italic);
    assert!(view.type_text("x"));
    assert_eq!(text_with(&view, |r| r.italic), "");

    // Another shape selected: gone, and it does not come back.
    let mut view = view_with("one ", 4);
    assert!(view.format(TextFormat::Underline));
    let shape = view.selection().shape().unwrap();
    assert!(view.insert_shape(NewShape::Rect));
    assert!(!view.has_pending_format());
    view.select_shape(shape);
    place(&mut view, 4);
    assert!(!view.has_pending_format());
    assert!(view.type_text("y"));
    assert_eq!(text_with(&view, |r| r.underline), "");
}

#[test]
fn a_caret_that_touches_a_word_formats_the_word_as_before() {
    let mut view = view_with("one two", 3);
    assert!(view.format(TextFormat::Bold));
    assert!(!view.has_pending_format());
    assert_eq!(text_with(&view, |r| r.bold), "one");
}

#[test]
fn an_empty_paragraph_keeps_its_rule_of_the_end_mark() {
    let mut view = view_with("", 0);
    assert!(view.format(TextFormat::Bold));
    assert!(!view.has_pending_format());
    assert!(view.look().unwrap().bold);
    assert!(view.type_text("a"));
    assert_eq!(text_with(&view, |r| r.bold), "a");
}

#[test]
fn between_two_spaces_and_a_selection_are_told_apart() {
    let mut view = view_with("a  b", 2);
    assert!(view.format(TextFormat::SizeStep(true)));
    assert!(view.has_pending_format());
    let size = view.look().unwrap().size;
    assert!(view.type_text("m"));
    assert_eq!(text_with(&view, |r| r.size == size && r.text == "m"), "m");
    // A selected range is formatted at once, with nothing pending.
    let mut view = view_with("one two", 0);
    let shape = view.selection().shape().unwrap();
    view.selection = Selection::Text {
        shape,
        cell: None,
        anchor: TextPos::new(0, 0),
        caret: TextPos::new(0, 3),
    };
    assert!(view.format(TextFormat::Bold));
    assert!(!view.has_pending_format());
    assert_eq!(text_with(&view, |r| r.bold), "one");
}

#[test]
fn a_format_that_is_not_a_character_format_is_not_kept() {
    let mut view = view_with("one ", 4);
    assert!(view.format(TextFormat::Bullets));
    assert!(!view.has_pending_format());
}
