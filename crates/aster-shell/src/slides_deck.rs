//! The deck of a presentation in the window: the Background, Slide Size and
//! Header and Footer dialogs of the Slide menu, the thumbnails with several
//! slides selected, and the one place the three dialogs, the link dialog and
//! the transition's number question are driven from (`DeckForm` in
//! `ui/deck_dialogs.slint`).
//!
//! The work is the view's (`aster_surface::slide_view`, `editing/deck.rs`).
//! This module reads what the view says (`can_…`, the state queries), shows
//! it in the dialogs and the Slide menu, and carries the answers out. Every
//! OK is one step of undo, and Escape and Cancel change nothing.
//!
//! The Slide menu's codes (`slide-command` in `app.slint`): 300 Background,
//! 301 Slide Size, 302 Header and Footer; 303 to 310 and 320 to 353 are the
//! show and the transitions (`slides_show.rs`); 305 and 306 remove
//! animations; 311 to 313 are the links (`slides_links.rs`); 400 to 449 are
//! the presenter view and the show's settings (`slides_presenter.rs`).
//!
//! # The dialogs
//!
//! - Background: as the layout, a solid colour, a gradient of two colours at
//!   an angle, or a picture (PNG or JPEG); a check box hides the layout's
//!   graphics. "Apply" acts on the slides selected in the strip, "Apply to
//!   All" on every slide; the background and the check box are one step.
//!   A colour is typed as six hex digits, or chosen in the colour dialog
//!   (More Colours) through the swatch beside the field.
//! - Slide Size: 16:9, 4:3, 16:10, A4 or a size in centimetres (the limits
//!   the view takes, said in the dialog), and whether the content is scaled
//!   to fit or kept as it is.
//! - Header and Footer: the date (updating, in one of the first seven
//!   formats, or fixed text), the slide number, the footer text and "do not
//!   show on title slide". "Apply" acts on the selected slides, "Apply to
//!   All" on all. When a slide's layout has no placeholder for something
//!   asked, the dialog stays open and says how many could not be added.
//!
//! Nothing here acts while an input method composes: the items are disabled
//! and the commands return.

use std::sync::Arc;

use aster_shell::i18n::{self, Strings};
use aster_shell::office::SlidesTab;
use aster_shell::tabs::TabId;
use aster_slides::deck::{
    A4, BackgroundFill, MAX_SIDE, MIN_SIDE, SIXTEEN_TEN, STANDARD, SizeScale, WIDESCREEN,
    set_background, set_hide_background_graphics,
};
use aster_slides::fields::{Clock, Date, Time, date_text_at, english_date};
use aster_slides::footers::{DateOption, FooterOptions, FooterScope};
use aster_slides::{Fill, Gradient};
use aster_surface::slide_view::{BackgroundState, SlideSelect, SlideView};
use slint::{Color, ComponentHandle, ModelRc, SharedString, VecModel};

use super::colour_dialog::{self, ColourFor};
use super::slides_ui::after_change;
use super::{AppWindow, DeckForm, Shell, deliver, slides_links, slides_show};

/// EMU in a centimetre.
const EMU_CM: f64 = 360_000.0;

/// What the dialogs of this module are working on.
#[derive(Default)]
pub(crate) struct DeckState {
    /// The tab the dialog in front is for.
    pub(crate) for_tab: Option<TabId>,
    /// The picture chosen for the background: its bytes and its file's name.
    picture: Option<(Arc<[u8]>, String)>,
    /// The gradient of the background in full (kinds, focus, up to ten
    /// stops: what the gradient dialog makes), with the texts the two
    /// colour fields and the angle field had when it was set; it is used
    /// while those texts are unchanged, else the fields' two colours and
    /// angle are the gradient.
    pub(crate) gradient: Option<(Gradient, [String; 3])>,
    /// The ids of the slides the link dialog's list stands for.
    pub(crate) link_ids: Vec<u64>,
}

/// The texts of the Slide menu items, the dialogs and the show's overlay: put
/// into the global the windows' `.slint` files read them from.
macro_rules! texts {
    ($form:expr, $strings:expr; $($setter:ident = $field:ident),+ $(,)?) => {
        $($form.$setter($strings.$field.into());)+
    };
}

/// Copy the texts of a language into [`DeckForm`] (called with the others
/// when the language is chosen).
pub(crate) fn install_text(ui: &AppWindow, strings: &Strings) {
    let form = ui.global::<DeckForm>();
    texts!(form, strings;
        set_dk_menu_play_first = dk_menu_play_first,
        set_dk_menu_timings = dk_menu_timings,
        set_dk_menu_background = dk_menu_background,
        set_dk_menu_slide_size = dk_menu_slide_size,
        set_dk_menu_footer = dk_menu_footer,
        set_dk_menu_transition = dk_menu_transition,
        set_dk_menu_direction = dk_menu_direction,
        set_dk_menu_duration = dk_menu_duration,
        set_dk_menu_advance_after = dk_menu_advance_after,
        set_dk_menu_advance_click = dk_menu_advance_click,
        set_dk_menu_apply_all = dk_menu_apply_all,
        set_dk_menu_remove_anim = dk_menu_remove_anim,
        set_dk_menu_remove_anim_all = dk_menu_remove_anim_all,
        set_dk_menu_open_link = dk_menu_open_link,
        set_dk_menu_remove_link = dk_menu_remove_link,
        set_dk_tr_none = dk_tr_none,
        set_dk_tr_fade = dk_tr_fade,
        set_dk_tr_fade_black = dk_tr_fade_black,
        set_dk_tr_push = dk_tr_push,
        set_dk_tr_wipe = dk_tr_wipe,
        set_dk_tr_split = dk_tr_split,
        set_dk_tr_cover = dk_tr_cover,
        set_dk_tr_pull = dk_tr_pull,
        set_dk_tr_dissolve = dk_tr_dissolve,
        set_dk_tr_random_bar = dk_tr_random_bar,
        set_dk_tr_blinds = dk_tr_blinds,
        set_dk_tr_checker = dk_tr_checker,
        set_dk_tr_circle = dk_tr_circle,
        set_dk_tr_diamond = dk_tr_diamond,
        set_dk_tr_plus = dk_tr_plus,
        set_dk_tr_wedge = dk_tr_wedge,
        set_dk_tr_wheel = dk_tr_wheel,
        set_dk_tr_strips = dk_tr_strips,
        set_dk_tr_comb = dk_tr_comb,
        set_dk_dir_left = dk_dir_left,
        set_dk_dir_right = dk_dir_right,
        set_dk_dir_up = dk_dir_up,
        set_dk_dir_down = dk_dir_down,
        set_dk_dir_left_up = dk_dir_left_up,
        set_dk_dir_right_up = dk_dir_right_up,
        set_dk_dir_left_down = dk_dir_left_down,
        set_dk_dir_right_down = dk_dir_right_down,
        set_dk_dir_horizontal = dk_dir_horizontal,
        set_dk_dir_vertical = dk_dir_vertical,
        set_dk_dir_h_out = dk_dir_h_out,
        set_dk_dir_h_in = dk_dir_h_in,
        set_dk_dir_v_out = dk_dir_v_out,
        set_dk_dir_v_in = dk_dir_v_in,
        set_dk_apply = dk_apply,
        set_dk_apply_all = dk_apply_all,
        set_dk_close = dk_close,
        set_dk_bg_title = dk_bg_title,
        set_dk_bg_layout = dk_bg_layout,
        set_dk_bg_solid = dk_bg_solid,
        set_dk_bg_gradient = dk_bg_gradient,
        set_dk_bg_picture = dk_bg_picture,
        set_dk_bg_color = dk_bg_color,
        set_dk_bg_color_from = dk_bg_color_from,
        set_dk_bg_color_to = dk_bg_color_to,
        set_dk_bg_more_colours = dk_bg_more_colours,
        set_dk_bg_angle = dk_bg_angle,
        set_dk_bg_choose = dk_bg_choose,
        set_dk_bg_no_picture = dk_bg_no_picture,
        set_dk_bg_hide_graphics = dk_bg_hide_graphics,
        set_dk_bg_err_angle = dk_bg_err_angle,
        set_dk_bg_err_picture = dk_bg_err_picture,
        set_dk_bg_err_read = dk_bg_err_read,
        set_dk_size_title = dk_size_title,
        set_dk_size_widescreen = dk_size_widescreen,
        set_dk_size_standard = dk_size_standard,
        set_dk_size_custom = dk_size_custom,
        set_dk_size_width = dk_size_width,
        set_dk_size_height = dk_size_height,
        set_dk_size_fit = dk_size_fit,
        set_dk_size_keep = dk_size_keep,
        set_dk_size_hint = dk_size_hint,
        set_dk_size_err_number = dk_size_err_number,
        set_dk_size_err_range = dk_size_err_range,
        set_dk_footer_title = dk_footer_title,
        set_dk_footer_date = dk_footer_date,
        set_dk_footer_auto = dk_footer_auto,
        set_dk_footer_fixed = dk_footer_fixed,
        set_dk_footer_fixed_text = dk_footer_fixed_text,
        set_dk_footer_number = dk_footer_number,
        set_dk_footer_text = dk_footer_text,
        set_dk_footer_skip_title = dk_footer_skip_title,
        set_dk_link_kind_address = dk_link_kind_address,
        set_dk_link_kind_slide = dk_link_kind_slide,
        set_dk_link_kind_jump = dk_link_kind_jump,
        set_dk_link_next = dk_link_next,
        set_dk_link_previous = dk_link_previous,
        set_dk_link_first = dk_link_first,
        set_dk_link_last = dk_link_last,
        set_dk_link_end = dk_link_end,
        set_dk_link_tooltip = dk_link_tooltip,
        set_dk_link_remove = dk_link_remove,
        set_dk_link_slides = dk_link_slides,
        set_dk_link_err_empty = dk_link_err_empty,
        set_dk_link_err_long = dk_link_err_long,
        set_dk_link_err_char = dk_link_err_char,
        set_dk_link_err_scheme = dk_link_err_scheme,
        set_dk_link_err_slide = dk_link_err_slide,
        set_dk_duration_title = dk_duration_title,
        set_dk_duration_label = dk_duration_label,
        set_dk_advance_title = dk_advance_title,
        set_dk_advance_label = dk_advance_label,
        set_dk_seconds_err = dk_seconds_err,
        set_dk_show_end = dk_show_end,
    );
}

// --- The state of the menu items ---

/// Tell the Slide menu what its items may do, and what the marks should
/// show (the marks themselves are written by [`sync_marks`]).
pub(crate) fn sync(ui: &AppWindow, tab: &SlidesTab) {
    let view = &tab.view;
    let form = ui.global::<DeckForm>();
    let idle = !view.is_composing() && !view.is_presenting();
    let slides = view.count() > 0;
    form.set_can_background(idle && view.can_set_background());
    form.set_can_size(idle);
    form.set_can_footer(idle && view.can_set_footers());
    form.set_can_play(slides && !view.is_presenting());
    slides_show::sync(&form, view, idle);
    slides_links::sync(&form, view, idle);
}

/// Write the check marks of the transition items from what [`sync`] stored
/// (called with the other marks, see `writer_ui::sync_menu_marks`).
pub(crate) fn sync_marks(ui: &AppWindow) {
    slides_show::sync_marks(&ui.global::<DeckForm>());
}

// --- Wiring ---

/// Connect the callbacks of [`DeckForm`] to this module.
pub(crate) fn connect(ui: &AppWindow, shell: &std::rc::Rc<std::cell::RefCell<Shell>>) {
    let form = ui.global::<DeckForm>();
    macro_rules! on {
        ($register:ident, |$ui:ident, $shell:ident $(, $arg:ident)*| $body:block) => {{
            let shell = shell.clone();
            let weak = ui.as_weak();
            form.$register(move |$($arg),*| {
                let (Some($ui), Ok(mut $shell)) = (weak.upgrade(), shell.try_borrow_mut()) else {
                    return;
                };
                let $shell = &mut *$shell;
                $body
            });
        }};
    }
    on!(on_accept, |ui, shell, button| {
        accept(&ui, shell, button);
    });
    on!(on_cancel, |ui, shell| {
        cancel(&ui, shell);
    });
    on!(on_changed, |ui, shell, code| {
        changed(&ui, shell, code);
    });
    on!(on_action, |ui, shell, code| {
        action(&ui, shell, code);
    });
}

/// The dialog in front: OK or one of its other buttons (`button`: 0 the
/// main one, 1 "Apply to All" or "Remove Link").
fn accept(ui: &AppWindow, shell: &mut Shell, button: i32) {
    match ui.global::<DeckForm>().get_open() {
        1 => accept_background(ui, shell, button == 1),
        2 => accept_size(ui, shell),
        3 => accept_footer(ui, shell, button == 1),
        4 => slides_links::accept(ui, shell, button == 1),
        5 => slides_show::answer(ui, shell),
        _ => {}
    }
}

/// Escape or Cancel: nothing changes.
pub(crate) fn cancel(ui: &AppWindow, shell: &mut Shell) {
    close(ui, shell);
}

/// Close the dialog in front.
pub(crate) fn close(ui: &AppWindow, shell: &mut Shell) {
    let form = ui.global::<DeckForm>();
    form.set_open(0);
    shell.deck.for_tab = None;
    shell.deck.picture = None;
    shell.deck.gradient = None;
    ui.invoke_focus_document();
}

/// Something in a dialog was changed that the Rust side answers (the numbers
/// are those of `deck_dialogs.slint`).
fn changed(ui: &AppWindow, _shell: &mut Shell, code: i32) {
    let form = ui.global::<DeckForm>();
    match code {
        // The background's kind was chosen.
        1 => form.set_bg_problem(SharedString::new()),
        // A colour of the background was typed: its swatch follows.
        2 | 3 => {
            if code == 2 {
                let color = colour_dialog::parse_hex(form.get_bg_color1().as_str());
                form.set_bg_swatch1(swatch(color));
            } else {
                let color = colour_dialog::parse_hex(form.get_bg_color2().as_str());
                form.set_bg_swatch2(swatch(color));
            }
            form.set_bg_problem(SharedString::new());
        }
        // A size preset was chosen: its sides go into the fields.
        10 => {
            if let Some(size) = preset_size(form.get_sz_preset()) {
                form.set_sz_width(cm_text(size.0).into());
                form.set_sz_height(cm_text(size.1).into());
            }
            form.set_sz_problem(SharedString::new());
        }
        // A side was typed: the preset is the one that has these sides, or
        // the custom one.
        11 => {
            let width = parse_cm(form.get_sz_width().as_str());
            let height = parse_cm(form.get_sz_height().as_str());
            let preset = match (width, height) {
                (Some(w), Some(h)) => preset_of((emu(w), emu(h))),
                _ => CUSTOM,
            };
            form.set_sz_preset(preset);
            form.set_sz_problem(SharedString::new());
        }
        // The link's kind, jump or slide was chosen, or its address typed:
        // what the last OK said about the old choice no longer holds.
        20 => form.set_lk_problem(SharedString::new()),
        _ => {}
    }
}

/// A button inside a dialog (the numbers are those of `deck_dialogs.slint`):
/// 1 and 2 open the colour dialog for the background's first or second
/// colour, 3 asks for a picture.
fn action(ui: &AppWindow, shell: &mut Shell, code: i32) {
    let form = ui.global::<DeckForm>();
    match code {
        1 | 2 => {
            let typed = if code == 1 {
                form.get_bg_color1()
            } else {
                form.get_bg_color2()
            };
            let current = colour_dialog::parse_hex(typed.as_str());
            let which = if code == 1 { 0 } else { 1 };
            colour_dialog::open(ui, shell, ColourFor::DeckColour(which), current);
        }
        3 => choose_picture(ui, shell),
        _ => {}
    }
}

/// The colour dialog was accepted for a background colour of the dialog:
/// the field and its swatch take it. Returns whether the document changed
/// (it does not).
pub(crate) fn set_colour(ui: &AppWindow, which: u8, color: [u8; 4]) -> bool {
    let form = ui.global::<DeckForm>();
    let hex = colour_dialog::hex_of(color);
    if which == 0 {
        form.set_bg_color1(hex.into());
        form.set_bg_swatch1(swatch(Some(color)));
    } else {
        form.set_bg_color2(hex.into());
        form.set_bg_swatch2(swatch(Some(color)));
    }
    form.set_bg_problem(SharedString::new());
    false
}

fn swatch(color: Option<[u8; 4]>) -> Color {
    match color {
        Some(c) => Color::from_rgb_u8(c[0], c[1], c[2]),
        None => Color::from_argb_u8(0, 0, 0, 0),
    }
}

/// The menu's codes of the deck (see the module documentation).
pub(crate) fn menu(ui: &AppWindow, shell: &mut Shell, code: i32) {
    match code {
        300 => open_background(ui, shell),
        301 => open_size(ui, shell),
        302 => open_footer(ui, shell),
        311..=313 => slides_links::menu(ui, shell, code),
        _ => slides_show::menu(ui, shell, code),
    }
}

/// The tab in front, if it is a presentation that no input method is
/// composing in; its id.
fn ready(shell: &mut Shell) -> Option<TabId> {
    let id = shell.tabs.active_id()?;
    let tab = shell.active_slides()?;
    (!tab.view.is_composing() && !tab.view.is_presenting()).then_some(id)
}

// --- Background ---

fn open_background(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = ready(shell) else {
        return;
    };
    let Some(tab) = shell.active_slides() else {
        return;
    };
    let view = &tab.view;
    if !view.can_set_background() {
        return;
    }
    let (mut mode, mut one, mut two, mut angle) = (0, [0xFF; 4], [0xDD, 0xEB, 0xF7, 0xFF], 90.0);
    let mut picture = None;
    match view.background_state() {
        BackgroundState::Own(Some(Fill::Solid(color))) => {
            mode = 1;
            one = color;
        }
        BackgroundState::Own(Some(Fill::Gradient(gradient))) if gradient.stops.len() >= 2 => {
            mode = 2;
            one = gradient.stops[0].1;
            two = gradient.stops[gradient.stops.len() - 1].1;
            angle = gradient.angle;
        }
        BackgroundState::Own(Some(Fill::Picture(fill))) => {
            mode = 3;
            picture = Some(fill.image.clone());
        }
        _ => {}
    }
    let hide = view.hides_background_graphics();
    let full = match view.background_state() {
        BackgroundState::Own(Some(Fill::Gradient(g))) if g.stops.len() >= 2 => Some((
            g.clone(),
            [
                colour_dialog::hex_of(one),
                colour_dialog::hex_of(two),
                angle_text(angle),
            ],
        )),
        _ => None,
    };
    shell.deck.gradient = full;
    let name = ui.global::<DeckForm>().get_dk_bg_picture().to_string();
    shell.deck.picture = picture.map(|bytes| (bytes, name.clone()));
    shell.deck.for_tab = Some(id);
    let form = ui.global::<DeckForm>();
    form.set_bg_mode(mode);
    form.set_bg_color1(colour_dialog::hex_of(one).into());
    form.set_bg_color2(colour_dialog::hex_of(two).into());
    form.set_bg_swatch1(swatch(Some(one)));
    form.set_bg_swatch2(swatch(Some(two)));
    form.set_bg_angle(angle_text(angle).into());
    form.set_bg_picture(if mode == 3 {
        name.into()
    } else {
        SharedString::new()
    });
    form.set_bg_hide(i32::from(hide));
    form.set_bg_problem(SharedString::new());
    form.set_open(1);
}

fn angle_text(angle: f64) -> String {
    let text = format!("{angle:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// An angle typed: a number from 0 up to but not including 360.
fn parse_angle(text: &str) -> Option<f64> {
    let value: f64 = text.trim().replace(',', ".").parse().ok()?;
    (value.is_finite() && (0.0..360.0).contains(&value)).then_some(value)
}

/// The background the dialog asks for, or what is wrong with it.
fn background_fill(
    strings: &Strings,
    form: &DeckForm<'_>,
    picture: Option<&(Arc<[u8]>, String)>,
) -> Result<BackgroundFill, String> {
    let color = |typed: SharedString| {
        colour_dialog::parse_hex(typed.as_str()).ok_or_else(|| strings.colour_err_hex.to_owned())
    };
    match form.get_bg_mode() {
        1 => Ok(BackgroundFill::Solid(color(form.get_bg_color1())?)),
        2 => {
            let from = color(form.get_bg_color1())?;
            let to = color(form.get_bg_color2())?;
            let angle = parse_angle(form.get_bg_angle().as_str())
                .ok_or_else(|| strings.dk_bg_err_angle.to_owned())?;
            Ok(BackgroundFill::Gradient {
                stops: vec![(0.0, from), (1.0, to)],
                angle,
            })
        }
        3 => match picture {
            Some((bytes, _)) => Ok(BackgroundFill::Picture(bytes.clone())),
            None => Err(strings.dk_bg_err_picture.to_owned()),
        },
        _ => Ok(BackgroundFill::Layout),
    }
}

/// Give `targets` the background and the graphics setting in one step: a
/// single slide goes through the slide's own edit, several through the
/// deck's, as the view's own commands do. The slides selected in the strip
/// stay selected.
fn apply_background(
    view: &mut SlideView,
    targets: Vec<usize>,
    fill: &BackgroundFill,
    full: Option<&Fill>,
    hide: bool,
) -> bool {
    // A composition left open is committed first (the view's commands do it
    // themselves; this one is made of the deck's edit).
    let hidden = view.is_hidden();
    view.set_hidden(hidden);
    let layouts = view.presentation().layouts.clone();
    let change = |slide: &mut aster_slides::Slide| {
        let layout = slide.layout.and_then(|l| layouts.get(l));
        let mut any = match full {
            Some(full) => set_full_background(slide, full),
            None => set_background(slide, layout, fill),
        };
        any |= set_hide_background_graphics(slide, layout, hide);
        any
    };
    let keep = targets.clone();
    let changed = view.edit_deck_with(|slides, _| {
        let mut any = false;
        for &i in &targets {
            if let Some(slide) = slides.get_mut(i) {
                any |= change(slide);
            }
        }
        any
    });
    if changed {
        // The deck's edit leaves only the current slide selected.
        let current = view.current();
        for &i in keep.iter().filter(|&&i| i != current) {
            view.select_slide(i, SlideSelect::Toggle);
        }
    }
    changed
}

/// The slide with a background of its own of this fill (a gradient the
/// dialog made in full).
fn set_full_background(slide: &mut aster_slides::Slide, fill: &Fill) -> bool {
    if slide.background_own && slide.background.as_ref() == Some(fill) {
        return false;
    }
    slide.background_own = true;
    slide.background = Some(fill.clone());
    true
}

/// The gradient of the gradient dialog, when the dialog asks for a gradient
/// background and has not touched its colour and angle fields since.
fn full_background(shell: &Shell, form: &DeckForm<'_>) -> Option<Fill> {
    if form.get_bg_mode() != 2 {
        return None;
    }
    let (gradient, texts) = shell.deck.gradient.as_ref()?;
    let now = [
        form.get_bg_color1().to_string(),
        form.get_bg_color2().to_string(),
        form.get_bg_angle().to_string(),
    ];
    (now == *texts)
        .then(|| gradient.sanitised())
        .flatten()
        .map(Fill::Gradient)
}

fn accept_background(ui: &AppWindow, shell: &mut Shell, all: bool) {
    let strings = shell.language.strings();
    let form = ui.global::<DeckForm>();
    let fill = match background_fill(strings, &form, shell.deck.picture.as_ref()) {
        Ok(fill) => fill,
        Err(said) => {
            form.set_bg_problem(said.into());
            return;
        }
    };
    let hide = form.get_bg_hide() == 1;
    let full = full_background(shell, &form);
    let id = shell.deck.for_tab;
    close(ui, shell);
    if shell.tabs.active_id() != id {
        return;
    }
    let Some(tab) = shell.active_slides() else {
        return;
    };
    let targets: Vec<usize> = if all {
        (0..tab.view.count()).collect()
    } else {
        tab.view.selected_slides()
    };
    if apply_background(&mut tab.view, targets, &fill, full.as_ref(), hide) {
        after_change(ui, shell);
    }
}

/// The background dialog's "more gradient options" button: the gradient
/// dialog opens on the gradient the dialog has (the full one it was given, or
/// the two colours and the angle of its fields); its OK comes back through
/// [`gradient_chosen`].
pub(crate) fn more_gradient(ui: &AppWindow, shell: &mut Shell) {
    let form = ui.global::<DeckForm>();
    if form.get_open() != 1 {
        return;
    }
    let texts = [
        form.get_bg_color1().to_string(),
        form.get_bg_color2().to_string(),
        form.get_bg_angle().to_string(),
    ];
    let kept = shell
        .deck
        .gradient
        .as_ref()
        .filter(|(_, was)| *was == texts)
        .map(|(g, _)| g.clone());
    let gradient = kept.or_else(|| {
        let from = colour_dialog::parse_hex(&texts[0])?;
        let to = colour_dialog::parse_hex(&texts[1])?;
        let angle = parse_angle(&texts[2])?;
        Some(Gradient::linear(vec![(0.0, from), (1.0, to)], angle))
    });
    super::slides_fill::open_for_background(ui, shell, gradient);
}

/// The gradient dialog was accepted for the background: the dialog's colour
/// and angle fields show it (its first and last stop, its angle) and Apply
/// uses it whole while they stay as they are.
pub(crate) fn gradient_chosen(ui: &AppWindow, shell: &mut Shell, tab: TabId, gradient: Gradient) {
    let form = ui.global::<DeckForm>();
    if form.get_open() != 1 || shell.deck.for_tab != Some(tab) {
        return;
    }
    let first = gradient.stops.first().map_or([0xFF; 4], |s| s.1);
    let last = gradient.stops.last().map_or([0xFF; 4], |s| s.1);
    form.set_bg_color1(colour_dialog::hex_of(first).into());
    form.set_bg_color2(colour_dialog::hex_of(last).into());
    form.set_bg_swatch1(swatch(Some(first)));
    form.set_bg_swatch2(swatch(Some(last)));
    form.set_bg_angle(angle_text(gradient.angle).into());
    form.set_bg_problem(SharedString::new());
    let texts = [
        form.get_bg_color1().to_string(),
        form.get_bg_color2().to_string(),
        form.get_bg_angle().to_string(),
    ];
    shell.deck.gradient = Some((gradient, texts));
}

/// Ask for a picture file for the background (PNG or JPEG); the dialog
/// shows its name once it has been read.
fn choose_picture(ui: &AppWindow, shell: &mut Shell) {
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
        // Read and checked on a worker thread: a photo can be large.
        std::thread::spawn(move || {
            let read = std::fs::read(&path).ok();
            let name = super::files::display_name(&path);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                deliver(
                    ui,
                    Box::new(move |ui, shell| {
                        if shell.tabs.active_id() == Some(id) {
                            picture_chosen(ui, shell, &name, read);
                        }
                    }),
                );
            });
        });
    });
}

/// The bytes of the picture the user chose (`None`: the file could not be
/// read). A PNG or JPEG that decodes is kept for Apply; anything else is
/// said in the dialog.
pub(crate) fn picture_chosen(
    ui: &AppWindow,
    shell: &mut Shell,
    name: &str,
    bytes: Option<Vec<u8>>,
) {
    let strings = shell.language.strings();
    let form = ui.global::<DeckForm>();
    if form.get_open() != 1 {
        return;
    }
    let usable = bytes.filter(|bytes| {
        matches!(
            aster_image::sniff(bytes),
            aster_image::Kind::Png | aster_image::Kind::Jpeg
        ) && aster_image::decode(bytes, 64).is_ok()
    });
    match usable {
        Some(bytes) => {
            shell.deck.picture = Some((Arc::from(bytes), name.to_owned()));
            form.set_bg_picture(name.into());
            form.set_bg_problem(SharedString::new());
        }
        None => form.set_bg_problem(strings.dk_bg_err_read.into()),
    }
}

// --- Slide size ---

/// The chip of the custom size.
const CUSTOM: i32 = 4;

fn preset_size(index: i32) -> Option<(i64, i64)> {
    match index {
        0 => Some(WIDESCREEN),
        1 => Some(STANDARD),
        2 => Some(SIXTEEN_TEN),
        3 => Some(A4),
        _ => None,
    }
}

fn preset_of(size: (i64, i64)) -> i32 {
    (0..4)
        .find(|&i| preset_size(i) == Some(size))
        .unwrap_or(CUSTOM)
}

/// Centimetres as the dialog shows them: up to two decimals, no trailing
/// zeros.
fn cm_text(emu: i64) -> String {
    let text = format!("{:.2}", emu as f64 / EMU_CM);
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// A length typed in centimetres (a dot or a comma may be the decimal
/// mark).
fn parse_cm(text: &str) -> Option<f64> {
    let value: f64 = text.trim().replace(',', ".").parse().ok()?;
    (value.is_finite() && value > 0.0).then_some(value)
}

fn emu(cm: f64) -> i64 {
    (cm * EMU_CM).round().min(1e12) as i64
}

fn open_size(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = ready(shell) else {
        return;
    };
    let strings = shell.language.strings();
    let Some(tab) = shell.active_slides() else {
        return;
    };
    let size = tab.view.slide_size();
    shell.deck.for_tab = Some(id);
    let form = ui.global::<DeckForm>();
    form.set_sz_preset(preset_of(size));
    form.set_sz_width(cm_text(size.0).into());
    form.set_sz_height(cm_text(size.1).into());
    form.set_sz_scale(0);
    form.set_sz_hint(
        i18n::fill(
            &i18n::fill(strings.dk_size_hint, "min", &cm_text(MIN_SIDE)),
            "max",
            &cm_text(MAX_SIDE),
        )
        .into(),
    );
    form.set_sz_problem(SharedString::new());
    form.set_open(2);
}

fn accept_size(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let form = ui.global::<DeckForm>();
    let (Some(width), Some(height)) = (
        parse_cm(form.get_sz_width().as_str()),
        parse_cm(form.get_sz_height().as_str()),
    ) else {
        form.set_sz_problem(strings.dk_size_err_number.into());
        return;
    };
    let size = (emu(width), emu(height));
    if !aster_slides::Presentation::is_valid_size(size) {
        let said = i18n::fill(
            &i18n::fill(strings.dk_size_err_range, "min", &cm_text(MIN_SIDE)),
            "max",
            &cm_text(MAX_SIDE),
        );
        form.set_sz_problem(said.into());
        return;
    }
    let scale = if form.get_sz_scale() == 1 {
        SizeScale::Keep
    } else {
        SizeScale::Fit
    };
    let id = shell.deck.for_tab;
    close(ui, shell);
    if shell.tabs.active_id() != id {
        return;
    }
    if let Some(tab) = shell.active_slides()
        && tab.view.set_slide_size(size.0, size.1, scale)
    {
        after_change(ui, shell);
    }
}

// --- Header and footer ---

/// How many date formats the dialog offers: PowerPoint's thirteen. A date
/// the dialog makes is a field of English (`en-US`) text, and the view shows
/// all thirteen live for it (`aster_slides::fields::date_text_at`).
const DATE_FORMATS: u8 = 13;

/// What each date format shows now, as the view will show a new date field
/// (language `en-US`): the local date and time. Same as the field's own text
/// where the view can show it live.
fn date_formats(now: super::slides_clock::Now) -> Vec<String> {
    let date = Date {
        year: now.date.0,
        month: now.date.1,
        day: now.date.2,
    };
    let clock = Clock {
        date,
        time: Some(Time {
            hour: now.time.0,
            minute: now.time.1,
            second: now.time.2,
        }),
        words: None,
    };
    (1..=DATE_FORMATS)
        .map(|kind| date_text_at(kind, &clock, "en-US").unwrap_or_else(|| english_date(kind, date)))
        .collect()
}

fn open_footer(ui: &AppWindow, shell: &mut Shell) {
    let Some(id) = ready(shell) else {
        return;
    };
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if !tab.view.can_set_footers() {
        return;
    }
    let options = tab.view.footer_options();
    shell.deck.for_tab = Some(id);
    let formats: Vec<SharedString> = date_formats(shell.clock.now())
        .into_iter()
        .map(Into::into)
        .collect();
    let form = ui.global::<DeckForm>();
    form.set_ft_formats(ModelRc::new(VecModel::from(formats)));
    let (date, mode, format, fixed) = match &options.date {
        DateOption::None => (0, 0, 0, String::new()),
        DateOption::Auto(kind) => (
            1,
            0,
            i32::from((*kind).clamp(1, DATE_FORMATS)) - 1,
            String::new(),
        ),
        DateOption::Fixed(text) => (1, 1, 0, text.clone()),
    };
    form.set_ft_date(date);
    form.set_ft_date_mode(mode);
    form.set_ft_format(format);
    form.set_ft_fixed(fixed.into());
    form.set_ft_number(i32::from(options.number));
    form.set_ft_footer_on(i32::from(options.footer.is_some()));
    form.set_ft_footer(options.footer.clone().unwrap_or_default().into());
    form.set_ft_skip(i32::from(options.skip_title_slide));
    form.set_ft_message(SharedString::new());
    form.set_ft_applied(false);
    form.set_open(3);
}

/// The options the dialog's fields say.
fn footer_options(form: &DeckForm<'_>) -> FooterOptions {
    let date = if form.get_ft_date() != 1 {
        DateOption::None
    } else if form.get_ft_date_mode() == 1 {
        DateOption::Fixed(form.get_ft_fixed().to_string())
    } else {
        DateOption::Auto((form.get_ft_format().clamp(0, i32::from(DATE_FORMATS) - 1) + 1) as u8)
    };
    FooterOptions {
        date,
        footer: (form.get_ft_footer_on() == 1).then(|| form.get_ft_footer().to_string()),
        number: form.get_ft_number() == 1,
        skip_title_slide: form.get_ft_skip() == 1,
    }
}

fn accept_footer(ui: &AppWindow, shell: &mut Shell, all: bool) {
    let strings = shell.language.strings();
    let form = ui.global::<DeckForm>();
    let options = footer_options(&form);
    let id = shell.deck.for_tab;
    if shell.tabs.active_id() != id {
        close(ui, shell);
        return;
    }
    let Some(tab) = shell.active_slides() else {
        close(ui, shell);
        return;
    };
    let scope = if all {
        FooterScope::All
    } else {
        FooterScope::Selected
    };
    let outcome = tab.view.set_footers(&options, scope);
    let changed = outcome.slides > 0;
    if outcome.missing == 0 {
        close(ui, shell);
    } else {
        // What the layouts could not give is said in the dialog, which
        // stays until it is closed.
        let mut lines = vec![
            i18n::fill(strings.dk_footer_done, "count", &outcome.slides.to_string()),
            i18n::fill(
                strings.dk_footer_missing,
                "count",
                &outcome.missing.to_string(),
            ),
        ];
        if outcome.title_slides > 0 {
            lines.push(i18n::fill(
                strings.dk_footer_title_skipped,
                "count",
                &outcome.title_slides.to_string(),
            ));
        }
        form.set_ft_message(lines.join("\n").into());
        form.set_ft_applied(true);
    }
    if changed {
        after_change(ui, shell);
    }
}

// --- The thumbnails ---

/// What the status bar adds to the slide's position: how many slides are
/// selected in the strip, and how many animations the slide has.
pub(crate) fn status_parts(strings: &Strings, tab: &SlidesTab) -> Vec<String> {
    let mut parts = Vec::new();
    let selected = tab.view.selected_slide_count();
    if selected > 1 {
        parts.push(i18n::fill(
            strings.dk_status_selected,
            "count",
            &selected.to_string(),
        ));
    }
    let count = tab.view.animation_count();
    let effects = count.entrance + count.exit + count.emphasis + count.path + count.other;
    if effects == 1 {
        parts.push(strings.dk_status_animation_one.to_owned());
    } else if effects > 1 {
        parts.push(i18n::fill(
            strings.dk_status_animations,
            "count",
            &effects.to_string(),
        ));
    }
    parts
}
