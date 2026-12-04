//! Where an elbow or curved connector is: its visible line, not its frame.
//!
//! A connector (`bentConnector3`, `curvedConnector2` ...) is a stroked path
//! inside its frame. The pointer hits it near that path, as it hits a
//! straight line, and not anywhere in the frame. The end handles of a
//! connector stay the handles of its frame (the corners); only the click
//! target follows the line.

use aster_slides::{Geometry, Shape};
use vello_cpu::kurbo::{PathEl, Point, Rect, flatten};

use crate::slide_view::shapes::shape_parts;

/// Whether the shape is an elbow or curved connector.
pub(super) fn is_connector(shape: &Shape) -> bool {
    matches!(&shape.geometry, Geometry::Other(name) if aster_shapes::is_connector(name))
}

/// How far `local` (a point in the shape's own, unturned space) is from the
/// connector's line drawn in `rect`; `None` for a shape that is not an
/// elbow or curved connector.
pub(super) fn distance(shape: &Shape, rect: Rect, local: Point) -> Option<f64> {
    if !is_connector(shape) {
        return None;
    }
    let mut best = f64::INFINITY;
    for part in shape_parts(shape, rect) {
        if !part.stroke {
            continue;
        }
        let (mut start, mut last) = (Point::ZERO, Point::ZERO);
        flatten(part.path.iter(), 0.25, |element| match element {
            PathEl::MoveTo(p) => {
                start = p;
                last = p;
            }
            PathEl::LineTo(p) => {
                best = best.min(super::distance_to_segment(local, last, p));
                last = p;
            }
            PathEl::ClosePath => {
                best = best.min(super::distance_to_segment(local, last, start));
                last = start;
            }
            _ => {}
        });
    }
    // A connector that drew nothing is hit by its frame, as before.
    if best.is_finite() {
        Some(best)
    } else {
        Some(if rect.inflate(2.0, 2.0).contains(local) {
            0.0
        } else {
            f64::INFINITY
        })
    }
}
