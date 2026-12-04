//! Shadows of shapes in a presentation, in the window.
//!
//! Format → Shadow is a submenu: "No Shadow" (505), the nine presets of
//! PowerPoint (506 to 514, in the order of `ShadowPreset::ALL`: offset bottom
//! right, bottom, bottom left, right, centre, left, top right, top, top left)
//! and "Shadow Options…" (515), which opens a dialog for the colour, the
//! transparency, the blur and the distance (in points), the angle and
//! "rotate with shape". The items are for presentations only: in a Word or
//! workbook tab they are off. They are enabled from `can_set_shadow`; the
//! check mark follows `shadow()` and `shadow_preset()` (a shadow that is no
//! preset checks none of them; selected shapes whose shadows differ check
//! none).
//!
//! The dialog opens with the selection's shadow; when the selected shapes
//! have different ones, with the first one's and a note that they differ;
//! when none has a shadow, with the bottom-right preset's values. Its values
//! are checked when OK is pressed and a wrong one is said in the dialog,
//! which stays open; OK is one step of undo (`set_shadow`). The units are the
//! ones PowerPoint shows: blur 0 to 100 points and distance 0 to 200 points
//! (the model keeps EMU, 12700 to the point) with one decimal. A value whose
//! text was not touched keeps its exact value, so pressing OK on a shadow of
//! the file does not move it. Nothing here acts while an input method
//! composes.

use aster_shell::i18n::Language;
use aster_shell::tabs::TabId;
use aster_slides::{Shadow, ShadowPreset};
use aster_surface::slide_view::{Shared, SlideView};
use slint::{Color, ComponentHandle, ModelRc, SharedString, VecModel};

use super::colour_dialog::{hex_of, parse_hex};
use super::slides_ui::after_change;
use super::{AppWindow, FillText, Shell};

/// The `slide-command` codes: 505 no shadow, 506 to 514 the presets, 515 the
/// dialog.
pub(crate) const NONE: i32 = 505;
pub(crate) const PRESET_FIRST: i32 = 506;
pub(crate) const OPTIONS: i32 = 515;

/// EMU in a point.
const POINT: f64 = 12_700.0;

/// Tell the menu what it may do and what its marks show.
pub(crate) fn sync(ui: &AppWindow, view: &SlideView, idle: bool) {
    let more = ui.global::<FillText>();
    more.set_can_shadow(idle && view.can_set_shadow());
    more.set_st_shadow(if idle { state_of(view) } else { -1 });
}

/// What the check marks show: 0 no shadow, 1 to 9 a preset, 10 a shadow that
/// is no preset, -1 nothing to ask or the shapes differ.
pub(crate) fn state_of(view: &SlideView) -> i32 {
    match view.shadow() {
        Shared::Value(None) => 0,
        Shared::Value(Some(shadow)) => ShadowPreset::of(&shadow)
            .and_then(|p| ShadowPreset::ALL.iter().position(|a| *a == p))
            .map_or(10, |i| i as i32 + 1),
        _ => -1,
    }
}

/// Write the marks from the state `sync` left in the window.
pub(crate) fn sync_marks(ui: &AppWindow) {
    let more = ui.global::<FillText>();
    let state = if ui.get_viewer() == 2 {
        more.get_st_shadow()
    } else {
        -1
    };
    more.set_m_sh_none(state == 0);
    let marks = [
        FillText::set_m_sh_0,
        FillText::set_m_sh_1,
        FillText::set_m_sh_2,
        FillText::set_m_sh_3,
        FillText::set_m_sh_4,
        FillText::set_m_sh_5,
        FillText::set_m_sh_6,
        FillText::set_m_sh_7,
        FillText::set_m_sh_8,
    ];
    for (i, set) in marks.iter().enumerate() {
        set(&more, state == i as i32 + 1);
    }
}

/// One of the items of this module. Returns whether `item` was one of them.
pub(crate) fn command(ui: &AppWindow, shell: &mut Shell, item: i32) -> bool {
    if !(NONE..=OPTIONS).contains(&item) {
        return false;
    }
    let Some(tab) = shell.active_slides() else {
        return true;
    };
    if tab.view.is_composing() {
        return true;
    }
    let view = &mut tab.view;
    let done = match item {
        NONE => view.set_shadow(None),
        OPTIONS => {
            if view.can_set_shadow() {
                open(ui, shell);
            }
            return true;
        }
        _ => view.set_shadow_preset(ShadowPreset::ALL[(item - PRESET_FIRST) as usize]),
    };
    if done {
        after_change(ui, shell);
    } else {
        super::writer_ui::sync_menu_marks(ui, true);
    }
    true
}

// --- The dialog ---

/// The text of a number of points with at most one decimal.
fn points_text(emu: i64) -> String {
    let points = emu as f64 / POINT;
    if (points - points.round()).abs() < 0.05 {
        format!("{:.0}", points.round())
    } else {
        format!("{points:.1}")
    }
}

fn degrees_text(degrees: f64) -> String {
    if (degrees - degrees.round()).abs() < 0.05 {
        format!("{:.0}", degrees.round())
    } else {
        format!("{degrees:.1}")
    }
}

fn transparency_text(alpha: u8) -> String {
    format!("{:.0}", (255.0 - f64::from(alpha)) * 100.0 / 255.0)
}

/// What is wrong with a value of the dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShadowProblem {
    Colour,
    Transparency,
    Blur,
    Distance,
    Angle,
}

/// The dialog's fields, with the shadow they were made from (a value whose
/// text is untouched stays as it was).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ShadowForm {
    pub colour: String,
    pub transparency: String,
    pub blur: String,
    pub distance: String,
    pub angle: String,
    pub rotate: bool,
    from: Shadow,
}

impl ShadowForm {
    pub(crate) fn of(shadow: &Shadow) -> Self {
        Self {
            colour: hex_of(shadow.color),
            transparency: transparency_text(shadow.color[3]),
            blur: points_text(shadow.blur),
            distance: points_text(shadow.distance),
            angle: degrees_text(shadow.direction),
            rotate: shadow.rotate_with_shape,
            from: *shadow,
        }
    }

    /// The shadow the form says, or what is wrong (the first problem in the
    /// order of the fields).
    pub(crate) fn parse(&self) -> Result<Shadow, ShadowProblem> {
        let old = ShadowForm::of(&self.from);
        let number = |text: &str| {
            text.trim()
                .replace(',', ".")
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
        };
        let [r, g, b, _] = parse_hex(&self.colour).ok_or(ShadowProblem::Colour)?;
        let alpha = if self.transparency.trim() == old.transparency {
            self.from.color[3]
        } else {
            let t: u8 = self
                .transparency
                .trim()
                .parse()
                .ok()
                .filter(|t| *t <= 100)
                .ok_or(ShadowProblem::Transparency)?;
            (f64::from(100 - t) * 255.0 / 100.0).round() as u8
        };
        let blur = if self.blur.trim() == old.blur {
            self.from.blur
        } else {
            let points = number(&self.blur)
                .filter(|p| (0.0..=100.0).contains(p))
                .ok_or(ShadowProblem::Blur)?;
            (points * POINT).round() as i64
        };
        let distance = if self.distance.trim() == old.distance {
            self.from.distance
        } else {
            let points = number(&self.distance)
                .filter(|p| (0.0..=200.0).contains(p))
                .ok_or(ShadowProblem::Distance)?;
            (points * POINT).round() as i64
        };
        let direction = if self.angle.trim() == old.angle {
            self.from.direction
        } else {
            number(&self.angle)
                .filter(|a| a.abs() <= 100_000.0)
                .ok_or(ShadowProblem::Angle)?
        };
        Ok(Shadow {
            color: [r, g, b, alpha],
            blur,
            distance,
            direction,
            rotate_with_shape: self.rotate,
        })
    }
}

/// What the shadow dialog was opened for.
#[derive(Clone, Debug)]
pub(crate) struct ShadowState {
    tab: TabId,
    form: ShadowForm,
}

/// The first selected shape's shadow, for shapes whose shadows differ.
fn first_shadow(view: &SlideView) -> Option<Shadow> {
    let slide = view.presentation().slides.get(view.current())?;
    view.selection()
        .shapes()
        .into_iter()
        .filter_map(|i| slide.shapes.get(i))
        .find_map(|shape| shape.shadow)
}

fn open(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.active_slides() else {
        return;
    };
    let view = &tab.view;
    let (shadow, differs) = match view.shadow() {
        Shared::Value(Some(shadow)) => (shadow, false),
        Shared::Differs => (
            first_shadow(view).unwrap_or_else(|| ShadowPreset::BottomRight.shadow()),
            true,
        ),
        _ => (ShadowPreset::BottomRight.shadow(), false),
    };
    let form = ShadowForm::of(&shadow);
    let more = ui.global::<FillText>();
    more.set_sh_note(if differs {
        more.get_t_shadow_differs()
    } else {
        SharedString::new()
    });
    more.set_sh_problem(SharedString::new());
    more.set_sh_palette(ModelRc::new(VecModel::from(
        aster_shell::toolbar::PALETTE
            .iter()
            .map(|c| Color::from_rgb_u8(c[0], c[1], c[2]))
            .collect::<Vec<_>>(),
    )));
    show(ui, &form);
    shell.shape_dialogs.shadow = Some(ShadowState { tab: id, form });
    more.set_shadow_open(true);
}

/// Put the form into the window's fields.
fn show(ui: &AppWindow, form: &ShadowForm) {
    let more = ui.global::<FillText>();
    more.set_sh_colour(form.colour.as_str().into());
    more.set_sh_transp(form.transparency.as_str().into());
    more.set_sh_blur(form.blur.as_str().into());
    more.set_sh_dist(form.distance.as_str().into());
    more.set_sh_angle(form.angle.as_str().into());
    more.set_sh_rotate(i32::from(form.rotate));
    swatch(ui, form);
}

/// The colour field's swatch.
fn swatch(ui: &AppWindow, form: &ShadowForm) {
    let colour = match parse_hex(&form.colour) {
        Some([r, g, b, _]) => Color::from_rgb_u8(r, g, b),
        None => Color::from_argb_u8(0, 0, 0, 0),
    };
    ui.global::<FillText>().set_sh_swatch(colour);
}

/// A field was typed into or the check box switched: the form follows, the
/// swatch with it, the complaint goes.
pub(crate) fn edited(ui: &AppWindow, shell: &mut Shell) {
    let Some(state) = shell.shape_dialogs.shadow.as_mut() else {
        return;
    };
    let more = ui.global::<FillText>();
    state.form.colour = more.get_sh_colour().to_string();
    state.form.transparency = more.get_sh_transp().to_string();
    state.form.blur = more.get_sh_blur().to_string();
    state.form.distance = more.get_sh_dist().to_string();
    state.form.angle = more.get_sh_angle().to_string();
    state.form.rotate = more.get_sh_rotate() == 1;
    more.set_sh_problem(SharedString::new());
    swatch(ui, &state.form.clone());
}

/// A colour of the palette for the colour field.
pub(crate) fn pick(ui: &AppWindow, shell: &mut Shell, index: i32) {
    let Some(state) = shell.shape_dialogs.shadow.as_mut() else {
        return;
    };
    let Some(colour) = usize::try_from(index)
        .ok()
        .and_then(|i| aster_shell::toolbar::PALETTE.get(i))
    else {
        return;
    };
    state.form.colour = hex_of(*colour);
    let form = state.form.clone();
    ui.global::<FillText>()
        .set_sh_colour(form.colour.as_str().into());
    ui.global::<FillText>().set_sh_problem(SharedString::new());
    swatch(ui, &form);
}

/// The words for what is wrong with a value.
pub(crate) fn message(language: Language, problem: ShadowProblem) -> &'static str {
    let s = language.fill_strings();
    match problem {
        ShadowProblem::Colour => s.shadow_err_colour,
        ShadowProblem::Transparency => s.shadow_err_transparency,
        ShadowProblem::Blur => s.shadow_err_blur,
        ShadowProblem::Distance => s.shadow_err_distance,
        ShadowProblem::Angle => s.shadow_err_angle,
    }
}

/// OK: a wrong value is said and the dialog stays; else it closes and the
/// selected shapes take the shadow (one step of undo).
pub(crate) fn accept(ui: &AppWindow, shell: &mut Shell) {
    let more = ui.global::<FillText>();
    let Some(state) = shell.shape_dialogs.shadow.as_ref() else {
        more.set_shadow_open(false);
        return;
    };
    // What is in the fields now (a callback may not have run for the last
    // key).
    let tab_id = state.tab;
    let mut form = state.form.clone();
    form.colour = more.get_sh_colour().to_string();
    form.transparency = more.get_sh_transp().to_string();
    form.blur = more.get_sh_blur().to_string();
    form.distance = more.get_sh_dist().to_string();
    form.angle = more.get_sh_angle().to_string();
    form.rotate = more.get_sh_rotate() == 1;
    let shadow = match form.parse() {
        Ok(shadow) => shadow,
        Err(problem) => {
            more.set_sh_problem(message(shell.language, problem).into());
            return;
        }
    };
    more.set_shadow_open(false);
    shell.shape_dialogs.shadow = None;
    if shell.tabs.active_id() == Some(tab_id)
        && let Some(tab) = shell.active_slides()
        && !tab.view.is_composing()
        && tab.view.set_shadow(Some(shadow))
    {
        after_change(ui, shell);
    }
    ui.invoke_focus_document();
}

/// Escape or Cancel.
pub(crate) fn cancel(ui: &AppWindow, shell: &mut Shell) {
    ui.global::<FillText>().set_shadow_open(false);
    shell.shape_dialogs.shadow = None;
    ui.invoke_focus_document();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_form_is_made_from_a_shadow_and_gives_it_back_untouched() {
        let shadow = Shadow {
            color: [10, 20, 30, 77],
            blur: 50_801,
            distance: 38_103,
            direction: 33.33,
            rotate_with_shape: true,
        };
        let form = ShadowForm::of(&shadow);
        assert_eq!(form.colour, "0A141E");
        assert_eq!(form.blur, "4");
        assert_eq!(form.angle, "33.3");
        // Nothing typed: the very same shadow, however the texts round.
        assert_eq!(form.parse(), Ok(shadow));
    }

    #[test]
    fn the_values_are_in_points_and_checked() {
        let mut form = ShadowForm::of(&ShadowPreset::BottomRight.shadow());
        assert_eq!(form.transparency, "60");
        form.blur = "6,5".into();
        form.distance = "10".into();
        form.angle = "-90".into();
        form.transparency = "0".into();
        let shadow = form.parse().unwrap();
        assert_eq!(shadow.blur, 82_550);
        assert_eq!(shadow.distance, 127_000);
        assert_eq!(shadow.direction, -90.0);
        assert_eq!(shadow.color[3], 255);
        let wrong = |edit: &dyn Fn(&mut ShadowForm)| {
            let mut f = ShadowForm::of(&ShadowPreset::Right.shadow());
            edit(&mut f);
            f.parse().unwrap_err()
        };
        assert_eq!(wrong(&|f| f.colour = "12".into()), ShadowProblem::Colour);
        assert_eq!(
            wrong(&|f| f.transparency = "101".into()),
            ShadowProblem::Transparency
        );
        assert_eq!(wrong(&|f| f.blur = "101".into()), ShadowProblem::Blur);
        assert_eq!(wrong(&|f| f.blur = "x".into()), ShadowProblem::Blur);
        assert_eq!(
            wrong(&|f| f.distance = "201".into()),
            ShadowProblem::Distance
        );
        assert_eq!(wrong(&|f| f.angle = "NaN".into()), ShadowProblem::Angle);
    }

    #[test]
    fn every_problem_has_words_in_every_language() {
        for language in Language::ALL {
            for problem in [
                ShadowProblem::Colour,
                ShadowProblem::Transparency,
                ShadowProblem::Blur,
                ShadowProblem::Distance,
                ShadowProblem::Angle,
            ] {
                assert!(!message(language, problem).is_empty());
            }
        }
    }
}
