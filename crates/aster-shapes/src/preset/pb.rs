//! A small path builder for the outlines of the presets, in the manner of
//! the path steps of DrawingML (`moveTo`, `lnTo`, `arcTo`, ...), so that an
//! outline reads like the shape it draws.

use crate::custom::{arc_to, ellipse_arc};
use crate::{Cmd, Point, SubPath};

pub(super) struct Pb {
    cmds: Vec<Cmd>,
    cur: Point,
}

impl Pb {
    /// A path that starts at `(x, y)`.
    pub fn at(x: f64, y: f64) -> Self {
        Self {
            cmds: vec![Cmd::Move((x, y))],
            cur: (x, y),
        }
    }

    pub fn line(&mut self, x: f64, y: f64) -> &mut Self {
        self.cmds.push(Cmd::Line((x, y)));
        self.cur = (x, y);
        self
    }

    pub fn quad(&mut self, c: Point, p: Point) -> &mut Self {
        self.cmds.push(Cmd::Quad(c, p));
        self.cur = p;
        self
    }

    pub fn cubic(&mut self, a: Point, b: Point, p: Point) -> &mut Self {
        self.cmds.push(Cmd::Cubic(a, b, p));
        self.cur = p;
        self
    }

    /// `a:arcTo`: from the current point, which is at direction `start`
    /// degrees on an ellipse of radii `wr` and `hr`, through `sweep`
    /// degrees (clockwise on the page when positive).
    pub fn arc(&mut self, wr: f64, hr: f64, start: f64, sweep: f64) -> &mut Self {
        let curves = arc_to(self.cur, wr, hr, start, sweep);
        if let Some(end) = curves.last().and_then(Cmd::end) {
            self.cur = end;
        }
        self.cmds.extend(curves);
        self
    }

    /// Curves along an ellipse around `(cx, cy)` from the parametric angle
    /// `t0` through `dt` (radians); the current point must be the start.
    pub fn arc_param(&mut self, cx: f64, cy: f64, rx: f64, ry: f64, t0: f64, dt: f64) -> &mut Self {
        let curves = ellipse_arc((cx, cy), rx, ry, t0, dt);
        if let Some(end) = curves.last().and_then(Cmd::end) {
            self.cur = end;
        }
        self.cmds.extend(curves);
        self
    }

    /// Filled and stroked.
    pub fn closed(&mut self) -> SubPath {
        self.cmds.push(Cmd::Close);
        SubPath::new(std::mem::take(&mut self.cmds))
    }

    /// Closed and filled, not stroked.
    pub fn fill_only(&mut self) -> SubPath {
        self.cmds.push(Cmd::Close);
        SubPath {
            cmds: std::mem::take(&mut self.cmds),
            fill: true,
            stroke: false,
        }
    }

    /// Stroked, not filled.
    pub fn stroke_only(&mut self) -> SubPath {
        SubPath {
            cmds: std::mem::take(&mut self.cmds),
            fill: false,
            stroke: true,
        }
    }
}

/// The point of an ellipse of radii `rx` and `ry` around `(cx, cy)` that
/// lies in direction `dir` degrees from the centre (DrawingML angles are
/// directions, not parametric angles).
pub(super) fn on_ellipse(cx: f64, cy: f64, rx: f64, ry: f64, dir: f64) -> Point {
    let d = dir.to_radians();
    let t = (rx * d.sin()).atan2(ry * d.cos());
    (cx + rx * t.cos(), cy + ry * t.sin())
}

/// A closed polygon, filled and stroked.
pub(super) fn polygon(points: &[Point]) -> SubPath {
    let mut cmds = Vec::with_capacity(points.len() + 1);
    for (i, p) in points.iter().enumerate() {
        cmds.push(if i == 0 { Cmd::Move(*p) } else { Cmd::Line(*p) });
    }
    cmds.push(Cmd::Close);
    SubPath::new(cmds)
}

/// An open line through points, stroked.
pub(super) fn polyline(points: &[Point]) -> SubPath {
    let mut cmds = Vec::with_capacity(points.len());
    for (i, p) in points.iter().enumerate() {
        cmds.push(if i == 0 { Cmd::Move(*p) } else { Cmd::Line(*p) });
    }
    SubPath {
        cmds,
        fill: false,
        stroke: true,
    }
}

/// A whole ellipse, filled and stroked; `clockwise` false draws it the other
/// way round (a hole, for a fill that counts directions).
pub(super) fn ellipse(cx: f64, cy: f64, rx: f64, ry: f64, clockwise: bool) -> SubPath {
    let (sweep, start) = if clockwise {
        (std::f64::consts::TAU, std::f64::consts::PI)
    } else {
        (-std::f64::consts::TAU, std::f64::consts::PI)
    };
    let mut cmds = vec![Cmd::Move((cx - rx, cy))];
    cmds.extend(ellipse_arc((cx, cy), rx, ry, start, sweep));
    cmds.push(Cmd::Close);
    SubPath::new(cmds)
}

/// `points` stretched so that their bounding box is the frame `w` by `h`.
pub(super) fn fit(points: &[Point], w: f64, h: f64) -> Vec<Point> {
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for &(x, y) in points {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    let (dx, dy) = ((x1 - x0).max(1e-12), (y1 - y0).max(1e-12));
    points
        .iter()
        .map(|&(x, y)| ((x - x0) / dx * w, (y - y0) / dy * h))
        .collect()
}

/// The corners of a regular polygon on the unit circle, the first at
/// direction `start` degrees (clockwise from the right on the page).
pub(super) fn regular(n: usize, start: f64) -> Vec<Point> {
    (0..n)
        .map(|i| {
            let t = (start + 360.0 * i as f64 / n as f64).to_radians();
            (t.cos(), t.sin())
        })
        .collect()
}

/// An axis-aligned rectangle, filled and stroked.
pub(super) fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> SubPath {
    polygon(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
}

/// `points` mapped for the same shape pointing the other way: `kind` 0
/// leaves them, 1 mirrors left to right, 2 turns a right-pointing shape
/// built in a frame of `h` by `w` to point down, 3 to point up.
pub(super) fn orient(paths: Vec<SubPath>, kind: u8, w: f64, h: f64) -> Vec<SubPath> {
    paths
        .into_iter()
        .map(|mut p| {
            p.cmds = p
                .cmds
                .iter()
                .map(|c| {
                    c.map(&mut |(x, y)| match kind {
                        1 => (w - x, y),
                        2 => (y, x),
                        3 => (y, h - x),
                        _ => (x, y),
                    })
                })
                .collect();
            p
        })
        .collect()
}
