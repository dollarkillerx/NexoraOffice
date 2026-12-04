//! Brackets and braces: the single ones, and the pair with a filled area
//! (`bracketPair` itself is with the first presets).

use super::pb::{Pb, orient};
use super::{Built, Ctx};
use crate::{Cmd, SubPath};

pub(super) const NAMES: &[&str] = &[
    "leftBracket",
    "rightBracket",
    "leftBrace",
    "rightBrace",
    "bracePair",
];

/// A left brace in a frame `w` by `h`: arcs of radii `w / 2` and `y1`, the
/// tip pointing left at `ym`.
fn brace(w: f64, h: f64, y1: f64, ym: f64) -> Pb {
    let wd2 = w / 2.0;
    let mut p = Pb::at(w, h);
    p.arc(wd2, y1, 90.0, 90.0)
        .line(wd2, ym + y1)
        .arc(wd2, y1, 0.0, -90.0)
        .arc(wd2, y1, 90.0, -90.0)
        .line(wd2, y1)
        .arc(wd2, y1, 180.0, 90.0);
    p
}

fn shift(paths: Vec<SubPath>, dx: f64) -> Vec<SubPath> {
    paths
        .into_iter()
        .map(|mut p| {
            p.cmds = p
                .cmds
                .iter()
                .map(|c: &Cmd| c.map(&mut |(x, y)| (x + dx, y)))
                .collect();
            p
        })
        .collect()
}

/// The size of the arc and the place of the tip of a brace, held so that
/// they fit in the height.
fn brace_sizes(c: &Ctx, h: f64) -> (f64, f64) {
    let a2 = c.f("adj2", 50_000.0, 0.0, 100_000.0);
    let y1 = (c.ss * c.f("adj1", 8_333.0, 0.0, 50_000.0)).min(h / 4.0);
    let ym = (h * a2).clamp(2.0 * y1, (h - 2.0 * y1).max(2.0 * y1));
    (y1, ym)
}

pub(super) fn build(name: &str, c: &Ctx) -> Option<Built> {
    let (w, h, ss) = (c.w, c.h, c.ss);
    let built = match name {
        "leftBracket" | "rightBracket" => {
            let y1 = (ss * c.f("adj", 8_333.0, 0.0, c.half_of(h))).min(h / 2.0);
            let make = |closed: bool| {
                let mut p = Pb::at(w, h);
                p.arc(w, y1, 90.0, 90.0)
                    .line(0.0, y1)
                    .arc(w, y1, 180.0, 90.0);
                if closed {
                    p.fill_only()
                } else {
                    p.stroke_only()
                }
            };
            let paths = vec![make(true), make(false)];
            let kind = if name == "leftBracket" { 0 } else { 1 };
            Built::new(orient(paths, kind, w, h))
        }
        "leftBrace" | "rightBrace" => {
            let (y1, ym) = brace_sizes(c, h);
            let paths = vec![
                brace(w, h, y1, ym).fill_only(),
                brace(w, h, y1, ym).stroke_only(),
            ];
            let kind = if name == "leftBrace" { 0 } else { 1 };
            Built::new(orient(paths, kind, w, h))
        }
        "bracePair" => {
            let r = ss * c.f("adj", 8_333.0, 0.0, 25_000.0);
            let bw = (2.0 * r).min(w / 2.0);
            let y1 = r.min(h / 4.0);
            let ym = h / 2.0;
            let mut area = Pb::at(r, 0.0);
            area.line(w - r, 0.0)
                .arc(r, r, -90.0, 90.0)
                .line(w, h - r)
                .arc(r, r, 0.0, 90.0)
                .line(r, h)
                .arc(r, r, 90.0, 90.0)
                .line(0.0, r)
                .arc(r, r, 180.0, 90.0);
            let left = vec![brace(bw, h, y1, ym).stroke_only()];
            let right = shift(orient(left.clone(), 1, bw, h), w - bw);
            let mut paths = vec![area.fill_only()];
            paths.extend(left);
            paths.extend(right);
            Built::new(paths).with_text(r * 0.5, r * 0.5, w - r * 0.5, h - r * 0.5)
        }
        _ => return None,
    };
    Some(built)
}
