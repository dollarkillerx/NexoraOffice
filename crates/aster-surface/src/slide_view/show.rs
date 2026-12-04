//! The slide show: steps, transitions, timings and the keys of a show.
//!
//! The view does not read a clock. The window tells it the time with
//! [`SlideView::show_tick`] (milliseconds from any fixed start, rising) before
//! every key or click it passes on and on every frame; until the first tick
//! of a show the view is "unclocked" and plays nothing in time: transitions
//! and the fades of entrances are left out (the slide is simply in its
//! state after each step), and timings do nothing.
//!
//! What a show draws, per slide: the slide's own picture with the shapes
//! that have not been shown yet (entrance effects of the main sequence of
//! `p:timing`) left out, the ones that have gone (exit effects) left out,
//! and the shapes of the step being played in the middle of their effect.
//! Real effects: appear and disappear, fade, fly in and out (from a side),
//! wipe (from a side) and zoom; every other entrance or exit is drawn as a
//! fade, emphasis and motion paths do nothing visible. An effect on
//! paragraphs is a fade of those paragraphs, whatever its preset. Effects
//! on a group (named by the id of its `p:grpSp`) apply to every shape in it:
//! they hide and show them together; a fly in, wipe or zoom moves each
//! shape by its own frame, not the group's.
//!
//! The show never changes the presentation: it makes no undo step and does
//! not set the modified flag.

use std::collections::HashMap;
use std::sync::Arc;

use aster_slides::show::MAX_DURATION_MS;
use aster_slides::{Effect, EffectClass, Step, TransitionKind};
use vello_cpu::kurbo::{Affine, Rect, Shape as _};

use super::show_transition::{Plan, compose_in, plan};
use super::{LaidPara, SlideView};

/// What the screen is blanked with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blank {
    Black,
    White,
}

/// What a key or a click did to the show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShowMove {
    /// Nothing: the key means nothing in a show, or there was nowhere to
    /// go.
    Nothing,
    /// A step played, a transition finished, a blank screen came back, or
    /// digits were typed: draw again.
    Stepped,
    /// Another slide (index) is shown.
    Slide(usize),
    /// The black "end of show" screen is up; one more advance ends.
    EndScreen,
    /// The show is over (`is_presenting` is false now).
    Ended,
}

/// What a click in the show did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShowClick {
    Moved(ShowMove),
    /// A link to an address the window may open (`http`, `https`, `mailto`).
    Open(String),
    /// A click that does nothing (the slide does not advance on a click).
    Ignored,
}

/// What the window's overlay shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShowStatus {
    /// The slide on screen, counted from 1, and how many there are.
    pub slide: usize,
    pub slides: usize,
    /// Steps played on it, and how many it has.
    pub step: usize,
    pub steps: usize,
    /// Milliseconds since the show started, as told by `show_tick`.
    pub elapsed_ms: u64,
    pub blank: Option<Blank>,
    /// The black screen after the last slide.
    pub ended: bool,
    /// Digits typed for a jump, to show.
    pub digits: String,
}

/// One part of a shape (or all of it) in the middle of an effect.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Part {
    pub alpha: f32,
    /// Flying in from the sides of this bit set (1 top, 2 right, 4 bottom,
    /// 8 left), this far (1 all the way) from its place.
    pub fly: Option<(u32, f32)>,
    /// Wiped in from this side, this far.
    pub wipe: Option<(u32, f32)>,
    pub zoom: Option<f32>,
}

impl Part {
    const HIDDEN: Part = Part {
        alpha: 0.0,
        fly: None,
        wipe: None,
        zoom: None,
    };
}

/// How the effects have left one shape: the whole of it, and ranges of its
/// paragraphs.
#[derive(Clone, Debug, Default)]
pub(super) struct ShapeLook {
    pub whole: Option<Part>,
    pub paragraphs: Vec<((u32, u32), Part)>,
}

pub(super) type ShowLook = HashMap<usize, ShapeLook>;

/// A transition being played.
struct Playing {
    plan: Plan,
    started: u64,
    duration: u64,
    /// The pictures, straight RGBA: of what was on screen, and of the new
    /// slide as it first appears (made when the first frame is drawn).
    from: Vec<u8>,
    to: Option<Vec<u8>>,
}

pub(super) struct ShowState {
    clocked: bool,
    now: u64,
    started: u64,
    use_timings: bool,
    end_screen: bool,
    pub(super) steps: Vec<Step>,
    /// Steps started on the current slide.
    pub(super) played: usize,
    step_started: u64,
    /// No effect is in the middle of its time.
    settled: bool,
    /// When everything on the slide had finished (for its own timing).
    ready_at: u64,
    /// May go on by itself when its time is up.
    auto_ok: bool,
    blank: Option<Blank>,
    pub(super) ended: bool,
    transition: Option<Playing>,
    digits: String,
    /// Something was done in the show: a step, a slide, a jump.
    moved: bool,
    pub(super) look: Option<Arc<ShowLook>>,
    /// The look a picture of a step to come is drawn with (see
    /// `show_preview.rs`); only set while that picture is made.
    pub(super) next_look: Option<Arc<ShowLook>>,
    /// A preview of effects: the steps it plays instead of the slide's.
    pub(super) preview: Option<Arc<Vec<Step>>>,
}

impl Default for ShowState {
    fn default() -> Self {
        Self {
            clocked: false,
            now: 0,
            started: 0,
            use_timings: true,
            end_screen: false,
            steps: Vec::new(),
            played: 0,
            step_started: 0,
            settled: true,
            ready_at: 0,
            auto_ok: true,
            blank: None,
            ended: false,
            transition: None,
            digits: String::new(),
            moved: false,
            look: None,
            next_look: None,
            preview: None,
        }
    }
}

impl ShowState {
    /// Every step of the preview has played and the last one has been done
    /// for `hold_ms`.
    pub(super) fn preview_done(&self, hold_ms: u64) -> bool {
        self.clocked
            && self.settled
            && self.played >= self.steps.len()
            && self.now >= self.ready_at + hold_ms
    }
}

const MIN_TRANSITION_MS: u64 = 40;

impl SlideView {
    // --- Starting and ending ---

    /// Start the show at the first slide that is not hidden.
    pub fn start_show_from_first(&mut self) {
        let first = self
            .presentation
            .slides
            .iter()
            .position(|s| !s.hidden)
            .unwrap_or(0);
        self.go_to(first);
        self.start_show();
    }

    /// Set up the state of a show that is starting at the current slide.
    pub(super) fn begin_show(&mut self) {
        let keep = (self.show.use_timings, self.show.end_screen);
        self.show = ShowState {
            use_timings: keep.0,
            end_screen: keep.1,
            ..ShowState::default()
        };
        self.show_load_slide(true);
    }

    pub(super) fn finish_show(&mut self) {
        self.show.transition = None;
        self.show.look = None;
        self.show.blank = None;
        self.show.ended = false;
        self.show.preview = None;
    }

    /// Whether the window has the time-based parts of the show on: a slide's
    /// own timing moves on by itself. On at the start.
    pub fn set_use_timings(&mut self, on: bool) {
        self.show.use_timings = on;
    }

    pub fn use_timings(&self) -> bool {
        self.show.use_timings
    }

    /// Whether advancing past the last slide shows the black "end of show"
    /// screen first (one more advance ends). Off by default.
    pub fn set_show_end_screen(&mut self, on: bool) {
        self.show.end_screen = on;
    }

    // --- Time ---

    /// Tell the view the time, milliseconds from any fixed start. Call it
    /// before passing on a key or a click and for every frame. Returns
    /// whether the picture changed, so the frame should be drawn again; a
    /// slide whose time is up moves on (or ends the show) here.
    pub fn show_tick(&mut self, now_ms: u64) -> bool {
        if !self.presenting {
            return false;
        }
        let first = !self.show.clocked;
        self.show.now = now_ms.max(self.show.now);
        let now = self.show.now;
        if first {
            self.show.clocked = true;
            self.show.started = now;
            if !self.show.moved {
                // Set up again, now that steps start by themselves in time.
                self.show_load_slide(true);
            }
            self.show.step_started = now;
            self.show.ready_at = now;
            // The slide on screen started when the show did.
            self.show_start_auto(now);
        }
        let mut changed = first;
        if let Some(playing) = &self.show.transition {
            if now >= playing.started + playing.duration {
                let end = playing.started + playing.duration;
                self.show.transition = None;
                self.show.ready_at = end;
                self.show.step_started = end;
                self.show_start_auto(end);
            }
            self.touch();
            return true;
        }
        // Automatic steps follow their step; the slide's time starts when
        // the last step is over.
        if !self.show.settled {
            let done = self.show.step_started + step_end(&self.show.steps, self.show.played);
            if now >= done {
                self.show.settled = true;
                self.show.ready_at = done;
                changed = true;
                self.show_start_auto(done);
            } else {
                changed = true;
            }
        }
        if self.show.settled
            && self.show.use_timings
            && self.show.auto_ok
            && self.show.blank.is_none()
            && !self.show.ended
            && self.show.played >= self.show.steps.len()
            && let Some(after) = self
                .presentation
                .slides
                .get(self.current)
                .and_then(|s| s.transition.as_ref())
                .and_then(|t| t.after_ms)
            && now >= self.show.ready_at + u64::from(after)
        {
            self.show_next_at(now);
            return true;
        }
        if self.preview_over() {
            return true;
        }
        if changed {
            self.touch();
        }
        changed
    }

    /// Whether frames are running: a transition or an effect is playing.
    /// While it is, tick about every 16 milliseconds; otherwise a slower
    /// tick (a few times a second) is enough for the elapsed time and for
    /// timings.
    pub fn show_animating(&self) -> bool {
        self.presenting && (self.show.transition.is_some() || !self.show.settled)
    }

    /// When the next steps are `auto`, start them as the previous ended.
    fn show_start_auto(&mut self, at: u64) {
        while self.show.settled
            && self
                .show
                .steps
                .get(self.show.played)
                .is_some_and(|step| step.auto)
            && self.show.clocked
        {
            self.show.played += 1;
            self.show.step_started = at;
            self.show.settled = false;
            let done = at + step_end(&self.show.steps, self.show.played);
            if self.show.now >= done {
                self.show.settled = true;
                self.show.ready_at = done;
            }
        }
        self.touch();
    }

    // --- Moving ---

    /// Make the slide at `current` the one on screen: its steps, at the
    /// start (`forward`) or after the last (going back).
    pub(super) fn show_load_slide(&mut self, forward: bool) {
        let steps = match &self.show.preview {
            Some(steps) => steps.to_vec(),
            None => self
                .presentation
                .slides
                .get(self.current)
                .map(|slide| slide.playable_steps())
                .unwrap_or_default(),
        };
        self.show.played = if forward { 0 } else { steps.len() };
        self.show.steps = steps;
        self.show.settled = true;
        self.show.auto_ok = forward;
        self.show.digits.clear();
        self.show.step_started = self.show.now;
        self.show.ready_at = self.show.now;
        if !self.show.clocked {
            // Without time everything is as it is after its step; steps that
            // start by themselves have played.
            while self
                .show
                .steps
                .get(self.show.played)
                .is_some_and(|step| step.auto)
            {
                self.show.played += 1;
            }
        }
        self.touch();
    }

    /// Show slide `index`. `play` gives it its transition (moving forward).
    fn show_enter(&mut self, index: usize, forward: bool, play: bool) {
        let transition = self
            .presentation
            .slides
            .get(index)
            .and_then(|s| s.transition.clone())
            .filter(|t| t.kind != TransitionKind::Cut);
        let playing = (play && forward && self.show.clocked)
            .then_some(transition)
            .flatten();
        let from = playing.is_some().then(|| self.show_snapshot_current());
        self.go_to(index);
        self.show_load_slide(forward);
        self.show.blank = None;
        self.show.ended = false;
        self.show.ready_at = self.show.now;
        if let (Some(transition), Some(from)) = (playing, from) {
            let duration =
                u64::from(transition.duration_ms.min(MAX_DURATION_MS)).max(MIN_TRANSITION_MS);
            self.show.transition = Some(Playing {
                plan: plan(&transition),
                started: self.show.now,
                duration,
                from,
                to: None,
            });
        } else {
            self.show.transition = None;
            let now = self.show.now;
            self.show_start_auto(now);
        }
        self.touch();
    }

    /// Nothing sits between the click and the slide: no transition playing,
    /// no blank screen, not the end screen.
    pub(super) fn show_is_plain(&self) -> bool {
        self.show.transition.is_none() && self.show.blank.is_none() && !self.show.ended
    }

    /// Past the last slide: the end screen if it is on, else the end.
    pub(super) fn show_finish(&mut self) -> ShowMove {
        self.show.moved = true;
        if self.show.end_screen {
            self.show.ended = true;
            self.touch();
            ShowMove::EndScreen
        } else {
            self.end_show();
            ShowMove::Ended
        }
    }

    /// The next slide that is not hidden after the current one.
    pub(super) fn next_visible(&self) -> Option<usize> {
        let slides = &self.presentation.slides;
        (self.current + 1..slides.len()).find(|&i| !slides[i].hidden)
    }

    pub(super) fn previous_visible(&self) -> Option<usize> {
        let slides = &self.presentation.slides;
        (0..self.current).rev().find(|&i| !slides[i].hidden)
    }

    /// The slide a forward move would show next, for the presenter view.
    pub fn show_next_slide(&self) -> Option<usize> {
        self.presenting.then(|| self.next_visible()).flatten()
    }

    /// Finish a transition at once.
    fn show_finish_transition(&mut self) -> bool {
        let Some(playing) = self.show.transition.take() else {
            return false;
        };
        let end = playing.started + playing.duration;
        self.show.ready_at = end.max(self.show.now);
        self.show.step_started = self.show.now;
        let now = self.show.now;
        self.show_start_auto(now);
        true
    }

    /// Forward: finish a transition, bring back a blanked screen, play the
    /// next step, else the next slide (with its transition), else the end.
    pub fn show_next(&mut self) -> ShowMove {
        if !self.presenting {
            return ShowMove::Nothing;
        }
        let now = self.show.now;
        self.show_next_at(now)
    }

    fn show_next_at(&mut self, now: u64) -> ShowMove {
        if self.show.preview.is_some() {
            // A preview is not a show to go through.
            self.end_show();
            return ShowMove::Ended;
        }
        self.show.moved = true;
        if self.show_finish_transition() {
            return ShowMove::Stepped;
        }
        if self.show.blank.take().is_some() {
            self.touch();
            return ShowMove::Stepped;
        }
        if self.show.ended {
            self.end_show();
            return ShowMove::Ended;
        }
        if self.show.played < self.show.steps.len() {
            self.show.played += 1;
            self.show.step_started = now;
            self.show.settled =
                !self.show.clocked || step_end(&self.show.steps, self.show.played) == 0;
            self.show.ready_at = now;
            self.show_start_auto(now);
            self.touch();
            return ShowMove::Stepped;
        }
        match self.next_visible() {
            Some(index) => {
                self.show_enter(index, true, true);
                ShowMove::Slide(index)
            }
            None if self.show.end_screen => {
                self.show.ended = true;
                self.touch();
                ShowMove::EndScreen
            }
            None => {
                self.end_show();
                ShowMove::Ended
            }
        }
    }

    /// Backward: finish a transition, bring back a blanked screen, take the
    /// last step back, else show the previous slide as it ended.
    pub fn show_back(&mut self) -> ShowMove {
        if !self.presenting {
            return ShowMove::Nothing;
        }
        self.show.moved = true;
        if self.show_finish_transition() {
            return ShowMove::Stepped;
        }
        if self.show.blank.take().is_some() {
            self.touch();
            return ShowMove::Stepped;
        }
        if self.show.ended {
            self.show.ended = false;
            self.show_load_slide(false);
            return ShowMove::Stepped;
        }
        if self.show.played > 0 {
            self.show.played -= 1;
            self.show.settled = true;
            self.show.auto_ok = false;
            self.touch();
            return ShowMove::Stepped;
        }
        match self.previous_visible() {
            Some(index) => {
                self.show_enter(index, false, false);
                ShowMove::Slide(index)
            }
            None => ShowMove::Nothing,
        }
    }

    /// The old interface: one step forward or back; the slide's index, and
    /// `None` when the show ended going forward or there is no slide before.
    pub fn show_step(&mut self, forward: bool) -> Option<usize> {
        let moved = if forward {
            self.show_next()
        } else {
            self.show_back()
        };
        match moved {
            ShowMove::Ended | ShowMove::Nothing => None,
            _ => Some(self.current),
        }
    }

    /// Show slide `index` (counted from 0, hidden ones too), without a
    /// transition.
    pub fn show_jump(&mut self, index: usize) -> ShowMove {
        if !self.presenting || self.count() == 0 {
            return ShowMove::Nothing;
        }
        self.show.transition = None;
        self.show.moved = true;
        let index = index.min(self.count() - 1);
        self.show_enter(index, true, false);
        ShowMove::Slide(index)
    }

    pub fn show_first(&mut self) -> ShowMove {
        let first = self
            .presentation
            .slides
            .iter()
            .position(|s| !s.hidden)
            .unwrap_or(0);
        self.show_jump(first)
    }

    pub fn show_last(&mut self) -> ShowMove {
        let last = self
            .presentation
            .slides
            .iter()
            .rposition(|s| !s.hidden)
            .unwrap_or(self.count().saturating_sub(1));
        self.show_jump(last)
    }

    /// Blank the screen with a colour, or bring the slide back (`None`). The
    /// same colour asked for again brings it back.
    pub fn show_set_blank(&mut self, blank: Option<Blank>) {
        if !self.presenting {
            return;
        }
        self.show.blank = if self.show.blank == blank {
            None
        } else {
            blank
        };
        self.touch();
    }

    pub fn show_blank(&self) -> Option<Blank> {
        self.show.blank
    }

    /// Whether the black "end of show" screen is up.
    pub fn show_ended(&self) -> bool {
        self.presenting && self.show.ended
    }

    /// Type a digit of a slide number to jump to (up to four).
    pub fn show_type_digit(&mut self, digit: char) -> bool {
        if !self.presenting || !digit.is_ascii_digit() || self.show.digits.len() >= 4 {
            return false;
        }
        self.show.digits.push(digit);
        true
    }

    /// Jump to the typed number (counted from 1). Returns what happened.
    pub fn show_commit_digits(&mut self) -> ShowMove {
        let typed = std::mem::take(&mut self.show.digits);
        match typed.parse::<usize>() {
            Ok(number) if number >= 1 => self.show_jump(number - 1),
            _ => ShowMove::Nothing,
        }
    }

    pub fn show_clear_digits(&mut self) -> bool {
        !std::mem::take(&mut self.show.digits).is_empty()
    }

    /// What the overlay says.
    pub fn show_status(&self) -> ShowStatus {
        ShowStatus {
            slide: self.current + 1,
            slides: self.count(),
            step: self.show.played,
            steps: self.show.steps.len(),
            elapsed_ms: self.show.now.saturating_sub(self.show.started),
            blank: self.show.blank,
            ended: self.show.ended,
            digits: self.show.digits.clone(),
        }
    }

    /// The speaker notes of the slide on screen.
    pub fn show_notes(&self) -> Option<&str> {
        self.presentation
            .slides
            .get(self.current)
            .and_then(|s| s.notes.as_deref())
    }

    /// A key in the show: Slint's key text. Escape ends the show; Right,
    /// Down, Page Down, Space, Return and N go on; Left, Up, Page Up,
    /// Backspace, P and Shift with Space or Return go back; Home and End go
    /// to the first and last slide; B and `.` black out, W and `,` white out
    /// (any key brings the slide back); digits then Return jump to a slide.
    pub fn show_key(&mut self, text: &str, shift: bool) -> ShowMove {
        use slint::platform::Key;
        if !self.presenting || self.is_composing() {
            return ShowMove::Nothing;
        }
        let mut chars = text.chars();
        let (Some(first), None) = (chars.next(), chars.next()) else {
            return ShowMove::Nothing;
        };
        let is = |key: Key| char::from(key) == first;
        if is(Key::Escape) {
            if self.show_clear_digits() {
                return ShowMove::Stepped;
            }
            self.end_show();
            return ShowMove::Ended;
        }
        if self.show.blank.is_some() {
            self.show.blank = None;
            self.touch();
            return ShowMove::Stepped;
        }
        if first.is_ascii_digit() {
            return if self.show_type_digit(first) {
                self.touch();
                ShowMove::Stepped
            } else {
                ShowMove::Nothing
            };
        }
        if !self.show.digits.is_empty() {
            if is(Key::Return) {
                return self.show_commit_digits();
            }
            if is(Key::Backspace) {
                self.show.digits.pop();
                self.touch();
                return ShowMove::Stepped;
            }
        }
        let back = is(Key::LeftArrow)
            || is(Key::UpArrow)
            || is(Key::PageUp)
            || is(Key::Backspace)
            || matches!(first, 'p' | 'P')
            || (shift && (first == ' ' || is(Key::Return)));
        let forward = is(Key::RightArrow)
            || is(Key::DownArrow)
            || is(Key::PageDown)
            || first == ' '
            || is(Key::Return)
            || matches!(first, 'n' | 'N');
        if back {
            self.show_back()
        } else if forward {
            self.show_next()
        } else if is(Key::Home) {
            self.show_first()
        } else if is(Key::End) {
            self.show_last()
        } else if matches!(first, 'b' | 'B' | '.') {
            self.show_set_blank(Some(Blank::Black));
            ShowMove::Stepped
        } else if matches!(first, 'w' | 'W' | ',') {
            self.show_set_blank(Some(Blank::White));
            ShowMove::Stepped
        } else {
            ShowMove::Nothing
        }
    }

    /// A click at a point of the show (physical pixels): a link under it is
    /// followed, else the show goes on.
    pub fn show_click(&mut self, x: f64, y: f64) -> ShowClick {
        if !self.presenting {
            return ShowClick::Ignored;
        }
        if let Some(click) = self.show_link_click(x, y) {
            return click;
        }
        // A slide that does not advance on a click still plays its steps.
        let advances = self
            .presentation
            .slides
            .get(self.current)
            .and_then(|s| s.transition.as_ref())
            .is_none_or(|t| t.on_click);
        if !advances
            && self.show.transition.is_none()
            && self.show.blank.is_none()
            && !self.show.ended
            && self.show.played >= self.show.steps.len()
        {
            return ShowClick::Ignored;
        }
        ShowClick::Moved(self.show_next())
    }

    // --- Pictures ---

    /// Slide `index` as it ends (every step played), `width` by `height`
    /// pixels, straight RGBA bytes; for the presenter's view of the slide
    /// to come. `None` for no such slide or a size of nothing.
    pub fn render_slide_image(&mut self, index: usize, width: u16, height: u16) -> Option<Vec<u8>> {
        if index >= self.count() || width == 0 || height == 0 {
            return None;
        }
        let page = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
        let ctx = std::mem::replace(&mut self.ctx, vello_cpu::RenderContext::new(width, height));
        let mut pixmap = vello_cpu::Pixmap::new(width, height);
        self.ctx.reset();
        self.draw_slide(index, page, false);
        self.ctx.flush();
        self.ctx.render(&mut pixmap, &mut self.resources);
        self.ctx = ctx;
        Some(pixmap.data_as_u8_slice().to_vec())
    }

    /// What is on screen now, as the bytes of the view's picture.
    fn show_snapshot_current(&mut self) -> Vec<u8> {
        self.show_paint_slide();
        self.pixmap.data_as_u8_slice().to_vec()
    }

    /// Draw the current slide in the show's state into the view's picture.
    fn show_paint_slide(&mut self) {
        let look = self.show_look_now();
        self.show.look = look;
        let (w, h) = (f64::from(self.width), f64::from(self.height));
        self.ctx.reset();
        self.ctx.set_transform(Affine::IDENTITY);
        self.ctx.set_paint(super::color([0, 0, 0, 0xff]));
        self.ctx.fill_rect(&Rect::new(0.0, 0.0, w, h));
        if self.count() > 0 {
            let page = self.page_rect();
            self.draw_slide(self.current, page, true);
        }
        self.ctx.flush();
        self.ctx.render(&mut self.pixmap, &mut self.resources);
    }

    fn fill_whole_picture(&mut self, rgb: [u8; 3]) {
        for pixel in self.pixmap.data_as_u8_slice_mut().chunks_mut(4) {
            pixel.copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
    }

    /// The view's picture while presenting.
    pub(super) fn paint_show(&mut self) {
        if let Some(blank) = self.show.blank {
            self.fill_whole_picture(match blank {
                Blank::Black => [0, 0, 0],
                Blank::White => [255, 255, 255],
            });
            return;
        }
        if self.show.ended {
            self.fill_whole_picture([0, 0, 0]);
            return;
        }
        if let Some(mut playing) = self.show.transition.take() {
            if playing.to.is_none() {
                self.show.look = self.show_look_now();
                playing.to = Some(self.show_snapshot_current());
            }
            let progress = (self.show.now.saturating_sub(playing.started)) as f32
                / playing.duration.max(1) as f32;
            let (w, h) = (u32::from(self.width), u32::from(self.height));
            // The motion and the masks are those of the slide, not of the
            // screen: a screen of another shape has bars that stay black.
            let page = self.page_rect();
            let rect = (
                page.x0.round().max(0.0) as u32,
                page.y0.round().max(0.0) as u32,
                page.width().round().max(0.0) as u32,
                page.height().round().max(0.0) as u32,
            );
            compose_in(
                playing.plan,
                progress,
                (w, h),
                rect,
                &playing.from,
                playing.to.as_deref().unwrap_or(&[]),
                self.pixmap.data_as_u8_slice_mut(),
            );
            self.show.transition = Some(playing);
            return;
        }
        self.show_paint_slide();
    }

    // --- What the steps have done to the shapes ---

    /// How the shapes look now: hidden, shown or in the middle of an effect.
    pub(super) fn show_look_now(&self) -> Option<Arc<ShowLook>> {
        let slide = self.presentation.slides.get(self.current)?;
        if self.show.steps.is_empty() {
            return None;
        }
        let elapsed = (self.show.clocked && !self.show.settled)
            .then(|| self.show.now.saturating_sub(self.show.step_started));
        let look = look_of(slide, &self.show.steps, self.show.played, elapsed);
        (!look.is_empty()).then(|| Arc::new(look))
    }

    /// Set up the drawing of a shape (or of its paragraphs) in the middle
    /// of an effect: pushes the layers it needs onto the context (their
    /// number goes to `layers`, to be popped when the shape is drawn) and
    /// returns how the shape is moved and scaled. The transform of the
    /// context is the identity after.
    pub(super) fn begin_part(
        &mut self,
        part: &Part,
        frame: Rect,
        page: Rect,
        layers: &mut u32,
    ) -> Affine {
        self.ctx.set_transform(Affine::IDENTITY);
        let mut extra = Affine::IDENTITY;
        if let Some((side, remaining)) = part.fly {
            let r = f64::from(remaining);
            let (mut dx, mut dy) = (0.0, 0.0);
            if side & 8 != 0 {
                dx = -(frame.x1 - page.x0) * r;
            } else if side & 2 != 0 {
                dx = (page.x1 - frame.x0) * r;
            }
            if side & 1 != 0 {
                dy = -(frame.y1 - page.y0) * r;
            } else if side & 4 != 0 {
                dy = (page.y1 - frame.y0) * r;
            }
            extra = Affine::translate((dx, dy));
        }
        if let Some(zoom) = part.zoom {
            let centre = frame.center();
            let s = f64::from(zoom).max(0.001);
            extra = extra
                * Affine::translate(centre.to_vec2())
                * Affine::scale(s)
                * Affine::translate(-centre.to_vec2());
        }
        if let Some((side, done)) = part.wipe {
            let d = f64::from(done.clamp(0.0, 1.0));
            let clip = if side & 8 != 0 {
                Rect::new(frame.x0, frame.y0, frame.x0 + frame.width() * d, frame.y1)
            } else if side & 2 != 0 {
                Rect::new(frame.x1 - frame.width() * d, frame.y0, frame.x1, frame.y1)
            } else if side & 1 != 0 {
                Rect::new(frame.x0, frame.y0, frame.x1, frame.y0 + frame.height() * d)
            } else {
                Rect::new(frame.x0, frame.y1 - frame.height() * d, frame.x1, frame.y1)
            };
            // A little room around: the outline and shadows of the shape
            // stay inside the clip until it is fully shown.
            self.ctx.push_clip_layer(&clip.to_path(0.1));
            *layers += 1;
        }
        if part.alpha < 1.0 {
            self.ctx.push_opacity_layer(part.alpha.clamp(0.0, 1.0));
            *layers += 1;
        }
        extra
    }
}

/// When the last effect of steps `..played` that started last is done: the
/// time the step `played` needs.
fn step_end(steps: &[Step], played: usize) -> u64 {
    played
        .checked_sub(1)
        .and_then(|i| steps.get(i))
        .map_or(0, |step| u64::from(step.end_ms()))
}

/// What the paragraph at `text_y` (physical pixels from the shape's top)
/// of a laid-out shape is in, if an effect has it.
pub(super) fn paragraph_part(look: &ShapeLook, paras: &[LaidPara], text_y: f64) -> Option<Part> {
    if look.paragraphs.is_empty() {
        return None;
    }
    let index = paras
        .iter()
        .rposition(|para| para.y <= text_y + 0.5)
        .unwrap_or(0) as u32;
    look.paragraphs
        .iter()
        .find(|((first, last), _)| (*first..=*last).contains(&index))
        .map(|(_, part)| *part)
}

#[derive(Clone, Copy)]
enum Vis {
    Hidden,
    Visible,
    Playing(Part),
}

/// The part of an effect that has run for `done` (0 to 1) of its time as
/// an entrance. An exit is the same run backwards.
fn part_of(effect: &Effect, done: f32, paragraph: bool) -> Part {
    let done = done.clamp(0.0, 1.0);
    let faded = Part {
        alpha: done,
        fly: None,
        wipe: None,
        zoom: None,
    };
    if paragraph {
        return faded;
    }
    let side = if effect.subtype == 0 {
        4
    } else {
        effect.subtype
    };
    match effect.preset {
        1 => Part {
            alpha: if done > 0.0 { 1.0 } else { 0.0 },
            ..faded
        },
        2 => Part {
            alpha: 1.0,
            fly: Some((side, 1.0 - done)),
            ..faded
        },
        22 => Part {
            alpha: 1.0,
            wipe: Some((side, done)),
            ..faded
        },
        53 => Part {
            zoom: Some(done),
            ..faded
        },
        _ => faded,
    }
}

/// The look of every shape that has an effect, after `played` steps, the
/// last of them `elapsed` milliseconds into its time (`None`: all done).
pub(super) fn look_of(
    slide: &aster_slides::Slide,
    steps: &[Step],
    played: usize,
    elapsed: Option<u64>,
) -> ShowLook {
    type Key = (usize, Option<(u32, u32)>);
    let mut states: Vec<(Key, Vis, Effect)> = Vec::new();
    // An effect on a group is one on every shape in it.
    let keys_of = |effect: &Effect| -> Vec<Key> {
        slide
            .shapes_with_id(effect.shape)
            .into_iter()
            .map(|shape| (shape, effect.paragraphs))
            .collect()
    };
    // Before anything: hidden when the first thing that happens to a shape is
    // that it comes in.
    for effect in steps.iter().flat_map(|s| &s.effects) {
        for key in keys_of(effect) {
            if states.iter().any(|(k, ..)| *k == key) {
                continue;
            }
            match effect.class {
                EffectClass::Entrance => states.push((key, Vis::Hidden, effect.clone())),
                EffectClass::Exit => states.push((key, Vis::Visible, effect.clone())),
                _ => {}
            }
        }
    }
    for (i, step) in steps.iter().enumerate().take(played) {
        let current = i + 1 == played;
        for effect in &step.effects {
            for key in keys_of(effect) {
                let Some(state) = states.iter_mut().find(|(k, ..)| *k == key) else {
                    continue;
                };
                let done = match (current, elapsed) {
                    (true, Some(t)) => {
                        let t = t as f32;
                        let delay = effect.delay_ms as f32;
                        if t < delay {
                            continue;
                        }
                        if effect.duration_ms <= 1 {
                            1.0
                        } else {
                            ((t - delay) / effect.duration_ms as f32).min(1.0)
                        }
                    }
                    _ => 1.0,
                };
                let paragraph = key.1.is_some();
                match effect.class {
                    EffectClass::Entrance => {
                        state.1 = if done >= 1.0 {
                            Vis::Visible
                        } else {
                            Vis::Playing(part_of(effect, done, paragraph))
                        };
                        state.2 = effect.clone();
                    }
                    EffectClass::Exit => {
                        state.1 = if done >= 1.0 {
                            Vis::Hidden
                        } else {
                            Vis::Playing(part_of(effect, 1.0 - done, paragraph))
                        };
                        state.2 = effect.clone();
                    }
                    _ => {}
                }
            }
        }
    }
    let mut look = ShowLook::new();
    for ((shape, range), vis, _) in states {
        let part = match vis {
            Vis::Visible => continue,
            Vis::Hidden => Part::HIDDEN,
            Vis::Playing(part) => part,
        };
        let entry = look.entry(shape).or_default();
        match range {
            None => entry.whole = Some(part),
            Some(range) => entry.paragraphs.push((range, part)),
        }
    }
    look
}

#[cfg(test)]
#[path = "show_tests.rs"]
#[cfg(test)]
mod tests;
