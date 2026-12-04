//! Flowchart symbols other than process, decision and terminator.

use std::f64::consts::{FRAC_1_SQRT_2, TAU};

use super::basic::can_paths;
use super::pb::{Pb, ellipse, polygon, polyline, rect};
use super::{Built, Ctx};
use crate::{Point, SubPath};

pub(super) const NAMES: &[&str] = &[
    "flowChartAlternateProcess",
    "flowChartInputOutput",
    "flowChartData",
    "flowChartPredefinedProcess",
    "flowChartInternalStorage",
    "flowChartDocument",
    "flowChartMultidocument",
    "flowChartPreparation",
    "flowChartManualInput",
    "flowChartManualOperation",
    "flowChartConnector",
    "flowChartOffpageConnector",
    "flowChartCard",
    "flowChartPunchedCard",
    "flowChartPunchedTape",
    "flowChartSummingJunction",
    "flowChartOr",
    "flowChartCollate",
    "flowChartSort",
    "flowChartExtract",
    "flowChartMerge",
    "flowChartOfflineStorage",
    "flowChartOnlineStorage",
    "flowChartDelay",
    "flowChartMagneticTape",
    "flowChartMagneticDisk",
    "flowChartMagneticDrum",
    "flowChartDisplay",
];

/// A page with a wavy bottom edge in the rectangle `x0, y0` to `x1, y1`.
fn document(x0: f64, y0: f64, x1: f64, y1: f64) -> SubPath {
    let (w, h) = (x1 - x0, y1 - y0);
    let mut points: Vec<Point> = vec![(x0, y0), (x1, y0)];
    const N: usize = 24;
    for i in 0..=N {
        let u = i as f64 / N as f64;
        points.push((x1 - w * u, y0 + h * (0.82 + 0.18 * (TAU * u).sin())));
    }
    polygon(&points)
}

pub(super) fn build(name: &str, c: &Ctx) -> Option<Built> {
    let (w, h, ss, hc, vc) = (c.w, c.h, c.ss, c.hc, c.vc);
    let k = (1.0 - FRAC_1_SQRT_2) / 2.0;
    let built =
        match name {
            "flowChartAlternateProcess" => {
                let r = ss / 6.0;
                let mut p = Pb::at(r, 0.0);
                p.line(w - r, 0.0)
                    .arc(r, r, -90.0, 90.0)
                    .line(w, h - r)
                    .arc(r, r, 0.0, 90.0)
                    .line(r, h)
                    .arc(r, r, 90.0, 90.0)
                    .line(0.0, r)
                    .arc(r, r, 180.0, 90.0);
                let i = r * 0.292_89;
                Built::new(vec![p.closed()]).with_text(i, i, w - i, h - i)
            }
            "flowChartInputOutput" | "flowChartData" => Built::new(vec![polygon(&[
                (w / 5.0, 0.0),
                (w, 0.0),
                (w * 4.0 / 5.0, h),
                (0.0, h),
            ])])
            .with_text(w / 5.0, 0.0, w * 4.0 / 5.0, h),
            "flowChartPredefinedProcess" => Built::new(vec![
                rect(0.0, 0.0, w, h),
                polyline(&[(w / 8.0, 0.0), (w / 8.0, h)]),
                polyline(&[(w * 7.0 / 8.0, 0.0), (w * 7.0 / 8.0, h)]),
            ])
            .with_text(w / 8.0, 0.0, w * 7.0 / 8.0, h),
            "flowChartInternalStorage" => Built::new(vec![
                rect(0.0, 0.0, w, h),
                polyline(&[(w / 8.0, 0.0), (w / 8.0, h)]),
                polyline(&[(0.0, h / 8.0), (w, h / 8.0)]),
            ])
            .with_text(w / 8.0, h / 8.0, w, h),
            "flowChartDocument" => {
                Built::new(vec![document(0.0, 0.0, w, h)]).with_text(0.0, 0.0, w, h * 0.8)
            }
            "flowChartMultidocument" => Built::new(vec![
                document(w * 0.2, 0.0, w, h * 0.8),
                document(w * 0.1, h * 0.1, w * 0.9, h * 0.9),
                document(0.0, h * 0.2, w * 0.8, h),
            ])
            .with_text(0.0, h * 0.2, w * 0.8, h * 0.8),
            "flowChartPreparation" => Built::new(vec![polygon(&[
                (0.0, vc),
                (w / 5.0, 0.0),
                (w * 4.0 / 5.0, 0.0),
                (w, vc),
                (w * 4.0 / 5.0, h),
                (w / 5.0, h),
            ])])
            .with_text(w / 5.0, 0.0, w * 4.0 / 5.0, h),
            "flowChartManualInput" => {
                Built::new(vec![polygon(&[(0.0, h / 5.0), (w, 0.0), (w, h), (0.0, h)])]).with_text(
                    0.0,
                    h / 5.0,
                    w,
                    h,
                )
            }
            "flowChartManualOperation" => Built::new(vec![polygon(&[
                (0.0, 0.0),
                (w, 0.0),
                (w * 4.0 / 5.0, h),
                (w / 5.0, h),
            ])])
            .with_text(w / 5.0, 0.0, w * 4.0 / 5.0, h),
            "flowChartConnector" => Built::new(vec![ellipse(hc, vc, hc, vc, true)]).with_text(
                w * k,
                h * k,
                w - w * k,
                h - h * k,
            ),
            "flowChartOffpageConnector" => Built::new(vec![polygon(&[
                (0.0, 0.0),
                (w, 0.0),
                (w, h * 0.8),
                (hc, h),
                (0.0, h * 0.8),
            ])])
            .with_text(0.0, 0.0, w, h * 0.8),
            "flowChartCard" | "flowChartPunchedCard" => Built::new(vec![polygon(&[
                (w / 5.0, 0.0),
                (w, 0.0),
                (w, h),
                (0.0, h),
                (0.0, h / 5.0),
            ])])
            .with_text(0.0, h / 5.0, w, h),
            "flowChartPunchedTape" => {
                const N: usize = 24;
                let a = h * 0.1;
                let y = |i: usize| (TAU * i as f64 / N as f64).sin() * a;
                let mut points: Vec<Point> = (0..=N)
                    .map(|i| (w * i as f64 / N as f64, a - y(i)))
                    .collect();
                points.extend(
                    (0..=N)
                        .rev()
                        .map(|i| (w * i as f64 / N as f64, h - a - y(i))),
                );
                Built::new(vec![polygon(&points)]).with_text(0.0, 2.0 * a, w, h - 2.0 * a)
            }
            "flowChartSummingJunction" => {
                let (dx, dy) = (hc * FRAC_1_SQRT_2, vc * FRAC_1_SQRT_2);
                Built::new(vec![
                    ellipse(hc, vc, hc, vc, true),
                    polyline(&[(hc - dx, vc - dy), (hc + dx, vc + dy)]),
                    polyline(&[(hc + dx, vc - dy), (hc - dx, vc + dy)]),
                ])
                .with_text(w * k, h * k, w - w * k, h - h * k)
            }
            "flowChartOr" => Built::new(vec![
                ellipse(hc, vc, hc, vc, true),
                polyline(&[(hc, 0.0), (hc, h)]),
                polyline(&[(0.0, vc), (w, vc)]),
            ])
            .with_text(w * k, h * k, w - w * k, h - h * k),
            "flowChartCollate" => {
                let mut p = Pb::at(0.0, 0.0);
                p.line(w, 0.0)
                    .line(hc, vc)
                    .line(w, h)
                    .line(0.0, h)
                    .line(hc, vc);
                Built::new(vec![p.closed()]).with_text(w / 4.0, h / 4.0 * 0.0, w * 3.0 / 4.0, h)
            }
            "flowChartSort" => Built::new(vec![
                polygon(&[(0.0, vc), (hc, 0.0), (w, vc), (hc, h)]),
                polyline(&[(0.0, vc), (w, vc)]),
            ])
            .with_text(w / 4.0, h / 4.0, w * 3.0 / 4.0, h * 3.0 / 4.0),
            "flowChartExtract" => Built::new(vec![polygon(&[(0.0, h), (hc, 0.0), (w, h)])])
                .with_text(w / 4.0, vc, w * 3.0 / 4.0, h),
            "flowChartMerge" | "flowChartOfflineStorage" => {
                Built::new(vec![polygon(&[(0.0, 0.0), (w, 0.0), (hc, h)])]).with_text(
                    w / 4.0,
                    0.0,
                    w * 3.0 / 4.0,
                    vc,
                )
            }
            "flowChartOnlineStorage" => {
                let mut p = Pb::at(w / 6.0, 0.0);
                p.line(w, 0.0)
                    .arc(w / 6.0, vc, -90.0, -180.0)
                    .line(w / 6.0, h)
                    .arc(w / 6.0, vc, 90.0, 180.0);
                Built::new(vec![p.closed()]).with_text(w / 6.0, 0.0, w * 5.0 / 6.0, h)
            }
            "flowChartDelay" => {
                let mut p = Pb::at(0.0, 0.0);
                p.line(hc, 0.0).arc(hc, vc, -90.0, 180.0).line(0.0, h);
                Built::new(vec![p.closed()]).with_text(0.0, h * k, w - w * k, h - h * k)
            }
            "flowChartMagneticTape" => {
                let (dx, dy) = (hc * FRAC_1_SQRT_2, vc * FRAC_1_SQRT_2);
                let mut p = Pb::at(hc, h);
                p.arc(hc, vc, 90.0, 315.0)
                    .line(w, vc + dy)
                    .line(w, h)
                    .line(hc, h);
                let _ = dx;
                Built::new(vec![p.closed()]).with_text(w * k, h * k, w - w * k, h - h * k)
            }
            "flowChartMagneticDisk" => {
                let y1 = h / 6.0;
                Built::new(can_paths(w, h, y1)).with_text(0.0, 2.0 * y1, w, h - y1)
            }
            "flowChartMagneticDrum" => {
                let x1 = w / 6.0;
                let x2 = w - x1;
                let mut body = Pb::at(x1, 0.0);
                body.line(x2, 0.0)
                    .arc(x1, vc, -90.0, 180.0)
                    .line(x1, h)
                    .arc(x1, vc, 90.0, 180.0);
                let mut end = Pb::at(x2, 0.0);
                end.arc(x1, vc, -90.0, -180.0);
                Built::new(vec![body.closed(), end.stroke_only()]).with_text(x1, 0.0, x2, h)
            }
            "flowChartDisplay" => {
                let x1 = w / 6.0;
                let mut p = Pb::at(0.0, vc);
                p.line(x1, 0.0)
                    .line(w - x1, 0.0)
                    .arc(x1, vc, -90.0, 180.0)
                    .line(x1, h);
                Built::new(vec![p.closed()]).with_text(x1, 0.0, w - x1, h)
            }
            _ => return None,
        };
    Some(built)
}
