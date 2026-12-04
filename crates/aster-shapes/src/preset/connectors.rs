//! Connectors: elbow (`bentConnector2` to `5`) and curved
//! (`curvedConnector2` to `5`) lines from the top left to the bottom right
//! of the frame. `straightConnector1` and `line` are with the first presets.

use super::pb::Pb;
use super::{Built, Ctx};

pub(super) const NAMES: &[&str] = &[
    "bentConnector2",
    "bentConnector3",
    "bentConnector4",
    "bentConnector5",
    "curvedConnector2",
    "curvedConnector3",
    "curvedConnector4",
    "curvedConnector5",
];

/// Whether `name` is a connector (its outline is a line, not an area).
pub(super) fn is_connector(name: &str) -> bool {
    name == "line" || name == "lineInv" || name == "straightConnector1" || NAMES.contains(&name)
}

/// How far an adjust value of a connector may reach (100000 is the frame's
/// width or height): a connector between shapes that line up has a frame a
/// point wide and loops out by many times it.
pub(crate) const MAX_ADJ: f64 = 100_000_000.0;

pub(super) fn build(name: &str, c: &Ctx) -> Option<Built> {
    let (w, h) = (c.w, c.h);
    // The adjust values are fractions of the width or height; they may
    // lie well outside the frame (a connector that loops round).
    let g = |n: &str| c.a(n, 50_000.0, -MAX_ADJ, MAX_ADJ) / 100_000.0;
    let mut p = Pb::at(0.0, 0.0);
    match name {
        "bentConnector2" => {
            p.line(w, 0.0).line(w, h);
        }
        "bentConnector3" => {
            let x1 = w * g("adj1");
            p.line(x1, 0.0).line(x1, h).line(w, h);
        }
        "bentConnector4" => {
            let (x1, y2) = (w * g("adj1"), h * g("adj2"));
            p.line(x1, 0.0).line(x1, y2).line(w, y2).line(w, h);
        }
        "bentConnector5" => {
            let (x1, y2, x3) = (w * g("adj1"), h * g("adj2"), w * g("adj3"));
            p.line(x1, 0.0)
                .line(x1, y2)
                .line(x3, y2)
                .line(x3, h)
                .line(w, h);
        }
        "curvedConnector2" => {
            p.cubic((w / 2.0, 0.0), (w, h / 2.0), (w, h));
        }
        "curvedConnector3" => {
            let x2 = w * g("adj1");
            let (x1, x3) = (x2 / 2.0, (w + x2) / 2.0);
            p.cubic((x1, 0.0), (x2, h / 4.0), (x2, h / 2.0)).cubic(
                (x2, h * 3.0 / 4.0),
                (x3, h),
                (w, h),
            );
        }
        "curvedConnector4" => {
            let x2 = w * g("adj1");
            let y4 = h * g("adj2");
            let (x1, x3) = (x2 / 2.0, (w + x2) / 2.0);
            let (x4, x5) = ((x2 + x3) / 2.0, (x3 + w) / 2.0);
            let (y1, y5) = (y4 / 2.0, (h + y4) / 2.0);
            let (y2, y3) = (y1 / 2.0, (y1 + y4) / 2.0);
            p.cubic((x1, 0.0), (x2, y2), (x2, y1))
                .cubic((x2, y3), (x4, y4), (x3, y4))
                .cubic((x5, y4), (w, y5), (w, h));
        }
        "curvedConnector5" => {
            let x3 = w * g("adj1");
            let y4 = h * g("adj2");
            let x6 = w * g("adj3");
            let x1 = (x3 + x6) / 2.0;
            let (x2, x4) = (x3 / 2.0, (x3 + x1) / 2.0);
            let (x5, x7) = ((x6 + x1) / 2.0, (x6 + w) / 2.0);
            let (y1, y5) = (y4 / 2.0, (h + y4) / 2.0);
            let (y2, y3) = (y1 / 2.0, (y1 + y4) / 2.0);
            let (y6, y7) = ((y5 + y4) / 2.0, (y5 + h) / 2.0);
            p.cubic((x2, 0.0), (x3, y2), (x3, y1))
                .cubic((x3, y3), (x4, y4), (x1, y4))
                .cubic((x5, y4), (x6, y6), (x6, y5))
                .cubic((x6, y7), (x7, h), (w, h));
        }
        _ => return None,
    }
    Some(Built::new(vec![p.stroke_only()]))
}
