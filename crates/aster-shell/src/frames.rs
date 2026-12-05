//! The count of `present` calls folded into one drawn frame, and the optional
//! frame log.
//!
//! Setting `ASTER_FRAME_LOG` to a file name makes the program append one line
//! to that file for every frame it draws into the document area:
//!
//! ```text
//! surface=slides size=1740x1000 render_ms=3.412 copy_ms=0.981 presents=7
//! ```
//!
//! `surface` is the kind of document (`markdown`, `preview`, `writer`,
//! `sheet`, `slides`, `pdf`, `show`), `size` the pixels drawn, `render_ms` the
//! time in the surface's `render`, `copy_ms` the time spent turning the pixels
//! into a Slint image, and `presents` how many requests to draw were folded
//! into this frame (see `present` in `main.rs`). Without the variable nothing
//! is recorded; a frame costs three more clock reads.

use std::cell::{Cell, RefCell};
use std::fs::File;
use std::io::Write;

use aster_surface::host::FrameTimes;

use aster_shell::tabs::TabId;

/// A show's picture and whose it is, at what size in pixels.
type HeldShow = (slint::Image, (TabId, u16, u16));

thread_local! {
    /// Requests to draw since the last frame was drawn.
    static REQUESTS: Cell<u32> = const { Cell::new(0) };
    /// A frame is already waiting to be drawn.
    static WAITING: Cell<bool> = const { Cell::new(false) };
    /// The tab whose picture is in Slint's `frame` property.
    static SHOWN: Cell<Option<TabId>> = const { Cell::new(None) };
    /// See [`held_show`].
    static SHOW: RefCell<Option<HeldShow>> = const { RefCell::new(None) };
    /// The log file: not looked for yet, absent, or open.
    static LOG: RefCell<Option<Option<File>>> = const { RefCell::new(None) };
    /// Tests draw at once unless they ask for the real behaviour.
    #[cfg(test)]
    static DEFER_IN_TESTS: Cell<bool> = const { Cell::new(false) };
}

/// One more request to draw. Returns whether a frame is already waiting.
pub(crate) fn request() -> bool {
    REQUESTS.with(|n| n.set(n.get().saturating_add(1)));
    WAITING.with(|w| w.replace(true))
}

/// A frame is being drawn now: how many requests it answers.
pub(crate) fn take() -> u32 {
    WAITING.with(|w| w.set(false));
    REQUESTS.with(|n| n.replace(0))
}

/// Slint holds the last picture of this tab, so a tab with nothing new to
/// draw needs no new image.
pub(crate) fn is_shown(tab: TabId) -> bool {
    SHOWN.with(|s| s.get() == Some(tab))
}

/// Slint now holds a picture of this tab.
pub(crate) fn set_shown(tab: TabId) {
    SHOWN.with(|s| s.set(Some(tab)));
}

/// The picture Slint holds is not the tab's any more (a show took the area).
pub(crate) fn forget_shown() {
    SHOWN.with(|s| s.set(None));
}

/// The picture of the show last made, and whose and how big: a show that has nothing
/// new to draw is handed the same picture again without a copy of the pixels.
pub(crate) fn held_show(key: (TabId, u16, u16)) -> Option<slint::Image> {
    SHOW.with(|s| {
        s.borrow()
            .as_ref()
            .filter(|(_, held)| *held == key)
            .map(|(image, _)| image.clone())
    })
}

pub(crate) fn hold_show(image: &slint::Image, key: (TabId, u16, u16)) {
    SHOW.with(|s| *s.borrow_mut() = Some((image.clone(), key)));
}

/// Whether a request waits for the event loop rather than drawing at once.
pub(crate) fn defers() -> bool {
    #[cfg(test)]
    return DEFER_IN_TESTS.with(Cell::get);
    #[cfg(not(test))]
    true
}

/// How many requests wait, for tests.
#[cfg(test)]
pub(crate) fn pending() -> u32 {
    REQUESTS.with(Cell::get)
}

/// Make tests behave like the program: requests wait for [`take`].
#[cfg(test)]
pub(crate) fn defer_in_tests(on: bool) {
    DEFER_IN_TESTS.with(|d| d.set(on));
}

/// Append a line for one drawn frame, if logging is on.
pub(crate) fn log(surface: &str, size: (u16, u16), times: FrameTimes, presents: u32) {
    LOG.with(|log| {
        let mut log = log.borrow_mut();
        let file = log.get_or_insert_with(|| {
            let path = std::env::var_os("ASTER_FRAME_LOG")?;
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .ok()
        });
        if let Some(file) = file {
            let _ = writeln!(
                file,
                "surface={surface} size={}x{} render_ms={:.3} copy_ms={:.3} presents={presents}",
                size.0, size.1, times.render_ms, times.copy_ms
            );
        }
    });
}
