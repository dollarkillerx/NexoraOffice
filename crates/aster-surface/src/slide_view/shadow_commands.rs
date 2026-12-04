//! Commands and queries for the outer shadow of shapes, pictures, text boxes
//! and the members of selected groups, and for the width and the length of
//! arrowheads.
//!
//! Like the other look commands (see `styling`) they commit a composition
//! first, are one step of undo, and return false (leaving no step) where
//! there is nothing to act on or nothing would change. A shadow is cast by
//! what has a fill, an outline or a picture; a command takes every shape that
//! takes an outline (text boxes, autoshapes, lines, pictures), as the
//! outline commands do.

use aster_slides::{ArrowSize, Rgba, Shadow, ShadowPreset};

use super::SlideView;
use super::fill_commands::ArrowEnd;
use super::fill_more::{Shared, shared_of};
use super::styling::takes_line;

impl SlideView {
    /// Whether [`SlideView::set_shadow`] has a shape to act on.
    pub fn can_set_shadow(&self) -> bool {
        !self.styled(takes_line).is_empty()
    }

    /// The outer shadow of the selected shapes that can have one:
    /// `Value(None)` when none of them has one, `Value(Some(..))` when they
    /// all have the same, `Differs` otherwise, `Nothing` when there is no
    /// such shape.
    pub fn shadow(&self) -> Shared<Option<Shadow>> {
        let shadows: Vec<Option<Shadow>> = self
            .styled(takes_line)
            .into_iter()
            .filter_map(|index| Some(self.shape_at_index(index)?.shadow))
            .collect();
        shared_of(shadows.into_iter().map(Some))
    }

    /// Whether a property of a shadow can be changed: some selected shape
    /// has a shadow.
    pub fn can_edit_shadow(&self) -> bool {
        self.styled(takes_line).into_iter().any(|index| {
            self.shape_at_index(index)
                .is_some_and(|s| s.shadow.is_some())
        })
    }

    /// Give the selected shapes this outer shadow, or none. The values are
    /// made fit (blur 0 to 100 points, distance 0 to 200 points, direction
    /// into 0 to 360 degrees clockwise from the right); a direction that is
    /// not a number changes nothing. Saving writes only the `a:outerShdw`
    /// of the shape's `a:effectLst` (other effects stay). False where
    /// there is no such shape or they have it already.
    pub fn set_shadow(&mut self, shadow: Option<Shadow>) -> bool {
        self.commit_preedit();
        let wanted = match shadow {
            Some(shadow) => match shadow.sanitised() {
                Some(fit) => Some(fit),
                None => return false,
            },
            None => None,
        };
        self.change_shadows(move |_| Some(wanted), false)
    }

    /// One of the shadows PowerPoint lists (see [`ShadowPreset::ALL`]).
    pub fn set_shadow_preset(&mut self, preset: ShadowPreset) -> bool {
        self.set_shadow(Some(preset.shadow()))
    }

    /// Change the shadow of the targets: `change` is given the shadow of a
    /// shape and answers `Some(new)` to change it, `None` to leave it. With
    /// `only_shadowed` shapes without a shadow are left out.
    fn change_shadows(
        &mut self,
        change: impl Fn(Option<Shadow>) -> Option<Option<Shadow>>,
        only_shadowed: bool,
    ) -> bool {
        self.commit_preedit();
        let targets = self.styled(takes_line);
        if targets.is_empty() {
            return false;
        }
        self.edit(None, move |slide, _, _| {
            let mut changed = false;
            for &index in &targets {
                let Some(shape) = slide.shapes.get_mut(index).filter(|s| takes_line(s)) else {
                    continue;
                };
                if only_shadowed && shape.shadow.is_none() {
                    continue;
                }
                if let Some(new) = change(shape.shadow)
                    && shape.shadow != new
                {
                    shape.shadow = new;
                    changed = true;
                }
            }
            changed
        })
    }

    /// Change one property of the shadows the selected shapes have; shapes
    /// without a shadow stay without.
    fn change_shadow_property(&mut self, edit: impl Fn(&mut Shadow)) -> bool {
        self.change_shadows(
            |shadow| {
                let mut wanted = shadow?;
                edit(&mut wanted);
                wanted.sanitised().map(Some)
            },
            true,
        )
    }

    /// One property of the shadows of the selected shapes that have one.
    fn shadow_property<T: PartialEq>(&self, get: impl Fn(&Shadow) -> T) -> Shared<T> {
        shared_of(
            self.styled(takes_line)
                .into_iter()
                .filter_map(|index| self.shape_at_index(index)?.shadow)
                .map(|shadow| Some(get(&shadow))),
        )
    }

    /// The colour of the shadows, with its alpha (255 is opaque).
    pub fn shadow_color(&self) -> Shared<Rgba> {
        self.shadow_property(|shadow| shadow.color)
    }

    /// How blurred the shadows are, EMU (0 to 1 270 000, 100 points).
    pub fn shadow_blur(&self) -> Shared<i64> {
        self.shadow_property(|shadow| shadow.blur)
    }

    /// How far the shadows are from their shapes, EMU (0 to 2 540 000).
    pub fn shadow_distance(&self) -> Shared<i64> {
        self.shadow_property(|shadow| shadow.distance)
    }

    /// The direction of the shadows, degrees clockwise from the right (90 is
    /// straight down).
    pub fn shadow_direction(&self) -> Shared<f64> {
        self.shadow_property(|shadow| shadow.direction)
    }

    /// Whether the direction of the shadows turns with the shape.
    pub fn shadow_rotates_with_shape(&self) -> Shared<bool> {
        self.shadow_property(|shadow| shadow.rotate_with_shape)
    }

    /// The preset the shadows are, when they all are the same one;
    /// `Value(None)` for shadows that are no preset.
    pub fn shadow_preset(&self) -> Shared<Option<ShadowPreset>> {
        self.shadow_property(ShadowPreset::of)
    }

    /// Give the shadows of the selected shapes this colour (with its alpha).
    pub fn set_shadow_color(&mut self, color: Rgba) -> bool {
        self.change_shadow_property(move |shadow| shadow.color = color)
    }

    /// Blur the shadows this much, EMU.
    pub fn set_shadow_blur(&mut self, blur: i64) -> bool {
        self.change_shadow_property(move |shadow| shadow.blur = blur)
    }

    /// Put the shadows this far from their shapes, EMU.
    pub fn set_shadow_distance(&mut self, distance: i64) -> bool {
        self.change_shadow_property(move |shadow| shadow.distance = distance)
    }

    /// Let the shadows fall in this direction, degrees clockwise from the
    /// right; a direction that is not a number changes nothing.
    pub fn set_shadow_direction(&mut self, degrees: f64) -> bool {
        if !degrees.is_finite() {
            return false;
        }
        self.change_shadow_property(move |shadow| shadow.direction = degrees)
    }

    /// Whether the direction turns with the shape.
    pub fn set_shadow_rotates_with_shape(&mut self, on: bool) -> bool {
        self.change_shadow_property(move |shadow| shadow.rotate_with_shape = on)
    }

    // --- Arrowheads: width and length apart ---

    /// The width (across the line) of the arrowheads at `end` of the
    /// selected lines that have one there; `Nothing` where there is none.
    /// `ArrowEnd::Both` asks about both ends together.
    pub fn arrow_width(&self, end: ArrowEnd) -> Shared<ArrowSize> {
        self.arrow_property(end, |arrow| arrow.width)
    }

    /// The length (along the line) of the arrowheads, as
    /// [`SlideView::arrow_width`].
    pub fn arrow_length(&self, end: ArrowEnd) -> Shared<ArrowSize> {
        self.arrow_property(end, |arrow| arrow.length)
    }

    fn arrow_property(
        &self,
        end: ArrowEnd,
        get: impl Fn(&aster_slides::Arrow) -> ArrowSize,
    ) -> Shared<ArrowSize> {
        let mut found = Vec::new();
        for index in self.line_targets() {
            let Some(line) = self.shape_at_index(index).and_then(|s| s.line) else {
                continue;
            };
            if end != ArrowEnd::Tail {
                found.extend(line.head.as_ref().map(&get));
            }
            if end != ArrowEnd::Head {
                found.extend(line.tail.as_ref().map(&get));
            }
        }
        shared_of(found.into_iter().map(Some))
    }

    /// Give the arrowheads at `end` of the selected lines this width and
    /// keep their length. Ends without an arrowhead stay without; saving
    /// writes only the `w` attribute of the head. False where there is no
    /// arrowhead or they have this width already.
    pub fn set_arrow_width(&mut self, end: ArrowEnd, width: ArrowSize) -> bool {
        self.change_arrows(end, move |arrow| arrow.width = width)
    }

    /// Give the arrowheads at `end` this length and keep their width.
    pub fn set_arrow_length(&mut self, end: ArrowEnd, length: ArrowSize) -> bool {
        self.change_arrows(end, move |arrow| arrow.length = length)
    }

    fn change_arrows(&mut self, end: ArrowEnd, edit: impl Fn(&mut aster_slides::Arrow)) -> bool {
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
                for arrow in ends.into_iter().flatten().flatten() {
                    let before = *arrow;
                    edit(arrow);
                    changed |= *arrow != before;
                }
            }
            changed
        })
    }
}
