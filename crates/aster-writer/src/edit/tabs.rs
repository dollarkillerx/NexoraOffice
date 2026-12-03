//! Tab stops of paragraphs, and the distance between the default ones.
//!
//! [`tab_stops`] says what the paragraphs of a range have, [`set_tab_stops`]
//! gives them a list of stops. The list is the paragraph's final one: stops
//! that its style gives and that the list leaves out are gone from it (saving
//! writes them as `clear` entries, and writes nothing for stops equal to the
//! style's). [`default_tab`] and [`set_default_tab`] are the distance of the
//! default stops that every paragraph has after its last stop of its own.

use super::{Document, Pos, for_paragraphs};
use crate::{TabStop, Twips};

/// The furthest a stop can be from the margin, twips (22 inches).
pub const MAX_TAB_POSITION: Twips = 31_680;
/// The most stops a paragraph can have.
pub const MAX_TAB_STOPS: usize = 50;
/// The least between two stops, twips.
pub const MIN_TAB_GAP: Twips = 20;

/// Why a list of stops (or a distance) was refused; nothing changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabError {
    /// More than [`MAX_TAB_STOPS`].
    TooMany,
    /// A stop below 0 or beyond [`MAX_TAB_POSITION`].
    PositionOutOfRange,
    /// Two stops closer than [`MIN_TAB_GAP`] (or at the same place).
    TooClose,
    /// A default distance below 1 or beyond [`MAX_TAB_POSITION`].
    DefaultOutOfRange,
}

/// The stops, sorted by position, if the list is acceptable.
pub fn validate_stops(stops: &[TabStop]) -> Result<Vec<TabStop>, TabError> {
    if stops.len() > MAX_TAB_STOPS {
        return Err(TabError::TooMany);
    }
    if stops
        .iter()
        .any(|s| !(0..=MAX_TAB_POSITION).contains(&s.position))
    {
        return Err(TabError::PositionOutOfRange);
    }
    let mut sorted = stops.to_vec();
    sorted.sort_by_key(|s| s.position);
    if sorted
        .windows(2)
        .any(|w| w[1].position - w[0].position < MIN_TAB_GAP)
    {
        return Err(TabError::TooClose);
    }
    Ok(sorted)
}

/// The stops the paragraphs from `from` to `to` have, `None` where they
/// differ (or there is no paragraph).
pub fn tab_stops(doc: &Document, from: &Pos, to: &Pos) -> Option<Vec<TabStop>> {
    let (from, to) = if from <= to { (from, to) } else { (to, from) };
    if from.path.story != to.path.story {
        return None;
    }
    let mut found: Option<&Vec<TabStop>> = None;
    for (path, p) in doc.paragraphs_in(from.path.story) {
        if path < from.path || path > to.path {
            continue;
        }
        match found {
            None => found = Some(&p.props.tabs),
            Some(first) if *first != p.props.tabs => return None,
            _ => {}
        }
    }
    found.cloned()
}

/// Give the paragraphs the range touches these stops. `Ok(false)` where they
/// already have them.
pub fn set_tab_stops(
    doc: &mut Document,
    from: &Pos,
    to: &Pos,
    stops: &[TabStop],
) -> Result<bool, TabError> {
    let stops = validate_stops(stops)?;
    let mut changed = false;
    for_paragraphs(
        doc,
        from,
        to,
        |p| {
            p.props.tabs = stops.clone();
            changed = true;
        },
        |p| p.props.tabs != stops,
    );
    Ok(changed)
}

/// The distance between the default tab stops, twips.
pub fn default_tab(doc: &Document) -> Twips {
    doc.settings.default_tab
}

/// Set the distance between the default stops, 1 to [`MAX_TAB_POSITION`]
/// twips. `Ok(false)` where it already is that.
pub fn set_default_tab(doc: &mut Document, twips: Twips) -> Result<bool, TabError> {
    if !(1..=MAX_TAB_POSITION).contains(&twips) {
        return Err(TabError::DefaultOutOfRange);
    }
    if doc.settings.default_tab == twips {
        return Ok(false);
    }
    doc.settings.default_tab = twips;
    Ok(true)
}
