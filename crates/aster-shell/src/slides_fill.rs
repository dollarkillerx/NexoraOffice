//! Gradient fills, transparency and the size of arrowheads of a presentation,
//! in the window.
//!
//! Format → Shape Fill → "Gradient…" opens the gradient dialog; Shape Fill and
//! Shape Outline each get a "Transparency" submenu (0, 10, 25, 50, 75, 90 percent
//! and "More Transparency…", which opens a small dialog); Arrowheads gets "Start
//! Size" and "End Size" (small, medium, large). In the file an arrowhead has a
//! width and a length of its own; the menu gives both the same size, which is
//! what PowerPoint's gallery mostly does.
//!
//! The `slide-command` codes of this module: 110 the gradient dialog; 111 to
//! 116 the fill's transparency 0, 10, 25, 50, 75, 90 percent and 117 the
//! dialog; 118 to 123 the same for the outline and 124 its dialog; 130 to 132
//! the size of the arrowhead at the start (small, medium, large) and 133 to
//! 135 at the end. They are enabled from `can_set_gradient`,
//! `can_set_fill_alpha`, `can_set_line_alpha` and `can_set_arrow_size`; the
//! check marks come from `fill_alpha`, `line_alpha` and `line_ends`.
//!
//! The view's transparency commands take the share that is opaque (100 opaque,
//! 0 clear); the menu and the dialog speak of the transparency, so the number
//! is turned round on the way in and on the way out (see
//! [`opaque_of`] and [`transparency_of`]). The file keeps an alpha byte, so a
//! transparency read back is within a tenth of what was set; the check marks
//! compare to the nearest whole percent.
//!
//! The gradient dialog holds two to five stops (a position in whole percent
//! and a colour as `RRGGBB`), the angle in degrees and eight direction
//! presets; its values are checked when OK is pressed and a wrong one is said
//! in the dialog. A gradient with more than five stops opens with its first
//! five. OK is one step of undo. Nothing here acts while an input method
//! composes.

use aster_shell::i18n::Strings;
use aster_shell::tabs::TabId;
use aster_slides::{ArrowSize, Gradient, Rgba};
use aster_surface::slide_view::{ArrowEnd, SlideView};
use slint::{Color, ModelRc, SharedString, VecModel};

use super::colour_dialog::{hex_of, parse_hex};
use super::slides_ui::after_change;
use super::{AppWindow, GradRow, Shell, i18n};

/// The `slide-command` codes of this module.
pub(crate) const GRADIENT: i32 = 110;
pub(crate) const FILL_ALPHA_FIRST: i32 = 111;
pub(crate) const FILL_ALPHA_MORE: i32 = 117;
pub(crate) const LINE_ALPHA_FIRST: i32 = 118;
pub(crate) const LINE_ALPHA_MORE: i32 = 124;
pub(crate) const SIZE_START_FIRST: i32 = 130;
pub(crate) const SIZE_END_FIRST: i32 = 133;

/// The transparencies of the menu, percent.
pub(crate) const ALPHAS: [u8; 6] = [0, 10, 25, 50, 75, 90];

/// The sizes of the arrowhead menus, in the order of their items.
pub(crate) const SIZES: [ArrowSize; 3] = [ArrowSize::Small, ArrowSize::Medium, ArrowSize::Large];

/// The fewest and the most stops the dialog has.
pub(crate) const FEWEST_STOPS: usize = 2;
pub(crate) const MOST_STOPS: usize = 5;

/// The angles of the eight direction presets, degrees clockwise from left
/// to right: right, down-right, down, down-left, left, up-left, up,
/// up-right.
pub(crate) const DIRECTIONS: [f64; 8] = [0.0, 45.0, 90.0, 135.0, 180.0, 225.0, 270.0, 315.0];

/// The share that is opaque (what the view takes) for a transparency in
/// percent.
pub(crate) fn opaque_of(transparency: f64) -> f64 {
    (100.0 - transparency).clamp(0.0, 100.0)
}

/// The transparency in percent for a share that is opaque.
pub(crate) fn transparency_of(opaque: f64) -> f64 {
    (100.0 - opaque).clamp(0.0, 100.0)
}

/// The item of the transparency menu a share that is opaque is shown as,
/// -1 when none of the six fits to the nearest whole percent (or the
/// selection has no such fill).
pub(crate) fn alpha_index(opaque: Option<f64>) -> i32 {
    let Some(opaque) = opaque else {
        return -1;
    };
    let shown = transparency_of(opaque).round();
    ALPHAS
        .iter()
        .position(|a| f64::from(*a) == shown)
        .map_or(-1, |i| i as i32)
}

/// The item of a size menu an arrowhead is shown as: its width and length
/// are the same size; -1 for no arrowhead or two sizes.
fn size_index(end: Option<aster_slides::Arrow>) -> i32 {
    end.filter(|arrow| arrow.width == arrow.length)
        .and_then(|arrow| SIZES.iter().position(|s| *s == arrow.width))
        .map_or(-1, |i| i as i32)
}

/// Tell the menus what these items may do and which values are in effect.
pub(crate) fn sync(ui: &AppWindow, view: &SlideView) {
    let idle = !view.is_composing();
    ui.set_slide_can_gradient(idle && view.can_set_gradient());
    ui.set_slide_can_falpha(idle && view.can_set_fill_alpha());
    ui.set_slide_can_lalpha(idle && view.can_set_line_alpha());
    ui.set_slide_can_asize(idle && view.can_set_arrow_size());
    ui.set_slide_falpha(if idle {
        alpha_index(view.fill_alpha_shared())
    } else {
        -1
    });
    ui.set_slide_lalpha(if idle {
        alpha_index(view.line_alpha_shared())
    } else {
        -1
    });
    let (head, tail) = if idle {
        view.line_ends_shared()
    } else {
        (None, None)
    };
    ui.set_slide_ssize(head.map_or(-1, size_index));
    ui.set_slide_esize(tail.map_or(-1, size_index));
}

/// Write what the check marks of these menus must show (called with the
/// other marks, see `slides_shapes::sync_marks`).
pub(crate) fn sync_marks(ui: &AppWindow) {
    let on = ui.get_viewer() == 2;
    let pick = |state: i32| if on { state } else { -1 };
    let f = pick(ui.get_slide_falpha());
    ui.set_mark_falpha_0(f == 0);
    ui.set_mark_falpha_1(f == 1);
    ui.set_mark_falpha_2(f == 2);
    ui.set_mark_falpha_3(f == 3);
    ui.set_mark_falpha_4(f == 4);
    ui.set_mark_falpha_5(f == 5);
    let l = pick(ui.get_slide_lalpha());
    ui.set_mark_lalpha_0(l == 0);
    ui.set_mark_lalpha_1(l == 1);
    ui.set_mark_lalpha_2(l == 2);
    ui.set_mark_lalpha_3(l == 3);
    ui.set_mark_lalpha_4(l == 4);
    ui.set_mark_lalpha_5(l == 5);
    let s = pick(ui.get_slide_ssize());
    ui.set_mark_ssize_0(s == 0);
    ui.set_mark_ssize_1(s == 1);
    ui.set_mark_ssize_2(s == 2);
    let e = pick(ui.get_slide_esize());
    ui.set_mark_esize_0(e == 0);
    ui.set_mark_esize_1(e == 1);
    ui.set_mark_esize_2(e == 2);
}

/// One of the items of this module. Returns whether `item` was one of them.
pub(crate) fn command(ui: &AppWindow, shell: &mut Shell, item: i32) -> bool {
    if !matches!(item, 110..=124 | 130..=135) {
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
        GRADIENT => {
            if view.can_set_gradient() {
                open_gradient(ui, shell);
            }
            return true;
        }
        FILL_ALPHA_MORE | LINE_ALPHA_MORE => {
            let outline = item == LINE_ALPHA_MORE;
            if (outline && view.can_set_line_alpha()) || (!outline && view.can_set_fill_alpha()) {
                open_alpha(ui, shell, outline);
            }
            return true;
        }
        111..=116 => {
            let opaque = opaque_of(f64::from(ALPHAS[(item - FILL_ALPHA_FIRST) as usize]));
            view.set_fill_alpha(opaque)
        }
        118..=123 => {
            let opaque = opaque_of(f64::from(ALPHAS[(item - LINE_ALPHA_FIRST) as usize]));
            view.set_line_alpha(opaque)
        }
        130..=132 => {
            let size = SIZES[(item - SIZE_START_FIRST) as usize];
            view.set_arrow_size(ArrowEnd::Head, size, size)
        }
        _ => {
            let size = SIZES[(item - SIZE_END_FIRST) as usize];
            view.set_arrow_size(ArrowEnd::Tail, size, size)
        }
    };
    if done {
        after_change(ui, shell);
    } else {
        super::writer_ui::sync_menu_marks(ui, true);
    }
    true
}

// --- The transparency dialog ---

/// What the transparency dialog was opened for.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AlphaState {
    tab: TabId,
    /// The outline's transparency (else the fill's).
    outline: bool,
}

/// A transparency typed as a whole number from 0 to 100.
pub(crate) fn parse_transparency(text: &str) -> Option<u8> {
    let value: u8 = text.trim().parse().ok()?;
    (value <= 100).then_some(value)
}

fn open_alpha(ui: &AppWindow, shell: &mut Shell, outline: bool) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let strings = shell.language.strings();
    let Some(tab) = shell.active_slides() else {
        return;
    };
    let opaque = if outline {
        tab.view.line_alpha()
    } else {
        tab.view.fill_alpha()
    };
    let shown = opaque.map_or(0.0, transparency_of).round();
    ui.set_alp_title(
        if outline {
            strings.transparency_line_title
        } else {
            strings.transparency_fill_title
        }
        .into(),
    );
    ui.set_alp_value(format!("{shown:.0}").into());
    ui.set_alp_problem(SharedString::new());
    shell.shape_dialogs.alpha = Some(AlphaState { tab: id, outline });
    ui.set_alp_open(true);
}

/// OK in the transparency dialog: a value that is not a whole number from 0
/// to 100 is said so and the dialog stays; else it closes and the
/// transparency is set (one step of undo).
pub(crate) fn accept_alpha(ui: &AppWindow, shell: &mut Shell) {
    let Some(state) = shell.shape_dialogs.alpha else {
        ui.set_alp_open(false);
        return;
    };
    let Some(value) = parse_transparency(ui.get_alp_value().as_str()) else {
        ui.set_alp_problem(shell.language.strings().transparency_err.into());
        return;
    };
    ui.set_alp_open(false);
    shell.shape_dialogs.alpha = None;
    if shell.tabs.active_id() == Some(state.tab)
        && let Some(tab) = shell.active_slides()
    {
        let opaque = opaque_of(f64::from(value));
        let done = if state.outline {
            tab.view.set_line_alpha(opaque)
        } else {
            tab.view.set_fill_alpha(opaque)
        };
        if done {
            after_change(ui, shell);
        }
    }
    ui.invoke_focus_document();
}

/// Escape or Cancel in the transparency dialog.
pub(crate) fn cancel_alpha(ui: &AppWindow, shell: &mut Shell) {
    ui.set_alp_open(false);
    shell.shape_dialogs.alpha = None;
    ui.invoke_focus_document();
}

// --- The gradient dialog ---

/// One stop as the dialog shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StopForm {
    /// Whole percent.
    pub position: String,
    /// `RRGGBB`.
    pub hex: String,
    /// The stop's own opacity, kept as it was (the dialog has no field for it).
    pub alpha: u8,
}

/// What is wrong with a value of the gradient dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GradientProblem {
    /// The position of this stop (from 0).
    Position(usize),
    /// The colour of this stop.
    Colour(usize),
    Angle,
}

/// The gradient dialog's fields.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GradientForm {
    pub stops: Vec<StopForm>,
    pub angle: String,
}

/// A colour mixed with white, the second colour of a gradient made from a
/// plain fill.
fn lighter(color: Rgba) -> Rgba {
    let mix = |c: u8| (u16::from(c) * 2 / 5 + 255 * 3 / 5) as u8;
    [mix(color[0]), mix(color[1]), mix(color[2]), color[3]]
}

fn number_text(value: f64) -> String {
    if (value - value.round()).abs() < 0.05 {
        format!("{:.0}", value.round())
    } else {
        format!("{value:.1}")
    }
}

impl GradientForm {
    /// The form for a shape: its gradient (the first five stops), or for
    /// another fill a gradient from that colour to a lighter one, from top
    /// to bottom; `colour` is that fill's colour (or a plain accent when the
    /// shape has none).
    pub(crate) fn of(gradient: Option<&Gradient>, colour: Option<Rgba>) -> Self {
        if let Some(g) = gradient.filter(|g| g.stops.len() >= FEWEST_STOPS) {
            let stops = g
                .stops
                .iter()
                .take(MOST_STOPS)
                .map(|(position, color)| StopForm {
                    position: format!("{:.0}", (f64::from(*position) * 100.0).round()),
                    hex: hex_of(*color),
                    alpha: color[3],
                })
                .collect();
            return Self {
                stops,
                angle: number_text(g.angle),
            };
        }
        let first = colour.unwrap_or([0x44, 0x72, 0xC4, 0xFF]);
        let second = lighter(first);
        Self {
            stops: vec![
                StopForm {
                    position: "0".into(),
                    hex: hex_of(first),
                    alpha: first[3],
                },
                StopForm {
                    position: "100".into(),
                    hex: hex_of(second),
                    alpha: second[3],
                },
            ],
            angle: "90".into(),
        }
    }

    /// The stops (position 0 to 1 and colour) and the angle, or what is
    /// wrong: the first problem in the order of the stops, then the angle.
    pub(crate) fn parse(&self) -> Result<(Vec<(f32, Rgba)>, f64), GradientProblem> {
        let mut stops = Vec::new();
        for (i, stop) in self.stops.iter().enumerate() {
            let position: u8 = stop
                .position
                .trim()
                .parse()
                .ok()
                .filter(|p| *p <= 100)
                .ok_or(GradientProblem::Position(i))?;
            let [r, g, b, _] = parse_hex(&stop.hex).ok_or(GradientProblem::Colour(i))?;
            stops.push((f32::from(position) / 100.0, [r, g, b, stop.alpha]));
        }
        let angle: f64 = self
            .angle
            .trim()
            .replace(',', ".")
            .parse()
            .ok()
            .filter(|a: &f64| a.is_finite() && a.abs() <= 100_000.0)
            .ok_or(GradientProblem::Angle)?;
        Ok((stops, angle))
    }

    /// Another stop, in the middle of the last gap, with that colour.
    /// False at the most.
    pub(crate) fn add_stop(&mut self) -> bool {
        if self.stops.len() >= MOST_STOPS {
            return false;
        }
        let last = self.stops.len() - 1;
        let at = |i: usize| self.stops[i].position.trim().parse::<u8>().unwrap_or(0);
        let position = if last == 0 {
            100
        } else {
            u8::try_from((u16::from(at(last - 1)) + u16::from(at(last))) / 2).unwrap_or(50)
        };
        let colour = self.stops[last].clone();
        self.stops.insert(
            last,
            StopForm {
                position: position.to_string(),
                ..colour
            },
        );
        true
    }

    /// Take stop `i` out. False at the fewest or for a stop that is not there.
    pub(crate) fn remove_stop(&mut self, i: usize) -> bool {
        if self.stops.len() <= FEWEST_STOPS || i >= self.stops.len() {
            return false;
        }
        self.stops.remove(i);
        true
    }
}

/// What the gradient dialog was opened with.
#[derive(Clone, Debug)]
pub(crate) struct GradientState {
    tab: TabId,
    form: GradientForm,
    /// The stop a palette pick goes to.
    active: usize,
}

fn swatch(color: Rgba) -> Color {
    Color::from_argb_u8(color[3], color[0], color[1], color[2])
}

/// The colour a stop's `RRGGBB` shows as, or none (clear) while the text is
/// no colour.
fn shown_colour(stop: &StopForm) -> Color {
    match parse_hex(&stop.hex) {
        Some([r, g, b, _]) => Color::from_rgb_u8(r, g, b),
        None => Color::from_argb_u8(0, 0, 0, 0),
    }
}

/// Bring the dialog's rows, swatches and preview in line with the form.
/// `rows` also rebuilds the rows (their texts), which loses the focus of the
/// field being typed in: only done when the form was changed by a button.
fn show_gradient(ui: &AppWindow, strings: &Strings, state: &GradientState, rows: bool) {
    let form = &state.form;
    if rows {
        let can_remove = form.stops.len() > FEWEST_STOPS;
        let rows: Vec<GradRow> = form
            .stops
            .iter()
            .enumerate()
            .map(|(i, stop)| GradRow {
                label: i18n::fill(strings.gradient_stop, "n", &(i + 1).to_string()).into(),
                position: stop.position.as_str().into(),
                hex: stop.hex.as_str().into(),
                can_remove,
            })
            .collect();
        ui.set_grad_rows(ModelRc::new(VecModel::from(rows)));
        ui.set_grad_angle(form.angle.as_str().into());
    }
    ui.set_grad_can_add(form.stops.len() < MOST_STOPS);
    let colours: Vec<Color> = form.stops.iter().map(shown_colour).collect();
    ui.set_grad_colors(ModelRc::new(VecModel::from(colours)));
    // The preview: five stops always (its gradient has five), the last
    // one repeated, in order of position.
    let mut sorted: Vec<(f32, Color)> = form
        .stops
        .iter()
        .map(|s| {
            let p = s
                .position
                .trim()
                .parse::<f32>()
                .unwrap_or(0.0)
                .clamp(0.0, 100.0)
                / 100.0;
            (p, shown_colour(s))
        })
        .collect();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    while sorted.len() < MOST_STOPS {
        let last = *sorted.last().expect("at least two stops");
        sorted.push((1.0_f32.max(last.0), last.1));
    }
    ui.set_grad_preview_positions(ModelRc::new(VecModel::from(
        sorted.iter().map(|(p, _)| *p).collect::<Vec<f32>>(),
    )));
    ui.set_grad_preview_colors(ModelRc::new(VecModel::from(
        sorted.iter().map(|(_, c)| *c).collect::<Vec<Color>>(),
    )));
    // Slint's angles run from the bottom to the top at 0; ours from left to right.
    let angle = form
        .angle
        .trim()
        .replace(',', ".")
        .parse::<f32>()
        .unwrap_or(90.0);
    ui.set_grad_preview_angle(angle + 90.0);
}

/// Open the gradient dialog on the selected shapes, with the gradient they
/// have or one made from their colour.
fn open_gradient(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let strings = shell.language.strings();
    let Some(tab) = shell.active_slides() else {
        return;
    };
    let gradient = tab.view.shape_gradient();
    let colour = match tab.view.shape_fill() {
        Some(aster_surface::slide_view::FillState::Solid(color)) => Some(color),
        _ => None,
    };
    let state = GradientState {
        tab: id,
        form: GradientForm::of(gradient.as_ref(), colour),
        active: 0,
    };
    ui.set_grad_problem(SharedString::new());
    ui.set_grad_swatches(ModelRc::new(VecModel::from(
        aster_shell::toolbar::PALETTE
            .iter()
            .map(|c| swatch(*c))
            .collect::<Vec<_>>(),
    )));
    show_gradient(ui, strings, &state, true);
    shell.shape_dialogs.gradient = Some(state);
    ui.set_grad_open(true);
}

/// A field of a stop was typed into (`field` 0 the position, 1 the colour):
/// the preview follows and the complaint goes.
pub(crate) fn gradient_edited(ui: &AppWindow, shell: &mut Shell, row: i32, field: i32, text: &str) {
    let strings = shell.language.strings();
    let Some(state) = shell.shape_dialogs.gradient.as_mut() else {
        return;
    };
    let Some(stop) = usize::try_from(row)
        .ok()
        .and_then(|i| state.form.stops.get_mut(i))
    else {
        return;
    };
    if field == 0 {
        stop.position = text.to_owned();
    } else {
        stop.hex = text.to_owned();
    }
    ui.set_grad_problem(SharedString::new());
    let state = state.clone();
    show_gradient(ui, strings, &state, false);
}

/// The angle field was typed into.
pub(crate) fn gradient_angle_edited(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(state) = shell.shape_dialogs.gradient.as_mut() else {
        return;
    };
    state.form.angle = ui.get_grad_angle().to_string();
    ui.set_grad_problem(SharedString::new());
    let state = state.clone();
    show_gradient(ui, strings, &state, false);
}

/// The field of a stop got the focus: a palette pick goes there.
pub(crate) fn gradient_focus(shell: &mut Shell, row: i32) {
    if let Some(state) = shell.shape_dialogs.gradient.as_mut()
        && let Ok(i) = usize::try_from(row)
        && i < state.form.stops.len()
    {
        state.active = i;
    }
}

/// Add a stop (the button), take stop `row` out, set a direction preset, or
/// give the active stop a colour of the palette.
pub(crate) fn gradient_button(ui: &AppWindow, shell: &mut Shell, what: GradientButton) {
    let strings = shell.language.strings();
    let Some(state) = shell.shape_dialogs.gradient.as_mut() else {
        return;
    };
    let changed = match what {
        GradientButton::Add => state.form.add_stop(),
        GradientButton::Remove(row) => usize::try_from(row)
            .is_ok_and(|i| state.form.remove_stop(i))
            .then(|| state.active = state.active.min(state.form.stops.len() - 1))
            .is_some(),
        GradientButton::Direction(i) => {
            match usize::try_from(i).ok().and_then(|i| DIRECTIONS.get(i)) {
                Some(angle) => {
                    state.form.angle = number_text(*angle);
                    true
                }
                None => false,
            }
        }
        GradientButton::Pick(i) => {
            match usize::try_from(i)
                .ok()
                .and_then(|i| aster_shell::toolbar::PALETTE.get(i))
            {
                Some(colour) => {
                    let active = state.active.min(state.form.stops.len() - 1);
                    state.form.stops[active].hex = hex_of(*colour);
                    true
                }
                None => false,
            }
        }
    };
    if changed {
        ui.set_grad_problem(SharedString::new());
        let state = state.clone();
        show_gradient(ui, strings, &state, true);
    }
}

/// What a button of the gradient dialog asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GradientButton {
    Add,
    Remove(i32),
    Direction(i32),
    Pick(i32),
}

/// The words for what is wrong with a value of the gradient dialog.
pub(crate) fn gradient_message(strings: &Strings, problem: GradientProblem) -> String {
    let with_stop = |stop: usize, text: &str| {
        format!(
            "{}: {text}",
            i18n::fill(strings.gradient_stop, "n", &(stop + 1).to_string())
        )
    };
    match problem {
        GradientProblem::Position(i) => with_stop(i, strings.gradient_err_position),
        GradientProblem::Colour(i) => with_stop(i, strings.colour_err_hex),
        GradientProblem::Angle => strings.gradient_err_angle.to_owned(),
    }
}

/// OK in the gradient dialog: a wrong value is said and the dialog stays;
/// else it closes and the shapes take the gradient (one step of undo).
pub(crate) fn accept_gradient(ui: &AppWindow, shell: &mut Shell) {
    let Some(state) = shell.shape_dialogs.gradient.as_ref() else {
        ui.set_grad_open(false);
        return;
    };
    let tab_id = state.tab;
    let (stops, angle) = match state.form.parse() {
        Ok(parsed) => parsed,
        Err(problem) => {
            let said = gradient_message(shell.language.strings(), problem);
            ui.set_grad_problem(said.into());
            return;
        }
    };
    ui.set_grad_open(false);
    shell.shape_dialogs.gradient = None;
    if shell.tabs.active_id() == Some(tab_id)
        && let Some(tab) = shell.active_slides()
        && tab.view.set_gradient(&stops, angle)
    {
        after_change(ui, shell);
    }
    ui.invoke_focus_document();
}

/// Escape or Cancel in the gradient dialog.
pub(crate) fn cancel_gradient(ui: &AppWindow, shell: &mut Shell) {
    ui.set_grad_open(false);
    shell.shape_dialogs.gradient = None;
    ui.invoke_focus_document();
}

/// The dialogs of this module and of `slides_insert` that are open, kept in
/// the shell.
#[derive(Debug, Default)]
pub(crate) struct ShapeDialogs {
    pub(crate) gradient: Option<GradientState>,
    pub(crate) alpha: Option<AlphaState>,
    pub(crate) adjust: Option<super::slides_insert::AdjustState>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transparency_and_opaque_turn_round_both_ways() {
        for t in [0.0, 10.0, 25.0, 50.0, 75.0, 90.0, 100.0] {
            assert_eq!(transparency_of(opaque_of(t)), t);
        }
        assert_eq!(opaque_of(25.0), 75.0);
        assert_eq!(opaque_of(-5.0), 100.0);
        assert_eq!(opaque_of(500.0), 0.0);
        // The file keeps a byte: 75 percent opaque comes back as 74.9.
        assert_eq!(alpha_index(Some(74.9)), 2);
        assert_eq!(alpha_index(Some(100.0)), 0);
        assert_eq!(alpha_index(Some(10.0)), 5);
        assert_eq!(alpha_index(Some(60.0)), -1);
        assert_eq!(alpha_index(None), -1);
    }

    #[test]
    fn a_transparency_is_a_whole_number_from_0_to_100() {
        assert_eq!(parse_transparency(" 40 "), Some(40));
        assert_eq!(parse_transparency("0"), Some(0));
        assert_eq!(parse_transparency("100"), Some(100));
        for bad in ["", "101", "-1", "12.5", "x", "5 %", "1e2"] {
            assert_eq!(parse_transparency(bad), None, "{bad}");
        }
    }

    fn stop(position: &str, hex: &str) -> StopForm {
        StopForm {
            position: position.into(),
            hex: hex.into(),
            alpha: 0xFF,
        }
    }

    #[test]
    fn a_form_is_made_from_a_gradient_or_from_a_colour() {
        let g = Gradient::linear(
            vec![
                (0.0, [255, 0, 0, 255]),
                (0.5, [0, 255, 0, 128]),
                (1.0, [0, 0, 255, 255]),
            ],
            45.0,
        );
        let form = GradientForm::of(Some(&g), None);
        assert_eq!(form.angle, "45");
        assert_eq!(form.stops.len(), 3);
        assert_eq!(form.stops[1].position, "50");
        assert_eq!(form.stops[1].hex, "00FF00");
        assert_eq!(form.stops[1].alpha, 128);
        // More than five stops: the first five.
        let many = Gradient::linear(
            (0..9)
                .map(|i| (i as f32 / 8.0, [i as u8, 0, 0, 255]))
                .collect(),
            0.0,
        );
        assert_eq!(GradientForm::of(Some(&many), None).stops.len(), MOST_STOPS);
        // A plain colour: that colour, then a lighter one, top to bottom.
        let plain = GradientForm::of(None, Some([0x10, 0x20, 0x30, 0xFF]));
        assert_eq!(plain.stops.len(), 2);
        assert_eq!(plain.stops[0].hex, "102030");
        assert_ne!(plain.stops[1].hex, "102030");
        assert_eq!(
            (
                plain.stops[0].position.as_str(),
                plain.stops[1].position.as_str()
            ),
            ("0", "100")
        );
        assert_eq!(plain.angle, "90");
    }

    #[test]
    fn the_form_is_checked_and_read() {
        let form = GradientForm {
            stops: vec![stop("0", "#FF0000"), stop("100", "0000ff")],
            angle: "45,5".into(),
        };
        let (stops, angle) = form.parse().unwrap();
        assert_eq!(
            stops,
            vec![(0.0, [255, 0, 0, 255]), (1.0, [0, 0, 255, 255])]
        );
        assert_eq!(angle, 45.5);
        let wrong = |stops: Vec<StopForm>, angle: &str| {
            GradientForm {
                stops,
                angle: angle.into(),
            }
            .parse()
            .unwrap_err()
        };
        assert_eq!(
            wrong(vec![stop("0", "FF0000"), stop("101", "0000FF")], "0"),
            GradientProblem::Position(1)
        );
        assert_eq!(
            wrong(vec![stop("x", "FF0000"), stop("1", "0000FF")], "0"),
            GradientProblem::Position(0)
        );
        assert_eq!(
            wrong(vec![stop("0", "FF0000"), stop("1", "00FF")], "0"),
            GradientProblem::Colour(1)
        );
        assert_eq!(
            wrong(vec![stop("0", "FF0000"), stop("1", "0000FF")], "up"),
            GradientProblem::Angle
        );
        assert_eq!(
            wrong(vec![stop("0", "FF0000"), stop("1", "0000FF")], "NaN"),
            GradientProblem::Angle
        );
        // The stop's own opacity is kept.
        let mut kept = form.clone();
        kept.stops[0].alpha = 100;
        assert_eq!(kept.parse().unwrap().0[0].1[3], 100);
    }

    #[test]
    fn stops_are_added_to_five_and_removed_to_two() {
        let mut form = GradientForm {
            stops: vec![stop("0", "FF0000"), stop("100", "0000FF")],
            angle: "0".into(),
        };
        assert!(!form.remove_stop(0), "two is the fewest");
        for _ in 0..3 {
            assert!(form.add_stop());
        }
        assert_eq!(form.stops.len(), MOST_STOPS);
        assert!(!form.add_stop(), "five is the most");
        let positions: Vec<u8> = form
            .stops
            .iter()
            .map(|s| s.position.parse().unwrap())
            .collect();
        assert!(positions.windows(2).all(|w| w[0] <= w[1]), "{positions:?}");
        assert!(form.remove_stop(1) && form.stops.len() == 4);
        assert!(!form.remove_stop(9));
    }

    #[test]
    fn the_eight_directions_are_the_eight_ways_round() {
        assert_eq!(DIRECTIONS.len(), 8);
        assert!(DIRECTIONS.windows(2).all(|w| w[1] - w[0] == 45.0));
    }

    #[test]
    fn sizes_are_shown_only_when_width_and_length_agree() {
        use aster_slides::{Arrow, ArrowKind};
        let arrow = |width, length| {
            Some(Arrow {
                kind: ArrowKind::Triangle,
                width,
                length,
            })
        };
        assert_eq!(size_index(arrow(ArrowSize::Small, ArrowSize::Small)), 0);
        assert_eq!(size_index(arrow(ArrowSize::Large, ArrowSize::Large)), 2);
        assert_eq!(size_index(arrow(ArrowSize::Small, ArrowSize::Large)), -1);
        assert_eq!(size_index(None), -1);
    }
}
