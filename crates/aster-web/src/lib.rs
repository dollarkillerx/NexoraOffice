//! The server of Aster Office Web. See the README of this crate.

pub mod book;
pub mod calc;
pub mod error;
pub mod formula_check;
pub mod ids;
pub mod marks;
pub mod pg;
pub mod protocol;
pub mod room;
pub mod store;
pub mod view;

/// Milliseconds since 1970 UTC.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}
