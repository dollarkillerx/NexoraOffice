//! The slide show and what a slide does in it, in the window: starting,
//! the clock and its timer, keys and clicks, the end screen, and the Slide
//! menu's Transition submenu, "Remove Animations" and "Use Timings".
//!
//! The show itself is the view's (`aster_surface::slide_view`, `show.rs`):
//! steps, transitions, timings and the keys of a show. The view reads no
//! clock; this module is the one that does.
//!
//! # The clock and the timer
//!
//! The time is one monotonic clock ([`std::time::Instant`], counted from the
//! start of the show) read here and passed to the view as `show_tick(now_ms)`
//! before every key and every click and on every tick of the timer. The timer
//! runs only while it is needed and is stopped otherwise: every 16
//! milliseconds while a transition or a step plays (`show_animating`), every
//! 100 milliseconds while the slide on screen advances by itself after a
//! time (its `after` with timings used), and not at all on a slide that waits
//! for a key. After each key, click or tick the rule is applied again, so a
//! timer that is no longer needed ends there. Tests set `fake_now` instead of
//! reading the clock.
//!
//! Keys go to `show_key` (digits and Return jump, Home and End, B or `.` and
//! W or `,` blank the screen, Escape clears digits and then ends), clicks to
//! `show_click` with the point in physical pixels: a link under it is
//! followed (an address is opened through the opener of `slides_links`, only
//! `http`, `https` and `mailto`; a slide jump is done by the view), else the
//! show goes on. The black "end of show" screen after the last slide has its
//! words from `i18n.rs`; one more click or key leaves. Digits being typed
//! show as "→ 12" in a corner. The show never changes the presentation and
//! never marks it as changed.
//!
//! # The presenter view
//!
//! With the presenter view (`slides_presenter.rs`) the audience gets a
//! window of its own and the main window shows the presenter's layer; the
//! keys, clicks, clock and timer here drive both, and `key`, `click`,
//! `redraw` and `abort` are what the second window and the layer call.
//!
//! # The Slide menu's codes
//!
//! 303 plays from the first slide, 304 switches the use of timings, 305 and
//! 306 remove the animations of the slide or of all slides, 307 asks for the
//! transition's duration and 308 for the time after which the slide advances,
//! 309 gives every slide this slide's transition, 310 switches whether a
//! click advances; 320 to 338 are the transition kinds (320 none) and 340 to
//! 353 the directions.

use std::time::{Duration, Instant};

use aster_shell::i18n;
use aster_slides::{Direction, Scope, Transition, TransitionKind};
use aster_surface::slide_view::{AnimationScope, ShowClick, SlideView};
use slint::{ComponentHandle, SharedString, Timer, TimerMode};

use super::slides_deck::close;
use super::slides_ui::after_change;
use super::{AppWindow, DeckForm, Shell, deliver, slides_links, slides_presenter};

/// The longest a transition lasts, and the longest an automatic advance is
/// asked for, seconds.
const MAX_DURATION_S: f64 = 60.0;
const MAX_ADVANCE_S: f64 = 3600.0;

/// The kinds of the Transition submenu after "None" and "Fade" (items 3 to
/// 18; item 1 is a fade and item 2 a fade through black).
const KINDS: [TransitionKind; 16] = [
    TransitionKind::Push,
    TransitionKind::Wipe,
    TransitionKind::Split,
    TransitionKind::Cover,
    TransitionKind::Pull,
    TransitionKind::Dissolve,
    TransitionKind::RandomBar,
    TransitionKind::Blinds,
    TransitionKind::Checker,
    TransitionKind::Circle,
    TransitionKind::Diamond,
    TransitionKind::Plus,
    TransitionKind::Wedge,
    TransitionKind::Wheel,
    TransitionKind::Strips,
    TransitionKind::Comb,
];

/// The directions of the Direction submenu, in its order.
const DIRECTIONS: [Direction; 14] = [
    Direction::Left,
    Direction::Right,
    Direction::Up,
    Direction::Down,
    Direction::LeftUp,
    Direction::RightUp,
    Direction::LeftDown,
    Direction::RightDown,
    Direction::Horizontal,
    Direction::Vertical,
    Direction::HorizontalOut,
    Direction::HorizontalIn,
    Direction::VerticalOut,
    Direction::VerticalIn,
];

/// What a question for a number is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ask {
    Duration,
    Advance,
}

/// The show's clock and timer, and the question being asked.
#[derive(Default)]
pub(crate) struct ShowDriver {
    timer: Timer,
    /// How often the timer ticks now; `None` while it is stopped.
    interval: Option<Duration>,
    started: Option<Instant>,
    /// The time to use instead of the clock (tests).
    pub(crate) fake_now: Option<u64>,
    ask: Option<Ask>,
    /// What runs is a preview of effects (`slides_anim`), not a show: the
    /// window is not made full screen for it and not put back after it.
    pub(crate) previewing: bool,
    /// What the question showed, to keep the exact value when it was not
    /// changed.
    shown: String,
    /// The presenter view and its second window (see `slides_presenter`).
    pub(crate) presenter: slides_presenter::Presenter,
}

impl ShowDriver {
    /// The timer is running (tests).
    #[cfg(test)]
    pub(crate) fn interval(&self) -> Option<Duration> {
        self.interval
    }
}

/// The time of the show, milliseconds.
pub(crate) fn now(shell: &mut Shell) -> u64 {
    let driver = &mut shell.slide_show;
    match driver.fake_now {
        Some(ms) => ms,
        None => driver
            .started
            .get_or_insert_with(Instant::now)
            .elapsed()
            .as_millis() as u64,
    }
}

// --- The menu's state ---

/// The place of a transition in the submenu's kinds: 0 for none (or a cut),
/// 1 fade, 2 fade through black, 3 to 18 the others, -1 for a kind the menu
/// does not list.
pub(crate) fn kind_index(transition: Option<&Transition>) -> i32 {
    let Some(transition) = transition else {
        return 0;
    };
    match &transition.kind {
        TransitionKind::Cut => 0,
        TransitionKind::Fade if transition.through_black => 2,
        TransitionKind::Fade => 1,
        other => KINDS
            .iter()
            .position(|kind| kind == other)
            .map_or(-1, |i| i as i32 + 3),
    }
}

fn direction_index(transition: Option<&Transition>) -> i32 {
    transition
        .and_then(|t| t.direction_or_default())
        .and_then(|d| DIRECTIONS.iter().position(|x| *x == d))
        .map_or(-1, |i| i as i32)
}

/// Tell the Slide menu what the show and transition items may do.
pub(crate) fn sync(form: &DeckForm<'_>, view: &SlideView, idle: bool) {
    let slides = view.count() > 0;
    let transition = view.transition();
    form.set_can_transition(idle && slides);
    form.set_can_duration(
        idle && transition.is_some_and(|t| !matches!(t.kind, TransitionKind::Cut)),
    );
    form.set_can_remove_anim(idle && view.has_animations(AnimationScope::Slide));
    form.set_can_remove_anim_all(
        idle && view
            .presentation()
            .slides
            .iter()
            .any(|slide| slide.has_animations()),
    );
    form.set_tr_kind(kind_index(transition));
    form.set_tr_dir(direction_index(transition));
    form.set_tr_click(transition.is_none_or(|t| t.on_click));
    form.set_timings(view.use_timings());
    let directions = transition.map_or(&[][..], |t| t.kind.directions());
    let on = |i: usize| idle && directions.contains(&DIRECTIONS[i]);
    form.set_dir_on_0(on(0));
    form.set_dir_on_1(on(1));
    form.set_dir_on_2(on(2));
    form.set_dir_on_3(on(3));
    form.set_dir_on_4(on(4));
    form.set_dir_on_5(on(5));
    form.set_dir_on_6(on(6));
    form.set_dir_on_7(on(7));
    form.set_dir_on_8(on(8));
    form.set_dir_on_9(on(9));
    form.set_dir_on_10(on(10));
    form.set_dir_on_11(on(11));
    form.set_dir_on_12(on(12));
    form.set_dir_on_13(on(13));
}

/// The check marks, from what [`sync`] stored.
pub(crate) fn sync_marks(form: &DeckForm<'_>) {
    let kind = form.get_tr_kind();
    let direction = form.get_tr_dir();
    form.set_mark_tr_0(kind == 0);
    form.set_mark_tr_1(kind == 1);
    form.set_mark_tr_2(kind == 2);
    form.set_mark_tr_3(kind == 3);
    form.set_mark_tr_4(kind == 4);
    form.set_mark_tr_5(kind == 5);
    form.set_mark_tr_6(kind == 6);
    form.set_mark_tr_7(kind == 7);
    form.set_mark_tr_8(kind == 8);
    form.set_mark_tr_9(kind == 9);
    form.set_mark_tr_10(kind == 10);
    form.set_mark_tr_11(kind == 11);
    form.set_mark_tr_12(kind == 12);
    form.set_mark_tr_13(kind == 13);
    form.set_mark_tr_14(kind == 14);
    form.set_mark_tr_15(kind == 15);
    form.set_mark_tr_16(kind == 16);
    form.set_mark_tr_17(kind == 17);
    form.set_mark_tr_18(kind == 18);
    form.set_mark_dir_0(direction == 0);
    form.set_mark_dir_1(direction == 1);
    form.set_mark_dir_2(direction == 2);
    form.set_mark_dir_3(direction == 3);
    form.set_mark_dir_4(direction == 4);
    form.set_mark_dir_5(direction == 5);
    form.set_mark_dir_6(direction == 6);
    form.set_mark_dir_7(direction == 7);
    form.set_mark_dir_8(direction == 8);
    form.set_mark_dir_9(direction == 9);
    form.set_mark_dir_10(direction == 10);
    form.set_mark_dir_11(direction == 11);
    form.set_mark_dir_12(direction == 12);
    form.set_mark_dir_13(direction == 13);
    form.set_mark_adv_click(form.get_tr_click());
    form.set_mark_timings(form.get_timings());
}

// --- The Transition submenu and the other items ---

pub(crate) fn menu(ui: &AppWindow, shell: &mut Shell, code: i32) {
    let Some(tab) = shell.active_slides() else {
        return;
    };
    let view = &mut tab.view;
    if view.is_previewing_effects() && code == 303 {
        abort(ui, shell);
        start(ui, shell, true);
        return;
    }
    if view.is_composing() || view.is_presenting() {
        return;
    }
    let changed = match code {
        303 => {
            start(ui, shell, true);
            return;
        }
        304 => {
            let on = view.use_timings();
            view.set_use_timings(!on);
            // The setting is not a document change; the marks follow.
            super::refresh_viewer(ui, shell);
            return;
        }
        305 => view.remove_animations(AnimationScope::Slide),
        306 => view.edit_deck_with(|slides, _| {
            let mut any = false;
            for slide in slides.iter_mut() {
                any |= slide.remove_animations(None);
            }
            any
        }),
        307 => {
            ask(ui, shell, Ask::Duration);
            return;
        }
        308 => {
            ask(ui, shell, Ask::Advance);
            return;
        }
        309 => {
            let transition = view.transition().cloned();
            view.set_transition(transition, Scope::All)
        }
        310 => {
            let mut transition = view
                .transition()
                .cloned()
                .unwrap_or_else(|| Transition::new(TransitionKind::Cut));
            transition.on_click = !transition.on_click;
            set(view, transition)
        }
        320..=338 => set_kind(view, (code - 320) as usize),
        340..=353 => set_direction(view, (code - 340) as usize),
        _ => false,
    };
    if changed {
        after_change(ui, shell);
    }
}

/// Give the slides in the strip this transition. A transition that is a cut
/// that waits for a click says nothing, so it is taken off.
fn set(view: &mut SlideView, transition: Transition) -> bool {
    let plain = matches!(transition.kind, TransitionKind::Cut)
        && transition.on_click
        && transition.after_ms.is_none();
    view.set_transition((!plain).then_some(transition), Scope::Selected)
}

/// Choose the kind of the submenu's item `index` (0 none).
fn set_kind(view: &mut SlideView, index: usize) -> bool {
    let current = view.transition().cloned();
    if index == 0 {
        // The timings stay when the transition goes: a cut keeps them.
        return match current {
            Some(t) if t.after_ms.is_some() || !t.on_click => set(
                view,
                Transition {
                    kind: TransitionKind::Cut,
                    direction: None,
                    through_black: false,
                    ..t
                },
            ),
            _ => view.set_transition(None, Scope::Selected),
        };
    }
    let (kind, through_black) = match index {
        1 => (TransitionKind::Fade, false),
        2 => (TransitionKind::Fade, true),
        n => match KINDS.get(n - 3) {
            Some(kind) => (kind.clone(), false),
            None => return false,
        },
    };
    let mut transition = current.unwrap_or_else(|| Transition::new(kind.clone()));
    let direction = transition
        .direction
        .filter(|d| kind.directions().contains(d));
    transition.kind = kind;
    transition.through_black = through_black;
    transition.direction = direction;
    set(view, transition)
}

/// Choose the direction of the submenu's item `index`.
fn set_direction(view: &mut SlideView, index: usize) -> bool {
    let (Some(mut transition), Some(direction)) =
        (view.transition().cloned(), DIRECTIONS.get(index).copied())
    else {
        return false;
    };
    if !transition.kind.directions().contains(&direction) {
        return false;
    }
    transition.direction = Some(direction);
    set(view, transition)
}

// --- Duration and advance: one number ---

/// Seconds as the question shows them: up to two decimals, no trailing zeros.
fn seconds_text(ms: u32) -> String {
    let text = format!("{:.2}", f64::from(ms) / 1000.0);
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Seconds typed (a dot or a comma is the decimal mark, at most two
/// decimals), from 0 to `max`, as milliseconds.
fn parse_seconds(text: &str, max: f64) -> Option<u32> {
    let text = text.trim().replace(',', ".");
    if text.is_empty() || text.starts_with(['+', '-']) {
        return None;
    }
    if text.split_once('.').is_some_and(|(_, frac)| frac.len() > 2) {
        return None;
    }
    let value: f64 = text.parse().ok()?;
    (value.is_finite() && (0.0..=max).contains(&value)).then(|| (value * 1000.0).round() as u32)
}

fn ask(ui: &AppWindow, shell: &mut Shell, what: Ask) {
    let strings = shell.language.strings();
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.active_slides() else {
        return;
    };
    let transition = tab.view.transition();
    if what == Ask::Duration && transition.is_none() {
        return;
    }
    let (title, label, text) = match what {
        Ask::Duration => (
            strings.dk_duration_title,
            strings.dk_duration_label,
            seconds_text(transition.map_or(0, |t| t.duration_ms)),
        ),
        Ask::Advance => (
            strings.dk_advance_title,
            strings.dk_advance_label,
            transition
                .and_then(|t| t.after_ms)
                .map_or_else(String::new, seconds_text),
        ),
    };
    shell.slide_show.ask = Some(what);
    shell.slide_show.shown = text.clone();
    shell.deck.for_tab = Some(id);
    let form = ui.global::<DeckForm>();
    form.set_pr_title(title.into());
    form.set_pr_label(label.into());
    form.set_pr_text(text.into());
    form.set_pr_problem(SharedString::new());
    form.set_open(5);
}

/// OK in the question: a number out of range keeps it open and says what is
/// allowed; the value that was shown and not changed is kept as it was.
pub(crate) fn answer(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let form = ui.global::<DeckForm>();
    let Some(what) = shell.slide_show.ask else {
        close(ui, shell);
        return;
    };
    let typed = form.get_pr_text().to_string();
    let (max, empty_ok) = match what {
        Ask::Duration => (MAX_DURATION_S, false),
        Ask::Advance => (MAX_ADVANCE_S, true),
    };
    let unchanged = typed.trim() == shell.slide_show.shown;
    let value = if typed.trim().is_empty() && empty_ok {
        Some(None)
    } else {
        parse_seconds(&typed, max).map(Some)
    };
    let Some(value) = value else {
        form.set_pr_problem(i18n::fill(strings.dk_seconds_err, "max", &format!("{max}")).into());
        return;
    };
    let id = shell.deck.for_tab;
    shell.slide_show.ask = None;
    close(ui, shell);
    if unchanged || shell.tabs.active_id() != id {
        return;
    }
    let Some(tab) = shell.active_slides() else {
        return;
    };
    let view = &mut tab.view;
    let current = view.transition().cloned();
    let changed = match what {
        Ask::Duration => current.is_some_and(|mut t| {
            t.duration_ms = value.unwrap_or(t.duration_ms);
            set(view, t)
        }),
        Ask::Advance => {
            let mut t = current.unwrap_or_else(|| Transition::new(TransitionKind::Cut));
            t.after_ms = value;
            set(view, t)
        }
    };
    if changed {
        after_change(ui, shell);
    }
}

// --- Playing ---

/// Start the show, from the first slide or from the current one.
pub(crate) fn start(ui: &AppWindow, shell: &mut Shell, from_first: bool) {
    let Some(tab) = shell.active_slides() else {
        return;
    };
    // A show begins where a preview of effects was: the preview ends.
    if tab.view.is_previewing_effects() {
        abort(ui, shell);
    }
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if tab.view.count() == 0 || tab.view.is_composing() || tab.view.is_presenting() {
        return;
    }
    // The black screen after the last slide is the show's, with words.
    tab.view.set_show_end_screen(true);
    if from_first {
        tab.view.start_show_from_first();
    } else {
        tab.view.start_show();
    }
    shell.slide_show.started = Some(Instant::now());
    // With the presenter view the audience gets a window of its own and the
    // main window shows the presenter's layer (`slides_presenter::begin`).
    let presenter = slides_presenter::wanted(ui, shell);
    ui.set_presenting(true);
    if presenter {
        slides_presenter::begin(ui, shell);
    } else {
        ui.window().set_fullscreen(true);
    }
    // The letters of the show (B, W, N) must reach it, not start a
    // composition: the input method is off until the show ends (`present`
    // is what switches it on again, once the editor is drawn).
    shell.ime_off_for_show = true;
    super::stop_platform_composition(ui);
    // The view takes the window's size before its first tick, so that the
    // first picture is drawn at it.
    super::slides_ui::present_show(ui, shell);
    let now = now(shell);
    if let Some(tab) = shell.active_slides() {
        tab.view.show_tick(now);
    }
    refresh(ui, shell);
}

/// Play the effects at `indices` of the current slide as a preview
/// (`SlideView::preview_effects`): the slide covers the window until the
/// preview ends by itself, on a key or a click. Refused (false) while a
/// show or a preview runs, while an input method composes and when none of
/// the effects plays.
pub(crate) fn start_preview(ui: &AppWindow, shell: &mut Shell, indices: &[usize]) -> bool {
    let Some(tab) = shell.active_slides() else {
        return false;
    };
    if tab.view.is_composing() || tab.view.is_presenting() || !tab.view.preview_effects(indices) {
        return false;
    }
    shell.slide_show.previewing = true;
    shell.slide_show.started = Some(Instant::now());
    ui.set_presenting(true);
    // The keys of the preview must reach it, as in a show.
    shell.ime_off_for_show = true;
    super::stop_platform_composition(ui);
    super::slides_ui::present_show(ui, shell);
    let now = now(shell);
    if let Some(tab) = shell.active_slides() {
        tab.view.show_tick(now);
    }
    refresh(ui, shell);
    // The menus' items are off while it runs.
    super::refresh_viewer(ui, shell);
    true
}

/// Draw what the show is now, show its words and apply the timer's rule
/// again; the show is over when the view says so.
pub(crate) fn refresh(ui: &AppWindow, shell: &mut Shell) {
    let presenting = shell
        .active_slides()
        .is_some_and(|tab| tab.view.is_presenting());
    if !presenting {
        finish(ui, shell);
        return;
    }
    super::slides_ui::present_show(ui, shell);
    reschedule(ui, shell);
}

/// The show is over: the window is the editor again.
fn finish(ui: &AppWindow, shell: &mut Shell) {
    super::slides_context::set_show_hand(ui, shell, false);
    shell.slide_show.timer.stop();
    shell.slide_show.interval = None;
    ui.set_presenting(false);
    shell.ime_off_for_show = false;
    let preview = std::mem::take(&mut shell.slide_show.previewing);
    if !slides_presenter::end(ui, shell) && !preview {
        ui.window().set_fullscreen(false);
    }
    let form = ui.global::<DeckForm>();
    form.set_show_digits(SharedString::new());
    form.set_show_ended(false);
    after_change(ui, shell);
    ui.invoke_focus_document();
}

/// The words over the picture: the digits being typed, the end screen.
pub(crate) fn overlay(ui: &AppWindow, view: &SlideView) {
    let status = view.show_status();
    let form = ui.global::<DeckForm>();
    let digits = if status.digits.is_empty() {
        SharedString::new()
    } else {
        format!("→ {}", status.digits).into()
    };
    form.set_show_digits(digits);
    form.set_show_ended(view.show_ended());
}

/// A key in the show (Slint's key text).
pub(crate) fn key(ui: &AppWindow, shell: &mut Shell, text: &str, shift: bool) {
    if slides_presenter::key(ui, shell, text) {
        return;
    }
    let now = now(shell);
    let Some(tab) = shell.active_slides() else {
        finish(ui, shell);
        return;
    };
    tab.view.show_tick(now);
    tab.view.show_key(text, shift);
    refresh(ui, shell);
}

/// A click at a point of the window (logical pixels).
pub(crate) fn click(ui: &AppWindow, shell: &mut Shell, x: f32, y: f32) {
    let now = now(shell);
    let scale = slides_presenter::show_scale(ui, shell);
    let Some(tab) = shell.active_slides() else {
        finish(ui, shell);
        return;
    };
    tab.view.show_tick(now);
    if let ShowClick::Open(url) = tab
        .view
        .show_click(f64::from(x) * scale, f64::from(y) * scale)
    {
        // Only web and e-mail addresses are opened; a refusal is silent in
        // the show.
        let _ = slides_links::open_address(&url);
    }
    refresh(ui, shell);
}

/// The timer fired: tell the view the time.
pub(crate) fn tick(ui: &AppWindow, shell: &mut Shell) {
    let now = now(shell);
    let Some(tab) = shell.active_slides() else {
        finish(ui, shell);
        return;
    };
    if !tab.view.is_presenting() {
        shell.slide_show.timer.stop();
        shell.slide_show.interval = None;
        return;
    }
    tab.view.show_tick(now);
    refresh(ui, shell);
}

/// How often the timer must tick now: every 16 milliseconds while
/// something plays, every 100 while the slide waits for its own time,
/// never otherwise.
fn wanted(view: &SlideView) -> Option<Duration> {
    if !view.is_presenting() {
        None
    } else if view.show_animating() {
        Some(Duration::from_millis(16))
    } else if view.is_previewing_effects() {
        // The preview ends a moment after its last effect: it needs ticks
        // to notice.
        Some(Duration::from_millis(100))
    } else if view.use_timings() && view.transition().is_some_and(|t| t.after_ms.is_some()) {
        Some(Duration::from_millis(100))
    } else {
        None
    }
}

fn reschedule(ui: &AppWindow, shell: &mut Shell) {
    let want = shell.active_slides().and_then(|tab| wanted(&tab.view));
    let driver = &mut shell.slide_show;
    if want == driver.interval {
        return;
    }
    driver.interval = want;
    match want {
        None => driver.timer.stop(),
        Some(every) => {
            let weak = ui.as_weak();
            driver.timer.start(TimerMode::Repeated, every, move || {
                if let Some(ui) = weak.upgrade() {
                    deliver(ui, Box::new(tick));
                }
            });
        }
    }
}

/// Draw the show again after something changed outside a key or a click (a
/// button of the presenter view, a window that was resized): the view is
/// told the time first.
pub(crate) fn redraw(ui: &AppWindow, shell: &mut Shell) {
    let now = now(shell);
    if let Some(tab) = shell.active_slides() {
        tab.view.show_tick(now);
    }
    refresh(ui, shell);
}

/// End the show now, from outside the show's keys: the presenter's button,
/// the audience window's close button, the program closing.
pub(crate) fn abort(ui: &AppWindow, shell: &mut Shell) {
    let running = shell
        .active_slides()
        .is_some_and(|tab| tab.view.is_presenting());
    if running && let Some(tab) = shell.active_slides() {
        tab.view.end_show();
    }
    if running || shell.slide_show.presenter.on {
        finish(ui, shell);
    }
}
