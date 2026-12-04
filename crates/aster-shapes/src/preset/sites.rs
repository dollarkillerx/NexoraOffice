//! Connection sites: the points of a shape that a connector can stick to
//! (`cxnLst` of the preset definitions), in the frame's units, with the
//! direction a connector leaves the shape there.
//!
//! The sites of the shapes listed in [`has_own_sites`] are the standard's,
//! in the standard's order (the index a file's `a:stCxn` and `a:endCxn`
//! name); every other shape has the four midpoints of its frame (top, left,
//! bottom, right, in that order), which is what the standard gives most
//! shapes. Written by hand; no definition file is copied.

use super::finite;

/// A connection site.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Site {
    pub x: f64,
    pub y: f64,
    /// The direction a connector leaves in, clockwise from the right on the
    /// page, in degrees: 0 right, 90 down, 180 left, 270 up.
    pub angle: f64,
}

const UP: f64 = 270.0;
const LEFT: f64 = 180.0;
const DOWN: f64 = 90.0;
const RIGHT: f64 = 0.0;

fn site(x: f64, y: f64, angle: f64) -> Site {
    Site { x, y, angle }
}

/// Whether the sites of `name` are the standard's own (and in its order),
/// not the four midpoints given to a shape this crate does not know the
/// sites of.
pub fn has_own_sites(name: &str) -> bool {
    matches!(
        name,
        "rect"
            | "roundRect"
            | "flowChartProcess"
            | "flowChartAlternateProcess"
            | "flowChartPredefinedProcess"
            | "flowChartInternalStorage"
            | "flowChartDecision"
            | "flowChartTerminator"
            | "flowChartPreparation"
            | "diamond"
            | "ellipse"
            | "triangle"
            | "rtTriangle"
            | "plus"
    ) || super::is_connector(name)
}

/// The connection sites of preset `name` in a frame `w` by `h` for the
/// adjust values `adjust`. Empty for lines and connectors (they have none)
/// and for a name that is not a preset; the four midpoints of the frame
/// (top, left, bottom, right) for a shape without sites of its own here.
pub fn connection_sites(name: &str, adjust: &[(String, f64)], w: f64, h: f64) -> Vec<Site> {
    let (w, h) = (finite(w).max(0.0), finite(h).max(0.0));
    let (hc, vc) = (w / 2.0, h / 2.0);
    if super::is_connector(name) || !super::is_preset(name) {
        return Vec::new();
    }
    let value = |n: &str, default: f64, max: f64| {
        adjust
            .iter()
            .find(|(k, _)| k == n)
            .map_or(default, |(_, v)| finite(*v))
            .clamp(0.0, max)
    };
    match name {
        "ellipse" => {
            let k = FRAC_1_SQRT_2;
            let (il, ir) = (hc - hc * k, hc + hc * k);
            let (it, ib) = (vc - vc * k, vc + vc * k);
            vec![
                site(hc, 0.0, UP),
                site(il, it, LEFT),
                site(0.0, vc, LEFT),
                site(il, ib, DOWN),
                site(hc, h, DOWN),
                site(ir, ib, RIGHT),
                site(w, vc, RIGHT),
                site(ir, it, UP),
            ]
        }
        "triangle" => {
            let a = value("adj", 50_000.0, 100_000.0);
            let (x1, x2) = (w * a / 200_000.0, w * a / 100_000.0);
            vec![
                site(x2, 0.0, UP),
                site(x1, vc, LEFT),
                site(0.0, h, DOWN),
                site(x2, h, DOWN),
                site(w, h, DOWN),
                site(x1 + hc, vc, RIGHT),
            ]
        }
        "rtTriangle" => vec![
            site(0.0, 0.0, UP),
            site(0.0, vc, LEFT),
            site(0.0, h, DOWN),
            site(hc, h, DOWN),
            site(w, h, RIGHT),
            site(hc, vc, RIGHT),
        ],
        _ => vec![
            site(hc, 0.0, UP),
            site(0.0, vc, LEFT),
            site(hc, h, DOWN),
            site(w, vc, RIGHT),
        ],
    }
}

use std::f64::consts::FRAC_1_SQRT_2;
