//! The file of a Markdown document: reading an upload, and writing the
//! text out.

use aster_markdown::file::{DecodeError, decode, decode_as, guess_encodings};

use super::units::{MAX_UNITS, utf16_len};
use crate::error::{ApiError, Kind};

/// The text of an uploaded file. UTF-8 (a byte-order mark dropped) and
/// UTF-16 with a byte-order mark are read as they are; anything else is read
/// in the first of the encodings the desktop application's detection finds
/// that the whole file is valid in. Line ends become `\n`. A file nothing
/// reads is `bad_file`.
pub fn read_upload(bytes: &[u8]) -> Result<String, ApiError> {
    let text = match decode(bytes) {
        Ok(decoded) => decoded.text,
        Err(first) => guess_encodings(bytes)
            .into_iter()
            .find_map(|encoding| decode_as(bytes, encoding).ok())
            .map(|decoded| decoded.text)
            .ok_or_else(|| bad(first))?,
    };
    if text.contains('\0') {
        return Err(ApiError::new(
            Kind::BadFile,
            "the file holds NUL characters: it is not a text file",
        ));
    }
    if utf16_len(&text) > MAX_UNITS {
        return Err(ApiError::new(
            Kind::TooLarge,
            "a text document holds at most 2,000,000 UTF-16 units",
        ));
    }
    Ok(text)
}

fn bad(error: DecodeError) -> ApiError {
    ApiError::new(
        Kind::BadFile,
        format!("not a text file this server can read: {error}"),
    )
}
