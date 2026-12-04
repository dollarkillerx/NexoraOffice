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

use std::sync::Arc;

use aster_shell::i18n::Strings;
use aster_shell::i18n_fill::FillStrings;
use aster_shell::tabs::TabId;
use aster_slides::{ArrowSize, FocusPlace, Gradient, GradientKind, PictureMode, Rgba};
use aster_surface::slide_view::{ArrowEnd, FillKind, PictureFillError, Shared, SlideView};
use slint::{Color, ComponentHandle, ModelRc, SharedString, VecModel};

use super::colour_dialog::{hex_of, parse_hex};
use super::slides_ui::after_change;
use super::{AppWindow, DeckForm, FillText, GradRow, Shell, deliver, i18n};

/// The `slide-command` codes of this module.
pub(crate) const GRADIENT: i32 = 110;
pub(crate) const FILL_ALPHA_FIRST: i32 = 111;
pub(crate) const FILL_ALPHA_MORE: i32 = 117;
pub(crate) const LINE_ALPHA_FIRST: i32 = 118;
pub(crate) const LINE_ALPHA_MORE: i32 = 124;
pub(crate) const SIZE_START_FIRST: i32 = 130;
pub(crate) const SIZE_END_FIRST: i32 = 133;
/// 500 the picture fill chooser, 501 stretch, 502 tile.
pub(crate) const PICTURE: i32 = 500;
pub(crate) const PICTURE_STRETCH: i32 = 501;
pub(crate) const PICTURE_TILE: i32 = 502;
/// 520 to 531: start width, start length, end width, end length, each small,
/// medium, large.
pub(crate) const ARROW_FIRST: i32 = 520;

/// The transparencies of the menu, percent.
pub(crate) const ALPHAS: [u8; 6] = [0, 10, 25, 50, 75, 90];

/// The sizes of the arrowhead menus, in the order of their items.
pub(crate) const SIZES: [ArrowSize; 3] = [ArrowSize::Small, ArrowSize::Medium, ArrowSize::Large];

/// The fewest and the most stops the dialog has (the most PowerPoint's own
/// dialog lets a person make).
pub(crate) const FEWEST_STOPS: usize = 2;
pub(crate) const MOST_STOPS: usize = aster_slides::fill_set::MAX_STOPS;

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
    sync_more(ui, view, idle);
    super::slides_shadow::sync(ui, view, idle);
    super::slides_guides::sync(ui, view, idle);
}

/// The item of a size menu a width or a length is shown as; -1 for none or
/// for arrowheads that differ.
fn size_of(size: Shared<ArrowSize>) -> i32 {
    size.value()
        .and_then(|size| SIZES.iter().position(|s| *s == size))
        .map_or(-1, |i| i as i32)
}

/// The picture fill, the width and length of the arrowheads: what the items
/// may do and what their marks show (kept in `FillText`).
fn sync_more(ui: &AppWindow, view: &SlideView, idle: bool) {
    let more = ui.global::<FillText>();
    more.set_can_picture(idle && view.can_set_gradient());
    more.set_can_pic_opts(idle && view.can_edit_fill_picture());
    more.set_can_awidth(idle && view.can_set_arrow_size());
    more.set_st_fill(if idle {
        match view.fill_kind() {
            Shared::Value(FillKind::None) => 0,
            Shared::Value(FillKind::Solid) => 1,
            Shared::Value(FillKind::Gradient) => 2,
            Shared::Value(FillKind::Picture) => 3,
            _ => -1,
        }
    } else {
        -1
    });
    more.set_st_mode(match (idle, view.fill_picture_mode()) {
        (true, Shared::Value(PictureMode::Stretch { .. })) => 0,
        (true, Shared::Value(PictureMode::Tile(_))) => 1,
        _ => -1,
    });
    let size = |shared: Shared<ArrowSize>| if idle { size_of(shared) } else { -1 };
    more.set_st_aws(size(view.arrow_width(ArrowEnd::Head)));
    more.set_st_als(size(view.arrow_length(ArrowEnd::Head)));
    more.set_st_awe(size(view.arrow_width(ArrowEnd::Tail)));
    more.set_st_ale(size(view.arrow_length(ArrowEnd::Tail)));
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
    let more = ui.global::<FillText>();
    let kind = pick(more.get_st_fill());
    more.set_m_grad(kind == 2);
    more.set_m_pic(kind == 3);
    let mode = pick(more.get_st_mode());
    more.set_m_stretch(mode == 0);
    more.set_m_tile(mode == 1);
    let marks = [
        (
            more.get_st_aws(),
            [
                FillText::set_m_aws_0,
                FillText::set_m_aws_1,
                FillText::set_m_aws_2,
            ],
        ),
        (
            more.get_st_als(),
            [
                FillText::set_m_als_0,
                FillText::set_m_als_1,
                FillText::set_m_als_2,
            ],
        ),
        (
            more.get_st_awe(),
            [
                FillText::set_m_awe_0,
                FillText::set_m_awe_1,
                FillText::set_m_awe_2,
            ],
        ),
        (
            more.get_st_ale(),
            [
                FillText::set_m_ale_0,
                FillText::set_m_ale_1,
                FillText::set_m_ale_2,
            ],
        ),
    ];
    for (state, setters) in marks {
        let state = pick(state);
        for (i, set) in setters.iter().enumerate() {
            set(&more, state == i as i32);
        }
    }
    super::slides_shadow::sync_marks(ui);
    super::slides_guides::sync_marks(ui);
}

/// One of the items of this module. Returns whether `item` was one of them.
pub(crate) fn command(ui: &AppWindow, shell: &mut Shell, item: i32) -> bool {
    if !matches!(item, 110..=124 | 130..=135 | 500..=502 | 520..=531) {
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
        PICTURE => {
            if view.can_set_gradient() {
                choose_fill_picture(ui, shell);
            }
            return true;
        }
        PICTURE_STRETCH | PICTURE_TILE => view.set_fill_picture_tiled(item == PICTURE_TILE),
        520..=531 => {
            let at = (item - ARROW_FIRST) as usize;
            let size = SIZES[at % 3];
            let end = if at < 6 {
                ArrowEnd::Head
            } else {
                ArrowEnd::Tail
            };
            if (at / 3).is_multiple_of(2) {
                view.set_arrow_width(end, size)
            } else {
                view.set_arrow_length(end, size)
            }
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

/// What a stop was when the dialog opened: its exact position and opacity and
/// the texts the dialog showed for them. A field whose text was not touched
/// keeps the exact value (a stop at a third is shown as "33.3"; reading the
/// text back would move it), so OK without a change to a stop writes the
/// stop as it was.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Kept {
    position: f32,
    position_text: String,
    alpha: u8,
    transparency_text: String,
}

/// One stop as the dialog shows it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct StopForm {
    /// Percent.
    pub position: String,
    /// `RRGGBB`.
    pub hex: String,
    /// Whole percent (0 opaque, 100 clear).
    pub transparency: String,
    /// What the stop was before anything was typed; `None` for a stop the
    /// dialog made.
    pub kept: Option<Kept>,
}

impl StopForm {
    /// A stop made in a test: not tied to an old one.
    #[cfg(test)]
    pub(crate) fn new(position: &str, hex: &str, transparency: &str) -> Self {
        Self {
            position: position.into(),
            hex: hex.into(),
            transparency: transparency.into(),
            kept: None,
        }
    }

    fn of(position: f32, color: Rgba) -> Self {
        let position_text = number_text(f64::from(position) * 100.0);
        let transparency_text = transparency_text_of(color[3]);
        Self {
            position: position_text.clone(),
            hex: hex_of(color),
            transparency: transparency_text.clone(),
            kept: Some(Kept {
                position,
                position_text,
                alpha: color[3],
                transparency_text,
            }),
        }
    }
}

/// The whole percent of transparency an alpha byte is.
fn transparency_text_of(alpha: u8) -> String {
    format!("{:.0}", (255.0 - f64::from(alpha)) * 100.0 / 255.0)
}

/// The alpha byte a whole percent of transparency is.
fn alpha_of(transparency: u8) -> u8 {
    (f64::from(100 - transparency.min(100)) * 255.0 / 100.0).round() as u8
}

/// What is wrong with a value of the gradient dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GradientProblem {
    /// The position of this stop (from 0).
    Position(usize),
    /// The colour of this stop.
    Colour(usize),
    /// The transparency of this stop.
    Transparency(usize),
    Angle,
}

/// The kinds in the order of the dialog's chips.
pub(crate) const KINDS: [GradientKind; 4] = [
    GradientKind::Linear,
    GradientKind::Radial,
    GradientKind::Rectangular,
    GradientKind::Path,
];

/// The gradient dialog's fields.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GradientForm {
    pub stops: Vec<StopForm>,
    pub angle: String,
    /// The angle the gradient had and the text shown for it (as for a stop).
    kept_angle: Option<(f64, String)>,
    pub kind: GradientKind,
    /// The four shares of the focus of the other kinds.
    pub focus: [f32; 4],
    pub rotate: bool,
    pub scaled: bool,
    /// The selected shapes had different gradients: the form shows the
    /// first one's and says so.
    pub differs: bool,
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

/// A number typed with a point or a comma.
fn parse_number(text: &str) -> Option<f64> {
    text.trim()
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

impl GradientForm {
    /// The form for a shape: its gradient (the first [`MOST_STOPS`] stops),
    /// or for another fill a gradient from that colour to a lighter one, from
    /// top to bottom; `colour` is that fill's colour (or a plain accent when
    /// the shape has none).
    pub(crate) fn of(gradient: Option<&Gradient>, colour: Option<Rgba>) -> Self {
        if let Some(g) = gradient.filter(|g| g.stops.len() >= FEWEST_STOPS) {
            let angle = number_text(g.angle);
            return Self {
                stops: g
                    .stops
                    .iter()
                    .take(MOST_STOPS)
                    .map(|(position, color)| StopForm::of(*position, *color))
                    .collect(),
                kept_angle: Some((g.angle, angle.clone())),
                angle,
                kind: g.kind(),
                focus: g.focus,
                rotate: g.rotate_with_shape,
                scaled: g.scaled,
                differs: false,
            };
        }
        let first = colour.unwrap_or([0x44, 0x72, 0xC4, 0xFF]);
        let base = Gradient::linear(vec![(0.0, first), (1.0, lighter(first))], 90.0);
        let mut form = Self::of(Some(&base), None);
        // A new gradient has nothing to keep exact.
        for stop in &mut form.stops {
            stop.kept = None;
        }
        form.kept_angle = None;
        form
    }

    /// The gradient the form says, or what is wrong: the first problem in
    /// the order of the stops, then the angle.
    pub(crate) fn parse(&self) -> Result<Gradient, GradientProblem> {
        let mut stops = Vec::new();
        for (i, stop) in self.stops.iter().enumerate() {
            let position = match &stop.kept {
                Some(kept) if kept.position_text == stop.position.trim() => kept.position,
                _ => {
                    parse_number(&stop.position)
                        .filter(|p| (0.0..=100.0).contains(p))
                        .ok_or(GradientProblem::Position(i))? as f32
                        / 100.0
                }
            };
            let alpha = match &stop.kept {
                Some(kept) if kept.transparency_text == stop.transparency.trim() => kept.alpha,
                _ => alpha_of(
                    stop.transparency
                        .trim()
                        .parse::<u8>()
                        .ok()
                        .filter(|t| *t <= 100)
                        .ok_or(GradientProblem::Transparency(i))?,
                ),
            };
            let [r, g, b, _] = parse_hex(&stop.hex).ok_or(GradientProblem::Colour(i))?;
            stops.push((position, [r, g, b, alpha]));
        }
        let angle = match &self.kept_angle {
            Some((angle, text)) if *text == self.angle.trim() => *angle,
            _ => parse_number(&self.angle)
                .filter(|a| a.abs() <= 100_000.0)
                .ok_or(GradientProblem::Angle)?,
        };
        let mut gradient = Gradient::linear(stops, angle).with_kind(self.kind);
        gradient.scaled = self.scaled;
        gradient.rotate_with_shape = self.rotate;
        gradient.focus = self.focus;
        Ok(gradient)
    }

    /// Another stop, in the middle of the last gap, with that colour.
    /// False at the most.
    pub(crate) fn add_stop(&mut self) -> bool {
        if self.stops.len() >= MOST_STOPS {
            return false;
        }
        let last = self.stops.len() - 1;
        let at = |i: usize| parse_number(&self.stops[i].position).unwrap_or(0.0);
        let position = if last == 0 {
            100.0
        } else {
            (at(last - 1) + at(last)) / 2.0
        };
        let colour = self.stops[last].clone();
        self.stops.insert(
            last,
            StopForm {
                position: number_text(position),
                kept: None,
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

/// Where the gradient dialog's result goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GradientFor {
    /// The selected shapes, group members and table cells.
    Selection,
    /// The background dialog's gradient: kept for its Apply.
    Background,
}

/// What the gradient dialog was opened with.
#[derive(Clone, Debug)]
pub(crate) struct GradientState {
    tab: TabId,
    form: GradientForm,
    /// The stop a palette pick goes to.
    active: usize,
    target: GradientFor,
}

fn swatch(color: Rgba) -> Color {
    Color::from_argb_u8(color[3], color[0], color[1], color[2])
}

/// The colour a stop shows as, or none (clear) while the text is no colour;
/// the stop's own opacity is in it.
fn shown_colour(stop: &StopForm) -> Color {
    match parse_hex(&stop.hex) {
        Some([r, g, b, _]) => {
            let alpha = stop
                .transparency
                .trim()
                .parse::<u8>()
                .ok()
                .filter(|t| *t <= 100)
                .map_or(255, alpha_of);
            Color::from_argb_u8(alpha, r, g, b)
        }
        None => Color::from_argb_u8(0, 0, 0, 0),
    }
}

/// The five stops of the preview out of a form's stops (any number from two
/// to ten): in order of position; with more than five, the first, the last
/// and the three nearest to evenly spread between; with fewer, the last one
/// repeated.
pub(crate) fn preview_stops(form: &GradientForm) -> Vec<(f32, Color)> {
    let mut sorted: Vec<(f32, Color)> = form
        .stops
        .iter()
        .map(|s| {
            let p = parse_number(&s.position).unwrap_or(0.0).clamp(0.0, 100.0) / 100.0;
            (p as f32, shown_colour(s))
        })
        .collect();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    if sorted.len() > MOST_PREVIEW {
        let last = sorted.len() - 1;
        sorted = (0..MOST_PREVIEW)
            .map(|i| sorted[(i * last + (MOST_PREVIEW - 1) / 2) / (MOST_PREVIEW - 1)])
            .collect();
    }
    while sorted.len() < MOST_PREVIEW {
        let last = *sorted.last().expect("at least two stops");
        sorted.push((1.0_f32.max(last.0), last.1));
    }
    sorted
}

/// The stops of the preview (a Slint gradient has a fixed number).
const MOST_PREVIEW: usize = 5;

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
                transparency: stop.transparency.as_str().into(),
                can_remove,
            })
            .collect();
        ui.set_grad_rows(ModelRc::new(VecModel::from(rows)));
        ui.set_grad_angle(form.angle.as_str().into());
    }
    ui.set_grad_can_add(form.stops.len() < MOST_STOPS);
    let colours: Vec<Color> = form.stops.iter().map(shown_colour).collect();
    ui.set_grad_colors(ModelRc::new(VecModel::from(colours)));
    let sorted = preview_stops(form);
    ui.set_grad_preview_positions(ModelRc::new(VecModel::from(
        sorted.iter().map(|(p, _)| *p).collect::<Vec<f32>>(),
    )));
    ui.set_grad_preview_colors(ModelRc::new(VecModel::from(
        sorted.iter().map(|(_, c)| *c).collect::<Vec<Color>>(),
    )));
    // Slint's angles run from the bottom to the top at 0; ours from left to right.
    let angle = parse_number(&form.angle).map_or(90.0, |a| a as f32);
    ui.set_grad_preview_angle(angle + 90.0);
    let more = ui.global::<FillText>();
    more.set_grad_kind(
        KINDS
            .iter()
            .position(|k| *k == form.kind)
            .map_or(0, |i| i as i32),
    );
    more.set_grad_focus(
        FocusPlace::of(form.focus)
            .and_then(|place| FocusPlace::ALL.iter().position(|p| *p == place))
            .map_or(-1, |i| i as i32),
    );
    more.set_grad_rotate(i32::from(form.rotate));
    more.set_grad_scaled(i32::from(form.scaled));
    more.set_grad_note(if form.differs {
        ui.global::<FillText>().get_t_grad_differs()
    } else {
        SharedString::new()
    });
}

/// Open the gradient dialog on the selected shapes, with the gradient they
/// have or one made from their colour.
fn open_gradient(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.active_slides() else {
        return;
    };
    let view = &tab.view;
    let colour = match view.shape_fill() {
        Some(aster_surface::slide_view::FillState::Solid(color)) => Some(color),
        _ => None,
    };
    let (gradient, differs) = match view.fill_gradient() {
        Shared::Value(gradient) => (Some(gradient), false),
        // The first shape's own gradient, and a word that they differ.
        Shared::Differs => (view.shape_gradient(), true),
        Shared::Nothing => (None, false),
    };
    let mut form = GradientForm::of(gradient.as_ref(), colour);
    form.differs = differs && gradient.is_some();
    open_form(ui, shell, id, form, GradientFor::Selection);
}

/// Show the dialog with this form.
fn open_form(
    ui: &AppWindow,
    shell: &mut Shell,
    id: TabId,
    form: GradientForm,
    target: GradientFor,
) {
    let strings = shell.language.strings();
    let state = GradientState {
        tab: id,
        form,
        active: 0,
        target,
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

/// A field of a stop was typed into (`field` 0 the position, 1 the colour,
/// 2 the transparency): the preview follows and the complaint goes.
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
    match field {
        0 => stop.position = text.to_owned(),
        1 => stop.hex = text.to_owned(),
        _ => stop.transparency = text.to_owned(),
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

/// A kind chip (0 to 3), a focus chip (0 to 4) or one of the two check
/// boxes of the gradient dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GradientChoice {
    Kind(i32),
    Focus(i32),
    /// The check boxes, read from the window (`rotate`, `scaled`).
    Toggles,
}

/// A choice of the gradient dialog's kind, focus and check boxes.
pub(crate) fn gradient_choice(ui: &AppWindow, shell: &mut Shell, choice: GradientChoice) {
    let strings = shell.language.strings();
    let Some(state) = shell.shape_dialogs.gradient.as_mut() else {
        return;
    };
    match choice {
        GradientChoice::Kind(i) => {
            if let Some(kind) = usize::try_from(i).ok().and_then(|i| KINDS.get(i)) {
                state.form.kind = *kind;
            }
        }
        GradientChoice::Focus(i) => {
            if let Some(place) = usize::try_from(i).ok().and_then(|i| FocusPlace::ALL.get(i)) {
                state.form.focus = place.focus();
            }
        }
        GradientChoice::Toggles => {
            let more = ui.global::<FillText>();
            state.form.rotate = more.get_grad_rotate() == 1;
            state.form.scaled = more.get_grad_scaled() == 1;
        }
    }
    ui.set_grad_problem(SharedString::new());
    let state = state.clone();
    show_gradient(ui, strings, &state, false);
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
pub(crate) fn gradient_message(
    strings: &Strings,
    fill: &FillStrings,
    problem: GradientProblem,
) -> String {
    let with_stop = |stop: usize, text: &str| {
        format!(
            "{}: {text}",
            i18n::fill(strings.gradient_stop, "n", &(stop + 1).to_string())
        )
    };
    match problem {
        GradientProblem::Position(i) => with_stop(i, strings.gradient_err_position),
        GradientProblem::Colour(i) => with_stop(i, strings.colour_err_hex),
        GradientProblem::Transparency(i) => with_stop(i, fill.grad_err_transparency),
        GradientProblem::Angle => strings.gradient_err_angle.to_owned(),
    }
}

/// OK in the gradient dialog: a wrong value is said and the dialog stays;
/// else it closes and the shapes take the gradient (one step of undo), or
/// the background dialog keeps it for its Apply.
pub(crate) fn accept_gradient(ui: &AppWindow, shell: &mut Shell) {
    let Some(state) = shell.shape_dialogs.gradient.as_ref() else {
        ui.set_grad_open(false);
        return;
    };
    let tab_id = state.tab;
    let target = state.target;
    let gradient = match state.form.parse() {
        Ok(parsed) => parsed,
        Err(problem) => {
            let said = gradient_message(
                shell.language.strings(),
                shell.language.fill_strings(),
                problem,
            );
            ui.set_grad_problem(said.into());
            return;
        }
    };
    ui.set_grad_open(false);
    shell.shape_dialogs.gradient = None;
    if target == GradientFor::Background {
        super::slides_deck::gradient_chosen(ui, shell, tab_id, gradient);
        return;
    }
    if shell.tabs.active_id() == Some(tab_id)
        && let Some(tab) = shell.active_slides()
        && !tab.view.is_composing()
        && tab.view.set_fill_gradient(&gradient)
    {
        after_change(ui, shell);
    }
    ui.invoke_focus_document();
}

/// Escape or Cancel in the gradient dialog.
pub(crate) fn cancel_gradient(ui: &AppWindow, shell: &mut Shell) {
    ui.set_grad_open(false);
    shell.shape_dialogs.gradient = None;
    // Back in the background dialog, which keeps the keyboard.
    if ui.global::<DeckForm>().get_open() == 0 {
        ui.invoke_focus_document();
    }
}

/// Open the gradient dialog for the background dialog: with the gradient it
/// has (`gradient`) or one from its two colours; the result is handed back
/// with `slides_deck::gradient_chosen`.
pub(crate) fn open_for_background(ui: &AppWindow, shell: &mut Shell, gradient: Option<Gradient>) {
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let form = GradientForm::of(gradient.as_ref(), Some([0xDD, 0xEB, 0xF7, 0xFF]));
    open_form(ui, shell, id, form, GradientFor::Background);
}

// --- Picture fills ---

/// Ask for a picture file and make it the fill of the selected shapes (a PNG
/// or a JPEG; the file is read on a worker thread: a photograph can be large).
fn choose_fill_picture(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let weak = ui.as_weak();
    let _ = slint::spawn_local(async move {
        let types = [aster_platform::dialogs::FileType {
            name: strings.file_type_picture,
            extensions: &["png", "jpg", "jpeg"],
        }];
        let Some(path) =
            aster_platform::dialogs::pick_file_to_open(strings.insert_picture_dialog, &types).await
        else {
            return;
        };
        std::thread::spawn(move || {
            let read = std::fs::read(&path).ok();
            let _ = weak.upgrade_in_event_loop(move |ui| {
                deliver(
                    ui,
                    Box::new(move |ui, shell| fill_picture_chosen(ui, shell, id, read)),
                );
            });
        });
    });
}

/// The bytes of the file the person chose (`None`: it could not be read).
/// They become the fill of the selected shapes, one step of undo; a file
/// that cannot be a fill is said in the status bar and nothing changes.
pub(crate) fn fill_picture_chosen(
    ui: &AppWindow,
    shell: &mut Shell,
    tab: TabId,
    bytes: Option<Vec<u8>>,
) {
    if shell.tabs.active_id() != Some(tab) {
        return;
    }
    let fill = shell.language.fill_strings();
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if tab.view.is_composing() {
        return;
    }
    let said = match bytes {
        None => Some(fill.pic_fill_unreadable),
        Some(bytes) => match tab.view.set_fill_picture(Arc::from(bytes)) {
            Ok(true) => None,
            Ok(false) => return,
            Err(PictureFillError::Unreadable) => Some(fill.pic_fill_unreadable),
            Err(PictureFillError::TooLarge) => Some(fill.pic_fill_large),
        },
    };
    match said {
        None => after_change(ui, shell),
        Some(text) => ui.set_status_note(text.into()),
    }
}

/// The dialogs of this module and of `slides_insert` that are open, kept in
/// the shell.
#[derive(Debug, Default)]
pub(crate) struct ShapeDialogs {
    pub(crate) gradient: Option<GradientState>,
    pub(crate) alpha: Option<AlphaState>,
    pub(crate) adjust: Option<super::slides_insert::AdjustState>,
    pub(crate) shadow: Option<super::slides_shadow::ShadowState>,
}

// --- Wiring ---

/// Connect the callbacks of `FillText`: the gradient dialog's kind, focus and
/// check boxes, the background dialog's button, and the shadow dialog.
pub(crate) fn connect(ui: &AppWindow, shell: &std::rc::Rc<std::cell::RefCell<Shell>>) {
    let more = ui.global::<FillText>();
    macro_rules! wire {
        ($on:ident, |$ui:ident, $shell:ident $(, $arg:ident)*| $body:block) => {{
            let shell = shell.clone();
            let weak = ui.as_weak();
            more.$on(move |$($arg),*| {
                let (Some($ui), Ok(mut $shell)) = (weak.upgrade(), shell.try_borrow_mut()) else {
                    return;
                };
                let $shell = &mut *$shell;
                $body
            });
        }};
    }
    wire!(on_grad_kind_chosen, |ui, shell, i| {
        gradient_choice(&ui, shell, GradientChoice::Kind(i));
    });
    wire!(on_grad_focus_chosen, |ui, shell, i| {
        gradient_choice(&ui, shell, GradientChoice::Focus(i));
    });
    wire!(on_grad_toggled, |ui, shell| {
        gradient_choice(&ui, shell, GradientChoice::Toggles);
    });
    wire!(on_background_gradient, |ui, shell| {
        super::slides_deck::more_gradient(&ui, shell);
    });
    wire!(on_shadow_accept, |ui, shell| {
        super::slides_shadow::accept(&ui, shell);
    });
    wire!(on_shadow_cancel, |ui, shell| {
        super::slides_shadow::cancel(&ui, shell);
    });
    wire!(on_shadow_edited, |ui, shell| {
        super::slides_shadow::edited(&ui, shell);
    });
    wire!(on_shadow_pick, |ui, shell, i| {
        super::slides_shadow::pick(&ui, shell, i);
    });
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
        StopForm::new(position, hex, "0")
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
        assert_eq!(form.stops[1].transparency, "50");
        assert_eq!(form.kind, GradientKind::Linear);
        assert!(form.rotate && !form.scaled && !form.differs);
        // More than ten stops: the first ten.
        let many = Gradient::linear(
            (0..13)
                .map(|i| (i as f32 / 12.0, [i as u8, 0, 0, 255]))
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
        assert_eq!(plain.kind, GradientKind::Linear);
    }

    #[test]
    fn the_kind_the_focus_and_the_check_boxes_are_read_from_a_gradient_and_given_back() {
        let mut g = Gradient::linear(vec![(0.0, [1, 2, 3, 255]), (1.0, [4, 5, 6, 255])], 30.0)
            .with_kind(GradientKind::Path);
        g.focus = FocusPlace::BottomRight.focus();
        g.rotate_with_shape = false;
        g.scaled = true;
        let form = GradientForm::of(Some(&g), None);
        assert_eq!(form.kind, GradientKind::Path);
        assert_eq!(FocusPlace::of(form.focus), Some(FocusPlace::BottomRight));
        assert!(!form.rotate && form.scaled);
        // Nothing touched: the gradient comes back as it was.
        assert_eq!(form.parse().unwrap(), g);
    }

    #[test]
    fn what_was_not_touched_keeps_its_exact_value() {
        // A third, an angle of 12.34 degrees and an alpha of 77: the texts
        // are rounded, the values they stand for stay.
        let g = Gradient::linear(
            vec![
                (0.0, [1, 2, 3, 255]),
                (1.0 / 3.0, [4, 5, 6, 77]),
                (1.0, [7, 8, 9, 255]),
            ],
            12.34,
        );
        let mut form = GradientForm::of(Some(&g), None);
        assert_eq!(form.stops[1].position, "33.3");
        assert_eq!(form.parse().unwrap(), g);
        // The angle typed again, to another value: that value; the stops stay.
        form.angle = "20".into();
        let changed = form.parse().unwrap();
        assert_eq!(changed.angle, 20.0);
        assert_eq!(changed.stops, g.stops);
        // A position typed to another text is that number.
        form.stops[1].position = "50".into();
        assert_eq!(form.parse().unwrap().stops[1].0, 0.5);
        // The colour field is untouched: the colour of the stop stays.
        assert_eq!(form.parse().unwrap().stops[1].1, [4, 5, 6, 77]);
    }

    #[test]
    fn the_form_is_checked_and_read() {
        let mut form = GradientForm::of(None, Some([0, 0, 0, 255]));
        form.stops = vec![stop("0", "#FF0000"), stop("100", "0000ff")];
        form.angle = "45,5".into();
        let g = form.parse().unwrap();
        assert_eq!(
            g.stops,
            vec![(0.0, [255, 0, 0, 255]), (1.0, [0, 0, 255, 255])]
        );
        assert_eq!(g.angle, 45.5);
        let wrong = |stops: Vec<StopForm>, angle: &str| {
            let mut bad = form.clone();
            bad.stops = stops;
            bad.angle = angle.into();
            bad.parse().unwrap_err()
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
        assert_eq!(
            wrong(
                vec![stop("0", "FF0000"), StopForm::new("1", "0000FF", "101")],
                "0"
            ),
            GradientProblem::Transparency(1)
        );
        // A stop's transparency is its alpha.
        let mut clear = form.clone();
        clear.stops[0].transparency = "100".into();
        clear.stops[1].transparency = "50".into();
        let stops = clear.parse().unwrap().stops;
        assert_eq!((stops[0].1[3], stops[1].1[3]), (0, 128));
    }

    #[test]
    fn stops_are_added_to_ten_and_removed_to_two() {
        let mut form = GradientForm::of(None, Some([0, 0, 0, 255]));
        form.stops = vec![stop("0", "FF0000"), stop("100", "0000FF")];
        assert!(!form.remove_stop(0), "two is the fewest");
        for _ in 0..8 {
            assert!(form.add_stop());
        }
        assert_eq!(form.stops.len(), MOST_STOPS);
        assert!(!form.add_stop(), "ten is the most");
        let positions: Vec<f64> = form
            .stops
            .iter()
            .map(|s| s.position.parse().unwrap())
            .collect();
        assert!(positions.windows(2).all(|w| w[0] <= w[1]), "{positions:?}");
        assert!(form.remove_stop(1) && form.stops.len() == 9);
        assert!(!form.remove_stop(99));
    }

    #[test]
    fn the_preview_has_five_stops_out_of_any_number() {
        let few = GradientForm::of(None, Some([9, 9, 9, 255]));
        assert_eq!(preview_stops(&few).len(), MOST_PREVIEW);
        let g = Gradient::linear(
            (0..10)
                .map(|i| (i as f32 / 9.0, [i as u8 * 20, 0, 0, 255]))
                .collect(),
            0.0,
        );
        let many = GradientForm::of(Some(&g), None);
        let five = preview_stops(&many);
        assert_eq!(five.len(), MOST_PREVIEW);
        assert_eq!(five[0].0, 0.0);
        assert_eq!(five[4].0, 1.0);
        assert!(five.windows(2).all(|w| w[0].0 <= w[1].0));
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
