//! Page setup and section breaks.
//!
//! **Page setup.** [`page_setup`] gives what the Page Setup dialog shows for
//! a section (all in twips): the paper size as the section has it (so the
//! page is landscape when it is wider than high), the margins, the distances
//! of the header and footer from the page's edge, the gutter, and the
//! columns. [`set_page_setup`] changes one section or all of them, as one
//! edit. Only what differs from what a section has is touched; columns a
//! section has of unequal widths stay as they are unless the setup's columns
//! differ from what [`page_setup`] said for that section.
//!
//! **Limits** (an out-of-range value is refused, with the reason, and
//! nothing changes; [`validate`] asks without changing anything):
//! the paper is [`MIN_PAPER`] to [`MAX_PAPER`] each way (Word's own largest
//! is 22 inches); a margin, the gutter, a header or footer distance is 0 to
//! [`MAX_PAPER`]; the margins and the gutter must leave a text area of at
//! least [`MIN_TEXT`] in each direction; the header and the footer distance
//! together leave a body of at least [`MIN_TEXT`] too ([`margin_limit`] says
//! how far one may go; a file that has more still opens as it is, only the
//! setter refuses); columns are 1 to [`MAX_COLUMNS`]
//! with a space of 0 to [`MAX_PAPER`] and each at least [`MIN_COLUMN_WIDTH`]
//! wide.
//!
//! **Orientation.** [`PageSetup::with_orientation`] swaps the paper's width
//! and height and turns the margins the way Word does: going to landscape
//! the old left margin becomes the top, the top the right, the right the
//! bottom and the bottom the left (and back the other way round). The
//! header and footer distances and the gutter stay.
//!
//! **Section breaks.** [`insert_section_break`] cuts the paragraph at the
//! caret as Enter does and makes the first half the end of a new section:
//! the paragraph mark carries a copy of the section it was in: page setup,
//! columns, headers, footers, page-number format (and the source bytes, see
//! [`insert_section_break`]). The section that goes on
//! after the break (the one the text now continues in) is the old one: it
//! keeps its own page setup and headers and footers but starts as the break
//! says, and does not restart the page numbers a second time. A new section
//! therefore shows the same headers and footers as the old one (Word's
//! "link to previous"). [`remove_section_break`] takes a break out: the text
//! before it joins the section after it and takes that one's page setup, as
//! in Word; Backspace and Delete across the paragraph mark that carries a
//! break do the same, through the ordinary joining of paragraphs. Only
//! paragraphs of the body that are not in a table can carry a break.

use std::sync::Arc;

use super::story::section_mut;
use super::{Selection, split_raw};
use crate::{Columns, Document, Margins, Path, Pos, Section, SectionStart, StoryId, Twips};

/// The smallest paper side, in twips (half an inch).
pub const MIN_PAPER: Twips = 720;
/// The largest paper side and the largest margin, in twips (22 inches).
pub const MAX_PAPER: Twips = 31_680;
/// The least room the margins and gutter leave for text in either
/// direction, in twips (half an inch).
pub const MIN_TEXT: Twips = 720;
/// The most columns the setup makes.
pub const MAX_COLUMNS: u32 = 4;
/// The narrowest a column is made, in twips (a quarter inch).
pub const MIN_COLUMN_WIDTH: Twips = 360;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    Portrait,
    Landscape,
}

/// The columns of a section as the dialog sets them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColumnSetup {
    /// 1 to [`MAX_COLUMNS`] to set (a file may have more).
    pub count: u32,
    /// Between columns, twips.
    pub space: Twips,
    /// A line between the columns.
    pub separator: bool,
    /// The columns are of equal width. `false` from [`page_setup`] for a
    /// section whose columns have widths of their own; setting `true` (or
    /// any other count or space) makes them equal.
    pub equal: bool,
}

/// What the Page Setup dialog holds, in twips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageSetup {
    pub width: Twips,
    pub height: Twips,
    /// Top, right, bottom, left, header and footer distance, gutter.
    pub margins: Margins,
    pub columns: ColumnSetup,
    /// Mirror margins: on even pages the left and right margins change
    /// places. A setting of the whole document ([`Settings::mirror_margins`]):
    /// [`set_page_setup`] for one section changes it for every section.
    pub mirror: bool,
    /// The gutter goes above the text instead of beside it
    /// ([`Settings::gutter_at_top`]). Also for the whole document, as
    /// `mirror` is.
    pub gutter_at_top: bool,
}

impl PageSetup {
    /// Landscape when the page is wider than high.
    pub fn orientation(&self) -> Orientation {
        if self.width > self.height {
            Orientation::Landscape
        } else {
            Orientation::Portrait
        }
    }

    /// The same setup turned to `orientation` (see the module
    /// documentation); itself when it already has it.
    pub fn with_orientation(&self, orientation: Orientation) -> PageSetup {
        if self.orientation() == orientation {
            return *self;
        }
        let m = &self.margins;
        let margins = match orientation {
            Orientation::Landscape => Margins {
                top: m.left,
                right: m.top,
                bottom: m.right,
                left: m.bottom,
                ..*m
            },
            Orientation::Portrait => Margins {
                top: m.right,
                right: m.bottom,
                bottom: m.left,
                left: m.top,
                ..*m
            },
        };
        PageSetup {
            width: self.height,
            height: self.width,
            margins,
            ..*self
        }
    }

    /// The same setup on paper of `width` by `height` (as held upright),
    /// kept in the orientation it has now.
    pub fn with_paper(&self, width: Twips, height: Twips) -> PageSetup {
        let (short, long) = (width.min(height), width.max(height));
        let (width, height) = match self.orientation() {
            Orientation::Portrait => (short, long),
            Orientation::Landscape => (long, short),
        };
        PageSetup {
            width,
            height,
            ..*self
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarginSide {
    Top,
    Right,
    Bottom,
    Left,
    /// Distance of the header from the page's top edge.
    Header,
    /// Distance of the footer from the page's bottom edge.
    Footer,
    Gutter,
}

/// Why a page setup was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageSetupError {
    /// No such section, or the caret is not in the body.
    NoSuchSection,
    /// The paper is under [`MIN_PAPER`] or over [`MAX_PAPER`] in a
    /// direction: `true` for the width.
    Paper { width: bool },
    /// A margin is negative or over [`MAX_PAPER`].
    Margin(MarginSide),
    /// The margins and gutter leave under [`MIN_TEXT`] for text: `true`
    /// for the width.
    TextArea { width: bool },
    /// Columns: none, or more than [`MAX_COLUMNS`].
    ColumnCount,
    /// The space between columns is negative or over [`MAX_PAPER`].
    ColumnSpace,
    /// A column would be under [`MIN_COLUMN_WIDTH`].
    ColumnTooNarrow,
}

/// Which sections a setup is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageScope {
    /// One, by its index in [`Document::sections`].
    Section(usize),
    /// Every section of the document.
    Document,
}

/// What a break starts: how the text after it begins. A break is a
/// [`SectionStart`] (next page, continuous, even page, odd page).
pub type SectionBreak = SectionStart;

// ---------------------------------------------------------------------------
// Which section
// ---------------------------------------------------------------------------

/// The index (in [`Document::sections`]) of the section the paragraph at
/// `path` is in; `None` outside the body.
pub fn section_at(doc: &Document, path: &Path) -> Option<usize> {
    if !path.story.is_body() {
        return None;
    }
    let top = path.top();
    doc.body.blocks.get(top)?;
    doc.sections().iter().position(|(end, _)| *end >= top)
}

/// The section as the dialog shows it; `None` for no such section.
pub fn page_setup(doc: &Document, section: usize) -> Option<PageSetup> {
    let sections = doc.sections();
    let (_, found) = sections.get(section)?;
    let mut setup = setup_of(found);
    setup.mirror = doc.settings.mirror_margins;
    setup.gutter_at_top = doc.settings.gutter_at_top;
    Some(setup)
}

fn setup_of(section: &Section) -> PageSetup {
    PageSetup {
        mirror: false,
        gutter_at_top: false,
        width: section.page.0,
        height: section.page.1,
        margins: section.margins,
        columns: ColumnSetup {
            count: section.columns.count,
            space: section.columns.space,
            separator: section.columns.separator,
            equal: section.columns.widths.is_empty(),
        },
    }
}

// ---------------------------------------------------------------------------
// Setting
// ---------------------------------------------------------------------------

fn margin_of(m: &Margins, side: MarginSide) -> Twips {
    match side {
        MarginSide::Top => m.top,
        MarginSide::Right => m.right,
        MarginSide::Bottom => m.bottom,
        MarginSide::Left => m.left,
        MarginSide::Header => m.header,
        MarginSide::Footer => m.footer,
        MarginSide::Gutter => m.gutter,
    }
}

/// The most the header distance (`MarginSide::Header`) or the footer
/// distance (`MarginSide::Footer`) of `setup` may be on its paper, the other
/// of the two as `setup` has it: the page height less [`MIN_TEXT`] less the
/// other distance, and at most [`MAX_PAPER`]. For the other sides, the
/// largest value the limits alone allow ([`MAX_PAPER`]). Never negative.
pub fn margin_limit(setup: &PageSetup, side: MarginSide) -> Twips {
    let m = &setup.margins;
    let room = match side {
        MarginSide::Header => setup.height - MIN_TEXT - m.footer,
        MarginSide::Footer => setup.height - MIN_TEXT - m.header,
        _ => MAX_PAPER,
    };
    room.clamp(0, MAX_PAPER)
}

/// Whether `setup` is within the limits (see the module documentation), and
/// if not, the first thing that is not.
pub fn validate(setup: &PageSetup) -> Result<(), PageSetupError> {
    if !(MIN_PAPER..=MAX_PAPER).contains(&setup.width) {
        return Err(PageSetupError::Paper { width: true });
    }
    if !(MIN_PAPER..=MAX_PAPER).contains(&setup.height) {
        return Err(PageSetupError::Paper { width: false });
    }
    let m = &setup.margins;
    for (side, value) in [
        (MarginSide::Top, m.top),
        (MarginSide::Right, m.right),
        (MarginSide::Bottom, m.bottom),
        (MarginSide::Left, m.left),
        (MarginSide::Header, m.header),
        (MarginSide::Footer, m.footer),
        (MarginSide::Gutter, m.gutter),
    ] {
        if !(0..=MAX_PAPER).contains(&value) {
            return Err(PageSetupError::Margin(side));
        }
    }
    // The header and footer sit inside the page, and together leave a body of
    // at least `MIN_TEXT` (the rule of the top and bottom margins).
    for side in [MarginSide::Header, MarginSide::Footer] {
        if margin_of(m, side) > setup.height - MIN_TEXT {
            return Err(PageSetupError::Margin(side));
        }
    }
    // Each fits alone, but not both: the footer is the one blamed.
    if m.header + m.footer > setup.height - MIN_TEXT {
        return Err(PageSetupError::Margin(MarginSide::Footer));
    }
    let (side_gutter, top_gutter) = if setup.gutter_at_top {
        (0, m.gutter)
    } else {
        (m.gutter, 0)
    };
    let text_width = setup.width - m.left - m.right - side_gutter;
    if text_width < MIN_TEXT {
        return Err(PageSetupError::TextArea { width: true });
    }
    if setup.height - m.top - m.bottom - top_gutter < MIN_TEXT {
        return Err(PageSetupError::TextArea { width: false });
    }
    let c = &setup.columns;
    if !(1..=MAX_COLUMNS).contains(&c.count) {
        return Err(PageSetupError::ColumnCount);
    }
    if !(0..=MAX_PAPER).contains(&c.space) {
        return Err(PageSetupError::ColumnSpace);
    }
    let room = i64::from(text_width) - i64::from(c.space) * i64::from(c.count - 1);
    if room < i64::from(MIN_COLUMN_WIDTH) * i64::from(c.count) {
        return Err(PageSetupError::ColumnTooNarrow);
    }
    Ok(())
}

fn apply(section: &mut Section, setup: &PageSetup) -> bool {
    let before = section.clone();
    section.page = (setup.width, setup.height);
    section.margins = setup.margins;
    let now = setup_of(&before).columns;
    if now != setup.columns {
        if !now.equal
            && !setup.columns.equal
            && (now.count, now.space) == (setup.columns.count, setup.columns.space)
        {
            // Unequal columns the setup does not touch: only the line.
            section.columns.separator = setup.columns.separator;
        } else {
            section.columns = Columns {
                count: setup.columns.count,
                space: setup.columns.space,
                widths: Vec::new(),
                separator: setup.columns.separator,
            };
        }
    }
    *section != before
}

/// Give the section or sections of `scope` the page setup `setup`. Returns
/// whether anything changed. Nothing changes when the setup is refused.
pub fn set_page_setup(
    doc: &mut Document,
    scope: PageScope,
    setup: &PageSetup,
) -> Result<bool, PageSetupError> {
    validate(setup)?;
    let count = doc.sections().len();
    let targets: Vec<usize> = match scope {
        PageScope::Section(index) if index < count => vec![index],
        PageScope::Section(_) => return Err(PageSetupError::NoSuchSection),
        PageScope::Document => (0..count).collect(),
    };
    let mut changed = false;
    if doc.settings.mirror_margins != setup.mirror
        || doc.settings.gutter_at_top != setup.gutter_at_top
    {
        doc.settings.mirror_margins = setup.mirror;
        doc.settings.gutter_at_top = setup.gutter_at_top;
        changed = true;
    }
    for index in targets {
        let current = page_setup(doc, index).ok_or(PageSetupError::NoSuchSection)?;
        // Only touch a section that would change: the others stay shared.
        if current == *setup {
            continue;
        }
        if let Some(section) = section_mut(doc, index) {
            changed |= apply(section, setup);
        }
    }
    Ok(changed)
}

// ---------------------------------------------------------------------------
// Breaks
// ---------------------------------------------------------------------------

/// A section break at `at`: the paragraph is cut there, and the first half
/// ends a new section that starts as the section it was in did, while the
/// text after the break starts as `start` says (see the module
/// documentation). Where the caret goes: the start of the second half.
/// `None`, and nothing changes, where the place is not in a paragraph of the
/// body outside tables.
pub fn insert_section_break(
    doc: &mut Document,
    at: &Pos,
    start: SectionBreak,
) -> Option<Selection> {
    if !at.path.story.is_body() || at.path.steps.len() != 1 {
        return None;
    }
    doc.paragraph(&at.path)?;
    let index = section_at(doc, &at.path)?;
    let current: Arc<Section> = doc.sections().get(index)?.1.clone();
    let caret = split_raw(doc, at, false);
    // The copy keeps the `source` of the section: saving writes the bytes
    // the file had for it (with what changed) for both, so what the model
    // has no field for (page borders, line numbers) is not lost.
    let head = (*current).clone();
    doc.paragraph_mut(&at.path)?.section = Some(Arc::new(head));
    // The old section is now the one after the break.
    if let Some(after) = section_mut(doc, index + 1) {
        after.start = start;
        after.page_number_start = None;
    }
    doc.renumber();
    Some(Selection::caret(caret))
}

/// Whether the paragraph at `path` ends a section (carries a section
/// break) that [`remove_section_break`] can take out. Strictly that
/// paragraph: see [`section_break_for`] for the break the command finds from
/// a caret.
pub fn has_section_break(doc: &Document, path: &Path) -> bool {
    path.story == StoryId::Body
        && path.steps.len() == 1
        && doc.paragraph(path).is_some_and(|p| p.section.is_some())
}

/// The paragraph that carries the break [`remove_section_break`] takes out
/// when the caret is in the paragraph at `path`: that paragraph if it ends a
/// section, otherwise the body paragraph directly before it if that does
/// (a caret in the first paragraph of a section, where nothing on screen
/// shows the break before it). `None` if there is no such break.
pub fn section_break_for(doc: &Document, path: &Path) -> Option<Path> {
    if has_section_break(doc, path) {
        return Some(path.clone());
    }
    let index = *path.steps.first()?;
    if path.story != StoryId::Body || path.steps.len() != 1 || index == 0 {
        return None;
    }
    let before = Path::body(index as usize - 1);
    has_section_break(doc, &before).then_some(before)
}

/// Take out the section break for the caret's paragraph at `path` (see
/// [`section_break_for`]): the carrier's section goes and the text takes the
/// setup of the section after it. Returns whether there was one.
pub fn remove_section_break(doc: &mut Document, path: &Path) -> bool {
    let Some(path) = section_break_for(doc, path) else {
        return false;
    };
    match doc.paragraph_mut(&path) {
        Some(p) => {
            p.section = None;
            true
        }
        None => false,
    }
}
