//! Several shapes at once: selecting them (Shift or Cmd click, a rubber
//! band, select all), moving them together, aligning and distributing.
//!
//! With several shapes selected only moving is offered, by dragging one of
//! them or with the arrow keys (`nudge`); they have no resize handles. Each
//! is drawn with its own outline, and a dashed box surrounds them all.
//! Shapes of the layout and master (inherited) are never selected.

use aster_slides::{Frame, Geometry, Shape};
use vello_cpu::kurbo::{Affine, Point, Rect, Shape as _, Stroke};

use super::{CLICK_SLOP, Drag, Selection, color, shape_transform};
use crate::slide_view::SlideView;

/// An edge or centre line to align to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AlignEdge {
    Left,
    Center,
    Right,
    Top,
    Middle,
    Bottom,
}

/// The least movement of a shape for an alignment to count, EMU.
const EPSILON: f64 = 0.5;

/// A shape's drawn bounding box in EMU (left, top, right, bottom): its
/// frame turned by its rotation about its centre.
pub fn drawn_bounds(shape: &Shape) -> (f64, f64, f64, f64) {
    let f = shape.frame;
    let (w, h) = (f.width as f64, f.height as f64);
    let (cx, cy) = (f.x as f64 + w / 2.0, f.y as f64 + h / 2.0);
    let (sin, cos) = shape.rotation.to_radians().sin_cos();
    let half_w = (w / 2.0 * cos).abs() + (h / 2.0 * sin).abs();
    let half_h = (w / 2.0 * sin).abs() + (h / 2.0 * cos).abs();
    (cx - half_w, cy - half_h, cx + half_w, cy + half_h)
}

impl SlideView {
    // --- Selecting ---

    /// Select every shape of the slide that is its own (not the layout's or
    /// master's). With a caret in text the text is selected instead (see
    /// [`SlideView::select_all`]).
    pub(super) fn select_all_shapes(&mut self) -> bool {
        if self.strip_focus {
            return false;
        }
        self.commit_preedit();
        let Some(slide) = self.presentation.slides.get(self.current) else {
            return false;
        };
        let all: Vec<usize> = slide
            .shapes
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.inherited)
            .map(|(i, _)| i)
            .collect();
        if all.is_empty() {
            return false;
        }
        self.leave_text();
        let selection = self.band_selection(all);
        if self.selection == selection {
            return false;
        }
        self.selection = selection;
        self.touch();
        true
    }

    /// Select exactly these shapes of the current slide.
    pub fn select_shapes(&mut self, shapes: &[usize]) {
        self.leave_text();
        self.selection = self.valid(Selection::of(shapes.to_vec()));
        self.touch();
    }

    /// A shape's drawn bounding box on screen.
    fn screen_bounds(&self, shape: &Shape) -> Rect {
        let (rect, transform) = self.placed(shape);
        let corners = [
            Point::new(rect.x0, rect.y0),
            Point::new(rect.x1, rect.y0),
            Point::new(rect.x1, rect.y1),
            Point::new(rect.x0, rect.y1),
        ]
        .map(|p| transform * p);
        let mut bounds = Rect::new(corners[0].x, corners[0].y, corners[0].x, corners[0].y);
        for p in &corners[1..] {
            bounds = bounds.union_pt(*p);
        }
        bounds
    }

    /// A rubber band starts at `point`, on an empty place.
    pub(super) fn band_from(&self, point: Point) -> Option<Drag> {
        Some(Drag::Band {
            from: point,
            to: point,
            base: Vec::new(),
            moved: false,
        })
    }

    /// A press with Shift or Cmd, or on a shape of several selected. Returns
    /// `None` when it is none of those and the usual handling follows.
    pub(super) fn multi_press(
        &mut self,
        point: Point,
        shift: bool,
        toggle: bool,
        _was_strip: bool,
    ) -> Option<bool> {
        let hit = self.shape_at(point);
        let in_text = matches!(self.selection, Selection::Text { shape, .. }
            if self.inside_text(shape, point));
        let extend = toggle || (shift && !in_text);
        if !extend {
            let Selection::Shapes(list) = &self.selection else {
                return None;
            };
            let shape = hit.filter(|s| list.contains(s))?;
            self.commit_preedit();
            self.begin_many(point, Some(shape));
            return Some(true);
        }
        self.commit_preedit();
        let mut shapes = self.selection.shapes();
        self.leave_text();
        match hit {
            Some(shape) => {
                match shapes.iter().position(|&s| s == shape) {
                    Some(at) => {
                        shapes.remove(at);
                    }
                    None => shapes.push(shape),
                }
                self.selection = Selection::of(shapes);
                if self.selection.shapes().contains(&shape) {
                    match &self.selection {
                        Selection::Shapes(_) => self.begin_many(point, None),
                        _ => {
                            self.drag = Some(Drag::Pending {
                                shape,
                                from: point,
                                was_selected: false,
                                text_at: None,
                            });
                        }
                    }
                } else {
                    self.drag = None;
                }
            }
            None => {
                self.selection = Selection::of(shapes.clone());
                self.drag = Some(Drag::Band {
                    from: point,
                    to: point,
                    base: shapes,
                    moved: false,
                });
            }
        }
        self.touch();
        Some(true)
    }

    pub(super) fn begin_many(&mut self, point: Point, collapse: Option<usize>) {
        let index = self.current;
        let slide = &self.presentation.slides[index];
        let frames = self
            .selection
            .shapes()
            .into_iter()
            .filter_map(|i| Some((i, slide.shapes.get(i)?.frame)))
            .collect();
        let groups = self.moving_groups(slide);
        self.drag = Some(Drag::Many {
            from: point,
            frames,
            before: Box::new(slide.clone()),
            moved: false,
            collapse,
            groups,
            then: None,
        });
    }

    /// The pointer moved while several shapes are dragged or a band drawn.
    pub(super) fn multi_drag(&mut self, drag: Drag, point: Point, shift: bool) -> bool {
        let s = self.s();
        match drag {
            Drag::Many {
                from,
                frames,
                before,
                moved,
                collapse,
                groups,
                then,
            } => {
                if !moved && (point - from).hypot() <= CLICK_SLOP * s {
                    return false;
                }
                let (_, per) = self.page();
                let mut delta = (point - from) / per;
                if shift {
                    if delta.x.abs() > delta.y.abs() {
                        delta.y = 0.0;
                    } else {
                        delta.x = 0.0;
                    }
                }
                let moving_groups: Vec<u32> = groups.iter().map(|(id, _)| *id).collect();
                let delta = self.snap_delta(&frames, &moving_groups, delta, shift);
                let (dx, dy) = (delta.x.round() as i64, delta.y.round() as i64);
                let index = self.current;
                let slide = &mut std::sync::Arc::make_mut(&mut self.presentation).slides[index];
                let mut changed = false;
                for (shape, frame) in &frames {
                    if let Some(found) = slide.shapes.get_mut(*shape) {
                        let now = Frame {
                            x: frame.x + dx,
                            y: frame.y + dy,
                            ..*frame
                        };
                        if found.frame != now {
                            found.frame = now;
                            changed = true;
                        }
                    }
                }
                for (id, frame) in &groups {
                    if let Some(group) = slide.groups.iter_mut().find(|g| g.id == *id) {
                        let now = Frame {
                            x: frame.x + dx,
                            y: frame.y + dy,
                            ..*frame
                        };
                        if group.pose.frame != now {
                            group.pose.frame = now;
                            changed = true;
                        }
                    }
                }
                self.drag = Some(Drag::Many {
                    from,
                    frames,
                    before,
                    moved: true,
                    collapse,
                    groups,
                    then,
                });
                if changed {
                    self.forget(Some(index));
                }
                changed
            }
            Drag::Band {
                from, base, moved, ..
            } => {
                if !moved && (point - from).hypot() <= CLICK_SLOP * s {
                    return false;
                }
                let band = Rect::from_points(from, point);
                let slide = &self.presentation.slides[self.current];
                let mut shapes = base.clone();
                for (i, shape) in slide.shapes.iter().enumerate() {
                    if shape.inherited || shapes.contains(&i) {
                        continue;
                    }
                    let bounds = self.screen_bounds(shape);
                    if bounds.x0 <= band.x1
                        && bounds.x1 >= band.x0
                        && bounds.y0 <= band.y1
                        && bounds.y1 >= band.y0
                    {
                        shapes.push(i);
                    }
                }
                self.selection = self.band_selection(shapes);
                self.drag = Some(Drag::Band {
                    from,
                    to: point,
                    base,
                    moved: true,
                });
                self.touch();
                true
            }
            _ => false,
        }
    }

    /// The button went up after several shapes were dragged or a band drawn.
    pub(super) fn multi_release(&mut self, drag: Drag) -> bool {
        match drag {
            Drag::Many {
                before,
                moved,
                collapse,
                then,
                ..
            } => {
                if !moved {
                    // A click on one of them: that one alone.
                    if let Some(selection) = then {
                        self.selection = self.valid(selection);
                        self.touch();
                        return true;
                    }
                    if let Some(shape) = collapse {
                        self.selection = Selection::of(vec![shape]);
                        self.touch();
                        return true;
                    }
                    return false;
                }
                let index = self.current;
                let after = self.presentation.slides[index].clone();
                if after == *before {
                    return false;
                }
                let selection = self.selection.clone();
                self.push(super::Step {
                    change: super::Change::Slide(index, before, Box::new(after)),
                    before: (index, selection.clone()),
                    after: (index, selection),
                    typing: None,
                });
                true
            }
            Drag::Band { .. } => {
                self.touch();
                true
            }
            _ => false,
        }
    }

    /// The outlines of several selected shapes, and the rubber band.
    pub(super) fn draw_multi(&mut self, page: Rect) {
        let s = self.s();
        let accent = self.style.accent;
        let presentation = self.presentation.clone();
        let Some(slide) = presentation.slides.get(self.current) else {
            return;
        };
        if let Selection::Shapes(list) = self.selection.clone() {
            let per = page.width() / presentation.size.0.max(1) as f64;
            let line = (1.5 * s).round().max(1.0);
            let mut all: Option<Rect> = None;
            for index in list {
                let Some(shape) = slide.shapes.get(index) else {
                    continue;
                };
                let rect = Self::frame_rect(&shape.frame, page, per);
                self.ctx.set_transform(shape_transform(shape, rect));
                self.ctx.set_paint(color(accent));
                self.ctx.set_stroke(Stroke::new(line));
                if shape.geometry == Geometry::Line {
                    self.ctx.stroke_path(
                        &vello_cpu::kurbo::Line::new((rect.x0, rect.y0), (rect.x1, rect.y1))
                            .to_path(0.1),
                    );
                } else {
                    self.ctx.stroke_rect(&rect);
                }
                self.ctx.set_transform(Affine::IDENTITY);
                let bounds = self.screen_bounds(shape);
                all = Some(all.map_or(bounds, |a| a.union(bounds)));
            }
            if let Some(all) = all {
                self.ctx.set_paint(color(accent));
                self.ctx
                    .set_stroke(Stroke::new(s.max(1.0)).with_dashes(0.0, [4.0 * s, 3.0 * s]));
                self.ctx.stroke_rect(&all.inflate(3.0 * s, 3.0 * s));
            }
        }
        if let Some(Drag::Band {
            from,
            to,
            moved: true,
            ..
        }) = &self.drag
        {
            let band = Rect::from_points(*from, *to);
            let mut fill = accent;
            fill[3] = 0x28;
            self.ctx.set_paint(color(fill));
            self.ctx.fill_rect(&band);
            self.ctx.set_paint(color(accent));
            self.ctx.set_stroke(Stroke::new(s.max(1.0)));
            self.ctx.stroke_rect(&band);
        }
    }

    // --- Align and distribute ---

    /// The shapes alignment acts on: the selected ones that belong to the
    /// slide itself.
    fn arrangeable(&self) -> Vec<usize> {
        let Some(slide) = self.presentation.slides.get(self.current) else {
            return Vec::new();
        };
        self.selection
            .shapes()
            .into_iter()
            .filter(|&i| slide.shapes.get(i).is_some_and(|s| !s.inherited))
            .collect()
    }

    /// Whether [`SlideView::align`] has something to act on: one shape (it
    /// aligns to the slide) or several (to their common box).
    pub fn can_align(&self) -> bool {
        !self.strip_focus && !self.arrangeable().is_empty()
    }

    /// Whether [`SlideView::distribute`] has something to act on: three
    /// objects or more (a group counts as one), as in PowerPoint; the same
    /// for both axes.
    pub fn can_distribute(&self) -> bool {
        if self.strip_focus {
            return false;
        }
        let count = match &self.selection {
            Selection::Objects { .. } => self.selected_objects().len(),
            _ => self.arrangeable().len(),
        };
        count >= 3
    }

    /// Align the selected shapes to `edge`: one shape to the slide, several
    /// to the box around them all. Turned shapes align by the box they
    /// are drawn in. One step of the history.
    pub fn align(&mut self, edge: AlignEdge) -> bool {
        self.commit_preedit();
        let shapes = self.arrangeable();
        if shapes.is_empty() {
            return false;
        }
        if matches!(self.selection, Selection::Objects { .. }) {
            return self.align_objects(edge);
        }
        self.edit(None, |slide, _, (width, height)| {
            let bounds: Vec<(f64, f64, f64, f64)> = shapes
                .iter()
                .map(|&i| drawn_bounds(&slide.shapes[i]))
                .collect();
            let (x0, y0, x1, y1) = if shapes.len() == 1 {
                (0.0, 0.0, width as f64, height as f64)
            } else {
                bounds
                    .iter()
                    .fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |a, b| {
                        (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))
                    })
            };
            let mut changed = false;
            for (&i, b) in shapes.iter().zip(&bounds) {
                let (dx, dy) = match edge {
                    AlignEdge::Left => (x0 - b.0, 0.0),
                    AlignEdge::Center => ((x0 + x1) / 2.0 - (b.0 + b.2) / 2.0, 0.0),
                    AlignEdge::Right => (x1 - b.2, 0.0),
                    AlignEdge::Top => (0.0, y0 - b.1),
                    AlignEdge::Middle => (0.0, (y0 + y1) / 2.0 - (b.1 + b.3) / 2.0),
                    AlignEdge::Bottom => (0.0, y1 - b.3),
                };
                if dx.abs() > EPSILON || dy.abs() > EPSILON {
                    let frame = &mut slide.shapes[i].frame;
                    frame.x += dx.round() as i64;
                    frame.y += dy.round() as i64;
                    changed = true;
                }
            }
            changed
        })
    }

    /// Space the selected shapes evenly, left to right (`horizontal`) or top
    /// to bottom, with equal gaps between their drawn boxes. The outer two
    /// stay where they are; fewer than three are refused (see
    /// [`SlideView::can_distribute`]). One step of the history.
    pub fn distribute(&mut self, horizontal: bool) -> bool {
        self.commit_preedit();
        if !self.can_distribute() {
            return false;
        }
        let shapes = self.arrangeable();
        if matches!(self.selection, Selection::Objects { .. }) {
            return self.distribute_objects(horizontal);
        }
        self.edit(None, |slide, _, (width, height)| {
            // Start and end along the axis, by shape.
            let mut spans: Vec<(usize, f64, f64)> = shapes
                .iter()
                .map(|&i| {
                    let b = drawn_bounds(&slide.shapes[i]);
                    if horizontal {
                        (i, b.0, b.2)
                    } else {
                        (i, b.1, b.3)
                    }
                })
                .collect();
            spans.sort_by(|a, b| a.1.total_cmp(&b.1));
            let total: f64 = spans.iter().map(|s| s.2 - s.1).sum();
            let (start, end, gaps) = if spans.len() >= 3 {
                let end = spans.iter().map(|s| s.2).fold(f64::MIN, f64::max);
                (spans[0].1, end, (spans.len() - 1) as f64)
            } else {
                let size = if horizontal { width } else { height } as f64;
                (0.0, size, (spans.len() + 1) as f64)
            };
            let gap = (end - start - total) / gaps;
            let mut at = if spans.len() >= 3 { start } else { start + gap };
            let mut changed = false;
            for (i, from, to) in spans {
                let delta = at - from;
                at += (to - from) + gap;
                if delta.abs() > EPSILON {
                    let frame = &mut slide.shapes[i].frame;
                    if horizontal {
                        frame.x += delta.round() as i64;
                    } else {
                        frame.y += delta.round() as i64;
                    }
                    changed = true;
                }
            }
            changed
        })
    }
}
