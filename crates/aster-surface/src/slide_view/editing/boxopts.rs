//! The options of a text box (Format Shape, Text Box): how it fits its
//! text, the space between its edge and its text, whether lines wrap, and
//! the columns.
//!
//! The commands act on the selected shapes that take text (a table's cells
//! have no such options here); each is one step of undo, commits a
//! composition first, and works the shrink scale and the height of a box
//! that fits its text out again. The text direction (`vert`) and the
//! direction of the columns are options of the same kind.

use aster_slides::{AutoFit, TextBody, TextDirection};

use super::SlideView;
use super::targets::reduce;

/// What a text box dialog shows; `None` in a field: the shapes differ.
#[derive(Clone, Debug, PartialEq)]
pub struct BoxOptions {
    pub fit: Option<AutoFit>,
    /// Left, top, right, bottom, EMU.
    pub insets: Option<[i64; 4]>,
    pub wrap: Option<bool>,
    /// The number of columns and the space between them, EMU.
    pub columns: Option<(u32, i64)>,
    /// The columns run from the right to the left.
    pub column_rtl: Option<bool>,
    /// Which way the lines run.
    pub direction: Option<TextDirection>,
}

/// The most an inset or the space between columns can be, EMU.
const MAX_SPACE: i64 = 51_206_400;
/// The most columns a box has.
const MAX_COLUMNS: u32 = 16;

impl SlideView {
    /// The selected shapes the options act on.
    fn box_shapes(&self) -> Vec<usize> {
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
                    .is_some_and(|s| s.table.is_none() && s.takes_text())
            })
            .collect()
    }

    /// Whether the options have a shape to act on, and may be changed: no
    /// show is running and no composition is in progress.
    pub fn can_set_text_box(&self) -> bool {
        !self.presenting && !self.is_composing() && !self.box_shapes().is_empty()
    }

    /// The options of the selected shapes' text boxes; `None` when there
    /// is no such shape.
    pub fn text_box(&self) -> Option<BoxOptions> {
        let slide = self.presentation.slides.get(self.current)?;
        let defaults = TextBody::default();
        let bodies: Vec<&TextBody> = self
            .box_shapes()
            .into_iter()
            .filter_map(|i| slide.shapes.get(i))
            .map(|s| s.text.as_ref().unwrap_or(&defaults))
            .collect();
        if bodies.is_empty() {
            return None;
        }
        Some(BoxOptions {
            fit: reduce(bodies.iter().map(|b| b.fit()).collect())?,
            insets: reduce(bodies.iter().map(|b| b.insets).collect())?,
            wrap: reduce(bodies.iter().map(|b| b.wrap).collect())?,
            columns: reduce(
                bodies
                    .iter()
                    .map(|b| (b.columns, b.column_spacing))
                    .collect(),
            )?,
            column_rtl: reduce(bodies.iter().map(|b| b.column_rtl).collect())?,
            direction: reduce(bodies.iter().map(|b| b.direction).collect())?,
        })
    }

    /// Whether [`SlideView::set_text_direction`] has a shape to act on (as
    /// [`SlideView::can_set_text_box`]).
    pub fn can_set_text_direction(&self) -> bool {
        self.can_set_text_box()
    }

    /// Which way the lines of the selected boxes run; `None` when there is
    /// no such box or they differ.
    pub fn text_direction(&self) -> Option<TextDirection> {
        self.text_box()?.direction
    }

    /// Make the lines of the selected boxes run this way: across the box
    /// (`Horizontal`), turned a quarter clockwise or anticlockwise, East
    /// Asian vertical text, stacked upright letters or Mongolian. The box
    /// is fitted to its text again (a box that fits its text grows
    /// sideways when its lines run down). False where there is no box or
    /// they run this way already; a composition in progress is committed
    /// first.
    pub fn set_text_direction(&mut self, direction: TextDirection) -> bool {
        self.edit_boxes(move |body| {
            if body.direction == direction {
                return false;
            }
            body.direction = direction;
            true
        })
    }

    /// Make the columns of the selected boxes run from the right to the
    /// left (or back to left to right). The same refusals as
    /// [`SlideView::set_columns`].
    pub fn set_columns_rtl(&mut self, rtl: bool) -> bool {
        self.edit_boxes(move |body| {
            if body.column_rtl == rtl {
                return false;
            }
            body.column_rtl = rtl;
            true
        })
    }

    /// Choose how the selected boxes fit their text: not at all, the text
    /// shrinking (its scale is worked out), or the shape growing and
    /// shrinking with the text (its height is worked out now and again after
    /// each edit). False where there is no box or it fits already.
    pub fn set_autofit(&mut self, fit: AutoFit) -> bool {
        self.edit_boxes(move |body| {
            if body.fit() == fit {
                return false;
            }
            body.set_fit(fit);
            true
        })
    }

    /// Set the space between the edges of the selected boxes and their text,
    /// EMU: each from 0 to 56 inches.
    pub fn set_insets(&mut self, left: i64, top: i64, right: i64, bottom: i64) -> bool {
        let insets = [left, top, right, bottom].map(|v| v.clamp(0, MAX_SPACE));
        self.edit_boxes(move |body| {
            if body.insets == insets {
                return false;
            }
            body.insets = insets;
            true
        })
    }

    /// Wrap the lines of the selected boxes at their edge, or let them run.
    pub fn set_wrap(&mut self, wrap: bool) -> bool {
        self.edit_boxes(move |body| {
            if body.wrap == wrap {
                return false;
            }
            body.wrap = wrap;
            true
        })
    }

    /// Set the columns of the selected boxes: their number (1 to 16) and
    /// the space between them (EMU, 0 to 56 inches).
    pub fn set_columns(&mut self, count: u32, spacing: i64) -> bool {
        let count = count.clamp(1, MAX_COLUMNS);
        let spacing = spacing.clamp(0, MAX_SPACE);
        self.edit_boxes(move |body| {
            if (body.columns, body.column_spacing) == (count, spacing) {
                return false;
            }
            body.columns = count;
            body.column_spacing = spacing;
            true
        })
    }

    /// Change the text bodies of the boxes selected with `f` (which returns
    /// whether it changed one), fit them again, and make it one step.
    fn edit_boxes(&mut self, f: impl Fn(&mut TextBody) -> bool) -> bool {
        self.commit_preedit();
        let shapes = self.box_shapes();
        if shapes.is_empty() || self.presenting {
            return false;
        }
        let Some(mut slide) = self.presentation.slides.get(self.current).cloned() else {
            return false;
        };
        let levels = slide.look.text.clone();
        let mut changed = false;
        for i in shapes {
            let Some(shape) = slide.shapes.get_mut(i) else {
                continue;
            };
            let done = {
                let body = shape.text.get_or_insert_with(|| TextBody {
                    levels: Some(levels.clone()),
                    ..TextBody::default()
                });
                body.ensure_paragraph();
                f(body)
            };
            if done {
                changed = true;
                super::body::shrink_to_fit(&mut self.shaper, shape);
                super::body::grow_to_fit(&mut self.shaper, shape);
            }
        }
        if !changed {
            return false;
        }
        self.edit(None, move |current, _, _| {
            *current = slide;
            true
        })
    }
}
