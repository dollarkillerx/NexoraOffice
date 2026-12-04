//! Tests of the pictures of what the show does next.

use std::sync::Arc;

use aster_slides::{
    Effect, EffectClass, Fill, Frame, Geometry, Role, Shape, ShapeSource, Start, Step,
};

use super::*;

fn red_box(id: u32) -> Shape {
    let mut shape = Shape::new(
        Frame::new(500_000, 1_000_000, 2_000_000, 2_000_000),
        Geometry::Rect,
        Role::Shape,
    );
    shape.fill = Some(Fill::Solid([255, 0, 0, 255]));
    shape.source = Some(ShapeSource {
        id,
        ..Default::default()
    });
    shape
}

fn entrance(shape: u32) -> Step {
    Step {
        effects: vec![Effect {
            shape,
            paragraphs: None,
            class: EffectClass::Entrance,
            preset: 10,
            subtype: 0,
            start: Start::OnClick,
            delay_ms: 0,
            duration_ms: 500,
            ..Default::default()
        }],
        auto: false,
    }
}

/// Slide 0 has one box that comes in on a click; slide 1 is blank and
/// hidden; slide 2 has a box that comes in on a click.
fn deck() -> SlideView {
    let names = [
        "Title Slide",
        "Title and Content",
        "Section Header",
        "Title Only",
        "Blank",
    ];
    let bytes = aster_ooxml::pptx_save::blank::presentation(&names);
    let presentation = aster_ooxml::pptx::read(bytes).unwrap();
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(800, 500, 1.0);
    view.add_slide(4);
    view.add_slide(4);
    view.go_to(0);
    let slides = &mut Arc::make_mut(&mut view.presentation).slides;
    for slide in slides.iter_mut() {
        slide.shapes.clear();
    }
    slides[0].shapes.push(red_box(10));
    slides[0].animation = vec![entrance(10)];
    slides[1].hidden = true;
    slides[2].shapes.push(red_box(20));
    slides[2].animation = vec![entrance(20)];
    view.forget(None);
    view
}

fn red_at(picture: &Picture, x_emu: i64, y_emu: i64, view: &SlideView) -> bool {
    let (w, h, bytes) = picture;
    let (sw, sh) = view.presentation.size;
    let px = (x_emu as f64 / sw as f64 * f64::from(*w)) as usize;
    let py = (y_emu as f64 / sh as f64 * f64::from(*h)) as usize;
    let at = (py * usize::from(*w) + px) * 4;
    bytes[at..at + 3] == [255, 0, 0]
}

#[test]
fn the_next_thing_is_the_step_then_the_next_visible_slide_then_the_end() {
    let mut view = deck();
    assert_eq!(view.show_next_up(), None, "no show runs");
    view.start_show();
    assert_eq!(view.show_next_up(), Some(ShowNext::Step));
    view.show_next();
    // The hidden slide is skipped.
    assert_eq!(view.show_next_up(), Some(ShowNext::Slide(2)));
    view.show_next();
    assert_eq!(view.show_status().slide, 3);
    assert_eq!(view.show_next_up(), Some(ShowNext::Step));
    view.show_next();
    assert_eq!(view.show_next_up(), Some(ShowNext::End));
    assert!(view.render_show_next(200, 120).is_none());
}

#[test]
fn the_picture_of_the_next_step_has_it_played_and_the_show_is_untouched() {
    let mut view = deck();
    view.start_show();
    let before = view.show_status();
    let next = view.render_show_next(320, 200).expect("a picture");
    assert!(red_at(&next, 1_500_000, 2_000_000, &view), "the step is in");
    // The slide on screen has not had the step.
    assert_eq!(view.show_status(), before);
    // The picture of the next step does not stay in the drawing.
    assert!(view.show.preview.is_none());
}

#[test]
fn the_next_slide_is_shown_as_it_first_appears() {
    let mut view = deck();
    view.start_show();
    view.show_next();
    assert_eq!(view.show_next_up(), Some(ShowNext::Slide(2)));
    let next = view.render_show_next(320, 200).expect("a picture");
    // Its box has not come in yet.
    assert!(!red_at(&next, 1_500_000, 2_000_000, &view));
    let thumb = view.render_thumbnail(2, 160, 100).expect("a thumbnail");
    assert!(red_at(&thumb, 1_500_000, 2_000_000, &view), "as it ends");
}

#[test]
fn pictures_keep_the_slide_shape_and_fit_the_box() {
    let view = deck();
    let (w, h) = view.fitted_size(320, 320);
    assert!(w <= 320 && h <= 320 && w > h, "{w}x{h}");
    assert_eq!(view.fitted_size(0, 0), (1, 1));
    assert!(view.slide_is_hidden(1) && !view.slide_is_hidden(0));
    assert!(!view.slide_is_hidden(99));
}
