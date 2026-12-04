//! Small queries about the drag that is going on, for the window's status
//! bar.

use super::{Drag, SlideView};

impl SlideView {
    /// Whether a yellow adjust handle is being dragged.
    pub fn is_dragging_adjust(&self) -> bool {
        matches!(self.drag, Some(Drag::Adjust { .. }))
    }
}
