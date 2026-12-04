//! How a shape of a slide is drawn: its outline as paths (presets with their
//! adjust values and custom geometry through `aster-shapes`, as Writer
//! draws its shapes), dashes and arrowheads, the rectangle its text goes in,
//! and the turn its text takes with it.
//!
//! A shape `aster-shapes` does not know is drawn as its frame. Hit testing
//! and the selection handles stay on the frame.
//!
//! The text of a shape sits in the shape's text rectangle, which flips with
//! the shape (a flip across swaps the insets of that side). The text is never
//! mirrored; a shape flipped upside down turns its text by half a turn about
//! the text rectangle, as PowerPoint does, and a text direction (`vert`,
//! `vert270`) turns the body by a quarter about the same centre: the body is
//! laid out in a rectangle of swapped width and height placed on that
//! centre, and the drawing, the caret and the pointer take the same turn
//! ([`text_transform`]).

use aster_shapes::{Arrow, Cmd, LineCap, LineJoin, Point, SubPath};
use aster_slides::{Geometry, Outline, Shape};
use aster_text::{Paragraph, Shaper};
use vello_cpu::kurbo::{Affine, BezPath, Cap, Ellipse, Join, Rect, Shape as _, Stroke};

use super::{LaidPara, lay_out_text, turned};

/// One path of a shape's outline in page pixels, and how it is painted.
pub(super) struct Part {
    pub path: BezPath,
    pub fill: bool,
    pub stroke: bool,
    /// Where an open path starts and ends and the direction it leaves in
    /// (pointing out of the path): for the arrowheads.
    pub ends: Option<((Point, Point), (Point, Point))>,
    /// The steps of an open path (the one that has `ends`), for taking the
    /// room of arrowheads off it.
    pub cmds: Option<Vec<Cmd>>,
}

/// A path of commands as a Bézier path.
fn bez_path(cmds: &[Cmd]) -> BezPath {
    let mut path = BezPath::new();
    let mut open = false;
    for cmd in cmds {
        match *cmd {
            Cmd::Move(p) => {
                path.move_to(p);
                open = true;
            }
            Cmd::Line(p) if open => path.line_to(p),
            Cmd::Quad(a, p) if open => path.quad_to(a, p),
            Cmd::Cubic(a, b, p) if open => path.curve_to(a, b, p),
            Cmd::Close if open => path.close_path(),
            // A path that does not start with a move has no start.
            _ => {}
        }
    }
    path
}

fn frame_part(frame: Rect) -> Part {
    Part {
        path: frame.to_path(0.1),
        fill: true,
        stroke: true,
        ends: None,
        cmds: None,
    }
}

/// The paths of a shape in `frame` (page pixels).
pub(super) fn shape_parts(shape: &Shape, frame: Rect) -> Vec<Part> {
    let (w, h) = (frame.width(), frame.height());
    let subs: Option<Vec<SubPath>> = match &shape.geometry {
        Geometry::Rect => return vec![frame_part(frame)],
        Geometry::Ellipse => {
            return vec![Part {
                path: Ellipse::from_rect(frame).to_path(0.1),
                fill: true,
                stroke: true,
                ends: None,
                cmds: None,
            }];
        }
        Geometry::Line => {
            let cmds = vec![
                Cmd::Move((frame.x0, frame.y0)),
                Cmd::Line((frame.x1, frame.y1)),
            ];
            return vec![Part {
                path: bez_path(&cmds),
                fill: false,
                stroke: true,
                ends: aster_shapes::path_ends(&cmds),
                cmds: Some(cmds),
            }];
        }
        Geometry::RoundRect => aster_shapes::preset("roundRect", &shape.adjust, w, h),
        Geometry::Other(name) => aster_shapes::preset(name, &shape.adjust, w, h),
        Geometry::Custom(paths) => {
            let drawn = aster_shapes::custom(paths, w, h);
            (!drawn.is_empty()).then_some(drawn)
        }
    };
    let Some(subs) = subs else {
        return vec![frame_part(frame)];
    };
    subs.into_iter()
        .map(|sub| {
            let cmds: Vec<Cmd> = sub
                .cmds
                .iter()
                .map(|c| c.map(&mut |p| (p.0 + frame.x0, p.1 + frame.y0)))
                .collect();
            let ends = aster_shapes::path_ends(&cmds);
            Part {
                path: bez_path(&cmds),
                fill: sub.fill,
                stroke: sub.stroke,
                ends,
                cmds: ends.map(|_| cmds),
            }
        })
        .collect()
}

/// The stroke of an outline `px` pixels wide.
pub(super) fn stroke_of(line: &Outline, px: f64) -> Stroke {
    let mut stroke = Stroke::new(px)
        .with_caps(match line.cap {
            LineCap::Flat => Cap::Butt,
            LineCap::Round => Cap::Round,
            LineCap::Square => Cap::Square,
        })
        .with_join(match line.join {
            LineJoin::Round => Join::Round,
            LineJoin::Bevel => Join::Bevel,
            LineJoin::Miter => Join::Miter,
        });
    let pattern = line.dash.pattern();
    if !pattern.is_empty() {
        stroke = stroke.with_dashes(0.0, pattern.iter().map(|p| p * px));
    }
    stroke
}

/// The path of a part to stroke with `line` `px` pixels wide: an open path
/// with arrowheads stops where the heads begin (the heads are drawn over
/// the ends), so that the line does not show under them and a dashed line
/// starts its dashes behind them.
pub(super) fn stroke_path(part: &Part, line: &Outline, px: f64) -> BezPath {
    let (Some(cmds), Some(_)) = (&part.cmds, &part.ends) else {
        return part.path.clone();
    };
    if line.head.is_none() && line.tail.is_none() {
        return part.path.clone();
    }
    let inset = |arrow: Option<Arrow>| arrow.map_or(0.0, |a| aster_shapes::arrow_inset(px, a));
    bez_path(&aster_shapes::shorten(
        cmds,
        inset(line.head),
        inset(line.tail),
    ))
}

/// The closed outline of an arrowhead at an end of a part.
pub(super) fn head_path(point: Point, direction: Point, px: f64, arrow: Arrow) -> BezPath {
    bez_path(&aster_shapes::arrow_head(point, direction, px, arrow))
}

/// How far in from the frame's left, top, right and bottom the text
/// rectangle of a shape is, EMU, after its flips: for the presets whose text
/// rectangle is smaller than the frame (ellipse, rounded rectangle, diamond,
/// arrows ...), mirrored with the shape.
pub(super) fn text_insets(shape: &Shape) -> [f64; 4] {
    let Some(name) = shape.geometry.preset_name() else {
        // Custom geometry: its text rectangle, if it gave one.
        let (w, h) = (shape.frame.width as f64, shape.frame.height as f64);
        return match shape.text_rect {
            Some([l, t, r, b]) => [l * w, t * h, (1.0 - r) * w, (1.0 - b) * h],
            None => [0.0; 4],
        };
    };
    let [mut l, mut t, mut r, mut b] = aster_shapes::text_insets(
        name,
        &shape.adjust,
        shape.frame.width as f64,
        shape.frame.height as f64,
    )
    .unwrap_or([0.0; 4]);
    if shape.flip_h {
        std::mem::swap(&mut l, &mut r);
    }
    if shape.flip_v {
        std::mem::swap(&mut t, &mut b);
    }
    [l, t, r, b]
}

/// A body laid out in a shape: inside the preset's text rectangle, in
/// positions relative to the frame's top-left, physical pixels. A body that
/// runs down the page is laid out in a rectangle of swapped width and height
/// that has the text rectangle's centre, in text space (see `turned`);
/// [`text_transform`] turns it onto the page. The body's insets stay on the
/// sides of the shape they name.
pub(super) fn lay_out_shape_text(
    shaper: &mut Shaper,
    shape: &Shape,
    body: &aster_slides::TextBody,
    px_per_emu: f64,
) -> (Vec<(f64, f64, Paragraph)>, Vec<LaidPara>) {
    let [l, t, r, b] = text_insets(shape).map(|v| v * px_per_emu);
    let width = (shape.frame.width as f64 * px_per_emu - l - r).max(1.0);
    let height = (shape.frame.height as f64 * px_per_emu - t - b).max(1.0);
    let direction = body.direction;
    let (laid_w, laid_h) = if direction.is_vertical() {
        (height, width)
    } else {
        (width, height)
    };
    let layout = super::flow::Layout {
        body,
        direction,
        width: laid_w,
        height: laid_h,
        insets: turned::local_insets(
            direction,
            body.insets.map(|inset| inset as f64 * px_per_emu),
        ),
        wrap: body.wrap,
        px_per_emu,
    };
    let (mut texts, mut paras) = lay_out_text(shaper, &layout);
    // The laid rectangle's top-left, on the text rectangle's centre.
    let x = l + (width - laid_w) / 2.0;
    let y = t + (height - laid_h) / 2.0;
    if x != 0.0 || y != 0.0 {
        for (tx, ty, _) in &mut texts {
            *tx += x;
            *ty += y;
        }
        for para in &mut paras {
            para.x += x;
            para.y += y;
            para.col_x += x;
        }
    }
    (texts, paras)
}

/// The turn the text of a shape takes, on top of the frame's own position:
/// the shape's rotation about the frame's centre, then about the centre of
/// the text rectangle half a turn for a shape flipped upside down (text is
/// not mirrored by a flip) and the turn of the text direction (see
/// `turned`).
pub(super) fn text_transform(shape: &Shape, frame: Rect) -> Affine {
    let outer = if shape.rotation == 0.0 {
        Affine::IDENTITY
    } else {
        Affine::rotate_about(shape.rotation.to_radians(), frame.center())
    };
    let direction = shape
        .text
        .as_ref()
        .map_or(aster_slides::TextDirection::Horizontal, |body| {
            body.direction
        });
    let inner = turned::linear_with_flip(direction, shape.flip_v);
    if inner == turned::IDENTITY {
        return outer;
    }
    let per = if shape.frame.width > 0 {
        frame.width() / shape.frame.width as f64
    } else {
        1.0
    };
    let [l, t, r, b] = if shape.table.is_some() {
        [0.0; 4]
    } else {
        text_insets(shape).map(|v| v * per)
    };
    let centre = (
        (frame.x0 + l + frame.x1 - r) / 2.0,
        (frame.y0 + t + frame.y1 - b) / 2.0,
    );
    outer * turned::about(centre, inner)
}
