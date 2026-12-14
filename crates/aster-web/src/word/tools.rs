//! The MCP tools of a Word document.

use std::sync::Arc;

use aster_writer::Document;

use super::ids::Ids;
use super::wire::WriterOp;

/// What `initialize` says of a Word document.
pub const INSTRUCTIONS: &str = "Aster Office Web: one shared Word document.";

/// What a tool wants to change, decided inside the room against the
/// document as it is at that moment.
pub type WordPlanner =
    Arc<dyn Fn(&Document, &Ids) -> Result<WordPlan, String> + Send + Sync>;

pub struct WordPlan {
    /// One change (a batch when there are several), `None` for nothing.
    pub op: Option<WriterOp>,
    /// What was done, in a line.
    pub said: String,
}
