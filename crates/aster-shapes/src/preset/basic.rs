//! Basic shapes: rectangles with cut or round corners, regular polygons,
//! the cylinder, cube, rings and arcs, moon, heart, sun, cloud and the
//! like. Written by hand from what each shape looks like.

use std::f64::consts::{FRAC_1_SQRT_2, PI, TAU};

use super::pb::{Pb, ellipse, fit, on_ellipse, polygon, rect, regular};
use super::{Built, Ctx};
use crate::{Cmd, Point, SubPath};

pub(super) const NAMES: &[&str] = &[
    "snip1Rect",
    "snip2SameRect",
    "snip2DiagRect",
    "snipRoundRect",
    "round1Rect",
    "round2SameRect",
    "round2DiagRect",
    "heptagon",
    "decagon",
    "dodecagon",
    "can",
    "cube",
    "donut",
    "noSmoking",
    "blockArc",
    "pie",
    "chord",
    "arc",
    "moon",
    "heart",
    "lightningBolt",
    "sun",
    "smileyFace",
    "bevel",
    "frame",
    "halfFrame",
    "corner",
    "diagStripe",
    "plaque",
    "teardrop",
    "cloud",
    "foldedCorner",
    "wave",
    "doubleWave",
];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Round,
    Snip,
}

/// A rectangle whose corners (top-left, top-right, bottom-right,
/// bottom-left) are cut or rounded by the given sizes.
fn corner_rect(w: f64, h: f64, corners: [(Kind, f64); 4]) -> SubPath {
    let s = |i: usize| corners[i].1.max(0.0).min(w.min(h) / 2.0);
    let mut p = Pb::at(s(0), 0.0);
    p.line(w - s(1), 0.0);
    // A corner: a quarter turn from `from_deg` when rounded, else a line to
    // the point where the next side starts.
    let corner = |p: &mut Pb, i: usize, from_deg: f64, to: Point| {
        if corners[i].0 == Kind::Round && s(i) > 0.0 {
            p.arc(s(i), s(i), from_deg, 90.0);
        } else {
            p.line(to.0, to.1);
        }
    };
    corner(&mut p, 1, -90.0, (w, s(1)));
    p.line(w, h - s(2));
    corner(&mut p, 2, 0.0, (w - s(2), h));
    p.line(s(3), h);
    corner(&mut p, 3, 90.0, (0.0, h - s(3)));
    p.line(0.0, s(0));
    corner(&mut p, 0, 180.0, (s(0), 0.0));
    p.closed()
}

/// How far in the text rectangle of a cut or rounded rectangle is on each
/// side.
fn corner_insets(w: f64, h: f64, corners: [(Kind, f64); 4]) -> [f64; 4] {
    let i = |k: usize| {
        let size = corners[k].1.max(0.0).min(w.min(h) / 2.0);
        match corners[k].0 {
            Kind::Round => size * 0.292_89,
            Kind::Snip => size / 2.0,
        }
    };
    [
        i(0).max(i(3)),
        i(0).max(i(1)),
        i(1).max(i(2)),
        i(2).max(i(3)),
    ]
}

pub(super) fn build(name: &str, c: &Ctx) -> Option<Built> {
    let (w, h, ss, hc, vc) = (c.w, c.h, c.ss, c.hc, c.vc);
    use Kind::{Round, Snip};
    let a50 = |n: &str, d: f64| c.a(n, d, 0.0, 50_000.0) * ss / 100_000.0;
    let corners: Option<[(Kind, f64); 4]> = match name {
        "snip1Rect" => Some([
            (Snip, 0.0),
            (Snip, a50("adj", 16_667.0)),
            (Snip, 0.0),
            (Snip, 0.0),
        ]),
        "snip2SameRect" => {
            let (a, b) = (a50("adj1", 16_667.0), a50("adj2", 0.0));
            Some([(Snip, a), (Snip, a), (Snip, b), (Snip, b)])
        }
        "snip2DiagRect" => {
            let (a, b) = (a50("adj1", 0.0), a50("adj2", 16_667.0));
            Some([(Snip, a), (Snip, b), (Snip, a), (Snip, b)])
        }
        "snipRoundRect" => Some([
            (Round, a50("adj1", 16_667.0)),
            (Snip, a50("adj2", 16_667.0)),
            (Snip, 0.0),
            (Snip, 0.0),
        ]),
        "round1Rect" => Some([
            (Round, 0.0),
            (Round, a50("adj", 16_667.0)),
            (Round, 0.0),
            (Round, 0.0),
        ]),
        "round2SameRect" => {
            let (a, b) = (a50("adj1", 16_667.0), a50("adj2", 0.0));
            Some([(Round, a), (Round, a), (Round, b), (Round, b)])
        }
        "round2DiagRect" => {
            let (a, b) = (a50("adj1", 16_667.0), a50("adj2", 0.0));
            Some([(Round, a), (Round, b), (Round, a), (Round, b)])
        }
        _ => None,
    };
    if let Some(corners) = corners {
        let [l, t, r, b] = corner_insets(w, h, corners);
        return Some(Built::new(vec![corner_rect(w, h, corners)]).with_text(l, t, w - r, h - b));
    }
    let k = (1.0 - FRAC_1_SQRT_2) / 2.0;
    let inscribed = |b: Built| b.with_text(w * k, h * k, w - w * k, h - h * k);
    let built = match name {
        "heptagon" | "decagon" | "dodecagon" => {
            let (n, start) = match name {
                "heptagon" => (7, -90.0),
                "decagon" => (10, 0.0),
                _ => (12, 0.0),
            };
            inscribed(Built::new(vec![polygon(&fit(&regular(n, start), w, h))]))
        }
        "can" => {
            let a = c.a("adj", 25_000.0, 0.0, c.half_of(h));
            let y1 = ss * a / 200_000.0;
            Built::new(can_paths(w, h, y1)).with_text(0.0, 2.0 * y1, w, h - y1)
        }
        "cube" => {
            let y1 = ss * c.f("adj", 25_000.0, 0.0, 100_000.0);
            let (x4, y4) = (w - y1, h - y1);
            Built::new(vec![
                rect(0.0, y1, x4, h),
                polygon(&[(0.0, y1), (y1, 0.0), (w, 0.0), (x4, y1)]),
                polygon(&[(x4, y1), (w, 0.0), (w, y4), (x4, h)]),
            ])
            .with_text(0.0, y1, x4, h)
        }
        "donut" => {
            let dr = ss * c.f("adj", 25_000.0, 0.0, 50_000.0);
            inscribed(Built::new(vec![
                ellipse(hc, vc, hc, vc, true),
                ellipse(hc, vc, (hc - dr).max(0.0), (vc - dr).max(0.0), false),
            ]))
        }
        "noSmoking" => inscribed(Built::new(no_smoking(c))),
        "blockArc" => {
            let st = c.a("adj1", 10_800_000.0, 0.0, 21_599_999.0) / 60_000.0;
            let en = c.a("adj2", 0.0, 0.0, 21_599_999.0) / 60_000.0;
            let dr = ss * c.f("adj3", 25_000.0, 0.0, 50_000.0);
            let mut sweep = en - st;
            if sweep <= 0.0 {
                sweep += 360.0;
            }
            let (irx, iry) = ((hc - dr).max(0.0), (vc - dr).max(0.0));
            let s = on_ellipse(hc, vc, hc, vc, st);
            let mut p = Pb::at(s.0, s.1);
            p.arc(hc, vc, st, sweep);
            let e = on_ellipse(hc, vc, irx, iry, en);
            p.line(e.0, e.1);
            p.arc(irx, iry, en, -sweep);
            Built::new(vec![p.closed()])
        }
        "pie" | "chord" => {
            let (d1, d2) = if name == "pie" {
                (0.0, 16_200_000.0)
            } else {
                (2_700_000.0, 16_200_000.0)
            };
            let st = c.a("adj1", d1, 0.0, 21_599_999.0) / 60_000.0;
            let en = c.a("adj2", d2, 0.0, 21_599_999.0) / 60_000.0;
            let mut sweep = en - st;
            if sweep <= 0.0 {
                sweep += 360.0;
            }
            let s = on_ellipse(hc, vc, hc, vc, st);
            let mut p = Pb::at(s.0, s.1);
            p.arc(hc, vc, st, sweep);
            if name == "pie" {
                p.line(hc, vc);
            }
            inscribed(Built::new(vec![p.closed()]))
        }
        "arc" => {
            let st = c.a("adj1", 16_200_000.0, 0.0, 21_599_999.0) / 60_000.0;
            let en = c.a("adj2", 0.0, 0.0, 21_599_999.0) / 60_000.0;
            let mut sweep = en - st;
            if sweep <= 0.0 {
                sweep += 360.0;
            }
            let s = on_ellipse(hc, vc, hc, vc, st);
            let mut area = Pb::at(s.0, s.1);
            area.arc(hc, vc, st, sweep).line(hc, vc);
            let mut line = Pb::at(s.0, s.1);
            line.arc(hc, vc, st, sweep);
            Built::new(vec![area.fill_only(), line.stroke_only()])
        }
        "moon" => {
            let a = c.f("adj", 50_000.0, 0.0, 87_500.0);
            let mut p = Pb::at(w, 0.0);
            // The outer edge bulges to the left, the inner one is a
            // smaller ellipse with the same tips.
            p.arc_param(w, vc, w, vc, -std::f64::consts::FRAC_PI_2, -PI);
            p.arc_param(w, vc, w * a, vc, FRAC_PI_2_POS, PI);
            Built::new(vec![p.closed()]).with_text(
                w * 0.05,
                h * 0.25,
                w * (1.0 - a) * 0.9,
                h * 0.75,
            )
        }
        "heart" => Built::new(vec![heart(w, h)]).with_text(w * 0.2, h * 0.15, w * 0.8, h * 0.65),
        "lightningBolt" => {
            let pts: Vec<Point> = [
                (0.39, 0.0),
                (0.60, 0.28),
                (0.51, 0.31),
                (0.77, 0.56),
                (0.68, 0.60),
                (1.0, 1.0),
                (0.46, 0.69),
                (0.52, 0.66),
                (0.19, 0.42),
                (0.28, 0.38),
                (0.0, 0.12),
            ]
            .iter()
            .map(|&(x, y)| (x * w, y * h))
            .collect();
            Built::new(vec![polygon(&pts)])
        }
        "sun" => sun(c),
        "smileyFace" => {
            let a = c.f("adj", 4_653.0, 0.0, 33_333.0);
            let mouth_y = h * 0.65;
            let mut mouth = Pb::at(w * 0.25, mouth_y);
            mouth.quad((hc, mouth_y + h * a * 7.5), (w * 0.75, mouth_y));
            inscribed(Built::new(vec![
                ellipse(hc, vc, hc, vc, true),
                ellipse(w * 0.3, h * 0.37, w * 0.065, h * 0.065, true),
                ellipse(w * 0.7, h * 0.37, w * 0.065, h * 0.065, true),
                mouth.stroke_only(),
            ]))
        }
        "bevel" => {
            let x1 = ss * c.f("adj", 12_500.0, 0.0, 50_000.0);
            let (x2, y2) = (w - x1, h - x1);
            Built::new(vec![
                rect(0.0, 0.0, w, h),
                rect(x1, x1, x2, y2),
                polygon(&[(0.0, 0.0), (w, 0.0), (x2, x1), (x1, x1)]),
                polygon(&[(0.0, 0.0), (x1, x1), (x1, y2), (0.0, h)]),
                polygon(&[(w, 0.0), (w, h), (x2, y2), (x2, x1)]),
                polygon(&[(0.0, h), (x1, y2), (x2, y2), (w, h)]),
            ])
            .with_text(x1, x1, x2, y2)
        }
        "frame" => {
            let x1 = ss * c.f("adj1", 12_500.0, 0.0, 50_000.0);
            let (x2, y2) = (w - x1, h - x1);
            Built::new(vec![
                rect(0.0, 0.0, w, h),
                polygon(&[(x1, x1), (x1, y2), (x2, y2), (x2, x1)]),
            ])
            .with_text(x1, x1, x2, y2)
        }
        "halfFrame" => {
            let y1 = ss * c.f("adj1", 33_333.0, 0.0, c.whole_of(h));
            let x1 = ss * c.f("adj2", 33_333.0, 0.0, c.whole_of(w));
            let x4 = if h > 0.0 {
                (w * (1.0 - y1 / h)).max(x1)
            } else {
                x1
            };
            let y4 = if w > 0.0 {
                (h * (1.0 - x1 / w)).max(y1)
            } else {
                y1
            };
            Built::new(vec![polygon(&[
                (0.0, 0.0),
                (w, 0.0),
                (x4, y1),
                (x1, y1),
                (x1, y4),
                (0.0, h),
            ])])
        }
        "corner" => {
            let y = ss * c.f("adj1", 50_000.0, 0.0, c.whole_of(h));
            let x = ss * c.f("adj2", 50_000.0, 0.0, c.whole_of(w));
            let y1 = h - y;
            Built::new(vec![polygon(&[
                (0.0, 0.0),
                (x, 0.0),
                (x, y1),
                (w, y1),
                (w, h),
                (0.0, h),
            ])])
        }
        "diagStripe" => {
            let a = c.f("adj", 50_000.0, 0.0, 100_000.0);
            Built::new(vec![polygon(&[
                (0.0, h * a),
                (w * a, 0.0),
                (w, 0.0),
                (0.0, h),
            ])])
        }
        "plaque" => {
            let x1 = ss * c.f("adj", 16_667.0, 0.0, 50_000.0);
            let mut p = Pb::at(0.0, x1);
            p.arc(x1, x1, 90.0, -90.0)
                .line(w - x1, 0.0)
                .arc(x1, x1, 180.0, -90.0)
                .line(w, h - x1)
                .arc(x1, x1, 270.0, -90.0)
                .line(x1, h)
                .arc(x1, x1, 0.0, -90.0);
            let i = x1 * FRAC_1_SQRT_2;
            Built::new(vec![p.closed()]).with_text(i, i, w - i, h - i)
        }
        "teardrop" => {
            let t = c.f("adj", 100_000.0, 0.0, 200_000.0).min(1.0);
            let (tx, ty) = (hc + hc * t, vc - vc * t);
            let mut p = Pb::at(0.0, vc);
            p.arc(hc, vc, 180.0, 90.0)
                .quad(((hc + tx) / 2.0, 0.0), (tx, ty))
                .quad((w, (vc + ty) / 2.0), (w, vc))
                .arc(hc, vc, 0.0, 180.0);
            inscribed(Built::new(vec![p.closed()]))
        }
        "cloud" => Built::new(vec![cloud(w, h)]).with_text(w * 0.17, h * 0.25, w * 0.83, h * 0.75),
        "foldedCorner" => {
            let dx = ss * c.f("adj", 16_667.0, 0.0, 50_000.0);
            Built::new(vec![
                polygon(&[(0.0, 0.0), (w, 0.0), (w, h - dx), (w - dx, h), (0.0, h)]),
                polygon(&[(w - dx, h), (w, h - dx), (w - dx, h - dx)]),
            ])
            .with_text(0.0, 0.0, w, h - dx)
        }
        "wave" | "doubleWave" => {
            let (periods, max) = if name == "wave" {
                (1.0, 20_000.0)
            } else {
                (2.0, 12_500.0)
            };
            let a = h * c.f("adj1", 12_500.0, 0.0, max);
            let n = 32 * periods as usize;
            let y = |i: usize| (TAU * periods * i as f64 / n as f64).sin() * a;
            let mut top: Vec<Point> = (0..=n)
                .map(|i| (w * i as f64 / n as f64, a - y(i)))
                .collect();
            let bottom = (0..=n)
                .rev()
                .map(|i| (w * i as f64 / n as f64, h - a - y(i)));
            top.extend(bottom);
            Built::new(vec![polygon(&top)]).with_text(0.0, 2.0 * a, w, h - 2.0 * a)
        }
        _ => return None,
    };
    Some(built)
}

const FRAC_PI_2_POS: f64 = std::f64::consts::FRAC_PI_2;

pub(super) fn can_paths(w: f64, h: f64, y1: f64) -> Vec<SubPath> {
    let hc = w / 2.0;
    let mut body = Pb::at(0.0, y1);
    body.arc(hc, y1, 180.0, 180.0)
        .line(w, h - y1)
        .arc(hc, y1, 0.0, 180.0);
    let mut top = Pb::at(0.0, y1);
    top.arc(hc, y1, 180.0, 180.0).arc(hc, y1, 0.0, 180.0);
    vec![body.closed(), top.closed()]
}

/// The ring cut by a slash from the top left to the bottom right.
fn no_smoking(c: &Ctx) -> Vec<SubPath> {
    let (hc, vc, ss) = (c.hc, c.vc, c.ss);
    let dr = ss * c.f("adj", 18_750.0, 0.0, 50_000.0);
    let tn = if ss > 0.0 { dr / (ss / 2.0) } else { 0.0 };
    let ri = (1.0 - tn).max(0.05);
    let s = (tn / 2.0).min(ri * 0.9);
    let q = FRAC_1_SQRT_2;
    // The point of the edge of the slash at `n . p = side * s` at distance
    // `t` along the slash, in the unit circle.
    let at = |side: f64, t: f64| (q * (side * s + t), q * (t - side * s));
    let angle = |p: Point| p.1.atan2(p.0);
    let reach = |rho: f64| (rho * rho - s * s).max(0.0).sqrt();
    let (to, ti) = (reach(1.0), reach(ri));
    let mut out = Vec::new();
    for side in [1.0, -1.0] {
        // Along the slash edge the outer end first (the way round the
        // ring is clockwise from `from` to `to`).
        let (t_from, t_to) = if side > 0.0 { (-to, to) } else { (to, -to) };
        let (u_from, u_to) = if side > 0.0 { (ti, -ti) } else { (-ti, ti) };
        let p0 = at(side, t_from);
        let p1 = at(side, t_to);
        let q0 = at(side, u_from);
        let q1 = at(side, u_to);
        let (a0, a1) = (angle(p0), angle(p1));
        let mut sweep = a1 - a0;
        while sweep <= 0.0 {
            sweep += TAU;
        }
        let (b0, b1) = (angle(q0), angle(q1));
        let mut back = b1 - b0;
        while back >= 0.0 {
            back -= TAU;
        }
        let mut p = Pb::at(hc + hc * p0.0, vc + vc * p0.1);
        p.arc_param(hc, vc, hc, vc, param(p0), sweep);
        p.line(hc + hc * q0.0, vc + vc * q0.1);
        p.arc_param(hc, vc, hc * ri, vc * ri, angle(q0), back);
        out.push(p.closed());
    }
    out
}

/// The parametric angle of a point of the unit circle.
fn param(p: Point) -> f64 {
    p.1.atan2(p.0)
}

/// Eight triangular rays round a disc.
fn sun(c: &Ctx) -> Built {
    let (hc, vc) = (c.hc, c.vc);
    let a = c.f("adj", 25_000.0, 0.0, 50_000.0);
    let rho = 0.35 + a * 0.6;
    let mut paths = Vec::new();
    for i in 0..8 {
        let dir = (i as f64 * 45.0).to_radians();
        let reach = if i % 2 == 0 { 1.0 } else { 0.72 };
        let (ux, uy) = (dir.cos(), dir.sin());
        let half = 13.0_f64.to_radians();
        let base = rho * 0.97;
        let tip = (hc + hc * reach * ux, vc + vc * reach * uy);
        let b0 = (
            hc + hc * base * (dir - half).cos(),
            vc + vc * base * (dir - half).sin(),
        );
        let b1 = (
            hc + hc * base * (dir + half).cos(),
            vc + vc * base * (dir + half).sin(),
        );
        paths.push(polygon(&[b0, tip, b1]));
    }
    paths.push(ellipse(hc, vc, hc * rho, vc * rho, true));
    let i = FRAC_1_SQRT_2 * rho;
    Built::new(paths).with_text(hc - hc * i, vc - vc * i, hc + hc * i, vc + vc * i)
}

fn heart(w: f64, h: f64) -> SubPath {
    let p = |x: f64, y: f64| (x * w, y * h);
    let mut path = Pb::at(0.5 * w, 0.28 * h);
    path.cubic(p(0.5, 0.10), p(0.38, 0.0), p(0.25, 0.0))
        .cubic(p(0.10, 0.0), p(0.0, 0.12), p(0.0, 0.30))
        .cubic(p(0.0, 0.55), p(0.30, 0.75), p(0.5, 1.0))
        .cubic(p(0.70, 0.75), p(1.0, 0.55), p(1.0, 0.30))
        .cubic(p(1.0, 0.12), p(0.90, 0.0), p(0.75, 0.0))
        .cubic(p(0.62, 0.0), p(0.5, 0.10), p(0.5, 0.28));
    path.closed()
}

/// A cloud of bumps round an ellipse, scaled to fill the frame.
pub(super) fn cloud(w: f64, h: f64) -> SubPath {
    const BUMPS: usize = 10;
    let ring = |k: usize| {
        let t = (k as f64 + 0.5) * TAU / BUMPS as f64;
        // A slightly uneven ring, so it does not look like a gear.
        let r = 0.80 + 0.05 * ((k * 5 % 3) as f64 - 1.0);
        (r * t.cos(), r * t.sin())
    };
    let mut curves = Vec::new();
    for k in 0..BUMPS {
        let (p0, p1) = (ring(k), ring(k + 1));
        let push = |p: Point| {
            let n = p.0.hypot(p.1).max(1e-9);
            (p.0 + p.0 / n * 0.42, p.1 + p.1 / n * 0.42)
        };
        curves.push((p0, push(p0), push(p1), p1));
    }
    // The bounding box from sampled curve points.
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for &(a, b, c, d) in &curves {
        for i in 0..=8 {
            let t = i as f64 / 8.0;
            let m = 1.0 - t;
            let x =
                m * m * m * a.0 + 3.0 * m * m * t * b.0 + 3.0 * m * t * t * c.0 + t * t * t * d.0;
            let y =
                m * m * m * a.1 + 3.0 * m * m * t * b.1 + 3.0 * m * t * t * c.1 + t * t * t * d.1;
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    let map = |p: Point| ((p.0 - x0) / (x1 - x0) * w, (p.1 - y0) / (y1 - y0) * h);
    let first = map(curves[0].0);
    let mut path = Pb::at(first.0, first.1);
    for &(_, b, c, d) in &curves {
        path.cubic(map(b), map(c), map(d));
    }
    let _ = Cmd::Close;
    path.closed()
}
