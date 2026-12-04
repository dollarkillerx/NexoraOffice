//! Dash patterns and arrowheads of outlines.

use crate::custom::ellipse_arc;
use crate::{Cmd, Point, finite};

/// How a line is dashed (`a:prstDash`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Dash {
    #[default]
    Solid,
    Dot,
    Dash,
    DashDot,
    LongDash,
    LongDashDot,
    LongDashDotDot,
    SysDot,
    SysDash,
    SysDashDot,
    SysDashDotDot,
}

impl Dash {
    /// The kind a `prstDash` value names; unknown names are solid.
    pub fn from_name(name: &str) -> Dash {
        match name.trim() {
            "dot" => Dash::Dot,
            "dash" => Dash::Dash,
            "dashDot" => Dash::DashDot,
            "lgDash" => Dash::LongDash,
            "lgDashDot" => Dash::LongDashDot,
            "lgDashDotDot" => Dash::LongDashDotDot,
            "sysDot" => Dash::SysDot,
            "sysDash" => Dash::SysDash,
            "sysDashDot" => Dash::SysDashDot,
            "sysDashDotDot" => Dash::SysDashDotDot,
            _ => Dash::Solid,
        }
    }

    /// Lengths of dashes and gaps, alternating, in widths of the line;
    /// empty for a solid line.
    pub fn pattern(self) -> &'static [f64] {
        match self {
            Dash::Solid => &[],
            Dash::Dot => &[1.0, 3.0],
            Dash::Dash => &[4.0, 3.0],
            Dash::DashDot => &[4.0, 3.0, 1.0, 3.0],
            Dash::LongDash => &[8.0, 3.0],
            Dash::LongDashDot => &[8.0, 3.0, 1.0, 3.0],
            Dash::LongDashDotDot => &[8.0, 3.0, 1.0, 3.0, 1.0, 3.0],
            Dash::SysDot => &[1.0, 1.0],
            Dash::SysDash => &[3.0, 1.0],
            Dash::SysDashDot => &[3.0, 1.0, 1.0, 1.0],
            Dash::SysDashDotDot => &[3.0, 1.0, 1.0, 1.0, 1.0, 1.0],
        }
    }
}

/// The shape of an arrowhead (`a:headEnd` and `a:tailEnd`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrowKind {
    Triangle,
    /// The open arrow, drawn as a thin filled barb.
    Arrow,
    Stealth,
    Oval,
    Diamond,
}

impl ArrowKind {
    /// The kind a `type` value names; `none` and unknown names are `None`.
    pub fn from_name(name: &str) -> Option<ArrowKind> {
        match name.trim() {
            "triangle" => Some(ArrowKind::Triangle),
            "arrow" => Some(ArrowKind::Arrow),
            "stealth" => Some(ArrowKind::Stealth),
            "oval" => Some(ArrowKind::Oval),
            "diamond" => Some(ArrowKind::Diamond),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ArrowSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl ArrowSize {
    /// `sm`, `med`, `lg`; anything else is medium.
    pub fn from_name(name: &str) -> ArrowSize {
        match name.trim() {
            "sm" => ArrowSize::Small,
            "lg" => ArrowSize::Large,
            _ => ArrowSize::Medium,
        }
    }

    pub(crate) fn factor(self) -> f64 {
        match self {
            ArrowSize::Small => 2.0,
            ArrowSize::Medium => 3.0,
            ArrowSize::Large => 5.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arrow {
    pub kind: ArrowKind,
    pub width: ArrowSize,
    pub length: ArrowSize,
}

/// The direction a path leaves its start in, pointing out of the path, and
/// the same at its end; `None` for a path that is closed or too short.
pub fn path_ends(cmds: &[Cmd]) -> Option<((Point, Point), (Point, Point))> {
    if cmds.iter().any(|c| matches!(c, Cmd::Close)) {
        return None;
    }
    let mut points: Vec<Point> = Vec::new();
    for cmd in cmds {
        match *cmd {
            Cmd::Move(p) | Cmd::Line(p) => points.push(p),
            Cmd::Quad(a, p) => points.extend([a, p]),
            Cmd::Cubic(a, b, p) => points.extend([a, b, p]),
            Cmd::Close => {}
        }
    }
    let unit = |from: Point, to: Point| {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let n = dx.hypot(dy);
        (n > 1e-6).then(|| (dx / n, dy / n))
    };
    let start = points.first().copied()?;
    let end = points.last().copied()?;
    // The first point that is not the start, and the last that is not the
    // end.
    let next = points.iter().find(|p| unit(start, **p).is_some())?;
    let prev = points.iter().rev().find(|p| unit(**p, end).is_some())?;
    let head = unit(*next, start)?;
    let tail = unit(*prev, end)?;
    Some(((start, head), (end, tail)))
}

/// The closed outline of an arrowhead at the end of a line: `tip` is the
/// end point, `direction` the unit vector that points out of the line
/// there, `line_width` the width of the line in the same unit. Fill it with
/// the colour of the line. The size is a multiple of the line width (at
/// least 1.5 units, so that a hairline still has a head you can see).
pub fn arrow_head(tip: Point, direction: Point, line_width: f64, arrow: Arrow) -> Vec<Cmd> {
    let (dx, dy) = (finite(direction.0), finite(direction.1));
    let norm = dx.hypot(dy);
    if norm < 1e-9 {
        return Vec::new();
    }
    let (ux, uy) = (dx / norm, dy / norm);
    let unit = finite(line_width).max(1.5);
    let length = unit * arrow.length.factor();
    let width = unit * arrow.width.factor();
    // A point `back` behind the tip and `side` to the left of the line.
    let at = |back: f64, side: f64| (tip.0 - ux * back - uy * side, tip.1 - uy * back + ux * side);
    match arrow.kind {
        ArrowKind::Triangle => vec![
            Cmd::Move(tip),
            Cmd::Line(at(length, width / 2.0)),
            Cmd::Line(at(length, -width / 2.0)),
            Cmd::Close,
        ],
        ArrowKind::Arrow => vec![
            Cmd::Move(tip),
            Cmd::Line(at(length, width / 2.0)),
            Cmd::Line(at(length * 0.8, 0.0)),
            Cmd::Line(at(length, -width / 2.0)),
            Cmd::Close,
        ],
        ArrowKind::Stealth => vec![
            Cmd::Move(tip),
            Cmd::Line(at(length, width / 2.0)),
            Cmd::Line(at(length * 0.6, 0.0)),
            Cmd::Line(at(length, -width / 2.0)),
            Cmd::Close,
        ],
        ArrowKind::Diamond => vec![
            Cmd::Move(at(length / 2.0, 0.0)),
            Cmd::Line(at(0.0, width / 2.0)),
            Cmd::Line(at(-length / 2.0, 0.0)),
            Cmd::Line(at(0.0, -width / 2.0)),
            Cmd::Close,
        ],
        ArrowKind::Oval => {
            let centre = at(0.0, 0.0);
            let (rx, ry) = (length / 2.0, width / 2.0);
            // Axis-aligned is close enough for a dot of this size.
            let mut cmds = vec![Cmd::Move((centre.0 + rx, centre.1))];
            cmds.extend(ellipse_arc(centre, rx, ry, 0.0, std::f64::consts::TAU));
            cmds.push(Cmd::Close);
            cmds
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dashes() {
        assert_eq!(Dash::from_name("sysDash").pattern(), &[3.0, 1.0]);
        assert!(Dash::from_name("solid").pattern().is_empty());
    }

    #[test]
    fn a_triangle_points_along_the_line() {
        let head = arrow_head(
            (10.0, 0.0),
            (1.0, 0.0),
            2.0,
            Arrow {
                kind: ArrowKind::Triangle,
                width: ArrowSize::Medium,
                length: ArrowSize::Medium,
            },
        );
        assert_eq!(head[0], Cmd::Move((10.0, 0.0)));
        // 6 units back, 3 to each side.
        assert_eq!(head[1], Cmd::Line((4.0, 3.0)));
        assert_eq!(head[2], Cmd::Line((4.0, -3.0)));
        assert!(
            arrow_head(
                (0.0, 0.0),
                (0.0, 0.0),
                1.0,
                Arrow {
                    kind: ArrowKind::Oval,
                    width: ArrowSize::Small,
                    length: ArrowSize::Small
                }
            )
            .is_empty()
        );
    }
}
