//! Seam of the pointer: handles, guides, snapping and Escape of the areas of
//! Slides batch 4 (adjust handles and connector ends, crop mode, guides,
//! smart guides, the ratio of pictures) answer in a fixed order.
//!
//! The order of `press`: crop mode answers alone; then the rotation handle,
//! the yellow adjust handles and the ends of a connector (the adjust handle
//! wins where they lie together), the resize handles, the handles of a box
//! of several, a drawing guide (so a handle of the selected shape wins over
//! a guide under it), and then the shapes themselves. `cursor_at` follows it.

use std::sync::Arc;

use aster_slides::{Fill, Frame, Geometry, GuideOrientation, Outline, Role, Shape};

use super::tests_picture::{shape, with_picture};
use super::*;
use crate::slide_view::SlideView;

fn boxed(x: i64, y: i64, w: i64, h: i64) -> Shape {
    let mut shape = Shape::new(Frame::new(x, y, w, h), Geometry::Rect, Role::Shape);
    shape.fill = Some(Fill::Solid([0x40, 0x80, 0xc0, 0xff]));
    shape
}

fn push(view: &mut SlideView, shape: Shape) -> usize {
    let index = view.current();
    let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
    slide.shapes.push(shape);
    slide.assign_uids();
    let last = slide.shapes.len() - 1;
    view.forget(None);
    view.render();
    last
}

fn per(view: &SlideView) -> f64 {
    let a = view.screen_point(0, 0);
    let b = view.screen_point(1_000_000, 0);
    (b.0 - a.0) / 1_000_000.0
}

fn frame(view: &SlideView, index: usize) -> Frame {
    shape(view, index).frame
}

/// The point of the handle at (`fx`, `fy`) of the shape's box.
fn handle_point(view: &SlideView, index: usize, at: (f64, f64)) -> (f64, f64) {
    let (rect, _) = view.placed(shape(view, index));
    (
        rect.x0 + rect.width() * at.0,
        rect.y0 + rect.height() * at.1,
    )
}

// --- Escape ---

#[test]
fn escape_gives_up_a_move_a_resize_and_a_drag_of_several_and_only_that() {
    let (mut view, _) = with_picture(160, 160);
    let a = push(&mut view, boxed(1_000_000, 1_000_000, 1_000_000, 1_000_000));
    let b = push(&mut view, boxed(4_000_000, 4_000_000, 1_000_000, 1_000_000));
    let (a0, b0) = (frame(&view, a), frame(&view, b));
    // A move.
    view.select_shape(a);
    let (x, y) = handle_point(&view, a, (0.5, 0.5));
    assert!(view.press(x, y, false, 1));
    assert!(view.drag(x + 120.0, y + 80.0, false));
    assert_ne!(frame(&view, a), a0);
    assert!(view.escape());
    assert_eq!(frame(&view, a), a0, "put back");
    assert_eq!(view.selection.shape(), Some(a), "the selection stays");
    assert!(!view.release(), "no drag is left, so no step");
    // A resize.
    let (x, y) = handle_point(&view, a, (1.0, 1.0));
    assert!(view.press(x, y, false, 1));
    assert!(view.drag(x + 60.0, y + 60.0, false));
    assert_ne!(frame(&view, a), a0);
    assert!(view.escape());
    assert_eq!(frame(&view, a), a0);
    assert!(!view.release());
    // Several shapes.
    view.selection = Selection::of(vec![a, b]);
    let (x, y) = handle_point(&view, b, (0.5, 0.5));
    assert!(view.press(x, y, false, 1));
    assert!(view.drag(x - 100.0, y - 100.0, false));
    assert_ne!(frame(&view, b), b0);
    assert!(view.escape());
    assert_eq!((frame(&view, a), frame(&view, b)), (a0, b0));
    assert_eq!(view.selection.shapes().len(), 2);
    assert!(!view.release());
}

#[test]
fn escape_gives_up_a_guide_drag_without_a_step_and_does_not_touch_the_selection() {
    let (mut view, picture) = with_picture(160, 160);
    let at = view.add_guide(GuideOrientation::Vertical).unwrap();
    let was = view.presentation().guides[at].position;
    let (page, _) = view.page();
    // The guide is in the middle of the slide; the picture is elsewhere.
    let x = page.x0 + was as f64 * per(&view);
    let y = page.y0 + 20.0;
    view.select_shape(picture);
    // Taking a guide is not a press that selects anything: it says false.
    assert!(!view.press(x, y, false, 1));
    assert!(view.drag(x + 90.0, y, false));
    assert_ne!(view.presentation().guides[at].position, was);
    assert!(view.guide_drag().is_some());
    assert!(view.escape());
    assert_eq!(view.presentation().guides[at].position, was);
    assert!(view.guide_drag().is_none());
    assert!(!view.release());
    assert_eq!(view.selection.shape(), Some(picture));
    // The step before it is the guide's adding.
    assert!(view.undo());
    assert!(view.presentation().guides.is_empty());
}

// --- Precedence ---

#[test]
fn a_handle_of_the_selected_shape_wins_over_a_guide_under_it() {
    let mut view = with_picture(160, 160).0;
    let a = push(&mut view, boxed(2_000_000, 2_000_000, 2_000_000, 1_000_000));
    view.select_shape(a);
    let (x, y) = handle_point(&view, a, (1.0, 0.5));
    let at = view.add_guide_at(GuideOrientation::Vertical, x, y).unwrap();
    let was = view.presentation().guides[at].position;
    assert_eq!(view.cursor_at(x, y), Cursor::ResizeX, "the handle's cursor");
    assert!(view.press(x, y, false, 1));
    assert!(view.guide_drag().is_none(), "the guide was not taken");
    assert!(view.drag(x + 50.0, y, false));
    assert!(view.release());
    assert_eq!(view.presentation().guides[at].position, was);
    assert!(frame(&view, a).width > 2_000_000, "the shape was resized");
    // Away from the handle the same guide is taken.
    let (gx, gy) = (x, y + 200.0);
    assert_eq!(view.cursor_at(gx, gy), Cursor::GuideVertical);
    view.press(gx, gy, false, 1);
    assert!(view.guide_drag().is_some());
    view.release();
    assert!(view.guide_drag().is_none());
}

#[test]
fn an_adjust_handle_wins_where_it_lies_with_the_end_of_a_connector() {
    let mut view = with_picture(160, 160).0;
    // A flat elbow connector: its adjust handle starts at the first end.
    let mut c = Shape::new(
        Frame::new(2_000_000, 2_000_000, 3_000_000, 1),
        Geometry::from_preset("bentConnector3"),
        Role::Shape,
    );
    c.line = Some(Outline::new([0, 0, 0, 255], 12_700));
    c.adjust = vec![("adj1".to_owned(), 0.0)];
    let c = push(&mut view, c);
    view.select_shape(c);
    let handles = view.adjust_handle_points();
    assert_eq!(handles.len(), 1);
    let (x, y) = handles[0];
    assert_eq!(view.cursor_at(x, y), Cursor::Adjust);
    assert!(view.press(x, y, false, 1));
    assert!(matches!(view.drag, Some(Drag::Adjust { .. })));
    // Neither kind of drag shows smart guides.
    assert!(view.drag(x + 40.0, y, false));
    assert!(view.snap_lines().is_empty());
    assert!(view.escape());
    assert!(view.drag.is_none());
}

#[test]
fn the_end_of_a_connector_is_dragged_without_smart_guides() {
    let mut view = with_picture(160, 160).0;
    let near = push(&mut view, boxed(5_000_000, 1_000_000, 1_000_000, 1_000_000));
    let mut c = Shape::new(
        Frame::new(1_000_000, 4_000_000, 3_000_000, 1_000_000),
        Geometry::Line,
        Role::Shape,
    );
    c.line = Some(Outline::new([0, 0, 0, 255], 12_700));
    let c = push(&mut view, c);
    view.select_shape(c);
    let (x, y) = handle_point(&view, c, (1.0, 1.0));
    assert_eq!(view.cursor_at(x, y), Cursor::Connector);
    assert!(view.press(x, y, false, 1));
    assert!(view.is_dragging_connector_end());
    // To a place in line with the shape `near`'s left edge.
    let edge = view.screen_point(frame(&view, near).x, 5_500_000);
    assert!(view.drag(edge.0 + 2.0, edge.1, false));
    assert!(view.snap_lines().is_empty());
    assert!(view.release());
}

// --- Snapping with pictures and glue ---

/// Drag the handle of the picture by `dx` pixels along x, and `dy` along y.
fn drag_handle(
    view: &mut SlideView,
    i: usize,
    at: (f64, f64),
    by: (f64, f64),
    shift: bool,
    alt: bool,
) {
    let (x, y) = handle_point(view, i, at);
    assert!(view.press(x, y, false, 1));
    for k in 1..=4 {
        let f = f64::from(k) / 4.0;
        view.drag_with(x + by.0 * f, y + by.1 * f, shift, alt);
    }
    view.release();
}

fn ratio(view: &SlideView, i: usize) -> f64 {
    let f = frame(view, i);
    f.width as f64 / f.height as f64
}

#[test]
fn a_locked_picture_snaps_at_a_corner_and_at_an_edge_and_keeps_its_ratio() {
    let (mut view, i) = with_picture(320, 160);
    let first = frame(&view, i);
    let wall = first.x + first.width + 900_000;
    let _b = push(&mut view, boxed(wall, 5_800_000, 500_000, 500_000));
    view.select_shape(i);
    let per = per(&view);
    // The pointer ends 3 pixels short of the line the other shape has.
    let dx = (900_000.0 * per) - 3.0;
    drag_handle(&mut view, i, (1.0, 1.0), (dx, dx / 2.0), false, false);
    let f = frame(&view, i);
    assert_eq!(
        f.x + f.width,
        wall,
        "the corner's edge is on the line: {f:?}"
    );
    assert!((ratio(&view, i) - 2.0).abs() < 0.01, "{f:?}");
    assert!(view.undo());
    // With Shift the ratio is free and the edge still snaps.
    drag_handle(&mut view, i, (1.0, 1.0), (dx, 0.0), true, false);
    let f = frame(&view, i);
    assert_eq!(f.x + f.width, wall, "{f:?}");
    assert!((ratio(&view, i) - 2.0).abs() > 0.05, "{f:?}");
    assert!(view.undo());
    // An edge handle: the other side follows about the middle.
    drag_handle(&mut view, i, (1.0, 0.5), (dx, 0.0), false, false);
    let f = frame(&view, i);
    assert_eq!(f.x + f.width, wall, "{f:?}");
    assert!((ratio(&view, i) - 2.0).abs() < 0.01, "{f:?}");
    assert_eq!(f.y * 2 + f.height, first.y * 2 + first.height);
    assert!(view.undo());
    // Alt turns snapping off for the drag.
    drag_handle(&mut view, i, (1.0, 0.5), (dx, 0.0), false, true);
    let f = frame(&view, i);
    assert_ne!(f.x + f.width, wall, "{f:?}");
    assert!((ratio(&view, i) - 2.0).abs() < 0.01, "{f:?}");
}

#[test]
fn moving_a_shape_with_a_glued_connector_snaps_it_and_the_connector_follows_in_one_step() {
    let mut view = with_picture(160, 160).0;
    let a = push(&mut view, boxed(1_000_000, 1_000_000, 1_000_000, 500_000));
    let b = push(&mut view, boxed(4_000_000, 3_000_000, 1_000_000, 500_000));
    let mut line = Shape::new(Frame::new(0, 0, 10, 10), Geometry::Line, Role::Shape);
    line.line = Some(Outline::new([0, 0, 0, 255], 12_700));
    let c = push(&mut view, line);
    // A wall to snap to: a shape whose left edge is 3 pixels from where `a`
    // will be put.
    let wall_at = 2_000_000;
    let _wall = push(&mut view, boxed(wall_at, 5_500_000, 500_000, 500_000));
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[view.current];
        assert!(slide.connect(c, 0, Some((a, 3))));
        assert!(slide.connect(c, 1, Some((b, 1))));
        assert!(slide.reroute(c));
    }
    view.forget(None);
    view.render();
    let (x0, y0) = (frame(&view, a).x, frame(&view, a).y);
    let before_c = shape(&view, c).clone();
    view.select_shape(a);
    let per = per(&view);
    let (x, y) = handle_point(&view, a, (0.5, 0.5));
    let dx = (wall_at - x0) as f64 * per - 3.0;
    assert!(view.press(x, y, false, 1));
    for k in 1..=4 {
        let f = f64::from(k) / 4.0;
        view.drag(x + dx * f, y + 10.0 * f, false);
    }
    assert!(view.release());
    let moved = frame(&view, a);
    assert_eq!(moved.x, wall_at, "the shape is on the line");
    assert_ne!(moved.y, y0);
    // The connector's start is on the site of the moved shape.
    let slide = &view.presentation().slides[view.current()];
    let site = slide.shapes[a].connection_sites()[3];
    let end = slide.shapes[c].line_ends()[0];
    assert!(
        (end.0 - site.x).abs() < 8_000.0 && (end.1 - site.y).abs() < 8_000.0,
        "{end:?} {site:?}"
    );
    assert!(slide.shapes[c].connections[0].is_some());
    // One step of undo brings the shape and the connector back.
    assert!(view.undo());
    assert_eq!(frame(&view, a).x, x0);
    assert_eq!(shape(&view, c).frame, before_c.frame);
}
