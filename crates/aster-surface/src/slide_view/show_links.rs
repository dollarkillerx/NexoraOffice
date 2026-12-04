//! Links in the slide show: a plain click on linked text or a linked shape
//! follows the link, anything else is the next step (`show_click`).
//!
//! The lookup is the editor's ([`SlideView::link_at`]); what is carried out is
//! the show's: slide jumps, next, previous, first, last and end show go through
//! the show's own state machine (`show_enter`, `show_first`, `show_last`,
//! `end_show`), so that steps start from the beginning, hidden slides are
//! skipped by next and previous (and may be jumped to), and the end screen is
//! kept. An address is handed back to the window in `ShowClick::Open`; the
//! view opens nothing, and only `http`, `https` and `mailto` ever get there.
//! A link the program does not follow (a file, an unknown action, a slide that
//! is gone) swallows the click: nothing happens.

use super::SlideView;
use super::editing::LinkTarget;
use super::show::{ShowClick, ShowMove};

impl SlideView {
    /// The click on a link, `None` where there is none (or the show is in a
    /// state where a click is not a link: a transition playing, a blank
    /// screen, the end screen).
    pub(super) fn show_link_click(&mut self, x: f64, y: f64) -> Option<ShowClick> {
        if !self.show_is_plain() {
            return None;
        }
        let target = self.link_at(x, y)?;
        Some(match target {
            LinkTarget::Address(address) => ShowClick::Open(address),
            LinkTarget::Slide(index) => ShowClick::Moved(self.show_jump(index)),
            LinkTarget::Next => ShowClick::Moved(self.show_link_next()),
            LinkTarget::Previous => ShowClick::Moved(self.show_link_previous()),
            LinkTarget::First => ShowClick::Moved(self.show_first()),
            LinkTarget::Last => ShowClick::Moved(self.show_last()),
            LinkTarget::EndShow => {
                self.end_show();
                ShowClick::Moved(ShowMove::Ended)
            }
            LinkTarget::MissingSlide | LinkTarget::Other(_) => ShowClick::Ignored,
        })
    }

    /// "Next slide": the next slide that is not hidden, from its first step
    /// and without a transition (the remaining steps of this slide are not
    /// played); the end of the show (or its end screen) after the last.
    fn show_link_next(&mut self) -> ShowMove {
        match self.next_visible() {
            Some(index) => self.show_jump(index),
            None => self.show_finish(),
        }
    }

    /// "Previous slide": the previous slide that is not hidden, from its first
    /// step; nothing on the first.
    fn show_link_previous(&mut self) -> ShowMove {
        match self.previous_visible() {
            Some(index) => self.show_jump(index),
            None => ShowMove::Nothing,
        }
    }

    /// Whether the show keeps the shape at `index` of the current slide out of
    /// sight (an entrance that has not played, an exit that has): it is not
    /// there to be clicked.
    pub(super) fn show_hides_shape(&self) -> impl Fn(usize) -> bool + use<> {
        let look = if self.presenting {
            self.show_look_now()
        } else {
            None
        };
        move |index| {
            look.as_ref()
                .and_then(|look| look.get(&index))
                .and_then(|shape| shape.whole)
                .is_some_and(|part| part.alpha <= 0.0)
        }
    }
}
