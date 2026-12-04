//! The text body as a whole: the vertical anchor of the text in its shape,
//! and "shrink text on overflow", whose scale is worked out again when the
//! text of a shape changes.

use std::sync::Arc;

use aster_slides::{Anchor, EMU_PER_POINT, Shape, Slide, TextBody};
use aster_text::Shaper;

use super::SlideView;
use crate::slide_view::flow::{self, Layout};
use crate::slide_view::turned;

/// The size the text is laid out at to find its shrink scale.
pub(super) const FIT_PIXELS_PER_POINT: f64 = 4.0;

/// The scales PowerPoint goes through as text grows past its frame: the font
/// scale and the share taken off the line spacing, from no change to the
/// smallest it uses (a quarter of the size, 20 points of percent off the
/// spacing). They are tried in this order and the first that fits is kept.
pub const SHRINK_STEPS: [(f32, f32); 13] = [
    (1.0, 0.0),
    (1.0, 0.1),
    (0.925, 0.1),
    (0.925, 0.2),
    (0.85, 0.2),
    (0.775, 0.2),
    (0.7, 0.2),
    (0.625, 0.2),
    (0.55, 0.2),
    (0.475, 0.2),
    (0.4, 0.2),
    (0.325, 0.2),
    (0.25, 0.2),
];

impl SlideView {
    /// The shapes of the selection that have text, or can take some.
    fn text_shapes(&self) -> Vec<usize> {
        let Some(slide) = self.presentation.slides.get(self.current) else {
            return Vec::new();
        };
        self.selection
            .shapes()
            .into_iter()
            .filter(|&i| {
                slide
                    .shapes
                    .get(i)
                    .is_some_and(|s| s.takes_text() || (s.table.is_some() && !s.inherited))
            })
            .collect()
    }

    /// Whether [`SlideView::set_anchor`] has a shape to act on: a text
    /// shape is selected (or has the caret), and no show is running.
    pub fn can_set_anchor(&self) -> bool {
        !self.presenting && !self.text_shapes().is_empty()
    }

    /// Where the text of the selected shapes sits in them; `None` when
    /// there is no such shape or they differ.
    pub fn anchor(&self) -> Option<Anchor> {
        let slide = self.presentation.slides.get(self.current)?;
        let ranges = self.cell_ranges();
        let mut anchors = self.text_shapes().into_iter().filter_map(|i| {
            let shape = &slide.shapes[i];
            match &shape.table {
                // A table: its cells in the range, or all.
                Some(table) => {
                    let range = ranges.iter().find(|(s, _)| *s == i)?.1;
                    super::tables::origins(table, range)
                        .into_iter()
                        .find_map(|at| table.cell(at)?.text.as_ref().map(|b| b.anchor))
                }
                None => Some(shape.text.as_ref().map_or(Anchor::Top, |body| body.anchor)),
            }
        });
        let first = anchors.next()?;
        anchors.all(|a| a == first).then_some(first)
    }

    /// Put the text of the selected shapes at the top, middle or bottom of
    /// them (of a table, of its selected cells, or all of them); one step of
    /// undo. Returns whether anything changed; a composition in progress is
    /// committed first.
    pub fn set_anchor(&mut self, anchor: Anchor) -> bool {
        self.commit_preedit();
        let shapes = self.text_shapes();
        let ranges = self.cell_ranges();
        if shapes.is_empty() || self.presenting {
            return false;
        }
        self.edit(None, move |slide, _, _| {
            let levels = slide.look.text.clone();
            let mut changed = false;
            for i in shapes {
                let Some(shape) = slide.shapes.get_mut(i) else {
                    continue;
                };
                if let Some(table) = shape.table.as_mut() {
                    if let Some((_, range)) = ranges.iter().find(|(s, _)| *s == i) {
                        changed |= table.set_anchor(*range, anchor);
                    }
                    continue;
                }
                let body = shape.text.get_or_insert_with(|| TextBody {
                    levels: Some(levels.clone()),
                    ..TextBody::default()
                });
                body.ensure_paragraph();
                if body.anchor != anchor {
                    body.anchor = anchor;
                    changed = true;
                }
            }
            changed
        })
    }

    /// After an edit of slide `index` (`before` being the slide as it was):
    /// the bodies whose text or frame changed and that shrink their text on
    /// overflow get their scale worked out again.
    pub(super) fn fit_changed(&mut self, index: usize, before: &Slide) {
        let Some(slide) = self.presentation.slides.get(index) else {
            return;
        };
        let changed: Vec<usize> = slide
            .shapes
            .iter()
            .enumerate()
            .filter(|(i, shape)| {
                let was = before.shapes.get(*i);
                // The text changed, or the frame it fits in did (a resize,
                // a new layout, a paste).
                shape.text.as_ref().is_some_and(|body| body.shrink)
                    && (was.and_then(|s| s.text.as_ref()) != shape.text.as_ref()
                        || was.is_none_or(|s| {
                            (s.frame.width, s.frame.height)
                                != (shape.frame.width, shape.frame.height)
                        }))
            })
            .map(|(i, _)| i)
            .collect();
        if changed.is_empty() {
            return;
        }
        let mut fitted = slide.clone();
        for i in changed {
            shrink_to_fit(&mut self.shaper, &mut fitted.shapes[i]);
        }
        if fitted != self.presentation.slides[index] {
            Arc::make_mut(&mut self.presentation).slides[index] = fitted;
            // The text laid out with the old scale is out of date.
            self.forget(Some(index));
        }
    }
}

/// The layout a shape's body fits its text with: at [`FIT_PIXELS_PER_POINT`],
/// in a rectangle of the shape's frame (the lines as long as the frame is
/// along them) and the body's insets in text space. Returns it with the
/// two sides of the frame in EMU: along the lines and across them.
fn fit_layout(body: &TextBody, frame: aster_slides::Frame) -> (Layout<'_>, i64, i64) {
    let per_emu = FIT_PIXELS_PER_POINT / EMU_PER_POINT;
    let direction = body.direction;
    let (along, across) = if direction.is_vertical() {
        (frame.height, frame.width)
    } else {
        (frame.width, frame.height)
    };
    let layout = Layout {
        body,
        direction,
        width: along as f64 * per_emu,
        height: across as f64 * per_emu,
        insets: turned::local_insets(direction, body.insets.map(|inset| inset as f64 * per_emu)),
        wrap: body.wrap,
        px_per_emu: per_emu,
    };
    (layout, along, across)
}

/// Work out the scale of a shape's body that shrinks its text on overflow:
/// the first of [`SHRINK_STEPS`] at which the text fits the frame (all the
/// columns of it), or the last. Returns whether the body changed.
pub(super) fn shrink_to_fit(shaper: &mut Shaper, shape: &mut Shape) -> bool {
    let frame = shape.frame;
    let Some(body) = shape.text.as_mut().filter(|b| b.shrink) else {
        return false;
    };
    // The room the lines stack in: the frame across them, less the insets
    // that are on that side. Measured at four pixels a point: at one, the
    // glyph advances of small sizes are rounded so much that lines break
    // differently from the drawn ones.
    let room = {
        let (layout, _, _) = fit_layout(body, frame);
        layout.height - layout.insets[1] - layout.insets[3]
    };
    let (scale, reduction) = (body.font_scale, body.line_reduction);
    let mut fits = |body: &mut TextBody, step: (f32, f32)| {
        body.font_scale = step.0;
        body.line_reduction = step.1;
        let (layout, _, _) = fit_layout(body, frame);
        flow::lay_out(shaper, &layout).used <= room + 0.5
    };
    // The text only gets taller down the steps: find the first that fits.
    let (mut low, mut high) = (0, SHRINK_STEPS.len() - 1);
    if fits(body, SHRINK_STEPS[low]) {
        high = low;
    } else {
        while high - low > 1 {
            let middle = (low + high) / 2;
            if fits(body, SHRINK_STEPS[middle]) {
                high = middle;
            } else {
                low = middle;
            }
        }
    }
    body.font_scale = SHRINK_STEPS[high].0;
    body.line_reduction = SHRINK_STEPS[high].1;
    (scale, reduction) != (body.font_scale, body.line_reduction)
}

/// A text box that fits its text takes the size of it across its lines:
/// the height of the text of a box whose lines run along its width, the
/// width of one whose lines run down. With columns that is the least height
/// at which the text fits them (the last column does not run past it).
pub(super) fn grow_to_fit(shaper: &mut Shaper, shape: &mut Shape) {
    let frame = shape.frame;
    let Some(body) = shape.text.as_ref().filter(|b| b.grow) else {
        return;
    };
    let (layout, _, _) = fit_layout(body, frame);
    let per_emu = layout.px_per_emu;
    let used = flow::fitting_height(shaper, &layout);
    let insets = turned::local_insets(body.direction, body.insets);
    let size = ((used / per_emu).round() as i64 + insets[1] + insets[3]).max(1);
    if body.direction.is_vertical() {
        shape.frame.width = size;
    } else {
        shape.frame.height = size;
    }
}
