//! The server of Aster Office Web. See the README of this crate.

// Lets the code of the tests, shared between unit and integration tests,
// name this crate the same way in both.
extern crate self as aster_web;

pub mod access;
pub mod accounts;
pub mod auth;
pub mod book;
pub mod calc;
pub mod doc_room;
pub mod error;
pub mod formula_check;
pub mod http;
pub mod ids;
pub mod marks;
pub mod mcp;
pub mod pg;
pub mod protocol;
pub mod room;
pub mod roster;
pub mod rpc;
pub mod sharing;
pub mod store;
pub mod text;
pub mod view;
pub mod slides;
pub mod word;

/// Milliseconds since 1970 UTC.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}
