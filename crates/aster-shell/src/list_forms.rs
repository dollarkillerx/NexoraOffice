//! The fields of the Define List Levels dialog of a Word document, the
//! words for what the view refuses in multilevel lists and table styles, and
//! the table look switches as the menu holds them.
//!
//! Like [`crate::style_forms`]: what the view says is shown, what the user
//! typed becomes the change the view takes holding only what was changed, or
//! names the field that is wrong. Lengths are points.

use aster_surface::doc_view::{
    LevelChange, LevelDialog, ListLevelError, MAX_LEVEL_START, MAX_LEVEL_TEXT, TableLook,
    TableLookChange, TableStyleError,
};
use aster_writer::edit::list_levels::MAX_LEVEL_POSITION;
use aster_writer::{Align, NumberFormat, Suffix};

use crate::dialog_forms::{self, Label, Problem, points_in, same};
use crate::i18n::{self, Strings};
use crate::page_form::points_text;

/// The number styles the dialog offers, in the order of its list. A level
/// whose style is none of these (`NumberFormat::Other`) is shown as one more
/// row and stays as it is unless another is chosen.
pub const FORMATS: [NumberFormat; 18] = [
    NumberFormat::Decimal,
    NumberFormat::DecimalZero,
    NumberFormat::LowerLetter,
    NumberFormat::UpperLetter,
    NumberFormat::LowerRoman,
    NumberFormat::UpperRoman,
    NumberFormat::Bullet,
    NumberFormat::None,
    NumberFormat::DecimalEnclosedCircle,
    NumberFormat::DecimalFullWidth,
    NumberFormat::ChineseCounting,
    NumberFormat::ChineseLegal,
    NumberFormat::IdeographDigital,
    NumberFormat::IdeographTraditional,
    NumberFormat::IdeographZodiac,
    NumberFormat::Aiueo,
    NumberFormat::Iroha,
    NumberFormat::Ordinal,
];

/// The alignments of a number, in the order of the dialog's chips.
pub const NUMBER_ALIGNS: [Align; 3] = [Align::Left, Align::Center, Align::Right];

/// What may follow a number, in the order of the dialog's chips.
pub const SUFFIXES: [Suffix; 3] = [Suffix::Tab, Suffix::Space, Suffix::Nothing];

/// The most a number position or text indent may be, points.
pub const MAX_LEVEL_POINTS: f32 = MAX_LEVEL_POSITION as f32 / 20.0;

/// How a number style is shown: what it counts like (the signs and letters
/// are the same in every language), or words for the three that are not
/// counting.
pub fn format_name(strings: &Strings, format: &NumberFormat) -> String {
    let sample = match format {
        NumberFormat::Decimal => "1, 2, 3",
        NumberFormat::DecimalZero => "01, 02, 03",
        NumberFormat::LowerLetter => "a, b, c",
        NumberFormat::UpperLetter => "A, B, C",
        NumberFormat::LowerRoman => "i, ii, iii",
        NumberFormat::UpperRoman => "I, II, III",
        NumberFormat::DecimalEnclosedCircle => "①, ②, ③",
        NumberFormat::DecimalFullWidth => "１, ２, ３",
        NumberFormat::ChineseCounting => "一, 二, 三",
        NumberFormat::ChineseLegal => "壹, 贰, 叁",
        NumberFormat::IdeographDigital => "一〇, 一一, 一二",
        NumberFormat::IdeographTraditional => "甲, 乙, 丙",
        NumberFormat::IdeographZodiac => "子, 丑, 寅",
        NumberFormat::Aiueo => "ア, イ, ウ",
        NumberFormat::Iroha => "イ, ロ, ハ",
        NumberFormat::Ordinal => "1st, 2nd, 3rd",
        NumberFormat::Bullet => return strings.ll_nf_bullet.to_owned(),
        NumberFormat::None => return strings.ll_nf_none.to_owned(),
        NumberFormat::Other(_) => return strings.ll_nf_other.to_owned(),
    };
    sample.to_owned()
}

/// The rows of the number style list for a level of style `current`: the
/// offered styles, and one more for a style that is none of them.
pub fn format_rows(current: &NumberFormat) -> Vec<NumberFormat> {
    let mut rows = FORMATS.to_vec();
    if matches!(current, NumberFormat::Other(_)) {
        rows.push(current.clone());
    }
    rows
}

/// What the dialog's fields hold for one level. The choices are the index
/// in their list (-1 where the level has one the list does not); the check
/// box is 0 off, 1 on; the lengths are points.
#[derive(Clone, Debug, PartialEq)]
pub struct LevelForm {
    pub format: NumberFormat,
    pub pattern: String,
    pub start: String,
    pub restart: i32,
    pub align: i32,
    pub position: String,
    pub indent: String,
    pub follow: i32,
}

impl LevelForm {
    /// The fields as the view reports the level.
    pub fn of(level: &LevelDialog) -> Self {
        Self {
            format: level.format.clone(),
            pattern: level.text.clone(),
            start: level.start.to_string(),
            restart: i32::from(level.restart_after_higher),
            align: NUMBER_ALIGNS
                .iter()
                .position(|a| *a == level.align)
                .map_or(-1, |i| i as i32),
            position: points_text(level.number_position),
            indent: points_text(level.text_indent),
            follow: SUFFIXES
                .iter()
                .position(|s| *s == level.suffix)
                .map_or(0, |i| i as i32),
        }
    }

    /// What was changed since `shown` (the form the dialog showed for the
    /// level), as the change the view takes; a field left as it was is not
    /// sent. The start value must be a whole number from 0 to 32767, the two
    /// lengths 0 to 1584 points; the text is checked by the view (it knows
    /// which levels the pattern may name).
    pub fn to_change(&self, shown: &LevelForm) -> Result<LevelChange, Problem> {
        let mut change = LevelChange::default();
        if self.format != shown.format {
            change.format = Some(self.format.clone());
        }
        if self.pattern != shown.pattern {
            change.text = Some(self.pattern.clone());
        }
        if !same(&self.start, &shown.start) {
            let value = self
                .start
                .trim()
                .parse::<u32>()
                .map_err(|_| Problem::Number(Label::LevelStart))?;
            if value > MAX_LEVEL_START {
                return Err(Problem::Range(
                    Label::LevelStart,
                    0.0,
                    MAX_LEVEL_START as f32,
                    false,
                ));
            }
            change.start = Some(value);
        }
        if self.restart != shown.restart {
            change.restart_after_higher = Some(self.restart == 1);
        }
        if self.align != shown.align
            && let Some(align) = usize::try_from(self.align)
                .ok()
                .and_then(|i| NUMBER_ALIGNS.get(i))
        {
            change.align = Some(*align);
        }
        if !same(&self.position, &shown.position) {
            change.number_position = Some(points_in(
                Label::LevelPosition,
                &self.position,
                0.0,
                MAX_LEVEL_POINTS,
            )?);
        }
        if !same(&self.indent, &shown.indent) {
            change.text_indent = Some(points_in(
                Label::LevelIndent,
                &self.indent,
                0.0,
                MAX_LEVEL_POINTS,
            )?);
        }
        if self.follow != shown.follow
            && let Some(suffix) = usize::try_from(self.follow)
                .ok()
                .and_then(|i| SUFFIXES.get(i))
        {
            change.suffix = Some(*suffix);
        }
        Ok(change)
    }
}

/// The words for what the view refused for a list level, in the interface
/// language. `level` is the level (0 to 8) the change was for.
pub fn level_message(strings: &Strings, error: ListLevelError, level: u8) -> String {
    match error {
        ListLevelError::NotInList => strings.ll_err_not_in_list.to_owned(),
        ListLevelError::LevelOutOfRange => strings.ll_err_level.to_owned(),
        ListLevelError::BadPattern => {
            let text = i18n::fill(strings.ll_err_pattern, "max", &MAX_LEVEL_TEXT.to_string());
            i18n::fill(&text, "levels", &(u32::from(level) + 1).to_string())
        }
        ListLevelError::StartOutOfRange => dialog_forms::message(
            strings,
            Problem::Range(Label::LevelStart, 0.0, MAX_LEVEL_START as f32, false),
        ),
        ListLevelError::PositionOutOfRange => dialog_forms::message(
            strings,
            Problem::Range(Label::LevelPosition, 0.0, MAX_LEVEL_POINTS, true),
        ),
        ListLevelError::UnknownFormat => strings.ll_err_format.to_owned(),
        ListLevelError::NoHeadingStyles => strings.ll_err_no_heading.to_owned(),
    }
}

/// The words for what the view refused for a table style, in the interface
/// language.
pub fn table_message(strings: &Strings, error: TableStyleError) -> String {
    match error {
        TableStyleError::NotInTable => strings.ts_err_not_in_table.to_owned(),
        TableStyleError::UnknownStyle => strings.ts_err_unknown.to_owned(),
    }
}

/// The six look switches as the window's menu keeps them: bit 0 header row,
/// 1 total row, 2 first column, 3 last column, 4 banded rows, 5 banded
/// columns. The banded switches are the inverse of the table's `no_h_band`
/// and `no_v_band`.
pub fn look_bits(look: &TableLook) -> i32 {
    i32::from(look.first_row)
        | i32::from(look.last_row) << 1
        | i32::from(look.first_col) << 2
        | i32::from(look.last_col) << 3
        | i32::from(!look.no_h_band) << 4
        | i32::from(!look.no_v_band) << 5
}

/// The change that flips switch `bit` (0 to 5, as in [`look_bits`]) from the
/// state `look`: `None` for a bit outside them.
pub fn flip_look(look: &TableLook, bit: u32) -> Option<TableLookChange> {
    let now = look_bits(look) >> bit & 1 == 1;
    let mut change = TableLookChange::default();
    match bit {
        0 => change.first_row = Some(!now),
        1 => change.last_row = Some(!now),
        2 => change.first_col = Some(!now),
        3 => change.last_col = Some(!now),
        4 => change.banded_rows = Some(!now),
        5 => change.banded_cols = Some(!now),
        _ => return None,
    }
    Some(change)
}

#[cfg(test)]
mod tests {
    use aster_surface::doc_view::MultilevelPreset;

    use super::*;
    use crate::i18n::Language;

    fn level() -> LevelDialog {
        LevelDialog {
            level: 1,
            format: NumberFormat::LowerLetter,
            text: "%2)".into(),
            start: 1,
            restart_after_higher: true,
            align: Align::Left,
            number_position: 18.0,
            text_indent: 36.0,
            suffix: Suffix::Tab,
            linked_style: None,
            sample: "a)".into(),
        }
    }

    #[test]
    fn a_form_left_alone_changes_nothing_and_an_edit_sends_only_itself() {
        let shown = LevelForm::of(&level());
        assert_eq!(shown.to_change(&shown).unwrap(), LevelChange::default());
        let mut form = shown.clone();
        form.pattern = "%1.%2".into();
        form.start = "3".into();
        form.restart = 0;
        form.follow = 1;
        form.indent = "40.5".into();
        let change = form.to_change(&shown).unwrap();
        assert_eq!(change.text.as_deref(), Some("%1.%2"));
        assert_eq!(change.start, Some(3));
        assert_eq!(change.restart_after_higher, Some(false));
        assert_eq!(change.suffix, Some(Suffix::Space));
        assert_eq!(change.text_indent, Some(40.5));
        assert_eq!(change.format, None);
        assert_eq!(change.number_position, None);
        assert_eq!(change.align, None);
    }

    #[test]
    fn bad_numbers_name_their_field_and_range() {
        let shown = LevelForm::of(&level());
        let mut form = shown.clone();
        form.start = "40000".into();
        let problem = form.to_change(&shown).unwrap_err();
        let text = dialog_forms::message(Language::En.strings(), problem);
        assert!(
            text.contains("Start At") && text.contains("32767"),
            "{text}"
        );
        form.start = "x".into();
        assert_eq!(
            form.to_change(&shown),
            Err(Problem::Number(Label::LevelStart))
        );
        form.start = "1".into();
        form.position = "-3".into();
        let text =
            dialog_forms::message(Language::En.strings(), form.to_change(&shown).unwrap_err());
        assert!(
            text.contains("Number Position") && text.contains("1584"),
            "{text}"
        );
    }

    #[test]
    fn every_refusal_has_words_in_every_language() {
        for language in Language::ALL {
            let strings = language.strings();
            for error in [
                ListLevelError::NotInList,
                ListLevelError::LevelOutOfRange,
                ListLevelError::BadPattern,
                ListLevelError::StartOutOfRange,
                ListLevelError::PositionOutOfRange,
                ListLevelError::UnknownFormat,
                ListLevelError::NoHeadingStyles,
            ] {
                let text = level_message(strings, error, 2);
                assert!(
                    !text.is_empty() && !text.contains('{'),
                    "{language:?} {text}"
                );
            }
            for error in [TableStyleError::NotInTable, TableStyleError::UnknownStyle] {
                assert!(!table_message(strings, error).is_empty());
            }
            assert!(!strings.ml_chapter.is_empty());
        }
        let en = Language::En.strings();
        assert!(level_message(en, ListLevelError::BadPattern, 2).contains("1 to 3"));
        assert!(level_message(en, ListLevelError::BadPattern, 2).contains("64"));
        assert!(MultilevelPreset::ALL.len() == 5);
    }

    #[test]
    fn the_look_bits_invert_the_banded_switches() {
        let look = TableLook {
            first_row: true,
            no_h_band: false,
            no_v_band: true,
            ..TableLook::default()
        };
        let bits = look_bits(&look);
        assert_eq!(bits & 1, 1);
        assert_eq!(bits >> 4 & 1, 1);
        assert_eq!(bits >> 5 & 1, 0);
        let change = flip_look(&look, 4).unwrap();
        assert_eq!(change.banded_rows, Some(false));
        let change = flip_look(&look, 5).unwrap();
        assert_eq!(change.banded_cols, Some(true));
        assert_eq!(flip_look(&look, 6), None);
    }

    #[test]
    fn a_style_the_list_does_not_have_is_an_extra_row() {
        let strings = Language::En.strings();
        assert_eq!(format_rows(&NumberFormat::Decimal).len(), 18);
        let other = NumberFormat::Other("x".into());
        assert_eq!(format_rows(&other).len(), 19);
        assert!(!format_name(strings, &other).is_empty());
    }
}
