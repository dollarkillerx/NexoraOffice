//! Shapes, text boxes, tables and pictures inserted one after another do
//! not land exactly on each other.

use std::sync::Arc;

use aster_slides::Frame;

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

fn own_frames(view: &SlideView) -> Vec<Frame> {
    view.presentation().slides[0]
        .shapes
        .iter()
        .filter(|s| !s.inherited)
        .map(|s| s.frame)
        .collect()
}

#[test]
fn three_inserts_give_three_frames_and_undo_is_one_step() {
    let mut view = view();
    let before = own_frames(&view).len();
    for _ in 0..3 {
        assert!(view.insert_shape(NewShape::Rect));
    }
    let frames = own_frames(&view);
    let new = &frames[before..];
    assert_eq!(new.len(), 3);
    assert_ne!(new[0], new[1]);
    assert_ne!(new[1], new[2]);
    assert_ne!(new[0], new[2]);
    // Down and to the right, by the same size.
    assert!(new[1].x > new[0].x && new[1].y > new[0].y);
    assert_eq!(new[0].width, new[2].width);
    assert!(view.undo());
    assert_eq!(own_frames(&view).len(), before + 2);
}

#[test]
fn text_boxes_tables_and_pictures_step_aside_too() {
    let mut view = view();
    assert!(view.insert_shape(NewShape::TextBox));
    assert!(view.insert_shape(NewShape::TextBox));
    assert!(view.insert_table(2, 2));
    assert!(view.insert_table(2, 2));
    let image: Arc<[u8]> = Arc::from(&b"not decoded here"[..]);
    assert!(view.insert_picture(image.clone(), (100, 100)));
    assert!(view.insert_picture(image, (100, 100)));
    let frames = own_frames(&view);
    let n = frames.len();
    assert_ne!(frames[n - 6].x, frames[n - 5].x);
    assert_ne!(frames[n - 4].x, frames[n - 3].x);
    assert_ne!(frames[n - 2].x, frames[n - 1].x);
}

#[test]
fn many_inserts_end_and_stay_on_the_slide() {
    let mut view = view();
    let (w, h) = view.presentation().size;
    for _ in 0..120 {
        assert!(view.insert_shape(NewShape::Ellipse));
    }
    for f in own_frames(&view) {
        assert!(f.x >= 0 && f.y >= 0 && f.x + f.width <= w && f.y + f.height <= h);
    }
}
