//! Custom geometry (`a:custGeom`): paths in a coordinate system of their
//! own, scaled into the frame of the shape; and the arcs of `a:arcTo`.

use std::f64::consts::{FRAC_PI_2, TAU};

use crate::{Cmd, MAX_POINTS, Point, SubPath, finite};

/// One `a:path` of a custom geometry, as read.
#[derive(Clone, Debug, PartialEq)]
pub struct CustomPath {
    /// The size of the path's own coordinate system (`w` and `h` of
    /// `a:path`); 0 means the size of the frame.
    pub w: f64,
    pub h: f64,
    /// Arcs are already cubic curves (see [`arc_to`]).
    pub cmds: Vec<Cmd>,
    /// Anything but `fill="none"`.
    pub fill: bool,
    /// Anything but `stroke="0"`.
    pub stroke: bool,
}

/// The paths of a custom geometry, scaled to a frame `w` by `h`. At most
/// [`MAX_POINTS`] points are kept over all the paths; what is over is left
/// out.
pub fn custom(paths: &[CustomPath], w: f64, h: f64) -> Vec<SubPath> {
    let (w, h) = (finite(w).max(0.0), finite(h).max(0.0));
    let mut left = MAX_POINTS;
    let mut out = Vec::new();
    for path in paths {
        if left == 0 {
            break;
        }
        let sx = if path.w > 0.0 { w / path.w } else { 1.0 };
        let sy = if path.h > 0.0 { h / path.h } else { 1.0 };
        let mut scale = |p: Point| (finite(p.0 * sx), finite(p.1 * sy));
        let cmds: Vec<Cmd> = path
            .cmds
            .iter()
            .take(left)
            .map(|cmd| cmd.map(&mut scale))
            .collect();
        left -= cmds.len();
        out.push(SubPath {
            cmds,
            fill: path.fill,
            stroke: path.stroke,
        });
    }
    out
}

/// The angle on an ellipse of radii `rx` and `ry` whose direction from the
/// centre is `visual`: DrawingML gives angles as directions, curves are
/// drawn from the angle of the parametric form.
fn parametric(visual: f64, rx: f64, ry: f64) -> f64 {
    (rx * visual.sin()).atan2(ry * visual.cos())
}

/// Cubic curves along an ellipse around `centre` from the parametric angle
/// `t0` through `dt` (radians, either sign), starting at the point of the
/// ellipse at `t0`.
pub(crate) fn ellipse_arc(centre: Point, rx: f64, ry: f64, t0: f64, dt: f64) -> Vec<Cmd> {
    let dt = finite(dt).clamp(-TAU, TAU);
    let steps = (dt.abs() / FRAC_PI_2).ceil().max(1.0) as usize;
    let d = dt / steps as f64;
    let k = 4.0 / 3.0 * (d / 4.0).tan();
    let at = |t: f64| (centre.0 + rx * t.cos(), centre.1 + ry * t.sin());
    let slope = |t: f64| (-rx * t.sin(), ry * t.cos());
    let mut out = Vec::with_capacity(steps);
    let mut t = t0;
    for _ in 0..steps {
        let (p0, p1) = (at(t), at(t + d));
        let (s0, s1) = (slope(t), slope(t + d));
        out.push(Cmd::Cubic(
            (p0.0 + k * s0.0, p0.1 + k * s0.1),
            (p1.0 - k * s1.0, p1.1 - k * s1.1),
            p1,
        ));
        t += d;
    }
    out
}

/// `a:arcTo`: an arc of an ellipse of radii `wr` and `hr` that starts at
/// `from`, which is at direction `start` degrees from the ellipse's centre,
/// and sweeps `sweep` degrees (positive is clockwise on the page). Gives
/// cubic curves; nothing for an arc without size or sweep.
pub fn arc_to(from: Point, wr: f64, hr: f64, start: f64, sweep: f64) -> Vec<Cmd> {
    let (wr, hr) = (finite(wr), finite(hr));
    let (start, sweep) = (finite(start), finite(sweep).clamp(-360.0, 360.0));
    if wr <= 0.0 || hr <= 0.0 || sweep == 0.0 {
        return Vec::new();
    }
    let t0 = parametric(start.to_radians(), wr, hr);
    let mut dt = parametric((start + sweep).to_radians(), wr, hr) - t0;
    if sweep >= 360.0 {
        dt = TAU;
    } else if sweep <= -360.0 {
        dt = -TAU;
    } else if sweep > 0.0 {
        while dt <= 0.0 {
            dt += TAU;
        }
        while dt > TAU {
            dt -= TAU;
        }
    } else {
        while dt >= 0.0 {
            dt -= TAU;
        }
        while dt < -TAU {
            dt += TAU;
        }
    }
    let centre = (from.0 - wr * t0.cos(), from.1 - hr * t0.sin());
    ellipse_arc(centre, wr, hr, t0, dt)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Point, b: Point) -> bool {
        (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6
    }

    #[test]
    fn a_half_circle_ends_opposite() {
        // From the left end of a circle of radius 10 (180 degrees) through
        // the top (clockwise on the page) to the right end.
        let cmds = arc_to((0.0, 10.0), 10.0, 10.0, 180.0, 180.0);
        assert_eq!(cmds.len(), 2);
        assert!(near(cmds[1].end().unwrap(), (20.0, 10.0)));
        // The middle is the top of the circle.
        assert!(near(cmds[0].end().unwrap(), (10.0, 0.0)));
    }

    #[test]
    fn a_flat_ellipse_arc_uses_directions() {
        // 45 degrees on a wide ellipse is a point on the diagonal.
        let cmds = arc_to((10.0, 0.0), 10.0, 2.0, 0.0, 45.0);
        // Starting at the right end of the ellipse, its centre is the
        // origin, and the end lies in direction 45 from it.
        let end = cmds.last().unwrap().end().unwrap();
        assert!((end.0 - end.1).abs() < 1e-6 && end.0 > 1.0, "{end:?}");
    }

    #[test]
    fn nothing_for_a_degenerate_arc() {
        assert!(arc_to((0.0, 0.0), 0.0, 5.0, 0.0, 90.0).is_empty());
        assert!(arc_to((0.0, 0.0), 5.0, 5.0, 0.0, 0.0).is_empty());
        assert!(arc_to((0.0, 0.0), f64::NAN, 5.0, 0.0, 90.0).is_empty());
    }

    #[test]
    fn custom_paths_are_scaled_and_cut() {
        let path = CustomPath {
            w: 100.0,
            h: 50.0,
            cmds: vec![Cmd::Move((0.0, 0.0)), Cmd::Line((100.0, 50.0))],
            fill: true,
            stroke: true,
        };
        let scaled = custom(std::slice::from_ref(&path), 200.0, 200.0);
        assert_eq!(scaled[0].cmds[1], Cmd::Line((200.0, 200.0)));
        let long = CustomPath {
            cmds: vec![Cmd::Line((1.0, 1.0)); MAX_POINTS + 5],
            ..path
        };
        let cut = custom(&[long.clone(), long], 10.0, 10.0);
        let total: usize = cut.iter().map(|p| p.cmds.len()).sum();
        assert_eq!(total, MAX_POINTS);
    }
}
