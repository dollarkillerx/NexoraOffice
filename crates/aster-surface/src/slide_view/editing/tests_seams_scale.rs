//! Shapes with adjust values and custom geometry inside a group that is
//! scaled with its handle: their outlines follow the new frames.

use std::sync::Arc;

use aster_shapes::{Cmd, CustomPath};
use aster_slides::{Geometry, Object, Shape};
use vello_cpu::kurbo::{Rect, Shape as _};

use super::tests_seams::{shapes, with_group};
use crate::slide_view::shapes::shape_parts;

/// The bounding box of what the shape draws in a frame of its own size, as
/// shares of the frame.
fn extent(shape: &Shape) -> (f64, f64) {
    let (w, h) = (
        shape.frame.width as f64 / 1e4,
        shape.frame.height as f64 / 1e4,
    );
    let mut bounds: Option<Rect> = None;
    for part in shape_parts(shape, Rect::new(0.0, 0.0, w, h)) {
        let b = part.path.bounding_box();
        bounds = Some(bounds.map_or(b, |a| a.union(b)));
    }
    let b = bounds.expect("it draws something");
    (b.width() / w, b.height() / h)
}

#[test]
fn outlines_of_adjusted_and_custom_shapes_follow_a_scaled_group() {
    let (mut view, a, id) = with_group();
    let index = view.current();
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
        slide.shapes[a].geometry = Geometry::Other("wedgeRectCallout".to_owned());
        slide.shapes[a].adjust = vec![
            ("adj1".to_owned(), -20_000.0),
            ("adj2".to_owned(), 90_000.0),
        ];
        slide.shapes[a + 1].geometry = Geometry::Custom(Arc::new(vec![CustomPath {
            w: 100.0,
            h: 100.0,
            cmds: vec![
                Cmd::Move((0.0, 100.0)),
                Cmd::Line((50.0, 0.0)),
                Cmd::Line((100.0, 100.0)),
                Cmd::Close,
            ],
            fill: true,
            stroke: true,
        }]));
    }
    view.forget(None);
    view.render();
    view.select_objects(&[Object::Group(id)]);
    let before: Vec<(f64, f64)> = [a, a + 1]
        .iter()
        .map(|&i| extent(&shapes(&view)[i]))
        .collect();
    let frames: Vec<_> = [a, a + 1].iter().map(|&i| shapes(&view)[i].frame).collect();

    let frame = view.presentation().slides[index]
        .group_at(id)
        .unwrap()
        .pose
        .frame;
    let (page, per) = view.page();
    let (hx, hy) = (
        page.x0 + (frame.x + frame.width) as f64 * per,
        page.y0 + (frame.y + frame.height) as f64 * per,
    );
    view.press(hx, hy, false, 1);
    view.drag(
        hx + frame.width as f64 * per,
        hy + frame.height as f64 * per,
        false,
    );
    view.release();

    for (n, &i) in [a, a + 1].iter().enumerate() {
        let shape = &shapes(&view)[i];
        assert!(
            shape.frame.width > frames[n].width * 3 / 2,
            "{:?}",
            shape.frame
        );
        assert_eq!(shape.adjust.len(), if n == 0 { 2 } else { 0 });
        let after = extent(shape);
        assert!(
            (after.0 - before[n].0).abs() < 0.02 && (after.1 - before[n].1).abs() < 0.02,
            "{n}: {before:?} {after:?}"
        );
    }
}
