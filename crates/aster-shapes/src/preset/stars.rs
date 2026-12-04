//! Stars with 4 to 32 points and the two explosion shapes.

use super::pb::{fit, polygon};
use super::{Built, Ctx};
use crate::Point;

pub(super) const NAMES: &[&str] = &[
    "star4",
    "star6",
    "star7",
    "star8",
    "star10",
    "star12",
    "star16",
    "star24",
    "star32",
    "irregularSeal1",
    "irregularSeal2",
];

pub(super) fn build(name: &str, c: &Ctx) -> Option<Built> {
    let (n, default) = match name {
        "star4" => (4, 12_500.0),
        "star6" => (6, 28_868.0),
        "star7" => (7, 34_601.0),
        "star8" => (8, 37_500.0),
        "star10" => (10, 42_533.0),
        "star12" => (12, 37_500.0),
        "star16" => (16, 37_500.0),
        "star24" => (24, 37_500.0),
        "star32" => (32, 37_500.0),
        "irregularSeal1" => return Some(seal(c, &SEAL1)),
        "irregularSeal2" => return Some(seal(c, &SEAL2)),
        _ => return None,
    };
    let ratio = c.a("adj", default, 0.0, 50_000.0) / 50_000.0;
    let mut points: Vec<Point> = Vec::with_capacity(2 * n + 1);
    for i in 0..2 * n {
        let t = (-90.0 + 180.0 * i as f64 / n as f64).to_radians();
        let k = if i % 2 == 0 { 1.0 } else { ratio };
        points.push((k * t.cos(), k * t.sin()));
    }
    // The centre goes along, to say where it lands in the frame.
    points.push((0.0, 0.0));
    let fitted = fit(&points, c.w, c.h);
    let centre = fitted[2 * n];
    let ring = &fitted[..2 * n];
    let (rx, ry) = (
        c.w / 2.0 * ratio * std::f64::consts::FRAC_1_SQRT_2,
        c.h / 2.0 * ratio * std::f64::consts::FRAC_1_SQRT_2,
    );
    Some(Built::new(vec![polygon(ring)]).with_text(
        centre.0 - rx,
        centre.1 - ry,
        centre.0 + rx,
        centre.1 + ry,
    ))
}

/// Radii of the corners of an explosion, as fractions of the frame,
/// going round from the top.
const SEAL1: [f64; 24] = [
    1.0, 0.55, 0.9, 0.5, 1.0, 0.6, 0.95, 0.5, 0.85, 0.55, 1.0, 0.5, 0.9, 0.6, 1.0, 0.55, 0.85, 0.5,
    0.95, 0.6, 1.0, 0.5, 0.9, 0.55,
];
const SEAL2: [f64; 20] = [
    1.0, 0.62, 0.8, 0.5, 1.0, 0.58, 0.9, 0.52, 0.95, 0.6, 1.0, 0.5, 0.85, 0.6, 0.95, 0.55, 1.0,
    0.5, 0.9, 0.6,
];

fn seal(c: &Ctx, radii: &[f64]) -> Built {
    let n = radii.len();
    let points: Vec<Point> = radii
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let t = (-90.0 + 360.0 * i as f64 / n as f64).to_radians();
            (r * t.cos(), r * t.sin())
        })
        .collect();
    let fitted = fit(&points, c.w, c.h);
    Built::new(vec![polygon(&fitted)]).with_text(c.w * 0.2, c.h * 0.2, c.w * 0.8, c.h * 0.8)
}
