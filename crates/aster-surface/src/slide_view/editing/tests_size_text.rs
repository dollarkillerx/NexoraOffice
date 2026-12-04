//! A slide size change with "Ensure Fit" scales the text and the outlines
//! with the frames, in the model and in the saved file.

use std::sync::Arc;

use aster_slides::Role;
use aster_slides::deck::{STANDARD, SizeScale};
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

fn source() -> Vec<u8> {
    aster_ooxml::pptx_save::blank::presentation(&NAMES)
}

fn deck() -> SlideView {
    let mut view = SlideView::new(Arc::new(aster_ooxml::pptx::read(source()).unwrap()));
    view.resize(1600, 1000, 1.0);
    view.render();
    view.go_to(0);
    // A text box with its own size, a rectangle with an outline and the
    // title placeholder with text (its size comes from the master).
    assert!(view.insert_shape(NewShape::TextBox));
    assert!(view.type_text("own size"));
    let shape = view.selection().shape().unwrap();
    view.selection = Selection::Text {
        shape,
        cell: None,
        anchor: TextPos::new(0, 0),
        caret: TextPos::new(0, 8),
    };
    assert!(view.format(TextFormat::Size(20.0)));
    assert!(view.insert_shape(NewShape::Rect));
    let title = view.presentation().slides[0]
        .shapes
        .iter()
        .position(|s| !s.inherited && s.role == Role::Title)
        .expect("a title");
    view.select_shape(title);
    assert!(view.type_text("A title"));
    view
}

/// The size of the first run of the first shape with `text` on slide 0.
fn size_of(presentation: &aster_slides::Presentation, text: &str) -> f32 {
    presentation.slides[0]
        .shapes
        .iter()
        .filter_map(|s| s.text.as_ref())
        .flat_map(|b| b.paragraphs.iter())
        .flat_map(|p| p.runs.iter())
        .find(|r| r.text.contains(text))
        .unwrap_or_else(|| panic!("a run with {text}"))
        .size
}

fn outline_of(presentation: &aster_slides::Presentation) -> i64 {
    presentation.slides[0]
        .shapes
        .iter()
        .filter(|s| !s.inherited && s.text.as_ref().is_none_or(|t| t.plain_text().is_empty()))
        .find_map(|s| s.line.as_ref().map(|l| l.width))
        .expect("an outlined shape")
}

#[test]
fn ensure_fit_scales_text_and_outlines_in_the_model_the_saved_file_and_undo() {
    let mut view = deck();
    let first = view.presentation().clone();
    let (own, title, line) = (
        size_of(&first, "own size"),
        size_of(&first, "A title"),
        outline_of(&first),
    );
    assert_eq!(own, 20.0);
    assert!(view.set_slide_size(STANDARD.0, STANDARD.1, SizeScale::Fit));
    let k = 0.75_f32;
    let now = view.presentation().clone();
    assert_eq!(size_of(&now, "own size"), own * k);
    assert_eq!(size_of(&now, "A title"), title * k);
    assert_eq!(outline_of(&now), (line as f64 * 0.75).round() as i64);
    // The saved file says the same when it is read again: the own size is
    // written, the inherited one comes from the master, scaled in its part.
    let saved = aster_ooxml::pptx_save::save(source(), &now).unwrap();
    let back = aster_ooxml::pptx::read(saved.clone()).unwrap();
    assert_eq!(size_of(&back, "own size"), own * k);
    assert_eq!(size_of(&back, "A title"), title * k);
    assert_eq!(outline_of(&back), outline_of(&now));
    // Back to 16:9 the height is the same: the scale is 1, nothing changes.
    let mut view2 = view_from(saved);
    assert!(view2.set_slide_size(
        aster_slides::deck::WIDESCREEN.0,
        aster_slides::deck::WIDESCREEN.1,
        SizeScale::Fit
    ));
    assert_eq!(size_of(view2.presentation(), "own size"), own * k);
    // One undo takes it all back.
    assert!(view.undo());
    assert_eq!(size_of(view.presentation(), "own size"), own);
    assert_eq!(size_of(view.presentation(), "A title"), title);
    assert_eq!(outline_of(view.presentation()), line);
    // "Keep" leaves sizes alone.
    assert!(view.set_slide_size(STANDARD.0, STANDARD.1, SizeScale::Keep));
    assert_eq!(size_of(view.presentation(), "own size"), own);
}

fn view_from(bytes: Vec<u8>) -> SlideView {
    let mut view = SlideView::new(Arc::new(aster_ooxml::pptx::read(bytes).unwrap()));
    view.resize(1600, 1000, 1.0);
    view.render();
    view
}

#[test]
fn text_made_after_a_size_change_has_the_scaled_inherited_size() {
    let mut view = deck();
    assert!(view.set_slide_size(STANDARD.0, STANDARD.1, SizeScale::Fit));
    view.go_to(0);
    assert!(view.insert_shape(NewShape::TextBox));
    assert!(view.type_text("fresh"));
    let now = view.presentation().clone();
    // A new text box inherits 18 points scaled.
    assert_eq!(size_of(&now, "fresh"), 13.5);
    let saved = aster_ooxml::pptx_save::save(source(), &now).unwrap();
    let back = aster_ooxml::pptx::read(saved).unwrap();
    assert_eq!(size_of(&back, "fresh"), 13.5);
}
