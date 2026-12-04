//! The signs of mathematics: plus, minus, multiply, divide, equal and not
//! equal.

use super::pb::{ellipse, polygon, rect};
use super::{Built, Ctx};
use crate::Point;

pub(super) const NAMES: &[&str] = &[
    "mathPlus",
    "mathMinus",
    "mathMultiply",
    "mathDivide",
    "mathEqual",
    "mathNotEqual",
];

/// The half length of a sign's arms as a fraction of the half frame.
const REACH: f64 = 73_490.0 / 100_000.0;

/// A plus with arms of half length `lx` and `ly` and half thickness `t`.
fn plus(hc: f64, vc: f64, lx: f64, ly: f64, t: f64) -> Vec<Point> {
    vec![
        (hc - lx, vc - t),
        (hc - t, vc - t),
        (hc - t, vc - ly),
        (hc + t, vc - ly),
        (hc + t, vc - t),
        (hc + lx, vc - t),
        (hc + lx, vc + t),
        (hc + t, vc + t),
        (hc + t, vc + ly),
        (hc - t, vc + ly),
        (hc - t, vc + t),
        (hc - lx, vc + t),
    ]
}

pub(super) fn build(name: &str, c: &Ctx) -> Option<Built> {
    let (w, h, ss, hc, vc) = (c.w, c.h, c.ss, c.hc, c.vc);
    let (lx, ly) = (hc * REACH, vc * REACH);
    let built = match name {
        "mathPlus" => {
            let t = (ss * c.f("adj1", 23_520.0, 0.0, 73_490.0) / 2.0)
                .min(lx)
                .min(ly);
            Built::new(vec![polygon(&plus(hc, vc, lx, ly, t))])
        }
        "mathMinus" => {
            let t = h * c.f("adj1", 23_520.0, 0.0, 100_000.0) / 2.0;
            Built::new(vec![rect(hc - lx, vc - t, hc + lx, vc + t)])
        }
        "mathMultiply" => {
            let tau = (c.a("adj1", 23_520.0, 0.0, 51_965.0) / 73_490.0).min(0.98);
            let (kx, ky) = (hc * REACH / (1.0 + tau), vc * REACH / (1.0 + tau));
            let pts: Vec<Point> = plus(0.0, 0.0, 1.0, 1.0, tau)
                .into_iter()
                .map(|(u, v)| (hc + (u - v) * kx, vc + (u + v) * ky))
                .collect();
            Built::new(vec![polygon(&pts)])
        }
        "mathDivide" => {
            let t = h * c.f("adj1", 23_520.0, 1_000.0, 36_745.0) / 2.0;
            let gap = ss * c.f("adj2", 5_880.0, 0.0, 50_000.0);
            let r = (ss * c.f("adj3", 11_760.0, 0.0, 50_000.0)).min(vc / 3.0);
            let d = t + gap + r;
            Built::new(vec![
                rect(hc - lx, vc - t, hc + lx, vc + t),
                ellipse(hc, vc - d, r, r, true),
                ellipse(hc, vc + d, r, r, true),
            ])
        }
        "mathEqual" => {
            let thick = h * c.f("adj1", 23_520.0, 0.0, 36_745.0);
            let gap = h * c.f("adj2", 11_760.0, 0.0, 100_000.0);
            let gap = gap.min((h * REACH - 2.0 * thick).max(0.0));
            Built::new(vec![
                rect(hc - lx, vc - gap / 2.0 - thick, hc + lx, vc - gap / 2.0),
                rect(hc - lx, vc + gap / 2.0, hc + lx, vc + gap / 2.0 + thick),
            ])
        }
        "mathNotEqual" => {
            let thick = h * c.f("adj1", 23_520.0, 0.0, 50_000.0);
            let gap = h * c.f("adj3", 11_760.0, 0.0, 100_000.0);
            let gap = gap.min((h * REACH - 2.0 * thick).max(0.0));
            let angle =
                (c.a("adj2", 6_600_000.0, 4_200_000.0, 6_600_000.0) / 60_000.0).to_radians();
            let (dx, dy) = (angle.cos(), angle.sin());
            // The slash runs the height of the frame; its width is a bar's.
            let half = if dy.abs() > 1e-6 { vc / dy.abs() } else { vc };
            let (nx, ny) = (-dy * thick / 2.0, dx * thick / 2.0);
            let (ax, ay) = (dx * half, dy * half);
            Built::new(vec![
                rect(hc - lx, vc - gap / 2.0 - thick, hc + lx, vc - gap / 2.0),
                rect(hc - lx, vc + gap / 2.0, hc + lx, vc + gap / 2.0 + thick),
                polygon(&[
                    (hc - ax - nx, vc - ay - ny),
                    (hc - ax + nx, vc - ay + ny),
                    (hc + ax + nx, vc + ay + ny),
                    (hc + ax - nx, vc + ay - ny),
                ]),
            ])
        }
        _ => return None,
    };
    let _ = w;
    Some(built)
}
