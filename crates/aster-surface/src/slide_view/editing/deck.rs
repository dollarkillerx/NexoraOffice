//! The deck from the view: several slides selected in the strip and the
//! commands that act on them, the background of slides, the slide size, the
//! date, footer and slide number, and slides copied into another
//! presentation.
//!
//! # Several slides
//!
//! The strip selects a set of slides; the current slide is always one of
//! them. [`SlideView::select_slide`] with [`SlideSelect::Toggle`] (Cmd or
//! Ctrl click) adds a slide or takes it out, with [`SlideSelect::Range`]
//! (Shift click) selects from the slide the last plain click or move
//! started at to the one clicked; [`SlideView::select_all_slides`] (Cmd+A
//! with the strip in focus) and [`SlideView::extend_slide_selection`]
//! (Shift+Up or Down) do the same from the keyboard. Showing another slide
//! with `go_to`, an undo or a redo leaves the current slide selected alone.
//! Delete, duplicate, hide, copy, cut, change layout, set background and
//! the drag that moves slides act on every selected slide as one step.

use std::sync::Arc;

use aster_slides::clip::{ClipLayout, SlideClip, SlidePaste};
use aster_slides::deck::{BackgroundFill, SizeScale, set_background, set_hide_background_graphics};
use aster_slides::fields::Date;
use aster_slides::footers::{self, FooterOptions, FooterOutcome, FooterScope};
use aster_slides::import::import_slide;
use aster_slides::{Fill, Presentation, Slide};

use crate::slide_view::SlideView;

/// How a click in the strip changes the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlideSelect {
    /// That slide alone, and it is shown.
    Only,
    /// Add the slide, or take it out when it is selected (Cmd or Ctrl).
    Toggle,
    /// From the anchor to the slide (Shift).
    Range,
}

/// What a slide's background is.
#[derive(Clone, Debug, PartialEq)]
pub enum BackgroundState {
    /// The slide has none of its own: its layout's shows.
    Inherited,
    /// A background of its own (`None`: nothing is drawn).
    Own(Option<Fill>),
}

/// Whether bytes are a picture the saver can write as a media part.
fn is_picture(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG") || bytes.starts_with(b"\xFF\xD8") || bytes.starts_with(b"GIF8")
}

fn copy_of(slide: &Slide) -> Slide {
    let mut copy = slide.clone();
    // The copy is a slide of its own: links to the original stay with the
    // original, and the copy gets an id when it enters the deck.
    copy.id = 0;
    if let Some(source) = &copy.source {
        let mut source = (**source).clone();
        source.copy = true;
        copy.source = Some(Arc::new(source));
    }
    copy
}

impl SlideView {
    // --- Selection in the strip ---

    /// The slides selected in the strip, ascending; the current slide is
    /// one of them.
    pub fn selected_slides(&self) -> Vec<usize> {
        let count = self.count();
        let mut out: Vec<usize> = self
            .slides_selected
            .iter()
            .copied()
            .filter(|&i| i < count)
            .collect();
        if self.current < count && !out.contains(&self.current) {
            out.push(self.current);
            out.sort_unstable();
        }
        out
    }

    /// How many slides are selected in the strip.
    pub fn selected_slide_count(&self) -> usize {
        self.selected_slides().len()
    }

    /// Whether slide `index` is selected in the strip.
    pub fn is_slide_selected(&self, index: usize) -> bool {
        self.selected_slides().contains(&index)
    }

    /// The current slide selected alone.
    /// After an undo of the step at `at`: the slides the strip had selected
    /// when that step began, as far as they are still there.
    pub(super) fn restore_strip(&mut self, at: usize) {
        let Some(place) = self.history.strips.iter().position(|(k, _)| *k == at) else {
            return;
        };
        let slides = self.history.strips[place].1.clone();
        let count = self.count();
        let slides: Vec<usize> = slides.into_iter().filter(|&i| i < count).collect();
        if slides.len() > 1 {
            self.set_slide_selection(&slides);
        }
    }

    pub(in crate::slide_view) fn reset_slide_selection(&mut self) {
        self.slides_selected.clear();
        if self.current < self.count() {
            self.slides_selected.insert(self.current);
        }
        self.slide_anchor = self.current;
    }

    pub(in crate::slide_view) fn set_slide_selection(&mut self, slides: &[usize]) {
        self.slides_selected = slides.iter().copied().collect();
        self.slides_selected.insert(self.current);
        self.slide_anchor = slides.first().copied().unwrap_or(self.current);
        self.touch();
    }

    /// Change the selection of slides by a click on slide `index`. Returns
    /// whether the selection or the current slide changed.
    pub fn select_slide(&mut self, index: usize, mode: SlideSelect) -> bool {
        if index >= self.count() {
            return false;
        }
        self.commit_preedit();
        let before = (self.current, self.selected_slides());
        match mode {
            SlideSelect::Only => {
                self.show_slide(index);
                self.reset_slide_selection();
            }
            SlideSelect::Toggle => {
                let mut set = self.selected_slides();
                if let Some(at) = set.iter().position(|&i| i == index) {
                    if set.len() == 1 {
                        return false;
                    }
                    set.remove(at);
                    if index == self.current {
                        // The slide nearest below the one taken out, else
                        // above, is shown.
                        let next = set
                            .iter()
                            .copied()
                            .find(|&i| i > index)
                            .or_else(|| set.last().copied())
                            .unwrap_or(0);
                        self.show_slide(next);
                    }
                } else {
                    set.push(index);
                    set.sort_unstable();
                    self.show_slide(index);
                    self.slide_anchor = index;
                }
                self.slides_selected = set.into_iter().collect();
                self.slides_selected.insert(self.current);
            }
            SlideSelect::Range => {
                let anchor = self.slide_anchor.min(self.count() - 1);
                let (low, high) = (anchor.min(index), anchor.max(index));
                self.show_slide(index);
                self.slides_selected = (low..=high).collect();
                self.slide_anchor = anchor;
            }
        }
        self.touch();
        before != (self.current, self.selected_slides())
    }

    /// Select every slide (the current one stays current).
    pub fn select_all_slides(&mut self) -> bool {
        if self.count() == 0 {
            return false;
        }
        self.commit_preedit();
        let was = self.selected_slides().len();
        self.slides_selected = (0..self.count()).collect();
        self.slide_anchor = 0;
        self.touch();
        was != self.count()
    }

    /// Shift+Down (`forward`) or Shift+Up: extend the selection by the next
    /// slide, which becomes the current one. `false` at the end of the
    /// deck.
    pub fn extend_slide_selection(&mut self, forward: bool) -> bool {
        let count = self.count();
        if count == 0 {
            return false;
        }
        let next = if forward {
            if self.current + 1 >= count {
                return false;
            }
            self.current + 1
        } else {
            if self.current == 0 {
                return false;
            }
            self.current - 1
        };
        self.select_slide(next, SlideSelect::Range)
    }

    // --- Commands on the selected slides ---

    /// Change each selected slide with `f` (given the slide and its place)
    /// in one step of the history. `f` returns whether it changed the slide.
    pub(in crate::slide_view) fn edit_slides(
        &mut self,
        f: impl Fn(&mut Slide, usize) -> bool,
    ) -> bool {
        self.commit_preedit();
        let targets = self.selected_slides();
        if targets.len() <= 1 {
            let index = self.current;
            return self.edit(None, |slide, _, _| f(slide, index));
        }
        let changed = self.edit_deck(|slides, _| {
            let mut any = false;
            for &i in &targets {
                if let Some(slide) = slides.get_mut(i) {
                    any |= f(slide, i);
                }
            }
            any
        });
        if changed {
            self.set_slide_selection(&targets);
        }
        changed
    }

    /// Delete the selected slides (all of them too, as for the last slide).
    pub(super) fn delete_slides(&mut self) -> bool {
        let targets = self.selected_slides();
        self.edit_deck(|slides, current| {
            if targets.is_empty() || targets.iter().any(|&i| i >= slides.len()) {
                return false;
            }
            for &i in targets.iter().rev() {
                slides.remove(i);
            }
            *current = targets[0].min(slides.len().saturating_sub(1));
            true
        })
    }

    /// A copy of each selected slide, as a block after the last of them,
    /// selected.
    pub(super) fn duplicate_slides(&mut self) -> bool {
        let targets = self.selected_slides();
        let mut first = 0;
        let changed = self.edit_deck(|slides, current| {
            let Some(&last) = targets.last() else {
                return false;
            };
            if last >= slides.len() {
                return false;
            }
            let copies: Vec<Slide> = targets.iter().map(|&i| copy_of(&slides[i])).collect();
            first = last + 1;
            slides.splice(last + 1..last + 1, copies);
            *current = last + 1;
            true
        });
        if changed && targets.len() > 1 {
            let copies: Vec<usize> = (first..first + targets.len()).collect();
            self.set_slide_selection(&copies);
        }
        changed
    }

    /// Move the selected slides, in their order, to the gap before slide
    /// `slot` (as `drop_slot` counts, in the deck as it is). `false` when
    /// that is where they are.
    pub fn move_selected_slides(&mut self, slot: usize) -> bool {
        let targets = self.selected_slides();
        if targets.is_empty() || slot > self.count() {
            return false;
        }
        // Where they end up: after the slides before `slot` that stay.
        let staying_before = (0..slot).filter(|i| !targets.contains(i)).count();
        let contiguous = targets.windows(2).all(|w| w[1] == w[0] + 1);
        if contiguous && targets[0] == staying_before {
            return false;
        }
        let n = targets.len();
        let changed = self.edit_deck(|slides, current| {
            let mut moved = Vec::with_capacity(n);
            for &i in targets.iter().rev() {
                moved.push(slides.remove(i));
            }
            moved.reverse();
            slides.splice(staying_before..staying_before, moved);
            *current = staying_before;
            true
        });
        if changed {
            let moved: Vec<usize> = (staying_before..staying_before + n).collect();
            self.set_slide_selection(&moved);
        }
        changed
    }

    // --- Background ---

    /// Whether a background can be set: there is a slide.
    pub fn can_set_background(&self) -> bool {
        self.count() > 0
    }

    /// Whether the current slide has a background of its own.
    pub fn background_state(&self) -> BackgroundState {
        match self.presentation.slides.get(self.current) {
            Some(slide) if slide.background_own => BackgroundState::Own(slide.background.clone()),
            _ => BackgroundState::Inherited,
        }
    }

    fn background_fill_ok(fill: &BackgroundFill) -> bool {
        match fill {
            BackgroundFill::Layout => true,
            BackgroundFill::Picture(bytes) => is_picture(bytes) && fill.fill().is_some(),
            other => other.fill().is_some(),
        }
    }

    /// Give the selected slides this background (a colour, a gradient of two
    /// stops or more, a picture of the given PNG, JPEG or GIF bytes, or
    /// their layout's again). One step. `false` when nothing changed, or
    /// the fill cannot be drawn.
    pub fn set_background(&mut self, fill: BackgroundFill) -> bool {
        if !self.can_set_background() || !Self::background_fill_ok(&fill) {
            return false;
        }
        let layouts = self.presentation.layouts.clone();
        self.edit_slides(move |slide, _| {
            let layout = slide.layout.and_then(|l| layouts.get(l));
            set_background(slide, layout, &fill)
        })
    }

    /// Give every slide this background. Masters and layouts keep theirs.
    pub fn set_background_all(&mut self, fill: BackgroundFill) -> bool {
        if !self.can_set_background() || !Self::background_fill_ok(&fill) {
            return false;
        }
        let layouts = self.presentation.layouts.clone();
        self.edit_deck(|slides, _| {
            let mut any = false;
            for slide in slides.iter_mut() {
                let layout = slide.layout.and_then(|l| layouts.get(l));
                any |= set_background(slide, layout, &fill);
            }
            any
        })
    }

    /// Whether the current slide hides the graphics of its layout.
    pub fn hides_background_graphics(&self) -> bool {
        self.presentation
            .slides
            .get(self.current)
            .is_some_and(|s| s.hide_background_graphics)
    }

    /// Hide or show the layout's and master's graphics on the selected
    /// slides. One step. `false` when they all already were so.
    pub fn set_hide_background_graphics(&mut self, hide: bool) -> bool {
        if self.count() == 0 {
            return false;
        }
        let layouts = self.presentation.layouts.clone();
        let changed = self.edit_slides(move |slide, _| {
            let layout = slide.layout.and_then(|l| layouts.get(l));
            set_hide_background_graphics(slide, layout, hide)
        });
        if changed {
            // Shape indexes moved.
            self.selection = crate::slide_view::editing::Selection::None;
        }
        changed
    }

    // --- Slide size ---

    /// The slide size, EMU.
    pub fn slide_size(&self) -> (i64, i64) {
        self.presentation.size
    }

    /// Whether the slide size can be changed to `width` by `height` EMU:
    /// within PowerPoint's limits (914,400 to 51,206,400 each way) and not
    /// the size it is.
    pub fn can_set_slide_size(&self, width: i64, height: i64) -> bool {
        Presentation::is_valid_size((width, height)) && (width, height) != self.presentation.size
    }

    /// Change the slide size, scaling or keeping the content of every
    /// slide, layout and master as `scale` says (see
    /// [`aster_slides::deck`]). One step for the whole deck.
    pub fn set_slide_size(&mut self, width: i64, height: i64, scale: SizeScale) -> bool {
        if !self.can_set_slide_size(width, height) {
            return false;
        }
        let changed =
            self.edit_whole(|presentation| presentation.set_slide_size((width, height), scale));
        if changed {
            self.forget(None);
        }
        changed
    }

    // --- Date, footer and slide number ---

    /// Today as date fields show it: the date set with
    /// [`SlideView::set_today`], else the system's (UTC).
    pub(in crate::slide_view) fn today_date(&self) -> Date {
        self.today.unwrap_or_else(Date::today)
    }

    /// What date and time fields show now (see
    /// [`aster_slides::fields`]).
    pub(in crate::slide_view) fn field_clock(&self) -> aster_slides::fields::Clock<'_> {
        aster_slides::fields::Clock {
            date: self.today_date(),
            time: self.clock_time,
            words: self.date_words.as_deref(),
        }
    }

    /// Tell the view the time of day where the user is, for the date and
    /// time formats that show it (8 to 13). Without it they show what the
    /// file cached. The slides are drawn again with the new time; call it
    /// when the minute changes (the second, for formats 9, 11 and 13).
    pub fn set_clock(&mut self, hour: u32, minute: u32, second: u32) {
        let time = aster_slides::fields::Time {
            hour: hour.min(23),
            minute: minute.min(59),
            second: second.min(59),
        };
        if self.clock_time != Some(time) {
            self.clock_time = Some(time);
            self.forget(None);
        }
    }

    /// Give the view the names of months and weekdays of a language, for the
    /// date formats that spell them (2 to 7); English is built in. `None`
    /// takes them away. The words are used for fields of that language with
    /// English word order: the window should give a language only when that
    /// reads right. A table that is not twelve months, twelve short months
    /// and seven weekdays is refused (`false`).
    pub fn set_date_words(&mut self, words: Option<aster_slides::fields::DateWords>) -> bool {
        let words = match words {
            Some(words)
                if words.months.len() == 12
                    && words.months_short.len() == 12
                    && words.weekdays.len() == 7 =>
            {
                Some(std::sync::Arc::new(words))
            }
            Some(_) => return false,
            None => None,
        };
        if self.date_words != words {
            self.date_words = words;
            self.forget(None);
        }
        true
    }

    /// Tell the view today's date where the user is (the system's is UTC).
    pub fn set_today(&mut self, year: i32, month: u32, day: u32) {
        self.today = Some(Date { year, month, day });
        self.forget(None);
    }

    /// The date, footer and slide number of the current slide, as the dialog
    /// shows them.
    pub fn footer_options(&self) -> FooterOptions {
        self.presentation
            .slides
            .get(self.current)
            .map(|s| footers::options_of(s, self.presentation.show_special_on_title))
            .unwrap_or_default()
    }

    /// Whether footers can be set: there is a slide.
    pub fn can_set_footers(&self) -> bool {
        self.count() > 0
    }

    /// Put these options on the slides of `scope`: the placeholders are
    /// added, changed and removed (see [`aster_slides::footers`]). One step.
    /// The outcome counts the slides that changed, the placeholders a
    /// layout could not give and the title slides left alone; with no slide
    /// changed there is no step.
    pub fn set_footers(&mut self, options: &FooterOptions, scope: FooterScope) -> FooterOutcome {
        if self.count() == 0 {
            return FooterOutcome::default();
        }
        let targets: Vec<usize> = match scope {
            FooterScope::Current => vec![self.current],
            FooterScope::Selected => self.selected_slides(),
            FooterScope::All => (0..self.count()).collect(),
        };
        let today = self.today_date();
        let mut seed = self.field_seed;
        let mut outcome = FooterOutcome::default();
        let options = options.clone();
        let changed = self.edit_whole(|presentation| {
            let layouts = presentation.layouts.clone();
            let first = presentation.first_slide_number;
            let mut any = false;
            for &i in &targets {
                let Some(slide) = presentation.slides.get_mut(i) else {
                    continue;
                };
                let layout = slide.layout.and_then(|l| layouts.get(l));
                let done =
                    footers::apply(slide, layout, &options, i as u32 + first, today, &mut seed);
                outcome.slides += usize::from(done.changed);
                outcome.missing += done.missing;
                outcome.title_slides += usize::from(done.skipped_title);
                any |= done.changed;
            }
            let show = !options.skip_title_slide;
            if presentation.show_special_on_title != show {
                presentation.show_special_on_title = show;
                any = true;
            }
            any
        });
        self.field_seed = seed;
        if changed {
            self.selection = crate::slide_view::editing::Selection::None;
        }
        outcome
    }

    // --- Copying slides ---

    /// Whether [`SlideView::copy_slides`] has slides to take.
    pub fn can_copy_slide(&self) -> bool {
        self.current < self.count()
    }

    /// The selected slides as a clip for the window's clipboard; with `cut`
    /// they are deleted (one step).
    pub fn copy_slides(&mut self, cut: bool) -> Option<SlideClip> {
        self.commit_preedit();
        let targets = self.selected_slides();
        if targets.is_empty() {
            return None;
        }
        let presentation = &self.presentation;
        let slides: Vec<Slide> = targets
            .iter()
            .filter_map(|&i| presentation.slides.get(i).cloned())
            .collect();
        let layouts: Vec<Option<ClipLayout>> = slides
            .iter()
            .map(|s| {
                s.layout
                    .and_then(|l| presentation.layouts.get(l))
                    .map(ClipLayout::of)
            })
            .collect();
        let clip = SlideClip::new(slides, self.clip_id(), layouts, presentation.size);
        if cut {
            self.delete_slides();
        }
        Some(clip)
    }

    /// The first selected slide as a clip (see [`SlideView::copy_slides`]).
    pub fn copy_slide(&mut self, cut: bool) -> Option<SlideClip> {
        self.copy_slides(cut)
    }

    /// Whether the clip's slides can be pasted here: into their own
    /// presentation always, into another when it has a layout to put them
    /// on.
    pub fn can_paste_slide(&self, clip: &SlideClip) -> bool {
        !clip.slides.is_empty()
            && (clip.from_view == self.clip_id() || !self.presentation.layouts.is_empty())
    }

    /// Paste the clip's slides after the current one and select them. Into
    /// the presentation they came from they are copies of their parts; into
    /// another they are new slides on the layouts there that match theirs
    /// (see [`aster_slides::import`]), with what cannot be written there
    /// counted in [`SlidePaste::left_out`].
    pub fn paste_slides(&mut self, clip: &SlideClip) -> SlidePaste {
        self.commit_preedit();
        if !self.can_paste_slide(clip) {
            return SlidePaste::default();
        }
        let mut left_out = 0;
        let slides: Vec<Slide> = if clip.from_view == self.clip_id() {
            clip.slides.iter().map(copy_of).collect()
        } else {
            let today = self.today_date();
            let mut seed = self.field_seed;
            let at = if self.count() == 0 {
                0
            } else {
                self.current + 1
            };
            let first = self.presentation.first_slide_number;
            let mut out = Vec::new();
            for (n, slide) in clip.slides.iter().enumerate() {
                let from = clip.layouts.get(n).and_then(|l| l.as_ref());
                if let Some(done) = import_slide(
                    slide,
                    from,
                    clip.size,
                    &self.presentation,
                    (at + n) as u32 + first,
                    today,
                    &mut seed,
                ) {
                    left_out += done.left_out;
                    // The slides its links named are not in this
                    // presentation.
                    let mut slide = done.slide;
                    slide.id = 0;
                    aster_slides::link::drop_slide_links(&mut slide);
                    out.push(slide);
                }
            }
            self.field_seed = seed;
            out
        };
        let pasted = slides.len();
        if pasted == 0 {
            return SlidePaste::default();
        }
        let mut at = 0;
        let changed = self.edit_deck(|deck, current| {
            at = if deck.is_empty() { 0 } else { *current + 1 };
            let at_clamped = at.min(deck.len());
            deck.splice(at_clamped..at_clamped, slides);
            at = at_clamped;
            *current = at;
            true
        });
        if !changed {
            return SlidePaste::default();
        }
        let range: Vec<usize> = (at..at + pasted).collect();
        self.set_slide_selection(&range);
        SlidePaste { pasted, left_out }
    }

    /// Paste the clip's slides (see [`SlideView::paste_slides`]); whether
    /// any went in.
    pub fn paste_slide(&mut self, clip: &SlideClip) -> bool {
        self.paste_slides(clip).pasted > 0
    }
}
