//! The shapes of the transition filters of an animation effect (`wipe`,
//! `blinds`, `box`, `circle` ...): which part of a shape's frame is shown
//! when a share of the effect has run.
//!
//! Everything is in the coordinates of the shape's own frame; the show
//! pushes the path as a clip while the shape is drawn.

use std::f64::consts::PI;

use aster_slides::behave::{Corner, Filter, Orient, Side};
use vello_cpu::kurbo::{BezPath, Rect, Shape as _};

/// What shows of a shape at a share of an effect.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Reveal {
    /// All of it (or only its opacity changes).
    All,
    /// The part inside this path.
    Clip(BezPath),
    /// All of it, moved by this much and cut to the frame (`slide`).
    Slide((f64, f64)),
}

/// The visible part of `frame` when `share` (0 to 1) of the filter has run
/// in the direction of coming in; an exit asks with the share it has left.
pub(super) fn reveal(filter: Filter, frame: Rect, share: f64) -> Reveal {
    let p = share.clamp(0.0, 1.0);
    if p >= 1.0 {
        return Reveal::All;
    }
    let (w, h) = (frame.width(), frame.height());
    if w <= 0.0 || h <= 0.0 {
        return Reveal::All;
    }
    let (cx, cy) = (frame.center().x, frame.center().y);
    // From the middle to a corner, and a little more.
    let reach = (w * w + h * h).sqrt() / 2.0 + 1.0;
    match filter {
        Filter::Fade | Filter::Other => Reveal::All,
        Filter::Wipe(side) => Reveal::Clip(rects(&[wipe_rect(side, frame, p)])),
        Filter::Slide(side) => {
            let rest = 1.0 - p;
            Reveal::Slide(match side {
                Side::Top => (0.0, -rest * h),
                Side::Bottom => (0.0, rest * h),
                Side::Left => (-rest * w, 0.0),
                Side::Right => (rest * w, 0.0),
            })
        }
        Filter::Blinds(orient) => {
            const BARS: usize = 6;
            let bars: Vec<Rect> = (0..BARS)
                .map(|i| {
                    let k = i as f64 / BARS as f64;
                    let next = (i + 1) as f64 / BARS as f64;
                    match orient {
                        Orient::Horizontal => {
                            let (a, b) = (frame.y0 + k * h, frame.y0 + next * h);
                            Rect::new(frame.x0, a, frame.x1, a + (b - a) * p)
                        }
                        Orient::Vertical => {
                            let (a, b) = (frame.x0 + k * w, frame.x0 + next * w);
                            Rect::new(a, frame.y0, a + (b - a) * p, frame.y1)
                        }
                    }
                })
                .collect();
            Reveal::Clip(rects(&bars))
        }
        Filter::Box(inward) => {
            let hole = if inward { 1.0 - p } else { p };
            let (hw, hh) = (w * hole / 2.0, h * hole / 2.0);
            if inward {
                Reveal::Clip(rects(&[
                    Rect::new(frame.x0, frame.y0, frame.x1, cy - hh),
                    Rect::new(frame.x0, cy + hh, frame.x1, frame.y1),
                    Rect::new(frame.x0, cy - hh, cx - hw, cy + hh),
                    Rect::new(cx + hw, cy - hh, frame.x1, cy + hh),
                ]))
            } else {
                Reveal::Clip(rects(&[Rect::new(cx - hw, cy - hh, cx + hw, cy + hh)]))
            }
        }
        Filter::Checkerboard(orient) => {
            const COLS: usize = 8;
            const ROWS: usize = 6;
            let (cw, ch) = (w / COLS as f64, h / ROWS as f64);
            let mut cells = Vec::with_capacity(COLS * ROWS);
            for row in 0..ROWS {
                for col in 0..COLS {
                    // Half the squares grow first, then the others.
                    let phase = ((row + col) % 2) as f64;
                    let grown = (p * 2.0 - phase).clamp(0.0, 1.0);
                    if grown <= 0.0 {
                        continue;
                    }
                    let (x, y) = (frame.x0 + col as f64 * cw, frame.y0 + row as f64 * ch);
                    cells.push(match orient {
                        Orient::Horizontal => Rect::new(x, y, x + cw * grown, y + ch),
                        Orient::Vertical => Rect::new(x, y, x + cw, y + ch * grown),
                    });
                }
            }
            Reveal::Clip(rects(&cells))
        }
        Filter::Circle(inward) => {
            if inward {
                let mut path = rects(&[frame]);
                add_polygon(&mut path, &circle((cx, cy), reach * (1.0 - p)), true);
                Reveal::Clip(path)
            } else {
                let mut path = BezPath::new();
                add_polygon(&mut path, &circle((cx, cy), reach * p), false);
                Reveal::Clip(path)
            }
        }
        Filter::Diamond(inward) => {
            let diamond = |share: f64| {
                let (rx, ry) = (w * share, h * share);
                vec![(cx, cy - ry), (cx + rx, cy), (cx, cy + ry), (cx - rx, cy)]
            };
            if inward {
                let mut path = rects(&[frame]);
                add_polygon(&mut path, &diamond(1.0 - p), true);
                Reveal::Clip(path)
            } else {
                let mut path = BezPath::new();
                add_polygon(&mut path, &diamond(p), false);
                Reveal::Clip(path)
            }
        }
        Filter::Dissolve => {
            const CELLS: usize = 16;
            let (cw, ch) = (w / CELLS as f64, h / CELLS as f64);
            let mut cells = Vec::new();
            for row in 0..CELLS {
                for col in 0..CELLS {
                    if hash01(row * CELLS + col) < p {
                        let (x, y) = (frame.x0 + col as f64 * cw, frame.y0 + row as f64 * ch);
                        cells.push(Rect::new(x, y, x + cw + 0.5, y + ch + 0.5));
                    }
                }
            }
            Reveal::Clip(rects(&cells))
        }
        Filter::Plus(outward) => {
            if outward {
                let (hw, hh) = (w * p / 2.0, h * p / 2.0);
                Reveal::Clip(rects(&[
                    Rect::new(frame.x0, cy - hh, frame.x1, cy + hh),
                    Rect::new(cx - hw, frame.y0, cx + hw, frame.y1),
                ]))
            } else {
                let (qw, qh) = (w * p / 2.0, h * p / 2.0);
                Reveal::Clip(rects(&[
                    Rect::new(frame.x0, frame.y0, frame.x0 + qw, frame.y0 + qh),
                    Rect::new(frame.x1 - qw, frame.y0, frame.x1, frame.y0 + qh),
                    Rect::new(frame.x0, frame.y1 - qh, frame.x0 + qw, frame.y1),
                    Rect::new(frame.x1 - qw, frame.y1 - qh, frame.x1, frame.y1),
                ]))
            }
        }
        Filter::RandomBar(orient) => {
            const BARS: usize = 16;
            // Bars come in the order of their hash.
            let mut order: Vec<usize> = (0..BARS).collect();
            order.sort_by(|a, b| hash01(*a + 7).total_cmp(&hash01(*b + 7)));
            let shown = (p * BARS as f64).floor() as usize;
            let bars: Vec<Rect> = order
                .iter()
                .take(shown)
                .map(|&i| match orient {
                    Orient::Horizontal => {
                        let (a, b) = (
                            frame.y0 + i as f64 * h / BARS as f64,
                            frame.y0 + (i + 1) as f64 * h / BARS as f64,
                        );
                        Rect::new(frame.x0, a, frame.x1, b + 0.5)
                    }
                    Orient::Vertical => {
                        let (a, b) = (
                            frame.x0 + i as f64 * w / BARS as f64,
                            frame.x0 + (i + 1) as f64 * w / BARS as f64,
                        );
                        Rect::new(a, frame.y0, b + 0.5, frame.y1)
                    }
                })
                .collect();
            Reveal::Clip(rects(&bars))
        }
        Filter::Strips(corner) => {
            // Where the diagonal strips start, and which way they go.
            let (sx, sy, ux, uy) = match corner {
                Corner::LeftDown => (frame.x1, frame.y0, -1.0, 1.0),
                Corner::LeftUp => (frame.x1, frame.y1, -1.0, -1.0),
                Corner::RightDown => (frame.x0, frame.y0, 1.0, 1.0),
                Corner::RightUp => (frame.x0, frame.y1, 1.0, -1.0),
            };
            let at = |u: f64, v: f64| (sx + ux * u * w, sy + uy * v * h);
            let q = p * 2.0;
            let points = if q <= 1.0 {
                vec![at(0.0, 0.0), at(q, 0.0), at(0.0, q)]
            } else {
                vec![
                    at(0.0, 0.0),
                    at(1.0, 0.0),
                    at(1.0, q - 1.0),
                    at(q - 1.0, 1.0),
                    at(0.0, 1.0),
                ]
            };
            let mut path = BezPath::new();
            add_polygon(&mut path, &points, false);
            Reveal::Clip(path)
        }
        Filter::Wedge => {
            let mut path = BezPath::new();
            add_polygon(
                &mut path,
                &sector((cx, cy), reach, -90.0 - p * 180.0, p * 360.0),
                false,
            );
            Reveal::Clip(path)
        }
        Filter::Wheel(spokes) => {
            let spokes = f64::from(spokes.max(1));
            let mut path = BezPath::new();
            for k in 0..spokes as u32 {
                let start = -90.0 + f64::from(k) * 360.0 / spokes;
                add_polygon(
                    &mut path,
                    &sector((cx, cy), reach, start, p * 360.0 / spokes),
                    false,
                );
            }
            Reveal::Clip(path)
        }
        Filter::Barn(orient, inward) => {
            let rects_for = |share: f64| match (orient, inward) {
                (Orient::Vertical, false) => {
                    vec![Rect::new(
                        cx - w * share / 2.0,
                        frame.y0,
                        cx + w * share / 2.0,
                        frame.y1,
                    )]
                }
                (Orient::Horizontal, false) => {
                    vec![Rect::new(
                        frame.x0,
                        cy - h * share / 2.0,
                        frame.x1,
                        cy + h * share / 2.0,
                    )]
                }
                (Orient::Vertical, true) => vec![
                    Rect::new(frame.x0, frame.y0, frame.x0 + w * share / 2.0, frame.y1),
                    Rect::new(frame.x1 - w * share / 2.0, frame.y0, frame.x1, frame.y1),
                ],
                (Orient::Horizontal, true) => vec![
                    Rect::new(frame.x0, frame.y0, frame.x1, frame.y0 + h * share / 2.0),
                    Rect::new(frame.x0, frame.y1 - h * share / 2.0, frame.x1, frame.y1),
                ],
            };
            Reveal::Clip(rects(&rects_for(p)))
        }
    }
}

/// The part of the frame a wipe from `side` has reached.
fn wipe_rect(side: Side, frame: Rect, p: f64) -> Rect {
    match side {
        Side::Left => Rect::new(frame.x0, frame.y0, frame.x0 + frame.width() * p, frame.y1),
        Side::Right => Rect::new(frame.x1 - frame.width() * p, frame.y0, frame.x1, frame.y1),
        Side::Top => Rect::new(frame.x0, frame.y0, frame.x1, frame.y0 + frame.height() * p),
        Side::Bottom => Rect::new(frame.x0, frame.y1 - frame.height() * p, frame.x1, frame.y1),
    }
}

/// A path of several rectangles.
fn rects(list: &[Rect]) -> BezPath {
    let mut path = BezPath::new();
    for rect in list {
        if rect.width() > 0.0 && rect.height() > 0.0 {
            path.extend(rect.path_elements(0.1));
        }
    }
    path
}

/// Add a closed polygon; `hole` winds it the other way round, so that it
/// cuts a hole in a rectangle added before.
fn add_polygon(path: &mut BezPath, points: &[(f64, f64)], hole: bool) {
    let mut points: Vec<(f64, f64)> = points.to_vec();
    if points.len() < 3 {
        return;
    }
    // The rectangles wind one way; find which and wind the polygon the
    // same way, or the other for a hole.
    let area: f64 = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(a, b)| a.0 * b.1 - b.0 * a.1)
        .sum();
    // kurbo's rectangles run clockwise on screen (positive area in y-down
    // coordinates).
    let same = area > 0.0;
    if same == hole {
        points.reverse();
    }
    path.move_to(points[0]);
    for point in &points[1..] {
        path.line_to(*point);
    }
    path.close_path();
}

fn circle(centre: (f64, f64), radius: f64) -> Vec<(f64, f64)> {
    sector_points(centre, radius, 0.0, 360.0, false)
}

/// A pie slice from `start` degrees (0 is to the right, clockwise on the
/// screen) sweeping `sweep` degrees.
fn sector(centre: (f64, f64), radius: f64, start: f64, sweep: f64) -> Vec<(f64, f64)> {
    sector_points(centre, radius, start, sweep.clamp(0.0, 360.0), true)
}

fn sector_points(
    centre: (f64, f64),
    radius: f64,
    start: f64,
    sweep: f64,
    with_centre: bool,
) -> Vec<(f64, f64)> {
    let steps = ((sweep / 6.0).ceil() as usize).clamp(2, 64);
    let mut points = Vec::with_capacity(steps + 2);
    if with_centre && sweep < 360.0 {
        points.push(centre);
    }
    let last = if sweep >= 360.0 { steps - 1 } else { steps };
    for i in 0..=last {
        let a = (start + sweep * i as f64 / steps as f64) * PI / 180.0;
        points.push((centre.0 + radius * a.cos(), centre.1 + radius * a.sin()));
    }
    points
}

/// A fixed pseudo-random number from 0 to 1 for a cell.
fn hash01(n: usize) -> f64 {
    let mut x = (n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03;
    x ^= x >> 29;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 32;
    (x % 10_000) as f64 / 10_000.0
}

#[cfg(test)]
#[path = "show_masks_tests.rs"]
mod tests;
