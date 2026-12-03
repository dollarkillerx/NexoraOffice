//! Text along the outline of a floating drawing (tight and through wraps).
//!
//! The outline (`wp:wrapPolygon`) is cut into horizontal slabs between the
//! heights of its points; each slab keeps clear the stretch the polygon
//! covers anywhere in it, plus the drawing's distance from text. The slabs
//! are ordinary rectangular obstacles, so a line sees the widest stretch
//! the outline covers over its own height.
//!
//! A through wrap (`wp:wrapThrough`, [`WrapPolygon::is_through`]) keeps clear
//! only what the outline covers: in each slab the edges that cross it are
//! taken in pairs from left to right (even-odd), so a slab has any number of
//! obstacles and a notch or a hole in the outline is free for text, in a
//! line of several stretches like text around a picture in the middle of a
//! line. A tight wrap keeps clear the whole stretch between the outermost
//! edges.

use aster_writer::{Float, Wrap, WrapPolygon, WrapText};

use crate::display::Rect;
use crate::shape::emu_pt;

/// The polygon is in this many units per side of the drawing.
const UNITS: f32 = 21_600.0;
/// A slab is at least this high, points.
const MIN_STEP: f32 = 3.0;
/// An outline is cut into this many slabs at most (beside those its points
/// make).
const MAX_STEPS: f32 = 64.0;

/// What text keeps clear of for one floating drawing.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Clearance {
    /// The drawing's rectangle with its distance from text added.
    pub rect: Rect,
    pub wrap: Wrap,
    pub side: WrapText,
    /// The outline of a tight wrap, if the drawing has one.
    pub outline: Option<Outline>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Outline {
    /// The drawing's own rectangle (what the polygon is relative to).
    pub frame: Rect,
    pub polygon: WrapPolygon,
    /// Left, top, right, bottom, points.
    pub distance: [f32; 4],
}

impl Clearance {
    /// What text keeps clear of for `float` drawn at `rect`; `None` when
    /// text runs over it.
    pub fn new(rect: Rect, float: &Float) -> Option<Self> {
        if float.wrap == Wrap::None {
            return None;
        }
        let [dl, dt, dr, db] = float.distance.map(emu_pt);
        let outline = match (float.wrap, float.polygon) {
            (Wrap::Tight, Some(polygon)) => Some(Outline {
                frame: rect,
                polygon,
                distance: [dl, dt, dr, db],
            }),
            _ => None,
        };
        Some(Self {
            rect: Rect::new(rect.x0 - dl, rect.y0 - dt, rect.x1 + dr, rect.y1 + db),
            wrap: float.wrap,
            side: float.wrap_text,
            outline,
        })
    }
}

impl Outline {
    /// The rectangles that cover the outline, top to bottom. Empty when it
    /// covers no area (the whole rectangle is kept clear then).
    pub fn slabs(&self) -> Vec<Rect> {
        let pts: Vec<(f32, f32)> = self
            .polygon
            .points()
            .iter()
            .map(|&(x, y)| (f32::from(x) / UNITS, f32::from(y) / UNITS))
            .collect();
        let f = self.frame;
        let mut ys: Vec<f32> = pts.iter().map(|p| p.1).collect();
        ys.sort_by(f32::total_cmp);
        ys.dedup_by(|a, b| (*a - *b).abs() * f.height() < 0.05);
        let [dl, dt, dr, db] = self.distance;
        let mut out: Vec<Rect> = Vec::new();
        // Between two heights of points the edges slope: cut that stretch
        // into steps (about three points high, at most 64 for the whole
        // outline) so a slab does not cover much more than the outline.
        let step = (f.height() / MAX_STEPS).max(MIN_STEP);
        let mut cuts: Vec<f32> = Vec::new();
        for pair in ys.windows(2) {
            let n = ((pair[1] - pair[0]) * f.height() / step).ceil().max(1.0) as usize;
            for k in 0..n {
                cuts.push(pair[0] + (pair[1] - pair[0]) * k as f32 / n as f32);
            }
        }
        if let Some(&last) = ys.last() {
            cuts.push(last);
        }
        let through = self.polygon.is_through();
        // The slabs of the band before (indexes into `out`).
        let mut before: Vec<usize> = Vec::new();
        for pair in cuts.windows(2) {
            let (ya, yb) = (pair[0], pair[1]);
            // The edges that cross the band, each with where it is in the
            // middle of it and the stretch of x it covers over the band.
            let mut edges: Vec<(f32, f32, f32)> = Vec::new();
            for i in 0..pts.len() {
                let (p, q) = (pts[i], pts[(i + 1) % pts.len()]);
                if (p.1 - q.1).abs() < 1e-6 {
                    continue;
                }
                let (lo, hi) = if p.1 < q.1 { (p, q) } else { (q, p) };
                if hi.1 <= ya || lo.1 >= yb {
                    continue;
                }
                let at = |y: f32| lo.0 + (hi.0 - lo.0) * (y - lo.1) / (hi.1 - lo.1);
                let (xa, xb) = (at(ya.max(lo.1)), at(yb.min(hi.1)));
                edges.push(((xa + xb) / 2.0, xa.min(xb), xa.max(xb)));
            }
            if edges.is_empty() {
                continue;
            }
            // A tight wrap keeps clear everything between the outermost
            // edges. A through wrap keeps clear what the outline covers
            // (even-odd: the edges in pairs, left to right) and lets text
            // into the places between the pairs.
            let mut spans: Vec<(f32, f32)> =
                if through && edges.len() >= 4 && edges.len().is_multiple_of(2) {
                    edges.sort_by(|a, b| a.0.total_cmp(&b.0));
                    edges.chunks(2).map(|pair| (pair[0].1, pair[1].2)).collect()
                } else {
                    let a = edges.iter().map(|e| e.1).fold(f32::INFINITY, f32::min);
                    let b = edges.iter().map(|e| e.2).fold(f32::NEG_INFINITY, f32::max);
                    vec![(a, b)]
                };
            spans.iter_mut().for_each(|(a, b)| {
                *a = f.x0 + *a * f.width() - dl;
                *b = f.x0 + *b * f.width() + dr;
            });
            // Spans that the distances make touch are one.
            spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut merged: Vec<(f32, f32)> = Vec::with_capacity(spans.len());
            for span in spans {
                match merged.last_mut() {
                    Some(last) if span.0 <= last.1 => last.1 = last.1.max(span.1),
                    _ => merged.push(span),
                }
            }
            let mut now: Vec<usize> = Vec::with_capacity(merged.len());
            for (x0, x1) in merged {
                let rect = Rect::new(
                    x0,
                    f.y0 + ya * f.height() - dt,
                    x1,
                    f.y0 + yb * f.height() + db,
                );
                // The same stretch as in the band above goes on down.
                let above = before.iter().copied().find(|&i| {
                    let last = &out[i];
                    (last.x0 - rect.x0).abs() < 0.05
                        && (last.x1 - rect.x1).abs() < 0.05
                        && rect.y0 <= last.y1 + 0.05
                });
                match above {
                    Some(i) => {
                        out[i].y1 = rect.y1;
                        now.push(i);
                    }
                    None => {
                        out.push(rect);
                        now.push(out.len() - 1);
                    }
                }
            }
            before = now;
        }
        out
    }
}
