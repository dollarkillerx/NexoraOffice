//! Drawing guides on a slide: shown or not, added, dragged, deleted by
//! dragging off the slide, undone, snapped to, and drawn in the editor only.

use std::sync::Arc;

use aster_slides::{Fill, Frame, Geometry, GuideOrientation, Role, Shape};

use crate::slide_view::{Cursor, SlideView};

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn view_with(shapes: Vec<Shape>) -> SlideView {
    let source = aster_ooxml::pptx_save::blank::presentation(&NAMES);
    let mut presentation = aster_ooxml::pptx::read(source).unwrap();
    presentation.slides[0].shapes.retain(|s| s.inherited);
    presentation.slides[0].shapes.extend(shapes);
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(1600, 1000, 1.0);
    view.render();
    view.go_to(0);
    view
}

fn view() -> SlideView {
    view_with(Vec::new())
}

fn shape(x: i64, y: i64, w: i64, h: i64) -> Shape {
    let mut shape = Shape::new(Frame::new(x, y, w, h), Geometry::Rect, Role::Shape);
    shape.fill = Some(Fill::Solid([0x40, 0x80, 0xc0, 0xff]));
    shape
}

fn guides(view: &SlideView) -> Vec<(GuideOrientation, i64)> {
    view.presentation()
        .guides()
        .iter()
        .map(|g| (g.orientation, g.position))
        .collect()
}

fn pixel(view: &mut SlideView, x: f64, y: f64) -> [u8; 4] {
    let width = usize::from(view.size().0);
    let pixmap = view.render();
    let data = pixmap.data_as_u8_slice();
    let at = (y as usize * width + x as usize) * 4;
    [data[at], data[at + 1], data[at + 2], data[at + 3]]
}

#[test]
fn guides_are_hidden_to_begin_with_and_adding_one_shows_them() {
    let mut view = view();
    assert!(!view.guides_shown());
    assert!(view.can_add_guide());
    let at = view.add_guide(GuideOrientation::Vertical).unwrap();
    assert_eq!(at, 0);
    assert!(view.guides_shown());
    let (w, h) = view.presentation().size;
    assert_eq!(guides(&view), [(GuideOrientation::Vertical, w / 2)]);
    view.add_guide(GuideOrientation::Horizontal).unwrap();
    assert_eq!(guides(&view)[1], (GuideOrientation::Horizontal, h / 2));
    // Each add is a step; undo and redo go through them.
    assert!(view.undo());
    assert_eq!(view.presentation().guides().len(), 1);
    assert!(view.undo());
    assert!(view.presentation().guides().is_empty());
    assert!(view.redo());
    assert!(view.redo());
    assert_eq!(view.presentation().guides().len(), 2);
}

#[test]
fn a_guide_is_added_where_the_pointer_is_and_stays_on_the_slide() {
    let mut view = view();
    let (x, y) = view.screen_point(3_000_000, 2_000_000);
    view.add_guide_at(GuideOrientation::Vertical, x, y).unwrap();
    let g = guides(&view)[0].1;
    assert!((g - 3_000_000).abs() < 3_000);
    view.add_guide_at(GuideOrientation::Horizontal, x, -500.0)
        .unwrap();
    assert_eq!(guides(&view)[1].1, 0);
    view.add_guide_at(GuideOrientation::Vertical, f64::NAN, 0.0);
}

#[test]
fn a_guide_is_taken_moved_and_the_move_is_one_step() {
    let mut view = view();
    view.add_guide(GuideOrientation::Vertical);
    let (w, h) = view.presentation().size;
    let (x, y) = view.screen_point(w / 2, h / 4);
    assert_eq!(view.cursor_at(x, y), Cursor::GuideVertical);
    assert_eq!(view.cursor_at(x + 30.0, y), Cursor::Default);
    assert!(!view.press(x, y, false, 1));
    assert!(view.guide_drag().is_some());
    assert!(view.drag(x - 100.0, y + 50.0, false));
    let now = view.guide_drag().unwrap();
    assert_eq!(now.orientation, GuideOrientation::Vertical);
    assert!(!now.deleting);
    assert!(now.position < w / 2);
    assert_eq!(view.cursor_at(x - 100.0, y), Cursor::GuideVertical);
    assert!(view.release());
    assert!(view.guide_drag().is_none());
    let moved = guides(&view)[0].1;
    assert!(moved < w / 2);
    assert!(view.undo());
    assert_eq!(guides(&view)[0].1, w / 2);
    assert!(view.redo());
    assert_eq!(guides(&view)[0].1, moved);
    // A press and release that moves nothing makes no step.
    let depth = view.depth();
    let (x, y) = view.screen_point(moved, h / 4);
    view.press(x, y, false, 1);
    assert!(!view.release());
    assert_eq!(view.depth(), depth);
}

#[test]
fn dragged_off_the_slide_a_guide_is_deleted_and_undo_brings_it_back() {
    let mut view = view();
    view.add_guide(GuideOrientation::Horizontal);
    let (w, h) = view.presentation().size;
    let (x, y) = view.screen_point(w / 4, h / 2);
    view.press(x, y, false, 1);
    // Off the slide's rectangle: above it.
    view.drag(x, 2.0, false);
    assert!(view.guide_drag().unwrap().deleting);
    // Back on: not deleting.
    view.drag(x, y + 10.0, false);
    assert!(!view.guide_drag().unwrap().deleting);
    view.drag(x, 2.0, false);
    assert!(view.release());
    assert!(view.presentation().guides().is_empty());
    assert!(view.undo());
    assert_eq!(guides(&view).len(), 1);
    assert_eq!(guides(&view)[0], (GuideOrientation::Horizontal, h / 2));
}

#[test]
fn hidden_guides_cannot_be_taken() {
    let mut view = view();
    view.add_guide(GuideOrientation::Vertical);
    view.set_guides_shown(false);
    let (w, h) = view.presentation().size;
    let (x, y) = view.screen_point(w / 2, h / 4);
    assert_eq!(view.cursor_at(x, y), Cursor::Default);
    view.press(x, y, false, 1);
    assert!(view.guide_drag().is_none());
    view.release();
}

#[test]
fn guides_are_deleted_one_by_one_or_all_at_once() {
    let mut view = view();
    view.add_guide(GuideOrientation::Vertical);
    view.add_guide(GuideOrientation::Horizontal);
    assert!(view.remove_guide(0));
    assert!(!view.remove_guide(5));
    assert_eq!(guides(&view).len(), 1);
    assert!(view.clear_guides());
    assert!(!view.clear_guides());
    assert!(view.undo());
    assert_eq!(guides(&view).len(), 1);
    assert!(view.undo());
    assert_eq!(guides(&view).len(), 2);
}

#[test]
fn shapes_snap_to_shown_guides_and_not_to_hidden_ones() {
    let mover = shape(2_000_000, 3_000_000, 1_000_000, 1_000_000);
    let mut view = view_with(vec![mover]);
    let b = view.presentation().slides[0].shapes.len() - 1;
    let a = view.screen_point(0, 0);
    let per = (view.screen_point(1_000_000, 0).0 - a.0) / 1_000_000.0;
    // A guide at 4 000 000, away from the page lines and from the mover.
    let at = view.screen_point(4_000_000, 1_000_000);
    view.add_guide_at(GuideOrientation::Vertical, at.0, at.1);
    assert_eq!(guides(&view)[0].1 % 1, 0);
    let line = guides(&view)[0].1;
    assert!((line - 4_000_000).abs() < 20_000, "{line}");
    // The mover's left edge 3 pixels short of the guide.
    let target = line as f64 - 3.0 / per;
    let (x, y) = view.screen_point(2_500_000, 3_500_000);
    let go = |view: &mut SlideView| {
        view.press(x, y, false, 1);
        let dx = (target - 2_000_000.0) * per;
        for k in 1..=4 {
            view.drag_with(x + dx * f64::from(k) / 4.0, y + 20.0, false, false);
        }
    };
    go(&mut view);
    assert_eq!(view.presentation().slides[0].shapes[b].frame.x, line);
    view.release();
    assert!(view.undo());
    view.set_guides_shown(false);
    go(&mut view);
    assert_ne!(view.presentation().slides[0].shapes[b].frame.x, line);
}

#[test]
fn guides_are_drawn_across_the_view_when_shown_and_not_otherwise() {
    let mut view = view();
    view.add_guide(GuideOrientation::Vertical);
    let (w, h) = view.presentation().size;
    let (x, y) = view.screen_point(w / 2, h / 2);
    // On the line (a dash may be off: look at a few pixels along it).
    let on = |view: &mut SlideView| {
        (0..40).any(|k| {
            let p = pixel(view, x.round(), y.round() + f64::from(k));
            p[0] < 0xe0
        })
    };
    assert!(on(&mut view));
    view.set_guides_shown(false);
    assert!(!on(&mut view));
}

#[test]
fn strange_guides_do_not_break_dragging_or_drawing() {
    let mut view = view();
    {
        let deck = Arc::make_mut(&mut view.presentation);
        deck.add_guide(GuideOrientation::Vertical, i64::MAX / 4);
        deck.add_guide(GuideOrientation::Horizontal, i64::MIN / 4);
    }
    view.set_guides_shown(true);
    view.render();
    let (x, y) = view.screen_point(100, 100);
    view.press(x, y, false, 1);
    view.drag(x + 5.0, y + 5.0, false);
    view.release();
    view.render();
}
