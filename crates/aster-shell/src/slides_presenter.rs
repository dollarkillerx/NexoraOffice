//! The presenter view of the slide show: a second window of the program for
//! the audience's picture, and the main window turned into what the person
//! presenting needs (the slide as the audience sees it, the next step or
//! slide, the notes, the time, a strip of thumbnails and the buttons).
//!
//! The show itself is the view's and the clock and timer are those of
//! `slides_show.rs`; this module adds the second window, the presenter's
//! layer (`ui/presenter.slint`) and the small dialog "Slide Show Settings…"
//! (`ui/show_settings.slint`). One show drives both windows: the picture is
//! made once, at the size of the audience's window, and goes to both.
//!
//! # The two windows
//!
//! - **The audience window** (`ui/audience.slint`, `AudienceWindow`) is a
//!   Slint window of its own, made with the same backend as the main one
//!   (no new dependency). It is black, has the picture and the two words
//!   the show draws over it (the digits being typed, the end of the show),
//!   no menu and no text input, so the system's input method is never on in
//!   it. It is made once and shown and hidden again for each show. Keys and
//!   clicks in it go to the same functions as those of the main window
//!   (`slides_show::key` and `click`); closing it with its close button ends
//!   the show.
//! - **The main window** shows the presenter's layer while the show runs
//!   with the presenter view. Its keys are the show's keys; the buttons and
//!   the thumbnails are [`act`] and [`jump`].
//!
//! # The screens
//!
//! [`screens`] lists the screens (name, place and size in physical pixels)
//! and the one the main window is on; tests put a made-up list in its place.
//! [`plan`] chooses with two or more screens: the audience window goes on
//! the screen the person chose in the dialog, "Automatic" being the first
//! screen other than the main window's; the main window goes full screen on
//! its own screen (or, if the choice is that very screen, on the first
//! other). With **one screen** the audience window opens as an ordinary
//! window (960 by 540 points, with its title bar, so that it can be moved,
//! resized and made full screen with the system's button), the main window
//! keeps its size and place (it shows the presenter view where it is), and
//! the person arranges the two as they like. The key `D` in the show
//! (and the button "Swap Screens") swaps the two screens when there are two
//! or more. Placing a window on a real second screen is not tested: the
//! choice is, with made-up screens.
//!
//! If the audience's screen goes away during the show (the cable is pulled,
//! the screens are counted again every second), the show **goes on**: the
//! audience window leaves full screen and is an ordinary window on the
//! screen that is left, because ending a talk in front of people by itself
//! is worse than a window that is in the wrong place; the person can end the
//! show with Esc or the button.
//!
//! # What is put back
//!
//! The main window's full-screen state, size and place are kept when the
//! show starts and put back when it ends, however it ends; the tab, the
//! document and its changes are never touched by a show (the slide the
//! show ended on is the slide in front, as without the presenter view).
//!
//! # The setting
//!
//! "Use Presenter View" is remembered in the settings file as
//! `presenter_view`. Until the person has chosen, it is on when the
//! computer has two or more screens and off with one. The screen the person
//! chose in the dialog is kept while the program runs only.

use std::cell::RefCell;
use std::time::Duration;

use aster_shell::i18n::{self, Strings};
use aster_surface::slide_view::{Blank, Picture, Selection, ShowNext};
use slint::winit_030::{WinitWindowAccessor, winit};
use slint::{
    CloseRequestResponse, ComponentHandle, Image, LogicalSize, Model, ModelRc, PhysicalPosition,
    Rgba8Pixel, SharedPixelBuffer, SharedString, Timer, TimerMode, VecModel,
};

use super::slides_show;
use super::{AppWindow, AudienceWindow, PresenterForm, PvThumb, Shell, ShowSetForm, deliver};

/// How big the notes are at first, and the least and the most, points.
const NOTES_DEFAULT: f32 = 18.0;
const NOTES_MIN: f32 = 12.0;
const NOTES_MAX: f32 = 48.0;
const NOTES_STEP: f32 = 2.0;
/// The next slide's picture is made to fit this (pixels).
const NEXT_BOX: (u16, u16) = (640, 360);
/// A thumbnail is made to fit this (pixels), for the slides within
/// [`THUMB_REACH`] of the one on screen.
const THUMB_BOX: (u16, u16) = (256, 160);
const THUMB_REACH: usize = 8;
/// The size of the audience window when it is an ordinary window.
const ORDINARY: (f32, f32) = (960.0, 540.0);

// --- The screens ---

/// One screen, in physical pixels.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Screen {
    pub(crate) name: String,
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl Screen {
    /// The text of the dialog's list: "Name (1920 × 1080)".
    fn label(&self) -> String {
        format!("{} ({} × {})", self.name, self.width, self.height)
    }
}

/// The screens, and which of them the main window is on.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Screens {
    pub(crate) list: Vec<Screen>,
    pub(crate) main: Option<usize>,
}

/// The screen the person chose for the audience.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Pick {
    #[default]
    Auto,
    /// This screen (its place, which names it between runs of one show).
    Screen { x: i32, y: i32 },
}

thread_local! {
    /// The screens tests make up.
    static FAKE_SCREENS: RefCell<Option<Screens>> = const { RefCell::new(None) };
}

/// Make the screens up (tests); `None` asks the system again.
#[cfg(test)]
pub(crate) fn set_fake_screens(screens: Option<Screens>) {
    FAKE_SCREENS.with(|fake| *fake.borrow_mut() = screens);
}

/// The screens the program can use now.
pub(crate) fn screens(window: &slint::Window) -> Screens {
    if let Some(fake) = FAKE_SCREENS.with(|fake| fake.borrow().clone()) {
        return fake;
    }
    window
        .with_winit_window(|w| {
            let current = w.current_monitor();
            let monitors: Vec<_> = w.available_monitors().collect();
            let list = monitors
                .iter()
                .enumerate()
                .map(|(i, m)| Screen {
                    name: m.name().unwrap_or_else(|| (i + 1).to_string()),
                    x: m.position().x,
                    y: m.position().y,
                    width: m.size().width,
                    height: m.size().height,
                })
                .collect();
            let main = current.and_then(|c| monitors.iter().position(|m| *m == c));
            Screens { list, main }
        })
        .unwrap_or_default()
}

/// Where the two windows go: the audience's screen and the main window's.
/// Both `None` with fewer than two screens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    pub(crate) audience: Option<usize>,
    pub(crate) presenter: Option<usize>,
}

/// Choose the screens (see the module documentation); `swapped` exchanges
/// the two.
pub(crate) fn plan(screens: &Screens, pick: &Pick, swapped: bool) -> Plan {
    let count = screens.list.len();
    if count < 2 {
        return Plan {
            audience: None,
            presenter: None,
        };
    }
    let main = screens.main.filter(|m| *m < count).unwrap_or(0);
    let other = |not: usize| (0..count).find(|i| *i != not).unwrap_or(0);
    let audience = match pick {
        Pick::Auto => other(main),
        Pick::Screen { x, y } => screens
            .list
            .iter()
            .position(|s| (s.x, s.y) == (*x, *y))
            .unwrap_or_else(|| other(main)),
    };
    let presenter = if main == audience {
        other(audience)
    } else {
        main
    };
    let (audience, presenter) = if swapped {
        (presenter, audience)
    } else {
        (audience, presenter)
    };
    Plan {
        audience: Some(audience),
        presenter: Some(presenter),
    }
}

/// Whether the presenter view is used when no choice was made: with two or
/// more screens.
pub(crate) fn default_on(screens: &Screens) -> bool {
    screens.list.len() >= 2
}

// --- What the module keeps ---

/// Which window a placement was for (tests read them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Which {
    Audience,
    Presenter,
}

/// Where a window was put: its screen (`None`: where it was) and whether
/// it is full screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Placed {
    pub(crate) window: Which,
    pub(crate) screen: Option<usize>,
    pub(crate) fullscreen: bool,
}

/// How the main window was before the show.
struct Saved {
    /// The slide in front and what was selected on it.
    current: usize,
    selection: Selection,
    fullscreen: bool,
    size: slint::PhysicalSize,
    position: PhysicalPosition,
}

/// The presenter's part of the show driver (`ShowDriver::presenter`).
#[derive(Default)]
pub(crate) struct Presenter {
    /// The audience window: made at the first show, shown and hidden after.
    audience: Option<AudienceWindow>,
    /// The presenter view is running in this show.
    pub(crate) on: bool,
    /// The screen chosen in the dialog.
    pub(crate) pick: Pick,
    swapped: bool,
    /// The screens as they were when the show began, for the plan.
    screens: Screens,
    /// The audience window is full screen on a screen of its own.
    dedicated: bool,
    saved: Option<Saved>,
    /// The size of the notes' text, points (0 until it is first set).
    notes_size: f32,
    /// The timer: when it began, and when it was paused and for how long
    /// altogether (show clock, milliseconds).
    origin: u64,
    paused_at: Option<u64>,
    paused_total: u64,
    /// The once-a-second timer of the clock.
    second: Timer,
    /// What the pictures and texts were last made for, to make them again
    /// only when it changes.
    next_for: Option<(usize, usize, bool)>,
    slide_for: Option<usize>,
    /// The thumbnails made so far (`true`: made).
    thumbs: Vec<bool>,
    thumb_model: Option<ModelRc<PvThumb>>,
    /// The time of day to show instead of the clock's (tests).
    pub(crate) fake_wall: Option<String>,
    /// Where the windows were put in this show (tests read it).
    pub(crate) placed: Vec<Placed>,
}

impl Presenter {
    /// The audience window is on screen (tests).
    #[cfg(test)]
    pub(crate) fn audience_visible(&self) -> bool {
        self.audience
            .as_ref()
            .is_some_and(|window| window.window().is_visible())
    }

    #[cfg(test)]
    pub(crate) fn audience(&self) -> Option<&AudienceWindow> {
        self.audience.as_ref()
    }

    /// A handle on the audience window that can be used while the shell
    /// is changed.
    fn handle(&self) -> Option<AudienceWindow> {
        self.audience
            .as_ref()
            .and_then(|window| window.as_weak().upgrade())
    }

    /// The pointing hand over a link in the audience window (`slides_context`).
    pub(crate) fn set_hand(&self, hand: bool) {
        if let Some(window) = &self.audience
            && window.get_hand() != hand
        {
            window.set_hand(hand);
        }
    }

    /// The notes' size, points.
    pub(crate) fn notes_size(&self) -> f32 {
        if self.notes_size == 0.0 {
            NOTES_DEFAULT
        } else {
            self.notes_size
        }
    }
}

// --- The setting ---

/// Whether the presenter view is used now: the person's choice, else what
/// the screens say.
pub(crate) fn wanted(ui: &AppWindow, shell: &Shell) -> bool {
    shell
        .settings
        .presenter_view
        .unwrap_or_else(|| default_on(&screens(ui.window())))
}

/// Keep the choice for the next start.
fn remember(ui: &AppWindow, shell: &mut Shell, on: bool) {
    shell.settings.presenter_view = Some(on);
    shell.save_settings();
    ui.global::<PresenterForm>().set_mark_presenter(on);
}

/// Tell the Slide menu what its two items may do and what the mark of
/// "Use Presenter View" shows (called with the other deck items).
pub(crate) fn sync(ui: &AppWindow, shell: &Shell, idle: bool) {
    let form = ui.global::<PresenterForm>();
    form.set_can_presenter(idle);
    form.set_can_settings(idle);
    form.set_mark_presenter(wanted(ui, shell));
}

/// Copy the texts of a language into the presenter's layer and the dialog
/// (called with the others when the language is chosen).
pub(crate) fn install_text(ui: &AppWindow, strings: &Strings) {
    let form = ui.global::<PresenterForm>();
    form.set_t_menu_presenter(strings.pv_menu_use.into());
    form.set_t_menu_settings(strings.pv_menu_settings.into());
    form.set_t_current(strings.pv_current.into());
    form.set_t_next_step(strings.pv_next_step.into());
    form.set_t_next_slide(strings.pv_next_slide.into());
    form.set_t_end_of_show(strings.pv_end_of_show.into());
    form.set_t_notes(strings.pv_notes.into());
    form.set_t_no_notes(strings.pv_no_notes.into());
    form.set_t_elapsed(strings.pv_elapsed.into());
    form.set_t_pause(strings.pv_pause.into());
    form.set_t_resume(strings.pv_resume.into());
    form.set_t_reset(strings.pv_reset.into());
    form.set_t_prev(strings.pv_prev.into());
    form.set_t_next(strings.pv_next.into());
    form.set_t_black(strings.pv_black.into());
    form.set_t_white(strings.pv_white.into());
    form.set_t_black_on(strings.pv_black_on.into());
    form.set_t_white_on(strings.pv_white_on.into());
    form.set_t_end(strings.pv_end.into());
    form.set_t_bigger(strings.pv_bigger.into());
    form.set_t_smaller(strings.pv_smaller.into());
    form.set_t_swap(strings.pv_swap.into());
    form.set_t_hidden(strings.pv_hidden.into());
    let dialog = ui.global::<ShowSetForm>();
    dialog.set_t_title(strings.pv_title.into());
    dialog.set_t_screen(strings.pv_screen.into());
    dialog.set_t_presenter(strings.pv_use_presenter.into());
    dialog.set_t_timings(strings.pv_use_timings.into());
}

// --- Wiring ---

/// Connect the callbacks of [`PresenterForm`] and [`ShowSetForm`].
pub(crate) fn connect(ui: &AppWindow, shell: &std::rc::Rc<std::cell::RefCell<Shell>>) {
    let form = ui.global::<PresenterForm>();
    {
        let shell = shell.clone();
        let weak = ui.as_weak();
        form.on_act(move |code| {
            let (Some(ui), Ok(mut shell)) = (weak.upgrade(), shell.try_borrow_mut()) else {
                return;
            };
            act(&ui, &mut shell, code);
        });
    }
    {
        let shell = shell.clone();
        let weak = ui.as_weak();
        form.on_jump(move |index| {
            let (Some(ui), Ok(mut shell)) = (weak.upgrade(), shell.try_borrow_mut()) else {
                return;
            };
            jump(&ui, &mut shell, index);
        });
    }
    let dialog = ui.global::<ShowSetForm>();
    {
        let shell = shell.clone();
        let weak = ui.as_weak();
        dialog.on_accept(move || {
            let (Some(ui), Ok(mut shell)) = (weak.upgrade(), shell.try_borrow_mut()) else {
                return;
            };
            accept_settings(&ui, &mut shell);
        });
    }
    {
        let shell = shell.clone();
        let weak = ui.as_weak();
        dialog.on_cancel(move || {
            let (Some(ui), Ok(mut shell)) = (weak.upgrade(), shell.try_borrow_mut()) else {
                return;
            };
            close_settings(&ui, &mut shell);
        });
    }
    let on = shell.borrow().settings.presenter_view;
    form.set_mark_presenter(on.unwrap_or(false));
}

// --- The Slide menu (400 to 449) ---

/// The menu's codes: 400 switches "Use Presenter View", 401 opens "Slide
/// Show Settings…".
pub(crate) fn menu(ui: &AppWindow, shell: &mut Shell, code: i32) {
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if tab.view.is_composing() || tab.view.is_presenting() {
        return;
    }
    match code {
        400 => {
            let on = !wanted(ui, shell);
            remember(ui, shell, on);
        }
        401 => open_settings(ui, shell),
        _ => {}
    }
}

// --- The dialog ---

fn open_settings(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(tab) = shell.active_slides() else {
        return;
    };
    let timings = tab.view.use_timings();
    let found = screens(ui.window());
    let mut rows = vec![SharedString::from(strings.pv_auto)];
    rows.extend(found.list.iter().map(|s| SharedString::from(s.label())));
    let chosen = match &shell.slide_show.presenter.pick {
        Pick::Auto => 0,
        Pick::Screen { x, y } => found
            .list
            .iter()
            .position(|s| (s.x, s.y) == (*x, *y))
            .map_or(0, |i| i + 1),
    };
    let presenter = wanted(ui, shell);
    let form = ui.global::<ShowSetForm>();
    form.set_screens(ModelRc::new(VecModel::from(rows)));
    form.set_screen(chosen as i32);
    form.set_presenter(presenter);
    form.set_timings(timings);
    form.set_hint(if found.list.len() < 2 {
        strings.pv_hint_one.into()
    } else {
        SharedString::new()
    });
    form.set_open(true);
}

fn close_settings(ui: &AppWindow, _shell: &mut Shell) {
    ui.global::<ShowSetForm>().set_open(false);
    ui.invoke_focus_document();
}

/// OK in the dialog: the screen, the presenter view and the timings.
fn accept_settings(ui: &AppWindow, shell: &mut Shell) {
    let form = ui.global::<ShowSetForm>();
    let found = screens(ui.window());
    let chosen = form.get_screen();
    let pick = usize::try_from(chosen - 1)
        .ok()
        .and_then(|i| found.list.get(i))
        .map_or(Pick::Auto, |s| Pick::Screen { x: s.x, y: s.y });
    let presenter = form.get_presenter();
    let timings = form.get_timings();
    close_settings(ui, shell);
    shell.slide_show.presenter.pick = pick;
    remember(ui, shell, presenter);
    if let Some(tab) = shell.active_slides() {
        tab.view.set_use_timings(timings);
    }
    super::refresh_viewer(ui, shell);
}

/// Close the dialog when something else takes over (see `slides_dialogs`).
pub(crate) fn settings_open(ui: &AppWindow) -> bool {
    ui.global::<ShowSetForm>().get_open()
}

pub(crate) fn cancel_settings(ui: &AppWindow, shell: &mut Shell) {
    close_settings(ui, shell);
}

// --- Starting and ending ---

/// The presenter view begins with this show: the audience window, the
/// presenter's layer, the main window's place.
pub(crate) fn begin(ui: &AppWindow, shell: &mut Shell) {
    let found = screens(ui.window());
    let plan = plan(&found, &shell.slide_show.presenter.pick, false);
    let strings = shell.language.strings();
    let (current, selection) = shell
        .active_slides()
        .map(|tab| (tab.view.current(), tab.view.selection().clone()))
        .unwrap_or((0, Selection::None));
    let saved = Saved {
        current,
        selection,
        fullscreen: ui.window().is_fullscreen(),
        size: ui.window().size(),
        position: ui.window().position(),
    };
    {
        let p = &mut shell.slide_show.presenter;
        p.on = true;
        p.swapped = false;
        p.screens = found.clone();
        p.saved = Some(saved);
        p.placed.clear();
        p.next_for = None;
        p.slide_for = None;
        p.thumbs.clear();
        p.thumb_model = None;
        p.paused_at = None;
        p.paused_total = 0;
    }
    let now = slides_show::now(shell);
    shell.slide_show.presenter.origin = now;
    ensure_audience(ui, shell);
    let aud = shell.slide_show.presenter.handle();
    if let Some(aud) = aud {
        aud.set_window_title(strings.pv_audience_title.into());
        aud.set_digits(SharedString::new());
        aud.set_ended_text(SharedString::new());
    }
    place(ui, shell, &plan);
    let form = ui.global::<PresenterForm>();
    form.set_can_swap(found.list.len() >= 2);
    form.set_notes_size(shell.slide_show.presenter.notes_size());
    form.set_on(true);
    start_clock(ui, shell);
}

/// Make the audience window the first time it is needed.
fn ensure_audience(ui: &AppWindow, shell: &mut Shell) {
    if shell.slide_show.presenter.audience.is_some() {
        return;
    }
    let Ok(aud) = AudienceWindow::new() else {
        return;
    };
    {
        let weak = ui.as_weak();
        aud.on_key(move |text, shift| {
            if let Some(ui) = weak.upgrade() {
                deliver(
                    ui,
                    Box::new(move |ui, shell| slides_show::key(ui, shell, text.as_str(), shift)),
                );
            }
        });
    }
    {
        let weak = ui.as_weak();
        aud.on_click(move |x, y| {
            if let Some(ui) = weak.upgrade() {
                deliver(
                    ui,
                    Box::new(move |ui, shell| slides_show::click(ui, shell, x, y)),
                );
            }
        });
    }
    {
        let weak = ui.as_weak();
        aud.on_moved(move |x, y| {
            if let Some(ui) = weak.upgrade() {
                deliver(
                    ui,
                    Box::new(move |ui, shell| super::slides_context::show_hover(ui, shell, x, y)),
                );
            }
        });
    }
    {
        let weak = ui.as_weak();
        aud.on_resized(move || {
            if let Some(ui) = weak.upgrade() {
                deliver(
                    ui,
                    Box::new(|ui, shell| {
                        if shell.slide_show.presenter.on {
                            slides_show::redraw(ui, shell);
                        }
                    }),
                );
            }
        });
    }
    {
        let weak = ui.as_weak();
        aud.window().on_close_requested(move || {
            if let Some(ui) = weak.upgrade() {
                deliver(
                    ui,
                    Box::new(|ui, shell| {
                        if shell.slide_show.presenter.on {
                            slides_show::abort(ui, shell);
                        }
                    }),
                );
            }
            CloseRequestResponse::HideWindow
        });
    }
    shell.slide_show.presenter.audience = Some(aud);
}

/// Show the audience window and put both windows where the plan says.
fn place(ui: &AppWindow, shell: &mut Shell, plan: &Plan) {
    let found = shell.slide_show.presenter.screens.clone();
    let Some(aud) = shell.slide_show.presenter.handle() else {
        return;
    };
    let mut placed = Vec::new();
    match plan
        .audience
        .and_then(|i| found.list.get(i).map(|s| (i, s)))
    {
        Some((i, screen)) => {
            // Opened on its screen, then full screen there.
            aud.window()
                .set_position(PhysicalPosition::new(screen.x + 40, screen.y + 40));
            let _ = aud.show();
            go_fullscreen(aud.window(), screen);
            shell.slide_show.presenter.dedicated = true;
            placed.push(Placed {
                window: Which::Audience,
                screen: Some(i),
                fullscreen: true,
            });
        }
        None => {
            // One screen: an ordinary window.
            aud.window()
                .set_size(LogicalSize::new(ORDINARY.0, ORDINARY.1));
            let _ = aud.show();
            shell.slide_show.presenter.dedicated = false;
            placed.push(Placed {
                window: Which::Audience,
                screen: None,
                fullscreen: false,
            });
        }
    }
    match plan
        .presenter
        .and_then(|i| found.list.get(i).map(|s| (i, s)))
    {
        Some((i, screen)) => {
            go_fullscreen(ui.window(), screen);
            placed.push(Placed {
                window: Which::Presenter,
                screen: Some(i),
                fullscreen: true,
            });
        }
        None => placed.push(Placed {
            window: Which::Presenter,
            screen: None,
            fullscreen: ui.window().is_fullscreen(),
        }),
    }
    shell.slide_show.presenter.placed.extend(placed);
}

/// A window full screen on a screen.
fn go_fullscreen(window: &slint::Window, screen: &Screen) {
    window.set_fullscreen(true);
    window.with_winit_window(|w| {
        let target = w
            .available_monitors()
            .find(|m| (m.position().x, m.position().y) == (screen.x, screen.y));
        w.set_fullscreen(Some(winit::window::Fullscreen::Borderless(target)));
    });
}

/// The show is over: the audience window goes, the main window is as it
/// was. Returns whether a show with the presenter view was running.
pub(crate) fn end(ui: &AppWindow, shell: &mut Shell) -> bool {
    if !shell.slide_show.presenter.on {
        return false;
    }
    let p = &mut shell.slide_show.presenter;
    p.on = false;
    p.second.stop();
    p.dedicated = false;
    let saved = p.saved.take();
    p.thumb_model = None;
    p.thumbs.clear();
    if let Some(aud) = &p.audience {
        let _ = aud.hide();
    }
    let form = ui.global::<PresenterForm>();
    form.set_on(false);
    form.set_current(Image::default());
    form.set_next(Image::default());
    form.set_thumbs(ModelRc::new(VecModel::<PvThumb>::default()));
    if let Some(saved) = &saved {
        // The show moved about and came back to where it began: what was
        // selected there is selected again.
        if let Some(tab) = shell.active_slides()
            && tab.view.current() == saved.current
            && matches!(tab.view.selection(), Selection::None)
        {
            match &saved.selection {
                Selection::Shape(i) => tab.view.select_shape(*i),
                Selection::Shapes(shapes) | Selection::Objects { shapes, .. } => {
                    tab.view.select_shapes(shapes)
                }
                _ => {}
            }
        }
        let window = ui.window();
        if window.is_fullscreen() != saved.fullscreen {
            window.set_fullscreen(saved.fullscreen);
        }
        if !saved.fullscreen {
            // Back to where it was, even when it was moved to another
            // screen for the show.
            window.set_size(saved.size);
            window.set_position(saved.position);
        }
    }
    true
}

// --- The size of the picture ---

/// The size (physical pixels) and scale the show's picture is made at: the
/// audience window's when it has the picture, else `None` (the main
/// window's).
pub(crate) fn show_size(shell: &Shell) -> Option<(u16, u16, f32)> {
    let p = &shell.slide_show.presenter;
    if !p.on {
        return None;
    }
    let aud = p.audience.as_ref()?;
    let scale = aud.window().scale_factor();
    Some((
        aster_surface::host::to_px(aud.get_show_width(), scale),
        aster_surface::host::to_px(aud.get_show_height(), scale),
        scale,
    ))
}

/// The scale factor of the window the show is drawn in.
pub(crate) fn show_scale(ui: &AppWindow, shell: &Shell) -> f64 {
    let p = &shell.slide_show.presenter;
    match (&p.audience, p.on) {
        (Some(aud), true) => f64::from(aud.window().scale_factor()),
        _ => f64::from(ui.window().scale_factor()),
    }
}

pub(crate) fn active(shell: &Shell) -> bool {
    shell.slide_show.presenter.on
}

// --- Drawing ---

fn image_of((w, h, bytes): Picture) -> Image {
    let buffer =
        SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&bytes, u32::from(w), u32::from(h));
    Image::from_rgba8_premultiplied(buffer)
}

/// The picture of the show went to the audience window: bring the
/// presenter's layer up to date with the view.
pub(crate) fn sync_show(ui: &AppWindow, shell: &mut Shell, frame: Image) {
    let strings = shell.language.strings();
    let now = slides_show::now(shell);
    let (next_for, slide_for, mut have) = {
        let p = &shell.slide_show.presenter;
        (p.next_for, p.slide_for, p.thumbs.clone())
    };
    let new_model = shell.slide_show.presenter.thumb_model.is_none();
    let Some(tab) = shell.active_slides() else {
        return;
    };
    let view = &mut tab.view;
    let status = view.show_status();
    let ended = view.show_ended();
    let slide = status.slide.saturating_sub(1);
    let key = (slide, status.step, ended);
    let next_kind = match view.show_next_up() {
        Some(ShowNext::Step) => 0,
        Some(ShowNext::Slide(_)) => 1,
        _ => 2,
    };
    // The next picture and the notes are made again only when the step or
    // the slide has changed.
    let next = (next_for != Some(key))
        .then(|| view.render_show_next(NEXT_BOX.0, NEXT_BOX.1).map(image_of));
    let notes = (slide_for != Some(slide)).then(|| view.show_notes().unwrap_or("").to_owned());
    let count = view.count();
    if new_model || have.len() != count {
        have = vec![false; count];
    }
    let hidden: Vec<bool> = (0..count).map(|i| view.slide_is_hidden(i)).collect();
    // The thumbnails around the slide on screen that have no picture yet.
    let mut made: Vec<(usize, Image)> = Vec::new();
    if slide_for != Some(slide) || new_model {
        let first = slide.saturating_sub(THUMB_REACH);
        let last = (slide + THUMB_REACH).min(count.saturating_sub(1));
        for index in first..=last.max(first) {
            if have.get(index) == Some(&false)
                && let Some(picture) = view.render_thumbnail(index, THUMB_BOX.0, THUMB_BOX.1)
            {
                made.push((index, image_of(picture)));
            }
        }
    }
    let blank = match status.blank {
        None => 0,
        Some(Blank::Black) => 1,
        Some(Blank::White) => 2,
    };
    let digits: SharedString = if status.digits.is_empty() {
        SharedString::new()
    } else {
        format!("→ {}", status.digits).into()
    };
    let p = &mut shell.slide_show.presenter;
    if let Some(aud) = &p.audience {
        aud.set_frame(frame.clone());
        aud.set_digits(digits.clone());
        aud.set_ended_text(if ended {
            strings.dk_show_end.into()
        } else {
            SharedString::new()
        });
    }
    p.next_for = Some(key);
    p.slide_for = Some(slide);
    let form = ui.global::<PresenterForm>();
    form.set_current(frame);
    if let Some(next) = next {
        form.set_next(next.unwrap_or_default());
    }
    form.set_next_kind(next_kind);
    if let Some(notes) = notes {
        form.set_notes(notes.into());
    }
    form.set_blank(blank);
    form.set_digits(digits);
    form.set_slide_label(
        i18n::fill(
            &i18n::fill(strings.pv_slide_of, "n", &status.slide.to_string()),
            "m",
            &status.slides.to_string(),
        )
        .into(),
    );
    form.set_step_label(if status.steps > 0 {
        i18n::fill(
            &i18n::fill(strings.pv_step_of, "k", &status.step.to_string()),
            "n",
            &status.steps.to_string(),
        )
        .into()
    } else {
        SharedString::new()
    });
    form.set_current_index(slide as i32);
    // The thumbnails: a row for every slide, the pictures made around the
    // one on screen as it gets there.
    if new_model {
        let rows: Vec<PvThumb> = (0..count)
            .map(|i| PvThumb {
                image: Image::default(),
                number: i as i32 + 1,
                hidden: hidden[i],
                current: i == slide,
            })
            .collect();
        let model = ModelRc::new(VecModel::from(rows));
        form.set_thumbs(model.clone());
        p.thumb_model = Some(model);
    }
    for (index, _) in &made {
        if let Some(done) = have.get_mut(*index) {
            *done = true;
        }
    }
    p.thumbs = have;
    if (slide_for != Some(slide) || !made.is_empty())
        && let Some(model) = &p.thumb_model
    {
        for index in 0..count.min(model.row_count()) {
            let Some(mut row) = model.row_data(index) else {
                continue;
            };
            let picture = made.iter().position(|(i, _)| *i == index);
            if row.current != (index == slide) || picture.is_some() {
                row.current = index == slide;
                if let Some(at) = picture {
                    row.image = made[at].1.clone();
                }
                model.set_row_data(index, row);
            }
        }
    }
    update_clock(ui, shell, now);
}

// --- The clock and the timer ---

/// The seconds of the timer as "mm:ss", or "h:mm:ss" from an hour on.
pub(crate) fn clock_text(ms: u64) -> String {
    let total = ms / 1000;
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// Milliseconds on the timer at show time `now`.
pub(crate) fn elapsed_ms(shell: &Shell, now: u64) -> u64 {
    let p = &shell.slide_show.presenter;
    let until = p.paused_at.unwrap_or(now);
    until
        .saturating_sub(p.origin)
        .saturating_sub(p.paused_total)
}

/// The time of day and the timer.
fn update_clock(ui: &AppWindow, shell: &Shell, now: u64) {
    let form = ui.global::<PresenterForm>();
    let wall = shell
        .slide_show
        .presenter
        .fake_wall
        .clone()
        .unwrap_or_else(|| chrono::Local::now().format("%H:%M").to_string());
    form.set_clock(wall.into());
    form.set_elapsed(clock_text(elapsed_ms(shell, now)).into());
    form.set_paused(shell.slide_show.presenter.paused_at.is_some());
}

/// The once-a-second tick of the clock.
pub(crate) fn tick_second(ui: &AppWindow, shell: &mut Shell) {
    if !shell.slide_show.presenter.on {
        return;
    }
    let now = slides_show::now(shell);
    update_clock(ui, shell, now);
    check_screens(ui, shell);
}

fn start_clock(ui: &AppWindow, shell: &mut Shell) {
    let weak = ui.as_weak();
    shell.slide_show.presenter.second.start(
        TimerMode::Repeated,
        Duration::from_millis(500),
        move || {
            if let Some(ui) = weak.upgrade() {
                deliver(ui, Box::new(tick_second));
            }
        },
    );
}

/// The audience's screen is gone: see the module documentation.
pub(crate) fn check_screens(ui: &AppWindow, shell: &mut Shell) {
    if !shell.slide_show.presenter.dedicated {
        return;
    }
    if screens(ui.window()).list.len() >= 2 {
        return;
    }
    let p = &mut shell.slide_show.presenter;
    p.dedicated = false;
    if let Some(aud) = &p.audience {
        aud.window().set_fullscreen(false);
        aud.window()
            .set_size(LogicalSize::new(ORDINARY.0, ORDINARY.1));
    }
    p.placed.push(Placed {
        window: Which::Audience,
        screen: None,
        fullscreen: false,
    });
    ui.global::<PresenterForm>().set_can_swap(false);
}

// --- Buttons and keys of the presenter view ---

/// A button of the presenter's layer: 1 previous, 2 next, 3 black screen
/// (and back), 4 end the show, 5 pause and continue the timer, 6 reset it,
/// 7 and 8 the notes bigger and smaller, 9 swap the screens.
pub(crate) fn act(ui: &AppWindow, shell: &mut Shell, code: i32) {
    use slint::platform::Key;
    if !shell.slide_show.presenter.on {
        return;
    }
    let now = slides_show::now(shell);
    match code {
        1 => slides_show::key(ui, shell, &char::from(Key::LeftArrow).to_string(), false),
        2 => slides_show::key(ui, shell, &char::from(Key::RightArrow).to_string(), false),
        3 => {
            let Some(tab) = shell.active_slides() else {
                return;
            };
            tab.view.show_tick(now);
            let blank = tab.view.show_blank();
            tab.view.show_set_blank(if blank.is_none() {
                Some(Blank::Black)
            } else {
                None
            });
            slides_show::redraw(ui, shell);
        }
        4 => slides_show::abort(ui, shell),
        5 => {
            let p = &mut shell.slide_show.presenter;
            match p.paused_at.take() {
                Some(at) => p.paused_total += now.saturating_sub(at),
                None => p.paused_at = Some(now),
            }
            update_clock(ui, shell, now);
        }
        6 => {
            let p = &mut shell.slide_show.presenter;
            p.origin = now;
            p.paused_total = 0;
            if p.paused_at.is_some() {
                p.paused_at = Some(now);
            }
            update_clock(ui, shell, now);
        }
        7 | 8 => {
            let p = &mut shell.slide_show.presenter;
            let step = if code == 7 { NOTES_STEP } else { -NOTES_STEP };
            p.notes_size = (p.notes_size() + step).clamp(NOTES_MIN, NOTES_MAX);
            ui.global::<PresenterForm>().set_notes_size(p.notes_size);
        }
        9 => swap(ui, shell),
        _ => {}
    }
}

/// A thumbnail was clicked: jump to that slide (a hidden slide too: the
/// show only skips hidden slides when it goes on by itself).
pub(crate) fn jump(ui: &AppWindow, shell: &mut Shell, index: i32) {
    if !shell.slide_show.presenter.on {
        return;
    }
    let now = slides_show::now(shell);
    let Some(tab) = shell.active_slides() else {
        return;
    };
    tab.view.show_tick(now);
    // Only a slide that is there; a hidden one is jumped to by hand.
    if let Ok(index) = usize::try_from(index)
        && index < tab.view.count()
    {
        tab.view.show_jump(index);
    }
    slides_show::redraw(ui, shell);
}

/// A key in the show that is the presenter view's: `D` swaps the screens.
/// Returns whether it was taken.
pub(crate) fn key(ui: &AppWindow, shell: &mut Shell, text: &str) -> bool {
    if shell.slide_show.presenter.on && matches!(text, "d" | "D") {
        swap(ui, shell);
        return true;
    }
    false
}

/// Exchange the audience's screen and the presenter's, when there are two.
fn swap(ui: &AppWindow, shell: &mut Shell) {
    let found = screens(ui.window());
    if found.list.len() < 2 {
        return;
    }
    let p = &mut shell.slide_show.presenter;
    // The plan is made from the screens as they were at the start.
    p.swapped = !p.swapped;
    let base = if p.screens.list.len() >= 2 {
        p.screens.clone()
    } else {
        found
    };
    let pick = p.pick.clone();
    let planned = plan(&base, &pick, p.swapped);
    p.screens = base;
    place(ui, shell, &planned);
    slides_show::redraw(ui, shell);
}
