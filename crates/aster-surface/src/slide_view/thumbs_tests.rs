//! The thumbnails of the strip are drawn once and again only for the slide
//! that changed.

use std::sync::Arc;

use super::*;

fn deck(slides: usize) -> SlideView {
    let source = aster_ooxml::pptx_save::blank::presentation(&[
        "Title Slide",
        "Title and Content",
        "Section Header",
        "Title Only",
        "Blank",
    ]);
    let presentation = aster_ooxml::pptx::read(source).expect("a blank deck");
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(1200, 900, 2.0);
    for _ in 1..slides {
        view.add_slide(3);
    }
    view.go_to(0);
    view
}

fn held(view: &SlideView, index: usize) -> Arc<Pixmap> {
    view.thumbs[&index].pixmap.clone()
}

#[test]
fn a_thumbnail_is_drawn_once_and_only_the_edited_slide_again() {
    let mut view = deck(4);
    view.render();
    assert_eq!(view.thumbs.len(), 4, "every visible slide has a picture");
    let before: Vec<_> = (0..4).map(|i| held(&view, i)).collect();
    // A caret blink and a selection change draw the frame again, but no
    // thumbnail.
    view.set_caret_on(false);
    view.render();
    for (i, picture) in before.iter().enumerate() {
        assert!(Arc::ptr_eq(picture, &held(&view, i)), "slide {i} kept");
    }
    // A shape on slide 2 changes that thumbnail and no other.
    view.go_to(1);
    assert!(view.insert_shape(NewShape::Rect));
    view.render();
    for (i, picture) in before.iter().enumerate() {
        let same = Arc::ptr_eq(picture, &held(&view, i));
        assert_eq!(same, i != 1, "slide {i}");
    }
}

#[test]
fn the_frame_shows_the_thumbnail_picture_as_it_is() {
    let mut view = deck(3);
    view.render();
    let frame = view.pixmap.clone();
    let strip = view.strip_width() as usize;
    let width = usize::from(view.width);
    // A thumbnail's centre pixel is the picture's centre pixel.
    let pitch = view.thumb_pitch();
    let picture = held(&view, 2);
    let (pw, ph) = (usize::from(picture.width()), usize::from(picture.height()));
    let x0 = ((STRIP_WIDTH - THUMB_WIDTH - 12.0) * view.s()).round() as usize;
    let y0 = (THUMB_GAP * view.s() + pitch * 2.0).round() as usize;
    assert!(x0 + pw < strip.min(width));
    let at = |x: usize, y: usize| frame.data()[y * width + x];
    // Inside the border the pixels are the thumbnail's.
    for (dx, dy) in [(pw / 2, ph / 2), (pw / 3, ph / 2), (pw / 2, ph / 3)] {
        assert_eq!(
            at(x0 + dx, y0 + dy),
            picture.data()[dy * pw + dx],
            "at {dx}, {dy}"
        );
    }
}
