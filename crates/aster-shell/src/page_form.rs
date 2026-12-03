//! The fields of the Page Setup and Paragraph Spacing dialogs of a Word
//! document: lengths shown and typed in centimetres (up to two decimals,
//! with a dot or a comma, in every language; twips inside), the paper sizes
//! the dialog offers, and the way a typed form becomes a page setup or says
//! which field is wrong.

use aster_surface::doc_view::{
    MAX_COLUMNS, MAX_PAPER, MIN_PAPER, MIN_TEXT, MarginSide, Orientation, PageSetup, PageSetupError,
};
use aster_writer::Twips;

use crate::i18n::{self, Strings};

/// Twips in a centimetre.
const TWIPS_PER_CM: f64 = 566.929_133_858;

/// The paper sizes of the dialog, held upright: name, width, height (twips).
/// The last entry of the dialog's list, one past these, is "custom".
pub const PAPERS: [(&str, Twips, Twips); 5] = [
    ("A4", 11_906, 16_838),
    ("A5", 8_391, 11_906),
    ("B5 (JIS)", 10_319, 14_572),
    ("Letter", 12_240, 15_840),
    ("Legal", 12_240, 20_160),
];

/// The index of "custom" in the dialog's list of papers.
pub const CUSTOM_PAPER: usize = PAPERS.len();

/// How far (twips) a size may be from a paper's and still be that paper:
/// what a centimetre with two decimals can say.
const PAPER_SLACK: Twips = 6;

/// Which entry of the paper list a page of `width` by `height` is, whatever
/// way up; [`CUSTOM_PAPER`] when none.
pub fn paper_of(width: Twips, height: Twips) -> usize {
    let (short, long) = (width.min(height), width.max(height));
    PAPERS
        .iter()
        .position(|(_, w, h)| (w - short).abs() <= PAPER_SLACK && (h - long).abs() <= PAPER_SLACK)
        .unwrap_or(CUSTOM_PAPER)
}

/// Twips as the dialog shows them: centimetres, up to two decimals, without
/// trailing zeros (`2.54`, `21`, `29.7`).
pub fn cm_text(twips: Twips) -> String {
    let cm = (f64::from(twips) / TWIPS_PER_CM * 100.0).round() / 100.0;
    let text = format!("{cm:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    // A tiny negative rounds to "-0".
    if text == "-0" || text.is_empty() {
        "0".to_owned()
    } else {
        text.to_owned()
    }
}

/// A length typed in centimetres, as twips. A dot or a comma may separate
/// the decimals. `None` when it is not a number (or is absurdly large).
pub fn parse_cm(text: &str) -> Option<Twips> {
    let text = text.trim().replace(',', ".");
    if text.is_empty()
        || !text
            .chars()
            .all(|c| c.is_ascii_digit() || "+-.".contains(c))
    {
        return None;
    }
    let cm: f64 = text.parse().ok()?;
    if !cm.is_finite() || cm.abs() > 10_000.0 {
        return None;
    }
    Some((cm * TWIPS_PER_CM).round() as Twips)
}

/// A number of points as the dialog shows it (`6`, `12.5`).
pub fn points_text(points: f32) -> String {
    let text = format!("{:.2}", (points * 100.0).round() / 100.0);
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// A number of points typed, a dot or a comma for the decimals.
pub fn parse_points(text: &str) -> Option<f32> {
    let text = text.trim().replace(',', ".");
    if text.is_empty()
        || !text
            .chars()
            .all(|c| c.is_ascii_digit() || "+-.".contains(c))
    {
        return None;
    }
    text.parse::<f32>().ok().filter(|p| p.is_finite())
}

/// What a field of the Page Setup dialog is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Width,
    Height,
    Top,
    Bottom,
    Left,
    Right,
    Header,
    Footer,
    Gutter,
    Columns,
    Space,
}

/// Why the dialog's form is not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormError {
    /// A field is not a number.
    Number(Field),
    /// The page setup is out of limits.
    Setup(PageSetupError),
}

/// The texts of the Page Setup dialog's fields.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageForm {
    pub width: String,
    pub height: String,
    pub top: String,
    pub bottom: String,
    pub left: String,
    pub right: String,
    pub header: String,
    pub footer: String,
    pub gutter: String,
    pub columns: String,
    pub space: String,
    pub separator: bool,
    /// Mirror margins (left and right become inside and outside) and a
    /// gutter at the top: settings of the whole document.
    pub mirror: bool,
    pub gutter_at_top: bool,
}

impl PageForm {
    /// The fields as a setup has them.
    pub fn of(setup: &PageSetup) -> Self {
        let m = &setup.margins;
        Self {
            width: cm_text(setup.width),
            height: cm_text(setup.height),
            top: cm_text(m.top),
            bottom: cm_text(m.bottom),
            left: cm_text(m.left),
            right: cm_text(m.right),
            header: cm_text(m.header),
            footer: cm_text(m.footer),
            gutter: cm_text(m.gutter),
            columns: setup.columns.count.to_string(),
            space: cm_text(setup.columns.space),
            separator: setup.columns.separator,
            mirror: setup.mirror,
            gutter_at_top: setup.gutter_at_top,
        }
    }

    /// The setup the form says, the one `base` was shown from changed where
    /// the form differs from what was shown of it: a field that still reads
    /// as `base` did keeps `base`'s exact twips (centimetres with two
    /// decimals cannot say every length).
    pub fn to_setup(&self, base: &PageSetup) -> Result<PageSetup, FormError> {
        let shown = Self::of(base);
        let length =
            |field: Field, text: &str, was: &str, keep: Twips| -> Result<Twips, FormError> {
                if text.trim() == was {
                    Ok(keep)
                } else {
                    parse_cm(text).ok_or(FormError::Number(field))
                }
            };
        let mut setup = *base;
        setup.width = length(Field::Width, &self.width, &shown.width, base.width)?;
        setup.height = length(Field::Height, &self.height, &shown.height, base.height)?;
        let m = &mut setup.margins;
        m.top = length(Field::Top, &self.top, &shown.top, base.margins.top)?;
        m.bottom = length(
            Field::Bottom,
            &self.bottom,
            &shown.bottom,
            base.margins.bottom,
        )?;
        m.left = length(Field::Left, &self.left, &shown.left, base.margins.left)?;
        m.right = length(Field::Right, &self.right, &shown.right, base.margins.right)?;
        m.header = length(
            Field::Header,
            &self.header,
            &shown.header,
            base.margins.header,
        )?;
        m.footer = length(
            Field::Footer,
            &self.footer,
            &shown.footer,
            base.margins.footer,
        )?;
        m.gutter = length(
            Field::Gutter,
            &self.gutter,
            &shown.gutter,
            base.margins.gutter,
        )?;
        let count = self
            .columns
            .trim()
            .parse::<u32>()
            .map_err(|_| FormError::Number(Field::Columns))?;
        let space = length(Field::Space, &self.space, &shown.space, base.columns.space)?;
        let changed = count != base.columns.count || space != base.columns.space;
        setup.columns.count = count;
        setup.columns.space = space;
        setup.columns.separator = self.separator;
        // Columns of widths of their own stay as they are unless the count
        // or the space was changed.
        setup.columns.equal = base.columns.equal || changed;
        setup.mirror = self.mirror;
        setup.gutter_at_top = self.gutter_at_top;
        Ok(setup)
    }
}

/// The page turned the way `landscape` says: the form's paper sides swapped
/// and, when the form reads as a whole, the margins turned as Word does
/// (see [`PageSetup::with_orientation`]).
pub fn turned(form: &PageForm, base: &PageSetup, landscape: bool) -> PageForm {
    let want = if landscape {
        Orientation::Landscape
    } else {
        Orientation::Portrait
    };
    if let Ok(setup) = form.to_setup(base) {
        let turned = setup.with_orientation(want);
        let mut next = PageForm::of(&turned);
        next.columns = form.columns.clone();
        next.space = form.space.clone();
        next.separator = form.separator;
        next.mirror = form.mirror;
        next.gutter_at_top = form.gutter_at_top;
        return next;
    }
    // Something typed is not a number: only the paper's sides turn.
    let (width, height) = (parse_cm(&form.width), parse_cm(&form.height));
    let mut next = form.clone();
    if let (Some(w), Some(h)) = (width, height) {
        let (short, long) = (w.min(h), w.max(h));
        let (w, h) = if landscape {
            (long, short)
        } else {
            (short, long)
        };
        next.width = cm_text(w);
        next.height = cm_text(h);
    }
    next
}

/// The paper `index` of the list (not "custom") in the form's direction:
/// its sides, as the form has them.
pub fn with_paper(form: &PageForm, index: usize, landscape: bool) -> Option<PageForm> {
    let (_, short, long) = *PAPERS.get(index)?;
    let (width, height) = if landscape {
        (long, short)
    } else {
        (short, long)
    };
    Some(PageForm {
        width: cm_text(width),
        height: cm_text(height),
        ..form.clone()
    })
}

/// Whether the form's paper reads as landscape: wider than high.
pub fn is_landscape(form: &PageForm) -> bool {
    matches!(
        (parse_cm(&form.width), parse_cm(&form.height)),
        (Some(w), Some(h)) if w > h
    )
}

/// The words for a refusal, in the interface language, naming the field.
pub fn message(strings: &Strings, error: FormError) -> String {
    message_for(strings, error, None)
}

/// As [`message`] for a form with mirror margins on or off: with them on, the
/// left and right margins are named as the dialog labels them, inside and
/// outside.
pub fn message_mirrored(strings: &Strings, error: FormError, mirror: bool) -> String {
    message_with(strings, error, None, mirror)
}

/// As [`message`]; with the setup that was refused, a header or footer
/// distance that is too large names the real upper limit for that page (the
/// page height less the least body less the other distance), not the
/// largest paper.
pub fn message_for(strings: &Strings, error: FormError, setup: Option<&PageSetup>) -> String {
    message_with(strings, error, setup, setup.is_some_and(|s| s.mirror))
}

fn message_with(
    strings: &Strings,
    error: FormError,
    setup: Option<&PageSetup>,
    mirror: bool,
) -> String {
    let unit = strings.page_unit;
    let label = |field: Field| match field {
        Field::Width => strings.page_width,
        Field::Height => strings.page_height,
        Field::Top => strings.page_margin_top,
        Field::Bottom => strings.page_margin_bottom,
        Field::Left if mirror => strings.page_inside,
        Field::Right if mirror => strings.page_outside,
        Field::Left => strings.page_margin_left,
        Field::Right => strings.page_margin_right,
        Field::Header => strings.page_margin_header,
        Field::Footer => strings.page_margin_footer,
        Field::Gutter => strings.page_margin_gutter,
        Field::Columns => strings.page_columns,
        Field::Space => strings.page_column_space,
    };
    let range = |field: Field, min: Twips, max: Twips| {
        i18n::fill(
            &i18n::fill(
                &i18n::fill(
                    &i18n::fill(strings.page_err_range, "field", label(field)),
                    "min",
                    &cm_text(min),
                ),
                "max",
                &cm_text(max),
            ),
            "unit",
            unit,
        )
    };
    let text_area =
        |text: &str| i18n::fill(&i18n::fill(text, "min", &cm_text(MIN_TEXT)), "unit", unit);
    match error {
        FormError::Number(field) => i18n::fill(strings.page_err_number, "field", label(field)),
        FormError::Setup(error) => match error {
            PageSetupError::Paper { width } => {
                let field = if width { Field::Width } else { Field::Height };
                range(field, MIN_PAPER, MAX_PAPER)
            }
            PageSetupError::Margin(side) => {
                let field = match side {
                    MarginSide::Top => Field::Top,
                    MarginSide::Bottom => Field::Bottom,
                    MarginSide::Left => Field::Left,
                    MarginSide::Header => Field::Header,
                    MarginSide::Footer => Field::Footer,
                    MarginSide::Gutter => Field::Gutter,
                    _ => Field::Right,
                };
                let max = match (side, setup) {
                    (MarginSide::Header | MarginSide::Footer, Some(setup)) => {
                        aster_surface::doc_view::margin_limit(setup, side)
                    }
                    _ => MAX_PAPER,
                };
                range(field, 0, max)
            }
            PageSetupError::TextArea { width: true } => text_area(strings.page_err_text_width),
            PageSetupError::TextArea { width: false } => text_area(strings.page_err_text_height),
            PageSetupError::ColumnCount => {
                i18n::fill(strings.page_err_columns, "max", &MAX_COLUMNS.to_string())
            }
            PageSetupError::ColumnSpace => range(Field::Space, 0, MAX_PAPER),
            PageSetupError::ColumnTooNarrow | PageSetupError::NoSuchSection => {
                strings.page_err_narrow.to_owned()
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Language;
    use aster_surface::doc_view::ColumnSetup;
    use aster_writer::Margins;

    fn a4() -> PageSetup {
        PageSetup {
            width: 11_906,
            height: 16_838,
            margins: Margins {
                top: 1_440,
                right: 1_800,
                bottom: 1_440,
                left: 1_800,
                header: 708,
                footer: 708,
                gutter: 0,
            },
            columns: ColumnSetup {
                count: 1,
                space: 708,
                separator: false,
                equal: true,
            },
            mirror: false,
            gutter_at_top: false,
        }
    }

    #[test]
    fn lengths_are_shown_in_centimetres_and_read_back() {
        assert_eq!(cm_text(11_906), "21");
        assert_eq!(cm_text(16_838), "29.7");
        assert_eq!(cm_text(1_440), "2.54");
        assert_eq!(cm_text(0), "0");
        assert_eq!(cm_text(-1), "0");
        assert_eq!(parse_cm("2.54"), Some(1_440));
        assert_eq!(parse_cm(" 2,5 "), Some(1_417));
        assert_eq!(parse_cm("0"), Some(0));
        assert_eq!(parse_cm("-1"), Some(-567));
        for bad in ["", "x", "1e3", "inf", "nan", "1.2.3", "99999"] {
            assert_eq!(parse_cm(bad), None, "{bad}");
        }
        assert_eq!(points_text(6.0), "6");
        assert_eq!(points_text(12.5), "12.5");
        assert_eq!(parse_points("7,5"), Some(7.5));
        assert_eq!(parse_points("a"), None);
    }

    #[test]
    fn papers_are_found_whatever_way_up() {
        assert_eq!(paper_of(11_906, 16_838), 0);
        assert_eq!(paper_of(16_838, 11_906), 0);
        assert_eq!(paper_of(12_240, 15_840), 3);
        assert_eq!(paper_of(12_240, 20_160), 4);
        assert_eq!(paper_of(10_000, 10_000), CUSTOM_PAPER);
        // What the dialog shows and reads back is still the paper.
        let form = with_paper(&PageForm::default(), 2, false).unwrap();
        let (w, h) = (
            parse_cm(&form.width).unwrap(),
            parse_cm(&form.height).unwrap(),
        );
        assert_eq!(paper_of(w, h), 2);
        assert!(with_paper(&form, CUSTOM_PAPER, false).is_none());
    }

    #[test]
    fn an_untouched_form_gives_the_setup_it_started_from_exactly() {
        let mut setup = a4();
        // A length centimetres with two decimals cannot say.
        setup.margins.top = 1_000;
        let form = PageForm::of(&setup);
        assert_eq!(form.to_setup(&setup), Ok(setup));
        // Touching one field leaves the others exactly as they were.
        let mut edited = form.clone();
        edited.left = "3".into();
        let next = edited.to_setup(&setup).unwrap();
        assert_eq!(next.margins.left, 1_701);
        assert_eq!(next.margins.top, 1_000);
        assert_eq!(next.width, 11_906);
        assert_eq!(next.margins.header, 708);
    }

    #[test]
    fn the_document_wide_switches_go_through_the_form() {
        let mut setup = a4();
        let mut form = PageForm::of(&setup);
        assert!(!form.mirror && !form.gutter_at_top);
        form.mirror = true;
        form.gutter_at_top = true;
        setup = form.to_setup(&setup).unwrap();
        assert!(setup.mirror && setup.gutter_at_top);
        assert_eq!(PageForm::of(&setup), form);
        // Turning the page keeps them.
        let landscape = turned(&form, &setup, true);
        assert!(landscape.mirror && landscape.gutter_at_top);
        // With mirror margins the two margins are named inside and outside.
        for language in Language::ALL {
            let s = language.strings();
            let left = message_mirrored(s, FormError::Number(Field::Left), true);
            let right = message_mirrored(s, FormError::Number(Field::Right), true);
            assert!(left.contains(s.page_inside), "{}", language.tag());
            assert!(right.contains(s.page_outside), "{}", language.tag());
            let plain = message_mirrored(s, FormError::Number(Field::Left), false);
            assert!(plain.contains(s.page_margin_left), "{}", language.tag());
        }
    }

    #[test]
    fn what_is_not_a_number_is_named() {
        let setup = a4();
        let mut form = PageForm::of(&setup);
        form.right = "wide".into();
        assert_eq!(form.to_setup(&setup), Err(FormError::Number(Field::Right)));
        let mut form = PageForm::of(&setup);
        form.columns = "two".into();
        assert_eq!(
            form.to_setup(&setup),
            Err(FormError::Number(Field::Columns))
        );
    }

    #[test]
    fn columns_of_widths_of_their_own_are_kept_unless_changed() {
        let mut setup = a4();
        setup.columns.equal = false;
        setup.columns.count = 2;
        let mut form = PageForm::of(&setup);
        assert!(!form.to_setup(&setup).unwrap().columns.equal);
        form.separator = true;
        assert!(!form.to_setup(&setup).unwrap().columns.equal);
        form.columns = "3".into();
        assert!(form.to_setup(&setup).unwrap().columns.equal);
    }

    #[test]
    fn turning_the_page_swaps_the_sides_and_turns_the_margins() {
        let setup = a4();
        let form = PageForm::of(&setup);
        let landscape = turned(&form, &setup, true);
        assert_eq!(landscape.width, "29.7");
        assert_eq!(landscape.height, "21");
        assert!(is_landscape(&landscape));
        assert_eq!(landscape.top, form.left);
        let back = turned(&landscape, &setup, false);
        assert_eq!(back.width, form.width);
        assert_eq!(back.top, form.top);
        // With a field that is no number, only the sides turn.
        let mut broken = form.clone();
        broken.top = "?".into();
        let turned = turned(&broken, &setup, true);
        assert_eq!(
            (turned.width.as_str(), turned.height.as_str()),
            ("29.7", "21")
        );
        assert_eq!(turned.top, "?");
    }

    #[test]
    fn a_header_distance_too_large_names_the_limit_of_the_page_not_the_paper() {
        let mut setup = a4();
        setup.margins.header = 22_680; // 40 cm on a page 29.7 cm high
        let error = aster_surface::doc_view::PageSetupError::Margin(MarginSide::Header);
        assert_eq!(aster_writer::edit::validate_page_setup(&setup), Err(error));
        let limit = aster_surface::doc_view::margin_limit(&setup, MarginSide::Header);
        assert_eq!(limit, 16_838 - MIN_TEXT - setup.margins.footer);
        for language in Language::ALL {
            let s = language.strings();
            let text = message_for(s, FormError::Setup(error), Some(&setup));
            assert!(text.contains(&cm_text(limit)), "{} {text}", language.tag());
            assert!(
                !text.contains(&cm_text(MAX_PAPER)),
                "{} {text}",
                language.tag()
            );
        }
    }

    #[test]
    fn every_refusal_has_words_in_every_language_that_name_the_field() {
        for language in Language::ALL {
            let s = language.strings();
            let said = |error| message(s, error);
            for (error, field) in [
                (FormError::Number(Field::Top), s.page_margin_top),
                (
                    FormError::Setup(PageSetupError::Paper { width: true }),
                    s.page_width,
                ),
                (
                    FormError::Setup(PageSetupError::Paper { width: false }),
                    s.page_height,
                ),
                (
                    FormError::Setup(PageSetupError::Margin(MarginSide::Left)),
                    s.page_margin_left,
                ),
                (
                    FormError::Setup(PageSetupError::ColumnSpace),
                    s.page_column_space,
                ),
            ] {
                let text = said(error);
                assert!(text.contains(field), "{} {text}", language.tag());
                assert!(!text.contains('{'), "{} {text}", language.tag());
            }
            for error in [
                PageSetupError::TextArea { width: true },
                PageSetupError::TextArea { width: false },
                PageSetupError::ColumnCount,
                PageSetupError::ColumnTooNarrow,
            ] {
                let text = said(FormError::Setup(error));
                assert!(!text.is_empty() && !text.contains('{'), "{text}");
            }
        }
    }
}
