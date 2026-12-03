//! The borders and shading of paragraphs, in the window: the Format menu's
//! "Borders and Shading…" and its dialog (`ui/para_border_dialog.slint`).
//!
//! What the fields hold and how they become the patch the view takes is in
//! `aster_shell::para_border_form`; this module opens the dialog on what the
//! selected paragraphs have, reads the fields back, and keeps the dialog
//! open, saying in its message line what is wrong, until the form is taken.

use aster_shell::dialog_forms::{self, hex_text};
use aster_shell::para_border_form::{self, ParaBorderForm};
use aster_shell::tabs::TabId;
use aster_shell::toolbar::PALETTE;
use aster_shell::writer_tab::DocTab;
use slint::SharedString;

use super::writer_dialogs::palette_model;
use super::writer_ui::after_edit;
use super::{AppWindow, Shell};

/// What the dialog was opened with.
pub(crate) struct BordersState {
    tab: TabId,
    shown: ParaBorderForm,
}

/// Tell the menu whether the paragraphs can be given borders.
pub(crate) fn sync(ui: &AppWindow, tab: &DocTab) {
    ui.set_doc_can_para_borders(tab.view.can_set_paragraph_borders());
}

/// No Word document in front.
pub(crate) fn clear(ui: &AppWindow) {
    ui.set_doc_can_para_borders(false);
}

fn show(ui: &AppWindow, form: &ParaBorderForm) {
    ui.set_pb_preset(form.preset);
    ui.set_pb_left(form.sides[0]);
    ui.set_pb_top(form.sides[1]);
    ui.set_pb_right(form.sides[2]);
    ui.set_pb_bottom(form.sides[3]);
    ui.set_pb_between(form.sides[4]);
    ui.set_pb_style(form.style);
    ui.set_pb_width(form.width.as_str().into());
    ui.set_pb_color(form.color.as_str().into());
    ui.set_pb_distance(form.distance.as_str().into());
    ui.set_pb_shading(form.shading);
    ui.set_pb_shading_color(form.shading_color.as_str().into());
    ui.set_pb_problem(SharedString::new());
}

/// The form as the fields hold it now.
fn read(ui: &AppWindow) -> ParaBorderForm {
    ParaBorderForm {
        preset: ui.get_pb_preset(),
        sides: [
            ui.get_pb_left(),
            ui.get_pb_top(),
            ui.get_pb_right(),
            ui.get_pb_bottom(),
            ui.get_pb_between(),
        ],
        style: ui.get_pb_style(),
        width: ui.get_pb_width().to_string(),
        color: ui.get_pb_color().to_string(),
        distance: ui.get_pb_distance().to_string(),
        shading: ui.get_pb_shading(),
        shading_color: ui.get_pb_shading_color().to_string(),
    }
}

/// Open the dialog on the selected paragraphs: what they do not share starts
/// as mixed. Not where the view cannot set borders (an input method
/// composes).
pub(crate) fn open(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.doc(id) else {
        return;
    };
    if !tab.view.can_set_paragraph_borders() {
        return;
    }
    let shown = ParaBorderForm::of(&tab.view.paragraph_borders());
    show(ui, &shown);
    ui.set_pb_palette(palette_model());
    shell.doc_pborders = Some(BordersState { tab: id, shown });
    ui.set_pb_open(true);
}

/// A preset chip was clicked: the boxes follow it.
pub(crate) fn preset_chosen(ui: &AppWindow, shell: &mut Shell, index: i32) {
    if shell.doc_pborders.is_none() {
        return;
    }
    let mut form = read(ui);
    form.choose_preset(index);
    ui.set_pb_preset(form.preset);
    ui.set_pb_left(form.sides[0]);
    ui.set_pb_top(form.sides[1]);
    ui.set_pb_right(form.sides[2]);
    ui.set_pb_bottom(form.sides[3]);
    ui.set_pb_between(form.sides[4]);
}

/// A box was switched: the preset chip follows.
pub(crate) fn side_edited(ui: &AppWindow, shell: &mut Shell) {
    if shell.doc_pborders.is_none() {
        return;
    }
    let mut form = read(ui);
    form.sides_edited();
    ui.set_pb_preset(form.preset);
}

/// A swatch of the palette clicked: its colour goes in the line colour
/// (`target` 0) or the shading colour (1), and a shading colour chooses
/// "colour".
pub(crate) fn swatch(ui: &AppWindow, shell: &mut Shell, target: i32, index: i32) {
    if shell.doc_pborders.is_none() {
        return;
    }
    let Some(color) = usize::try_from(index).ok().and_then(|i| PALETTE.get(i)) else {
        return;
    };
    let hex: SharedString = hex_text(*color).into();
    if target == 0 {
        ui.set_pb_color(hex);
    } else {
        ui.set_pb_shading_color(hex);
        ui.set_pb_shading(1);
    }
}

/// OK: the parts that were changed are set together, one step of undo (and
/// a tracked formatting change while tracking). A colour that is not one, or
/// a width or distance the view refuses, keeps the dialog open and says
/// which line and which range in the message line.
pub(crate) fn accept(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(state) = shell.doc_pborders.as_ref() else {
        return;
    };
    let id = state.tab;
    let form = read(ui);
    let shown = state.shown.clone();
    let Some(tab) = shell.doc(id) else {
        ui.set_pb_open(false);
        shell.doc_pborders = None;
        return;
    };
    let patch = match form.to_patch(&shown, &tab.view.paragraph_borders()) {
        Ok(patch) => patch,
        Err(problem) => {
            return ui.set_pb_problem(dialog_forms::message(strings, problem).into());
        }
    };
    match tab.view.set_paragraph_borders(patch) {
        Err(error) => ui.set_pb_problem(para_border_form::error_message(strings, error).into()),
        Ok(changed) => {
            ui.set_pb_open(false);
            shell.doc_pborders = None;
            if changed {
                after_edit(ui, shell);
            }
            ui.invoke_focus_document();
        }
    }
}

/// Cancel (or Esc): nothing changes.
pub(crate) fn cancel(ui: &AppWindow, shell: &mut Shell) {
    ui.set_pb_open(false);
    shell.doc_pborders = None;
    ui.invoke_focus_document();
}
