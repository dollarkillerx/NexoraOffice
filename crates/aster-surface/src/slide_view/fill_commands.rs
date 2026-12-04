//! Commands for gradient fills, transparency and the size of arrowheads.
//!
//! Like the other look commands (see `styling`) they act on every shape of
//! the selection that can take them, commit a composition first, are one step
//! of undo, and return false (leaving no step) where there is nothing to act
//! on or nothing would change.

use aster_slides::{ArrowSize, Fill, Gradient, Rgba};

use super::SlideView;
use super::styling::{normalise, takes_fill, takes_line};

/// The most stops a gradient set here has.
pub const MAX_GRADIENT_STOPS: usize = aster_slides::fill_set::MAX_STOPS;

/// Which end of a line an arrowhead is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrowEnd {
    /// The start of the line (`a:headEnd`).
    Head,
    /// The end of the line (`a:tailEnd`).
    Tail,
    Both,
}

/// Percent (0 to 100, 100 opaque) as the alpha byte of a colour.
fn alpha_byte(percent: f64) -> u8 {
    (percent.clamp(0.0, 100.0) * 255.0 / 100.0).round() as u8
}

fn percent(alpha: u8) -> f64 {
    f64::from(alpha) * 100.0 / 255.0
}

impl SlideView {
    /// Whether [`SlideView::set_gradient`] has a shape (or table cell) to
    /// act on: the same as [`SlideView::can_set_fill`].
    pub fn can_set_gradient(&self) -> bool {
        self.can_set_fill()
    }

    /// The gradient the first selected shape that takes a fill has; `None`
    /// when it has another fill or the selection has no such shape.
    pub fn shape_gradient(&self) -> Option<Gradient> {
        let index = *self.styled(takes_fill).first()?;
        match &self.shape_at_index(index)?.fill {
            Some(Fill::Gradient(gradient)) => Some(gradient.clone()),
            _ => None,
        }
    }

    /// Fill the selected shapes (and cells) with a linear gradient: stops
    /// are a position from 0 to 1 and a colour with its alpha, at most
    /// [`MAX_GRADIENT_STOPS`] of them, sorted by position here (positions
    /// outside 0 to 1 are cut to it); `angle` is the direction in degrees,
    /// clockwise from left to right (90 is top to bottom). Fewer than two
    /// stops, or an angle that is not a number, changes nothing. False where
    /// there is no shape that takes a fill or they all have it already.
    pub fn set_gradient(&mut self, stops: &[(f32, Rgba)], angle: f64) -> bool {
        self.commit_preedit();
        if stops.len() < 2 || !angle.is_finite() {
            return false;
        }
        let mut stops: Vec<(f32, Rgba)> = stops
            .iter()
            .filter(|(position, _)| position.is_finite())
            .map(|(position, color)| (position.clamp(0.0, 1.0), *color))
            .take(MAX_GRADIENT_STOPS)
            .collect();
        if stops.len() < 2 {
            return false;
        }
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        let wanted = Fill::linear(stops, normalise(angle));
        let targets = self.styled(takes_fill);
        let ranges = self.cell_ranges();
        if targets.is_empty() && ranges.is_empty() {
            return false;
        }
        self.edit(None, move |slide, _, _| {
            let mut changed = false;
            for (index, range) in &ranges {
                if let Some(table) = slide.shapes.get_mut(*index).and_then(|s| s.table.as_mut()) {
                    changed |= table.set_fill(*range, Some(Some(wanted.clone())));
                }
            }
            for &index in &targets {
                if let Some(shape) = slide.shapes.get_mut(index)
                    && takes_fill(shape)
                    && shape.fill.as_ref() != Some(&wanted)
                {
                    shape.fill = Some(wanted.clone());
                    changed = true;
                }
            }
            changed
        })
    }

    // --- Transparency ---

    /// The shapes of the selection with a fill that has a transparency to
    /// set: a colour, a gradient or a picture.
    fn alpha_fill_targets(&self) -> Vec<usize> {
        self.styled(takes_fill)
            .into_iter()
            .filter(|&i| {
                matches!(
                    self.shape_at_index(i).and_then(|s| s.fill.as_ref()),
                    Some(Fill::Solid(_) | Fill::Gradient(_) | Fill::Picture(_))
                )
            })
            .collect()
    }

    /// Whether [`SlideView::set_fill_alpha`] has a shape to act on: one with
    /// a colour or gradient fill.
    pub fn can_set_fill_alpha(&self) -> bool {
        !self.alpha_fill_targets().is_empty()
    }

    /// How opaque the fill of the first selected shape that has a colour,
    /// gradient or picture fill is, in percent (100 opaque, 0 clear); a gradient's is
    /// that of its first stop. `None` when there is no such shape.
    pub fn fill_alpha(&self) -> Option<f64> {
        let index = *self.alpha_fill_targets().first()?;
        match self.shape_at_index(index)?.fill.as_ref()? {
            Fill::Solid(color) => Some(percent(color[3])),
            Fill::Gradient(gradient) => gradient.stops.first().map(|(_, color)| percent(color[3])),
            Fill::Picture(picture) => Some(f64::from(picture.alpha) * 100.0),
        }
    }

    /// Make the fills of the selected shapes this opaque (0 to 100 percent,
    /// 100 being opaque); every stop of a gradient gets it, a picture is
    /// made as opaque (`a:alphaModFix`). The colours are
    /// not changed, and a file's scheme colours stay scheme colours when
    /// saved (only their `a:alpha` is written). False where there is no
    /// colour or gradient fill or they have it already.
    pub fn set_fill_alpha(&mut self, percent: f64) -> bool {
        self.commit_preedit();
        if !percent.is_finite() {
            return false;
        }
        let targets = self.alpha_fill_targets();
        if targets.is_empty() {
            return false;
        }
        let alpha = alpha_byte(percent);
        self.edit(None, move |slide, _, _| {
            let mut changed = false;
            for &index in &targets {
                match slide.shapes.get_mut(index).and_then(|s| s.fill.as_mut()) {
                    Some(Fill::Solid(color)) if color[3] != alpha => {
                        color[3] = alpha;
                        changed = true;
                    }
                    Some(Fill::Gradient(gradient)) => {
                        for (_, color) in &mut gradient.stops {
                            if color[3] != alpha {
                                color[3] = alpha;
                                changed = true;
                            }
                        }
                    }
                    Some(Fill::Picture(picture)) => {
                        let wanted = (percent.clamp(0.0, 100.0) / 100.0) as f32;
                        if (picture.alpha - wanted).abs() > f32::EPSILON {
                            picture.alpha = wanted;
                            changed = true;
                        }
                    }
                    _ => {}
                }
            }
            changed
        })
    }

    fn alpha_line_targets(&self) -> Vec<usize> {
        self.styled(takes_line)
            .into_iter()
            .filter(|&i| self.shape_at_index(i).is_some_and(|s| s.line.is_some()))
            .collect()
    }

    /// Whether [`SlideView::set_line_alpha`] has an outline to act on.
    pub fn can_set_line_alpha(&self) -> bool {
        !self.alpha_line_targets().is_empty()
    }

    /// How opaque the outline of the first selected shape that has one is,
    /// in percent; `None` when there is none.
    pub fn line_alpha(&self) -> Option<f64> {
        let index = *self.alpha_line_targets().first()?;
        Some(percent(self.shape_at_index(index)?.line?.color[3]))
    }

    /// Make the outlines of the selected shapes this opaque (0 to 100
    /// percent). False where there is no outline or they have it already.
    pub fn set_line_alpha(&mut self, percent: f64) -> bool {
        self.commit_preedit();
        if !percent.is_finite() {
            return false;
        }
        let targets = self.alpha_line_targets();
        if targets.is_empty() {
            return false;
        }
        let alpha = alpha_byte(percent);
        self.edit(None, move |slide, _, _| {
            let mut changed = false;
            for &index in &targets {
                if let Some(line) = slide.shapes.get_mut(index).and_then(|s| s.line.as_mut())
                    && line.color[3] != alpha
                {
                    line.color[3] = alpha;
                    changed = true;
                }
            }
            changed
        })
    }

    // --- Arrowhead sizes ---

    /// Whether [`SlideView::set_arrow_size`] has an arrowhead to act on: a
    /// selected line with a head or a tail.
    pub fn can_set_arrow_size(&self) -> bool {
        self.line_targets().into_iter().any(|i| {
            self.shape_at_index(i)
                .and_then(|s| s.line)
                .is_some_and(|line| line.head.is_some() || line.tail.is_some())
        })
    }

    /// Give the arrowheads at `end` of the selected lines this width (across
    /// the line) and length (along it); an end without an arrowhead stays
    /// without. The kind of arrowhead stays, and saving writes only the `w`
    /// and `len` of the head. False where there is no arrowhead or they have
    /// this size already. [`SlideView::line_ends`] says what size they have.
    pub fn set_arrow_size(&mut self, end: ArrowEnd, width: ArrowSize, length: ArrowSize) -> bool {
        self.commit_preedit();
        let targets = self.line_targets();
        if targets.is_empty() {
            return false;
        }
        self.edit(None, move |slide, _, _| {
            let mut changed = false;
            for &index in &targets {
                let Some(line) = slide.shapes.get_mut(index).and_then(|s| s.line.as_mut()) else {
                    continue;
                };
                let ends = [
                    (end != ArrowEnd::Tail).then_some(&mut line.head),
                    (end != ArrowEnd::Head).then_some(&mut line.tail),
                ];
                for slot in ends.into_iter().flatten() {
                    if let Some(arrow) = slot
                        && (arrow.width != width || arrow.length != length)
                    {
                        arrow.width = width;
                        arrow.length = length;
                        changed = true;
                    }
                }
            }
            changed
        })
    }
}
