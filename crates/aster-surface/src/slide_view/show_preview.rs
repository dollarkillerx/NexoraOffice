//! Pictures of what the show does next, for the presenter's view: the
//! current slide with its next step played, the next slide as it first
//! appears, and any slide as a thumbnail. None of them touches the show.

use std::sync::Arc;

use super::SlideView;
use super::show_look::look_of_in;

/// What a move forward in the show would bring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShowNext {
    /// The next step of the slide on screen (an effect or several).
    Step,
    /// The next slide that is not hidden (its index).
    Slide(usize),
    /// Nothing: the last slide is done; the end of the show follows.
    End,
}

/// The ages of `played` steps that are all over (see `look_of_in`).
fn settled(played: usize) -> Vec<f64> {
    vec![f64::INFINITY; played]
}

/// A picture: its size in pixels and straight RGBA bytes.
pub type Picture = (u16, u16, Vec<u8>);

impl SlideView {
    /// What a move forward would bring now; `None` when no show runs.
    pub fn show_next_up(&self) -> Option<ShowNext> {
        // A preview of effects is not a show: it has no next step or slide.
        if !self.is_running_show() {
            return None;
        }
        if self.show.ended {
            return Some(ShowNext::End);
        }
        if self.show.played < self.show.steps.len() {
            return Some(ShowNext::Step);
        }
        Some(self.next_visible().map_or(ShowNext::End, ShowNext::Slide))
    }

    /// Whether a show runs that is not a preview of effects
    /// ([`is_previewing_effects`](Self::is_previewing_effects)): what the
    /// presenter view is for.
    pub fn is_running_show(&self) -> bool {
        self.presenting && self.show.preview.is_none()
    }

    /// The size a slide gets when it is fitted into `max_w` by `max_h`
    /// pixels (at least 1 by 1).
    pub fn fitted_size(&self, max_w: u16, max_h: u16) -> (u16, u16) {
        let (w, h) = self.presentation.size;
        let (w, h) = (w.max(1) as f64, h.max(1) as f64);
        let fit = (f64::from(max_w.max(1)) / w).min(f64::from(max_h.max(1)) / h);
        let width = (w * fit).round().clamp(1.0, f64::from(max_w.max(1)));
        let height = (h * fit).round().clamp(1.0, f64::from(max_h.max(1)));
        (width as u16, height as u16)
    }

    /// The picture of what [`show_next_up`](Self::show_next_up) says, fitted
    /// into `max_w` by `max_h`. `None` for the end and when no show runs.
    pub fn render_show_next(&mut self, max_w: u16, max_h: u16) -> Option<Picture> {
        let size = self.presentation.size;
        let (index, look) = match self.show_next_up()? {
            ShowNext::End => return None,
            ShowNext::Step => {
                let slide = self.presentation.slides.get(self.current)?;
                let played = self.show.played + 1;
                let look = look_of_in(slide, size, &self.show.steps, played, &settled(played));
                (self.current, look)
            }
            ShowNext::Slide(index) => {
                let slide = self.presentation.slides.get(index)?;
                let steps = slide.playable_steps();
                (index, look_of_in(slide, size, &steps, 0, &[]))
            }
        };
        let (w, h) = self.fitted_size(max_w, max_h);
        self.show.next_look = (!look.is_empty()).then(|| Arc::new(look));
        let bytes = self.render_slide_image(index, w, h);
        self.show.next_look = None;
        bytes.map(|bytes| (w, h, bytes))
    }

    /// Slide `index` as it ends, fitted into `max_w` by `max_h`.
    pub fn render_thumbnail(&mut self, index: usize, max_w: u16, max_h: u16) -> Option<Picture> {
        let (w, h) = self.fitted_size(max_w, max_h);
        self.render_slide_image(index, w, h).map(|b| (w, h, b))
    }

    /// Whether slide `index` is hidden (the show skips it).
    pub fn slide_is_hidden(&self, index: usize) -> bool {
        self.presentation
            .slides
            .get(index)
            .is_some_and(|slide| slide.hidden)
    }
}

#[cfg(test)]
#[path = "show_preview_tests.rs"]
mod tests;
