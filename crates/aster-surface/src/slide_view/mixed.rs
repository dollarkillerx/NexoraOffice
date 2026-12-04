//! Queries for the check marks of a selection of several shapes: a value
//! only when every shape the command would change agrees on it, `None`
//! when they differ (the plain queries of `styling` and `fill_commands`
//! answer with the first shape's value, which a check mark must not show).

use aster_slides::{Arrow, Fill};

use super::SlideView;
use super::styling::{LineEnds, LineStyle, takes_fill, takes_line};

/// How opaque a colour of this alpha is, in percent (as `fill_commands`).
fn percent(alpha: u8) -> f64 {
    f64::from(alpha) * 100.0 / 255.0
}

/// The one value of all the items, or `None` when there are none or they
/// differ.
fn shared<T: PartialEq>(mut items: impl Iterator<Item = T>) -> Option<T> {
    let first = items.next()?;
    items.all(|item| item == first).then_some(first)
}

impl SlideView {
    /// The outline of the selected shapes that take one when they all have
    /// the same (`Some(None)`: none of them has one); `None` when there is
    /// no such shape or they differ.
    pub fn shape_line_shared(&self) -> Option<Option<LineStyle>> {
        shared(self.styled(takes_line).into_iter().map(|index| {
            self.shape_at_index(index)
                .map(|shape| {
                    shape.line.map(|line| LineStyle {
                        color: line.color,
                        width: line.width as f64 / aster_slides::EMU_PER_POINT,
                        dash: line.dash,
                    })
                })
                // A shape that is gone differs from every other.
                .ok_or(())
        }))?
        .ok()
    }

    /// The arrowheads at the start and at the end of the selected lines,
    /// each when all the lines have the same there (`Some(None)`: none);
    /// `None` for an end where there is no line or they differ. The two
    /// ends are judged apart: lines that differ only at the end still agree
    /// at the start.
    pub fn line_ends_shared(&self) -> (Option<Option<Arrow>>, Option<Option<Arrow>>) {
        let ends: Vec<LineEnds> = self
            .line_targets()
            .into_iter()
            .filter_map(|index| self.shape_at_index(index)?.line)
            .map(|line| (line.head, line.tail))
            .collect();
        (
            shared(ends.iter().map(|ends| ends.0)),
            shared(ends.iter().map(|ends| ends.1)),
        )
    }

    /// How opaque the fills of the selected shapes with a colour or
    /// gradient fill are, when they all agree; `None` when there is no such
    /// shape or they differ.
    pub fn fill_alpha_shared(&self) -> Option<f64> {
        shared(self.styled(takes_fill).into_iter().filter_map(|index| {
            match self.shape_at_index(index)?.fill.as_ref()? {
                Fill::Solid(color) => Some(color[3]),
                Fill::Gradient(gradient) => gradient.stops.first().map(|(_, color)| color[3]),
                Fill::Picture(picture) => {
                    Some((picture.alpha.clamp(0.0, 1.0) * 255.0).round() as u8)
                }
            }
        }))
        .map(percent)
    }

    /// How opaque the outlines of the selected shapes that have one are,
    /// when they all agree; `None` when there is none or they differ.
    pub fn line_alpha_shared(&self) -> Option<f64> {
        shared(
            self.styled(takes_line)
                .into_iter()
                .filter_map(|index| Some(self.shape_at_index(index)?.line?.color[3])),
        )
        .map(percent)
    }
}
