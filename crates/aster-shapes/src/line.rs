//! Caps and joins of outlines, and how far an arrowhead takes the line
//! back: the line stops where the head's back edge is, so that it does not
//! show under the head, and a dashed line starts its dashes behind it.

use crate::arrow::{Arrow, ArrowKind};
use crate::{Cmd, Point, finite};

/// How the ends of a line are capped (`cap` of `a:ln`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LineCap {
    /// `flat`: the line ends at its end point.
    #[default]
    Flat,
    /// `rnd`.
    Round,
    /// `sq`.
    Square,
}

impl LineCap {
    /// The cap a `cap` value names; unknown names are flat.
    pub fn from_name(name: &str) -> LineCap {
        match name.trim() {
            "rnd" => LineCap::Round,
            "sq" => LineCap::Square,
            _ => LineCap::Flat,
        }
    }

    /// The value of the `cap` attribute.
    pub fn name(self) -> &'static str {
        match self {
            LineCap::Flat => "flat",
            LineCap::Round => "rnd",
            LineCap::Square => "sq",
        }
    }
}

/// How two segments of a line meet (`a:round`, `a:bevel`, `a:miter`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LineJoin {
    #[default]
    Round,
    Bevel,
    Miter,
}

impl LineJoin {
    /// The join the local name of a child of `a:ln` stands for.
    pub fn from_element(name: &str) -> Option<LineJoin> {
        match name {
            "round" => Some(LineJoin::Round),
            "bevel" => Some(LineJoin::Bevel),
            "miter" => Some(LineJoin::Miter),
            _ => None,
        }
    }

    /// The local name of the child element of `a:ln`.
    pub fn element(self) -> &'static str {
        match self {
            LineJoin::Round => "round",
            LineJoin::Bevel => "bevel",
            LineJoin::Miter => "miter",
        }
    }
}

/// How far an arrowhead of `arrow` on a line `line_width` wide covers the
/// line, measured back from the end point along the line. The same unit as
/// `line_width`.
pub fn arrow_inset(line_width: f64, arrow: Arrow) -> f64 {
    let unit = finite(line_width).max(1.5);
    let length = unit * arrow.length.factor();
    // Where the back edge of the head is: its base for a triangle, the
    // notch for the barbed kinds, the far side for the dot and the diamond,
    // which sit on the end point. A little less, so that no gap shows.
    let back = match arrow.kind {
        ArrowKind::Triangle => length,
        ArrowKind::Arrow => length * 0.8,
        ArrowKind::Stealth => length * 0.6,
        ArrowKind::Oval | ArrowKind::Diamond => length / 2.0,
    };
    (back - unit * 0.1).max(0.0)
}

fn lerp(a: Point, b: Point, t: f64) -> Point {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

fn dist(a: Point, b: Point) -> f64 {
    (b.0 - a.0).hypot(b.1 - a.1)
}

/// One step of an open path with the point it starts at.
#[derive(Clone, Copy)]
struct Seg {
    from: Point,
    cmd: Cmd,
}

impl Seg {
    fn point(&self, t: f64) -> Point {
        match self.cmd {
            Cmd::Line(p) | Cmd::Move(p) => lerp(self.from, p, t),
            Cmd::Quad(a, p) => {
                let (x, y) = (lerp(self.from, a, t), lerp(a, p, t));
                lerp(x, y, t)
            }
            Cmd::Cubic(a, b, p) => {
                let (x, y, z) = (lerp(self.from, a, t), lerp(a, b, t), lerp(b, p, t));
                lerp(lerp(x, y, t), lerp(y, z, t), t)
            }
            Cmd::Close => self.from,
        }
    }

    fn end(&self) -> Point {
        self.cmd.end().unwrap_or(self.from)
    }

    /// Length; a curve is walked in 24 straight pieces.
    fn length(&self) -> f64 {
        match self.cmd {
            Cmd::Line(_) | Cmd::Move(_) | Cmd::Close => dist(self.from, self.end()),
            _ => {
                let mut last = self.from;
                let mut sum = 0.0;
                for i in 1..=24 {
                    let p = self.point(f64::from(i) / 24.0);
                    sum += dist(last, p);
                    last = p;
                }
                sum
            }
        }
    }

    /// The parameter at which `amount` of the length is behind.
    fn param_at(&self, amount: f64) -> f64 {
        if matches!(self.cmd, Cmd::Line(_)) {
            let length = self.length();
            return if length > 1e-12 {
                (amount / length).clamp(0.0, 1.0)
            } else {
                0.0
            };
        }
        let mut last = self.from;
        let mut sum = 0.0;
        for i in 1..=96 {
            let t = f64::from(i) / 96.0;
            let p = self.point(t);
            let step = dist(last, p);
            if sum + step >= amount {
                let inside = if step > 1e-12 {
                    (amount - sum) / step
                } else {
                    0.0
                };
                return (f64::from(i - 1) + inside) / 96.0;
            }
            sum += step;
            last = p;
        }
        1.0
    }

    /// The part up to parameter `t`.
    fn before(&self, t: f64) -> Cmd {
        match self.cmd {
            Cmd::Quad(a, _) => Cmd::Quad(lerp(self.from, a, t), self.point(t)),
            Cmd::Cubic(a, b, _) => {
                let (x, y) = (lerp(self.from, a, t), lerp(a, b, t));
                Cmd::Cubic(x, lerp(x, y, t), self.point(t))
            }
            _ => Cmd::Line(self.point(t)),
        }
    }

    /// The part from parameter `t` on, as a step from `self.point(t)`.
    fn after(&self, t: f64) -> Cmd {
        match self.cmd {
            Cmd::Quad(a, p) => Cmd::Quad(lerp(a, p, t), p),
            Cmd::Cubic(a, b, p) => {
                let (y, z) = (lerp(a, b, t), lerp(b, p, t));
                Cmd::Cubic(lerp(y, z, t), z, p)
            }
            _ => Cmd::Line(self.end()),
        }
    }
}

/// An open path with `head` taken off its start and `tail` off its end,
/// along the path (for the room an arrowhead takes). A path with more than
/// one piece or a close is returned as it is; the two together never take
/// more than nine tenths of the path, so that something is left.
pub fn shorten(cmds: &[Cmd], head: f64, tail: f64) -> Vec<Cmd> {
    let (head, tail) = (finite(head).max(0.0), finite(tail).max(0.0));
    if head <= 0.0 && tail <= 0.0 {
        return cmds.to_vec();
    }
    let Some(Cmd::Move(start)) = cmds.first().copied() else {
        return cmds.to_vec();
    };
    if cmds[1..]
        .iter()
        .any(|c| matches!(c, Cmd::Move(_) | Cmd::Close))
    {
        return cmds.to_vec();
    }
    let mut segs: Vec<Seg> = Vec::new();
    let mut from = start;
    for cmd in &cmds[1..] {
        segs.push(Seg { from, cmd: *cmd });
        from = cmd.end().unwrap_or(from);
    }
    let total: f64 = segs.iter().map(Seg::length).sum();
    if total <= 1e-9 {
        return cmds.to_vec();
    }
    let room = total * 0.9;
    let scale = if head + tail > room {
        room / (head + tail)
    } else {
        1.0
    };
    let (mut head, mut tail) = (head * scale, tail * scale);
    // The end.
    while tail > 1e-9 {
        let Some(last) = segs.last().copied() else {
            break;
        };
        let length = last.length();
        if length <= tail && segs.len() > 1 {
            segs.pop();
            tail -= length;
        } else {
            let t = last.param_at((length - tail).max(0.0));
            let cmd = last.before(t);
            if let Some(slot) = segs.last_mut() {
                slot.cmd = cmd;
            }
            break;
        }
    }
    // The start.
    let mut begin = start;
    while head > 1e-9 {
        let Some(first) = segs.first().copied() else {
            break;
        };
        let length = first.length();
        if length <= head && segs.len() > 1 {
            begin = first.end();
            segs.remove(0);
            if let Some(next) = segs.first_mut() {
                next.from = begin;
            }
            head -= length;
        } else {
            let t = first.param_at(head.min(length));
            begin = first.point(t);
            let cmd = first.after(t);
            if let Some(slot) = segs.first_mut() {
                slot.from = begin;
                slot.cmd = cmd;
            }
            break;
        }
    }
    let mut out = vec![Cmd::Move(begin)];
    out.extend(segs.iter().map(|s| s.cmd));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ArrowSize;

    #[test]
    fn a_line_is_shortened_at_both_ends_and_a_curve_keeps_its_shape() {
        let line = [Cmd::Move((0.0, 0.0)), Cmd::Line((10.0, 0.0))];
        assert_eq!(
            shorten(&line, 2.0, 3.0),
            vec![Cmd::Move((2.0, 0.0)), Cmd::Line((7.0, 0.0))]
        );
        // Never all of it.
        let all = shorten(&line, 20.0, 20.0);
        let Cmd::Line(end) = all[1] else {
            panic!("a line stays a line")
        };
        assert!(end.0 > 0.0 && end.0 < 10.0);
        let curve = [
            Cmd::Move((0.0, 0.0)),
            Cmd::Cubic((0.0, 5.0), (5.0, 10.0), (10.0, 10.0)),
        ];
        let cut = shorten(&curve, 1.0, 1.0);
        assert!(matches!(cut[1], Cmd::Cubic(..)));
        assert!(cut[0] != curve[0]);
        // Several pieces: whole segments go.
        let bent = [
            Cmd::Move((0.0, 0.0)),
            Cmd::Line((1.0, 0.0)),
            Cmd::Line((1.0, 10.0)),
        ];
        assert_eq!(
            shorten(&bent, 2.0, 0.0),
            vec![Cmd::Move((1.0, 1.0)), Cmd::Line((1.0, 10.0))]
        );
        // A closed path is left alone.
        let closed = [Cmd::Move((0.0, 0.0)), Cmd::Line((1.0, 0.0)), Cmd::Close];
        assert_eq!(shorten(&closed, 1.0, 1.0), closed.to_vec());
    }

    #[test]
    fn the_inset_follows_the_head() {
        let arrow = |kind, length| Arrow {
            kind,
            width: ArrowSize::Medium,
            length,
        };
        let small = arrow_inset(2.0, arrow(ArrowKind::Triangle, ArrowSize::Small));
        let large = arrow_inset(2.0, arrow(ArrowKind::Triangle, ArrowSize::Large));
        assert!(small > 3.0 && small < 4.0 && large > 9.0 && large < 10.0);
        assert!(
            arrow_inset(2.0, arrow(ArrowKind::Stealth, ArrowSize::Medium))
                < arrow_inset(2.0, arrow(ArrowKind::Triangle, ArrowSize::Medium))
        );
        assert!(arrow_inset(f64::NAN, arrow(ArrowKind::Oval, ArrowSize::Small)) >= 0.0);
    }

    #[test]
    fn caps_and_joins_have_names() {
        assert_eq!(LineCap::from_name("rnd"), LineCap::Round);
        assert_eq!(LineCap::from_name("x"), LineCap::Flat);
        assert_eq!(LineCap::Square.name(), "sq");
        assert_eq!(LineJoin::from_element("miter"), Some(LineJoin::Miter));
        assert_eq!(LineJoin::from_element("x"), None);
        assert_eq!(LineJoin::Bevel.element(), "bevel");
    }
}
