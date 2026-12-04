//! Smart guides: while shapes are dragged by the pointer, the moving frame's
//! edges and middle lines snap to those of the other shapes of the slide,
//! to the slide's own edges and middle, to equal gaps and to the drawing
//! guides when they are shown (`guides.rs`); the line that caused the snap
//! is drawn dashed across the shapes concerned.
//!
//! What snaps and how:
//!
//! - moving one shape or several (`Drag::Move`, `Drag::Many`): the box
//!   around what moves, as drawn (a rotated shape by its bounding box),
//!   snaps in x and y on its own. Shift (one axis only) holds the other
//!   axis: it does not snap. The lines come from the shapes of the slide
//!   that are not the layout's or master's and not part of what moves (a
//!   group counts by its box, and so do its members), collected once at the
//!   start of the drag;
//! - resizing one shape (`Drag::Resize`): the dragged edge snaps to the
//!   same lines. With Shift (keep the proportions) one axis snaps and the
//!   other follows; if the proportions then move the edge off the line,
//!   nothing snaps. A rotated or flipped shape does not snap when resized
//!   (its edges are not the edges of its box), and the box around a group
//!   or several shapes (`Drag::Box`) does not either;
//! - how near is "near": [`REACH`] logical pixels, so the same on any zoom;
//! - Alt held during the drag (the window passes it to
//!   [`SlideView::drag_with`]) turns snapping off for that drag;
//!   [`SlideView::set_smart_guides`] turns it off altogether; arrow-key
//!   nudges never snap.

use aster_slides::{Frame, Pose, Slide};
use vello_cpu::kurbo::{Line, Point, Rect, Shape as _, Stroke, Vec2};

use super::snap::{Bounds, Gap, Shown, Targets, edge_lines, edge_target, snap_move};
use super::{Handle, color, resize};
use crate::slide_view::SlideView;

/// How near the dragged edges must come to a line to snap, logical pixels.
pub const REACH: f64 = 6.0;

/// The colour of the dashed lines smart guides show (red, green, blue,
/// alpha): the window may theme it later.
pub const SNAP_LINE_COLOR: [u8; 4] = [0xE8, 0x2F, 0x7E, 0xFF];

/// What smart guides and drawing guides remember between events.
#[derive(Debug, Default)]
pub(crate) struct SnapState {
    /// Smart guides turned off by the menu.
    pub(super) smart_off: bool,
    /// Alt is held for the drag in progress.
    pub(super) alt: bool,
    /// The lines to snap to, collected at the first event of a drag.
    cache: Option<Targets>,
    /// What the last snap showed: dashed lines and equal gaps.
    shown: Vec<Shown>,
    gaps: Vec<Gap>,
    /// Drawing guides (see `guides.rs`).
    pub(super) guides: super::guides::GuideState,
}

impl SnapState {
    /// A press or release: nothing is cached or shown any more.
    pub(super) fn end(&mut self) -> bool {
        self.cache = None;
        self.alt = false;
        let had = !self.shown.is_empty() || !self.gaps.is_empty();
        self.shown.clear();
        self.gaps.clear();
        had
    }
}

impl SlideView {
    /// Whether dragged shapes snap (smart guides on, and Alt not held).
    fn snapping(&self) -> bool {
        !self.snap.smart_off && !self.snap.alt
    }

    /// Smart guides on or off (on to begin with): a menu toggle.
    pub fn set_smart_guides(&mut self, on: bool) {
        if self.snap.smart_off == !on {
            return;
        }
        self.snap.smart_off = !on;
        if !on {
            self.snap.end();
        }
        self.touch();
    }

    pub fn smart_guides(&self) -> bool {
        !self.snap.smart_off
    }

    /// [`SlideView::drag`] with the modifiers: `alt` is Option (Alt) held,
    /// which turns snapping off for this drag.
    pub fn drag_with(&mut self, x: f64, y: f64, shift: bool, alt: bool) -> bool {
        self.snap.alt = alt;
        self.drag(x, y, shift)
    }

    /// The dashed lines and equal gaps of the last snap, for tests and
    /// the status bar: `(vertical, position, from, to)` in EMU.
    pub fn snap_lines(&self) -> Vec<(bool, i64, i64, i64)> {
        self.snap
            .shown
            .iter()
            .map(|l| {
                (
                    l.vertical,
                    l.pos.round() as i64,
                    l.from.round() as i64,
                    l.to.round() as i64,
                )
            })
            .collect()
    }

    /// The equal gaps marked by the last snap: `(horizontal, from, to)`.
    pub fn snap_gaps(&self) -> Vec<(bool, i64, i64)> {
        self.snap
            .gaps
            .iter()
            .map(|g| (g.horizontal, g.from.round() as i64, g.to.round() as i64))
            .collect()
    }

    /// The reach of a snap in EMU on this slide at this zoom.
    fn reach_emu(&self) -> f64 {
        let (_, per) = self.page();
        REACH * self.s() / per.max(1e-12)
    }

    /// Collect what a drag of `shapes` (and `groups`) can snap to.
    fn collect_targets(&self, shapes: &[usize], groups: &[u32]) -> Targets {
        let mut targets = Targets::default();
        let Some(slide) = self.presentation.slides.get(self.current) else {
            return targets;
        };
        let (w, h) = self.presentation.size;
        targets.add_page(w as f64, h as f64);
        // The groups that hold something that moves are not lines to snap
        // to either.
        let mut blocked: Vec<u32> = groups.to_vec();
        for &i in shapes {
            let mut at = slide.shapes.get(i).and_then(|s| s.group);
            for _ in 0..300 {
                let Some(id) = at else { break };
                blocked.push(id);
                at = slide.group_at(id).and_then(|g| g.parent);
            }
        }
        for (i, shape) in slide.shapes.iter().enumerate() {
            if shape.inherited || shapes.contains(&i) {
                continue;
            }
            let b = Bounds::of(Pose::of(shape).drawn_bounds());
            targets.add_box(b);
            targets.boxes.push(b);
        }
        for group in &slide.groups {
            if !blocked.contains(&group.id) {
                targets.add_box(Bounds::of(group.pose.drawn_bounds()));
            }
        }
        if self.snap.guides.shown {
            for guide in &self.presentation.guides {
                targets.add_guide(
                    guide.orientation == aster_slides::GuideOrientation::Vertical,
                    guide.position as f64,
                    w as f64,
                    h as f64,
                );
            }
        }
        targets
    }

    /// The box around frames as drawn, with the rotations the slide's
    /// shapes have.
    fn drawn_union(slide: &Slide, frames: &[(usize, Frame)]) -> Option<Bounds> {
        let mut all: Option<Bounds> = None;
        for (i, frame) in frames {
            let Some(shape) = slide.shapes.get(*i) else {
                continue;
            };
            let pose = Pose {
                frame: *frame,
                rotation: shape.rotation,
                ..Pose::default()
            };
            let b = Bounds::of(pose.drawn_bounds());
            all = Some(all.map_or(b, |a| a.union(&b)));
        }
        all
    }

    /// Remember what a snap showed; true when it differs from before.
    fn show_snap(&mut self, lines: Vec<Shown>, gaps: Vec<Gap>) {
        if self.snap.shown != lines || self.snap.gaps != gaps {
            self.snap.shown = lines;
            self.snap.gaps = gaps;
            self.touch();
        }
    }

    /// The pointer's move of `delta` EMU for the shapes `moving` (their
    /// frames as the drag began), `groups` moving with them, taken to where
    /// the box around them snaps. `shift` is the one-axis lock.
    pub(super) fn snap_delta(
        &mut self,
        moving: &[(usize, Frame)],
        groups: &[u32],
        delta: Vec2,
        shift: bool,
    ) -> Vec2 {
        if !self.snapping() {
            self.show_snap(Vec::new(), Vec::new());
            return delta;
        }
        let Some(slide) = self.presentation.slides.get(self.current) else {
            return delta;
        };
        let Some(start) = Self::drawn_union(slide, moving) else {
            return delta;
        };
        if self.snap.cache.is_none() {
            let shapes: Vec<usize> = moving.iter().map(|m| m.0).collect();
            self.snap.cache = Some(self.collect_targets(&shapes, groups));
        }
        let reach = self.reach_emu();
        let locked = (shift && delta.x == 0.0, shift && delta.y == 0.0);
        let proposed = start.shifted(delta.x.round(), delta.y.round());
        let Some(targets) = self.snap.cache.as_ref() else {
            return delta;
        };
        let snapped = snap_move(proposed, targets, reach, locked);
        self.show_snap(snapped.lines, snapped.gaps);
        Vec2::new(delta.x + snapped.dx, delta.y + snapped.dy)
    }

    /// A shape resized by dragging `handle`: `resized` is the frame the
    /// pointer asks for (from `frame` by `delta`); the result has the
    /// dragged edges on a line when one is within reach.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn snap_resize(
        &mut self,
        shape: usize,
        frame: Frame,
        handle: Handle,
        delta: Vec2,
        keep: bool,
        line: bool,
        resized: Frame,
    ) -> Frame {
        let plain = self
            .presentation
            .slides
            .get(self.current)
            .and_then(|s| s.shapes.get(shape))
            .is_some_and(|s| s.rotation == 0.0 && !s.flip_h && !s.flip_v);
        if !self.snapping() || !plain {
            self.show_snap(Vec::new(), Vec::new());
            return resized;
        }
        if self.snap.cache.is_none() {
            self.snap.cache = Some(self.collect_targets(&[shape], &[]));
        }
        let reach = self.reach_emu();
        let Some(targets) = self.snap.cache.clone() else {
            return resized;
        };
        let (fx, fy) = handle.at();
        let edge_x = |f: &Frame| match fx {
            x if x == 0.0 => Some(f.x as f64),
            x if x == 1.0 => Some((f.x + f.width) as f64),
            _ => None,
        };
        let edge_y = |f: &Frame| match fy {
            y if y == 0.0 => Some(f.y as f64),
            y if y == 1.0 => Some((f.y + f.height) as f64),
            _ => None,
        };
        // How far each dragged edge is from the line it would snap to.
        let want_x =
            edge_x(&resized).and_then(|p| Some((edge_target(p, &targets.vertical, reach)?, p)));
        let want_y =
            edge_y(&resized).and_then(|p| Some((edge_target(p, &targets.horizontal, reach)?, p)));
        let mut options: Vec<(Vec2, f64, bool)> = Vec::new();
        if let Some((t, p)) = want_x {
            options.push((Vec2::new(t - p, 0.0), t, true));
        }
        if let Some((t, p)) = want_y {
            options.push((Vec2::new(0.0, t - p), t, false));
        }
        let corner = fx != 0.5 && fy != 0.5;
        let result = if options.is_empty() {
            None
        } else if !(keep && corner) {
            // Both edges snap, each on its own.
            let extra = options.iter().fold(Vec2::ZERO, |a, o| a + o.0);
            Some(resize(frame, handle, delta + extra, keep, line))
        } else {
            // One axis snaps and the other follows; the nearer first, and
            // only when the proportions leave the edge on the line.
            options.sort_by(|a, b| {
                (a.0.x.abs() + a.0.y.abs()).total_cmp(&(b.0.x.abs() + b.0.y.abs()))
            });
            options.iter().find_map(|(extra, target, along_x)| {
                let done = resize(frame, handle, delta + *extra, keep, line);
                let at = if *along_x {
                    edge_x(&done)
                } else {
                    edge_y(&done)
                }?;
                ((at - target).abs() <= 1.0).then_some(done)
            })
        };
        let Some(done) = result else {
            self.show_snap(Vec::new(), Vec::new());
            return resized;
        };
        let bounds = Bounds::new(
            done.x as f64,
            done.y as f64,
            (done.x + done.width) as f64,
            (done.y + done.height) as f64,
        );
        let xs: Vec<f64> = edge_x(&done).into_iter().collect();
        let ys: Vec<f64> = edge_y(&done).into_iter().collect();
        let lines = edge_lines(bounds, &xs, &ys, &targets);
        self.show_snap(lines, Vec::new());
        done
    }

    /// Draw what smart guides show: dashed lines across the shapes that
    /// line up, and the equal gaps.
    pub(super) fn draw_snap(&mut self, page: Rect) {
        if self.snap.shown.is_empty() && self.snap.gaps.is_empty() {
            return;
        }
        let s = self.s();
        let (_, per) = self.page();
        let at = |x: f64, y: f64| Point::new(page.x0 + x * per, page.y0 + y * per);
        self.ctx.set_transform(vello_cpu::kurbo::Affine::IDENTITY);
        self.ctx.set_paint(color(SNAP_LINE_COLOR));
        self.ctx
            .set_stroke(Stroke::new(s.max(1.0)).with_dashes(0.0, [4.0 * s, 3.0 * s]));
        for l in &self.snap.shown {
            let (a, b) = if l.vertical {
                (at(l.pos, l.from), at(l.pos, l.to))
            } else {
                (at(l.from, l.pos), at(l.to, l.pos))
            };
            self.ctx.stroke_path(&Line::new(a, b).to_path(0.1));
        }
        // A gap: a line across it with a short tick at each end.
        self.ctx.set_stroke(Stroke::new(s.max(1.0)));
        let tick = 4.0 * s;
        for g in &self.snap.gaps {
            let (a, b, ta, tb) = if g.horizontal {
                let (a, b) = (at(g.from, g.across), at(g.to, g.across));
                (
                    a,
                    b,
                    (Point::new(a.x, a.y - tick), Point::new(a.x, a.y + tick)),
                    (Point::new(b.x, b.y - tick), Point::new(b.x, b.y + tick)),
                )
            } else {
                let (a, b) = (at(g.across, g.from), at(g.across, g.to));
                (
                    a,
                    b,
                    (Point::new(a.x - tick, a.y), Point::new(a.x + tick, a.y)),
                    (Point::new(b.x - tick, b.y), Point::new(b.x + tick, b.y)),
                )
            };
            self.ctx.stroke_path(&Line::new(a, b).to_path(0.1));
            self.ctx.stroke_path(&Line::new(ta.0, ta.1).to_path(0.1));
            self.ctx.stroke_path(&Line::new(tb.0, tb.1).to_path(0.1));
        }
    }
}
