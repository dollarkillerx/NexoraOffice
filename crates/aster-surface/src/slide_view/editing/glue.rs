//! Yellow adjust handles, connectors that stick to shapes, and changing a
//! shape into another, in the view.
//!
//! **Adjust handles.** One selected preset shape that has adjust values
//! (rounded corner, arrow head, star points, a callout's tail ...) shows a
//! small yellow diamond for each (`aster_shapes::adjust_handles`), turned and
//! flipped with the shape. Dragging one sets the values it drives, held to
//! their range; a value dragged to (about) its default takes the entry out.
//! The drag is one step of undo; Escape puts everything back. It works for a
//! shape inside a group as for any other.
//!
//! **Connectors.** The end handles of a selected connector (or line) are
//! dragged: while one is, the connection sites of the shapes near it show
//! as small circles and the end snaps to the nearest one within reach and is
//! glued there; away from every site the end is free and cut loose. The other
//! end keeps what it is glued to. Everything else that moves a shape (drag,
//! arrow keys, resize, turn, flip, adjust handles, dialogs, undo) is followed
//! by the connectors glued to it, because every edit ends in
//! `Slide::settle_after_edit`; a connector that is moved on its own is cut
//! loose from the shapes it is not moved with.
//!
//! **Changing a shape** ([`SlideView::change_shape`]): see there.

use std::sync::Arc;

use aster_shapes::{AdjustHandle, adjust_handles, adjust_specs};
use aster_slides::{Shape, Slide};
use vello_cpu::kurbo::{Affine, BezPath, Circle, Point, Shape as _, Stroke};

use super::{Cursor, Drag, Handle, Selection, SlideView, color};

/// How near the pointer must be to an adjust handle, logical pixels.
const REACH: f64 = 6.0;
/// How near a connection site a dragged end snaps, logical pixels.
const SNAP: f64 = 10.0;
/// The half-diagonal of the yellow diamond, logical pixels.
const DIAMOND: f64 = 5.5;
/// Where the sites of a shape show: the pointer within this many logical
/// pixels of the shape's frame.
const NEAR: f64 = 40.0;

/// Where a dragged connector end would be glued.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnapTarget {
    /// The shape (index into the slide's shapes) and the number of its site.
    pub shape: usize,
    pub site: u32,
    /// How many sites that shape has (a site number is below this).
    pub sites: usize,
}

/// The handles a shape has: none for one that is not a preset shape of the
/// slide itself.
fn handles_of(shape: &Shape) -> Vec<AdjustHandle> {
    if shape.inherited || shape.table.is_some() || shape.chart.is_some() {
        return Vec::new();
    }
    let Some(name) = shape.geometry.preset_name() else {
        return Vec::new();
    };
    adjust_handles(
        name,
        &shape.adjust,
        shape.frame.width as f64,
        shape.frame.height as f64,
    )
}

impl SlideView {
    /// The one selected shape (not its text), with its index.
    fn single_shape(&self) -> Option<(usize, &Shape)> {
        let Selection::Shape(index) = self.selection else {
            return None;
        };
        let shape = self
            .presentation
            .slides
            .get(self.current)?
            .shapes
            .get(index)?;
        Some((index, shape))
    }

    /// Where the handles of `shape` are on screen, by their number.
    fn adjust_points(&self, shape: &Shape) -> Vec<(usize, Point)> {
        let (rect, transform) = self.placed(shape);
        let (w, h) = (shape.frame.width as f64, shape.frame.height as f64);
        if w <= 0.0 || h <= 0.0 {
            return Vec::new();
        }
        handles_of(shape)
            .iter()
            .enumerate()
            .map(|(k, hd)| {
                let local = Point::new(
                    rect.x0 + hd.x / w * rect.width(),
                    rect.y0 + hd.y / h * rect.height(),
                );
                (k, transform * local)
            })
            .collect()
    }

    /// The yellow adjust handles of the selected shape as points of the view
    /// (the coordinates `press` takes). Empty when no one shape that has
    /// handles is selected (or its text is).
    pub fn adjust_handle_points(&self) -> Vec<(f64, f64)> {
        match self.single_shape() {
            Some((_, shape)) => self
                .adjust_points(shape)
                .into_iter()
                .map(|(_, p)| (p.x, p.y))
                .collect(),
            None => Vec::new(),
        }
    }

    /// Where a dragged connector end would be glued, while one is dragged
    /// and a site is within reach: for the status bar ("Connect to site 3 of
    /// shape 2" or the like).
    pub fn snap_target(&self) -> Option<SnapTarget> {
        match &self.drag {
            Some(Drag::End { snapped, .. }) => *snapped,
            _ => None,
        }
    }

    /// Whether a connector end is being dragged.
    pub fn is_dragging_connector_end(&self) -> bool {
        matches!(self.drag, Some(Drag::End { .. }))
    }

    /// A press on an adjust handle or on an end of a connector.
    pub(super) fn glue_press(&mut self, point: Point) -> Option<bool> {
        let (index, shape) = self.single_shape()?;
        let reach = REACH * self.s();
        let hit = self
            .adjust_points(shape)
            .into_iter()
            .find(|(_, at)| (*at - point).hypot() <= reach)
            .map(|(k, _)| k);
        let end = if hit.is_none() && shape.can_connect() {
            match self.handle_at(point) {
                Some((_, Handle::TopLeft)) => Some(0),
                Some((_, Handle::BottomRight)) => Some(1),
                _ => None,
            }
        } else {
            None
        };
        let before = Box::new(self.presentation.slides[self.current].clone());
        if let Some(handle) = hit {
            self.commit_preedit();
            self.drag = Some(Drag::Adjust {
                shape: index,
                handle,
                before,
            });
            return Some(true);
        }
        let end = end?;
        self.commit_preedit();
        self.drag = Some(Drag::End {
            shape: index,
            end,
            before,
            snapped: None,
            shown: Vec::new(),
        });
        Some(true)
    }

    /// The pointer over an adjust handle or an end of a connector.
    pub(super) fn glue_cursor(&self, point: Point) -> Option<Cursor> {
        let (_, shape) = self.single_shape()?;
        let reach = REACH * self.s();
        if self
            .adjust_points(shape)
            .iter()
            .any(|(_, at)| (*at - point).hypot() <= reach)
        {
            return Some(Cursor::Adjust);
        }
        if shape.can_connect()
            && matches!(
                self.handle_at(point),
                Some((_, Handle::TopLeft | Handle::BottomRight))
            )
        {
            return Some(Cursor::Connector);
        }
        None
    }

    /// The pointer moved while one of the drags above is going on: `None`
    /// when none is.
    pub(super) fn glue_drag(&mut self, point: Point) -> Option<bool> {
        match &self.drag {
            Some(Drag::Adjust { shape, handle, .. }) => {
                let (shape, handle) = (*shape, *handle);
                Some(self.adjust_drag(shape, handle, point))
            }
            Some(Drag::End { shape, end, .. }) => {
                let (shape, end) = (*shape, *end);
                Some(self.end_drag(shape, end, point))
            }
            _ => None,
        }
    }

    fn adjust_drag(&mut self, index: usize, handle: usize, point: Point) -> bool {
        let Some(shape) = self
            .presentation
            .slides
            .get(self.current)
            .and_then(|s| s.shapes.get(index))
        else {
            return false;
        };
        let (rect, transform) = self.placed(shape);
        let (w, h) = (shape.frame.width as f64, shape.frame.height as f64);
        if rect.width() <= 0.0 || rect.height() <= 0.0 || w <= 0.0 || h <= 0.0 {
            return false;
        }
        let local = transform.inverse() * point;
        let (x, y) = (
            (local.x - rect.x0) / rect.width() * w,
            (local.y - rect.y0) / rect.height() * h,
        );
        let Some(found) = handles_of(shape).into_iter().nth(handle) else {
            return false;
        };
        let values = found.values_at(x, y);
        if values.is_empty() {
            return false;
        }
        let Some(name) = shape.geometry.preset_name() else {
            return false;
        };
        let specs = adjust_specs(name, w, h);
        let mut next = shape.adjust.clone();
        for (name, value) in values {
            let spec = specs.iter().find(|s| s.name == name);
            // A value next to the default is the default (and no entry).
            let default = spec.map(|s| s.default);
            let slack = spec.map_or(0.0, |s| ((s.max - s.min) * 0.004).max(1.0));
            let value = match default {
                Some(d) if (value - d).abs() <= slack => d,
                _ => value,
            };
            match (next.iter().position(|(n, _)| *n == name), default) {
                (Some(at), Some(d)) if value == d => {
                    next.remove(at);
                }
                (Some(at), _) => next[at].1 = value,
                (None, Some(d)) if value == d => {}
                (None, _) => next.push((name, value)),
            }
        }
        if next == shape.adjust {
            return false;
        }
        let at = self.current;
        let slide = &mut Arc::make_mut(&mut self.presentation).slides[at];
        slide.shapes[index].adjust = next;
        self.forget(Some(at));
        true
    }

    fn end_drag(&mut self, connector: usize, end: usize, point: Point) -> bool {
        let (page, per) = self.page();
        if per <= 0.0 {
            return false;
        }
        let (x, y) = ((point.x - page.x0) / per, (point.y - page.y0) / per);
        let s = self.s();
        let reach = SNAP * s / per;
        let Some(slide) = self.presentation.slides.get(self.current) else {
            return false;
        };
        let snap = slide.nearest_site(x, y, reach, Some(connector));
        let shown: Vec<(usize, Vec<(f64, f64)>)> = slide
            .sites_near(x, y, NEAR * s / per, Some(connector))
            .into_iter()
            .map(|(i, sites)| (i, sites.into_iter().map(|p| (p.x, p.y)).collect()))
            .collect();
        let snapped = snap.map(|(i, k, _)| SnapTarget {
            shape: i,
            site: k,
            sites: slide.shapes[i].connection_sites().len(),
        });
        let at = self.current;
        let target = snap.map(|(i, k, _)| (i, k));
        let (x, y) = match snap {
            Some((_, _, site)) => (site.x, site.y),
            None => (x, y),
        };
        let slide = &mut Arc::make_mut(&mut self.presentation).slides[at];
        let moved = slide.drag_end(connector, end, (x, y), target);
        let mut changed = moved;
        if let Some(Drag::End {
            snapped: was,
            shown: seen,
            ..
        }) = &mut self.drag
        {
            changed |= *was != snapped || *seen != shown;
            *was = snapped;
            *seen = shown;
        }
        if changed {
            self.forget(Some(at));
        }
        changed
    }

    /// After a step of a drag that changes the slide as a whole (a shape
    /// moved, turned, resized, an adjust handle, a connector end): the groups
    /// follow their members and the connectors the shapes they are glued to,
    /// as an edit does, from the slide as the drag found it.
    pub(super) fn settle_drag(&mut self) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        let changed = match &drag {
            Drag::Move { before, .. }
            | Drag::Resize { before, .. }
            | Drag::Rotate { before, .. }
            | Drag::Adjust { before, .. }
            | Drag::Box { before, .. }
            | Drag::BoxRotate { before, .. }
            | Drag::Many { before, .. } => self.settle_release(before, None),
            Drag::End { before, shape, .. } => self.settle_release(before, Some(*shape)),
            _ => false,
        };
        self.drag = Some(drag);
        changed
    }

    /// [`Slide::settle_after_edit`] on the current slide, if it has groups or
    /// glue at all.
    pub(super) fn settle_release(&mut self, before: &Slide, keep: Option<usize>) -> bool {
        let index = self.current;
        let Some(slide) = self.presentation.slides.get(index) else {
            return false;
        };
        let busy =
            !slide.groups.is_empty() || slide.shapes.iter().any(|s| s.connections != [None, None]);
        if !busy {
            return false;
        }
        let slide = &mut Arc::make_mut(&mut self.presentation).slides[index];
        let changed = slide.settle_after_edit(before, keep);
        if changed {
            self.forget(Some(index));
        }
        changed
    }

    /// Escape during an adjust or connector end drag: the slide goes back to
    /// how it was and the drag ends (no step of undo). False when no such
    /// drag is going on.
    pub(super) fn cancel_glue_drag(&mut self) -> bool {
        match self.drag.take() {
            Some(Drag::Adjust { before, .. } | Drag::End { before, .. }) => {
                let index = self.current;
                if let Some(slide) = Arc::make_mut(&mut self.presentation).slides.get_mut(index) {
                    *slide = *before;
                }
                self.forget(Some(index));
                true
            }
            other => {
                self.drag = other;
                false
            }
        }
    }

    // --- Changing a shape into another ---

    fn changeable(&self) -> Vec<usize> {
        let Some(slide) = self.presentation.slides.get(self.current) else {
            return Vec::new();
        };
        match &self.selection {
            Selection::Shape(_) | Selection::Shapes(_) | Selection::Text { .. } => {
                self.selection.shapes()
            }
            _ => Vec::new(),
        }
        .into_iter()
        .filter(|&i| i < slide.shapes.len())
        .collect()
    }

    /// Whether [`SlideView::change_shape`] to the preset `kind` (a name such
    /// as `"ellipse"`, `"star5"` or `"bentConnector3"`) would change
    /// something: the selected shape or shapes include one that can be
    /// changed into it (not a table, chart, group, or a shape of the layout
    /// or master; a line only into a line or connector, a shape into a shape)
    /// and is not already that. False while text is being composed.
    pub fn can_change_shape(&self, kind: &str) -> bool {
        if self.is_composing() || !aster_shapes::is_preset(kind) {
            return false;
        }
        let Some(slide) = self.presentation.slides.get(self.current) else {
            return false;
        };
        let geometry = aster_slides::Geometry::from_preset(kind);
        self.changeable().into_iter().any(|i| {
            let shape = &slide.shapes[i];
            shape.can_change_shape(kind) && (shape.geometry != geometry || !shape.adjust.is_empty())
        })
    }

    /// Change the selected shapes into the preset `kind`, in one step of
    /// undo. Only the geometry changes: size, turn, flips, fill, outline,
    /// text and the rest stay, the adjust values go back to the preset's own,
    /// custom geometry is replaced. A shape that cannot change (see
    /// [`SlideView::can_change_shape`]) is left as it is. Connectors glued to
    /// a changed shape follow its new sites; a changed connector is routed
    /// again between its glued ends. False when nothing changed, `kind` is not
    /// a preset, or text is being composed.
    pub fn change_shape(&mut self, kind: &str) -> bool {
        if !self.can_change_shape(kind) {
            return false;
        }
        let shapes = self.changeable();
        let kind = kind.to_owned();
        self.edit(None, move |slide, _, _| {
            let changed = slide.change_shape(&shapes, &kind);
            for &i in &shapes {
                if slide.shapes.get(i).is_some_and(Shape::can_connect) {
                    slide.reroute(i);
                }
            }
            changed > 0
        })
    }

    // --- Drawing ---

    /// The yellow diamonds of the selected shape, and while a connector end
    /// is dragged the sites of the shapes near it.
    pub(super) fn draw_adjust_handles(&mut self) {
        let s = self.s();
        let accent = self.style.accent;
        let mut diamonds: Vec<Point> = Vec::new();
        if let Some((_, shape)) = self.single_shape() {
            diamonds = self
                .adjust_points(shape)
                .into_iter()
                .map(|(_, p)| p)
                .collect();
        }
        let mut sites: Vec<(Point, bool)> = Vec::new();
        if let Some(Drag::End { shown, snapped, .. }) = &self.drag {
            let (page, per) = self.page();
            for (shape, list) in shown {
                for (k, (x, y)) in list.iter().enumerate() {
                    let on = snapped.is_some_and(|t| t.shape == *shape && t.site as usize == k);
                    sites.push((Point::new(page.x0 + x * per, page.y0 + y * per), on));
                }
            }
        }
        self.ctx.set_transform(Affine::IDENTITY);
        for at in diamonds {
            let d = DIAMOND * s;
            let mut path = BezPath::new();
            path.move_to((at.x, at.y - d));
            path.line_to((at.x + d, at.y));
            path.line_to((at.x, at.y + d));
            path.line_to((at.x - d, at.y));
            path.close_path();
            self.ctx.set_paint(color([0xff, 0xd0, 0x30, 0xff]));
            self.ctx.fill_path(&path);
            self.ctx.set_paint(color([0x60, 0x50, 0x10, 0xff]));
            self.ctx.set_stroke(Stroke::new(s.max(1.0)));
            self.ctx.stroke_path(&path);
        }
        for (at, on) in sites {
            let dot = Circle::new(at, if on { 5.0 } else { 3.5 } * s);
            self.ctx
                .set_paint(color(if on { accent } else { [0xff, 0xff, 0xff, 0xff] }));
            self.ctx.fill_path(&dot.to_path(0.1));
            self.ctx.set_paint(color(accent));
            self.ctx.set_stroke(Stroke::new(s.max(1.0)));
            self.ctx.stroke_path(&dot.to_path(0.1));
        }
    }
}
