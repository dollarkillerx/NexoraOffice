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

    /// Whether the selected slides can be put on layout `layout`: it
    /// exists and some selected slide is not on it already.
    pub fn can_set_layout(&self, layout: usize) -> bool {
        layout < self.presentation.layouts.len()
            && self.selected_slides().iter().any(|&i| {
                self.presentation
                    .slides
                    .get(i)
                    .is_some_and(|s| s.layout != Some(layout))
            })
    }

    /// Put the current slide (every selected slide) on layout `layout`. Its
    /// placeholders move to the new layout's as PowerPoint matches them (see
    /// [`aster_slides::layout`]), the new layout's missing placeholders are
    /// added empty, and what the slide inherits follows the new layout. One
    /// step of the history; nothing is selected afterwards. `false` when
    /// there is no such layout or every slide is on it.
    pub fn set_layout(&mut self, layout: usize) -> bool {
        self.commit_preedit();
        if !self.can_set_layout(layout) {
            return false;
        }
        let new = self.presentation.layouts[layout].clone();
        let layouts = self.presentation.layouts.clone();
        let targets = self.selected_slides();
        let put = move |slide: &mut aster_slides::Slide| {
            let old = slide.layout.and_then(|l| layouts.get(l));
            aster_slides::layout::set_layout(slide, old, &new, layout)
        };
        if targets.len() <= 1 {
            return self.edit(None, move |slide, selection, _| {
                if !put(slide) {
                    return false;
                }
                *selection = Selection::None;
                true
            });
        }
        let changed = self.edit_deck(|slides, _| {
            let mut any = false;
            for &i in &targets {
                if let Some(slide) = slides.get_mut(i) {
                    any |= put(slide);
                }
            }
            any
        });
        if changed {
            self.set_slide_selection(&targets);
        }
        changed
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

    /// Hide the selected slides from the slide show, or show them again.
    /// One step of the history. `false` when they all already were so.
    pub fn set_hidden(&mut self, hidden: bool) -> bool {
        self.commit_preedit();
        if !self.can_hide() {
            return false;
        }
        self.edit_slides(move |slide, _| {
            if slide.hidden == hidden {
                return false;
            }
            slide.hidden = hidden;
            true
        })
    }

    /// Hide the selected slides, or show them if they are all hidden.
    pub fn toggle_hidden(&mut self) -> bool {
        let all_hidden = self
            .selected_slides()
            .iter()
            .all(|&i| self.presentation.slides.get(i).is_some_and(|s| s.hidden));
        self.set_hidden(!all_hidden)
    }
}
