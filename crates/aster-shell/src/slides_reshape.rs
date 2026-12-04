//! Change Shape, and the status bar's words while an end of a connector or a
//! yellow adjust handle is dragged, in the window.
//!
//! Format → Shape → Change Shape has the same family submenus as the insert
//! gallery (`i18n_shapes::GALLERY` gives the shapes and `slides_insert` the
//! names, which the lists here take from the window's gallery lists, so there
//! is one table of names). A click sends `slide-reshape(family, index)`:
//! `SlideView::change_shape(preset)`, one step of undo for every selected
//! shape. A picture changes its outline the same way (the menu is the one of
//! Format → Shape; a picture's outline is its shape).
//!
//! Every item is enabled from `can_change_shape(kind)`: false while an input
//! method composes, with nothing that can change selected, for the shape a
//! selection already is, and for a line asked to become a plain shape (or
//! the reverse). The lists are written into the window with the answers
//! after every change of the selection or the slide, and only when they
//! differ from what the window has (a changed list builds the menu anew).
//! With no shape selected nothing is asked: every item is off.
//!
//! While a connector's end is dragged and snaps to a site, the status bar
//! says "Connect to site 3 of 4" (from `SlideView::snap_target`); while a
//! yellow adjust handle is dragged it says the adjust values of the shape.
//! Both go as soon as the pointer is released (`refresh_status`).

use aster_shell::i18n::Strings;
use aster_shell::i18n_shapes::GALLERY;
use aster_surface::slide_view::SlideView;
use slint::{Model, ModelRc, SharedString, VecModel};

use super::slides_ui::after_change;
use super::{AppWindow, ReshapeItem, Shell, i18n};

/// The lists of the families as the window holds them, in the order of
/// [`GALLERY`].
fn current(ui: &AppWindow, family: usize) -> ModelRc<ReshapeItem> {
    match family {
        0 => ui.get_reshape_basic(),
        1 => ui.get_reshape_arrows(),
        2 => ui.get_reshape_stars(),
        3 => ui.get_reshape_callouts(),
        4 => ui.get_reshape_flowchart(),
        5 => ui.get_reshape_brackets(),
        6 => ui.get_reshape_equation(),
        _ => ui.get_reshape_lines(),
    }
}

fn put(ui: &AppWindow, family: usize, items: Vec<ReshapeItem>) {
    let model = ModelRc::new(VecModel::from(items));
    match family {
        0 => ui.set_reshape_basic(model),
        1 => ui.set_reshape_arrows(model),
        2 => ui.set_reshape_stars(model),
        3 => ui.set_reshape_callouts(model),
        4 => ui.set_reshape_flowchart(model),
        5 => ui.set_reshape_brackets(model),
        6 => ui.set_reshape_equation(model),
        _ => ui.set_reshape_lines(model),
    }
}

/// The names the window's insert gallery shows for a family.
fn names(ui: &AppWindow, family: usize) -> ModelRc<SharedString> {
    match family {
        0 => ui.get_gallery_basic(),
        1 => ui.get_gallery_arrows(),
        2 => ui.get_gallery_stars(),
        3 => ui.get_gallery_callouts(),
        4 => ui.get_gallery_flowchart(),
        5 => ui.get_gallery_brackets(),
        6 => ui.get_gallery_equation(),
        _ => ui.get_gallery_lines(),
    }
}

/// Tell the Change Shape menu which shapes the selection may become.
pub(crate) fn sync(ui: &AppWindow, view: &SlideView) {
    let anything = !view.is_composing() && !view.selection().shapes().is_empty();
    for (family, presets) in GALLERY.iter().enumerate() {
        let shown = names(ui, family);
        let items: Vec<ReshapeItem> = presets
            .iter()
            .enumerate()
            .map(|(i, preset)| ReshapeItem {
                name: shown.row_data(i).unwrap_or_else(|| (*preset).into()),
                enabled: anything && view.can_change_shape(preset),
            })
            .collect();
        let held = current(ui, family);
        let same = held.row_count() == items.len()
            && items
                .iter()
                .enumerate()
                .all(|(i, item)| held.row_data(i).as_ref() == Some(item));
        if !same {
            put(ui, family, items);
        }
    }
}

/// Change the selected shapes into shape `index` of `family` of the
/// gallery. A family or index the gallery does not have changes nothing.
pub(crate) fn reshape(ui: &AppWindow, shell: &mut Shell, family: i32, index: i32) {
    let Some(preset) = usize::try_from(family)
        .ok()
        .and_then(|f| GALLERY.get(f))
        .zip(usize::try_from(index).ok())
        .and_then(|(names, i)| names.get(i))
        .copied()
    else {
        return;
    };
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if tab.view.is_composing() {
        return;
    }
    if tab.view.change_shape(preset) {
        after_change(ui, shell);
    }
    ui.invoke_focus_document();
}

/// What the status bar says about the drag in progress: the site a
/// connector's end would be glued to, or the adjust values of the shape
/// whose yellow handle is dragged. `None` when neither is going on.
pub(crate) fn notice(strings: &Strings, view: &SlideView) -> Option<String> {
    if let Some(target) = view.snap_target() {
        let said = i18n::fill(
            strings.reshape_connect,
            "site",
            &(target.site + 1).to_string(),
        );
        return Some(i18n::fill(&said, "count", &target.sites.to_string()));
    }
    if view.is_dragging_adjust() {
        let values: Vec<String> = view
            .shape_adjust()?
            .iter()
            .map(|(_, now)| format!("{}%", super::slides_insert::percent_text(*now)))
            .collect();
        if !values.is_empty() {
            return Some(i18n::fill(
                strings.reshape_adjust,
                "values",
                &values.join(", "),
            ));
        }
    }
    None
}

/// The pointer moved with the button down: while a connector's end or an
/// adjust handle is dragged the status bar follows (nothing else is
/// refreshed on a drag step).
pub(crate) fn drag_status(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if !(tab.view.is_dragging_connector_end() || tab.view.is_dragging_adjust()) {
        return;
    }
    let text = notice(strings, &tab.view).unwrap_or_default();
    if ui.get_status_notice().as_str() != text {
        ui.set_status_notice(text.into());
    }
}
