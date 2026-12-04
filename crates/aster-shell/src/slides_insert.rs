//! The shape gallery of a presentation and the adjust values of a preset
//! shape, in the window.
//!
//! Format → Shape has a submenu for each family of preset shapes (basic shapes,
//! block arrows, stars, callouts, flowchart, brackets and braces, equation
//! shapes, lines and connectors); between them they list every shape
//! `aster_shapes::preset_names` knows (the table of `aster_shell::i18n_shapes`
//! gives the order and the names in the eight languages). A click inserts the
//! shape with `SlideView::insert_shape(NewShape::Preset(name))` and selects
//! it, as the seven shapes of the toolbar's list are. The toolbar's list stays
//! short: it has those seven and nothing for the others (a toolbar button
//! cannot open a menu of the menu bar). Connectors get no text.
//!
//! "Adjust Shape…" (`slide-command` 140, enabled from `can_adjust`) opens a
//! dialog with one field for each adjust value of the selected shape, in
//! percent of the shape's shorter side with one decimal, the range the preset
//! allows beside it and a Reset that puts the default back. OK sets every
//! value that was changed with `SlideView::set_adjusts`, one step of undo;
//! a value out of its range is said in the dialog, which stays open. The
//! values are named "Adjustment 1", "Adjustment 2" and so on in the order the
//! shape lists them. There are no drag handles for the adjust values on the
//! slide in this batch (the view has none).
//!
//! The Format menu's gallery sends `slide-gallery(family, index)`; nothing here
//! acts while an input method composes.

use aster_shapes::AdjustSpec;
use aster_shell::i18n::Strings;
use aster_shell::i18n_shapes::{self, GALLERY};
use aster_shell::tabs::TabId;
use aster_surface::slide_view::{NewShape, SlideView};
use slint::{ModelRc, SharedString, VecModel};

use super::slides_ui::after_change;
use super::{AdjRow, AppWindow, Shell, i18n};
use aster_shell::i18n::Language;

/// The `slide-command` code of "Adjust Shape…".
pub(crate) const ADJUST: i32 = 140;

/// Tell the menu whether Adjust Shape may be used.
pub(crate) fn sync(ui: &AppWindow, view: &SlideView) {
    ui.set_slide_can_adjust(!view.is_composing() && view.can_adjust());
}

/// The names of the shapes of each family, in the language, into the
/// properties the Shape submenus list (called when the language is set).
pub(crate) fn set_names(ui: &AppWindow, language: Language) {
    let model = |family: usize| {
        let names: Vec<SharedString> = GALLERY[family]
            .iter()
            .map(|preset| SharedString::from(i18n_shapes::name(language, preset).unwrap_or(preset)))
            .collect();
        ModelRc::new(VecModel::from(names))
    };
    ui.set_gallery_basic(model(0));
    ui.set_gallery_arrows(model(1));
    ui.set_gallery_stars(model(2));
    ui.set_gallery_callouts(model(3));
    ui.set_gallery_flowchart(model(4));
    ui.set_gallery_brackets(model(5));
    ui.set_gallery_equation(model(6));
    ui.set_gallery_lines(model(7));
}

/// Insert the shape `index` of `family` of the gallery. A family or index
/// the gallery does not have changes nothing.
pub(crate) fn insert(ui: &AppWindow, shell: &mut Shell, family: i32, index: i32) {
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
    if tab.view.insert_shape(NewShape::Preset(preset)) {
        after_change(ui, shell);
    }
    ui.invoke_focus_document();
}

/// "Adjust Shape…". Returns whether `item` was this item.
pub(crate) fn command(ui: &AppWindow, shell: &mut Shell, item: i32) -> bool {
    if item != ADJUST {
        return false;
    }
    let Some(tab) = shell.active_slides() else {
        return true;
    };
    if tab.view.is_composing() || !tab.view.can_adjust() {
        return true;
    }
    open_adjust(ui, shell);
    true
}

// --- The adjust dialog ---

/// One adjust value as the dialog holds it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AdjustField {
    pub name: String,
    /// What the shape has, the preset's default and its range, in the file's
    /// units (100000 is a whole).
    pub default: f64,
    pub min: f64,
    pub max: f64,
    /// The text the field was opened with, and the text in it now.
    pub shown: String,
    pub text: String,
}

/// The adjust dialog's fields.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AdjustForm {
    pub fields: Vec<AdjustField>,
}

/// A value of the file's units in percent of the shorter side, with one
/// decimal (a whole number has none).
pub(crate) fn percent_text(value: f64) -> String {
    let percent = value / 1000.0;
    if (percent - percent.round()).abs() < 0.05 {
        format!("{:.0}", percent.round())
    } else {
        format!("{percent:.1}")
    }
}

/// A percent typed by the user in the file's units; a comma may be the
/// decimal mark. `None` for what is no number.
pub(crate) fn parse_percent(text: &str) -> Option<f64> {
    let value: f64 = text.trim().replace(',', ".").parse().ok()?;
    value.is_finite().then(|| (value * 1000.0).round())
}

impl AdjustForm {
    /// The form for the values of a shape (`SlideView::shape_adjust`).
    pub(crate) fn of(values: &[(AdjustSpec, f64)]) -> Self {
        Self {
            fields: values
                .iter()
                .map(|(spec, now)| {
                    let shown = percent_text(*now);
                    AdjustField {
                        name: spec.name.clone(),
                        default: spec.default,
                        min: spec.min,
                        max: spec.max,
                        text: shown.clone(),
                        shown,
                    }
                })
                .collect(),
        }
    }

    /// The values that were changed, in the file's units, or the field (from
    /// 0) whose text is no number in the range of its value. A field left as
    /// it was is not a change (its value may have more decimals than shown).
    pub(crate) fn changes(&self) -> Result<Vec<(String, f64)>, usize> {
        let mut changes = Vec::new();
        for (i, field) in self.fields.iter().enumerate() {
            if field.text.trim() == field.shown.trim() {
                continue;
            }
            let mut value = parse_percent(&field.text).ok_or(i)?;
            // The text of the default is the default itself, not its rounding.
            if field.text.trim() == percent_text(field.default) {
                value = field.default;
            }
            if value < field.min.round() || value > field.max.round() {
                return Err(i);
            }
            changes.push((field.name.clone(), value));
        }
        Ok(changes)
    }

    /// Put the default of field `i` back into its text. False for a field
    /// that is not there.
    pub(crate) fn reset(&mut self, i: usize) -> bool {
        let Some(field) = self.fields.get_mut(i) else {
            return false;
        };
        field.text = percent_text(field.default);
        true
    }
}

/// What the adjust dialog was opened with.
#[derive(Clone, Debug)]
pub(crate) struct AdjustState {
    tab: TabId,
    form: AdjustForm,
}

fn show_adjust(ui: &AppWindow, strings: &Strings, form: &AdjustForm) {
    let rows: Vec<AdjRow> = form
        .fields
        .iter()
        .enumerate()
        .map(|(i, field)| AdjRow {
            label: i18n::fill(strings.adjust_label, "n", &(i + 1).to_string()).into(),
            value: field.text.as_str().into(),
            range: format!("{} – {}", percent_text(field.min), percent_text(field.max)).into(),
        })
        .collect();
    ui.set_adj_rows(ModelRc::new(VecModel::from(rows)));
}

fn open_adjust(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let strings = shell.language.strings();
    let Some(tab) = shell.active_slides() else {
        return;
    };
    let Some(values) = tab.view.shape_adjust() else {
        return;
    };
    let form = AdjustForm::of(&values);
    show_adjust(ui, strings, &form);
    ui.set_adj_problem(SharedString::new());
    shell.shape_dialogs.adjust = Some(AdjustState { tab: id, form });
    ui.set_adj_open(true);
}

/// A field of the adjust dialog was typed into.
pub(crate) fn adjust_edited(ui: &AppWindow, shell: &mut Shell, row: i32, text: &str) {
    let Some(state) = shell.shape_dialogs.adjust.as_mut() else {
        return;
    };
    if let Some(field) = usize::try_from(row)
        .ok()
        .and_then(|i| state.form.fields.get_mut(i))
    {
        field.text = text.to_owned();
        ui.set_adj_problem(SharedString::new());
    }
}

/// Reset of a field of the adjust dialog.
pub(crate) fn adjust_reset(ui: &AppWindow, shell: &mut Shell, row: i32) {
    let strings = shell.language.strings();
    let Some(state) = shell.shape_dialogs.adjust.as_mut() else {
        return;
    };
    if usize::try_from(row).is_ok_and(|i| state.form.reset(i)) {
        ui.set_adj_problem(SharedString::new());
        show_adjust(ui, strings, &state.form);
    }
}

/// The words for a field whose value is wrong.
pub(crate) fn adjust_message(strings: &Strings, field: &AdjustField, index: usize) -> String {
    let said = i18n::fill(strings.adjust_err, "n", &(index + 1).to_string());
    let said = i18n::fill(&said, "min", &percent_text(field.min));
    i18n::fill(&said, "max", &percent_text(field.max))
}

/// OK in the adjust dialog: a wrong value is said and the dialog stays; else
/// it closes and the changed values are set in one step of undo.
pub(crate) fn accept_adjust(ui: &AppWindow, shell: &mut Shell) {
    let Some(state) = shell.shape_dialogs.adjust.as_ref() else {
        ui.set_adj_open(false);
        return;
    };
    let tab_id = state.tab;
    let changes = match state.form.changes() {
        Ok(changes) => changes,
        Err(i) => {
            let said = adjust_message(shell.language.strings(), &state.form.fields[i], i);
            ui.set_adj_problem(said.into());
            return;
        }
    };
    ui.set_adj_open(false);
    shell.shape_dialogs.adjust = None;
    if shell.tabs.active_id() == Some(tab_id)
        && let Some(tab) = shell.active_slides()
        && tab.view.set_adjusts(&changes)
    {
        after_change(ui, shell);
    }
    ui.invoke_focus_document();
}

/// Escape or Cancel in the adjust dialog.
pub(crate) fn cancel_adjust(ui: &AppWindow, shell: &mut Shell) {
    ui.set_adj_open(false);
    shell.shape_dialogs.adjust = None;
    ui.invoke_focus_document();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(name: &str, default: f64, min: f64, max: f64) -> AdjustSpec {
        AdjustSpec {
            name: name.into(),
            default,
            min,
            max,
        }
    }

    #[test]
    fn values_are_shown_in_percent_with_one_decimal() {
        assert_eq!(percent_text(37_500.0), "37.5");
        assert_eq!(percent_text(50_000.0), "50");
        assert_eq!(percent_text(0.0), "0");
        assert_eq!(percent_text(-12_500.0), "-12.5");
        assert_eq!(percent_text(16_667.0), "16.7");
        assert_eq!(parse_percent("37.5"), Some(37_500.0));
        assert_eq!(parse_percent(" 12,5 "), Some(12_500.0));
        assert_eq!(parse_percent("abc"), None);
        assert_eq!(parse_percent(""), None);
        assert_eq!(parse_percent("NaN"), None);
        assert_eq!(parse_percent("inf"), None);
    }

    #[test]
    fn only_changed_fields_are_values_and_they_are_held_to_their_range() {
        let mut form = AdjustForm::of(&[
            (spec("adj1", 16_667.0, 0.0, 50_000.0), 16_667.0),
            (spec("adj2", 50_000.0, -20_000.0, 120_000.0), 50_000.0),
        ]);
        assert_eq!(form.changes(), Ok(Vec::new()));
        form.fields[0].text = "25".into();
        assert_eq!(form.changes(), Ok(vec![("adj1".to_owned(), 25_000.0)]));
        form.fields[1].text = "130".into();
        assert_eq!(form.changes(), Err(1));
        form.fields[1].text = "-20".into();
        assert_eq!(
            form.changes(),
            Ok(vec![
                ("adj1".to_owned(), 25_000.0),
                ("adj2".to_owned(), -20_000.0)
            ])
        );
        form.fields[0].text = "x".into();
        assert_eq!(form.changes(), Err(0));
        // Reset puts the default back, which is then a change when it
        // differs from what was shown.
        form.fields[0].text = "30".into();
        assert!(form.reset(0) && !form.reset(5));
        assert_eq!(form.fields[0].text, percent_text(16_667.0));
    }

    #[test]
    fn the_message_names_the_value_and_its_range() {
        for language in Language::ALL {
            let strings = language.strings();
            let field = AdjustField {
                name: "adj".into(),
                default: 0.0,
                min: 0.0,
                max: 50_000.0,
                shown: String::new(),
                text: String::new(),
            };
            let said = adjust_message(strings, &field, 1);
            assert!(!said.contains('{'), "{said}");
            assert!(said.contains('2') && said.contains("50"), "{said}");
        }
    }
}
