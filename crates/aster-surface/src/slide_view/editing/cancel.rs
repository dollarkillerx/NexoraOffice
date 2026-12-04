//! Escape during a drag: whichever drag is running is given up and only it.
//! The pictures of the slide, the guides and the selection are as they were
//! when the button went down, no step of undo is made, and the smart guides
//! go. The drags of the adjust handles and connector ends
//! (`glue::cancel_glue_drag`) and the crop mode (`crop`) have their own.

use std::sync::Arc;

use super::{Drag, SlideView};

impl SlideView {
    /// Give up the drag that is running: a move, a resize, a turn, a drag
    /// of several shapes or of the box of a group, a table border, or a
    /// drawing guide. False when none of them runs (a press that has not
    /// moved, selecting text or cells, and the like are not given up here).
    pub(super) fn cancel_drag(&mut self) -> bool {
        if self.cancel_guide_drag() {
            self.snap.end();
            self.touch();
            return true;
        }
        let before = match self.drag.as_ref() {
            Some(
                Drag::Move { before, .. }
                | Drag::Resize { before, .. }
                | Drag::Rotate { before, .. }
                | Drag::Many { before, .. }
                | Drag::Box { before, .. }
                | Drag::BoxRotate { before, .. }
                | Drag::Border { before, .. },
            ) => before.clone(),
            _ => return false,
        };
        self.drag = None;
        self.snap.end();
        let index = self.current;
        if let Some(slide) = Arc::make_mut(&mut self.presentation).slides.get_mut(index) {
            *slide = *before;
        }
        self.forget(Some(index));
        self.touch();
        true
    }
}
