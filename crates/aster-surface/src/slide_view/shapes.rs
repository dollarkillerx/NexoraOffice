//! How a shape of a slide is drawn: its outline as paths (presets with their
//! adjust values and custom geometry through `aster-shapes`, as Writer
//! draws its shapes), dashes and arrowheads, the rectangle its text goes in,
//! and the turn its text takes with it.
//!
//! A shape `aster-shapes` does not know is drawn as its frame. Hit testing
//! and the selection handles stay on the frame.

use aster_shapes::{Arrow, Cmd, Point, SubPath};
use aster_slides::{Geometry, Outline, Shape};
use aster_text::{Paragraph, Shaper};
use vello_cpu::kurbo::{Affine, BezPath, Ellipse, Rect, Shape as _, Stroke};

use super::{LaidPara, lay_out_text};

/// One path of a shape's outline in page pixels, and how it is painted.
pub(super) struct Part {
    pub path: BezPath,
    pub fill: bool,
    pub stroke: bool,
    /// Where an open path starts and ends and the direction it leaves in
    /// (pointing out of the path): for the arrowheads.
    pub ends: Option<((Point, Point), (Point, Point))>,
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
            Part {
                path: bez_path(&cmds),
                fill: sub.fill,
                stroke: sub.stroke,
                ends: aster_shapes::path_ends(&cmds),
            }
        })
        .collect()
}

/// The stroke of an outline `px` pixels wide.
pub(super) fn stroke_of(line: &Outline, px: f64) -> Stroke {
    let mut stroke = Stroke::new(px);
    let pattern = line.dash.pattern();
    if !pattern.is_empty() {
        stroke = stroke.with_dashes(0.0, pattern.iter().map(|p| p * px));
    }
    stroke
}

/// The closed outline of an arrowhead at an end of a part.
pub(super) fn head_path(point: Point, direction: Point, px: f64, arrow: Arrow) -> BezPath {
    bez_path(&aster_shapes::arrow_head(point, direction, px, arrow))
}

/// How far in from the frame's left, top, right and bottom the text
/// rectangle of a shape is, EMU: for the presets whose text rectangle is
/// smaller than the frame (ellipse, rounded rectangle, diamond, arrows ...).
pub(super) fn text_insets(shape: &Shape) -> [f64; 4] {
    let Some(name) = shape.geometry.preset_name() else {
        // Custom geometry: its text rectangle, if it gave one.
        let (w, h) = (shape.frame.width as f64, shape.frame.height as f64);
        return match shape.text_rect {
            Some([l, t, r, b]) => [l * w, t * h, (1.0 - r) * w, (1.0 - b) * h],
            None => [0.0; 4],
        };
    };
    aster_shapes::text_insets(
        name,
        &shape.adjust,
        shape.frame.width as f64,
        shape.frame.height as f64,
    )
    .unwrap_or([0.0; 4])
}

/// A body laid out in a shape: inside the preset's text rectangle, in
/// positions relative to the frame's top-left, physical pixels.
pub(super) fn lay_out_shape_text(
    shaper: &mut Shaper,
    shape: &Shape,
    body: &aster_slides::TextBody,
    px_per_emu: f64,
) -> (Vec<(f64, f64, Paragraph)>, Vec<LaidPara>) {
    let [l, t, r, b] = text_insets(shape).map(|v| v * px_per_emu);
    let width = (shape.frame.width as f64 * px_per_emu - l - r).max(1.0);
    let height = (shape.frame.height as f64 * px_per_emu - t - b).max(1.0);
    let (mut texts, mut paras) = lay_out_text(shaper, body, width, height, px_per_emu);
    if l != 0.0 || t != 0.0 {
        for (x, y, _) in &mut texts {
            *x += l;
            *y += t;
        }
        for para in &mut paras {
            para.x += l;
            para.y += t;
        }
    }
    (texts, paras)
}

/// The turn the text of a shape takes: its rotation, but not its flips
/// (text is not mirrored), and half a turn more for a shape flipped
/// upside down, as PowerPoint draws it.
pub(super) fn text_transform(shape: &Shape, frame: Rect) -> Affine {
    let turn = shape.rotation + if shape.flip_v { 180.0 } else { 0.0 };
    if turn == 0.0 {
        Affine::IDENTITY
    } else {
        Affine::rotate_about(turn.to_radians(), frame.center())
    }
}
