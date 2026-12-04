//! The yellow handles of the preset shapes: where each sits for the
//! current adjust values, and which adjust value a drag of it sets.
//!
//! Written by hand beside the outlines (not copied from the standard's
//! definition file): a handle sits at a feature of the outline this crate
//! draws, which is where PowerPoint puts it for most shapes and at a nearby
//! point of the same feature for a few. A handle is one of
//!
//! - [`HandleKind::Axes`]: its x and/or y is a linear function of an adjust
//!   value (`coordinate = origin + scale * value / 100000`), as the corner
//!   of a rounded rectangle or the head of an arrow;
//! - [`HandleKind::Ray`]: it moves along a line from a centre (a star's
//!   inner points);
//! - [`HandleKind::Angle`]: it is the direction from a centre to the pointer
//!   (pie, arc, chord and block arc).
//!
//! The range of each value is the one [`super::adjust_specs`] gives, so that
//! a drag cannot leave what the outline accepts.

use super::pb::{fit, on_ellipse};
use super::{AdjustSpec, adjust_specs};
use crate::finite;

/// One adjust value driven along an axis: the coordinate is
/// `origin + scale * value / 100000`.
#[derive(Clone, Debug, PartialEq)]
pub struct Axis {
    pub name: String,
    pub origin: f64,
    /// The distance (a negative one runs the other way) a value of 100000
    /// moves the handle.
    pub scale: f64,
    pub min: f64,
    pub max: f64,
}

impl Axis {
    /// The value that puts the handle at `coordinate`, held to the range
    /// and rounded; `None` when the axis has no length.
    fn value_at(&self, coordinate: f64) -> Option<f64> {
        if !coordinate.is_finite() || self.scale.abs() < 1e-9 {
            return None;
        }
        let value = (coordinate - self.origin) / self.scale * 100_000.0;
        Some(
            finite(value)
                .round()
                .clamp(self.min, self.max.max(self.min)),
        )
    }
}

/// How a handle turns the pointer into adjust values.
#[derive(Clone, Debug, PartialEq)]
pub enum HandleKind {
    /// x and/or y each set one value.
    Axes { x: Option<Axis>, y: Option<Axis> },
    /// The distance along the direction `(dx, dy)` (a unit vector) from
    /// `(cx, cy)` sets one value; the axis' coordinate is that distance.
    Ray {
        axis: Axis,
        cx: f64,
        cy: f64,
        dx: f64,
        dy: f64,
    },
    /// The direction of the pointer from `(cx, cy)`, clockwise from the
    /// right in degrees on the page, sets an angle (60000ths of a degree,
    /// from `min` to `max`).
    Angle {
        name: String,
        cx: f64,
        cy: f64,
        min: f64,
        max: f64,
    },
}

/// A handle of a shape: where it is in the frame's units, and what it sets.
#[derive(Clone, Debug, PartialEq)]
pub struct AdjustHandle {
    pub x: f64,
    pub y: f64,
    pub kind: HandleKind,
}

impl AdjustHandle {
    /// The adjust values (name, value) the handle sets when dragged to
    /// `(x, y)` in the frame's units, each held to its range. Empty for a
    /// point that is not a number.
    pub fn values_at(&self, x: f64, y: f64) -> Vec<(String, f64)> {
        if !x.is_finite() || !y.is_finite() {
            return Vec::new();
        }
        let mut out = Vec::new();
        match &self.kind {
            HandleKind::Axes { x: ax, y: ay } => {
                if let Some(axis) = ax
                    && let Some(v) = axis.value_at(x)
                {
                    out.push((axis.name.clone(), v));
                }
                if let Some(axis) = ay
                    && let Some(v) = axis.value_at(y)
                {
                    out.push((axis.name.clone(), v));
                }
            }
            HandleKind::Ray {
                axis,
                cx,
                cy,
                dx,
                dy,
            } => {
                let along = (x - cx) * dx + (y - cy) * dy;
                if let Some(v) = axis.value_at(along) {
                    out.push((axis.name.clone(), v));
                }
            }
            HandleKind::Angle {
                name,
                cx,
                cy,
                min,
                max,
            } => {
                let (ox, oy) = (x - cx, y - cy);
                if ox.hypot(oy) > 1e-9 {
                    let mut deg = oy.atan2(ox).to_degrees();
                    if deg < 0.0 {
                        deg += 360.0;
                    }
                    let v = (deg * 60_000.0).round().clamp(*min, (*max).max(*min));
                    out.push((name.clone(), v));
                }
            }
        }
        out
    }

    /// The names of the adjust values the handle sets.
    pub fn names(&self) -> Vec<&str> {
        match &self.kind {
            HandleKind::Axes { x, y } => {
                x.iter().chain(y.iter()).map(|a| a.name.as_str()).collect()
            }
            HandleKind::Ray { axis, .. } => vec![axis.name.as_str()],
            HandleKind::Angle { name, .. } => vec![name.as_str()],
        }
    }
}

struct B<'a> {
    w: f64,
    h: f64,
    ss: f64,
    hc: f64,
    vc: f64,
    specs: Vec<AdjustSpec>,
    given: &'a [(String, f64)],
    out: Vec<AdjustHandle>,
}

impl B<'_> {
    fn spec(&self, name: &str) -> Option<&AdjustSpec> {
        self.specs.iter().find(|s| s.name == name)
    }

    /// The current value of an adjust value (100000 is a whole), held to its
    /// range; 0 for a name the shape does not have.
    fn a(&self, name: &str) -> f64 {
        let Some(spec) = self.spec(name) else {
            return 0.0;
        };
        self.given
            .iter()
            .find(|(n, _)| n == name)
            .map_or(spec.default, |(_, v)| finite(*v))
            .clamp(spec.min, spec.max.max(spec.min))
    }

    /// The current value as a fraction (1 is a whole).
    fn f(&self, name: &str) -> f64 {
        self.a(name) / 100_000.0
    }

    fn axis(&self, name: &str, origin: f64, scale: f64) -> Option<Axis> {
        let spec = self.spec(name)?;
        Some(Axis {
            name: name.to_owned(),
            origin,
            scale,
            min: spec.min,
            max: spec.max,
        })
    }

    /// A handle that moves along x: `x = origin + scale * value`, at height
    /// `y`.
    fn hx(&mut self, name: &str, origin: f64, scale: f64, y: f64) {
        if let Some(axis) = self.axis(name, origin, scale) {
            let x = origin + scale * self.f(name);
            self.out.push(AdjustHandle {
                x,
                y,
                kind: HandleKind::Axes {
                    x: Some(axis),
                    y: None,
                },
            });
        }
    }

    /// A handle that moves along y, at `x`.
    fn hy(&mut self, name: &str, origin: f64, scale: f64, x: f64) {
        if let Some(axis) = self.axis(name, origin, scale) {
            let y = origin + scale * self.f(name);
            self.out.push(AdjustHandle {
                x,
                y,
                kind: HandleKind::Axes {
                    x: None,
                    y: Some(axis),
                },
            });
        }
    }

    /// A handle at a point that two values give: `nx` sets x from the
    /// centre `(ox, oy)` outwards by `w * value`, `ny` sets y by
    /// `h * value`.
    fn hxy(&mut self, nx: &str, ny: &str, ox: f64, oy: f64) {
        let (w, h) = (self.w, self.h);
        if let (Some(ax), Some(ay)) = (self.axis(nx, ox, w), self.axis(ny, oy, h)) {
            let x = ox + w * self.f(nx);
            let y = oy + h * self.f(ny);
            self.out.push(AdjustHandle {
                x,
                y,
                kind: HandleKind::Axes {
                    x: Some(ax),
                    y: Some(ay),
                },
            });
        }
    }

    fn angle(&mut self, name: &str, cx: f64, cy: f64, rx: f64, ry: f64) {
        let Some(spec) = self.spec(name) else {
            return;
        };
        let (min, max) = (spec.min, spec.max);
        let (x, y) = on_ellipse(cx, cy, rx, ry, self.a(name) / 60_000.0);
        self.out.push(AdjustHandle {
            x,
            y,
            kind: HandleKind::Angle {
                name: name.to_owned(),
                cx,
                cy,
                min,
                max,
            },
        });
    }
}

/// The handles of preset `name` in a frame `w` by `h` for the adjust values
/// `adjust` (the shape's own; the defaults where it has none), in the order
/// of its adjust values. Empty for a shape without handles, and for a name
/// that is not a preset.
pub(crate) fn handles(name: &str, adjust: &[(String, f64)], w: f64, h: f64) -> Vec<AdjustHandle> {
    let (w, h) = (finite(w).max(1.0), finite(h).max(1.0));
    let specs = adjust_specs(name, w, h);
    if specs.is_empty() {
        return Vec::new();
    }
    let mut b = B {
        w,
        h,
        ss: w.min(h),
        hc: w / 2.0,
        vc: h / 2.0,
        specs,
        given: adjust,
        out: Vec::new(),
    };
    build(name, &mut b);
    // Nothing leaves the neighbourhood of the frame.
    for handle in &mut b.out {
        handle.x = finite(handle.x).clamp(-3.0 * w, 4.0 * w);
        handle.y = finite(handle.y).clamp(-3.0 * h, 4.0 * h);
    }
    b.out
}

fn build(name: &str, b: &mut B) {
    let (w, h, ss, hc, vc) = (b.w, b.h, b.ss, b.hc, b.vc);
    match name {
        "roundRect" | "bracketPair" | "plaque" | "bevel" | "plus" | "octagon" | "parallelogram"
        | "trapezoid" | "hexagon" | "frame" => {
            let n = if name == "frame" { "adj1" } else { "adj" };
            b.hx(n, 0.0, ss, 0.0);
        }
        "triangle" => b.hx("adj", 0.0, w, 0.0),
        "snip1Rect" | "round1Rect" => b.hx("adj", w, -ss, 0.0),
        "snip2SameRect" | "round2SameRect" => {
            b.hx("adj1", w, -ss, 0.0);
            b.hx("adj2", w, -ss, h);
        }
        "snip2DiagRect" | "round2DiagRect" => {
            if name == "snip2DiagRect" {
                b.hx("adj1", 0.0, ss, 0.0);
                b.hx("adj2", w, -ss, 0.0);
            } else {
                b.hx("adj1", 0.0, ss, 0.0);
                b.hx("adj2", w, -ss, 0.0);
            }
        }
        "snipRoundRect" => {
            b.hx("adj1", 0.0, ss, 0.0);
            b.hx("adj2", w, -ss, 0.0);
        }
        "rightArrow" => {
            let head = ss * b.f("adj2");
            b.hy("adj1", vc, -h / 2.0, w - head);
            b.hx("adj2", w, -ss, 0.0);
        }
        "leftArrow" => {
            let head = ss * b.f("adj2");
            b.hy("adj1", vc, -h / 2.0, head);
            b.hx("adj2", 0.0, ss, 0.0);
        }
        "upArrow" => {
            let head = ss * b.f("adj2");
            b.hx("adj1", hc, -w / 2.0, head);
            b.hy("adj2", 0.0, ss, 0.0);
        }
        "downArrow" => {
            let head = ss * b.f("adj2");
            b.hx("adj1", hc, -w / 2.0, h - head);
            b.hy("adj2", h, -ss, 0.0);
        }
        "leftRightArrow" => {
            let x2 = ss * b.f("adj2");
            b.hy("adj1", vc, -h / 2.0, x2);
            b.hx("adj2", 0.0, ss, 0.0);
        }
        "upDownArrow" => {
            let y2 = ss * b.f("adj2");
            b.hx("adj1", hc, -w / 2.0, y2);
            b.hy("adj2", 0.0, ss, 0.0);
        }
        "chevron" => b.hx("adj", w, -ss, 0.0),
        "homePlate" => b.hx("adj", w, -ss, 0.0),
        "notchedRightArrow" | "stripedRightArrow" => {
            let x2 = w - ss * b.f("adj2");
            b.hy("adj1", vc, -h / 2.0, x2.max(0.0));
            b.hx("adj2", w, -ss, 0.0);
        }
        "wedgeRectCallout" | "wedgeEllipseCallout" | "cloudCallout" => {
            b.hxy("adj1", "adj2", hc, vc)
        }
        "wedgeRoundRectCallout" => {
            b.hxy("adj1", "adj2", hc, vc);
            b.hx("adj3", 0.0, ss, 0.0);
        }
        "borderCallout1"
        | "borderCallout2"
        | "borderCallout3"
        | "callout1"
        | "callout2"
        | "callout3"
        | "accentCallout1"
        | "accentCallout2"
        | "accentCallout3"
        | "accentBorderCallout1"
        | "accentBorderCallout2"
        | "accentBorderCallout3" => {
            let points = match name.chars().last() {
                Some('1') => 2,
                Some('2') => 3,
                _ => 4,
            };
            for i in 0..points {
                b.hxy(
                    &format!("adj{}", 2 * i + 2),
                    &format!("adj{}", 2 * i + 1),
                    0.0,
                    0.0,
                );
            }
        }
        "donut" | "noSmoking" => b.hx("adj", 0.0, ss, vc),
        "can" => b.hy("adj", 0.0, ss, hc),
        "cube" => b.hy("adj", 0.0, ss, 0.0),
        "halfFrame" => {
            b.hy("adj1", 0.0, ss, hc);
            b.hx("adj2", 0.0, ss, vc);
        }
        "corner" => {
            b.hy("adj1", h, -ss, w);
            b.hx("adj2", 0.0, ss, 0.0);
        }
        "diagStripe" => b.hx("adj", 0.0, w, 0.0),
        "teardrop" => {
            let t = b.f("adj").min(1.0);
            if let Some(axis) = b.axis("adj", hc, hc) {
                b.out.push(AdjustHandle {
                    x: hc + hc * t,
                    y: vc - vc * t,
                    kind: HandleKind::Axes {
                        x: Some(axis),
                        y: None,
                    },
                });
            }
        }
        "moon" => b.hx("adj", w, -w, vc),
        "sun" => b.hx("adj", hc + hc * 0.35, hc * 0.6, vc),
        "smileyFace" => b.hy("adj", h * 0.65, h * 3.75, hc),
        "foldedCorner" => b.hx("adj", w, -ss, h),
        "wave" | "doubleWave" => b.hy("adj1", 0.0, h, 0.0),
        "pie" | "chord" | "arc" => {
            b.angle("adj1", hc, vc, hc, vc);
            b.angle("adj2", hc, vc, hc, vc);
        }
        "blockArc" => {
            b.angle("adj1", hc, vc, hc, vc);
            b.angle("adj2", hc, vc, hc, vc);
            // The thickness: on the radius at the start angle.
            let st = b.a("adj1") / 60_000.0;
            let outer = on_ellipse(hc, vc, hc, vc, st);
            let (dx, dy) = (hc - outer.0, vc - outer.1);
            let len = dx.hypot(dy);
            if len > 1e-9
                && let Some(axis) = b.axis("adj3", 0.0, ss)
            {
                let (ux, uy) = (dx / len, dy / len);
                let dr = ss * b.f("adj3");
                b.out.push(AdjustHandle {
                    x: outer.0 + ux * dr,
                    y: outer.1 + uy * dr,
                    // The distance from the outer point, along the radius.
                    kind: HandleKind::Ray {
                        axis,
                        cx: outer.0,
                        cy: outer.1,
                        dx: ux,
                        dy: uy,
                    },
                });
            }
        }
        "leftBracket" => b.hy("adj", 0.0, ss, 0.0),
        "rightBracket" => b.hy("adj", 0.0, ss, w),
        "leftBrace" | "rightBrace" => {
            let y1 = (ss * b.f("adj1")).min(h / 4.0);
            let ym = (h * b.f("adj2")).clamp(2.0 * y1, (h - 2.0 * y1).max(2.0 * y1));
            let (tip, side) = if name == "leftBrace" {
                (0.0, w)
            } else {
                (w, 0.0)
            };
            b.hy("adj1", 0.0, ss, side);
            if let Some(axis) = b.axis("adj2", 0.0, h) {
                b.out.push(AdjustHandle {
                    x: tip,
                    y: ym,
                    kind: HandleKind::Axes {
                        x: None,
                        y: Some(axis),
                    },
                });
            }
        }
        "bracePair" => b.hx("adj", 0.0, ss, 0.0),
        "mathPlus" => {
            let ly = vc * 0.7349;
            b.hx("adj1", hc, ss / 2.0, vc - ly);
        }
        "mathMinus" => b.hy("adj1", vc, -h / 2.0, hc),
        "mathDivide" => b.hy("adj1", vc, -h / 2.0, hc),
        "mathEqual" => {
            let gap = h * b.f("adj2");
            b.hy("adj1", vc - gap / 2.0, -h, hc);
            b.hy("adj2", vc, -h / 2.0, hc - hc * 0.7349);
        }
        "mathNotEqual" => {
            let gap = h * b.f("adj3");
            b.hy("adj1", vc - gap / 2.0, -h, hc - hc * 0.7349);
            b.hy("adj3", vc, -h / 2.0, hc + hc * 0.7349);
        }
        "bentConnector3" => b.hx("adj1", 0.0, w, vc),
        "curvedConnector3" => b.hx("adj1", 0.0, w, vc),
        "bentConnector4" | "curvedConnector4" => {
            let x1 = w * b.f("adj1");
            let y2 = h * b.f("adj2");
            b.hx("adj1", 0.0, w, y2 / 2.0);
            b.hy("adj2", 0.0, h, (x1 + w) / 2.0);
        }
        "bentConnector5" | "curvedConnector5" => {
            let x1 = w * b.f("adj1");
            let y2 = h * b.f("adj2");
            let x3 = w * b.f("adj3");
            b.hx("adj1", 0.0, w, y2 / 2.0);
            b.hy("adj2", 0.0, h, (x1 + x3) / 2.0);
            b.hx("adj3", 0.0, w, (y2 + h) / 2.0);
        }
        "star4" | "star6" | "star7" | "star8" | "star10" | "star12" | "star16" | "star24"
        | "star32" | "star5" => star(name, b),
        _ => {}
    }
}

/// The inner point after the top tip, which a star's handle is on.
fn star(name: &str, b: &mut B) {
    let n: usize = match name {
        "star5" => 5,
        "star4" => 4,
        "star6" => 6,
        "star7" => 7,
        "star8" => 8,
        "star10" => 10,
        "star12" => 12,
        "star16" => 16,
        "star24" => 24,
        _ => 32,
    };
    // The same points the outline fits into the frame: the outer corners
    // fix the box, the centre goes along.
    let mut points: Vec<(f64, f64)> = (0..n)
        .map(|i| {
            let t = (-90.0 + 360.0 * i as f64 / n as f64).to_radians();
            (t.cos(), t.sin())
        })
        .collect();
    points.push((0.0, 0.0));
    let fitted = fit(&points, b.w, b.h);
    let centre = fitted[n];
    // The inner point between the top tip and the next one: the handle is
    // on it, at `ratio` of the way out. The direction is scaled like the
    // outer corners are fitted into the frame.
    let t = (-90.0 + 180.0 / n as f64).to_radians();
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for i in 0..n {
        let (x, y) = {
            let t = (-90.0 + 360.0 * i as f64 / n as f64).to_radians();
            (t.cos(), t.sin())
        };
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    let (sx, sy) = (b.w / (x1 - x0).max(1e-12), b.h / (y1 - y0).max(1e-12));
    let (ux, uy) = (t.cos() * sx, t.sin() * sy);
    let full = ux.hypot(uy);
    if full < 1e-9 {
        return;
    }
    let (dx, dy) = (ux / full, uy / full);
    // At ratio 1 the point is `full` from the centre; the value is
    // ratio * 50000.
    let Some(axis) = b.axis("adj", 0.0, 2.0 * full) else {
        return;
    };
    let reach = full * b.a("adj") / 50_000.0;
    b.out.push(AdjustHandle {
        x: centre.0 + dx * reach,
        y: centre.1 + dy * reach,
        kind: HandleKind::Ray {
            axis,
            cx: centre.0,
            cy: centre.1,
            dx,
            dy,
        },
    });
}
