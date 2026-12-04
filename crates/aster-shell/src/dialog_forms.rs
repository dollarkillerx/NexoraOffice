//! The fields of the Paragraph, Font, Borders and Shading, and Row Height and
//! Column Width dialogs of a Word document, as texts and choices: what the
//! view says is shown (a value the selection does not share is a blank field
//! or a choice of -1 or a third state), and what the user typed becomes the
//! patch the view takes, holding only what was changed, or says which field
//! is wrong.
//!
//! Lengths are points here (the unit the view speaks); the Page Setup dialog
//! is in centimetres (see `page_form`).

use aster_surface::doc_view::{
    BorderPreset, CellLook, CellSizes, CharacterDialog, CharacterPatch, LineRule, MAX_CHAR_SPACING,
    MAX_RAISE, ParagraphDialog, ParagraphField, ParagraphFormatError, RowRule, Tri,
};

use crate::i18n::{self, Strings};
use crate::page_form::{parse_points, points_text};

/// The most an indent or a space is, points (the model's limit).
pub const MAX_POINTS: f32 = 1584.0;
/// The line-spacing multiples the model takes.
pub const MIN_MULTIPLE: f32 = 0.06;
pub const MAX_MULTIPLE: f32 = 132.0;
/// The smallest exact line height, points.
pub const MIN_EXACT_LINE: f32 = 0.7;
/// The narrowest column, points (a twelfth of an inch is 6; the model keeps a
/// column at least a sixth of an inch).
pub const MIN_COLUMN: f32 = 12.0;
/// The line widths the borders take, points.
pub const MIN_BORDER: f32 = 0.25;
pub const MAX_BORDER: f32 = 6.0;
/// What the borders start with, points.
pub const DEFAULT_BORDER: f32 = 0.5;

/// The field a problem is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Label {
    Left,
    Right,
    By,
    Before,
    After,
    LineValue,
    Spacing,
    Raise,
    Width,
    LineColor,
    ShadingColor,
    Column,
    Height,
    /// The Styles dialog's size and colour, the Tabs dialog's position and
    /// default distance.
    StyleSize,
    StyleColor,
    TabPosition,
    TabDefault,
    /// The character style's highlight colour.
    Highlight,
    /// The list level dialog's start value, number position and text indent.
    LevelStart,
    LevelPosition,
    LevelIndent,
}

impl Label {
    fn text(self, strings: &Strings) -> &'static str {
        match self {
            Label::Left => strings.para_left,
            Label::Right => strings.para_right,
            Label::By => strings.para_by,
            Label::Before => strings.spacing_before,
            Label::After => strings.spacing_after,
            Label::LineValue => strings.para_line_value,
            Label::Spacing => strings.font_spacing,
            Label::Raise => strings.font_raise,
            Label::Width => strings.bs_width,
            Label::LineColor => strings.bs_color,
            Label::ShadingColor => strings.bs_shading_color,
            Label::Column => strings.sz_column,
            Label::Height => strings.sz_height,
            Label::StyleSize => strings.style_size,
            Label::StyleColor => strings.approval_word_color,
            Label::TabPosition => strings.tabs_position,
            Label::TabDefault => strings.tabs_default,
            Label::Highlight => strings.approval_word_highlight,
            Label::LevelStart => strings.ll_start,
            Label::LevelPosition => strings.ll_position,
            Label::LevelIndent => strings.ll_indent,
        }
    }
}

/// Why a form is not taken.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Problem {
    /// The field is not a number.
    Number(Label),
    /// The number is out of limits: the field, the least and the most, and
    /// whether the unit is points (a multiple has none).
    Range(Label, f32, f32, bool),
    /// The field is not a colour of six hexadecimal digits.
    Color(Label),
    /// Superscript and subscript were both asked for.
    Script,
}

/// The words for a problem in the interface language, naming the field.
pub fn message(strings: &Strings, problem: Problem) -> String {
    match problem {
        Problem::Number(label) => i18n::fill(strings.page_err_number, "field", label.text(strings)),
        Problem::Range(label, min, max, points) => {
            // The unit word of the language ("磅", "pt"), with the space
            // the template has before it; a plain number leaves both out.
            let template = strings.page_err_range.replace(" {unit}", "{unit}");
            let text = i18n::fill(&template, "field", label.text(strings));
            let text = i18n::fill(&text, "min", &points_text(min));
            let text = i18n::fill(&text, "max", &points_text(max));
            let unit = if points {
                format!(" {}", strings.unit_word)
            } else {
                String::new()
            };
            i18n::fill(&text, "unit", &unit)
        }
        Problem::Color(label) => i18n::fill(strings.form_err_color, "field", label.text(strings)),
        Problem::Script => strings.font_err_script.to_owned(),
    }
}

/// A colour as the dialogs show it: six upper-case hexadecimal digits.
pub fn hex_text(color: [u8; 4]) -> String {
    format!("{:02X}{:02X}{:02X}", color[0], color[1], color[2])
}

/// A colour typed as six hexadecimal digits, with or without a `#`.
pub fn parse_hex(text: &str) -> Option<[u8; 4]> {
    let text = text.trim();
    let text = text.strip_prefix('#').unwrap_or(text);
    if text.len() != 6 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |at: usize| u8::from_str_radix(&text[at..at + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?, 0xFF])
}

/// A number of points that was typed, within `min` and `max`.
pub(crate) fn points_in(label: Label, text: &str, min: f32, max: f32) -> Result<f32, Problem> {
    let value = parse_points(text).ok_or(Problem::Number(label))?;
    if (min..=max).contains(&value) {
        Ok(value)
    } else {
        Err(Problem::Range(label, min, max, true))
    }
}

/// The most rows and columns of a table the Word editor makes (its own
/// limits, `aster_writer::edit::table`).
pub const WRITER_MAX_ROWS: usize = 10_000;
pub const WRITER_MAX_COLUMNS: usize = 63;

/// The rows and columns typed into the Insert Table dialog: whole numbers
/// of at least 1; larger ones are cut to the limits. Anything else gives
/// the sentence the dialog shows.
pub fn table_sides(
    strings: &Strings,
    rows: &str,
    columns: &str,
    (max_rows, max_columns): (usize, usize),
) -> Result<(usize, usize), String> {
    let number = |text: &str| text.trim().parse::<usize>().ok().filter(|n| *n > 0);
    match (number(rows), number(columns)) {
        (Some(rows), Some(columns)) => Ok((rows.min(max_rows), columns.min(max_columns))),
        _ => {
            let text = i18n::fill(strings.table_err_size, "rows", &max_rows.to_string());
            Err(i18n::fill(&text, "columns", &max_columns.to_string()))
        }
    }
}

pub(crate) fn same(now: &str, shown: &str) -> bool {
    now.trim() == shown.trim()
}

// --- The Paragraph dialog ---

/// The first-line choice: no special indent.
pub const SPECIAL_NONE: i32 = 0;
pub const SPECIAL_FIRST_LINE: i32 = 1;
pub const SPECIAL_HANGING: i32 = 2;

/// The line spacing choices, in the order of the dialog's list.
pub const LINE_SINGLE: i32 = 0;
pub const LINE_ONE_HALF: i32 = 1;
pub const LINE_DOUBLE: i32 = 2;
pub const LINE_AT_LEAST: i32 = 3;
pub const LINE_EXACTLY: i32 = 4;
pub const LINE_MULTIPLE: i32 = 5;

/// What the Paragraph dialog's fields hold. Choices are -1 where the
/// paragraphs differ; the four check boxes are 0 off, 1 on, 2 differ.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParaForm {
    pub left: String,
    pub right: String,
    pub special: i32,
    pub by: String,
    pub before: String,
    pub after: String,
    pub line: i32,
    pub line_value: String,
    pub keep_next: i32,
    pub keep_lines: i32,
    pub widow: i32,
    pub page_break: i32,
}

fn tri_of(value: Option<bool>) -> i32 {
    match value {
        Some(true) => 1,
        Some(false) => 0,
        None => 2,
    }
}

fn text_of(points: Option<f32>) -> String {
    points.map(points_text).unwrap_or_default()
}

impl ParaForm {
    /// The fields as the view reports the paragraphs.
    pub fn of(format: &ParagraphDialog) -> Self {
        let (special, by) = match format.first_line {
            None => (-1, String::new()),
            Some(v) if v > 0.0 => (SPECIAL_FIRST_LINE, points_text(v)),
            Some(v) if v < 0.0 => (SPECIAL_HANGING, points_text(-v)),
            Some(_) => (SPECIAL_NONE, String::new()),
        };
        let (line, line_value) = match format.line {
            None => (-1, String::new()),
            Some(LineRule::Single) => (LINE_SINGLE, String::new()),
            Some(LineRule::OnePointFive) => (LINE_ONE_HALF, String::new()),
            Some(LineRule::Double) => (LINE_DOUBLE, String::new()),
            Some(LineRule::AtLeast(p)) => (LINE_AT_LEAST, points_text(p)),
            Some(LineRule::Exactly(p)) => (LINE_EXACTLY, points_text(p)),
            Some(LineRule::Multiple(m)) => (LINE_MULTIPLE, points_text(m)),
        };
        Self {
            left: text_of(format.left_indent),
            right: text_of(format.right_indent),
            special,
            by,
            before: text_of(format.space_before),
            after: text_of(format.space_after),
            line,
            line_value,
            keep_next: tri_of(format.keep_with_next),
            keep_lines: tri_of(format.keep_lines_together),
            widow: tri_of(format.widow_control),
            page_break: tri_of(format.page_break_before),
        }
    }

    /// What was changed since `shown` (the form the dialog opened with), as
    /// the patch the view takes; a field left as it was, or emptied, changes
    /// nothing.
    pub fn to_patch(&self, shown: &ParaForm) -> Result<ParagraphDialog, Problem> {
        let mut patch = ParagraphDialog::default();
        let field = |now: &str, was: &str, label, min| -> Result<Option<f32>, Problem> {
            if now.trim().is_empty() || same(now, was) {
                return Ok(None);
            }
            points_in(label, now, min, MAX_POINTS).map(Some)
        };
        patch.left_indent = field(&self.left, &shown.left, Label::Left, -MAX_POINTS)?;
        patch.right_indent = field(&self.right, &shown.right, Label::Right, -MAX_POINTS)?;
        patch.space_before = field(&self.before, &shown.before, Label::Before, 0.0)?;
        patch.space_after = field(&self.after, &shown.after, Label::After, 0.0)?;
        if (self.special != shown.special || !same(&self.by, &shown.by)) && self.special >= 0 {
            patch.first_line = Some(match self.special {
                SPECIAL_NONE => 0.0,
                kind => {
                    let by = points_in(Label::By, &self.by, 0.0, MAX_POINTS)?;
                    if kind == SPECIAL_HANGING { -by } else { by }
                }
            });
        }
        if (self.line != shown.line
            || (self.line >= LINE_AT_LEAST && !same(&self.line_value, &shown.line_value)))
            && self.line >= 0
        {
            patch.line = Some(match self.line {
                LINE_SINGLE => LineRule::Single,
                LINE_ONE_HALF => LineRule::OnePointFive,
                LINE_DOUBLE => LineRule::Double,
                LINE_AT_LEAST => LineRule::AtLeast(points_in(
                    Label::LineValue,
                    &self.line_value,
                    0.0,
                    MAX_POINTS,
                )?),
                LINE_EXACTLY => LineRule::Exactly(points_in(
                    Label::LineValue,
                    &self.line_value,
                    MIN_EXACT_LINE,
                    MAX_POINTS,
                )?),
                _ => {
                    let value =
                        parse_points(&self.line_value).ok_or(Problem::Number(Label::LineValue))?;
                    if !(MIN_MULTIPLE..=MAX_MULTIPLE).contains(&value) {
                        return Err(Problem::Range(
                            Label::LineValue,
                            MIN_MULTIPLE,
                            MAX_MULTIPLE,
                            false,
                        ));
                    }
                    LineRule::Multiple(value)
                }
            });
        }
        let check = |now: i32, was: i32| (now != was && now != 2).then_some(now == 1);
        patch.keep_with_next = check(self.keep_next, shown.keep_next);
        patch.keep_lines_together = check(self.keep_lines, shown.keep_lines);
        patch.widow_control = check(self.widow, shown.widow);
        patch.page_break_before = check(self.page_break, shown.page_break);
        Ok(patch)
    }
}

/// The text of the line spacing value field after the kind was changed from
/// `old` to `new` (`typed` is what the field holds): empty for the named
/// kinds, which have no value; for at least, exactly and multiple the value
/// typed for a kind of the same unit, else the paragraph's own value in that
/// unit (`shown` is the form the dialog opened with; single, one and a half
/// and double count as the factors 1, 1.5 and 2), else 12 pt or the factor
/// 1.15.
pub fn line_value_after_pick(shown: &ParaForm, old: i32, new: i32, typed: &str) -> String {
    let points = |kind: i32| kind == LINE_AT_LEAST || kind == LINE_EXACTLY;
    if new < LINE_AT_LEAST {
        return String::new();
    }
    let same_unit =
        |kind: i32| (points(kind) && points(new)) || (kind == LINE_MULTIPLE && new == kind);
    if same_unit(old) && !typed.trim().is_empty() {
        return typed.trim().to_owned();
    }
    if same_unit(shown.line) && !shown.line_value.trim().is_empty() {
        return shown.line_value.trim().to_owned();
    }
    if new == LINE_MULTIPLE {
        match shown.line {
            LINE_SINGLE => return "1".to_owned(),
            LINE_ONE_HALF => return "1.5".to_owned(),
            LINE_DOUBLE => return "2".to_owned(),
            _ => {}
        }
        return "1.15".to_owned();
    }
    "12".to_owned()
}

/// A refusal of the view for a paragraph field, as a problem naming it.
pub fn paragraph_problem(error: ParagraphFormatError) -> Problem {
    match error.0 {
        ParagraphField::LeftIndent => Problem::Range(Label::Left, -MAX_POINTS, MAX_POINTS, true),
        ParagraphField::RightIndent => Problem::Range(Label::Right, -MAX_POINTS, MAX_POINTS, true),
        ParagraphField::FirstLine => Problem::Range(Label::By, 0.0, MAX_POINTS, true),
        ParagraphField::SpaceBefore => Problem::Range(Label::Before, 0.0, MAX_POINTS, true),
        ParagraphField::SpaceAfter => Problem::Range(Label::After, 0.0, MAX_POINTS, true),
        _ => Problem::Range(Label::LineValue, MIN_MULTIPLE, MAX_MULTIPLE, false),
    }
}

// --- The Font dialog ---

/// What the Font dialog's fields hold: the six check boxes are 0 off, 1 on,
/// 2 differ; the lengths are points, blank where the text differs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FontForm {
    pub superscript: i32,
    pub subscript: i32,
    pub small_caps: i32,
    pub all_caps: i32,
    pub double_strike: i32,
    pub hidden: i32,
    pub spacing: String,
    pub raise: String,
}

fn tri_state(tri: Tri) -> i32 {
    match tri {
        Tri::Off => 0,
        Tri::On => 1,
        Tri::Mixed => 2,
    }
}

impl FontForm {
    pub fn of(format: &CharacterDialog) -> Self {
        Self {
            superscript: tri_state(format.superscript),
            subscript: tri_state(format.subscript),
            small_caps: tri_state(format.small_caps),
            all_caps: tri_state(format.all_caps),
            double_strike: tri_state(format.double_strike),
            hidden: tri_state(format.hidden),
            spacing: text_of(format.spacing),
            raise: text_of(format.raise),
        }
    }

    /// What was changed since `shown`, as the patch the view takes.
    pub fn to_patch(&self, shown: &FontForm) -> Result<CharacterPatch, Problem> {
        if self.superscript == 1 && self.subscript == 1 {
            return Err(Problem::Script);
        }
        let check = |now: i32, was: i32| (now != was && now != 2).then_some(now == 1);
        let length =
            |now: &str, was: &str, label: Label, limit: f32| -> Result<Option<f32>, Problem> {
                if now.trim().is_empty() || same(now, was) {
                    return Ok(None);
                }
                points_in(label, now, -limit, limit).map(Some)
            };
        Ok(CharacterPatch {
            superscript: check(self.superscript, shown.superscript),
            subscript: check(self.subscript, shown.subscript),
            small_caps: check(self.small_caps, shown.small_caps),
            all_caps: check(self.all_caps, shown.all_caps),
            double_strike: check(self.double_strike, shown.double_strike),
            hidden: check(self.hidden, shown.hidden),
            spacing: length(
                &self.spacing,
                &shown.spacing,
                Label::Spacing,
                MAX_CHAR_SPACING,
            )?,
            raise: length(&self.raise, &shown.raise, Label::Raise, MAX_RAISE)?,
        })
    }
}

// --- The Borders and Shading dialog ---

/// The border presets in the order of the dialog's choices.
pub const PRESETS: [BorderPreset; 4] = [
    BorderPreset::All,
    BorderPreset::None,
    BorderPreset::Outside,
    BorderPreset::Inside,
];

/// What the Borders and Shading dialog's fields hold. `preset` is the index
/// in [`PRESETS`], -1 where the cells have none of them (or differ);
/// `shading` is 0 for none, 1 for a colour, -1 where the cells differ.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BordersForm {
    pub preset: i32,
    pub width: String,
    pub color: String,
    pub shading: i32,
    pub shading_color: String,
}

/// What the dialog asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct BordersChange {
    /// The preset, the line width in points and its colour (`None` for the
    /// text colour).
    pub borders: Option<(BorderPreset, f32, Option<[u8; 4]>)>,
    /// The shading: `Some(None)` takes it away.
    pub shading: Option<Option<[u8; 4]>>,
}

impl BordersForm {
    pub fn of(look: &CellLook) -> Self {
        let b = look.borders;
        let preset = [b.all, b.none, b.outside, b.inside]
            .iter()
            .position(|on| *on)
            .map_or(-1, |i| i as i32);
        let (shading, shading_color) = match look.shading {
            None => (-1, String::new()),
            Some(None) => (0, String::new()),
            Some(Some(color)) => (1, hex_text(color)),
        };
        Self {
            preset,
            width: points_text(DEFAULT_BORDER),
            color: String::new(),
            shading,
            shading_color,
        }
    }

    pub fn to_change(&self, shown: &BordersForm) -> Result<BordersChange, Problem> {
        let mut change = BordersChange {
            borders: None,
            shading: None,
        };
        let lines_edited = !same(&self.width, &shown.width) || !same(&self.color, &shown.color);
        if self.preset >= 0 && (self.preset != shown.preset || lines_edited) {
            let width = points_in(Label::Width, &self.width, MIN_BORDER, MAX_BORDER)?;
            let color = if self.color.trim().is_empty() {
                None
            } else {
                Some(parse_hex(&self.color).ok_or(Problem::Color(Label::LineColor))?)
            };
            change.borders = Some((PRESETS[(self.preset as usize).min(3)], width, color));
        }
        // A colour typed where the cells differ chooses "colour".
        let shading = if self.shading < 0 && !self.shading_color.trim().is_empty() {
            1
        } else {
            self.shading
        };
        if shading >= 0
            && (shading != shown.shading || !same(&self.shading_color, &shown.shading_color))
        {
            change.shading = Some(if shading == 0 {
                None
            } else {
                Some(parse_hex(&self.shading_color).ok_or(Problem::Color(Label::ShadingColor))?)
            });
        }
        Ok(change)
    }
}

// --- The Row Height and Column Width dialog ---

/// The row rule choices: 0 auto, 1 at least, 2 exactly, -1 where the rows
/// differ.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SizesForm {
    pub column: String,
    pub rule: i32,
    pub height: String,
}

/// What the dialog asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct SizesChange {
    pub column: Option<f32>,
    pub row: Option<(RowRule, f32)>,
}

impl SizesForm {
    pub fn of(sizes: &CellSizes) -> Self {
        let rule = match sizes.row_rule {
            None => -1,
            Some(RowRule::Auto) => 0,
            Some(RowRule::AtLeast) => 1,
            Some(RowRule::Exactly) => 2,
        };
        Self {
            column: text_of(sizes.column_width),
            rule,
            height: match sizes.row_rule {
                Some(RowRule::Auto) | None => String::new(),
                Some(_) => text_of(sizes.row_height),
            },
        }
    }

    pub fn to_change(&self, shown: &SizesForm) -> Result<SizesChange, Problem> {
        let mut change = SizesChange {
            column: None,
            row: None,
        };
        if !self.column.trim().is_empty() && !same(&self.column, &shown.column) {
            change.column = Some(points_in(
                Label::Column,
                &self.column,
                MIN_COLUMN,
                MAX_POINTS,
            )?);
        }
        let height_edited = !self.height.trim().is_empty() && !same(&self.height, &shown.height);
        // A height typed where the rows differ is "at least".
        let rule = if self.rule < 0 && height_edited {
            1
        } else {
            self.rule
        };
        if rule == 0 && shown.rule != 0 {
            change.row = Some((RowRule::Auto, 0.0));
        } else if rule > 0 && (rule != shown.rule || height_edited) {
            let (kind, min) = if rule == 2 {
                (RowRule::Exactly, 1.0)
            } else {
                (RowRule::AtLeast, 0.0)
            };
            let height = points_in(Label::Height, &self.height, min, MAX_POINTS)?;
            change.row = Some((kind, height));
        }
        Ok(change)
    }
}

// --- The Crop Picture dialog ---

/// The most that may be cut off one side, in percent (the model's limit).
pub const MAX_CROP: f32 = 95.0;

/// A side of a picture the crop dialog has a field for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CropSide {
    Left,
    Top,
    Right,
    Bottom,
}

impl CropSide {
    fn text(self, strings: &Strings) -> &'static str {
        match self {
            CropSide::Left => strings.crop_left,
            CropSide::Top => strings.crop_top,
            CropSide::Right => strings.crop_right,
            CropSide::Bottom => strings.crop_bottom,
        }
    }
}

/// Why a crop is not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CropProblem {
    /// The field is not a number.
    Number(CropSide),
    /// The number is below 0 or above 95.
    Range(CropSide),
    /// Two opposite sides together cut off 95 percent or more.
    Pair(CropSide, CropSide),
    /// The view refused the crop (a picture read from VML).
    Refused,
}

/// The words for a crop problem in the interface language, naming the field
/// or the pair.
pub fn crop_message(strings: &Strings, problem: CropProblem) -> String {
    match problem {
        CropProblem::Number(side) => {
            i18n::fill(strings.crop_err_number, "field", side.text(strings))
        }
        CropProblem::Range(side) => i18n::fill(strings.crop_err_range, "field", side.text(strings)),
        CropProblem::Pair(first, second) => i18n::fill(
            &i18n::fill(strings.crop_err_pair, "first", first.text(strings)),
            "second",
            second.text(strings),
        ),
        CropProblem::Refused => strings.crop_err_refused.to_owned(),
    }
}

/// The Crop Picture dialog's fields: how much is cut off each side, in
/// percent of the picture's width (left, right) or height (top, bottom),
/// with at most one decimal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CropForm {
    pub left: String,
    pub top: String,
    pub right: String,
    pub bottom: String,
}

/// A share (0 to 1) as a field shows it: percent, one decimal, none when it
/// is a whole number.
fn percent_text(share: f32) -> String {
    let tenths = (share * 1000.0).round() as i32;
    if tenths % 10 == 0 {
        (tenths / 10).to_string()
    } else {
        format!("{}.{}", tenths / 10, tenths % 10)
    }
}

/// A percentage typed, in tenths of a percent (rounded to one decimal).
fn tenths_in(side: CropSide, text: &str) -> Result<i32, CropProblem> {
    let value = parse_points(text).ok_or(CropProblem::Number(side))?;
    let tenths = (value * 10.0).round();
    if (0.0..=MAX_CROP * 10.0).contains(&tenths) {
        Ok(tenths as i32)
    } else {
        Err(CropProblem::Range(side))
    }
}

impl CropForm {
    /// The fields for a picture's crop (left, top, right, bottom as shares).
    pub fn of(crop: [f32; 4]) -> Self {
        Self {
            left: percent_text(crop[0]),
            top: percent_text(crop[1]),
            right: percent_text(crop[2]),
            bottom: percent_text(crop[3]),
        }
    }

    /// The crop the fields say, as shares (left, top, right, bottom). An
    /// empty field is 0. The first field in the order left, top, right,
    /// bottom that is wrong is named; then the pairs.
    pub fn to_crop(&self) -> Result<[f32; 4], CropProblem> {
        let field = |side, text: &str| {
            if text.trim().is_empty() {
                Ok(0)
            } else {
                tenths_in(side, text)
            }
        };
        let left = field(CropSide::Left, &self.left)?;
        let top = field(CropSide::Top, &self.top)?;
        let right = field(CropSide::Right, &self.right)?;
        let bottom = field(CropSide::Bottom, &self.bottom)?;
        let limit = (MAX_CROP * 10.0) as i32;
        if left + right >= limit {
            return Err(CropProblem::Pair(CropSide::Left, CropSide::Right));
        }
        if top + bottom >= limit {
            return Err(CropProblem::Pair(CropSide::Top, CropSide::Bottom));
        }
        Ok([left, top, right, bottom].map(|tenths| tenths as f32 / 1000.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Language;
    use aster_surface::doc_view::BorderState;

    #[test]
    fn a_range_message_names_the_unit_in_the_words_of_the_language() {
        for language in Language::ALL {
            let strings = language.strings();
            let points = message(strings, Problem::Range(Label::Before, 0.0, 1584.0, true));
            assert!(
                points.contains(&format!("1584 {}", strings.unit_word)),
                "{points}"
            );
            if strings.unit_word != "pt" {
                assert!(!points.contains("pt"), "{language:?} {points}");
            }
            // A plain number leaves the unit and its space out.
            let plain = message(strings, Problem::Range(Label::LineValue, 0.1, 9.0, false));
            assert!(plain.contains('9') && !plain.contains("{unit}"), "{plain}");
            assert!(!plain.contains("  ") && !plain.contains(" ."), "{plain}");
        }
        assert_eq!(
            message(
                Language::ZhHans.strings(),
                Problem::Range(Label::Before, 0.0, 1584.0, true)
            ),
            "“段前”应在 0 到 1584 磅之间。"
        );
    }

    #[test]
    fn colours_are_six_hex_digits() {
        assert_eq!(hex_text([0x1F, 0x4E, 0x79, 255]), "1F4E79");
        assert_eq!(parse_hex("1f4e79"), Some([0x1F, 0x4E, 0x79, 255]));
        assert_eq!(parse_hex(" #00FF00 "), Some([0, 255, 0, 255]));
        for bad in ["", "12345", "1234567", "GG0000", "+12345", "ééé"] {
            assert_eq!(parse_hex(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_paragraph_form_shows_the_dialog_and_sends_only_changes() {
        let format = ParagraphDialog {
            left_indent: Some(18.0),
            right_indent: Some(0.0),
            first_line: Some(-21.0),
            space_before: Some(6.0),
            space_after: None,
            line: Some(LineRule::Multiple(1.15)),
            keep_with_next: Some(false),
            keep_lines_together: None,
            widow_control: Some(true),
            page_break_before: Some(false),
        };
        let shown = ParaForm::of(&format);
        assert_eq!(shown.left, "18");
        assert_eq!((shown.special, shown.by.as_str()), (SPECIAL_HANGING, "21"));
        assert_eq!(shown.after, "");
        assert_eq!((shown.line, shown.line_value.as_str()), (5, "1.15"));
        assert_eq!(shown.keep_lines, 2);
        // Untouched: nothing.
        assert_eq!(shown.to_patch(&shown), Ok(ParagraphDialog::default()));
        // Typed: only that.
        let mut form = shown.clone();
        form.after = "12".into();
        form.special = SPECIAL_FIRST_LINE;
        form.keep_lines = 1;
        form.widow = 0;
        let patch = form.to_patch(&shown).unwrap();
        assert_eq!(patch.space_after, Some(12.0));
        assert_eq!(patch.first_line, Some(21.0));
        assert_eq!(patch.keep_lines_together, Some(true));
        assert_eq!(patch.widow_control, Some(false));
        assert_eq!(patch.left_indent, None);
        assert_eq!(patch.line, None);
        // A mixed box left alone sends nothing.
        form.keep_lines = 2;
        assert_eq!(form.to_patch(&shown).unwrap().keep_lines_together, None);
        // No special: zero.
        let mut form = shown.clone();
        form.special = SPECIAL_NONE;
        assert_eq!(form.to_patch(&shown).unwrap().first_line, Some(0.0));
    }

    #[test]
    fn the_line_value_after_a_pick_is_empty_for_named_kinds_and_has_a_start_value_otherwise() {
        let shown = |line, value: &str| ParaForm {
            line,
            line_value: value.into(),
            ..Default::default()
        };
        let named = shown(LINE_SINGLE, "");
        for kind in [LINE_SINGLE, LINE_ONE_HALF, LINE_DOUBLE] {
            assert_eq!(
                line_value_after_pick(&named, LINE_MULTIPLE, kind, "1.08"),
                ""
            );
        }
        assert_eq!(
            line_value_after_pick(&named, LINE_SINGLE, LINE_AT_LEAST, ""),
            "12"
        );
        assert_eq!(
            line_value_after_pick(&named, LINE_SINGLE, LINE_EXACTLY, ""),
            "12"
        );
        assert_eq!(
            line_value_after_pick(&named, LINE_SINGLE, LINE_MULTIPLE, ""),
            "1"
        );
        let half = shown(LINE_ONE_HALF, "");
        assert_eq!(
            line_value_after_pick(&half, LINE_ONE_HALF, LINE_MULTIPLE, ""),
            "1.5"
        );
        let mixed = shown(-1, "");
        assert_eq!(line_value_after_pick(&mixed, -1, LINE_MULTIPLE, ""), "1.15");
        // The paragraph's own value, in its own unit; a typed one between
        // kinds of the same unit; never across units.
        let at_least = shown(LINE_AT_LEAST, "14");
        assert_eq!(
            line_value_after_pick(&at_least, LINE_SINGLE, LINE_AT_LEAST, ""),
            "14"
        );
        assert_eq!(
            line_value_after_pick(&at_least, LINE_AT_LEAST, LINE_EXACTLY, "20"),
            "20"
        );
        assert_eq!(
            line_value_after_pick(&at_least, LINE_AT_LEAST, LINE_MULTIPLE, "20"),
            "1.15"
        );
        let multiple = shown(LINE_MULTIPLE, "1.3");
        assert_eq!(
            line_value_after_pick(&multiple, LINE_MULTIPLE, LINE_EXACTLY, "1.3"),
            "12"
        );
    }

    #[test]
    fn the_hints_of_the_cell_and_font_dialogs_name_cells_and_text_not_paragraphs() {
        for language in Language::ALL {
            let s = language.strings();
            for hint in [s.cells_mixed_hint, s.text_mixed_hint] {
                assert!(!hint.is_empty(), "{}", language.tag());
                assert_ne!(hint, s.spacing_mixed_hint, "{}", language.tag());
            }
            assert_ne!(s.cells_mixed_hint, s.text_mixed_hint, "{}", language.tag());
        }
        let zh = Language::ZhHans.strings();
        assert!(zh.cells_mixed_hint.contains("单元格") && !zh.cells_mixed_hint.contains("段落"));
        assert!(zh.text_mixed_hint.contains("文字") && !zh.text_mixed_hint.contains("段落"));
    }

    #[test]
    fn a_bad_paragraph_value_names_its_field() {
        let shown = ParaForm::of(&ParagraphDialog::default());
        let bad = |edit: &dyn Fn(&mut ParaForm)| {
            let mut form = shown.clone();
            edit(&mut form);
            form.to_patch(&shown).unwrap_err()
        };
        assert_eq!(
            bad(&|f| f.left = "abc".into()),
            Problem::Number(Label::Left)
        );
        assert_eq!(
            bad(&|f| f.right = "2000".into()),
            Problem::Range(Label::Right, -MAX_POINTS, MAX_POINTS, true)
        );
        assert_eq!(
            bad(&|f| f.after = "-1".into()),
            Problem::Range(Label::After, 0.0, MAX_POINTS, true)
        );
        assert_eq!(
            bad(&|f| {
                f.special = SPECIAL_FIRST_LINE;
                f.by = String::new();
            }),
            Problem::Number(Label::By)
        );
        assert_eq!(
            bad(&|f| {
                f.line = LINE_MULTIPLE;
                f.line_value = "500".into();
            }),
            Problem::Range(Label::LineValue, MIN_MULTIPLE, MAX_MULTIPLE, false)
        );
        assert_eq!(
            bad(&|f| {
                f.line = LINE_EXACTLY;
                f.line_value = "0.1".into();
            }),
            Problem::Range(Label::LineValue, MIN_EXACT_LINE, MAX_POINTS, true)
        );
    }

    #[test]
    fn a_font_form_sends_only_changes_and_refuses_both_scripts() {
        let shown = FontForm::of(&CharacterDialog {
            superscript: Tri::Off,
            subscript: Tri::Mixed,
            small_caps: Tri::On,
            spacing: Some(1.5),
            raise: None,
            ..CharacterDialog::default()
        });
        assert_eq!(shown.subscript, 2);
        assert_eq!(shown.spacing, "1.5");
        assert_eq!(shown.raise, "");
        assert_eq!(shown.to_patch(&shown), Ok(CharacterPatch::default()));
        let mut form = shown.clone();
        form.superscript = 1;
        form.small_caps = 0;
        form.raise = "3".into();
        let patch = form.to_patch(&shown).unwrap();
        assert_eq!(patch.superscript, Some(true));
        assert_eq!(patch.subscript, None);
        assert_eq!(patch.small_caps, Some(false));
        assert_eq!(patch.raise, Some(3.0));
        assert_eq!(patch.spacing, None);
        form.subscript = 1;
        assert_eq!(form.to_patch(&shown), Err(Problem::Script));
        form.subscript = 2;
        form.spacing = "2000".into();
        assert_eq!(
            form.to_patch(&shown),
            Err(Problem::Range(
                Label::Spacing,
                -MAX_CHAR_SPACING,
                MAX_CHAR_SPACING,
                true
            ))
        );
        form.spacing = "x".into();
        assert_eq!(form.to_patch(&shown), Err(Problem::Number(Label::Spacing)));
    }

    #[test]
    fn a_borders_form_applies_a_preset_with_its_lines_and_a_shading() {
        let look = CellLook {
            shading: None,
            align: None,
            borders: BorderState {
                all: false,
                none: false,
                outside: true,
                inside: false,
            },
        };
        let shown = BordersForm::of(&look);
        assert_eq!((shown.preset, shown.shading), (2, -1));
        assert_eq!(shown.width, "0.5");
        let none = shown.to_change(&shown).unwrap();
        assert_eq!((none.borders, none.shading), (None, None));
        let mut form = shown.clone();
        form.preset = 0;
        form.width = "1.5".into();
        form.color = "#C00000".into();
        form.shading_color = "ffe699".into();
        let change = form.to_change(&shown).unwrap();
        assert_eq!(
            change.borders,
            Some((BorderPreset::All, 1.5, Some([0xC0, 0, 0, 255])))
        );
        // A colour typed over mixed shading chooses a colour.
        assert_eq!(change.shading, Some(Some([0xFF, 0xE6, 0x99, 255])));
        form.shading = 0;
        form.shading_color = String::new();
        assert_eq!(form.to_change(&shown).unwrap().shading, Some(None));
        // Width alone, with a preset in force, applies it again.
        let mut form = shown.clone();
        form.width = "2".into();
        assert_eq!(
            form.to_change(&shown).unwrap().borders,
            Some((BorderPreset::Outside, 2.0, None))
        );
        form.width = "9".into();
        assert_eq!(
            form.to_change(&shown),
            Err(Problem::Range(Label::Width, MIN_BORDER, MAX_BORDER, true))
        );
        form.width = "1".into();
        form.color = "red".into();
        assert_eq!(
            form.to_change(&shown),
            Err(Problem::Color(Label::LineColor))
        );
    }

    #[test]
    fn a_sizes_form_applies_the_fields_that_changed() {
        let shown = SizesForm::of(&CellSizes {
            column_width: Some(72.0),
            row_rule: None,
            row_height: None,
        });
        assert_eq!((shown.column.as_str(), shown.rule), ("72", -1));
        let same = shown.to_change(&shown).unwrap();
        assert_eq!((same.column, same.row), (None, None));
        let mut form = shown.clone();
        form.column = "90".into();
        form.height = "30".into();
        let change = form.to_change(&shown).unwrap();
        assert_eq!(change.column, Some(90.0));
        assert_eq!(change.row, Some((RowRule::AtLeast, 30.0)));
        form.rule = 2;
        assert_eq!(
            form.to_change(&shown).unwrap().row,
            Some((RowRule::Exactly, 30.0))
        );
        form.rule = 0;
        assert_eq!(
            form.to_change(&shown).unwrap().row,
            Some((RowRule::Auto, 0.0))
        );
        form.rule = 1;
        form.height = String::new();
        assert_eq!(form.to_change(&shown), Err(Problem::Number(Label::Height)));
        form.rule = 0;
        form.column = "5".into();
        assert_eq!(
            form.to_change(&shown),
            Err(Problem::Range(Label::Column, MIN_COLUMN, MAX_POINTS, true))
        );
    }

    #[test]
    fn every_problem_has_words_that_name_the_field_in_every_language() {
        for language in Language::ALL {
            let s = language.strings();
            for problem in [
                Problem::Number(Label::Left),
                Problem::Range(Label::Column, MIN_COLUMN, MAX_POINTS, true),
                Problem::Range(Label::LineValue, MIN_MULTIPLE, MAX_MULTIPLE, false),
                Problem::Color(Label::ShadingColor),
            ] {
                let (Problem::Number(label) | Problem::Range(label, ..) | Problem::Color(label)) =
                    problem
                else {
                    continue;
                };
                let text = message(s, problem);
                assert!(text.contains(label.text(s)), "{} {text}", language.tag());
                assert!(!text.contains('{'), "{} {text}", language.tag());
            }
            assert!(!message(s, Problem::Script).is_empty());
        }
    }

    #[test]
    fn a_crop_form_shows_percent_and_reads_it_back() {
        let form = CropForm::of([0.0, 0.125, 0.5, 0.8]);
        assert_eq!(form.left, "0");
        assert_eq!(form.top, "12.5");
        assert_eq!(form.right, "50");
        assert_eq!(form.bottom, "80");
        assert_eq!(form.to_crop(), Ok([0.0, 0.125, 0.5, 0.8]));
        // Empty is 0, a comma is a decimal point, a second decimal is rounded.
        let form = CropForm {
            left: " ".into(),
            top: "7,26".into(),
            right: "10".into(),
            bottom: "".into(),
        };
        assert_eq!(form.to_crop(), Ok([0.0, 0.073, 0.1, 0.0]));
    }

    #[test]
    fn a_bad_crop_value_names_its_field_or_its_pair() {
        let with = |edit: &dyn Fn(&mut CropForm)| {
            let mut form = CropForm::of([0.0; 4]);
            edit(&mut form);
            form.to_crop().unwrap_err()
        };
        assert_eq!(
            with(&|f| f.top = "x".into()),
            CropProblem::Number(CropSide::Top)
        );
        assert_eq!(
            with(&|f| f.bottom = "96".into()),
            CropProblem::Range(CropSide::Bottom)
        );
        assert_eq!(
            with(&|f| f.left = "-1".into()),
            CropProblem::Range(CropSide::Left)
        );
        assert_eq!(
            with(&|f| {
                f.left = "50".into();
                f.right = "45".into();
            }),
            CropProblem::Pair(CropSide::Left, CropSide::Right)
        );
        assert_eq!(
            with(&|f| {
                f.top = "90".into();
                f.bottom = "5".into();
            }),
            CropProblem::Pair(CropSide::Top, CropSide::Bottom)
        );
        let mut form = CropForm::of([0.0; 4]);
        form.left = "94.9".into();
        assert!(form.to_crop().is_ok());
        for language in Language::ALL {
            let strings = language.strings();
            for problem in [
                CropProblem::Number(CropSide::Left),
                CropProblem::Range(CropSide::Top),
                CropProblem::Pair(CropSide::Left, CropSide::Right),
                CropProblem::Refused,
            ] {
                let said = crop_message(strings, problem);
                assert!(!said.is_empty() && !said.contains('{'), "{said}");
            }
        }
    }
}
