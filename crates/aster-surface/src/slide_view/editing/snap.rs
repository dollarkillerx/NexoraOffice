//! The arithmetic of smart guides, with no view in it: lines the moving
//! frame can snap to, the nearest of them within reach on each axis, the
//! lines to show, and equal gaps.
//!
//! Everything is in EMU on the slide, as `f64`. A *vertical* line is one at
//! an `x`, a *horizontal* line one at a `y`; each knows how far it extends
//! along the other axis, which is where the dashed line is drawn.

/// A box on the slide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Bounds {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl Bounds {
    pub fn new(left: f64, top: f64, right: f64, bottom: f64) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    /// From the tuple `Pose::drawn_bounds` gives.
    pub fn of((left, top, right, bottom): (f64, f64, f64, f64)) -> Self {
        Self::new(left, top, right, bottom)
    }

    pub fn width(&self) -> f64 {
        self.right - self.left
    }

    pub fn shifted(&self, dx: f64, dy: f64) -> Self {
        Self::new(
            self.left + dx,
            self.top + dy,
            self.right + dx,
            self.bottom + dy,
        )
    }

    pub fn union(&self, other: &Bounds) -> Bounds {
        Bounds::new(
            self.left.min(other.left),
            self.top.min(other.top),
            self.right.max(other.right),
            self.bottom.max(other.bottom),
        )
    }

    /// The same box with the axes swapped.
    fn turned(&self) -> Bounds {
        Bounds::new(self.top, self.left, self.bottom, self.right)
    }

    /// The three lines across one axis: its near edge, middle and far edge.
    fn x_lines(&self) -> [f64; 3] {
        [self.left, (self.left + self.right) / 2.0, self.right]
    }

    fn y_lines(&self) -> [f64; 3] {
        [self.top, (self.top + self.bottom) / 2.0, self.bottom]
    }
}

/// A line to snap to: where it is, and the stretch of the other axis it
/// belongs to (the extent of the shape it is a line of).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Line {
    pub pos: f64,
    pub from: f64,
    pub to: f64,
}

/// Everything a moving frame can snap to, collected once at the start of a
/// drag.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Targets {
    /// Lines at an `x`, extending along `y`.
    pub vertical: Vec<Line>,
    /// Lines at a `y`, extending along `x`.
    pub horizontal: Vec<Line>,
    /// The boxes of the shapes there are, for equal gaps.
    pub boxes: Vec<Bounds>,
}

impl Targets {
    /// The lines of a shape or group box: its edges and its middle.
    pub fn add_box(&mut self, b: Bounds) {
        for x in b.x_lines() {
            self.vertical.push(Line {
                pos: x,
                from: b.top,
                to: b.bottom,
            });
        }
        for y in b.y_lines() {
            self.horizontal.push(Line {
                pos: y,
                from: b.left,
                to: b.right,
            });
        }
    }

    /// The slide's own edges and centre lines.
    pub fn add_page(&mut self, width: f64, height: f64) {
        self.add_box(Bounds::new(0.0, 0.0, width, height));
    }

    /// A drawing guide: a line right across the slide.
    pub fn add_guide(&mut self, vertical: bool, pos: f64, width: f64, height: f64) {
        if vertical {
            self.vertical.push(Line {
                pos,
                from: 0.0,
                to: height,
            });
        } else {
            self.horizontal.push(Line {
                pos,
                from: 0.0,
                to: width,
            });
        }
    }
}

/// A dashed line to show: a vertical one at `pos` (an `x`) or a horizontal
/// one (a `y`), from `from` to `to` along the other axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shown {
    pub vertical: bool,
    pub pos: f64,
    pub from: f64,
    pub to: f64,
}

/// One of two equal gaps to mark: the stretch `from` to `to` along the axis
/// it is measured on (`horizontal`: along x), drawn at `across` on the other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Gap {
    pub horizontal: bool,
    pub from: f64,
    pub to: f64,
    pub across: f64,
}

/// What snapping decided: how far to move the frame more, and what to show.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Snapped {
    pub dx: f64,
    pub dy: f64,
    pub lines: Vec<Shown>,
    pub gaps: Vec<Gap>,
}

/// Two positions this close are the same line.
const SAME: f64 = 0.5;

/// The move that takes the nearest of `own` onto the nearest of `lines`,
/// when it is within `reach`.
fn best_offset(own: [f64; 3], lines: &[Line], reach: f64) -> Option<f64> {
    let mut best: Option<f64> = None;
    for line in lines {
        for o in own {
            let d = line.pos - o;
            if d.abs() <= reach && best.is_none_or(|b| d.abs() < b.abs()) {
                best = Some(d);
            }
        }
    }
    best
}

/// The lines of `targets` that the moved box's `own` lines lie on, as
/// lines to show: one for each position, from the moving box to the
/// farthest shape on it.
fn shown_lines(
    vertical: bool,
    own: [f64; 3],
    across: (f64, f64),
    lines: &[Line],
    out: &mut Vec<Shown>,
) {
    let mut positions: Vec<f64> = Vec::new();
    for line in lines {
        if own.iter().any(|o| (o - line.pos).abs() <= SAME)
            && !positions.iter().any(|p| (p - line.pos).abs() <= SAME)
        {
            positions.push(line.pos);
        }
    }
    for pos in positions {
        let (mut from, mut to) = across;
        for line in lines.iter().filter(|l| (l.pos - pos).abs() <= SAME) {
            from = from.min(line.from);
            to = to.max(line.to);
        }
        out.push(Shown {
            vertical,
            pos,
            from,
            to,
        });
    }
}

/// Snap a box that is being moved. `moving` is where the pointer has put
/// it; `locked` is an axis the pointer holds still (Shift), which does not
/// snap. Snapping to lines comes first; where an axis found no line, equal
/// gaps get their turn.
pub(crate) fn snap_move(
    moving: Bounds,
    targets: &Targets,
    reach: f64,
    locked: (bool, bool),
) -> Snapped {
    let mut out = Snapped::default();
    if !locked.0 {
        out.dx = best_offset(moving.x_lines(), &targets.vertical, reach).unwrap_or(0.0);
    }
    if !locked.1 {
        out.dy = best_offset(moving.y_lines(), &targets.horizontal, reach).unwrap_or(0.0);
    }
    let line_x = !locked.0 && best_offset(moving.x_lines(), &targets.vertical, reach).is_some();
    let line_y = !locked.1 && best_offset(moving.y_lines(), &targets.horizontal, reach).is_some();
    if !locked.0
        && !line_x
        && let Some((c, gaps)) = equal_gaps(moving.shifted(0.0, out.dy), &targets.boxes, reach)
    {
        out.dx = c;
        out.gaps.extend(gaps);
    }
    if !locked.1
        && !line_y
        && let Some((c, gaps)) = equal_gaps(
            moving.shifted(out.dx, 0.0).turned(),
            &turned_all(&targets.boxes),
            reach,
        )
    {
        out.dy = c;
        out.gaps.extend(gaps.into_iter().map(Gap::turned));
    }
    let now = moving.shifted(out.dx, out.dy);
    if line_x {
        shown_lines(
            true,
            now.x_lines(),
            (now.top, now.bottom),
            &targets.vertical,
            &mut out.lines,
        );
    }
    if line_y {
        shown_lines(
            false,
            now.y_lines(),
            (now.left, now.right),
            &targets.horizontal,
            &mut out.lines,
        );
    }
    out
}

/// The position an edge at `pos` snaps to, when a line is within `reach`.
pub(crate) fn edge_target(pos: f64, lines: &[Line], reach: f64) -> Option<f64> {
    best_offset([pos; 3], lines, reach).map(|d| pos + d)
}

/// The lines to show for the edges of a resized box: `edges_x` and
/// `edges_y` are the dragged edges, which are on a line when one is within a
/// hair of them.
pub(crate) fn edge_lines(
    resized: Bounds,
    edges_x: &[f64],
    edges_y: &[f64],
    targets: &Targets,
) -> Vec<Shown> {
    let mut out = Vec::new();
    for &x in edges_x {
        shown_lines(
            true,
            [x; 3],
            (resized.top, resized.bottom),
            &targets.vertical,
            &mut out,
        );
    }
    for &y in edges_y {
        shown_lines(
            false,
            [y; 3],
            (resized.left, resized.right),
            &targets.horizontal,
            &mut out,
        );
    }
    out.dedup_by(|a, b| a.vertical == b.vertical && (a.pos - b.pos).abs() <= SAME);
    out
}

fn turned_all(boxes: &[Bounds]) -> Vec<Bounds> {
    boxes.iter().map(Bounds::turned).collect()
}

impl Gap {
    /// The gap with the axes swapped back.
    fn turned(self) -> Gap {
        Gap {
            horizontal: !self.horizontal,
            ..self
        }
    }
}

/// Equal gaps along x for `moving`, among `boxes`: the move along x that
/// makes the gap to a neighbour as wide as that neighbour's gap to the next
/// one, or the two gaps on either side equal; and the gaps to mark.
fn equal_gaps(moving: Bounds, boxes: &[Bounds], reach: f64) -> Option<(f64, Vec<Gap>)> {
    let overlaps = |a: &Bounds, b: &Bounds| a.top < b.bottom && a.bottom > b.top;
    let row: Vec<&Bounds> = boxes.iter().filter(|b| overlaps(b, &moving)).collect();
    // The nearest on each side, by the gap to it.
    let left = row
        .iter()
        .filter(|b| b.right <= moving.left + reach)
        .max_by(|a, b| a.right.total_cmp(&b.right))
        .copied();
    let right = row
        .iter()
        .filter(|b| b.left >= moving.right - reach)
        .min_by(|a, b| a.left.total_cmp(&b.left))
        .copied();
    let across = |a: &Bounds, b: &Bounds| {
        let (top, bottom) = (a.top.max(b.top), a.bottom.min(b.bottom));
        (top + bottom) / 2.0
    };
    let mut options: Vec<(f64, Vec<Gap>)> = Vec::new();
    if let Some(l) = left {
        // The gap between `l` and the shape before it.
        let before = boxes
            .iter()
            .filter(|b| overlaps(b, l) && b.right <= l.left)
            .max_by(|a, b| a.right.total_cmp(&b.right));
        if let Some(a) = before {
            let g = l.left - a.right;
            if g > SAME {
                let c = l.right + g - moving.left;
                options.push((
                    c,
                    vec![
                        Gap {
                            horizontal: true,
                            from: a.right,
                            to: l.left,
                            across: across(a, l),
                        },
                        Gap {
                            horizontal: true,
                            from: l.right,
                            to: l.right + g,
                            across: across(l, &moving),
                        },
                    ],
                ));
            }
        }
    }
    if let Some(r) = right {
        let after = boxes
            .iter()
            .filter(|b| overlaps(b, r) && b.left >= r.right)
            .min_by(|a, b| a.left.total_cmp(&b.left));
        if let Some(c) = after {
            let g = c.left - r.right;
            if g > SAME {
                let move_by = r.left - g - moving.right;
                options.push((
                    move_by,
                    vec![
                        Gap {
                            horizontal: true,
                            from: r.right,
                            to: c.left,
                            across: across(r, c),
                        },
                        Gap {
                            horizontal: true,
                            from: r.left - g,
                            to: r.left,
                            across: across(r, &moving),
                        },
                    ],
                ));
            }
        }
    }
    if let (Some(l), Some(r)) = (left, right)
        && l.right < r.left
    {
        let spare = r.left - l.right - moving.width();
        if spare > 0.0 {
            let gap = spare / 2.0;
            let c = l.right + gap - moving.left;
            options.push((
                c,
                vec![
                    Gap {
                        horizontal: true,
                        from: l.right,
                        to: l.right + gap,
                        across: across(l, &moving),
                    },
                    Gap {
                        horizontal: true,
                        from: r.left - gap,
                        to: r.left,
                        across: across(r, &moving),
                    },
                ],
            ));
        }
    }
    options
        .into_iter()
        .filter(|(c, _)| c.abs() <= reach)
        .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn targets(boxes: &[Bounds]) -> Targets {
        let mut t = Targets::default();
        t.add_page(1000.0, 600.0);
        for b in boxes {
            t.add_box(*b);
            t.boxes.push(*b);
        }
        t
    }

    fn b(l: f64, t: f64, r: f64, bo: f64) -> Bounds {
        Bounds::new(l, t, r, bo)
    }

    #[test]
    fn an_edge_within_reach_snaps_and_one_outside_does_not() {
        let t = targets(&[b(100.0, 100.0, 200.0, 150.0)]);
        // The moving left edge at 203: three from the neighbour's right edge.
        let s = snap_move(b(203.0, 310.0, 253.0, 350.0), &t, 5.0, (false, false));
        assert_eq!(s.dx, -3.0);
        assert_eq!(s.dy, 0.0);
        assert_eq!(s.lines.len(), 1);
        assert!(s.lines[0].vertical);
        assert_eq!(s.lines[0].pos, 200.0);
        // The line spans the neighbour and the moving box.
        assert_eq!((s.lines[0].from, s.lines[0].to), (100.0, 350.0));
        let far = snap_move(b(210.0, 310.0, 260.0, 350.0), &t, 5.0, (false, false));
        assert_eq!((far.dx, far.dy), (0.0, 0.0));
        assert!(far.lines.is_empty());
    }

    #[test]
    fn the_nearest_candidate_wins_on_each_axis() {
        let t = targets(&[b(100.0, 100.0, 200.0, 150.0), b(204.0, 400.0, 300.0, 450.0)]);
        // Left edge at 202: 2 from 200 and 2 from 204 (tie: first), top near
        // nothing.
        let s = snap_move(b(201.0, 250.0, 251.0, 290.0), &t, 5.0, (false, false));
        assert_eq!(s.dx, -1.0);
        let s = snap_move(b(202.5, 250.0, 280.0, 290.0), &t, 5.0, (false, false));
        assert_eq!(s.dx, 1.5);
    }

    #[test]
    fn centres_and_the_slide_snap_too() {
        let t = targets(&[b(100.0, 100.0, 300.0, 200.0)]);
        // The moving centre at 202 is two from the neighbour's centre (200).
        let s = snap_move(b(152.0, 300.0, 252.0, 340.0), &t, 5.0, (false, false));
        assert_eq!(s.dx, -2.0);
        // Near the slide's middle line (x = 500).
        let s = snap_move(b(447.0, 300.0, 547.0, 340.0), &t, 5.0, (false, false));
        assert_eq!(s.dx, 3.0);
        // The slide's left edge.
        let s = snap_move(b(3.0, 300.0, 53.0, 340.0), &t, 5.0, (false, false));
        assert_eq!(s.dx, -3.0);
        assert_eq!(s.lines[0].pos, 0.0);
    }

    #[test]
    fn both_axes_snap_independently_and_a_locked_axis_does_not() {
        let t = targets(&[b(100.0, 100.0, 200.0, 150.0)]);
        let moving = b(98.0, 152.0, 148.0, 192.0);
        let s = snap_move(moving, &t, 5.0, (false, false));
        assert_eq!((s.dx, s.dy), (2.0, -2.0));
        let s = snap_move(moving, &t, 5.0, (true, false));
        assert_eq!((s.dx, s.dy), (0.0, -2.0));
    }

    #[test]
    fn reach_is_in_the_unit_of_the_slide() {
        // The same pointer position, two zoom levels: 6 pixels are 6 / per
        // EMU, so a long reach on a small zoom.
        let t = targets(&[b(100.0, 100.0, 200.0, 150.0)]);
        let moving = b(300.0, 300.0, 350.0, 340.0);
        let (small, large) = (6.0 / 0.01, 6.0 / 0.1);
        assert_eq!(snap_move(moving, &t, small, (false, false)).dx, -100.0);
        assert_eq!(snap_move(moving, &t, large, (false, false)).dx, 0.0);
    }

    #[test]
    fn a_gap_equal_to_the_one_before_it_snaps() {
        // Two boxes in a row with a gap of 50; the moving box nearly one
        // gap to the right of the second.
        let first = b(0.0, 100.0, 100.0, 150.0);
        let second = b(150.0, 100.0, 250.0, 150.0);
        let t = targets(&[first, second]);
        let s = snap_move(b(303.0, 110.0, 363.0, 150.0), &t, 5.0, (false, false));
        // No line within reach of the moving box on x (second's right edge
        // is 250, the box is at 303), so the equal gap takes it to 300.
        assert_eq!(s.dx, -3.0);
        assert_eq!(s.gaps.len(), 2);
        assert!(s.gaps.iter().all(|g| g.horizontal));
        assert_eq!((s.gaps[0].from, s.gaps[0].to), (100.0, 150.0));
        assert_eq!((s.gaps[1].from, s.gaps[1].to), (250.0, 300.0));
    }

    #[test]
    fn a_box_between_two_snaps_to_the_middle() {
        let a = b(0.0, 100.0, 100.0, 150.0);
        let c = b(300.0, 100.0, 400.0, 150.0);
        let t = targets(&[a, c]);
        // The gap left for a 60-wide box is 200: 70 each side, so the box
        // goes to 170..230.
        let s = snap_move(b(173.0, 110.0, 233.0, 150.0), &t, 5.0, (false, false));
        assert_eq!(s.dx, -3.0);
        assert_eq!(s.gaps.len(), 2);
        assert_eq!(s.gaps[0].to - s.gaps[0].from, s.gaps[1].to - s.gaps[1].from);
    }

    #[test]
    fn equal_gaps_work_along_y_too() {
        let a = b(100.0, 10.0, 150.0, 110.0);
        let c = b(100.0, 160.0, 150.0, 260.0);
        let t = targets(&[a, c]);
        let s = snap_move(b(110.0, 313.0, 150.0, 373.0), &t, 5.0, (false, false));
        assert_eq!(s.dy, -3.0);
        assert_eq!(s.gaps.len(), 2);
        assert!(s.gaps.iter().all(|g| !g.horizontal));
    }

    #[test]
    fn a_line_wins_over_an_equal_gap() {
        let first = b(0.0, 100.0, 100.0, 150.0);
        let second = b(150.0, 100.0, 250.0, 150.0);
        let t = targets(&[first, second]);
        // The moving left edge is 2 from the second's right edge (250) and
        // 3 from the equal gap's place (300 is not reached: 252 + ...).
        let s = snap_move(b(252.0, 110.0, 312.0, 150.0), &t, 5.0, (false, false));
        assert_eq!(s.dx, -2.0);
        assert!(s.gaps.is_empty());
    }

    #[test]
    fn nothing_snaps_with_no_targets_and_odd_numbers_do_not_panic() {
        let s = snap_move(
            b(1.0, 1.0, 2.0, 2.0),
            &Targets::default(),
            5.0,
            (false, false),
        );
        assert_eq!(s, Snapped::default());
        let t = targets(&[b(f64::NAN, 0.0, 1.0, 1.0), b(0.0, 0.0, f64::INFINITY, 1.0)]);
        let _ = snap_move(b(1.0, 1.0, 2.0, 2.0), &t, 5.0, (false, false));
    }

    #[test]
    fn an_edge_snaps_to_the_nearest_line() {
        let t = targets(&[b(100.0, 100.0, 200.0, 150.0)]);
        assert_eq!(edge_target(203.0, &t.vertical, 5.0), Some(200.0));
        assert_eq!(edge_target(210.0, &t.vertical, 5.0), None);
        let resized = b(100.0, 300.0, 200.0, 340.0);
        let lines = edge_lines(resized, &[200.0], &[], &t);
        assert_eq!(lines.len(), 1);
        assert_eq!((lines[0].from, lines[0].to), (100.0, 340.0));
    }
}
