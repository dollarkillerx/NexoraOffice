//! Tests of the edits the assistant's tools make: any slide by index, one
//! step of undo each, the user's place kept, refused while an input method
//! composes.

use std::sync::Arc;

use aster_slides::edit::TextPos;
use aster_slides::{Frame, Role};

use super::*;
use crate::slide_view::SlideView;
use crate::text_surface::ImeEvent;

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

/// Three slides on "Title and Content", the first one in front.
fn view() -> SlideView {
    let bytes = aster_ooxml::pptx_save::blank::presentation(&NAMES);
    let presentation = aster_ooxml::pptx::read(bytes).unwrap();
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(1600, 1000, 1.0);
    for _ in 0..3 {
        assert!(view.add_slide(1));
    }
    assert!(view.go_to(0));
    view.render();
    view
}

fn title_of(view: &SlideView, slide: usize) -> usize {
    view.presentation().slides[slide]
        .shapes
        .iter()
        .position(|s| s.role == Role::Title && !s.inherited)
        .expect("a title placeholder")
}

#[test]
fn another_slide_is_edited_in_one_step_and_the_view_stays_where_it_is() {
    let mut view = view();
    let before = view.presentation().slides[2].clone();
    let steps = view.depth();
    view.select_shape(title_of(&view, 0));
    let title = title_of(&view, 2);
    let done = view.edit_slide_at(2, |slide, _| {
        let body = slide.shapes[title].text.as_mut().unwrap();
        body.ensure_paragraph();
        body.insert(TextPos::default(), "Changed");
        SlideEdit::Shape(title)
    });
    assert!(done);
    assert_eq!(view.depth(), steps + 1);
    assert_eq!(view.current(), 0, "the slide in front stays in front");
    assert!(view.selection().shapes().is_empty() || view.current() == 0);
    assert_eq!(
        view.presentation().slides[2].shapes[title]
            .text
            .as_ref()
            .unwrap()
            .plain_text(),
        "Changed"
    );
    // Undo takes the change back, in one step, and shows that slide.
    assert!(view.undo());
    assert_eq!(view.presentation().slides[2], before);
    assert_eq!(view.current(), 2);
    assert!(view.redo());
    assert_eq!(view.depth(), steps + 1);
}

#[test]
fn a_closure_that_changes_nothing_makes_no_step_and_keeps_the_selection() {
    let mut view = view();
    let shape = title_of(&view, 0);
    view.select_shape(shape);
    let steps = view.depth();
    assert!(!view.edit_slide_at(0, |_, _| SlideEdit::Unchanged));
    assert!(!view.edit_slide_at(1, |_, _| SlideEdit::Unchanged));
    assert!(!view.edit_slide_at(9, |_, _| SlideEdit::Changed));
    assert_eq!(view.depth(), steps);
    assert_eq!(view.selection(), &Selection::Shape(shape));
}

#[test]
fn the_deck_is_edited_as_one_step() {
    let mut view = view();
    let steps = view.depth();
    assert!(view.edit_deck_with(|slides, current| {
        slides.remove(2);
        slides.remove(1);
        *current = 0;
        true
    }));
    assert_eq!(view.count(), 2);
    assert_eq!(view.depth(), steps + 1);
    assert!(view.undo());
    assert_eq!(view.count(), 4);
    assert!(!view.edit_deck_with(|_, _| false));
}

#[test]
fn shapes_and_tables_are_added_in_one_step_with_their_text() {
    let mut view = view();
    let steps = view.depth();
    let frame = Frame::new(100_000, 200_000, 3_000_000, 600_000);
    let made = view
        .add_shape_to(1, NewShape::RoundRect, Some(frame), |shape| {
            let body = shape.text.as_mut().unwrap();
            body.insert(TextPos::default(), "Hi");
        })
        .expect("a shape");
    assert_eq!(view.depth(), steps + 1);
    let shape = &view.presentation().slides[1].shapes[made];
    assert_eq!(shape.frame, frame);
    assert_eq!(shape.text.as_ref().unwrap().plain_text(), "Hi");
    assert_eq!(view.current(), 0);
    // A line has no text and no fill; without a frame it is in the middle.
    let line = view
        .add_shape_to(0, NewShape::Line, None, |_| {})
        .expect("a line");
    assert!(view.presentation().slides[0].shapes[line].line.is_some());
    // A table, with the first cell written.
    let table = view
        .add_table_to(2, 3, 2, None, |table| {
            let body = table.rows[0].cells[0].text.as_mut().unwrap();
            body.insert(TextPos::default(), "H");
        })
        .expect("a table");
    let shape = &view.presentation().slides[2].shapes[table];
    assert_eq!(shape.table.as_ref().unwrap().rows.len(), 3);
    assert_eq!(
        shape.table.as_ref().unwrap().rows[0].cells[0]
            .text
            .as_ref()
            .unwrap()
            .plain_text(),
        "H"
    );
    assert!(view.add_table_to(0, 0, 2, None, |_| {}).is_none());
    assert!(view.add_table_to(0, 76, 2, None, |_| {}).is_none());
    assert!(view.add_table_to(9, 2, 2, None, |_| {}).is_none());
    assert!(view.undo() && view.undo() && view.undo());
    assert!(
        view.presentation().slides[1]
            .shapes
            .iter()
            .all(|s| s.geometry != aster_slides::Geometry::RoundRect)
    );
}

#[test]
fn nothing_is_edited_while_an_input_method_composes_or_a_show_runs() {
    let mut view = view();
    let shape = title_of(&view, 0);
    view.select_shape(shape);
    view.enter(false);
    assert!(view.ime(ImeEvent::Preedit {
        text: "ni".to_owned(),
        cursor: None,
    }));
    assert!(view.is_composing() && !view.can_assist() && !view.can_assist_deck());
    let version = view.version();
    assert!(!view.edit_slide_at(0, |_, _| SlideEdit::Changed));
    assert!(!view.edit_deck_with(|_, _| true));
    assert!(view.add_shape_to(0, NewShape::Rect, None, |_| {}).is_none());
    assert_eq!(view.version(), version);
    assert!(view.is_composing());
    view.ime(ImeEvent::Commit("你".to_owned()));
    assert!(view.can_assist());
    view.start_show();
    assert!(!view.can_assist());
    assert!(!view.edit_slide_at(0, |_, _| SlideEdit::Changed));
    view.end_show();
}

#[test]
fn find_all_lists_the_matches_in_the_order_they_are_searched() {
    let mut view = view();
    for slide in [2, 0] {
        let title = title_of(&view, slide);
        assert!(view.edit_slide_at(slide, |s, _| {
            let body = s.shapes[title].text.as_mut().unwrap();
            body.ensure_paragraph();
            body.insert(TextPos::default(), "alpha beta alpha");
            SlideEdit::Shape(title)
        }));
    }
    let found = view.find_all("alpha", FindOptions::default());
    assert_eq!(found.len(), 4);
    assert_eq!(
        found.iter().map(|m| m.slide).collect::<Vec<_>>(),
        vec![0, 0, 2, 2]
    );
    assert_eq!(view.match_count("alpha", FindOptions::default()), 4);
    assert!(view.find_all("", FindOptions::default()).is_empty());
    assert_eq!(view.selected_text(), "");
}
