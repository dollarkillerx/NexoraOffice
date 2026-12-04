//! The dialogs of a presentation as one set: whether one is open, and
//! closing all of them without applying anything.
//!
//! A dialog belongs to the tab it was opened in. When another tab comes to
//! the front (a file opened from the Finder, the single-instance hand-over,
//! the tab closed from the menu, a recovered file), or a menu command that
//! changes the document is chosen behind the dimmed layer, the dialogs go
//! away: pressing OK in one would find the wrong tab (the apply code
//! refuses, but the dialog should not be on the screen at all). The Writer
//! and workbook dialogs do not close either way; they only refuse to apply
//! to another tab. This is done in one place (`after_tab_change` and the
//! menu handlers call it) rather than in each dialog.

use super::{AppWindow, DeckForm, FillText, Shell, SlideForm};
use slint::ComponentHandle;

/// Whether a dialog of a presentation is open.
pub(crate) fn any_open(ui: &AppWindow, shell: &Shell) -> bool {
    ui.global::<SlideForm>().get_open()
        || ui.global::<DeckForm>().get_open() != 0
        || ui.get_grad_open()
        || ui.get_alp_open()
        || ui.global::<FillText>().get_shadow_open()
        || ui.get_adj_open()
        || super::slides_picture::look_open(ui)
        || ui.get_spc_open()
        || ui.get_colour_open()
        || ui.get_export_open()
        || super::slides_presenter::settings_open(ui)
        || shell.slide_table_for.is_some()
}

/// Close every dialog of a presentation without applying it. The keyboard
/// goes back to the document in front when it is one the keys can reach.
pub(crate) fn close_all(ui: &AppWindow, shell: &mut Shell) {
    if !any_open(ui, shell) {
        return;
    }
    if ui.global::<SlideForm>().get_open() {
        super::slides_form::cancel(ui, shell);
    }
    if ui.global::<DeckForm>().get_open() != 0 {
        super::slides_deck::cancel(ui, shell);
    }
    if ui.get_grad_open() {
        super::slides_fill::cancel_gradient(ui, shell);
    }
    if ui.get_alp_open() {
        super::slides_fill::cancel_alpha(ui, shell);
    }
    if ui.global::<FillText>().get_shadow_open() {
        super::slides_shadow::cancel(ui, shell);
    }
    if ui.get_adj_open() {
        super::slides_insert::cancel_adjust(ui, shell);
    }
    if super::slides_picture::look_open(ui) {
        super::slides_picture::cancel_look(ui, shell);
    }
    if ui.get_spc_open() {
        super::slides_text::cancel_spacing(ui, shell);
    }
    if ui.get_colour_open() {
        super::colour_dialog::cancel(ui, shell);
    }
    if ui.get_export_open() {
        super::slides_export::cancel(ui, shell);
    }
    if super::slides_presenter::settings_open(ui) {
        super::slides_presenter::cancel_settings(ui, shell);
    }
    if shell.slide_table_for.is_some() {
        super::slides_table::cancel(ui, shell);
    }
}
