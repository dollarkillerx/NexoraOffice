//! The adjust values of a preset shape (the corner radius of a rounded
//! rectangle, the head of an arrow, the points of a star, where a
//! callout's tail points ...): reading them for a dialog or slider, and
//! setting one. Setting one is one step of undo; it needs one selected
//! preset shape of the slide itself that has adjust values.

pub use aster_shapes::AdjustSpec;
use aster_slides::Shape;

use super::SlideView;

fn adjustable(shape: &Shape) -> Option<(&str, Vec<AdjustSpec>)> {
    if shape.inherited || shape.picture.is_some() || shape.table.is_some() {
        return None;
    }
    let name = shape.geometry.preset_name()?;
    let specs =
        aster_shapes::adjust_specs(name, shape.frame.width as f64, shape.frame.height as f64);
    (!specs.is_empty()).then_some((name, specs))
}

impl SlideView {
    fn adjust_target(&self) -> Option<&Shape> {
        let shapes = self.selection.shapes();
        let [index] = shapes.as_slice() else {
            return None;
        };
        self.presentation
            .slides
            .get(self.current)?
            .shapes
            .get(*index)
    }

    /// Whether [`SlideView::shape_adjust`] and [`SlideView::set_adjust`]
    /// have a shape to act on.
    pub fn can_adjust(&self) -> bool {
        self.adjust_target().and_then(adjustable).is_some()
    }

    /// The adjust values of the one selected preset shape: each with its
    /// range and default (100000 is a whole) and its current value. `None`
    /// when no such shape is selected.
    pub fn shape_adjust(&self) -> Option<Vec<(AdjustSpec, f64)>> {
        let shape = self.adjust_target()?;
        let (_, specs) = adjustable(shape)?;
        Some(
            specs
                .into_iter()
                .map(|spec| {
                    let now = shape
                        .adjust
                        .iter()
                        .find(|(n, _)| *n == spec.name)
                        .map_or(spec.default, |(_, v)| *v)
                        .clamp(spec.min, spec.max);
                    (spec, now)
                })
                .collect(),
        )
    }

    /// Set the adjust value `name` of the one selected preset shape (held
    /// to its range; the default removes it). False where no such shape is
    /// selected, the name is not one of its values, `value` is not a number,
    /// or nothing changes.
    pub fn set_adjust(&mut self, name: &str, value: f64) -> bool {
        self.commit_preedit();
        let Some(index) = self.selection.shapes().first().copied() else {
            return false;
        };
        let Some(current) = self.shape_adjust() else {
            return false;
        };
        let Some((spec, now)) = current.into_iter().find(|(s, _)| s.name == name) else {
            return false;
        };
        if !value.is_finite() {
            return false;
        }
        let value = value.round().clamp(spec.min, spec.max);
        if value == now {
            return false;
        }
        self.edit(None, move |slide, _, _| {
            let Some(shape) = slide.shapes.get_mut(index) else {
                return false;
            };
            shape.adjust.retain(|(n, _)| *n != spec.name);
            if value != spec.default {
                shape.adjust.push((spec.name.clone(), value));
            }
            true
        })
    }

    /// Set several adjust values of the one selected preset shape in one
    /// step of undo (the dialog's OK). Each value is held to its range and
    /// rounded like [`SlideView::set_adjust`]; a name the shape does not have
    /// or a value that is not a number makes the whole call change nothing
    /// (false). False too when no value differs from what the shape has.
    pub fn set_adjusts(&mut self, values: &[(String, f64)]) -> bool {
        self.commit_preedit();
        let Some(index) = self.selection.shapes().first().copied() else {
            return false;
        };
        let Some(current) = self.shape_adjust() else {
            return false;
        };
        // Name, default and the value to keep, for the values that change.
        let mut changes: Vec<(String, f64, f64)> = Vec::new();
        for (name, value) in values {
            let Some((spec, now)) = current.iter().find(|(s, _)| s.name == *name) else {
                return false;
            };
            if !value.is_finite() {
                return false;
            }
            // The default itself stays exact, so that it takes the entry out.
            let value = if *value == spec.default {
                *value
            } else {
                value.round().clamp(spec.min, spec.max)
            };
            if value != *now {
                changes.retain(|(n, _, _)| n != name);
                changes.push((name.clone(), spec.default, value));
            }
        }
        if changes.is_empty() {
            return false;
        }
        self.edit(None, move |slide, _, _| {
            let Some(shape) = slide.shapes.get_mut(index) else {
                return false;
            };
            for (name, default, value) in &changes {
                shape.adjust.retain(|(n, _)| n != name);
                if value != default {
                    shape.adjust.push((name.clone(), *value));
                }
            }
            true
        })
    }
}
