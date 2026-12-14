//! The tools of the MCP server for presentations.

use std::sync::Arc;

use super::wire::SlidesOp;
use super::work::Work;

pub const INSTRUCTIONS: &str = "";

/// What a tool decided to do to a presentation: one change (a `batch` when
/// it does several things), or nothing, and what to tell the model.
pub struct SlidesPlan {
    pub op: Option<SlidesOp>,
    pub said: String,
}

/// Reads the presentation and decides at one moment, inside the room.
pub type SlidesPlanner = Arc<dyn Fn(&Work) -> Result<SlidesPlan, String> + Send + Sync>;
