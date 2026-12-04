//! Smart guides on a slide: shapes dragged by the pointer snap to the lines
//! of the other shapes and of the slide, at two zoom levels, with the
//! modifier that turns it off, with resizing, rotation and groups.

use std::sync::Arc;

use aster_slides::{Fill, Frame, Geometry, Role, Shape};

use crate::slide_view::{SlideView, editing::Selection};

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn shape(x: i64, y: i64, w: i64, h: i64) -> Shape {
    let mut shape = Shape::new(Frame::new(x, y, w, h), Geometry::Rect, Role::Shape);
    shape.fill = Some(Fill::Solid([0x40, 0x80, 0xc0, 0xff]));
    shape
}

/// A view of `width` x `height` pixels on a slide holding these shapes (and
/// whatever the layout brings, which is inherited).
fn view_of(width: u16, height: u16, shapes: Vec<Shape>) -> SlideView {
    let source = aster_ooxml::pptx_save::blank::presentation(&NAMES);
    let mut presentation = aster_ooxml::pptx::read(source).unwrap();
    presentation.slides[0].shapes.retain(|s| s.inherited);
    presentation.slides[0].shapes.extend(shapes);
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(width, height, 1.0);
    view.render();
    view.go_to(0);
    view
}

fn view(shapes: Vec<Shape>) -> SlideView {
    view_of(1600, 1000, shapes)
}

/// Pixels per EMU of the view.
fn per(view: &SlideView) -> f64 {
    let a = view.screen_point(0, 0);
    let b = view.screen_point(1_000_000, 0);
    (b.0 - a.0) / 1_000_000.0
}

fn frame_of(view: &SlideView, shape: usize) -> Frame {
    view.presentation().slides[0].shapes[shape].frame
}

fn index_of(view: &SlideView, n: usize) -> usize {
    view.presentation().slides[0]
        .shapes
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.inherited)
        .nth(n)
        .map(|(i, _)| i)
        .unwrap()
}

/// Press at the middle of a shape, drag by (`dx`, `dy`) pixels in a few
/// steps, and leave the button down.
fn drag_by(view: &mut SlideView, shape: usize, dx: f64, dy: f64, alt: bool) {
    let f = frame_of(view, shape);
    let (x, y) = view.screen_point(f.x + f.width / 2, f.y + f.height / 2);
    view.press(x, y, false, 1);
    for step in 1..=4 {
        let k = f64::from(step) / 4.0;
        view.drag_with(x + dx * k, y + dy * k, false, alt);
    }
}

fn two() -> Vec<Shape> {
    // A neighbour and a shape to move, far apart.
    vec![
        shape(1_000_000, 1_000_000, 2_000_000, 1_000_000),
        shape(6_000_000, 4_000_000, 1_000_000, 1_000_000),
    ]
}

#[test]
fn a_move_snaps_the_left_edge_to_the_right_edge_of_a_neighbour() {
    let mut view = view(two());
    let (a, b) = (index_of(&view, 0), index_of(&view, 1));
    let p = per(&view);
    // The mover's left edge ends 4 pixels from the neighbour's right edge
    // (x = 3 000 000), and its top far from any line.
    let want = (3_000_000.0 + 4.0 / p) - 6_000_000.0;
    drag_by(&mut view, b, want * p, 30.0, false);
    assert_eq!(frame_of(&view, b).x, 3_000_000);
    let lines = view.snap_lines();
    assert!(lines.iter().any(|l| l.0 && l.1 == 3_000_000));
    let line = lines.iter().find(|l| l.0 && l.1 == 3_000_000).unwrap();
    // The line runs from the neighbour's top to the mover's bottom.
    assert_eq!(line.2, 1_000_000);
    assert_eq!(line.3, frame_of(&view, b).y + 1_000_000);
    view.release();
    assert!(view.snap_lines().is_empty());
    assert_eq!(frame_of(&view, a).x, 1_000_000);
    // One step of undo.
    assert!(view.undo());
    assert_eq!(frame_of(&view, b).x, 6_000_000);
}

#[test]
fn near_is_six_pixels_at_any_zoom() {
    for (w, h) in [(1600, 1000), (700, 450)] {
        for (pixels, snaps) in [(4.0, true), (5.5, true), (8.0, false)] {
            let mut view = view_of(w, h, two());
            let b = index_of(&view, 1);
            let p = per(&view);
            let target = 3_000_000.0 + pixels / p;
            drag_by(&mut view, b, (target - 6_000_000.0) * p, 40.0, false);
            let x = frame_of(&view, b).x;
            if snaps {
                assert_eq!(x, 3_000_000, "{pixels} px at {w} wide");
            } else {
                assert!((x - 3_000_000).abs() > 100, "{pixels} px at {w} wide: {x}");
            }
            view.release();
        }
    }
}

#[test]
fn alt_turns_snapping_off_for_that_drag_only() {
    let mut view = view(two());
    let b = index_of(&view, 1);
    let p = per(&view);
    let target = 3_000_000.0 + 3.0 / p;
    let dx = (target - 6_000_000.0) * p;
    drag_by(&mut view, b, dx, 40.0, true);
    assert_ne!(frame_of(&view, b).x, 3_000_000);
    assert!(view.snap_lines().is_empty());
    view.release();
    assert!(view.undo());
    // The next drag, without it, snaps again.
    drag_by(&mut view, b, dx, 40.0, false);
    assert_eq!(frame_of(&view, b).x, 3_000_000);
}

#[test]
fn the_menu_toggle_turns_smart_guides_off_and_on() {
    let mut view = view(two());
    assert!(view.smart_guides());
    view.set_smart_guides(false);
    assert!(!view.smart_guides());
    let b = index_of(&view, 1);
    let p = per(&view);
    let target = 3_000_000.0 + 3.0 / p;
    drag_by(&mut view, b, (target - 6_000_000.0) * p, 40.0, false);
    assert_ne!(frame_of(&view, b).x, 3_000_000);
    view.release();
    view.undo();
    view.set_smart_guides(true);
    drag_by(&mut view, b, (target - 6_000_000.0) * p, 40.0, false);
    assert_eq!(frame_of(&view, b).x, 3_000_000);
}

#[test]
fn nudges_never_snap() {
    let mut view = view(two());
    let b = index_of(&view, 1);
    view.select_shape(b);
    // The mover's left edge is brought within 3 pixels of a line.
    let p = per(&view);
    let dx = (3_000_000.0 + 2.0 / p - 6_000_000.0).round() as i64;
    assert!(view.nudge(dx, 0));
    assert_eq!(frame_of(&view, b).x, 6_000_000 + dx);
}

#[test]
fn centres_and_the_slide_edges_and_middle_snap() {
    let mut view = view(two());
    let b = index_of(&view, 1);
    let p = per(&view);
    // The slide's middle (6 096 000) against the mover's centre.
    let centre = 6_096_000.0 + 3.0 / p;
    let dx = (centre - 6_500_000.0) * p;
    drag_by(&mut view, b, dx, 20.0, false);
    assert_eq!(frame_of(&view, b).x + 500_000, 6_096_000);
    view.release();
    view.undo();
    // The slide's left edge.
    let dx = (2.0 / p - 6_000_000.0) * p;
    drag_by(&mut view, b, dx, 20.0, false);
    assert_eq!(frame_of(&view, b).x, 0);
}

#[test]
fn shapes_of_the_layout_and_the_moving_ones_are_not_lines() {
    let mut shapes = two();
    shapes[0].inherited = true;
    let mut view = view(shapes);
    let b = view.presentation().slides[0].shapes.len() - 1;
    let p = per(&view);
    let target = 3_000_000.0 + 3.0 / p;
    drag_by(&mut view, b, (target - 6_000_000.0) * p, 40.0, false);
    // The inherited shape's right edge (3 000 000) is no line.
    assert_ne!(frame_of(&view, b).x, 3_000_000);
}

#[test]
fn several_shapes_snap_as_one_box() {
    let mut shapes = vec![shape(1_000_000, 1_000_000, 1_000_000, 500_000)];
    // Two to move: their box is 6 000 000 to 8 000 000 across.
    shapes.push(shape(6_000_000, 3_000_000, 1_000_000, 500_000));
    shapes.push(shape(7_000_000, 4_000_000, 1_000_000, 500_000));
    let mut view = view(shapes);
    let (a, b, c) = (index_of(&view, 0), index_of(&view, 1), index_of(&view, 2));
    view.select_shapes(&[b, c]);
    let p = per(&view);
    // The box's left edge to 2 000 000 (the neighbour's right edge) plus 3 px.
    let to = 2_000_000.0 + 3.0 / p;
    let f = frame_of(&view, b);
    let (x, y) = view.screen_point(f.x + 500_000, f.y + 250_000);
    view.press(x, y, false, 1);
    let dx = (to - 6_000_000.0) * p;
    for k in 1..=4 {
        view.drag_with(x + dx * f64::from(k) / 4.0, y + 30.0, false, false);
    }
    assert_eq!(frame_of(&view, b).x, 2_000_000);
    assert_eq!(frame_of(&view, c).x, 3_000_000);
    assert_eq!(frame_of(&view, a).x, 1_000_000);
    view.release();
    assert!(view.undo());
    assert_eq!(frame_of(&view, c).x, 7_000_000);
}

#[test]
fn a_rotated_shape_snaps_by_its_bounding_box() {
    let mut shapes = two();
    // A 2 000 000 x 500 000 shape turned a quarter: it covers 500 000 wide
    // and 2 000 000 tall around its centre.
    let mut turned = shape(5_000_000, 3_000_000, 2_000_000, 500_000);
    turned.rotation = 90.0;
    shapes.push(turned);
    let mut view = view(shapes);
    let t = index_of(&view, 2);
    let p = per(&view);
    // Its centre is at x = 6 000 000, its box left edge at 5 750 000; move
    // that edge to the neighbour's right edge (3 000 000) plus 3 px.
    let to = 3_000_000.0 + 3.0 / p;
    drag_by(&mut view, t, (to - 5_750_000.0) * p, 25.0, false);
    // The frame's x is the unrotated one: its centre is 250 000 right of the
    // box's left edge.
    assert_eq!(frame_of(&view, t).x + 1_000_000 - 250_000, 3_000_000);
}

#[test]
fn a_resize_snaps_the_dragged_edge() {
    let mut view = view(two());
    let b = index_of(&view, 1);
    view.select_shape(b);
    let p = per(&view);
    // The right edge (7 000 000) goes to the slide's middle (6 096 000) + 3 px.
    let f = frame_of(&view, b);
    let (x, y) = view.screen_point(f.x + f.width, f.y + f.height / 2);
    view.press(x, y, false, 1);
    let to = 9_000_000.0 + 3.0 / p;
    let dx = (to - 7_000_000.0) * p;
    // 9 000 000 is no line; the right edge of the slide is 12 192 000.
    for k in 1..=4 {
        view.drag_with(x + dx * f64::from(k) / 4.0, y, false, false);
    }
    assert_ne!(frame_of(&view, b).x + frame_of(&view, b).width, 9_000_000);
    view.release();
    view.undo();
    // To the neighbour's left edge is a line (1 000 000) if far left: shrink
    // the shape's left edge to the slide's middle (6 096 000) instead.
    let (x, y) = view.screen_point(6_000_000, 4_500_000);
    view.press(x, y, false, 1);
    view.release();
    view.select_shape(b);
    let (x, y) = view.screen_point(6_000_000, 4_500_000);
    view.press(x, y, false, 1);
    let to = 6_096_000.0 - 3.0 / p;
    let dx = (to - 6_000_000.0) * p;
    for k in 1..=4 {
        view.drag_with(x + dx * f64::from(k) / 4.0, y, false, false);
    }
    let f = frame_of(&view, b);
    assert_eq!(f.x, 6_096_000);
    assert_eq!(f.x + f.width, 7_000_000);
    assert!(view.snap_lines().iter().any(|l| l.0 && l.1 == 6_096_000));
    view.release();
    assert!(view.snap_lines().is_empty());
}

#[test]
fn a_corner_resize_with_shift_keeps_the_ratio_while_snapping_one_axis() {
    let mut shapes = two();
    shapes[1] = shape(6_000_000, 4_000_000, 2_000_000, 1_000_000);
    let mut view = view(shapes);
    let b = index_of(&view, 1);
    view.select_shape(b);
    let p = per(&view);
    // Drag the bottom-right corner (8 000 000, 5 000 000) so the right edge
    // nears the slide's right-hand quarter... use the slide's right edge
    // (12 192 000) minus 3 px.
    let f = frame_of(&view, b);
    let (x, y) = view.screen_point(f.x + f.width, f.y + f.height);
    view.press(x, y, true, 1);
    let to = 9_000_000.0;
    // No line near 9 000 000: nothing snaps, ratio kept all the same.
    let dx = (to - 8_000_000.0) * p;
    for k in 1..=4 {
        view.drag_with(
            x + dx * f64::from(k) / 4.0,
            y + dx * 0.5 * f64::from(k) / 4.0,
            true,
            false,
        );
    }
    let f = frame_of(&view, b);
    assert_eq!(f.width, f.height * 2);
    view.release();
    view.undo();
    // Now one whose width edge lands near the neighbour-free line x = 6 096 000
    // from the left: the top-left corner, dragged to (6 096 000 - 3 px, free).
    view.select_shape(b);
    let (x, y) = view.screen_point(6_000_000, 4_000_000);
    view.press(x, y, true, 1);
    let to_x = 6_096_000.0 - 3.0 / p;
    let dx = (to_x - 6_000_000.0) * p;
    for k in 1..=4 {
        view.drag_with(
            x + dx * f64::from(k) / 4.0,
            y + dx * 0.5 * f64::from(k) / 4.0,
            true,
            false,
        );
    }
    let f = frame_of(&view, b);
    // The ratio holds whatever snapped.
    assert!((f.width as f64 / f.height as f64 - 2.0).abs() < 0.01);
}

#[test]
fn an_equal_gap_snaps_and_is_marked() {
    let shapes = vec![
        shape(1_000_000, 1_000_000, 1_000_000, 500_000),
        shape(3_000_000, 1_000_000, 1_000_000, 500_000),
        shape(7_000_000, 1_000_000, 1_000_000, 500_000),
    ];
    let mut view = view(shapes);
    let c = index_of(&view, 2);
    let p = per(&view);
    // The first gap is 1 000 000 wide (2 000 000 to 3 000 000 is the second's
    // left; the first's right edge is 2 000 000). The third, next to the
    // second (right edge 4 000 000), is 5 000 000 + 3 px away from there: a
    // gap of 1 000 000 puts its left edge at 5 000 000.
    let to = 5_000_000.0 + 3.0 / p;
    drag_by(&mut view, c, (to - 7_000_000.0) * p, -2.0, false);
    // Its top is 1 000 000 near the others' top line: keep it away.
    let f = frame_of(&view, c);
    assert_eq!(f.x, 5_000_000);
    assert_eq!(view.snap_gaps().len(), 2);
    assert!(view.snap_gaps().iter().all(|g| g.0));
    view.release();
    assert!(view.snap_gaps().is_empty());
}

#[test]
fn with_three_hundred_shapes_the_drag_stays_fast() {
    let mut shapes = Vec::new();
    for i in 0..300 {
        let (col, row) = (i % 20, i / 20);
        shapes.push(shape(
            200_000 + col * 560_000,
            200_000 + row * 420_000,
            400_000,
            300_000,
        ));
    }
    shapes.push(shape(1_000, 1_000, 300_000, 300_000));
    let mut view = view(shapes);
    let last = view.presentation().slides[0].shapes.len() - 1;
    let f = frame_of(&view, last);
    let (x, y) = view.screen_point(f.x + 150_000, f.y + 150_000);
    view.press(x, y, false, 1);
    let started = std::time::Instant::now();
    for k in 1..=200 {
        view.drag_with(x + f64::from(k), y + f64::from(k) * 0.5, false, false);
    }
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
    view.release();
    assert!(matches!(view.selection(), Selection::Shape(_)));
}
