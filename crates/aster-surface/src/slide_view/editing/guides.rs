//! Drawing guides in the editor: showing them, grabbing and moving them
//! with the pointer, dragging one off the slide to delete it, adding them
//! by a command. The guides themselves are the presentation's
//! ([`aster_slides::guides`]); what is shown is a setting of this view
//! ([`SlideView::set_guides_shown`], off to begin with, as in PowerPoint),
//! and they are drawn in the editor only: not in thumbnails, the show or an
//! export.
//!
//! - A guide is a line right across the slide; it is grabbed within
//!   [`GRAB`] logical pixels of it, wherever that is on the view (it
//!   lies over the shapes). The cursor over one is [`Cursor::GuideVertical`]
//!   or [`Cursor::GuideHorizontal`] (a vertical line moves left and right).
//! - While one is dragged the window can show its position:
//!   [`SlideView::guide_drag`]. Dragged off the slide (the pointer outside
//!   the slide's rectangle) it is on its way to being deleted
//!   ([`GuideDrag::deleting`]); letting go there deletes it.
//! - Every change is one step of the history (move, delete, add), restored
//!   with its undo and redo like the rest, and it does not touch the
//!   selection.
//! - Shapes dragged on the slide snap to shown guides like to shape lines
//!   (`snapping.rs`).

use std::sync::Arc;

use aster_slides::{Guide, GuideOrientation};
use vello_cpu::kurbo::{Affine, Line, Point, Rect, Shape as _, Stroke};

use super::{Change, Cursor, Step, color};
use crate::slide_view::SlideView;

/// How near the pointer must be to a guide to take it, logical pixels.
pub const GRAB: f64 = 4.0;

/// A guide being dragged.
#[derive(Clone, Debug)]
pub(crate) struct Dragging {
    index: usize,
    before: Vec<Guide>,
    deleting: bool,
}

/// What the view remembers of the drawing guides.
#[derive(Debug, Default)]
pub(crate) struct GuideState {
    pub(super) shown: bool,
    drag: Option<Dragging>,
}

/// A guide being dragged, for the status bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuideDrag {
    /// Its place in [`aster_slides::Presentation::guides`].
    pub index: usize,
    pub orientation: GuideOrientation,
    /// Its position now, EMU from the top or left of the slide.
    pub position: i64,
    /// The pointer is off the slide: letting go deletes the guide.
    pub deleting: bool,
}

impl SlideView {
    /// Show or hide the drawing guides (hidden to begin with).
    pub fn set_guides_shown(&mut self, shown: bool) {
        if self.snap.guides.shown != shown {
            self.snap.guides.shown = shown;
            self.snap.guides.drag = None;
            self.touch();
        }
    }

    pub fn guides_shown(&self) -> bool {
        self.snap.guides.shown
    }

    /// The guide being dragged, if one is.
    pub fn guide_drag(&self) -> Option<GuideDrag> {
        let d = self.snap.guides.drag.as_ref()?;
        let guide = self.presentation.guides.get(d.index)?;
        Some(GuideDrag {
            index: d.index,
            orientation: guide.orientation,
            position: guide.position,
            deleting: d.deleting,
        })
    }

    /// Whether [`SlideView::add_guide`] can add one: a slide is on view.
    pub fn can_add_guide(&self) -> bool {
        self.count() > 0 && !self.presenting
    }

    /// Add a guide through the middle of the slide and show the guides.
    /// Returns the guide's index.
    pub fn add_guide(&mut self, orientation: GuideOrientation) -> Option<usize> {
        let (w, h) = self.presentation.size;
        let at = match orientation {
            GuideOrientation::Vertical => w / 2,
            GuideOrientation::Horizontal => h / 2,
        };
        self.add_guide_emu(orientation, at)
    }

    /// Add a guide where the view's point `(x, y)` (physical pixels) is, for
    /// a context menu; the point is clamped to the slide.
    pub fn add_guide_at(&mut self, orientation: GuideOrientation, x: f64, y: f64) -> Option<usize> {
        let (page, per) = self.page();
        let (w, h) = self.presentation.size;
        let at = match orientation {
            GuideOrientation::Vertical => ((x - page.x0) / per).clamp(0.0, w as f64),
            GuideOrientation::Horizontal => ((y - page.y0) / per).clamp(0.0, h as f64),
        };
        self.add_guide_emu(
            orientation,
            if at.is_finite() { at.round() as i64 } else { 0 },
        )
    }

    fn add_guide_emu(&mut self, orientation: GuideOrientation, at: i64) -> Option<usize> {
        self.commit_preedit();
        if !self.can_add_guide() {
            return None;
        }
        let before = self.presentation.guides.clone();
        let index = Arc::make_mut(&mut self.presentation).add_guide(orientation, at);
        self.snap.guides.shown = true;
        self.push_guides(before);
        Some(index)
    }

    /// Delete guide `index`; whether there was one.
    pub fn remove_guide(&mut self, index: usize) -> bool {
        self.commit_preedit();
        if index >= self.presentation.guides.len() {
            return false;
        }
        let before = self.presentation.guides.clone();
        Arc::make_mut(&mut self.presentation).remove_guide(index);
        self.snap.guides.drag = None;
        self.push_guides(before);
        true
    }

    /// Delete every guide; whether there were any.
    pub fn clear_guides(&mut self) -> bool {
        self.commit_preedit();
        if self.presentation.guides.is_empty() {
            return false;
        }
        let before = self.presentation.guides.clone();
        Arc::make_mut(&mut self.presentation).guides.clear();
        self.snap.guides.drag = None;
        self.push_guides(before);
        true
    }

    /// One step of history for the guides having changed from `before`.
    fn push_guides(&mut self, before: Vec<Guide>) {
        let after = self.presentation.guides.clone();
        let here = (self.current, self.selection.clone());
        self.push(Step {
            change: Change::Guides(before, after),
            before: here.clone(),
            after: here,
            typing: None,
        });
        self.touch();
    }

    /// The guide under a point of the view, if the guides are shown.
    fn guide_at(&self, point: Point) -> Option<usize> {
        if !self.snap.guides.shown || self.count() == 0 {
            return None;
        }
        let (page, per) = self.page();
        let reach = GRAB * self.s();
        let mut best: Option<(usize, f64)> = None;
        for (i, guide) in self.presentation.guides.iter().enumerate() {
            let d = match guide.orientation {
                GuideOrientation::Vertical => {
                    (point.x - (page.x0 + guide.position as f64 * per)).abs()
                }
                GuideOrientation::Horizontal => {
                    (point.y - (page.y0 + guide.position as f64 * per)).abs()
                }
            };
            if d <= reach && best.is_none_or(|(_, b)| d < b) {
                best = Some((i, d));
            }
        }
        best.map(|(i, _)| i)
    }

    /// A press on a guide takes it for dragging. `None` when it is not on one.
    pub(super) fn guide_press(&mut self, point: Point) -> Option<bool> {
        let index = self.guide_at(point)?;
        self.commit_preedit();
        self.snap.guides.drag = Some(Dragging {
            index,
            before: self.presentation.guides.clone(),
            deleting: false,
        });
        Some(false)
    }

    /// The pointer moved with a guide taken. `None` when none is.
    pub(super) fn guide_drag_to(&mut self, point: Point) -> Option<bool> {
        let mut d = self.snap.guides.drag.take()?;
        let (page, per) = self.page();
        let Some(orientation) = self.presentation.guides.get(d.index).map(|g| g.orientation) else {
            return Some(false);
        };
        let (coord, off) = match orientation {
            GuideOrientation::Vertical => {
                (point.x - page.x0, point.x < page.x0 || point.x > page.x1)
            }
            GuideOrientation::Horizontal => {
                (point.y - page.y0, point.y < page.y0 || point.y > page.y1)
            }
        };
        let position = (coord / per).clamp(-1.0e10, 1.0e10).round();
        let position = if position.is_finite() {
            position as i64
        } else {
            0
        };
        d.deleting = off;
        let changed = self.presentation.guides[d.index].position != position;
        if changed {
            Arc::make_mut(&mut self.presentation).guides[d.index].position = position;
        }
        self.snap.guides.drag = Some(d);
        self.touch();
        Some(changed)
    }

    /// Give up the guide being dragged: it goes back where it was and no
    /// step is made. False when none is dragged.
    pub(super) fn cancel_guide_drag(&mut self) -> bool {
        let Some(d) = self.snap.guides.drag.take() else {
            return false;
        };
        if self.presentation.guides != d.before {
            Arc::make_mut(&mut self.presentation).guides = d.before;
        }
        true
    }

    /// The button went up with a guide taken. `None` when none is.
    pub(super) fn guide_release(&mut self) -> Option<bool> {
        let d = self.snap.guides.drag.take()?;
        if d.deleting && d.index < self.presentation.guides.len() {
            Arc::make_mut(&mut self.presentation).remove_guide(d.index);
        }
        if self.presentation.guides == d.before {
            self.touch();
            return Some(false);
        }
        self.push_guides(d.before);
        Some(true)
    }

    /// The pointer over a guide.
    pub(super) fn guide_cursor(&self, point: Point) -> Option<Cursor> {
        let index = match &self.snap.guides.drag {
            Some(d) => d.index,
            None => self.guide_at(point)?,
        };
        Some(match self.presentation.guides.get(index)?.orientation {
            GuideOrientation::Vertical => Cursor::GuideVertical,
            GuideOrientation::Horizontal => Cursor::GuideHorizontal,
        })
    }

    /// Draw the guides across the view, when they are shown.
    pub(super) fn draw_guides(&mut self, page: Rect) {
        if !self.snap.guides.shown || self.presentation.guides.is_empty() {
            return;
        }
        let s = self.s();
        let (_, per) = self.page();
        let left = self.strip_width();
        let (w, h) = (f64::from(self.width), f64::from(self.height));
        let deleting = self.snap.guides.drag.as_ref().is_some_and(|d| d.deleting);
        let dragged = self.snap.guides.drag.as_ref().map(|d| d.index);
        self.ctx.set_transform(Affine::IDENTITY);
        self.ctx
            .set_stroke(Stroke::new(s.max(1.0)).with_dashes(0.0, [6.0 * s, 4.0 * s]));
        for (i, guide) in self.presentation.guides.iter().enumerate() {
            let [r, g, b] = guide.draw_color();
            // A guide on its way to deletion fades.
            let alpha = if deleting && dragged == Some(i) {
                0x60
            } else {
                0xFF
            };
            self.ctx.set_paint(color([r, g, b, alpha]));
            let line = match guide.orientation {
                GuideOrientation::Vertical => {
                    let x = page.x0 + guide.position as f64 * per;
                    if x < left || x > w {
                        continue;
                    }
                    Line::new((x, 0.0), (x, h))
                }
                GuideOrientation::Horizontal => {
                    let y = page.y0 + guide.position as f64 * per;
                    if y < 0.0 || y > h {
                        continue;
                    }
                    Line::new((left, y), (w, y))
                }
            };
            self.ctx.stroke_path(&line.to_path(0.1));
        }
    }
}
