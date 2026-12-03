//! How the pages of a section are numbered: the format of the number a page
//! number field shows, and the number the section's first page has.
//!
//! The formats a user may choose are [`PAGE_NUMBER_FORMATS`]: decimal, lower
//! and upper letters, lower and upper Roman numerals. A file may use another
//! one (full-width digits, Chinese counting): [`page_numbering`] reports it
//! and it stays until a different one is set; setting the one a section has
//! is no change and no error. The start is `None` to continue after the
//! section before, or a number from 0 to [`MAX_PAGE_START`].

use super::story::section_mut;
use crate::{Document, NumberFormat};

/// The formats of the page number a user may choose.
pub const PAGE_NUMBER_FORMATS: [NumberFormat; 5] = [
    NumberFormat::Decimal,
    NumberFormat::LowerLetter,
    NumberFormat::UpperLetter,
    NumberFormat::LowerRoman,
    NumberFormat::UpperRoman,
];

/// The greatest number a section may be set to start at.
pub const MAX_PAGE_START: u32 = 32_767;

/// How a section numbers its pages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageNumbering {
    pub format: NumberFormat,
    /// The number of the section's first page; `None` goes on from the
    /// section before.
    pub start: Option<u32>,
}

/// Why a numbering was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageNumberingError {
    NoSuchSection,
    /// A format that is not one of [`PAGE_NUMBER_FORMATS`] and not the one
    /// the section has.
    Format,
    /// A start over [`MAX_PAGE_START`].
    Start,
}

/// The numbering of a section; `None` for no such section.
pub fn page_numbering(doc: &Document, section: usize) -> Option<PageNumbering> {
    let sections = doc.sections();
    let (_, found) = sections.get(section)?;
    Some(PageNumbering {
        format: found.page_number_format.clone(),
        start: found.page_number_start,
    })
}

/// Set the numbering of a section. Returns whether anything changed;
/// nothing changes when it is refused.
pub fn set_page_numbering(
    doc: &mut Document,
    section: usize,
    numbering: &PageNumbering,
) -> Result<bool, PageNumberingError> {
    let current = page_numbering(doc, section).ok_or(PageNumberingError::NoSuchSection)?;
    if current == *numbering {
        return Ok(false);
    }
    if numbering.format != current.format && !PAGE_NUMBER_FORMATS.contains(&numbering.format) {
        return Err(PageNumberingError::Format);
    }
    if numbering.start != current.start && numbering.start.is_some_and(|n| n > MAX_PAGE_START) {
        return Err(PageNumberingError::Start);
    }
    let target = section_mut(doc, section).ok_or(PageNumberingError::NoSuchSection)?;
    target.page_number_format = numbering.format.clone();
    target.page_number_start = numbering.start;
    Ok(true)
}
