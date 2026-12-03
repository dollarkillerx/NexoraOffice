//! The fields of the paragraph Borders and Shading dialog of a Word
//! document, as texts and choices: what the view says the selected
//! paragraphs have (a side or the shading they do not share is shown as
//! mixed, a line attribute they do not share as a blank field or a choice of
//! -1), and what the user changed becomes the patch the view takes. Only
//! what was changed goes into it: a part left alone, mixed or not, stays as
//! it is.
//!
//! The five sides are in the order of [`ParaSide::ALL`] (left, top, right,
//! bottom, between). Each is a box with 0 off, 1 on and 2 mixed. The line
//! style, width, colour and distance are one set for all the sides that are
//! turned on: what is changed is applied to every side that is on, and a
//! side that is turned on now takes all the fields.

#[cfg(test)]
use aster_surface::doc_view::ParaSide;
use aster_surface::doc_view::{
    BORDER_MAX_DISTANCE, BORDER_MAX_WIDTH, BORDER_MIN_WIDTH, ParaBorderError, ParaBorderPatch,
    ParaBorderState, ParaLine, ParaLineStyle, ParaShadingState, ParaSideState,
};

use crate::dialog_forms::{Label, Problem, hex_text, parse_hex, same};
use crate::i18n::{self, Strings};
use crate::page_form::{parse_points, points_text};

/// The preset choices: no borders at all, and a box round the paragraphs.
pub const PRESET_NONE: i32 = 0;
pub const PRESET_BOX: i32 = 1;

/// What the dialog's fields hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParaBorderForm {
    /// [`PRESET_NONE`], [`PRESET_BOX`], or -1 where the sides are neither.
    pub preset: i32,
    /// Left, top, right, bottom, between: 0 off, 1 on, 2 mixed.
    pub sides: [i32; 5],
    /// The index in [`ParaLineStyle::ALL`], -1 where the lines differ.
    pub style: i32,
    /// Points; blank where the lines differ.
    pub width: String,
    /// Six hexadecimal digits; blank is the text colour, or where the lines
    /// differ.
    pub color: String,
    /// Points from the text; blank where the lines differ.
    pub distance: String,
    /// 0 none, 1 a colour, -1 where the paragraphs differ.
    pub shading: i32,
    pub shading_color: String,
}

fn preset_of(sides: &[i32; 5]) -> i32 {
    if sides.iter().all(|s| *s == 0) {
        PRESET_NONE
    } else if sides[..4].iter().all(|s| *s == 1) {
        PRESET_BOX
    } else {
        -1
    }
}

fn style_index(style: ParaLineStyle) -> i32 {
    ParaLineStyle::ALL
        .iter()
        .position(|s| *s == style)
        .map_or(0, |i| i as i32)
}

impl ParaBorderForm {
    /// The fields for what the paragraphs have. With no line at all the
    /// style, width and distance start at what a new line gets.
    pub fn of(state: &ParaBorderState) -> Self {
        let mut sides = [0; 5];
        let mut lines: Vec<ParaLine> = Vec::new();
        for (side, shown) in state.sides.iter().zip(&mut sides) {
            *shown = match side {
                ParaSideState::Mixed => 2,
                ParaSideState::None => 0,
                ParaSideState::Line(line) => {
                    lines.push(*line);
                    1
                }
            };
        }
        let first = lines.first().copied().unwrap_or_default();
        let alike = |same: &dyn Fn(&ParaLine) -> bool| lines.iter().all(same);
        let (shading, shading_color) = match state.shading {
            ParaShadingState::Mixed => (-1, String::new()),
            ParaShadingState::None => (0, String::new()),
            ParaShadingState::Color(color) => (1, hex_text(color)),
        };
        Self {
            preset: preset_of(&sides),
            sides,
            style: if alike(&|l| l.style == first.style) {
                style_index(first.style)
            } else {
                -1
            },
            width: if alike(&|l| l.width == first.width) {
                points_text(first.width)
            } else {
                String::new()
            },
            color: if alike(&|l| l.color == first.color) {
                first.color.map(hex_text).unwrap_or_default()
            } else {
                String::new()
            },
            distance: if alike(&|l| l.distance == first.distance) {
                points_text(first.distance)
            } else {
                String::new()
            },
            shading,
            shading_color,
        }
    }

    /// A preset was chosen: "none" turns all five sides off, "box" turns the
    /// four outer ones on (the line between paragraphs stays as it is).
    pub fn choose_preset(&mut self, preset: i32) {
        match preset {
            PRESET_NONE => self.sides = [0; 5],
            PRESET_BOX => self.sides[..4].fill(1),
            _ => return,
        }
        self.preset = preset_of(&self.sides);
    }

    /// A side's box was switched: the preset follows.
    pub fn sides_edited(&mut self) {
        self.preset = preset_of(&self.sides);
    }

    /// What was changed, as the patch for the view. `shown` is the form as
    /// it was opened and `state` what the paragraphs have now (the lines of
    /// the sides that stay on keep the attributes that were not changed).
    /// A number that is not a number is passed on as one the view refuses,
    /// which names the line; a colour that is not six hexadecimal digits is
    /// the problem it says.
    pub fn to_patch(
        &self,
        shown: &Self,
        state: &ParaBorderState,
    ) -> Result<ParaBorderPatch, Problem> {
        let style_changed = self.style >= 0 && self.style != shown.style;
        let width_changed = !same(&self.width, &shown.width);
        let color_changed = !same(&self.color, &shown.color);
        let distance_changed = !same(&self.distance, &shown.distance);
        let any_changed = style_changed || width_changed || color_changed || distance_changed;
        let number = |text: &str| parse_points(text).unwrap_or(f32::NAN);
        let color = || -> Result<Option<[u8; 4]>, Problem> {
            if self.color.trim().is_empty() {
                Ok(None)
            } else {
                parse_hex(&self.color)
                    .map(Some)
                    .ok_or(Problem::Color(Label::LineColor))
            }
        };
        let mut lines: [Option<Option<ParaLine>>; 5] = [None; 5];
        for (at, line) in lines.iter_mut().enumerate() {
            *line = match self.sides[at] {
                0 => (shown.sides[at] != 0).then_some(None),
                1 => {
                    let base = match state.sides[at] {
                        ParaSideState::Line(line) => Some(line),
                        _ => None,
                    };
                    let new = base.is_none();
                    if !new && !any_changed {
                        None
                    } else {
                        let mut line = base.unwrap_or_default();
                        if (new || style_changed) && self.style >= 0 {
                            line.style = ParaLineStyle::ALL[self.style as usize % 5];
                        }
                        if (new || width_changed) && !self.width.trim().is_empty() {
                            line.width = number(&self.width);
                        }
                        if new || color_changed {
                            line.color = color()?;
                        }
                        if (new || distance_changed) && !self.distance.trim().is_empty() {
                            line.distance = number(&self.distance);
                        }
                        Some(Some(line))
                    }
                }
                _ => None,
            };
        }
        // A colour typed where the paragraphs differ chooses "colour".
        let shading = if self.shading < 0 && !self.shading_color.trim().is_empty() {
            1
        } else {
            self.shading
        };
        let shading_patch = if shading >= 0
            && (shading != shown.shading || !same(&self.shading_color, &shown.shading_color))
        {
            Some(if shading == 0 {
                None
            } else {
                Some(parse_hex(&self.shading_color).ok_or(Problem::Color(Label::ShadingColor))?)
            })
        } else {
            None
        };
        Ok(ParaBorderPatch {
            left: lines[0],
            top: lines[1],
            right: lines[2],
            bottom: lines[3],
            between: lines[4],
            shading: shading_patch,
        })
    }
}

/// The name of a side in the interface language (the tests check that no
/// message uses one).
#[cfg(test)]
fn side_name(strings: &Strings, side: ParaSide) -> &'static str {
    match side {
        ParaSide::Left => strings.pbd_left,
        ParaSide::Top => strings.pbd_top,
        ParaSide::Right => strings.pbd_right,
        ParaSide::Bottom => strings.pbd_bottom,
        ParaSide::Between => strings.pbd_between,
    }
}

/// What the view refused, in the interface language: the field and the range
/// that holds. Ends with a full stop. The width and the distance are one field
/// each for all the sides that are on, so the message names no side.
pub fn error_message(strings: &Strings, error: ParaBorderError) -> String {
    let (template, min, max) = match error {
        ParaBorderError::Width(_) => (strings.pbd_err_width, BORDER_MIN_WIDTH, BORDER_MAX_WIDTH),
        ParaBorderError::Distance(_) => (strings.pbd_err_distance, 0.0, BORDER_MAX_DISTANCE),
    };
    let text = i18n::fill(template, "min", &points_text(min));
    i18n::fill(&text, "max", &points_text(max))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Language;

    fn line(style: ParaLineStyle, width: f32) -> ParaLine {
        ParaLine {
            style,
            width,
            color: None,
            distance: 1.0,
        }
    }

    fn state(left: ParaSideState, top: ParaSideState) -> ParaBorderState {
        ParaBorderState {
            sides: [
                left,
                top,
                ParaSideState::None,
                ParaSideState::None,
                ParaSideState::None,
            ],
            shading: ParaShadingState::None,
        }
    }

    #[test]
    fn a_paragraph_without_borders_starts_with_a_new_lines_attributes() {
        let form = ParaBorderForm::of(&state(ParaSideState::None, ParaSideState::None));
        assert_eq!(form.sides, [0; 5]);
        assert_eq!(form.preset, PRESET_NONE);
        assert_eq!((form.style, form.width.as_str()), (0, "0.5"));
        assert_eq!(form.distance, "1");
        assert_eq!(form.shading, 0);
    }

    #[test]
    fn mixed_sides_and_differing_attributes_are_shown_as_mixed() {
        let a = line(ParaLineStyle::Double, 1.5);
        let b = line(ParaLineStyle::Dashed, 3.0);
        let form = ParaBorderForm::of(&state(ParaSideState::Line(a), ParaSideState::Line(b)));
        assert_eq!(form.sides, [1, 1, 0, 0, 0]);
        assert_eq!(form.preset, -1);
        assert_eq!(form.style, -1);
        assert_eq!(form.width, "");
        // The distance is the same on both.
        assert_eq!(form.distance, "1");
        let form = ParaBorderForm::of(&ParaBorderState {
            sides: [ParaSideState::Mixed; 5],
            shading: ParaShadingState::Mixed,
        });
        assert_eq!(form.sides, [2; 5]);
        assert_eq!(form.shading, -1);
    }

    #[test]
    fn nothing_changed_gives_an_empty_patch() {
        let now = state(
            ParaSideState::Line(line(ParaLineStyle::Dotted, 2.0)),
            ParaSideState::Mixed,
        );
        let form = ParaBorderForm::of(&now);
        assert_eq!(form.to_patch(&form, &now), Ok(ParaBorderPatch::default()));
    }

    #[test]
    fn a_mixed_side_is_not_sent_unless_the_user_changes_it() {
        let now = state(
            ParaSideState::Line(line(ParaLineStyle::Single, 1.0)),
            ParaSideState::Mixed,
        );
        let shown = ParaBorderForm::of(&now);
        // The width of the lines that are on is changed; the mixed top stays.
        let mut form = shown.clone();
        form.width = "2.5".into();
        let patch = form.to_patch(&shown, &now).unwrap();
        assert_eq!(patch.top, None);
        assert_eq!(patch.left.unwrap().unwrap().width, 2.5);
        // Clicking the mixed box makes it on: it gets every field.
        let mut form = shown.clone();
        form.sides[1] = 1;
        let patch = form.to_patch(&shown, &now).unwrap();
        assert_eq!(patch.left, None);
        let top = patch.top.unwrap().unwrap();
        assert_eq!((top.style, top.width), (ParaLineStyle::Single, 1.0));
        // And off again: the line goes.
        form.sides[1] = 0;
        assert_eq!(form.to_patch(&shown, &now).unwrap().top, Some(None));
    }

    #[test]
    fn presets_turn_sides_on_and_off() {
        let now = state(ParaSideState::None, ParaSideState::None);
        let shown = ParaBorderForm::of(&now);
        let mut form = shown.clone();
        form.choose_preset(PRESET_BOX);
        assert_eq!(form.sides, [1, 1, 1, 1, 0]);
        let patch = form.to_patch(&shown, &now).unwrap();
        for line in [patch.left, patch.top, patch.right, patch.bottom] {
            assert_eq!(line, Some(Some(ParaLine::default())));
        }
        assert_eq!(patch.between, None);
        form.sides[4] = 1;
        form.sides_edited();
        assert_eq!(form.preset, PRESET_BOX);
        form.choose_preset(PRESET_NONE);
        assert_eq!(form.sides, [0; 5]);
        assert_eq!(form.preset, PRESET_NONE);
        form.sides[2] = 1;
        form.sides_edited();
        assert_eq!(form.preset, -1);
    }

    #[test]
    fn a_number_that_is_not_one_is_left_for_the_view_to_name() {
        let now = state(ParaSideState::None, ParaSideState::None);
        let shown = ParaBorderForm::of(&now);
        let mut form = shown.clone();
        form.sides[1] = 1;
        form.width = "abc".into();
        let patch = form.to_patch(&shown, &now).unwrap();
        let error = aster_surface::doc_view::ParaBorderError::Width(ParaSide::Top);
        assert_eq!(
            aster_writer::edit::para_border::validate(&patch),
            Err(error)
        );
    }

    #[test]
    fn colours_are_six_hexadecimal_digits() {
        let now = state(ParaSideState::None, ParaSideState::None);
        let shown = ParaBorderForm::of(&now);
        let mut form = shown.clone();
        form.sides[0] = 1;
        form.color = "12".into();
        assert_eq!(
            form.to_patch(&shown, &now),
            Err(Problem::Color(Label::LineColor))
        );
        form.color = "#1F4E79".into();
        let patch = form.to_patch(&shown, &now).unwrap();
        assert_eq!(
            patch.left.unwrap().unwrap().color,
            Some([0x1F, 0x4E, 0x79, 0xFF])
        );
        // The shading: a colour typed where the paragraphs differ chooses it.
        let mut form = shown.clone();
        form.shading = -1;
        form.shading_color = "zz".into();
        assert_eq!(
            form.to_patch(&shown, &now),
            Err(Problem::Color(Label::ShadingColor))
        );
        form.shading_color = "FFF2CC".into();
        assert_eq!(
            form.to_patch(&shown, &now).unwrap().shading,
            Some(Some([0xFF, 0xF2, 0xCC, 0xFF]))
        );
        form.shading = 0;
        form.shading_color.clear();
        assert_eq!(form.to_patch(&shown, &now).unwrap().shading, None);
    }

    #[test]
    fn every_error_names_its_range_and_no_side_in_every_language() {
        for language in Language::ALL {
            let strings = language.strings();
            for side in ParaSide::ALL {
                for error in [
                    ParaBorderError::Width(side),
                    ParaBorderError::Distance(side),
                ] {
                    let text = error_message(strings, error);
                    for other in ParaSide::ALL {
                        assert!(
                            !text.contains(side_name(strings, other)),
                            "{language:?} {text} names a side"
                        );
                    }
                    assert!(!text.contains('{'), "{language:?} {text}");
                    assert!(text.contains("31") || text.contains("0.25"), "{text}");
                    assert!(
                        text.ends_with(['。', '.']),
                        "{language:?}: {text} has no full stop"
                    );
                }
            }
        }
    }
}
