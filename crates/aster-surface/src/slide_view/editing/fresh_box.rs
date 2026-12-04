//! A text box made with the menu and left with no text goes again: the
//! insert never happened as far as the history is concerned. Only a box of
//! this session that nothing was done to since it was made (it never had
//! text typed into it, and was not moved or restyled) is taken away, and
//! only when the selection leaves it: another click, Esc out of it, another
//! slide, another selection from the program.

use std::sync::Arc;

use super::Selection;
use crate::slide_view::SlideView;

/// The box just made, if any: where it is and how many steps there were
/// with it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct FreshBox(Option<Fresh>);

#[derive(Clone, Debug, PartialEq)]
struct Fresh {
    slide: usize,
    shape: usize,
    depth: usize,
}

impl SlideView {
    /// The shape the last step of the history made is a new text box.
    pub(super) fn note_fresh_box(&mut self) {
        let slide = self.current;
        let shape = self
            .presentation
            .slides
            .get(slide)
            .and_then(|s| s.shapes.len().checked_sub(1));
        self.fresh_box.0 = shape.map(|shape| Fresh {
            slide,
            shape,
            depth: self.history.undo.len(),
        });
    }

    /// Take the new text box away when the selection has left it and it
    /// is still as it was made; whether it did.
    ///
    /// `leaving`: the selection is known to be going (a new shape, another
    /// slide) and is not looked at.
    pub(crate) fn prune_fresh_box(&mut self, leaving: bool) -> bool {
        let Some(fresh) = self.fresh_box.0.clone() else {
            return false;
        };
        // Nothing may have been done since (typing or anything else is a
        // step), and a step after it is no longer the last.
        if self.history.undo.len() != fresh.depth {
            self.fresh_box.0 = None;
            return false;
        }
        let selected = !leaving
            && fresh.slide == self.current
            && match &self.selection {
                Selection::Text { shape, .. } | Selection::Shape(shape) => *shape == fresh.shape,
                Selection::Shapes(list) | Selection::Objects { shapes: list, .. } => {
                    list.contains(&fresh.shape)
                }
                Selection::Cells { .. } | Selection::None => false,
            };
        if selected || self.preedit.is_some() {
            return false;
        }
        self.fresh_box.0 = None;
        let Some(slide) = self.presentation.slides.get(fresh.slide) else {
            return false;
        };
        let bare = slide.shapes.len() == fresh.shape + 1
            && slide.shapes.last().is_some_and(|s| {
                s.text
                    .as_ref()
                    .is_some_and(|t| t.paragraphs.iter().all(|p| p.is_empty()))
            });
        if !bare {
            return false;
        }
        // The insert was the last step: take the box and the step away, so
        // there is nothing to undo or redo.
        let Some(step) = self.history.undo.pop() else {
            return false;
        };
        let _ = step;
        Arc::make_mut(&mut self.presentation).slides[fresh.slide]
            .shapes
            .pop();
        self.history.version += 1;
        self.history.redo.clear();
        // A file saved with the box in it is no longer what is shown.
        if self.history.saved.is_some_and(|d| d > self.history.undo.len()) {
            self.history.saved = None;
        }
        self.history.strips.retain(|(at, _)| *at < self.history.undo.len());
        self.forget(None);
        self.touch();
        true
    }
}
