//! Callouts: speech balloons with a tail that reaches the point the adjust
//! values give, and the line callouts with a leader line.

use std::f64::consts::{FRAC_1_SQRT_2, TAU};

use super::basic::cloud;
use super::pb::{Pb, ellipse, polyline, rect};
use super::{Built, Ctx};
use crate::Point;

pub(super) const NAMES: &[&str] = &[
    "wedgeRectCallout",
    "wedgeRoundRectCallout",
    "wedgeEllipseCallout",
    "cloudCallout",
    "borderCallout1",
    "borderCallout2",
    "borderCallout3",
    "callout1",
    "callout2",
    "callout3",
    "accentCallout1",
    "accentCallout2",
    "accentCallout3",
    "accentBorderCallout1",
    "accentBorderCallout2",
    "accentBorderCallout3",
];

pub(super) fn build(name: &str, c: &Ctx) -> Option<Built> {
    let (w, h, ss, hc, vc) = (c.w, c.h, c.ss, c.hc, c.vc);
    // Where the tail points: from the middle of the frame, in fractions of
    // its size (it often lies outside the frame).
    let tip = || {
        (
            hc + w * c.a("adj1", -20_833.0, -300_000.0, 300_000.0) / 100_000.0,
            vc + h * c.a("adj2", 62_500.0, -300_000.0, 300_000.0) / 100_000.0,
        )
    };
    let built = match name {
        "wedgeRectCallout" => Built::new(vec![wedge_rect(w, h, 0.0, tip())]),
        "wedgeRoundRectCallout" => {
            let r = ss * c.f("adj3", 16_667.0, 0.0, 50_000.0);
            let i = r * 0.292_89;
            Built::new(vec![wedge_rect(w, h, r, tip())]).with_text(i, i, w - i, h - i)
        }
        "wedgeEllipseCallout" => {
            let (tx, ty) = tip();
            let phi = ((ty - vc) / vc.max(1e-9)).atan2((tx - hc) / hc.max(1e-9));
            let delta = 0.25;
            let start = (hc + hc * (phi + delta).cos(), vc + vc * (phi + delta).sin());
            let mut p = Pb::at(start.0, start.1);
            p.arc_param(hc, vc, hc, vc, phi + delta, TAU - 2.0 * delta)
                .line(tx, ty);
            let k = (1.0 - FRAC_1_SQRT_2) / 2.0;
            Built::new(vec![p.closed()]).with_text(w * k, h * k, w - w * k, h - h * k)
        }
        "cloudCallout" => {
            let (tx, ty) = tip();
            let mut paths = vec![cloud(w, h)];
            for (frac, radius) in [(0.62, 0.075), (0.80, 0.05), (1.0, 0.032)] {
                let (x, y) = (hc + (tx - hc) * frac, vc + (ty - vc) * frac);
                let r = ss * radius;
                paths.push(ellipse(x, y, r, r, true));
            }
            Built::new(paths).with_text(w * 0.17, h * 0.25, w * 0.83, h * 0.75)
        }
        _ => return line_callout(name, c),
    };
    Some(built)
}

/// A rectangle with corners of radius `r` and a tail to `tip`.
fn wedge_rect(w: f64, h: f64, r: f64, tip: Point) -> crate::SubPath {
    let (hc, vc) = (w / 2.0, h / 2.0);
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let (dx, dy) = (tip.0 - hc, tip.1 - vc);
    #[derive(PartialEq)]
    enum Side {
        Top,
        Right,
        Bottom,
        Left,
    }
    let side = if (dx * h).abs() > (dy * w).abs() {
        if dx > 0.0 { Side::Right } else { Side::Left }
    } else if dy > 0.0 {
        Side::Bottom
    } else {
        Side::Top
    };
    // The tail's base along its side: the near or the far half.
    let along = |len: f64, first_half: bool| {
        let (a, b) = if first_half {
            (len / 6.0, len * 5.0 / 12.0)
        } else {
            (len * 7.0 / 12.0, len * 5.0 / 6.0)
        };
        (
            a.max(r).min((len - r).max(r)),
            b.max(r).min((len - r).max(r)),
        )
    };
    let mut p = Pb::at(r, 0.0);
    if side == Side::Top {
        let (a, b) = along(w, dx < 0.0);
        p.line(a, 0.0).line(tip.0, tip.1).line(b, 0.0);
    }
    p.line(w - r, 0.0);
    if r > 0.0 {
        p.arc(r, r, -90.0, 90.0);
    }
    if side == Side::Right {
        let (a, b) = along(h, dy < 0.0);
        p.line(w, a).line(tip.0, tip.1).line(w, b);
    }
    p.line(w, h - r);
    if r > 0.0 {
        p.arc(r, r, 0.0, 90.0);
    }
    if side == Side::Bottom {
        let (a, b) = along(w, dx < 0.0);
        p.line(b, h).line(tip.0, tip.1).line(a, h);
    }
    p.line(r, h);
    if r > 0.0 {
        p.arc(r, r, 90.0, 90.0);
    }
    if side == Side::Left {
        let (a, b) = along(h, dy < 0.0);
        p.line(0.0, b).line(tip.0, tip.1).line(0.0, a);
    }
    p.line(0.0, r);
    if r > 0.0 {
        p.arc(r, r, 180.0, 90.0);
    }
    p.closed()
}

/// The callouts with a leader line (`callout1` to `accentBorderCallout3`).
fn line_callout(name: &str, c: &Ctx) -> Option<Built> {
    let (w, h) = (c.w, c.h);
    let (accent, border, number) = if let Some(n) = name.strip_prefix("accentBorderCallout") {
        (true, true, n)
    } else if let Some(n) = name.strip_prefix("accentCallout") {
        (true, false, n)
    } else if let Some(n) = name.strip_prefix("borderCallout") {
        (false, true, n)
    } else {
        (false, false, name.strip_prefix("callout")?)
    };
    let defaults: &[f64] = match number {
        "1" => &[18_750.0, -8_333.0, 112_500.0, -38_333.0],
        "2" => &[
            18_750.0, -8_333.0, 18_750.0, -16_667.0, 112_500.0, -46_667.0,
        ],
        "3" => &[
            18_750.0, -8_333.0, 18_750.0, -16_667.0, 100_000.0, -16_667.0, 112_963.0, -46_667.0,
        ],
        _ => return None,
    };
    let points: Vec<Point> = defaults
        .chunks(2)
        .enumerate()
        .map(|(i, d)| {
            let y = c.a(
                &format!("adj{}", 2 * i + 1),
                d[0],
                -1_000_000.0,
                1_000_000.0,
            );
            let x = c.a(
                &format!("adj{}", 2 * i + 2),
                d[1],
                -1_000_000.0,
                1_000_000.0,
            );
            (w * x / 100_000.0, h * y / 100_000.0)
        })
        .collect();
    let mut body = rect(0.0, 0.0, w, h);
    body.stroke = border;
    let mut paths = vec![body];
    if accent {
        paths.push(polyline(&[(points[0].0, 0.0), (points[0].0, h)]));
    }
    paths.push(polyline(&points));
    Some(Built::new(paths))
}
