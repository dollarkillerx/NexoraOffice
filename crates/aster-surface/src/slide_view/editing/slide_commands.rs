//! Commands on the current slide as a whole: its layout, and whether the
//! slide show skips it.

use super::Selection;
use crate::slide_view::SlideView;

impl SlideView {
    // --- Layout ---

    /// The layout the current slide is on, an index into
    /// `presentation().layouts`.
    pub fn current_layout(&self) -> Option<usize> {
        self.presentation.slides.get(self.current)?.layout
    }

    /// Whether the current slide can be put on layout `layout`: it exists
    /// and the slide is not on it already.
    pub fn can_set_layout(&self, layout: usize) -> bool {
        self.presentation.slides.get(self.current).is_some()
            && layout < self.presentation.layouts.len()
            && self.current_layout() != Some(layout)
    }

    /// Put the current slide on layout `layout`. Its placeholders move to
    /// the new layout's as PowerPoint matches them (see
    /// [`aster_slides::layout`]), the new layout's missing placeholders are
    /// added empty, and what the slide inherits follows the new layout. One
    /// step of the history; nothing is selected afterwards. `false` when
    /// there is no such layout or the slide is on it.
    pub fn set_layout(&mut self, layout: usize) -> bool {
        self.commit_preedit();
        if !self.can_set_layout(layout) {
            return false;
        }
        let new = self.presentation.layouts[layout].clone();
        let old = self
            .current_layout()
            .and_then(|l| self.presentation.layouts.get(l))
            .cloned();
        self.edit(None, move |slide, selection, _| {
            if !aster_slides::layout::set_layout(slide, old.as_ref(), &new, layout) {
                return false;
            }
            *selection = Selection::None;
            true
        })
    }

    // --- Hiding ---

    /// Whether the slide show skips the current slide.
    pub fn is_hidden(&self) -> bool {
        self.presentation
            .slides
            .get(self.current)
            .is_some_and(|s| s.hidden)
    }

    /// Whether the current slide can be hidden or shown.
    pub fn can_hide(&self) -> bool {
        self.current < self.count()
    }

    /// Hide the current slide from the slide show, or show it again. One
    /// step of the history. `false` when it already was so.
    pub fn set_hidden(&mut self, hidden: bool) -> bool {
        self.commit_preedit();
        if !self.can_hide() || self.is_hidden() == hidden {
            return false;
        }
        self.edit(None, move |slide, _, _| {
            slide.hidden = hidden;
            true
        })
    }

    /// Hide the current slide, or show it if it is hidden.
    pub fn toggle_hidden(&mut self) -> bool {
        let hidden = self.is_hidden();
        self.set_hidden(!hidden)
    }
}
