//! The date and the time of day of the person using the window, for the
//! presentations: date and time fields show them live.
//!
//! The view only knows UTC unless it is told (`set_today`, `set_clock`). Every
//! presentation tab gets the local date and time when it is opened or made
//! (`give`), and one timer for the whole window keeps them current (`start`,
//! once a minute): it does nothing while no presentation tab is open, and the
//! view redraws only when what it was told changed. Fields with seconds
//! therefore follow by the minute, not by the second.
//!
//! The "now" is read in one place (`ClockDriver::now`) so that tests can put
//! a fixed one in `fake`; no test depends on the machine's clock.

use std::time::Duration;

use aster_surface::slide_view::SlideView;
use chrono::{Datelike, Local, Timelike};
use slint::{ComponentHandle, Timer, TimerMode};

use super::{AppWindow, Shell, deliver};

/// How often the window's clock reaches the presentations.
const EVERY: Duration = Duration::from_secs(60);

/// A date and a time of day: year, month and day; hour (0 to 23), minute and
/// second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Now {
    pub(crate) date: (i32, u32, u32),
    pub(crate) time: (u32, u32, u32),
}

/// The window's clock and its timer.
#[derive(Default)]
pub(crate) struct ClockDriver {
    timer: Timer,
    /// The time to use instead of the machine's (tests).
    pub(crate) fake: Option<Now>,
    /// The date the open presentations were last given by the timer.
    day: Option<(i32, u32, u32)>,
}

impl ClockDriver {
    /// The local date and time of day now.
    pub(crate) fn now(&self) -> Now {
        self.fake.unwrap_or_else(|| {
            let now = Local::now();
            Now {
                date: (now.year(), now.month(), now.day()),
                time: (now.hour(), now.minute(), now.second()),
            }
        })
    }

    /// Tell a presentation's view the local date and time.
    pub(crate) fn give(&self, view: &mut SlideView) {
        let now = self.now();
        view.set_today(now.date.0, now.date.1, now.date.2);
        view.set_clock(now.time.0, now.time.1, now.time.2);
    }
}

/// Start the timer of the window: every minute every presentation is told the
/// time again. Called once, when the window is set up.
pub(crate) fn start(ui: &AppWindow, shell: &mut Shell) {
    let weak = ui.as_weak();
    shell
        .clock
        .timer
        .start(TimerMode::Repeated, EVERY, move || {
            if let Some(ui) = weak.upgrade() {
                deliver(ui, Box::new(tick));
            }
        });
}

/// The timer fired (or a test asks): tell every open presentation the date and
/// the time, every workbook the date, and draw the one in front if it changed.
pub(crate) fn tick(ui: &AppWindow, shell: &mut Shell) {
    let now = shell.clock.now();
    // `set_today` forgets what is drawn, so it is given again only when the
    // day changed; `set_clock` does nothing when the minute is the same.
    let new_day = shell.clock.day != Some(now.date);
    let mut any = false;
    for content in shell.contents.values_mut() {
        match content {
            super::Content::Slides(tab) => {
                any = true;
                if new_day {
                    tab.view.set_today(now.date.0, now.date.1, now.date.2);
                }
                tab.view.set_clock(now.time.0, now.time.1, now.time.2);
            }
            // A workbook's date rules and filters count from the day too.
            super::Content::Sheet(tab) => {
                let before = tab.view.today();
                tab.set_today(now.date);
                any |= tab.view.today() != before;
            }
            _ => {}
        }
    }
    if any {
        shell.clock.day = Some(now.date);
        super::present(ui, shell);
    }
}
