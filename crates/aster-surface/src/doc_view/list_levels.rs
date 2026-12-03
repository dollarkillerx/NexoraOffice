//! Multilevel lists in the view: the levels of the list at the caret for a
//! dialog, editing one, the multilevel presets, and moving items between
//! levels.
//!
//! Positions are points. Every command that changes the document is one step
//! of undo and does nothing while an input method composes (`false`,
//! `Ok(false)`). Moving items and applying a preset to paragraphs are
//! recorded as formatting changes while tracking is on; editing a level and
//! the chapter preset (which changes the heading styles) are not. A level
//! belongs to the list's definition: editing one changes every list that
//! shares the definition, so every paragraph of the document that is an item
//! of any of them (see [`aster_writer::edit::list_levels`]).

use aster_writer::edit::list_levels::{self as model, LevelPatch};
use aster_writer::edit::record;
use aster_writer::{Align, NumberFormat, Suffix};

use super::DocView;
use super::dialog_format::{points, twips};

pub use aster_writer::edit::list_levels::{
    LEVELS, ListLevelError, MAX_LEVEL_START, MAX_LEVEL_TEXT, MultilevelPreset,
};

/// One level of the list at the caret, as the dialog shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelDialog {
    /// 0 to 8.
    pub level: u8,
    pub format: NumberFormat,
    /// `%1.%2`, or the bullet.
    pub text: String,
    pub start: u32,
    /// The level starts again after a higher level (the default).
    pub restart_after_higher: bool,
    pub align: Align,
    /// Points from the margin to the number.
    pub number_position: f32,
    /// Points from the margin to the text.
    pub text_indent: f32,
    pub suffix: Suffix,
    /// The id of the heading style linked to the level.
    pub linked_style: Option<String>,
    /// What the first item at the level shows (`1.1.`).
    pub sample: String,
}

/// The fields of a level to change: what is `Some` is set. Positions are
/// points; ranges: start 0 to 32767, positions 0 to 1584, text 1 to 64
/// characters with only `%1` to `%<level + 1>` after a `%`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LevelChange {
    pub format: Option<NumberFormat>,
    pub text: Option<String>,
    pub start: Option<u32>,
    pub restart_after_higher: Option<bool>,
    pub align: Option<Align>,
    pub number_position: Option<f32>,
    pub text_indent: Option<f32>,
    pub suffix: Option<Suffix>,
}

fn patch_of(c: &LevelChange) -> Result<LevelPatch, ListLevelError> {
    let len = |v: Option<f32>| match v {
        Some(p) if !p.is_finite() => Err(ListLevelError::PositionOutOfRange),
        Some(p) => Ok(Some(twips(p))),
        None => Ok(None),
    };
    Ok(LevelPatch {
        format: c.format.clone(),
        text: c.text.clone(),
        start: c.start,
        restart_after_higher: c.restart_after_higher,
        align: c.align,
        number_position: len(c.number_position)?,
        text_indent: len(c.text_indent)?,
        suffix: c.suffix,
    })
}

impl DocView {
    /// The nine levels of the list the paragraph at the caret is an item of;
    /// `None` where it is no item.
    pub fn list_levels(&self) -> Option<Vec<LevelDialog>> {
        let at = self.caret_pos()?;
        let levels = model::list_levels(&self.document, &at)?;
        Some(
            levels
                .into_iter()
                .map(|l| LevelDialog {
                    level: l.level,
                    format: l.format,
                    text: l.text,
                    start: l.start,
                    restart_after_higher: l.restart_after_higher,
                    align: l.align,
                    number_position: points(Some(l.number_position)).unwrap_or(0.0),
                    text_indent: points(Some(l.text_indent)).unwrap_or(0.0),
                    suffix: l.suffix,
                    linked_style: l.linked_style.map(|s| s.to_string()),
                    sample: l.sample,
                })
                .collect(),
        )
    }

    /// Change level `level` (0 to 8) of the list at the caret and of every
    /// list of its definition. One step of undo, not recorded as a tracked
    /// change. `Ok(true)` when something changed; `Ok(false)` when nothing
    /// did or an input method composes; `Err` (nothing changed) for a
    /// caret that is in no list item, a level out of range, a text with a
    /// bad `%`, or a value out of range.
    pub fn set_list_level(
        &mut self,
        level: u8,
        change: &LevelChange,
    ) -> Result<bool, ListLevelError> {
        let patch = patch_of(change)?;
        let Some(at) = self.caret_pos() else {
            return Err(ListLevelError::NotInList);
        };
        let mut probe = self.document.clone();
        model::set_list_level(&mut probe, &at, level, &patch)?;
        if self.compose.is_some() {
            return Ok(false);
        }
        Ok(self.apply(None, true, |document, selection| {
            matches!(
                model::set_list_level(document, &at, level, &patch),
                Ok(true)
            )
            .then(|| selection.clone())
        }))
    }

    /// Items can be moved a level deeper (`delta` 1) or shallower (-1):
    /// nothing composes and some item of the selection would move.
    pub fn can_change_list_level(&self, delta: i32) -> bool {
        if self.compose.is_some() {
            return false;
        }
        let Some((from, to)) = self.look_ends() else {
            return false;
        };
        model::can_change_level(&self.document, &from, &to, delta)
    }

    /// Move the list items of the selection a level deeper (`delta` 1) or
    /// shallower (-1), within the levels their list has; the number shown
    /// follows. This is what Tab and Shift+Tab at the start of an item do.
    /// One step of undo, recorded as a formatting change while tracking.
    /// `false` where no item would move or an input method composes.
    pub fn change_list_level(&mut self, delta: i32) -> bool {
        if !self.can_change_list_level(delta) {
            return false;
        }
        self.paragraph_edit(move |d, f, t| aster_writer::edit::change_level(d, f, t, delta))
    }

    /// Put the paragraphs of the selection on a multilevel list of the shape
    /// `preset` (items keep their level, other paragraphs start at level 0).
    /// The chapter preset links the list to the heading styles instead, and
    /// makes every heading paragraph of the document an item. One step of
    /// undo; recorded as formatting changes while tracking, except the
    /// chapter preset. `Ok(false)` where nothing changes or an input method
    /// composes; `Err(NoHeadingStyles)` for the chapter preset in a document
    /// without heading styles.
    pub fn apply_multilevel_preset(
        &mut self,
        preset: MultilevelPreset,
    ) -> Result<bool, ListLevelError> {
        let Some((from, to)) = self.look_ends() else {
            return Ok(false);
        };
        let mut probe = self.document.clone();
        model::apply_preset(&mut probe, &from, &to, preset)?;
        if self.compose.is_some() {
            return Ok(false);
        }
        if preset == MultilevelPreset::Chapter {
            return Ok(self.apply(None, true, |document, selection| {
                matches!(model::apply_preset(document, &from, &to, preset), Ok(true))
                    .then(|| selection.clone())
            }));
        }
        let who = self.recorder();
        Ok(self.apply(None, true, |document, selection| {
            let (from, to) = selection.ordered();
            let mut changed = false;
            record::format(document, who.as_ref(), &from, &to, |d| {
                changed = matches!(model::apply_preset(d, &from, &to, preset), Ok(true));
            });
            changed.then(|| selection.clone())
        }))
    }
}
