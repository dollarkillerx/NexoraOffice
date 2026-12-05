//! The Format Cells dialog of a workbook, as data: what its controls hold,
//! what they do to each other, and the edit they make.
//!
//! The dialog has two pages. Number: a category (General, Number, Currency,
//! Accounting, Date, Time, Percentage, Fraction, Scientific, Text, Custom)
//! with the options that category has, a sample of the active cell's value
//! and, for Custom, the code itself. Alignment: horizontal and vertical
//! alignment, indent, wrap, shrink to fit, merge, rotation and stacked text.
//!
//! Mixed selections: a control shows "no value" (`-1`, an empty field, or the
//! third state of a check box) where the selected cells differ, and a
//! control left as it was opened leaves those cells as they are. Only what
//! was changed is written ([`CellsForm::edit`]).
//!
//! The form is plain data with no window in it, so what it does is tested
//! here; `sheet_cells_ui.rs` puts it on the screen.

use std::sync::Arc;

use aster_sheets::numfmt::{self, Category, Lang, MAX_DECIMALS, Spec};
use aster_sheets::restyle::Patch;
use aster_sheets::style::UNNUMBERED_FORMAT;
use aster_sheets::{CellStyle, Format, HAlign, Spread, VAlign, VSpread};

/// What was typed that the dialog cannot take, one line each in the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormError {
    /// Decimal places: a whole number from 0 to 30.
    Decimals,
    /// Indent: a whole number from 0 to 250.
    Indent,
    /// Rotation: a whole number from −90 to 90.
    Degrees,
    /// A custom format with no code in it.
    Code,
}

/// The most indent levels the dialog takes, as Excel's.
pub const MAX_INDENT: u8 = 250;

/// Whether the merge box asks to merge or to split, and what to do with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeChange {
    Keep,
    Merge,
    Split,
}

/// What the controls hold.
#[derive(Clone, Debug, PartialEq)]
pub struct Fields {
    /// Index into [`Category::ALL`]; `-1` when the cells differ.
    pub category: i32,
    pub decimals: String,
    pub thousands: bool,
    pub negative: i32,
    pub symbol: i32,
    /// The chosen type of a date, time or fraction; `-1` for none.
    pub kind: i32,
    pub code: String,
    /// 0 general, 1 left, 2 centre, 3 right, 4 fill, 5 justify, 6 centre
    /// across selection, 7 distributed; `-1` when the cells differ.
    pub halign: i32,
    /// Empty when the cells differ.
    pub indent: String,
    /// 0 top, 1 centre, 2 bottom, 3 justify, 4 distributed; `-1` differs.
    pub valign: i32,
    /// 0 off, 1 on, 2 the cells differ.
    pub wrap: i32,
    pub shrink: i32,
    pub merge: i32,
    /// Empty when the cells differ.
    pub degrees: String,
    pub stacked: i32,
}

/// The value the sample is drawn from.
#[derive(Clone, Debug, PartialEq)]
pub enum Sample {
    None,
    Number(f64),
    Text(String),
}

/// The Format Cells dialog.
#[derive(Clone, Debug)]
pub struct CellsForm {
    pub lang: Lang,
    /// 0 Number, 1 Alignment.
    pub page: i32,
    pub fields: Fields,
    initial: Fields,
    /// The active cell's value, for the sample.
    sample: Sample,
    date1904: bool,
    /// The codes the workbook's cells use, for the Custom list.
    workbook_codes: Vec<String>,
    /// The merged area is the selection (so the box can split it).
    merge_possible: bool,
}

impl Fields {
    fn blank() -> Self {
        Self {
            category: -1,
            decimals: String::new(),
            thousands: false,
            negative: 0,
            symbol: 0,
            kind: -1,
            code: String::new(),
            halign: -1,
            indent: String::new(),
            valign: -1,
            wrap: 2,
            shrink: 2,
            merge: 2,
            degrees: String::new(),
            stacked: 2,
        }
    }

    /// The number part, from a spec.
    fn set_spec(&mut self, spec: &Spec, lang: Lang) {
        self.category = spec.category.index() as i32;
        self.decimals = spec.decimals.to_string();
        self.thousands = spec.thousands;
        self.negative = spec.negative as i32;
        self.symbol = spec.symbol as i32;
        let list = numfmt::type_list(spec, lang);
        self.kind = if spec.category.has_types() {
            list.iter()
                .position(|c| numfmt::same_code(c, &spec.code))
                .map_or(-1, |i| i as i32)
        } else {
            -1
        };
        self.code = spec.code.clone();
    }

    /// The number part, as a spec; what is typed wrongly is an error.
    fn spec(&self) -> Result<Spec, FormError> {
        let category = usize::try_from(self.category)
            .ok()
            .and_then(|i| Category::ALL.get(i).copied())
            .unwrap_or(Category::General);
        let mut spec = Spec::new(category);
        if category.has_decimals() {
            spec.decimals = parse_decimals(&self.decimals)?;
        }
        spec.thousands = self.thousands && category.has_thousands();
        spec.negative = usize::try_from(self.negative)
            .unwrap_or(0)
            .min(category.negative_styles().saturating_sub(1));
        if category.has_symbols() {
            spec.symbol = usize::try_from(self.symbol).unwrap_or(0);
        }
        spec.code = self.code.clone();
        spec.kind = usize::try_from(self.kind).unwrap_or(0);
        Ok(spec)
    }
}

fn parse_decimals(text: &str) -> Result<u8, FormError> {
    text.trim()
        .parse::<u8>()
        .ok()
        .filter(|n| *n <= MAX_DECIMALS)
        .ok_or(FormError::Decimals)
}

/// The two ways a letter's alignment is held by the model: the side it
/// falls back to and how it spreads.
fn halign_of(style: &CellStyle) -> i32 {
    match style.spread {
        Spread::Fill => 4,
        Spread::Justify => 5,
        Spread::CenterContinuous => 6,
        Spread::Distributed => 7,
        Spread::None => match style.align {
            None => 0,
            Some(HAlign::Left) => 1,
            Some(HAlign::Center) => 2,
            Some(HAlign::Right) => 3,
        },
    }
}

fn halign_parts(index: i32) -> (Option<HAlign>, Spread) {
    match index {
        1 => (Some(HAlign::Left), Spread::None),
        2 => (Some(HAlign::Center), Spread::None),
        3 => (Some(HAlign::Right), Spread::None),
        4 => (Some(HAlign::Left), Spread::Fill),
        5 => (Some(HAlign::Left), Spread::Justify),
        6 => (Some(HAlign::Center), Spread::CenterContinuous),
        7 => (Some(HAlign::Center), Spread::Distributed),
        _ => (None, Spread::None),
    }
}

fn valign_of(style: &CellStyle) -> i32 {
    match style.vspread {
        VSpread::Justify => 3,
        VSpread::Distributed => 4,
        VSpread::None => match style.valign {
            VAlign::Top => 0,
            VAlign::Center => 1,
            VAlign::Bottom => 2,
        },
    }
}

fn valign_parts(index: i32) -> (VAlign, VSpread) {
    match index {
        0 => (VAlign::Top, VSpread::None),
        1 => (VAlign::Center, VSpread::None),
        3 => (VAlign::Top, VSpread::Justify),
        4 => (VAlign::Center, VSpread::Distributed),
        _ => (VAlign::Bottom, VSpread::None),
    }
}

/// `Some(value)` when every item gives the same one.
fn common<T: PartialEq>(items: impl IntoIterator<Item = T>) -> Option<T> {
    let mut items = items.into_iter();
    let first = items.next()?;
    items.all(|item| item == first).then_some(first)
}

/// How the selection stands towards merging: 1 when it is one merged area,
/// 0 when no merged area touches it, 2 otherwise.
pub fn merge_state(selection_is_merged: bool, touches_merge: bool) -> i32 {
    if selection_is_merged {
        1
    } else if touches_merge {
        2
    } else {
        0
    }
}

/// What the dialog is opened with.
pub struct Opening<'a> {
    pub lang: Lang,
    /// The distinct styles of the selected cells, the active cell's first.
    pub styles: &'a [CellStyle],
    pub sample: Sample,
    pub date1904: bool,
    pub workbook_codes: Vec<String>,
    /// 0, 1 or 2 as [`merge_state`].
    pub merge: i32,
    /// More than one cell is selected, so they can be merged.
    pub merge_possible: bool,
}

impl CellsForm {
    pub fn open(opening: Opening<'_>) -> Self {
        let Opening {
            lang,
            styles,
            sample,
            date1904,
            workbook_codes,
            merge,
            merge_possible,
        } = opening;
        let mut fields = Fields::blank();
        // The number format: when every cell has the same code, its
        // category and options; else nothing is chosen.
        let codes: Vec<String> = styles
            .iter()
            .map(|s| numfmt::normalize(s.format.code()))
            .collect();
        if common(codes.iter()).is_some()
            && let Some(first) = styles.first()
        {
            fields.set_spec(&numfmt::analyze(first.format.code(), lang), lang);
        }
        if let Some(i) = common(styles.iter().map(halign_of)) {
            fields.halign = i;
        }
        if let Some(i) = common(styles.iter().map(valign_of)) {
            fields.valign = i;
        }
        if let Some(n) = common(styles.iter().map(|s| s.indent)) {
            fields.indent = n.to_string();
        }
        let tri = |value: Option<bool>| value.map_or(2, i32::from);
        fields.wrap = tri(common(styles.iter().map(|s| s.wrap)));
        fields.shrink = tri(common(styles.iter().map(|s| s.shrink)));
        fields.stacked = tri(common(styles.iter().map(|s| s.stacked)));
        if let Some(n) = common(styles.iter().map(|s| s.rotation)) {
            fields.degrees = n.to_string();
        }
        fields.merge = merge;
        Self {
            lang,
            page: 0,
            initial: fields.clone(),
            fields,
            sample,
            date1904,
            workbook_codes,
            merge_possible,
        }
    }

    /// Whether the merge box may merge (more than one cell, no whole lines).
    pub fn can_merge(&self) -> bool {
        self.merge_possible
    }

    pub fn category(&self) -> Option<Category> {
        usize::try_from(self.fields.category)
            .ok()
            .and_then(|i| Category::ALL.get(i).copied())
    }

    /// Choose a category. A category brings its first type and usual
    /// options; Custom keeps the code the dialog showed.
    pub fn set_category(&mut self, index: i32) {
        let Some(category) = usize::try_from(index)
            .ok()
            .and_then(|i| Category::ALL.get(i).copied())
        else {
            return;
        };
        let before = self.code();
        let mut spec = Spec::new(category);
        match category {
            Category::Custom => {
                if let Some(code) = before {
                    spec.code = code;
                }
            }
            c if c.has_types() => {
                if let Some(first) = numfmt::types(c, self.lang).first() {
                    spec.code = (*first).to_owned();
                }
            }
            _ => {}
        }
        self.fields.set_spec(&spec, self.lang);
    }

    /// Choose a type of the date, time or fraction list, or of the custom
    /// list (which puts the code in the field).
    pub fn set_kind(&mut self, index: i32) {
        let Some(category) = self.category() else {
            return;
        };
        let spec = self.spec_lenient();
        let list = self.type_codes(&spec);
        let Some(code) = usize::try_from(index).ok().and_then(|i| list.get(i)) else {
            return;
        };
        self.fields.kind = index;
        self.fields.code = code.clone();
        if category == Category::Custom {
            self.fields.kind = -1;
        }
    }

    /// Something was typed into the code field: the custom list follows.
    pub fn code_typed(&mut self) {
        if self.category() == Some(Category::Custom) {
            let spec = self.spec_lenient();
            let list = self.type_codes(&spec);
            self.fields.kind = list
                .iter()
                .position(|c| c == &self.fields.code)
                .map_or(-1, |i| i as i32);
        }
    }

    /// The spec as far as it is valid, for lists and the sample.
    fn spec_lenient(&self) -> Spec {
        let mut fields = self.fields.clone();
        if parse_decimals(&fields.decimals).is_err() {
            fields.decimals = Spec::new(self.category().unwrap_or(Category::General))
                .decimals
                .to_string();
        }
        fields
            .spec()
            .unwrap_or_else(|_| Spec::new(Category::General))
    }

    /// The code the number controls make now.
    pub fn code(&self) -> Option<String> {
        self.category()?;
        self.fields
            .spec()
            .ok()
            .map(|spec| numfmt::build(&spec, self.lang))
    }

    /// The codes of the list under the category: types of a date, time or
    /// fraction; for Custom, the workbook's codes and Excel's own.
    pub fn type_codes(&self, spec: &Spec) -> Vec<String> {
        if spec.category == Category::Custom {
            let mut list: Vec<String> = Vec::new();
            let mut add = |code: String| {
                if !code.is_empty() && !list.iter().any(|c| numfmt::same_code(c, &code)) {
                    list.push(code);
                }
            };
            for code in &self.workbook_codes {
                add(code.clone());
            }
            for id in [
                0, 1, 2, 3, 4, 9, 10, 11, 12, 13, 15, 16, 17, 18, 19, 20, 21, 37, 38, 39, 40, 45,
                46, 47, 48, 49,
            ] {
                add(Format::builtin(id).code().to_owned());
            }
            for code in numfmt::types(Category::Date, self.lang)
                .into_iter()
                .chain(numfmt::types(Category::Time, self.lang))
            {
                add(code.to_owned());
            }
            return list;
        }
        numfmt::type_list(spec, self.lang)
    }

    /// What the list under the category shows: samples of the types for a
    /// date, time or fraction, the codes for a custom format.
    pub fn type_rows(&self) -> Vec<String> {
        let spec = self.spec_lenient();
        let codes = self.type_codes(&spec);
        match spec.category {
            Category::Custom => codes,
            category if category.has_types() => numfmt::type_samples(category, &codes),
            _ => Vec::new(),
        }
    }

    /// The negative number styles of the category, as they look on −1234.1.
    pub fn negative_rows(&self) -> Vec<(String, bool)> {
        let spec = self.spec_lenient();
        let count = spec.category.negative_styles();
        (0..count)
            .map(|negative| {
                let code = numfmt::build(
                    &Spec {
                        negative,
                        ..spec.clone()
                    },
                    self.lang,
                );
                let format = Format::parse(&code);
                (
                    format.number(-1234.1, self.date1904),
                    format.color(-1234.1).is_some(),
                )
            })
            .collect()
    }

    /// The symbols of the list, "none" first.
    pub fn symbol_rows(&self) -> Vec<String> {
        numfmt::symbols(self.lang)
            .into_iter()
            .map(|s| s.label.to_owned())
            .collect()
    }

    /// The active cell's value in the format being made.
    pub fn sample(&self) -> String {
        let Some(code) = self.code() else {
            return String::new();
        };
        let format = Format::parse(&code);
        match &self.sample {
            Sample::None => String::new(),
            Sample::Number(n) => format.number(*n, self.date1904),
            Sample::Text(text) => format.text(text),
        }
    }

    /// Whether the number controls differ from how the dialog opened.
    fn number_changed(&self) -> bool {
        let (a, b) = (&self.fields, &self.initial);
        (
            a.category,
            &a.decimals,
            a.thousands,
            a.negative,
            a.symbol,
            a.kind,
            &a.code,
        ) != (
            b.category,
            &b.decimals,
            b.thousands,
            b.negative,
            b.symbol,
            b.kind,
            &b.code,
        )
    }

    /// The edit the controls make: what changed since the dialog opened, and
    /// what to do about merging. An error says which field is wrong.
    pub fn edit(&self) -> Result<(Patch, MergeChange), FormError> {
        let (now, was) = (&self.fields, &self.initial);
        let mut patch = Patch::default();
        if self.number_changed() && self.category().is_some() {
            if now.category == Category::Custom.index() as i32 && now.code.trim().is_empty() {
                return Err(FormError::Code);
            }
            let spec = now.spec()?;
            let code = numfmt::build(&spec, self.lang);
            let id = numfmt::builtin_id(&code).unwrap_or(UNNUMBERED_FORMAT);
            patch.format = Some((id, Arc::new(Format::parse(&code))));
        }
        if now.halign != was.halign && now.halign >= 0 {
            let (align, spread) = halign_parts(now.halign);
            patch.align = Some(align);
            patch.spread = Some(spread);
        }
        if now.valign != was.valign && now.valign >= 0 {
            let (valign, vspread) = valign_parts(now.valign);
            patch.valign = Some(valign);
            patch.vspread = Some(vspread);
        }
        if now.indent != was.indent && !now.indent.trim().is_empty() {
            let n = now
                .indent
                .trim()
                .parse::<u8>()
                .ok()
                .filter(|n| *n <= MAX_INDENT)
                .ok_or(FormError::Indent)?;
            patch.indent = Some(n);
        }
        let on = |value: i32| value == 1;
        if now.wrap != was.wrap && now.wrap != 2 {
            patch.wrap = Some(on(now.wrap));
        }
        if now.shrink != was.shrink && now.shrink != 2 {
            patch.shrink = Some(on(now.shrink));
        }
        if now.degrees != was.degrees || now.stacked != was.stacked {
            if now.stacked == 1 {
                if now.stacked != was.stacked {
                    patch.rotation = Some((0, true));
                }
            } else if !now.degrees.trim().is_empty() {
                let n = now
                    .degrees
                    .trim()
                    .parse::<i16>()
                    .ok()
                    .filter(|n| (-90..=90).contains(n))
                    .ok_or(FormError::Degrees)?;
                patch.rotation = Some((n, false));
            } else if now.stacked == 0 && was.stacked != 0 {
                patch.rotation = Some((0, false));
            }
        }
        let merge = match (was.merge, now.merge) {
            (a, b) if a == b => MergeChange::Keep,
            (_, 1) if self.merge_possible => MergeChange::Merge,
            (1, 0) => MergeChange::Split,
            _ => MergeChange::Keep,
        };
        Ok((patch, merge))
    }

    /// Whether the dialog changes anything now.
    pub fn changes_nothing(&self) -> bool {
        matches!(self.edit(), Ok((patch, MergeChange::Keep)) if patch.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style(code: &str) -> CellStyle {
        CellStyle {
            format: Arc::new(Format::parse(code)),
            ..CellStyle::default()
        }
    }

    fn open(styles: &[CellStyle]) -> CellsForm {
        CellsForm::open(Opening {
            lang: Lang::En,
            styles,
            sample: Sample::Number(1234.5),
            date1904: false,
            workbook_codes: vec!["0.0%".to_owned()],
            merge: 0,
            merge_possible: true,
        })
    }

    #[test]
    fn it_opens_on_the_category_of_the_active_cells_code() {
        for (code, category) in [
            ("General", Category::General),
            ("0.00", Category::Number),
            ("#,##0.00", Category::Number),
            ("0.00%", Category::Percent),
            ("@", Category::Text),
            ("0.00E+00", Category::Scientific),
            ("# ?/?", Category::Fraction),
            ("yyyy/m/d", Category::Date),
            ("h:mm:ss", Category::Time),
            ("0.000_;[Red]-0.0#", Category::Custom),
        ] {
            let form = open(&[style(code)]);
            assert_eq!(form.category(), Some(category), "{code}");
        }
    }

    #[test]
    fn an_untouched_dialog_changes_nothing() {
        let mut form = open(&[style("0.00")]);
        assert!(form.changes_nothing());
        // Cells that differ in format stay as they are until something on
        // the page is touched.
        form = open(&[style("0.00"), style("0%")]);
        assert_eq!(form.fields.category, -1);
        assert_eq!(form.code(), None);
        assert!(form.changes_nothing());
        form.set_category(Category::Percent.index() as i32);
        let (patch, _) = form.edit().unwrap();
        let (_, format) = patch.format.unwrap();
        assert_eq!(format.code(), "0.00%");
    }

    #[test]
    fn a_category_gives_its_code_and_a_sample_of_the_value() {
        let mut form = open(&[style("General")]);
        form.set_category(Category::Number.index() as i32);
        form.fields.thousands = true;
        assert_eq!(form.code().as_deref(), Some("#,##0.00"));
        assert_eq!(form.sample(), "1,234.50");
        form.fields.decimals = "0".into();
        assert_eq!(form.sample(), "1,235");
        form.set_category(Category::Currency.index() as i32);
        assert_eq!(form.sample(), "$1,234.50");
        form.set_category(Category::Date.index() as i32);
        assert!(form.sample().contains("1903"), "{}", form.sample());
        form.set_category(Category::Percent.index() as i32);
        assert_eq!(form.sample(), "123450.00%");
        form.set_category(Category::Custom.index() as i32);
        // Custom keeps the code that was showing.
        assert_eq!(form.fields.code, "0.00%");
    }

    #[test]
    fn decimals_outside_zero_to_thirty_are_an_error() {
        let mut form = open(&[style("0.00")]);
        for bad in ["31", "-1", "x", "", "1.5"] {
            form.fields.decimals = bad.into();
            assert_eq!(form.edit().unwrap_err(), FormError::Decimals, "{bad}");
        }
        form.fields.decimals = "30".into();
        assert!(form.edit().is_ok());
        form.fields.decimals = "0".into();
        let (patch, _) = form.edit().unwrap();
        assert_eq!(patch.format.unwrap().0, 1);
    }

    #[test]
    fn a_custom_format_needs_a_code_and_a_new_one_gets_no_id() {
        let mut form = open(&[style("General")]);
        form.set_category(Category::Custom.index() as i32);
        form.fields.code = "  ".into();
        assert_eq!(form.edit().unwrap_err(), FormError::Code);
        form.fields.code = "0.0 \"kg\"".into();
        let (patch, _) = form.edit().unwrap();
        let (id, format) = patch.format.unwrap();
        assert_eq!(id, UNNUMBERED_FORMAT);
        assert_eq!(format.code(), "0.0 \"kg\"");
    }

    #[test]
    fn the_alignment_page_writes_only_what_changed() {
        let styles = [
            CellStyle {
                wrap: true,
                ..CellStyle::default()
            },
            CellStyle::default(),
        ];
        let mut form = open(&styles);
        assert_eq!((form.fields.wrap, form.fields.shrink), (2, 0));
        assert_eq!(form.fields.indent, "0");
        form.fields.halign = 6;
        form.fields.valign = 3;
        form.fields.indent = "2".into();
        form.fields.shrink = 1;
        form.fields.degrees = "45".into();
        let (patch, merge) = form.edit().unwrap();
        assert_eq!(patch.align, Some(Some(HAlign::Center)));
        assert_eq!(patch.spread, Some(Spread::CenterContinuous));
        assert_eq!(patch.valign, Some(VAlign::Top));
        assert_eq!(patch.vspread, Some(VSpread::Justify));
        assert_eq!(patch.indent, Some(2));
        assert_eq!(patch.shrink, Some(true));
        assert_eq!(patch.wrap, None, "the mixed box was not touched");
        assert_eq!(patch.rotation, Some((45, false)));
        assert_eq!(merge, MergeChange::Keep);
        form.fields.degrees = "91".into();
        assert_eq!(form.edit().unwrap_err(), FormError::Degrees);
        form.fields.degrees = "45".into();
        form.fields.indent = "251".into();
        assert_eq!(form.edit().unwrap_err(), FormError::Indent);
        form.fields.indent = "2".into();
        form.fields.stacked = 1;
        let (patch, _) = form.edit().unwrap();
        assert_eq!(patch.rotation, Some((0, true)));
    }

    #[test]
    fn every_horizontal_and_vertical_choice_reads_back() {
        for i in 0..8 {
            let (align, spread) = halign_parts(i);
            let style = CellStyle {
                align,
                spread,
                ..CellStyle::default()
            };
            assert_eq!(halign_of(&style), i);
        }
        for i in 0..5 {
            let (valign, vspread) = valign_parts(i);
            let style = CellStyle {
                valign,
                vspread,
                ..CellStyle::default()
            };
            assert_eq!(valign_of(&style), i);
        }
    }

    #[test]
    fn the_merge_box_merges_or_splits() {
        let mut form = open(&[style("General")]);
        form.fields.merge = 1;
        assert_eq!(form.edit().unwrap().1, MergeChange::Merge);
        let form = CellsForm::open(Opening {
            lang: Lang::En,
            styles: &[style("General")],
            sample: Sample::None,
            date1904: false,
            workbook_codes: Vec::new(),
            merge: 1,
            merge_possible: true,
        });
        let mut split = form.clone();
        split.fields.merge = 0;
        assert_eq!(split.edit().unwrap().1, MergeChange::Split);
        assert_eq!(form.edit().unwrap().1, MergeChange::Keep);
    }

    #[test]
    fn the_lists_show_samples_codes_and_negative_looks() {
        let mut form = open(&[style("General")]);
        form.set_category(Category::Date.index() as i32);
        let rows = form.type_rows();
        assert!(rows.len() >= 8, "{rows:?}");
        form.set_kind(1);
        assert_eq!(form.fields.kind, 1);
        assert!(!form.fields.code.is_empty());
        form.set_category(Category::Custom.index() as i32);
        let rows = form.type_rows();
        assert_eq!(rows[0], "0.0%", "the workbook's own codes first: {rows:?}");
        form.set_category(Category::Number.index() as i32);
        let negatives = form.negative_rows();
        assert_eq!(negatives.len(), 4);
        assert_eq!(negatives[0], ("-1234.10".to_owned(), false));
        assert!(negatives[1].1, "the second is red");
        assert_eq!(negatives[2].0, "(1234.10)");
    }
}
