//! Shapes, groups, canvases, charts and diagrams on a page: what
//! [`aster_writer::graphic`] says turned into display items.
//!
//! Everything is put on the page in points: a shape's outline is made in
//! its frame, turned about the frame's centre (flips, then rotation) and
//! moved to the place of the frame, and for a group the children's
//! coordinates are first mapped from the child space into the group's
//! frame. Each path of a shape is one [`ShapeItem`]; the heads of an arrow
//! are filled paths of their own.
//!
//! Where this simplifies:
//! - Text of a shape inside a group is drawn in the axis-aligned rectangle
//!   that surrounds the shape after it was turned, not itself turned.
//! - A picture inside a group is drawn in that rectangle too: flips and
//!   rotations of pictures are not drawn.
//! - Children past [`MAX_CHILDREN`] and groups nested deeper than
//!   [`MAX_GROUP_DEPTH`] are left out.

use std::sync::Arc;

use aster_shapes::{Cmd, Point, SubPath, arrow_head};
use aster_writer::graphic::{
    BoxShape, Geometry, Group, MAX_CHILDREN, MAX_GROUP_DEPTH, Node, ShapeLook, ShapeText,
    TextAnchor, Xform,
};
use aster_writer::{Graphic, Rgba};

use crate::cx::{Cx, EmitCtx, Layer, Layers, Out, Paths};
use crate::display::{ChartItem, Item, PictureItem, Rect, ShapeItem, StrokeItem};
use crate::shape::emu_pt;

/// A transform of the plane: `x' = a x + c y + e`, `y' = b x + d y + f`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Aff([f64; 6]);

impl Aff {
    fn translate(x: f64, y: f64) -> Aff {
        Aff([1.0, 0.0, 0.0, 1.0, x, y])
    }

    /// `self` after `other`: `other` is applied to a point first.
    fn after(self, other: Aff) -> Aff {
        let [a, b, c, d, e, f] = self.0;
        let [a2, b2, c2, d2, e2, f2] = other.0;
        Aff([
            a * a2 + c * b2,
            b * a2 + d * b2,
            a * c2 + c * d2,
            b * c2 + d * d2,
            a * e2 + c * f2 + e,
            b * e2 + d * f2 + f,
        ])
    }

    fn apply(&self, (x, y): Point) -> Point {
        let [a, b, c, d, e, f] = self.0;
        (a * x + c * y + e, b * x + d * y + f)
    }
}

/// Maps the frame-local points of a node `w` by `h` points (origin at its
/// top-left corner) into the space of its parent, which has the frame's
/// top-left at `(x0, y0)`, turned about the frame's centre.
fn frame_aff(x0: f64, y0: f64, w: f64, h: f64, xform: Xform) -> Aff {
    let (cx, cy) = (w / 2.0, h / 2.0);
    let about = |m: Aff| {
        Aff::translate(cx, cy)
            .after(m)
            .after(Aff::translate(-cx, -cy))
    };
    let flip = about(Aff([
        if xform.flip_h { -1.0 } else { 1.0 },
        0.0,
        0.0,
        if xform.flip_v { -1.0 } else { 1.0 },
        0.0,
        0.0,
    ]));
    let angle = if xform.rotation.is_finite() {
        xform.rotation.to_radians()
    } else {
        0.0
    };
    let (sin, cos) = angle.sin_cos();
    let turn = about(Aff([cos, sin, -sin, cos, 0.0, 0.0]));
    Aff::translate(x0, y0).after(turn).after(flip)
}

/// The rectangle around the frame `w` by `h` after `aff`.
fn surround(aff: &Aff, w: f64, h: f64) -> Rect {
    let corners = [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)].map(|p| aff.apply(p));
    let xs = corners.map(|p| p.0);
    let ys = corners.map(|p| p.1);
    let min = |v: [f64; 4]| v.into_iter().fold(f64::INFINITY, f64::min) as f32;
    let max = |v: [f64; 4]| v.into_iter().fold(f64::NEG_INFINITY, f64::max) as f32;
    Rect::new(min(xs), min(ys), max(xs), max(ys))
}

/// Where text goes in a shape of frame `w` by `h` points that `aff` takes
/// to the page: the frame, or for the shapes that have a smaller text
/// rectangle (ellipse, rounded rectangle, diamond, arrows ...) that.
fn text_place(look: &ShapeLook, aff: &Aff, w: f64, h: f64) -> Rect {
    let [l, t, r, b] = match &look.geometry {
        Geometry::Preset { name, adjust } => {
            aster_shapes::text_insets(name, adjust, w, h).unwrap_or([0.0; 4])
        }
        Geometry::Custom(_) => [0.0; 4],
    };
    surround(
        &aff.after(Aff::translate(l, t)),
        (w - l - r).max(0.0),
        (h - t - b).max(0.0),
    )
}

/// The direction a path leaves its start in, pointing out of the path, and
/// the same at its end; `None` for a path that is closed or too short.
fn ends(cmds: &[Cmd]) -> Option<((Point, Point), (Point, Point))> {
    if cmds.iter().any(|c| matches!(c, Cmd::Close)) {
        return None;
    }
    let mut points: Vec<Point> = Vec::new();
    for cmd in cmds {
        match *cmd {
            Cmd::Move(p) | Cmd::Line(p) => points.push(p),
            Cmd::Quad(a, p) => points.extend([a, p]),
            Cmd::Cubic(a, b, p) => points.extend([a, b, p]),
            Cmd::Close => {}
        }
    }
    let unit = |from: Point, to: Point| {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let n = dx.hypot(dy);
        (n > 1e-6).then(|| (dx / n, dy / n))
    };
    let start = points.first().copied()?;
    let end = points.last().copied()?;
    // The first point that is not the start, and the last that is not the
    // end.
    let next = points.iter().find(|p| unit(start, **p).is_some())?;
    let prev = points.iter().rev().find(|p| unit(**p, end).is_some())?;
    let head = unit(*next, start)?;
    let tail = unit(*prev, end)?;
    Some(((start, head), (end, tail)))
}

/// A page's worth of paths made for the budget of one drawing.
struct Budget {
    nodes: usize,
}

impl Cx<'_> {
    /// Put a graphic in the frame `rect` on the page.
    pub(crate) fn emit_graphic(
        &mut self,
        graphic: &Graphic,
        rect: Rect,
        layer: Layer,
        ec: &EmitCtx,
        out: &mut Out<'_>,
    ) {
        let (w, h) = (f64::from(rect.width()), f64::from(rect.height()));
        match graphic {
            Graphic::Shape(shape) => {
                let aff = frame_aff(f64::from(rect.x0), f64::from(rect.y0), w, h, shape.xform);
                emit_look(&shape.look, &aff, w, h, layer, out);
            }
            Graphic::Group { group, xform } => {
                let aff = frame_aff(f64::from(rect.x0), f64::from(rect.y0), w, h, *xform);
                let mut budget = Budget { nodes: 0 };
                self.emit_group(group, &aff, w, h, 0, &mut budget, layer, ec, out);
            }
            Graphic::Chart(chart) => {
                layer.of(out.layers).push(Item::Chart(ChartItem {
                    rect,
                    chart: chart.clone(),
                }));
            }
        }
    }

    /// The look of a text box that is drawn as another shape than a
    /// rectangle, in `rect`.
    pub(crate) fn emit_box_shape(
        &mut self,
        shape: &Arc<BoxShape>,
        rect: Rect,
        layer: Layer,
        out: &mut Out<'_>,
    ) {
        let (w, h) = (f64::from(rect.width()), f64::from(rect.height()));
        let aff = frame_aff(f64::from(rect.x0), f64::from(rect.y0), w, h, shape.xform);
        emit_look(&shape.look, &aff, w, h, layer, out);
    }

    /// The rectangle the text of a text box that is drawn as `shape` goes
    /// in (before its insets): `rect`, or the smaller text rectangle of the
    /// shape.
    pub(crate) fn box_text_rect(&self, shape: &BoxShape, rect: Rect) -> Rect {
        let aff = Aff::translate(f64::from(rect.x0), f64::from(rect.y0));
        text_place(
            &shape.look,
            &aff,
            f64::from(rect.width()),
            f64::from(rect.height()),
        )
    }

    /// The children of `group`, whose frame is `w` by `h` points with
    /// `aff` taking it to the page.
    #[allow(clippy::too_many_arguments)]
    fn emit_group(
        &mut self,
        group: &Group,
        aff: &Aff,
        w: f64,
        h: f64,
        depth: usize,
        budget: &mut Budget,
        layer: Layer,
        ec: &EmitCtx,
        out: &mut Out<'_>,
    ) {
        if depth >= MAX_GROUP_DEPTH {
            return;
        }
        // The size of the child space; one without size is the frame's.
        let ext_w = emu_pt(group.child_ext.0);
        let ext_h = emu_pt(group.child_ext.1);
        let sx = if ext_w > 0.0 {
            w / f64::from(ext_w)
        } else {
            1.0
        };
        let sy = if ext_h > 0.0 {
            h / f64::from(ext_h)
        } else {
            1.0
        };
        for child in &group.children {
            if budget.nodes >= MAX_CHILDREN {
                return;
            }
            budget.nodes += 1;
            let x0 = f64::from(emu_pt(child.frame.x - group.child_off.0)) * sx;
            let y0 = f64::from(emu_pt(child.frame.y - group.child_off.1)) * sy;
            let cw = f64::from(emu_pt(child.frame.w.max(0))) * sx;
            let ch = f64::from(emu_pt(child.frame.h.max(0))) * sy;
            let own = aff.after(frame_aff(x0, y0, cw, ch, child.xform));
            match &child.node {
                Node::Shape { look, text } => {
                    emit_look(look, &own, cw, ch, layer, out);
                    if let Some(text) = text {
                        // The text goes in its own rectangle where the
                        // shape names one, else in the shape's.
                        let place = match text.frame {
                            Some(f) => {
                                let tx = f64::from(emu_pt(f.x - group.child_off.0)) * sx;
                                let ty = f64::from(emu_pt(f.y - group.child_off.1)) * sy;
                                let tw = f64::from(emu_pt(f.w.max(0))) * sx;
                                let th = f64::from(emu_pt(f.h.max(0))) * sy;
                                surround(&aff.after(Aff::translate(tx, ty)), tw, th)
                            }
                            None => text_place(look, &own, cw, ch),
                        };
                        self.emit_shape_text(text, place, layer, ec, out);
                    }
                }
                Node::Picture(picture) => {
                    layer.of(out.layers).push(Item::Picture(PictureItem {
                        image: picture.image.clone(),
                        rect: surround(&own, cw, ch),
                        crop: picture.crop,
                        source: None,
                    }));
                }
                Node::Group(inner) => {
                    self.emit_group(inner, &own, cw, ch, depth + 1, budget, layer, ec, out);
                }
            }
        }
    }

    /// Text on a shape in a group, drawn in `rect` and cut to it.
    fn emit_shape_text(
        &mut self,
        text: &ShapeText,
        rect: Rect,
        layer: Layer,
        ec: &EmitCtx,
        out: &mut Out<'_>,
    ) {
        if ec.depth >= 3 || text.blocks.is_empty() {
            return;
        }
        let [l, t, r, b] = text.insets.map(emu_pt);
        let inner = Rect::new(
            rect.x0 + l,
            rect.y0 + t,
            (rect.x1 - r).max(rect.x0 + l),
            (rect.y1 - b).max(rect.y0 + t),
        );
        let stack = self.layout_stack(&text.blocks, &Paths::None, inner.width(), ec.depth + 1);
        let spare = (inner.height() - stack.height).max(0.0);
        let dy = match text.anchor {
            TextAnchor::Top => 0.0,
            TextAnchor::Middle => spare / 2.0,
            TextAnchor::Bottom => spare,
        };
        let inner_ec = EmitCtx {
            record: false,
            depth: ec.depth + 1,
            bounds: None,
            clip: None,
            real: None,
            ..*ec
        };
        let mut nested = Layers::default();
        let mut frags = Vec::new();
        let mut grids = Vec::new();
        {
            let mut sub = Out {
                layers: &mut nested,
                frags: &mut frags,
                grids: &mut grids,
            };
            self.emit_stack(
                &stack,
                inner.x0,
                inner.y0 + dy,
                f32::NEG_INFINITY,
                f32::INFINITY,
                &inner_ec,
                &mut sub,
            );
        }
        let target = layer.of(out.layers);
        target.push(Item::PushClip(rect));
        target.extend(nested.into_items());
        target.push(Item::PopClip);
    }
}

/// The outline of `look` in a frame `w` by `h` points, and what it is
/// painted with: one item per path, then the arrowheads.
fn emit_look(look: &ShapeLook, aff: &Aff, w: f64, h: f64, layer: Layer, out: &mut Out<'_>) {
    let paths: Vec<SubPath> = match &look.geometry {
        Geometry::Preset { name, adjust } => aster_shapes::preset(name, adjust, w, h),
        Geometry::Custom(paths) => {
            let drawn = aster_shapes::custom(paths, w, h);
            (!drawn.is_empty()).then_some(drawn)
        }
    }
    // A shape that is not known is its frame: a rectangle with its own
    // fill and outline.
    .or_else(|| aster_shapes::preset("rect", &[], w, h))
    .unwrap_or_default();
    let stroke = look.line.as_ref().map(|line| StrokeItem {
        width: line.width.max(0.25) as f32,
        color: line.color,
        dash: line.dash,
    });
    let items = layer.of(out.layers);
    for path in &paths {
        let fill = look.fill.filter(|_| path.fill);
        let stroked = stroke.filter(|_| path.stroke);
        if fill.is_none() && stroked.is_none() {
            continue;
        }
        let cmds: Vec<Cmd> = path
            .cmds
            .iter()
            .map(|c| c.map(&mut |p| aff.apply(p)))
            .collect();
        if let Some(item) = shape_item(&cmds, fill, stroked) {
            items.push(Item::Shape(item));
        }
        // Arrowheads go on open paths that are stroked.
        let (Some(line), Some(_)) = (&look.line, stroked) else {
            continue;
        };
        if line.head.is_none() && line.tail.is_none() {
            continue;
        }
        if let Some(((start, head_dir), (end, tail_dir))) = ends(&cmds) {
            for (point, dir, arrow) in [(start, head_dir, line.head), (end, tail_dir, line.tail)] {
                let Some(arrow) = arrow else { continue };
                let head = arrow_head(point, dir, line.width, arrow);
                if let Some(item) = shape_item(&head, Some(line.color), None) {
                    items.push(Item::Shape(item));
                }
            }
        }
    }
}

/// The item for a path in page coordinates; `None` for one without points.
fn shape_item(cmds: &[Cmd], fill: Option<Rgba>, stroke: Option<StrokeItem>) -> Option<ShapeItem> {
    let mut bounds = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    let mut any = false;
    for cmd in cmds {
        let points: &[Point] = match cmd {
            Cmd::Move(p) | Cmd::Line(p) => &[*p][..],
            Cmd::Quad(a, p) => &[*a, *p][..],
            Cmd::Cubic(a, b, p) => &[*a, *b, *p][..],
            Cmd::Close => &[],
        };
        for &(x, y) in points {
            any = true;
            bounds = (
                bounds.0.min(x),
                bounds.1.min(y),
                bounds.2.max(x),
                bounds.3.max(y),
            );
        }
    }
    if !any {
        return None;
    }
    let pad = stroke.map_or(0.0, |s| f64::from(s.width) / 2.0);
    Some(ShapeItem {
        at: (0.0, 0.0),
        cmds: Arc::from(cmds),
        fill,
        stroke,
        bounds: Rect::new(
            (bounds.0 - pad) as f32,
            (bounds.1 - pad) as f32,
            (bounds.2 + pad) as f32,
            (bounds.3 + pad) as f32,
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Point, b: Point) -> bool {
        (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9
    }

    #[test]
    fn a_frame_turns_about_its_centre() {
        // A quarter turn clockwise of a 20 by 10 frame at (100, 50): its
        // top-left goes to the top-right of the turned frame.
        let aff = frame_aff(
            100.0,
            50.0,
            20.0,
            10.0,
            Xform {
                rotation: 90.0,
                ..Xform::default()
            },
        );
        assert!(near(aff.apply((0.0, 0.0)), (115.0, 45.0)));
        assert!(near(aff.apply((20.0, 10.0)), (105.0, 65.0)));
        let flipped = frame_aff(
            0.0,
            0.0,
            20.0,
            10.0,
            Xform {
                flip_h: true,
                ..Xform::default()
            },
        );
        assert!(near(flipped.apply((0.0, 0.0)), (20.0, 0.0)));
        let around = surround(&aff, 20.0, 10.0);
        assert_eq!((around.width(), around.height()), (10.0, 20.0));
    }

    #[test]
    fn open_paths_have_ends() {
        let line = [Cmd::Move((0.0, 0.0)), Cmd::Line((10.0, 0.0))];
        let ((start, head), (end, tail)) = ends(&line).unwrap();
        assert_eq!((start, end), ((0.0, 0.0), (10.0, 0.0)));
        assert_eq!((head, tail), ((-1.0, 0.0), (1.0, 0.0)));
        assert!(ends(&[Cmd::Move((0.0, 0.0)), Cmd::Line((1.0, 1.0)), Cmd::Close]).is_none());
    }
}
