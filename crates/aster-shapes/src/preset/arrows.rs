//! Block arrows besides the four straight ones and the left-right one:
//! up-down, bent, U-turn, corner, four-way and three-way arrows, the
//! pentagon and chevron arrows, the notched and striped ones, and the arrow
//! callouts.

use super::pb::{Pb, orient, polygon, rect};
use super::{Built, Ctx};
use crate::Point;

pub(super) const NAMES: &[&str] = &[
    "upDownArrow",
    "bentArrow",
    "uturnArrow",
    "bentUpArrow",
    "leftUpArrow",
    "leftRightUpArrow",
    "quadArrow",
    "chevron",
    "homePlate",
    "notchedRightArrow",
    "stripedRightArrow",
    "rightArrowCallout",
    "leftArrowCallout",
    "upArrowCallout",
    "downArrowCallout",
    "leftRightArrowCallout",
    "upDownArrowCallout",
];

pub(super) fn build(name: &str, c: &Ctx) -> Option<Built> {
    let (w, h, ss, hc, vc) = (c.w, c.h, c.ss, c.hc, c.vc);
    let built = match name {
        "upDownArrow" => {
            let a1 = c.f("adj1", 50_000.0, 0.0, 100_000.0);
            let y2 = ss * c.f("adj2", 50_000.0, 0.0, c.half_of(h));
            let (x1, x2) = (hc - w * a1 / 2.0, hc + w * a1 / 2.0);
            let y3 = h - y2;
            Built::new(vec![polygon(&[
                (hc, 0.0),
                (w, y2),
                (x2, y2),
                (x2, y3),
                (w, y3),
                (hc, h),
                (0.0, y3),
                (x1, y3),
                (x1, y2),
                (0.0, y2),
            ])])
            .with_text(x1, y2, x2, y3)
        }
        "bentArrow" => {
            let ah = ss * c.f("adj2", 25_000.0, 0.0, 50_000.0);
            let th = (ss * c.f("adj1", 25_000.0, 0.0, 50_000.0)).min(2.0 * ah);
            let hl = (ss * c.f("adj3", 25_000.0, 0.0, c.whole_of(w))).min((w - th).max(0.0));
            let xh = (w - hl).max(th);
            let yt = ah - th / 2.0;
            let yb = yt + th;
            let bd = (ss * c.f("adj4", 43_750.0, 0.0, 100_000.0))
                .min(xh)
                .min((h - yt).max(0.0));
            let ri = (bd - th).max(0.0);
            let mut p = Pb::at(0.0, h);
            p.line(0.0, yt + bd)
                .arc(bd, bd, 180.0, 90.0)
                .line(xh, yt)
                .line(xh, 0.0)
                .line(w, ah)
                .line(xh, 2.0 * ah)
                .line(xh, yb)
                .line(th + ri, yb)
                .arc(ri, ri, 270.0, -90.0)
                .line(th, h);
            Built::new(vec![p.closed()])
        }
        "uturnArrow" => {
            let ah = ss * c.f("adj2", 25_000.0, 0.0, 50_000.0);
            let th = (ss * c.f("adj1", 25_000.0, 0.0, 50_000.0))
                .min(2.0 * ah)
                .min(w / 3.0);
            let hl = ss * c.f("adj3", 25_000.0, 0.0, c.whole_of(h));
            let xc = (w - ah).max(th);
            let (xo, xi) = (xc + th / 2.0, xc - th / 2.0);
            let bd = (ss * c.f("adj4", 43_750.0, 0.0, 100_000.0))
                .min(xo / 2.0)
                .min(h / 2.0);
            let ri = (bd - th).max(0.0);
            let ytip = h * c.f("adj5", 75_000.0, 0.0, 100_000.0);
            let yh = (ytip - hl).max(th + ri).min(ytip.max(th + ri));
            let mut p = Pb::at(0.0, h);
            p.line(0.0, bd)
                .arc(bd, bd, 180.0, 90.0)
                .line(xo - bd, 0.0)
                .arc(bd, bd, 270.0, 90.0)
                .line(xo, yh)
                .line((xc + ah).min(w), yh)
                .line(xc, ytip.max(yh))
                .line((xc - ah).max(0.0), yh)
                .line(xi, yh)
                .line(xi, th + ri)
                .arc(ri, ri, 0.0, -90.0)
                .line(th + ri, th)
                .arc(ri, ri, 270.0, -90.0)
                .line(th, h);
            Built::new(vec![p.closed()])
        }
        "bentUpArrow" => {
            let ah = ss * c.f("adj2", 25_000.0, 0.0, 50_000.0);
            let th = (ss * c.f("adj1", 25_000.0, 0.0, 50_000.0)).min(2.0 * ah);
            let hl = (ss * c.f("adj3", 25_000.0, 0.0, c.whole_of(h))).min((h - th).max(0.0));
            let xc = (w - ah).max(th / 2.0);
            let (x0, x1) = (xc - th / 2.0, xc + th / 2.0);
            Built::new(vec![polygon(&[
                (0.0, h - th),
                (x0, h - th),
                (x0, hl),
                (xc - ah, hl),
                (xc, 0.0),
                (xc + ah, hl),
                (x1, hl),
                (x1, h),
                (0.0, h),
            ])])
        }
        "leftUpArrow" => {
            let ah = ss * c.f("adj2", 25_000.0, 0.0, 50_000.0);
            let th = (ss * c.f("adj1", 25_000.0, 0.0, 50_000.0)).min(2.0 * ah);
            let hl = (ss * c.f("adj3", 25_000.0, 0.0, 50_000.0)).min(w.min(h) - th);
            let hl = hl.max(0.0);
            let (xc, yc) = (w - ah, h - ah);
            let (xl, xr) = (xc - th / 2.0, xc + th / 2.0);
            let (yt, yb) = (yc - th / 2.0, yc + th / 2.0);
            Built::new(vec![polygon(&[
                (xc, 0.0),
                (w, hl),
                (xr, hl),
                (xr, yb),
                (hl, yb),
                (hl, h),
                (0.0, yc),
                (hl, h - 2.0 * ah),
                (hl, yt),
                (xl, yt),
                (xl, hl),
                (xc - ah, hl),
            ])])
        }
        "leftRightUpArrow" => {
            let ah = ss * c.f("adj2", 25_000.0, 0.0, 50_000.0);
            let th = (ss * c.f("adj1", 25_000.0, 0.0, 50_000.0)).min(2.0 * ah);
            let hl = (ss * c.f("adj3", 25_000.0, 0.0, 50_000.0)).min(hc.min(h) - th / 2.0);
            let hl = hl.max(0.0);
            let yc = h - ah;
            Built::new(vec![polygon(&[
                (hc, 0.0),
                (hc + ah, hl),
                (hc + th / 2.0, hl),
                (hc + th / 2.0, yc - th / 2.0),
                (w - hl, yc - th / 2.0),
                (w - hl, yc - ah),
                (w, yc),
                (w - hl, h),
                (w - hl, yc + th / 2.0),
                (hl, yc + th / 2.0),
                (hl, h),
                (0.0, yc),
                (hl, yc - ah),
                (hl, yc - th / 2.0),
                (hc - th / 2.0, yc - th / 2.0),
                (hc - th / 2.0, hl),
                (hc - ah, hl),
            ])])
        }
        "quadArrow" => {
            let ah = (ss * c.f("adj2", 22_500.0, 0.0, 50_000.0)).min(hc.min(vc));
            let th = (ss * c.f("adj1", 22_500.0, 0.0, 50_000.0)).min(2.0 * ah);
            let hl = (ss * c.f("adj3", 22_500.0, 0.0, 50_000.0))
                .min(hc.min(vc) - th / 2.0)
                .max(0.0);
            let t = th / 2.0;
            Built::new(vec![polygon(&[
                (hc, 0.0),
                (hc + ah, hl),
                (hc + t, hl),
                (hc + t, vc - t),
                (w - hl, vc - t),
                (w - hl, vc - ah),
                (w, vc),
                (w - hl, vc + ah),
                (w - hl, vc + t),
                (hc + t, vc + t),
                (hc + t, h - hl),
                (hc + ah, h - hl),
                (hc, h),
                (hc - ah, h - hl),
                (hc - t, h - hl),
                (hc - t, vc + t),
                (hl, vc + t),
                (hl, vc + ah),
                (0.0, vc),
                (hl, vc - ah),
                (hl, vc - t),
                (hc - t, vc - t),
                (hc - t, hl),
                (hc - ah, hl),
            ])])
        }
        "chevron" => {
            let x1 = ss * c.f("adj", 50_000.0, 0.0, c.whole_of(w));
            let x2 = w - x1;
            Built::new(vec![polygon(&[
                (0.0, 0.0),
                (x2, 0.0),
                (w, vc),
                (x2, h),
                (0.0, h),
                (x1, vc),
            ])])
            .with_text(x1.min(x2), 0.0, x2.max(x1), h)
        }
        "homePlate" => {
            let x1 = (w - ss * c.f("adj", 50_000.0, 0.0, c.whole_of(w))).max(0.0);
            Built::new(vec![polygon(&[
                (0.0, 0.0),
                (x1, 0.0),
                (w, vc),
                (x1, h),
                (0.0, h),
            ])])
            .with_text(0.0, 0.0, (x1 + w) / 2.0, h)
        }
        "notchedRightArrow" => {
            let dy = h * c.f("adj1", 50_000.0, 0.0, 100_000.0) / 2.0;
            let x2 = (w - ss * c.f("adj2", 50_000.0, 0.0, c.whole_of(w))).max(0.0);
            let (y1, y2) = (vc - dy, vc + dy);
            let nx = dy.min(x2);
            Built::new(vec![polygon(&[
                (0.0, y1),
                (x2, y1),
                (x2, 0.0),
                (w, vc),
                (x2, h),
                (x2, y2),
                (0.0, y2),
                (nx, vc),
            ])])
            .with_text(nx, y1, x2.max(nx), y2)
        }
        "stripedRightArrow" => {
            let dy = h * c.f("adj1", 50_000.0, 0.0, 100_000.0) / 2.0;
            let x4 = w * 5.0 / 32.0;
            let x5 = (w - ss * c.f("adj2", 50_000.0, 0.0, 84_375.0 * w / ss.max(1e-9))).max(x4);
            let (y1, y2) = (vc - dy, vc + dy);
            let s = w / 32.0;
            Built::new(vec![
                rect(s, y1, 2.0 * s, y2),
                rect(3.0 * s, y1, 4.0 * s, y2),
                polygon(&[
                    (x4, y1),
                    (x5, y1),
                    (x5, 0.0),
                    (w, vc),
                    (x5, h),
                    (x5, y2),
                    (x4, y2),
                ]),
            ])
            .with_text(x4, y1, x5.max(x4), y2)
        }
        "rightArrowCallout" | "leftArrowCallout" | "upArrowCallout" | "downArrowCallout" => {
            let (cw, ch) = match name {
                "rightArrowCallout" | "leftArrowCallout" => (w, h),
                _ => (h, w),
            };
            let (poly, bx) = arrow_callout(c, cw, ch);
            let kind = match name {
                "rightArrowCallout" => 0,
                "leftArrowCallout" => 1,
                "downArrowCallout" => 2,
                _ => 3,
            };
            let text = orient(vec![rect(0.0, 0.0, bx, ch)], kind, w, h);
            let rect_pts = bounds(&text);
            let built = Built::new(orient(vec![poly], kind, w, h));
            built.with_text(rect_pts[0], rect_pts[1], rect_pts[2], rect_pts[3])
        }
        "leftRightArrowCallout" | "upDownArrowCallout" => {
            let (cw, ch) = if name == "leftRightArrowCallout" {
                (w, h)
            } else {
                (h, w)
            };
            let poly = double_callout(c, cw, ch);
            let kind = if name == "leftRightArrowCallout" {
                0
            } else {
                2
            };
            Built::new(orient(vec![poly], kind, w, h))
        }
        _ => return None,
    };
    Some(built)
}

/// The bounding box of the first path: left, top, right, bottom.
fn bounds(paths: &[crate::SubPath]) -> [f64; 4] {
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for cmd in paths.iter().flat_map(|p| &p.cmds) {
        if let Some((x, y)) = cmd.end() {
            b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        }
    }
    b
}

/// A right-pointing arrow callout in a frame `w` by `h`: its outline, and
/// how wide the box is.
fn arrow_callout(c: &Ctx, w: f64, h: f64) -> (crate::SubPath, f64) {
    let ss = c.ss;
    let vc = h / 2.0;
    let dy1 = (ss * c.f("adj2", 25_000.0, 0.0, 50_000.0)).min(vc);
    let dy2 = (ss * c.f("adj1", 25_000.0, 0.0, 100_000.0) / 2.0).min(dy1);
    let hl = ss * c.f("adj3", 25_000.0, 0.0, 100_000.0 * w / ss.max(1e-9));
    let xh = (w - hl).max(0.0);
    let bx = (w * c.f("adj4", 64_977.0, 0.0, 100_000.0)).min(xh);
    let pts: [Point; 11] = [
        (0.0, 0.0),
        (bx, 0.0),
        (bx, vc - dy2),
        (xh, vc - dy2),
        (xh, vc - dy1),
        (w, vc),
        (xh, vc + dy1),
        (xh, vc + dy2),
        (bx, vc + dy2),
        (bx, h),
        (0.0, h),
    ];
    (polygon(&pts), bx)
}

/// A callout with an arrow on each side of a box in the middle.
fn double_callout(c: &Ctx, w: f64, h: f64) -> crate::SubPath {
    let ss = c.ss;
    let vc = h / 2.0;
    let dy1 = (ss * c.f("adj2", 25_000.0, 0.0, 50_000.0)).min(vc);
    let dy2 = (ss * c.f("adj1", 25_000.0, 0.0, 100_000.0) / 2.0).min(dy1);
    let hl = (ss * c.f("adj3", 25_000.0, 0.0, 100_000.0)).min(w / 2.0);
    let half = (w * c.f("adj4", 48_123.0, 0.0, 100_000.0) / 2.0)
        .min(w / 2.0 - hl)
        .max(0.0);
    let (b0, b1) = (w / 2.0 - half, w / 2.0 + half);
    polygon(&[
        (0.0, vc),
        (hl, vc - dy1),
        (hl, vc - dy2),
        (b0, vc - dy2),
        (b0, 0.0),
        (b1, 0.0),
        (b1, vc - dy2),
        (w - hl, vc - dy2),
        (w - hl, vc - dy1),
        (w, vc),
        (w - hl, vc + dy1),
        (w - hl, vc + dy2),
        (b1, vc + dy2),
        (b1, h),
        (b0, h),
        (b0, vc + dy2),
        (hl, vc + dy2),
        (hl, vc + dy1),
    ])
}
