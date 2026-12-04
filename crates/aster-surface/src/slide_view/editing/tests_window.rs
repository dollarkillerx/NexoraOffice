//! Tests of the two small queries the window's fourth batch added:
//! `set_picture_looks` (three numbers, one step of undo) and
//! `is_dragging_adjust`.

use super::tests_picture::{shape, with_picture};
use super::*;
use crate::slide_view::SlideView;

#[test]
fn three_looks_are_set_together_as_one_step_and_none_is_left_alone() {
    let (mut view, i) = with_picture(80, 40);
    let steps = view.depth();
    assert!(view.set_picture_looks(Some(30.0), Some(-20.0), Some(15.0)));
    assert_eq!(view.depth(), steps + 1);
    let look = shape(&view, i).picture.as_ref().unwrap().look;
    assert!((look.transparency - 0.3).abs() < 1e-6);
    assert!((look.brightness + 0.2).abs() < 1e-6);
    assert!((look.contrast - 0.15).abs() < 1e-6);
    // A field left out is not touched; values out of range are brought in.
    assert!(view.set_picture_looks(None, Some(500.0), None));
    let look = shape(&view, i).picture.as_ref().unwrap().look;
    assert!((look.transparency - 0.3).abs() < 1e-6);
    assert_eq!(look.brightness, 1.0);
    // Nothing new, nothing step; not a number, refused.
    let steps = view.depth();
    assert!(!view.set_picture_looks(None, None, None));
    assert!(!view.set_picture_looks(Some(f64::NAN), Some(1.0), None));
    assert_eq!(view.depth(), steps);
    assert!(view.undo());
    assert_eq!(
        shape(&view, i).picture.as_ref().unwrap().look.brightness,
        -0.2
    );
}

#[test]
fn looks_are_refused_without_a_picture() {
    let mut view: SlideView = super::tests_picture::deck_view();
    assert!(view.add_slide(4));
    assert!(!view.set_picture_looks(Some(10.0), None, None));
}

#[test]
fn a_drag_of_a_yellow_handle_is_told_from_other_drags() {
    let (mut view, _) = with_picture(80, 40);
    assert!(!view.is_dragging_adjust());
    assert!(view.insert_shape(NewShape::Preset("roundRect")));
    let handle = view.adjust_handle_points()[0];
    assert!(view.press(handle.0, handle.1, false, 1));
    assert!(view.is_dragging_adjust());
    assert!(view.drag(handle.0 + 30.0, handle.1, false));
    assert!(view.is_dragging_adjust());
    assert!(view.release());
    assert!(!view.is_dragging_adjust());
}
