//! The rotation handle: a round handle above the selected shape on a short
//! stem. Dragging it turns the shape about its centre; with Shift the turn
//! snaps to steps of 15 degrees. The whole drag is one step of undo.
//!
//! Only one shape selected shows the handle, and only where the shape can
//! turn (not tables, charts, lines, or shapes of the layout and master).

use std::sync::Arc;

use vello_cpu::kurbo::{Affine, Circle, Line, Point, Shape as _, Stroke};

use super::editing::{Cursor, Drag};
use super::styling::normalise;
use super::{SlideView, color};
use aster_slides::{Geometry, Role, Shape};

/// How far above the frame's top edge the handle is, and its radius,
/// logical pixels.
const STEM: f64 = 24.0;
const RADIUS: f64 = 5.0;
/// Shift snaps to this many degrees.
const SNAP: f64 = 15.0;

impl SlideView {
    /// The shape whose rotation handle is shown: the one selected shape,
    /// if it can turn.
    fn rotatable(&self) -> Option<usize> {
        let shapes = self.selection.shapes();
        let [index] = shapes.as_slice() else {
            return None;
        };
        let shape = self
            .presentation
            .slides
            .get(self.current)?
            .shapes
            .get(*index)?;
        let turns = !shape.inherited
            && !matches!(shape.role, Role::Table | Role::Chart | Role::Graphic)
            && shape.geometry != Geometry::Line;
        turns.then_some(*index)
    }

    /// The centre of a shape and where its rotation handle is, physical
    /// pixels. The handle stays above the shape as it looks turned (a
    /// flip does not move it).
    pub(in crate::slide_view) fn rotation_handle(&self, shape: &Shape) -> (Point, Point) {
        let (rect, _) = self.placed(shape);
        let centre = rect.center();
        let up = shape.rotation.to_radians();
        let distance = rect.height() / 2.0 + STEM * self.s();
        let handle = Point::new(
            centre.x + distance * up.sin(),
            centre.y - distance * up.cos(),
        );
        (centre, handle)
    }

    /// Whether a point is on the rotation handle.
    pub(super) fn rotation_handle_at(&self, point: Point) -> Option<usize> {
        let index = self.rotatable()?;
        let shape = self
            .presentation
            .slides
            .get(self.current)?
            .shapes
            .get(index)?;
        let (_, handle) = self.rotation_handle(shape);
        ((handle - point).hypot() <= (RADIUS + 3.0) * self.s()).then_some(index)
    }

    /// A press on the rotation handle starts a turn.
    pub(super) fn rotate_press(&mut self, point: Point) -> Option<bool> {
        let shape = self.rotation_handle_at(point)?;
        self.commit_preedit();
        self.drag = Some(Drag::Rotate {
            shape,
            before: Box::new(self.presentation.slides[self.current].clone()),
        });
        Some(true)
    }

    /// The pointer moved while turning: the shape points at it.
    pub(super) fn rotate_drag(&mut self, shape: usize, point: Point, snap: bool) -> bool {
        let Some(found) = self
            .presentation
            .slides
            .get(self.current)
            .and_then(|slide| slide.shapes.get(shape))
        else {
            return false;
        };
        let (centre, _) = self.rotation_handle(found);
        let (dx, dy) = (point.x - centre.x, point.y - centre.y);
        if dx.hypot(dy) < 1.0 {
            return false;
        }
        let mut degrees = dx.atan2(-dy).to_degrees();
        if snap {
            degrees = (degrees / SNAP).round() * SNAP;
        }
        let degrees = normalise(degrees);
        let index = self.current;
        let slide = &mut Arc::make_mut(&mut self.presentation).slides[index];
        let Some(found) = slide.shapes.get_mut(shape) else {
            return false;
        };
        if normalise(found.rotation) == degrees {
            return false;
        }
        found.rotation = degrees;
        self.forget(Some(index));
        true
    }

    /// The pointer over the rotation handle.
    pub(super) fn rotation_cursor(&self, point: Point) -> Option<Cursor> {
        self.rotation_handle_at(point).map(|_| Cursor::Rotate)
    }

    /// The handle and its stem, over the selection's frame.
    pub(super) fn draw_rotation_handle(&mut self) {
        let Some(index) = self.rotatable() else {
            return;
        };
        let presentation = self.presentation.clone();
        let Some(shape) = presentation
            .slides
            .get(self.current)
            .and_then(|slide| slide.shapes.get(index))
        else {
            return;
        };
        let (rect, _) = self.placed(shape);
        let (centre, handle) = self.rotation_handle(shape);
        let s = self.s();
        let accent = self.style.accent;
        // The stem starts at the middle of the frame's top edge.
        let up = shape.rotation.to_radians();
        let half = rect.height() / 2.0;
        let edge = Point::new(centre.x + half * up.sin(), centre.y - half * up.cos());
        self.ctx.set_transform(Affine::IDENTITY);
        self.ctx.set_paint(color(accent));
        self.ctx.set_stroke(Stroke::new(s.max(1.0)));
        self.ctx.stroke_path(&Line::new(edge, handle).to_path(0.1));
        let dot = Circle::new(handle, RADIUS * s);
        self.ctx.set_paint(color([0xff, 0xff, 0xff, 0xff]));
        self.ctx.fill_path(&dot.to_path(0.1));
        self.ctx.set_paint(color(accent));
        self.ctx.stroke_path(&dot.to_path(0.1));
    }
}
