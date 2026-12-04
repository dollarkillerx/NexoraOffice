//! Smart guides and drawing guides of a presentation, in the window.
//!
//! The View menu has, for a presentation: "Smart Guides" (540, checked; on
//! to begin with), "Guides" (541, checked; the drawing guides are hidden to
//! begin with), "Add Vertical Guide" (542), "Add Horizontal Guide" (543) and
//! "Clear Guides" (544). They are off in a Word, workbook or other tab, while
//! a show runs and while an input method composes.
//!
//! - Whether smart guides are on is a setting of the application, kept in the
//!   settings file (`smart_guides`) and given to every presentation as it is
//!   opened; switching it changes every open presentation. Whether the
//!   drawing guides are shown belongs to the presentation's window (the
//!   view), not to the file.
//! - Alt (Option) held during a drag turns snapping off for that drag: the
//!   pointer events of the slide carry the modifiers, `app.slint` keeps the
//!   Alt state of the last move or press in `drag-alt` (as `drag-shift` has
//!   the Shift state) and `slides_ui::pointer_drag` hands both to
//!   `SlideView::drag_with`.
//! - While a guide is dragged the status bar says where it is, in
//!   centimetres from the left or top edge of the slide, or that letting go
//!   deletes it (the pointer is off the slide).

use aster_shell::i18n::{self, Language};
use aster_slides::GuideOrientation;
use aster_surface::slide_view::SlideView;
use slint::ComponentHandle;

use super::slides_ui::after_change;
use super::{AppWindow, FillText, Shell};

/// The `slide-command` codes.
pub(crate) const SMART: i32 = 540;
pub(crate) const SHOW: i32 = 541;
pub(crate) const ADD_VERTICAL: i32 = 542;
pub(crate) const ADD_HORIZONTAL: i32 = 543;
pub(crate) const CLEAR: i32 = 544;

/// EMU in a centimetre.
const EMU_CM: f64 = 360_000.0;

/// Tell the View menu what its items may do and what its marks show.
pub(crate) fn sync(ui: &AppWindow, view: &SlideView, idle: bool) {
    let more = ui.global::<FillText>();
    more.set_can_view(idle && view.count() > 0);
    more.set_can_guide_add(idle && view.can_add_guide());
    more.set_can_guide_clear(idle && !view.presentation().guides.is_empty());
    more.set_st_smart(view.smart_guides());
    more.set_st_guides(view.guides_shown());
}

/// Write the marks from the state `sync` left in the window (nothing is
/// checked in another kind of tab).
pub(crate) fn sync_marks(ui: &AppWindow) {
    let more = ui.global::<FillText>();
    let on = ui.get_viewer() == 2;
    more.set_m_smart(on && more.get_st_smart());
    more.set_m_guides(on && more.get_st_guides());
}

/// One of the items of this module. Returns whether `item` was one of them.
pub(crate) fn command(ui: &AppWindow, shell: &mut Shell, item: i32) -> bool {
    if !(SMART..=CLEAR).contains(&item) {
        return false;
    }
    let Some(tab) = shell.active_slides() else {
        return true;
    };
    if tab.view.is_composing() || tab.view.is_presenting() {
        return true;
    }
    let view = &mut tab.view;
    match item {
        SMART => {
            let on = !view.smart_guides();
            set_smart_guides(shell, on);
            after_change(ui, shell);
            return true;
        }
        SHOW => {
            let shown = view.guides_shown();
            view.set_guides_shown(!shown);
            after_change(ui, shell);
            return true;
        }
        _ => {}
    }
    let done = match item {
        ADD_VERTICAL => view.add_guide(GuideOrientation::Vertical).is_some(),
        ADD_HORIZONTAL => view.add_guide(GuideOrientation::Horizontal).is_some(),
        _ => view.clear_guides(),
    };
    if done {
        after_change(ui, shell);
    } else {
        super::writer_ui::sync_menu_marks(ui, true);
    }
    true
}

/// Smart guides on or off in every open presentation, and kept for the next
/// start.
pub(crate) fn set_smart_guides(shell: &mut Shell, on: bool) {
    shell.settings.smart_guides = Some(on);
    shell.save_settings();
    shell.give_smart_guides();
}

/// The status bar's words for a guide being dragged (called after a drag
/// step): where it is, or that letting go deletes it; `None` when no guide
/// is being dragged.
pub(crate) fn drag_text(language: Language, view: &SlideView) -> Option<String> {
    let drag = view.guide_drag()?;
    let s = language.fill_strings();
    if drag.deleting {
        return Some(s.guide_status_delete.to_owned());
    }
    let cm = format!("{:.2}", drag.position as f64 / EMU_CM);
    let cm = cm.trim_end_matches('0').trim_end_matches('.');
    let template = match drag.orientation {
        GuideOrientation::Vertical => s.guide_status_v,
        GuideOrientation::Horizontal => s.guide_status_h,
    };
    Some(i18n::fill(template, "p", cm))
}

/// Say it in the status bar while a guide is dragged.
pub(crate) fn drag_status(ui: &AppWindow, shell: &mut Shell) {
    let language = shell.language;
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if let Some(text) = drag_text(language, &tab.view) {
        ui.set_status_note(text.into());
    }
}
