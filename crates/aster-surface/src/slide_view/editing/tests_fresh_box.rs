//! A new text box left empty is taken away when the selection leaves it.

use std::sync::Arc;

use super::*;
use crate::slide_view::SlideView;

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn view() -> SlideView {
    let source = aster_ooxml::pptx_save::blank::presentation(&NAMES);
    let mut view = SlideView::new(Arc::new(aster_ooxml::pptx::read(source).unwrap()));
    view.resize(1600, 1000, 1.0);
    view.render();
    view.go_to(0);
    view
}

fn shapes(view: &SlideView) -> usize {
    view.presentation().slides[view.current()].shapes.len()
}

#[test]
fn clicking_elsewhere_takes_an_empty_new_box_away_without_a_trace() {
    let mut view = view();
    let before = shapes(&view);
    let depth = view.depth();
    assert!(view.insert_shape(NewShape::TextBox));
    assert_eq!(shapes(&view), before + 1);
    assert_eq!(view.depth(), depth + 1);
    // A click on the empty corner of the slide.
    let (page, per) = view.page();
    assert!(view.press(page.x0 + 5.0 * per, page.y0 + 5.0 * per, false, 1));
    view.release();
    assert_eq!(shapes(&view), before);
    assert_eq!(view.depth(), depth);
    // Nothing to redo either.
    assert!(!view.redo());
    assert_eq!(view.selection(), &Selection::None);
}

#[test]
fn escape_twice_and_another_slide_do_the_same() {
    let mut view = view();
    let before = shapes(&view);
    assert!(view.insert_shape(NewShape::TextBox));
    assert!(view.escape());
    // Out of the text: the box is still selected and stays.
    assert_eq!(shapes(&view), before + 1);
    assert!(view.escape());
    assert_eq!(shapes(&view), before);

    assert!(view.insert_shape(NewShape::TextBox));
    assert!(view.add_slide(4));
    // The slide list changed: the box is no longer the last step and stays.
    assert_eq!(view.presentation().slides[0].shapes.len(), before + 1);

    let mut view = self::view();
    assert!(view.add_slide(4));
    view.go_to(0);
    let before = shapes(&view);
    assert!(view.insert_shape(NewShape::TextBox));
    assert!(view.go_to(1));
    assert_eq!(view.presentation().slides[0].shapes.len(), before);
}

#[test]
fn a_box_that_had_text_stays_even_when_the_text_is_gone() {
    let mut view = view();
    let before = shapes(&view);
    assert!(view.insert_shape(NewShape::TextBox));
    assert!(view.type_text("a"));
    assert!(view.delete(false));
    assert!(view.escape());
    assert!(view.escape());
    assert_eq!(shapes(&view), before + 1);
}

#[test]
fn a_box_that_was_moved_or_made_before_stays() {
    let mut view = view();
    let before = shapes(&view);
    assert!(view.insert_shape(NewShape::TextBox));
    assert!(view.escape());
    assert!(view.nudge(100_000, 0));
    assert!(view.escape());
    assert_eq!(shapes(&view), before + 1);
    // A shape that is not a text box is never taken away.
    assert!(view.insert_shape(NewShape::Rect));
    assert!(view.escape());
    assert_eq!(shapes(&view), before + 2);
}

#[test]
fn a_second_new_box_takes_the_first_empty_one_with_it() {
    let mut view = view();
    let before = shapes(&view);
    assert!(view.insert_shape(NewShape::TextBox));
    assert!(view.insert_shape(NewShape::TextBox));
    assert_eq!(shapes(&view), before + 1);
    // Undo takes the one box away and no more.
    assert!(view.undo());
    assert_eq!(shapes(&view), before);
}

#[test]
fn plain_text_pasted_as_a_new_box_is_one_step() {
    let mut view = view();
    let before = shapes(&view);
    let depth = view.depth();
    // What the shell does with no caret: a new box, then the paste.
    assert!(view.insert_shape(NewShape::TextBox));
    assert!(view.paste("pasted words\nsecond line"));
    assert_eq!(view.depth(), depth + 1);
    assert_eq!(shapes(&view), before + 1);
    let shape = view.selection().shape().unwrap();
    let body = view.presentation().slides[0].shapes[shape]
        .text
        .clone()
        .unwrap();
    assert_eq!(
        body.text_in(Default::default(), body.end()),
        "pasted words\nsecond line"
    );
    // More typing joins the same step; the box with its text is not pruned.
    assert!(view.type_text("!"));
    assert_eq!(view.depth(), depth + 1);
    assert!(view.escape());
    assert!(view.escape());
    assert_eq!(shapes(&view), before + 1);
    // One undo takes the box and its text away; redo brings both back.
    assert!(view.undo());
    assert_eq!(shapes(&view), before);
    assert_eq!(view.depth(), depth);
    assert!(view.redo());
    assert_eq!(shapes(&view), before + 1);
}

#[test]
fn a_paste_into_a_box_that_has_text_is_not_joined_with_the_box() {
    let mut view = view();
    let before = shapes(&view);
    assert!(view.insert_shape(NewShape::TextBox));
    assert!(view.type_text("a"));
    assert!(view.paste("b"));
    // The text goes (the typing joins the typing); the box stays.
    assert!(view.undo());
    assert_eq!(shapes(&view), before + 1);
}

#[test]
fn undo_before_leaving_leaves_nothing_to_prune() {
    let mut view = view();
    let before = shapes(&view);
    assert!(view.insert_shape(NewShape::TextBox));
    assert!(view.undo());
    view.escape();
    assert_eq!(shapes(&view), before);
    assert!(view.redo());
    assert_eq!(shapes(&view), before + 1);
}
