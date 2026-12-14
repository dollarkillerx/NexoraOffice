//! Text documents: the rules for changing one text that several people
//! edit at once (`api/protocol.md`, "Text"), and the state a room keeps for
//! one.
//!
//! * [`walk`]: an op as a walk over the text, moved through another op,
//!   joined with another, turned round, applied.
//! * [`units`]: positions in UTF-16 units (the wire's) over UTF-8 text.
//! * [`content`]: the room's view of one document (see `crate::doc_room`).
//! * [`doc`]: one document's text, its newest changes, and how an incoming
//!   change is checked and moved through the ones it has not seen.
//! * [`history`]: what `history.list` makes of the stored changes.
//! * [`file`]: reading an uploaded file.
//!
//! Nothing here knows of rooms, sockets or the database.

pub mod content;
pub mod doc;
pub mod file;
pub mod history;
pub mod tools;
pub mod units;
pub mod walk;

#[cfg(test)]
mod tests;

use crate::error::{ApiError, reason};
use crate::protocol::TextEdit;

pub use content::TextContent;
pub use doc::{TextDoc, change_of};
pub use units::{MAX_UNITS, utf16_len};

/// The most edits one op may hold.
pub const MAX_EDITS: usize = 1_000;

/// Why a change was refused. The first four are `invalid_op` reasons of the
/// contract and `too_large`; `Conflict` is its own error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextError {
    /// The edit list is not in normal form.
    BadEdits,
    /// An edit puts in a carriage return or a NUL.
    BadText,
    /// An edit reaches past the text or cuts a surrogate pair, or the
    /// `base_seq` is one the document has not reached.
    OutOfRange,
    /// The text would pass [`MAX_UNITS`].
    TooLarge,
    /// The text the change was made on is gone (a version was restored).
    Conflict,
}

impl TextError {
    pub fn into_api(self) -> ApiError {
        match self {
            TextError::BadEdits => ApiError::invalid_op(
                reason::BAD_EDITS,
                "the edits are one to 1,000, none empty, in rising order and not touching",
            ),
            TextError::BadText => ApiError::invalid_op(
                reason::BAD_TEXT,
                "inserted text holds a carriage return or a NUL",
            ),
            TextError::OutOfRange => ApiError::invalid_op(
                reason::OUT_OF_RANGE,
                "an edit reaches past the text, cuts a surrogate pair, or follows a change that does not exist",
            ),
            TextError::TooLarge => ApiError::new(
                crate::error::Kind::TooLarge,
                "a text document holds at most 2,000,000 UTF-16 units",
            ),
            TextError::Conflict => ApiError::conflict(
                "a version was restored after this change's base_seq: read the text again",
            ),
        }
    }
}

/// Check an incoming edit list for normal form and for text the document
/// may not hold. Positions are not checked against any text here.
pub fn check_edits(edits: &[TextEdit]) -> Result<(), TextError> {
    if edits.is_empty() || edits.len() > MAX_EDITS {
        return Err(TextError::BadEdits);
    }
    let mut end: Option<u128> = None;
    for edit in edits {
        if edit.del == 0 && edit.ins.is_empty() {
            return Err(TextError::BadEdits);
        }
        if end.is_some_and(|end| u128::from(edit.at) <= end) {
            return Err(TextError::BadEdits);
        }
        end = Some(u128::from(edit.at) + u128::from(edit.del));
    }
    if edits
        .iter()
        .any(|edit| edit.ins.contains(['\r', '\0']))
    {
        return Err(TextError::BadText);
    }
    Ok(())
}
