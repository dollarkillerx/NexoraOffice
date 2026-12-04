//! The preset shapes (`a:prstGeom`), from the formulas of the preset shape
//! definitions of ECMA-376, with their default adjust values.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use crate::custom::ellipse_arc;
use crate::{Cmd, Point, SubPath, finite};

mod arrows;
mod basic;
mod brackets;
mod callouts;
mod connectors;
mod flowchart;
mod handles;
mod math;
mod pb;
mod sites;
mod stars;

pub use handles::{AdjustHandle, Axis, HandleKind};
pub use sites::{Site, connection_sites, has_own_sites};

/// The names [`preset`] draws.
const NAMES: [&str; 25] = [
    "rect",
    "roundRect",
    "ellipse",
    "line",
    "straightConnector1",
    "triangle",
    "rtTriangle",
    "diamond",
    "parallelogram",
    "trapezoid",
    "pentagon",
    "hexagon",
    "octagon",
    "rightArrow",
    "leftArrow",
    "upArrow",
    "downArrow",
    "leftRightArrow",
    "star5",
    "plus",
    "bracketPair",
    "flowChartProcess",
    "flowChartDecision",
    "flowChartTerminator",
    "lineInv",
];

/// Whether [`preset`] draws the shape `name`.
pub fn is_preset(name: &str) -> bool {
    NAMES.contains(&name) || FAMILY_NAMES.iter().any(|(_, names)| names.contains(&name))
}

/// The presets of the families, grouped as a menu would show them: the
/// group and the names in it. [`preset`] draws these, the names in
/// [`BASIC_NAMES`] and nothing else.
pub const FAMILY_NAMES: &[(&str, &[&str])] = &[
    ("basic", basic::NAMES),
    ("arrows", arrows::NAMES),
    ("stars", stars::NAMES),
    ("callouts", callouts::NAMES),
    ("flowchart", flowchart::NAMES),
    ("brackets", brackets::NAMES),
    ("math", math::NAMES),
    ("connectors", connectors::NAMES),
];

/// Whether `name` is a preset whose outline is a line, not an area (`line`,
/// the straight, elbow and curved connectors): the shape has no fill and
/// takes no text.
pub fn is_connector(name: &str) -> bool {
    matches!(name, "line" | "lineInv" | "straightConnector1") || connectors::is_connector(name)
}

/// The names of the first presets, which have their own code here.
pub const BASIC_NAMES: [&str; 25] = NAMES;

/// Every name [`preset`] draws.
pub fn preset_names() -> Vec<&'static str> {
    let mut all: Vec<&'static str> = NAMES.to_vec();
    for (_, names) in FAMILY_NAMES {
        all.extend(names.iter().copied());
    }
    all
}

/// What a preset of a family builds: its paths, and where the text goes
/// (left, top, right and bottom edges of the text rectangle, in the frame's
/// coordinates), `None` for the whole frame.
struct Built {
    paths: Vec<SubPath>,
    text: Option<[f64; 4]>,
}

impl Built {
    fn new(paths: Vec<SubPath>) -> Self {
        Self { paths, text: None }
    }

    fn with_text(mut self, left: f64, top: f64, right: f64, bottom: f64) -> Self {
        self.text = Some([left, top, right, bottom]);
        self
    }
}

/// The frame and the adjust values a family builds a shape from.
struct Ctx<'a> {
    w: f64,
    h: f64,
    /// The shorter side.
    ss: f64,
    hc: f64,
    vc: f64,
    adj: &'a Adjust<'a>,
    /// Collects the adjust values the shape asks for (see [`adjust_specs`]).
    probe: Option<&'a std::cell::RefCell<Vec<AdjustSpec>>>,
}

impl Ctx<'_> {
    /// The adjust value `name` (100000 is a whole) held between `lo` and
    /// `hi`, `default` when the file gives none.
    fn a(&self, name: &str, default: f64, lo: f64, hi: f64) -> f64 {
        if let Some(probe) = self.probe {
            let mut list = probe.borrow_mut();
            if !list.iter().any(|s| s.name == name) {
                list.push(AdjustSpec {
                    name: name.to_owned(),
                    default,
                    min: lo,
                    max: hi.max(lo),
                });
            }
        }
        self.adj.get(name, default).max(lo).min(hi.max(lo))
    }

    /// The adjust value as a fraction (1 is a whole).
    fn f(&self, name: &str, default: f64, lo: f64, hi: f64) -> f64 {
        self.a(name, default, lo, hi) / 100_000.0
    }

    /// The largest adjust value for a distance of `ss * a / 100000` that may
    /// be at most half of `side`.
    fn half_of(&self, side: f64) -> f64 {
        if self.ss > 0.0 {
            50_000.0 * side / self.ss
        } else {
            0.0
        }
    }

    /// The largest adjust value for a distance of `ss * a / 100000` that may
    /// be the whole of `side`.
    fn whole_of(&self, side: f64) -> f64 {
        if self.ss > 0.0 {
            100_000.0 * side / self.ss
        } else {
            0.0
        }
    }
}

/// One adjust value of a preset: its name in the file (`adj`, `adj1` ...),
/// the default and the range the outline holds it to (100000 is a whole).
#[derive(Clone, Debug, PartialEq)]
pub struct AdjustSpec {
    pub name: String,
    pub default: f64,
    pub min: f64,
    pub max: f64,
}

/// The adjust values preset `name` has in a frame `w` by `h` (the ranges
/// depend on the proportions of some shapes). Empty for a shape without
/// any, and for a name that is not a preset.
pub fn adjust_specs(name: &str, w: f64, h: f64) -> Vec<AdjustSpec> {
    let (w, h) = (finite(w).max(1.0), finite(h).max(1.0));
    let ss = w.min(h);
    let spec = |name: &str, default: f64, max: f64| AdjustSpec {
        name: name.to_owned(),
        default,
        min: 0.0,
        max,
    };
    let (ww, wh) = (100_000.0 * w / ss, 100_000.0 * h / ss);
    match name {
        "roundRect" | "bracketPair" => return vec![spec("adj", 16_667.0, 50_000.0)],
        "triangle" => return vec![spec("adj", 50_000.0, 100_000.0)],
        "parallelogram" => return vec![spec("adj", 25_000.0, ww)],
        "trapezoid" | "hexagon" => return vec![spec("adj", 25_000.0, ww / 2.0)],
        "octagon" => return vec![spec("adj", 29_289.0, 50_000.0)],
        "plus" => return vec![spec("adj", 25_000.0, 50_000.0)],
        "star5" => return vec![spec("adj", 19_098.0, 50_000.0)],
        "rightArrow" | "leftArrow" => {
            return vec![
                spec("adj1", 50_000.0, 100_000.0),
                spec("adj2", 50_000.0, ww),
            ];
        }
        "upArrow" | "downArrow" => {
            return vec![
                spec("adj1", 50_000.0, 100_000.0),
                spec("adj2", 50_000.0, wh),
            ];
        }
        "leftRightArrow" => {
            return vec![
                spec("adj1", 50_000.0, 100_000.0),
                spec("adj2", 50_000.0, ww / 2.0),
            ];
        }
        _ => {}
    }
    let adj = Adjust { given: &[] };
    let probe = std::cell::RefCell::new(Vec::new());
    let ctx = Ctx {
        w,
        h,
        ss,
        hc: w / 2.0,
        vc: h / 2.0,
        adj: &adj,
        probe: Some(&probe),
    };
    let _ = family(name, &ctx);
    let mut list = probe.into_inner();
    // The order the names have (adj1, adj2 ... ), not the order asked.
    list.sort_by(|a, b| a.name.cmp(&b.name));
    list
}

/// The yellow handles of preset `name` in a frame `w` by `h` for the adjust
/// values `adjust`; see [`AdjustHandle`]. Empty for a shape without handles.
pub fn adjust_handles(name: &str, adjust: &[(String, f64)], w: f64, h: f64) -> Vec<AdjustHandle> {
    handles::handles(name, adjust, w, h)
}

/// The preset `name` of one of the families.
fn family(name: &str, c: &Ctx) -> Option<Built> {
    basic::build(name, c)
        .or_else(|| arrows::build(name, c))
        .or_else(|| stars::build(name, c))
        .or_else(|| callouts::build(name, c))
        .or_else(|| flowchart::build(name, c))
        .or_else(|| brackets::build(name, c))
        .or_else(|| math::build(name, c))
        .or_else(|| connectors::build(name, c))
}

/// Coordinates are finite and not far outside the frame.
fn sanitize(paths: Vec<SubPath>, w: f64, h: f64) -> Vec<SubPath> {
    let (xr, yr) = ((-w - 1.0, 2.0 * w + 1.0), (-h - 1.0, 2.0 * h + 1.0));
    paths
        .into_iter()
        .map(|mut p| {
            p.cmds = p
                .cmds
                .iter()
                .map(|c| {
                    c.map(&mut |(x, y)| (finite(x).clamp(xr.0, xr.1), finite(y).clamp(yr.0, yr.1)))
                })
                .collect();
            p
        })
        .collect()
}

/// The adjust values of a shape: those the file gives (by name, `adj`,
/// `adj1`, ...; 100000 is a whole), else the defaults.
struct Adjust<'a> {
    given: &'a [(String, f64)],
}

impl Adjust<'_> {
    fn get(&self, name: &str, default: f64) -> f64 {
        self.given
            .iter()
            .find(|(n, _)| n == name)
            .map_or(default, |(_, v)| finite(*v))
    }
}

fn poly(points: &[Point]) -> Vec<Cmd> {
    let mut cmds = Vec::with_capacity(points.len() + 1);
    for (i, p) in points.iter().enumerate() {
        cmds.push(if i == 0 { Cmd::Move(*p) } else { Cmd::Line(*p) });
    }
    cmds.push(Cmd::Close);
    cmds
}

fn polygon(points: &[Point]) -> Vec<SubPath> {
    vec![SubPath::new(poly(points))]
}

/// A quarter turn of an ellipse's corner: from the current point, which is
/// on the ellipse at parametric angle `t0`, a quarter clockwise.
fn quarter(centre: Point, rx: f64, ry: f64, t0: f64) -> Vec<Cmd> {
    ellipse_arc(centre, rx, ry, t0, FRAC_PI_2)
}

/// The outline of the preset shape `name` in a frame `w` by `h`, with the
/// adjust values `adjust` (name and value; 100000 is a whole, as in the
/// file) where the file gives them. `None` for a shape this does not draw;
/// the caller then draws the frame as a rectangle.
pub fn preset(name: &str, adjust: &[(String, f64)], w: f64, h: f64) -> Option<Vec<SubPath>> {
    let (w, h) = (finite(w).max(0.0), finite(h).max(0.0));
    let adj = Adjust { given: adjust };
    let ss = w.min(h);
    let (hc, vc) = (w / 2.0, h / 2.0);
    let pin = |lo: f64, v: f64, hi: f64| v.max(lo).min(hi.max(lo));
    let rect = || polygon(&[(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]);
    let diamond = || polygon(&[(0.0, vc), (hc, 0.0), (w, vc), (hc, h)]);
    let shape = match name {
        "rect" | "flowChartProcess" => rect(),
        "roundRect" => {
            let a = pin(0.0, adj.get("adj", 16_667.0), 50_000.0);
            let r = ss * a / 100_000.0;
            let mut cmds = vec![Cmd::Move((0.0, r))];
            cmds.extend(quarter((r, r), r, r, PI));
            cmds.push(Cmd::Line((w - r, 0.0)));
            cmds.extend(quarter((w - r, r), r, r, -FRAC_PI_2));
            cmds.push(Cmd::Line((w, h - r)));
            cmds.extend(quarter((w - r, h - r), r, r, 0.0));
            cmds.push(Cmd::Line((r, h)));
            cmds.extend(quarter((r, h - r), r, r, FRAC_PI_2));
            cmds.push(Cmd::Close);
            vec![SubPath::new(cmds)]
        }
        "ellipse" => {
            let mut cmds = vec![Cmd::Move((0.0, vc))];
            cmds.extend(ellipse_arc((hc, vc), hc, vc, PI, TAU));
            cmds.push(Cmd::Close);
            vec![SubPath::new(cmds)]
        }
        "line" | "straightConnector1" => vec![SubPath {
            cmds: vec![Cmd::Move((0.0, 0.0)), Cmd::Line((w, h))],
            fill: false,
            stroke: true,
        }],
        "lineInv" => vec![SubPath {
            cmds: vec![Cmd::Move((0.0, h)), Cmd::Line((w, 0.0))],
            fill: false,
            stroke: true,
        }],
        "triangle" => {
            let a = pin(0.0, adj.get("adj", 50_000.0), 100_000.0);
            polygon(&[(0.0, h), (w * a / 100_000.0, 0.0), (w, h)])
        }
        "rtTriangle" => polygon(&[(0.0, h), (0.0, 0.0), (w, h)]),
        "diamond" | "flowChartDecision" => diamond(),
        "parallelogram" => {
            let max = if ss > 0.0 { 100_000.0 * w / ss } else { 0.0 };
            let a = pin(0.0, adj.get("adj", 25_000.0), max);
            let x2 = ss * a / 100_000.0;
            polygon(&[(0.0, h), (x2, 0.0), (w, 0.0), (w - x2, h)])
        }
        "trapezoid" => {
            let max = if ss > 0.0 { 50_000.0 * w / ss } else { 0.0 };
            let a = pin(0.0, adj.get("adj", 25_000.0), max);
            let x2 = ss * a / 100_000.0;
            polygon(&[(0.0, h), (x2, 0.0), (w - x2, 0.0), (w, h)])
        }
        "pentagon" => {
            // The regular one: the circle through its corners is scaled
            // to fill the frame.
            let (swd2, shd2) = (hc * 1.05146, vc * 1.10557);
            let svc = vc * 1.10557;
            let corner = |deg: f64| {
                let t = deg.to_radians();
                (hc + swd2 * t.cos(), svc + shd2 * t.sin())
            };
            polygon(&[
                corner(-90.0),
                corner(-18.0),
                corner(54.0),
                corner(126.0),
                corner(198.0),
            ])
        }
        "hexagon" => {
            let max = if ss > 0.0 { 50_000.0 * w / ss } else { 0.0 };
            let a = pin(0.0, adj.get("adj", 25_000.0), max);
            let shd2 = vc * 1.1547;
            let x1 = ss * a / 100_000.0;
            let dy = shd2 * (PI / 3.0).sin();
            polygon(&[
                (0.0, vc),
                (x1, vc - dy),
                (w - x1, vc - dy),
                (w, vc),
                (w - x1, vc + dy),
                (x1, vc + dy),
            ])
        }
        "octagon" => {
            let a = pin(0.0, adj.get("adj", 29_289.0), 50_000.0);
            let x1 = ss * a / 100_000.0;
            let (x2, y2) = (w - x1, h - x1);
            polygon(&[
                (0.0, x1),
                (x1, 0.0),
                (x2, 0.0),
                (w, x1),
                (w, y2),
                (x2, h),
                (x1, h),
                (0.0, y2),
            ])
        }
        "rightArrow" | "leftArrow" => {
            let a1 = pin(0.0, adj.get("adj1", 50_000.0), 100_000.0);
            let max = if ss > 0.0 { 100_000.0 * w / ss } else { 0.0 };
            let a2 = pin(0.0, adj.get("adj2", 50_000.0), max);
            let head = ss * a2 / 100_000.0;
            let dy = h * a1 / 200_000.0;
            let (y1, y2) = (vc - dy, vc + dy);
            if name == "rightArrow" {
                let x1 = w - head;
                polygon(&[
                    (0.0, y1),
                    (x1, y1),
                    (x1, 0.0),
                    (w, vc),
                    (x1, h),
                    (x1, y2),
                    (0.0, y2),
                ])
            } else {
                polygon(&[
                    (w, y1),
                    (head, y1),
                    (head, 0.0),
                    (0.0, vc),
                    (head, h),
                    (head, y2),
                    (w, y2),
                ])
            }
        }
        "upArrow" | "downArrow" => {
            let a1 = pin(0.0, adj.get("adj1", 50_000.0), 100_000.0);
            let max = if ss > 0.0 { 100_000.0 * h / ss } else { 0.0 };
            let a2 = pin(0.0, adj.get("adj2", 50_000.0), max);
            let head = ss * a2 / 100_000.0;
            let dx = w * a1 / 200_000.0;
            let (x1, x2) = (hc - dx, hc + dx);
            if name == "upArrow" {
                polygon(&[
                    (0.0, head),
                    (x1, head),
                    (x1, h),
                    (x2, h),
                    (x2, head),
                    (w, head),
                    (hc, 0.0),
                ])
            } else {
                let y1 = h - head;
                polygon(&[
                    (0.0, y1),
                    (x1, y1),
                    (x1, 0.0),
                    (x2, 0.0),
                    (x2, y1),
                    (w, y1),
                    (hc, h),
                ])
            }
        }
        "leftRightArrow" => {
            let a1 = pin(0.0, adj.get("adj1", 50_000.0), 100_000.0);
            let max = if ss > 0.0 { 50_000.0 * w / ss } else { 0.0 };
            let a2 = pin(0.0, adj.get("adj2", 50_000.0), max);
            let x2 = ss * a2 / 100_000.0;
            let x3 = w - x2;
            let dy = h * a1 / 200_000.0;
            let (y1, y2) = (vc - dy, vc + dy);
            polygon(&[
                (0.0, vc),
                (x2, 0.0),
                (x2, y1),
                (x3, y1),
                (x3, 0.0),
                (w, vc),
                (x3, h),
                (x3, y2),
                (x2, y2),
                (x2, h),
            ])
        }
        "star5" => {
            let a = pin(0.0, adj.get("adj", 19_098.0), 50_000.0);
            let (swd2, shd2) = (hc * 1.05146, vc * 1.10557);
            let svc = vc * 1.10557;
            let ratio = a / 50_000.0;
            let mut points = Vec::with_capacity(10);
            for i in 0..10 {
                let deg = -90.0 + 36.0 * i as f64;
                let k = if i % 2 == 0 { 1.0 } else { ratio };
                let t = deg.to_radians();
                points.push((hc + swd2 * k * t.cos(), svc + shd2 * k * t.sin()));
            }
            polygon(&points)
        }
        "plus" => {
            let a = pin(0.0, adj.get("adj", 25_000.0), 50_000.0);
            let x1 = ss * a / 100_000.0;
            let (x2, y2) = (w - x1, h - x1);
            polygon(&[
                (0.0, x1),
                (x1, x1),
                (x1, 0.0),
                (x2, 0.0),
                (x2, x1),
                (w, x1),
                (w, y2),
                (x2, y2),
                (x2, h),
                (x1, h),
                (x1, y2),
                (0.0, y2),
            ])
        }
        "bracketPair" => {
            let a = pin(0.0, adj.get("adj", 16_667.0), 50_000.0);
            let r = ss * a / 100_000.0;
            let (x2, y2) = (w - r, h - r);
            // The filled area is the rounded rectangle; the two brackets
            // are stroked.
            let mut area = vec![Cmd::Move((0.0, r))];
            area.extend(quarter((r, r), r, r, PI));
            area.push(Cmd::Line((x2, 0.0)));
            area.extend(quarter((x2, r), r, r, -FRAC_PI_2));
            area.push(Cmd::Line((w, y2)));
            area.extend(quarter((x2, y2), r, r, 0.0));
            area.push(Cmd::Line((r, h)));
            area.extend(quarter((r, y2), r, r, FRAC_PI_2));
            area.push(Cmd::Close);
            let mut left = vec![Cmd::Move((r, h))];
            left.extend(quarter((r, y2), r, r, FRAC_PI_2));
            left.push(Cmd::Line((0.0, r)));
            left.extend(quarter((r, r), r, r, PI));
            let mut right = vec![Cmd::Move((x2, 0.0))];
            right.extend(quarter((x2, r), r, r, -FRAC_PI_2));
            right.push(Cmd::Line((w, y2)));
            right.extend(quarter((x2, y2), r, r, 0.0));
            vec![
                SubPath {
                    cmds: area,
                    fill: true,
                    stroke: false,
                },
                SubPath {
                    cmds: left,
                    fill: false,
                    stroke: true,
                },
                SubPath {
                    cmds: right,
                    fill: false,
                    stroke: true,
                },
            ]
        }
        "flowChartTerminator" => {
            let x1 = w * 1_018.0 / 21_600.0;
            let x2 = w - x1;
            let mut cmds = vec![Cmd::Move((x1, 0.0)), Cmd::Line((x2, 0.0))];
            cmds.extend(ellipse_arc((x2, vc), x1, vc, -FRAC_PI_2, PI));
            cmds.push(Cmd::Line((x1, h)));
            cmds.extend(ellipse_arc((x1, vc), x1, vc, FRAC_PI_2, PI));
            cmds.push(Cmd::Close);
            vec![SubPath::new(cmds)]
        }
        _ => {
            let ctx = Ctx {
                w,
                h,
                ss,
                hc,
                vc,
                adj: &adj,
                probe: None,
            };
            return family(name, &ctx).map(|built| {
                if connectors::is_connector(name) {
                    // A connector loops out by many times its frame.
                    sanitize(built.paths, w * 1e4, h * 1e4)
                } else {
                    sanitize(built.paths, w, h)
                }
            });
        }
    };
    Some(shape)
}

/// The rectangle text goes in for the shapes whose text rectangle is
/// smaller than the frame: how far in it is from the left, top, right and
/// bottom of a frame `w` by `h`. `None` for the others (the whole frame).
pub fn text_insets(name: &str, adjust: &[(String, f64)], w: f64, h: f64) -> Option<[f64; 4]> {
    let (w, h) = (finite(w).max(0.0), finite(h).max(0.0));
    let adj = Adjust { given: adjust };
    let ss = w.min(h);
    let (hc, vc) = (w / 2.0, h / 2.0);
    let pin = |lo: f64, v: f64, hi: f64| v.max(lo).min(hi.max(lo));
    let k = (1.0 - std::f64::consts::FRAC_1_SQRT_2) / 2.0;
    let insets = match name {
        "ellipse" => [w * k, h * k, w * k, h * k],
        "roundRect" => {
            let a = pin(0.0, adj.get("adj", 16_667.0), 50_000.0);
            let il = ss * a / 100_000.0 * 0.292_89;
            [il, il, il, il]
        }
        "diamond" | "flowChartDecision" => [w / 4.0, h / 4.0, w / 4.0, h / 4.0],
        "triangle" => {
            let a = pin(0.0, adj.get("adj", 50_000.0), 100_000.0);
            let x1 = w * a / 200_000.0;
            [x1, vc, w - (x1 + hc), 0.0]
        }
        "plus" => {
            let a = pin(0.0, adj.get("adj", 25_000.0), 50_000.0);
            let x1 = ss * a / 100_000.0;
            [x1, x1, x1, x1]
        }
        "rightArrow" | "leftArrow" => {
            let a1 = pin(0.0, adj.get("adj1", 50_000.0), 100_000.0);
            let max = if ss > 0.0 { 100_000.0 * w / ss } else { 0.0 };
            let a2 = pin(0.0, adj.get("adj2", 50_000.0), max);
            let head = ss * a2 / 100_000.0;
            let dy = h * a1 / 200_000.0;
            let y1 = vc - dy;
            // The slant of the head narrows the text rectangle.
            let slant = if vc > 0.0 { y1 * head / vc } else { 0.0 };
            if name == "rightArrow" {
                [0.0, y1, (head - slant).max(0.0), y1]
            } else {
                [(head - slant).max(0.0), y1, 0.0, y1]
            }
        }
        "upArrow" | "downArrow" => {
            let a1 = pin(0.0, adj.get("adj1", 50_000.0), 100_000.0);
            let max = if ss > 0.0 { 100_000.0 * h / ss } else { 0.0 };
            let a2 = pin(0.0, adj.get("adj2", 50_000.0), max);
            let head = ss * a2 / 100_000.0;
            let x1 = hc - w * a1 / 200_000.0;
            let slant = if hc > 0.0 { x1 * head / hc } else { 0.0 };
            if name == "upArrow" {
                [x1, head + slant, x1, 0.0]
            } else {
                [x1, 0.0, x1, head + slant]
            }
        }
        _ => {
            let ctx = Ctx {
                w,
                h,
                ss,
                hc,
                vc,
                adj: &adj,
                probe: None,
            };
            let [l, t, r, b] = family(name, &ctx)?.text?;
            [l, t, w - r, h - b]
        }
    };
    Some(insets.map(|v| finite(v).clamp(0.0, w.max(h))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_goes_inside_the_ellipse() {
        let [l, t, r, b] = text_insets("ellipse", &[], 100.0, 50.0).unwrap();
        assert!((l - 14.645).abs() < 0.01 && (t - 7.32).abs() < 0.01 && l == r && t == b);
        assert!(text_insets("rect", &[], 10.0, 10.0).is_none());
        for name in NAMES {
            let _ = text_insets(name, &[], f64::NAN, 3.0);
        }
    }

    fn bounds(paths: &[SubPath]) -> (f64, f64, f64, f64) {
        let mut b = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for cmd in paths.iter().flat_map(|p| &p.cmds) {
            let points: Vec<Point> = match *cmd {
                Cmd::Move(p) | Cmd::Line(p) => vec![p],
                Cmd::Quad(a, p) => vec![a, p],
                Cmd::Cubic(a, c, p) => vec![a, c, p],
                Cmd::Close => vec![],
            };
            for (x, y) in points {
                b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y));
            }
        }
        b
    }

    #[test]
    fn every_preset_stays_in_its_frame() {
        for name in NAMES {
            let paths = preset(name, &[], 120.0, 60.0).unwrap_or_else(|| panic!("{name}"));
            assert!(!paths.is_empty(), "{name}");
            let (x0, y0, x1, y1) = bounds(&paths);
            assert!(x0 > -0.5 && y0 > -0.5, "{name} {x0} {y0}");
            assert!(x1 < 120.5 && y1 < 60.5, "{name} {x1} {y1}");
            // And they use most of it.
            if name != "line" && name != "lineInv" && name != "straightConnector1" {
                assert!(x1 - x0 > 100.0 && y1 - y0 > 50.0, "{name}");
            }
        }
        assert!(preset("noSuchPreset", &[], 10.0, 10.0).is_none());
        assert!(is_preset("star5") && !is_preset("noSuchPreset"));
    }

    #[test]
    fn adjust_values_change_the_outline() {
        let default = preset("roundRect", &[], 100.0, 100.0).unwrap();
        let square = preset("roundRect", &[("adj".to_owned(), 0.0)], 100.0, 100.0).unwrap();
        assert_ne!(default, square);
        // Zero radius: the first move is the corner.
        assert_eq!(square[0].cmds[0], Cmd::Move((0.0, 0.0)));
        // A value over the largest is held to it.
        let big = preset("octagon", &[("adj".to_owned(), 9e9)], 100.0, 100.0).unwrap();
        let (x0, _, x1, _) = bounds(&big);
        assert!(x0 >= 0.0 && x1 <= 100.0);
    }

    #[test]
    fn strange_numbers_do_not_panic() {
        for name in NAMES {
            for (w, h) in [(0.0, 0.0), (f64::NAN, 5.0), (1e30, 1e30), (-4.0, 3.0)] {
                let _ = preset(name, &[("adj".to_owned(), f64::NAN)], w, h);
            }
        }
    }

    #[test]
    fn a_line_is_not_filled() {
        let line = preset("straightConnector1", &[], 10.0, 5.0).unwrap();
        assert!(!line[0].fill && line[0].stroke);
    }
}
