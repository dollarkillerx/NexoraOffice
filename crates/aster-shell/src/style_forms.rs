//! The fields of the Styles and Tabs dialogs of a Word document, as texts and
//! choices, and the words for what the view refuses.
//!
//! Like [`crate::dialog_forms`], which it builds on: what the view says is
//! shown, what the user typed becomes the change the view takes holding only
//! what was changed (a field left as it was is not sent), or names the field
//! that is wrong. Lengths are points.

use aster_surface::doc_view::{
    Align, CharStyleChange, CharStyleDialog, MAX_STYLE_NAME, MAX_TAB_STOPS, ParagraphDialog,
    StyleChange, StyleDialog, StyleError, StyleField, TabError, TabStopDialog,
};
use aster_writer::edit::MIN_TAB_GAP;
use aster_writer::{TabAlign, TabLeader, TabStop};

use crate::dialog_forms::{
    self, Label, MAX_MULTIPLE, MAX_POINTS, MIN_MULTIPLE, ParaForm, Problem, parse_hex, points_in,
    same,
};
use crate::i18n::{self, Strings};
use crate::page_form::{parse_points, points_text};

/// The size a style may have, points (the model's limit).
pub const MIN_STYLE_SIZE: f32 = 1.0;
pub const MAX_STYLE_SIZE: f32 = 1638.0;

/// The alignment choices of the dialog, in the order of its chips.
const ALIGNS: [Align; 4] = [Align::Left, Align::Center, Align::Right, Align::Justify];

// --- The Styles dialog ---

/// What the Styles dialog's fields hold for one style. `align` is the chip
/// (-1 where the style has an alignment the chips do not list); the three
/// check boxes are 0 off, 1 on; the lengths are in `para`, in the form of the
/// Paragraph dialog (its two check boxes of lines and widows are not the
/// style's and are left alone).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StyleForm {
    pub font: String,
    pub east_asian_font: String,
    pub size: String,
    pub bold: i32,
    pub italic: i32,
    pub underline: i32,
    /// Strikethrough and highlight colour: a character style's only.
    pub strike: i32,
    pub highlight: String,
    pub color: String,
    pub align: i32,
    pub para: ParaForm,
    /// The id of the style of the next paragraph; `None` for the style itself.
    pub next: Option<String>,
}

impl StyleForm {
    /// The fields as the view reports the style.
    pub fn of(style: &StyleDialog) -> Self {
        let para = ParaForm::of(&ParagraphDialog {
            left_indent: Some(style.left_indent),
            right_indent: Some(style.right_indent),
            first_line: Some(style.first_line),
            space_before: Some(style.space_before),
            space_after: Some(style.space_after),
            line: Some(style.line),
            keep_with_next: Some(style.keep_with_next),
            keep_lines_together: None,
            widow_control: None,
            page_break_before: Some(style.page_break_before),
        });
        Self {
            font: style.font.clone().unwrap_or_default(),
            east_asian_font: style.east_asian_font.clone().unwrap_or_default(),
            size: points_text(style.size),
            bold: i32::from(style.bold),
            italic: i32::from(style.italic),
            underline: i32::from(style.underline),
            strike: 0,
            highlight: String::new(),
            color: style.color.map(dialog_forms::hex_text).unwrap_or_default(),
            align: ALIGNS
                .iter()
                .position(|a| *a == style.align)
                .map_or(-1, |i| i as i32),
            para,
            next: style.next.clone(),
        }
    }

    /// The fields as the view reports a character style: only the text
    /// fields are set.
    pub fn of_char(style: &CharStyleDialog) -> Self {
        Self {
            font: style.font.clone().unwrap_or_default(),
            east_asian_font: style.east_asian_font.clone().unwrap_or_default(),
            size: points_text(style.size),
            bold: i32::from(style.bold),
            italic: i32::from(style.italic),
            underline: i32::from(style.underline),
            strike: i32::from(style.strike),
            highlight: style
                .highlight
                .map(dialog_forms::hex_text)
                .unwrap_or_default(),
            color: style.color.map(dialog_forms::hex_text).unwrap_or_default(),
            align: 0,
            para: ParaForm::default(),
            next: None,
        }
    }

    /// What was changed since `shown` for a character style, as the change
    /// the view takes (the same rules as [`StyleForm::to_change`]; an emptied
    /// highlight means none).
    pub fn to_char_change(&self, shown: &StyleForm) -> Result<CharStyleChange, Problem> {
        let mut change = CharStyleChange::default();
        let typeface = |now: &str, was: &str| {
            (!same(now, was)).then(|| Some(now.trim().to_owned()).filter(|t| !t.is_empty()))
        };
        change.font = typeface(&self.font, &shown.font);
        change.east_asian_font = typeface(&self.east_asian_font, &shown.east_asian_font);
        if !self.size.trim().is_empty() && !same(&self.size, &shown.size) {
            change.size = Some(points_in(
                Label::StyleSize,
                &self.size,
                MIN_STYLE_SIZE,
                MAX_STYLE_SIZE,
            )?);
        }
        let flag = |now: i32, was: i32| (now != was).then_some(now == 1);
        change.bold = flag(self.bold, shown.bold);
        change.italic = flag(self.italic, shown.italic);
        change.underline = flag(self.underline, shown.underline);
        change.strike = flag(self.strike, shown.strike);
        let colour = |now: &str, was: &str, label| -> Result<_, Problem> {
            if same(now, was) {
                return Ok(None);
            }
            Ok(Some(if now.trim().is_empty() {
                None
            } else {
                Some(parse_hex(now).ok_or(Problem::Color(label))?)
            }))
        };
        change.color = colour(&self.color, &shown.color, Label::StyleColor)?;
        change.highlight = colour(&self.highlight, &shown.highlight, Label::Highlight)?;
        Ok(change)
    }

    /// What was changed since `shown` (the form the dialog showed for the
    /// style), as the change the view takes. A field emptied changes nothing,
    /// except the two typefaces and the colour, where it means "the
    /// document's own" and "automatic".
    pub fn to_change(&self, shown: &StyleForm) -> Result<StyleChange, Problem> {
        let mut change = StyleChange::default();
        let typeface = |now: &str, was: &str| {
            (!same(now, was)).then(|| Some(now.trim().to_owned()).filter(|t| !t.is_empty()))
        };
        change.font = typeface(&self.font, &shown.font);
        change.east_asian_font = typeface(&self.east_asian_font, &shown.east_asian_font);
        if !self.size.trim().is_empty() && !same(&self.size, &shown.size) {
            change.size = Some(points_in(
                Label::StyleSize,
                &self.size,
                MIN_STYLE_SIZE,
                MAX_STYLE_SIZE,
            )?);
        }
        let flag = |now: i32, was: i32| (now != was).then_some(now == 1);
        change.bold = flag(self.bold, shown.bold);
        change.italic = flag(self.italic, shown.italic);
        change.underline = flag(self.underline, shown.underline);
        if !same(&self.color, &shown.color) {
            change.color = Some(if self.color.trim().is_empty() {
                None
            } else {
                Some(parse_hex(&self.color).ok_or(Problem::Color(Label::StyleColor))?)
            });
        }
        if self.align != shown.align
            && let Some(align) = usize::try_from(self.align).ok().and_then(|i| ALIGNS.get(i))
        {
            change.align = Some(*align);
        }
        let paragraph = self.para.to_patch(&shown.para)?;
        change.left_indent = paragraph.left_indent;
        change.right_indent = paragraph.right_indent;
        change.first_line = paragraph.first_line;
        change.space_before = paragraph.space_before;
        change.space_after = paragraph.space_after;
        change.line = paragraph.line;
        change.keep_with_next = paragraph.keep_with_next;
        change.page_break_before = paragraph.page_break_before;
        if self.next != shown.next {
            change.next = Some(self.next.clone());
        }
        Ok(change)
    }
}

/// The words for what the view refused for a style, in the interface
/// language. `name` is the name that was typed (for a name that is taken).
pub fn style_message(strings: &Strings, error: StyleError, name: &str) -> String {
    let range = |label, min, max, points| {
        dialog_forms::message(strings, Problem::Range(label, min, max, points))
    };
    match error {
        StyleError::EmptyName => strings.style_err_empty.to_owned(),
        StyleError::NameTooLong => {
            i18n::fill(strings.style_err_long, "max", &MAX_STYLE_NAME.to_string())
        }
        StyleError::NameTaken => i18n::fill(strings.style_err_taken, "name", name),
        StyleError::UnknownStyle | StyleError::NotParagraphStyle | StyleError::UnknownBase => {
            strings.style_err_unknown.to_owned()
        }
        StyleError::BasedOnSelf => strings.style_err_based_self.to_owned(),
        StyleError::BasedOnCycle => strings.style_err_based_cycle.to_owned(),
        StyleError::BasedOnWrongKind => strings.style_err_based_kind.to_owned(),
        StyleError::NotCharacterStyle => strings.style_err_not_char.to_owned(),
        StyleError::NoParagraph => strings.style_err_no_paragraph.to_owned(),
        StyleError::BadValue(field) => match field {
            StyleField::Size => range(Label::StyleSize, MIN_STYLE_SIZE, MAX_STYLE_SIZE, true),
            StyleField::LeftIndent => range(Label::Left, -MAX_POINTS, MAX_POINTS, true),
            StyleField::RightIndent => range(Label::Right, -MAX_POINTS, MAX_POINTS, true),
            StyleField::FirstLine => range(Label::By, 0.0, MAX_POINTS, true),
            StyleField::SpaceBefore => range(Label::Before, 0.0, MAX_POINTS, true),
            StyleField::SpaceAfter => range(Label::After, 0.0, MAX_POINTS, true),
            StyleField::LineSpacing => range(Label::LineValue, MIN_MULTIPLE, MAX_MULTIPLE, false),
            StyleField::Next => strings.style_err_next.to_owned(),
        },
    }
}

// --- The Tabs dialog ---

/// The alignments of a tab stop, in the order of the dialog's chips.
pub const TAB_ALIGNS: [TabAlign; 5] = [
    TabAlign::Left,
    TabAlign::Center,
    TabAlign::Right,
    TabAlign::Decimal,
    TabAlign::Bar,
];

/// The leaders of a tab stop, in the order of the dialog's chips.
pub const TAB_LEADERS: [TabLeader; 5] = [
    TabLeader::None,
    TabLeader::Dots,
    TabLeader::Hyphens,
    TabLeader::Underscore,
    TabLeader::MiddleDots,
];

/// The largest position and default distance, points.
pub const MAX_TAB_POINTS: f32 = 1584.0;
/// The least distance of two stops, points.
pub fn min_tab_gap() -> f32 {
    MIN_TAB_GAP as f32 / 20.0
}

/// The words for an alignment, in the interface language.
pub fn tab_align_name(strings: &Strings, align: TabAlign) -> &'static str {
    match align {
        TabAlign::Left => strings.align_left,
        TabAlign::Center => strings.align_center,
        TabAlign::Right => strings.align_right,
        TabAlign::Decimal => strings.tabs_decimal,
        TabAlign::Bar => strings.tabs_bar,
    }
}

/// The words for a leader, in the interface language.
pub fn tab_leader_name(strings: &Strings, leader: TabLeader) -> &'static str {
    match leader {
        TabLeader::None => strings.list_none,
        TabLeader::Dots => strings.tabs_leader_dots,
        TabLeader::Hyphens => strings.tabs_leader_hyphens,
        TabLeader::Underscore => strings.tabs_leader_underscore,
        TabLeader::MiddleDots => strings.tabs_leader_middle,
    }
}

/// One row of the list: the position, the alignment, and the leader unless
/// there is none (`72 pt · Centred · Dots`).
pub fn tab_row(strings: &Strings, stop: &TabStopDialog) -> String {
    let mut row = format!(
        "{} {} · {}",
        points_text(stop.position),
        strings.unit_word,
        tab_align_name(strings, stop.align)
    );
    if stop.leader != TabLeader::None {
        row.push_str(" · ");
        row.push_str(tab_leader_name(strings, stop.leader));
    }
    row
}

/// A stop as the fields say it: the position typed (points, within 0 and
/// 1584, held to a twip) and the chips.
pub fn tab_stop_of(position: &str, align: i32, leader: i32) -> Result<TabStopDialog, Problem> {
    let value = points_in(Label::TabPosition, position, 0.0, MAX_TAB_POINTS)?;
    Ok(TabStopDialog {
        position: (value * 20.0).round() / 20.0,
        align: usize::try_from(align)
            .ok()
            .and_then(|i| TAB_ALIGNS.get(i))
            .copied()
            .unwrap_or_default(),
        leader: usize::try_from(leader)
            .ok()
            .and_then(|i| TAB_LEADERS.get(i))
            .copied()
            .unwrap_or_default(),
    })
}

/// The default distance as typed (points, from a twip to 1584).
pub fn default_tab_of(text: &str) -> Result<f32, Problem> {
    let value = parse_points(text).ok_or(Problem::Number(Label::TabDefault))?;
    let least = 1.0 / 20.0;
    if (least..=MAX_TAB_POINTS).contains(&value) {
        Ok((value * 20.0).round() / 20.0)
    } else {
        Err(Problem::Range(
            Label::TabDefault,
            least,
            MAX_TAB_POINTS,
            true,
        ))
    }
}

/// Whether the stops can be set: the model's rule, applied to the list the
/// dialog holds.
pub fn check_stops(stops: &[TabStopDialog]) -> Result<(), TabError> {
    let model: Vec<TabStop> = stops
        .iter()
        .map(|s| TabStop {
            position: (s.position * 20.0).round() as i32,
            align: s.align,
            leader: s.leader,
        })
        .collect();
    aster_writer::edit::validate_stops(&model).map(|_| ())
}

/// Put `stop` in the list, in order of position: it replaces the stop at the
/// same place (the dialog's "set"). The list is left as it was when the
/// result would not be allowed.
pub fn put_stop(list: &mut Vec<TabStopDialog>, stop: TabStopDialog) -> Result<(), TabError> {
    let mut next = list.clone();
    match next
        .iter()
        .position(|s| (s.position - stop.position).abs() < 0.025)
    {
        Some(at) => next[at] = stop,
        None => next.push(stop),
    }
    next.sort_by(|a, b| a.position.total_cmp(&b.position));
    check_stops(&next)?;
    *list = next;
    Ok(())
}

/// The words for what the view refused for the tab stops, in the interface
/// language.
pub fn tab_message(strings: &Strings, error: TabError) -> String {
    match error {
        TabError::TooMany => i18n::fill(strings.tabs_err_many, "max", &MAX_TAB_STOPS.to_string()),
        TabError::PositionOutOfRange => dialog_forms::message(
            strings,
            Problem::Range(Label::TabPosition, 0.0, MAX_TAB_POINTS, true),
        ),
        TabError::TooClose => {
            i18n::fill(strings.tabs_err_close, "min", &points_text(min_tab_gap()))
        }
        TabError::DefaultOutOfRange => dialog_forms::message(
            strings,
            Problem::Range(Label::TabDefault, 1.0 / 20.0, MAX_TAB_POINTS, true),
        ),
    }
}

#[cfg(test)]
mod tests {
    use aster_surface::doc_view::LineRule;

    use super::*;
    use crate::i18n::Language;

    fn style() -> StyleDialog {
        StyleDialog {
            id: "Quote".into(),
            name: "Quote".into(),
            based_on: Some("Normal".into()),
            based_on_choices: Vec::new(),
            next: None,
            font: Some("Georgia".into()),
            east_asian_font: None,
            size: 11.0,
            bold: false,
            italic: true,
            underline: false,
            color: Some([0x1F, 0x4E, 0x79, 0xFF]),
            align: Align::Center,
            left_indent: 36.0,
            right_indent: 0.0,
            first_line: -18.0,
            space_before: 6.0,
            space_after: 6.0,
            line: LineRule::Multiple(1.15),
            keep_with_next: true,
            page_break_before: false,
        }
    }

    #[test]
    fn the_four_parent_refusals_have_their_own_words() {
        let en = Language::En.strings();
        let mut seen = std::collections::HashSet::new();
        for error in [
            StyleError::BasedOnSelf,
            StyleError::BasedOnCycle,
            StyleError::BasedOnWrongKind,
            StyleError::NotCharacterStyle,
        ] {
            let text = style_message(en, error, "");
            assert_ne!(text, en.style_err_unknown);
            assert!(seen.insert(text));
        }
    }

    #[test]
    fn a_character_style_form_sends_only_what_was_edited() {
        let shown = StyleForm::of_char(&CharStyleDialog {
            id: "Emph".into(),
            name: "Emphasis".into(),
            based_on: None,
            based_on_choices: Vec::new(),
            linked: None,
            font: None,
            east_asian_font: None,
            size: 11.0,
            bold: false,
            italic: true,
            underline: false,
            strike: false,
            color: None,
            highlight: None,
        });
        assert_eq!(
            shown.to_char_change(&shown).unwrap(),
            CharStyleChange::default()
        );
        let mut form = shown.clone();
        form.bold = 1;
        form.strike = 1;
        form.highlight = "ffff00".into();
        form.size = "13.5".into();
        let change = form.to_char_change(&shown).unwrap();
        assert_eq!(change.bold, Some(true));
        assert_eq!(change.strike, Some(true));
        assert_eq!(change.italic, None);
        assert_eq!(change.size, Some(13.5));
        assert_eq!(change.highlight, Some(Some([0xFF, 0xFF, 0x00, 0xFF])));
        form.highlight = "zz".into();
        assert_eq!(
            form.to_char_change(&shown),
            Err(Problem::Color(Label::Highlight))
        );
    }

    #[test]
    fn a_style_is_shown_and_a_form_left_alone_changes_nothing() {
        let shown = StyleForm::of(&style());
        assert_eq!(shown.font, "Georgia");
        assert_eq!(shown.size, "11");
        assert_eq!(shown.italic, 1);
        assert_eq!(shown.color, "1F4E79");
        assert_eq!(shown.align, 1);
        assert_eq!(shown.para.left, "36");
        assert_eq!(shown.para.special, 2);
        assert_eq!(shown.para.by, "18");
        assert_eq!(shown.para.line, 5);
        assert_eq!(shown.to_change(&shown), Ok(StyleChange::default()));
    }

    #[test]
    fn only_what_was_edited_is_sent() {
        let shown = StyleForm::of(&style());
        let mut form = shown.clone();
        form.size = "14".into();
        form.bold = 1;
        form.color = String::new();
        form.font = String::new();
        form.align = 3;
        form.para.after = "12".into();
        form.next = Some("Normal".into());
        let change = form.to_change(&shown).unwrap();
        assert_eq!(change.size, Some(14.0));
        assert_eq!(change.bold, Some(true));
        assert_eq!(change.italic, None);
        assert_eq!(change.color, Some(None));
        assert_eq!(change.font, Some(None));
        assert_eq!(change.east_asian_font, None);
        assert_eq!(change.align, Some(Align::Justify));
        assert_eq!(change.space_after, Some(12.0));
        assert_eq!(change.space_before, None);
        assert_eq!(change.next, Some(Some("Normal".into())));
        form.color = "zz".into();
        assert_eq!(
            form.to_change(&shown),
            Err(Problem::Color(Label::StyleColor))
        );
    }

    #[test]
    fn a_size_out_of_range_names_the_field_and_the_range() {
        let shown = StyleForm::of(&style());
        let mut form = shown.clone();
        form.size = "2000".into();
        let problem = form.to_change(&shown).unwrap_err();
        let text = dialog_forms::message(Language::En.strings(), problem);
        assert!(text.contains("Size") && text.contains("1638"), "{text}");
        form.size = "abc".into();
        assert_eq!(
            form.to_change(&shown),
            Err(Problem::Number(Label::StyleSize))
        );
    }

    #[test]
    fn every_refusal_of_a_style_has_words_with_its_limit() {
        let en = Language::En.strings();
        assert!(style_message(en, StyleError::NameTooLong, "").contains("100"));
        assert!(style_message(en, StyleError::NameTaken, "Mine").contains("Mine"));
        assert!(style_message(en, StyleError::BadValue(StyleField::Size), "").contains("1638"));
        assert!(
            style_message(en, StyleError::BadValue(StyleField::LineSpacing), "").contains("132")
        );
        for language in Language::ALL {
            let strings = language.strings();
            for error in [
                StyleError::EmptyName,
                StyleError::NameTooLong,
                StyleError::NameTaken,
                StyleError::UnknownStyle,
                StyleError::NotParagraphStyle,
                StyleError::UnknownBase,
                StyleError::NoParagraph,
                StyleError::BadValue(StyleField::Next),
                StyleError::BadValue(StyleField::LeftIndent),
                StyleError::BasedOnSelf,
                StyleError::BasedOnCycle,
                StyleError::BasedOnWrongKind,
                StyleError::NotCharacterStyle,
            ] {
                let text = style_message(strings, error, "x");
                assert!(
                    !text.is_empty() && !text.contains('{'),
                    "{language:?} {text}"
                );
            }
        }
    }

    #[test]
    fn a_stop_replaces_the_one_at_its_place_and_the_list_stays_in_order() {
        let stop = |position, align| TabStopDialog {
            position,
            align,
            leader: TabLeader::None,
        };
        let mut list = vec![stop(72.0, TabAlign::Left)];
        put_stop(&mut list, stop(36.0, TabAlign::Right)).unwrap();
        put_stop(&mut list, stop(72.0, TabAlign::Center)).unwrap();
        assert_eq!(
            list,
            vec![stop(36.0, TabAlign::Right), stop(72.0, TabAlign::Center)]
        );
        // Too close to another stop: refused, the list is as it was.
        assert_eq!(
            put_stop(&mut list, stop(36.5, TabAlign::Left)),
            Err(TabError::TooClose)
        );
        assert_eq!(list.len(), 2);
        let mut full: Vec<_> = (0..MAX_TAB_STOPS)
            .map(|i| stop(i as f32 * 10.0, TabAlign::Left))
            .collect();
        assert_eq!(
            put_stop(&mut full, stop(1000.0, TabAlign::Left)),
            Err(TabError::TooMany)
        );
    }

    #[test]
    fn tab_fields_are_checked_and_held_to_a_twip() {
        let stop = tab_stop_of("72.03", 2, 1).unwrap();
        assert_eq!(stop.position, 72.05);
        assert_eq!(stop.align, TabAlign::Right);
        assert_eq!(stop.leader, TabLeader::Dots);
        assert_eq!(
            tab_stop_of("1585", 0, 0),
            Err(Problem::Range(Label::TabPosition, 0.0, 1584.0, true))
        );
        assert_eq!(
            tab_stop_of("", 0, 0),
            Err(Problem::Number(Label::TabPosition))
        );
        assert_eq!(default_tab_of("36"), Ok(36.0));
        assert!(default_tab_of("0").is_err());
        assert!(default_tab_of("2000").is_err());
        assert!(default_tab_of("x").is_err());
    }

    #[test]
    fn every_refusal_of_tab_stops_has_words_with_its_limit() {
        let en = Language::En.strings();
        assert!(tab_message(en, TabError::TooMany).contains("50"));
        assert!(tab_message(en, TabError::PositionOutOfRange).contains("1584"));
        assert!(tab_message(en, TabError::TooClose).contains('1'));
        assert!(tab_message(en, TabError::DefaultOutOfRange).contains("1584"));
        for language in Language::ALL {
            let strings = language.strings();
            for error in [
                TabError::TooMany,
                TabError::PositionOutOfRange,
                TabError::TooClose,
                TabError::DefaultOutOfRange,
            ] {
                let text = tab_message(strings, error);
                assert!(
                    !text.is_empty() && !text.contains('{'),
                    "{language:?} {text}"
                );
            }
        }
        let row = tab_row(
            en,
            &TabStopDialog {
                position: 72.0,
                align: TabAlign::Center,
                leader: TabLeader::Dots,
            },
        );
        assert_eq!(row, "72 pt · Centred · Dots");
    }
}
