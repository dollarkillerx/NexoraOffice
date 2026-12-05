//! Text directions, the context menu and a few small things of a
//! presentation in the window.
//!
//! The Slide menu's codes 600 to 649 (`slide-command` in `app.slint`):
//! 600 to 606 are Format → Text Direction (horizontal, rotated 90 degrees,
//! rotated 270 degrees, stacked, stacked right to left, East Asian vertical,
//! Mongolian: the seven values of [`TextDirection`] in this order); 610 to
//! 612 are the three directions of a table cell's text the Table menu has
//! besides its first four (stacked right to left, East Asian vertical,
//! Mongolian); 640 is Edit Text of the context menu (the caret goes into the
//! selected shape, as Enter does).
//!
//! The context menu is a menu drawn by Slint (`ui/context_menu.slint`): a
//! right click on the slide or on a thumbnail makes the view select what is
//! under the pointer (`SlideView::context_press`), then this module fills the
//! rows. Each row stands for a callback the menu bar's items call, so there
//! is one implementation of every command; a row is enabled from the
//! property that enables its twin in the menu bar. No menu opens during a
//! show or while a dialog is up.
//!
//! Also here: the reason the status bar gives when a selection of several
//! objects cannot be grouped, and the pointing hand over a link in the show.
//!
//! Nothing here acts while an input method composes (the items are disabled
//! and the handlers of the menu channel refuse); a right click commits the
//! composition first, through the view.

use aster_shell::i18n::{self, Strings};
use aster_shell::office::SlidesTab;
use aster_slides::{CellDirection, TextDirection};
use aster_surface::slide_view::{ContextHit, GroupRefusal, SlideView};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::slides_ui::after_change;
use super::{AppWindow, ContextEntry, ContextForm, DeckForm, Shell, slides_dialogs};

/// The seven text directions in the order of the menu (codes 600 to 606).
pub(crate) const DIRECTIONS: [TextDirection; 7] = [
    TextDirection::Horizontal,
    TextDirection::Down,
    TextDirection::Up,
    TextDirection::Stacked,
    TextDirection::StackedRtl,
    TextDirection::EastAsian,
    TextDirection::Mongolian,
];

/// The directions of a cell's text the menu has the codes 610 to 612 for.
const CELL_DIRECTIONS: [CellDirection; 3] = [
    CellDirection::StackedRtl,
    CellDirection::EastAsian,
    CellDirection::Mongolian,
];

/// The words of the seven directions, in the order of [`DIRECTIONS`].
pub(crate) fn direction_names(strings: &Strings) -> [&'static str; 7] {
    [
        strings.textdir_horizontal,
        strings.textdir_rotate90,
        strings.textdir_rotate270,
        strings.textdir_stacked,
        strings.textdir_stacked_rtl,
        strings.textdir_east_asian,
        strings.textdir_mongolian,
    ]
}

/// The place of a direction in [`DIRECTIONS`].
pub(crate) fn direction_index(direction: TextDirection) -> i32 {
    DIRECTIONS
        .iter()
        .position(|d| *d == direction)
        .map_or(-1, |i| i as i32)
}

/// Copy the texts of the Text Direction menu into the window (called with
/// the others when the language is chosen).
pub(crate) fn install_text(ui: &AppWindow, strings: &Strings) {
    let form = ui.global::<ContextForm>();
    form.set_td_menu(strings.textdir_menu.into());
    let names = direction_names(strings);
    form.set_td_0(names[0].into());
    form.set_td_1(names[1].into());
    form.set_td_2(names[2].into());
    form.set_td_3(names[3].into());
    form.set_td_4(names[4].into());
    form.set_td_5(names[5].into());
    form.set_td_6(names[6].into());
}

/// Tell the menu what the Text Direction items may do and which is chosen.
pub(crate) fn sync(ui: &AppWindow, tab: &SlidesTab) {
    let view = &tab.view;
    let idle = !view.is_composing();
    let form = ui.global::<ContextForm>();
    form.set_can_direction(idle && view.can_set_text_direction());
    let state = if idle {
        view.text_direction().map_or(-1, direction_index)
    } else {
        -1
    };
    form.set_td_state(state);
    let cell = if idle {
        view.cell_text_direction()
            .and_then(|d| CELL_DIRECTIONS.iter().position(|c| *c == d))
            .map_or(-1, |i| i as i32)
    } else {
        -1
    };
    form.set_cd_state(cell);
    sync_marks(ui);
}

/// Write the check marks again from what [`sync`] last said (a menu item
/// writes its own mark when it is clicked, whether or not its command did
/// anything).
pub(crate) fn sync_marks(ui: &AppWindow) {
    let form = ui.global::<ContextForm>();
    let state = form.get_td_state();
    form.set_mk_td_0(state == 0);
    form.set_mk_td_1(state == 1);
    form.set_mk_td_2(state == 2);
    form.set_mk_td_3(state == 3);
    form.set_mk_td_4(state == 4);
    form.set_mk_td_5(state == 5);
    form.set_mk_td_6(state == 6);
    let cell = form.get_cd_state();
    form.set_mk_cd_0(cell == 0);
    form.set_mk_cd_1(cell == 1);
    form.set_mk_cd_2(cell == 2);
}

/// The Slide menu's codes 600 to 649 (see the module documentation).
pub(crate) fn menu(ui: &AppWindow, shell: &mut Shell, code: i32) {
    let Some(tab) = shell.active_slides() else {
        return;
    };
    let view = &mut tab.view;
    let done = match code {
        600..=606 => view.set_text_direction(DIRECTIONS[(code - 600) as usize]),
        610..=612 => view.set_cell_text_direction(CELL_DIRECTIONS[(code - 610) as usize]),
        640 => view.begin_text(),
        _ => false,
    };
    if done {
        after_change(ui, shell);
    } else {
        super::writer_ui::sync_menu_marks(ui, true);
    }
}

// --- The context menu ---

/// The right button went down at a point of the document pane (logical
/// pixels): select what is there and open the menu.
pub(crate) fn requested(ui: &AppWindow, shell: &mut Shell, x: f32, y: f32) {
    if ui.get_dialog_kind() != 0 || slides_dialogs::any_open(ui, shell) {
        return;
    }
    let scale = f64::from(ui.window().scale_factor());
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if tab.view.is_presenting() {
        return;
    }
    // The pointer's own press was not a drag: nothing is still held.
    let Some(hit) = tab
        .view
        .context_press(f64::from(x) * scale, f64::from(y) * scale)
    else {
        return;
    };
    // What the menus and the status bar say follows the new selection.
    after_change(ui, shell);
    let strings = shell.language.strings();
    let ask = super::inline_ai_ui::strings_ask(shell);
    let Some(tab) = shell.active_slides() else {
        return;
    };
    let rows = entries(ui, strings, ask, &tab.view, hit);
    let form = ui.global::<ContextForm>();
    form.set_entries(ModelRc::new(VecModel::from(rows)));
    form.set_x(x);
    form.set_y(y);
    ui.invoke_show_context();
}

/// What a row does (the numbers `context-run` in `app.slint` answers).
const CUT: i32 = 1;
const COPY: i32 = 2;
const PASTE: i32 = 3;
/// The Slide menu's code of "Change Picture…" (see `slides_picture`).
const CHANGE_PICTURE: i32 = 563;
/// A row that calls `slide-command(n)`.
const fn slide(n: i32) -> i32 {
    1000 + n
}
/// A row that calls `format(n)`.
const fn format(n: i32) -> i32 {
    2000 + n
}

fn row(label: &str, action: i32, enabled: bool) -> ContextEntry {
    ContextEntry {
        label: label.into(),
        action,
        enabled,
        rule: false,
    }
}

fn rule() -> ContextEntry {
    ContextEntry {
        label: SharedString::new(),
        action: 0,
        enabled: false,
        rule: true,
    }
}

/// The rows of the menu for what was hit, each enabled from the property
/// that enables its twin in the menu bar.
fn entries(
    ui: &AppWindow,
    strings: &Strings,
    ask: &str,
    view: &SlideView,
    hit: ContextHit,
) -> Vec<ContextEntry> {
    let editable = ui.get_can_save();
    let on_slide = ui.get_viewer() == 2 && editable;
    // The notes of a file that was opened for reading only keep the slides
    // as they are.
    let slides_open = on_slide && ui.get_viewer_note().is_empty();
    let mut rows = Vec::new();
    match hit {
        ContextHit::Strip(_) => {
            rows.push(row(strings.menu_new_slide, slide(0), on_slide));
            rows.push(row(strings.menu_duplicate_slide, slide(1), slides_open));
            rows.push(row(strings.menu_delete_slide, slide(2), slides_open));
            rows.push(row(
                strings.menu_hide_slide,
                slide(22),
                ui.get_viewer() == 2 && ui.get_slide_can_hide(),
            ));
            rows.push(rule());
            rows.push(row(strings.menu_copy, COPY, editable));
            rows.push(row(strings.menu_paste, PASTE, editable));
        }
        ContextHit::Slide => {
            rows.push(row(strings.menu_paste, PASTE, editable));
            rows.push(rule());
            rows.push(row(strings.menu_new_slide, slide(0), on_slide));
        }
        ContextHit::Shape(_) => {
            let shape = ui.get_slide_shape();
            rows.push(row(strings.menu_cut, CUT, editable && shape));
            rows.push(row(strings.menu_copy, COPY, editable && shape));
            rows.push(row(strings.menu_paste, PASTE, editable));
            rows.push(rule());
            rows.push(row(strings.menu_duplicate_shape, slide(3), shape));
            rows.push(row(strings.menu_delete_shape, slide(4), shape));
            rows.push(rule());
            let order = ui.get_slide_can_order();
            rows.push(row(strings.menu_bring_front, slide(5), order));
            rows.push(row(strings.menu_send_back, slide(6), order));
            rows.push(row(strings.menu_bring_forward, slide(102), order));
            rows.push(row(strings.menu_send_backward, slide(103), order));
            rows.push(rule());
            rows.push(row(
                strings.menu_group,
                slide(100),
                ui.get_slide_can_group(),
            ));
            rows.push(row(
                strings.menu_ungroup,
                slide(101),
                ui.get_slide_can_ungroup(),
            ));
            rows.push(rule());
            rows.push(row(
                strings.ctx_edit_text,
                slide(640),
                !view.is_composing() && view.can_begin_text(),
            ));
            // A picture: the two commands of Format → Picture a person
            // reaches for most (their twins are enabled from the same
            // property).
            if ui.get_pic_can_edit() {
                rows.push(row(
                    strings.pic_crop,
                    slide(super::slides_picture::FIRST),
                    true,
                ));
                rows.push(row(strings.pic_change, slide(CHANGE_PICTURE), true));
            }
            // AI on the text of the slide: the assistant's panel opens with it.
            rows.push(row(ask, super::inline_ai_ui::ASK_ROW, ui.get_slide_text()));
            let link = ui.global::<DeckForm>().get_can_link();
            rows.push(row(strings.ctx_link, format(8), link));
            rows.push(row(strings.ctx_fill, format(300), ui.get_slide_can_fill()));
            rows.push(row(
                strings.ctx_outline,
                format(301),
                ui.get_slide_can_line(),
            ));
            if ui.get_slide_can_row() || ui.get_slide_can_column() || ui.get_slide_can_cells() {
                rows.push(rule());
                rows.push(row(
                    strings.table_row_above,
                    format(400),
                    ui.get_slide_can_row(),
                ));
                rows.push(row(
                    strings.table_row_below,
                    format(401),
                    ui.get_slide_can_row(),
                ));
                rows.push(row(
                    strings.table_column_left,
                    format(402),
                    ui.get_slide_can_column(),
                ));
                rows.push(row(
                    strings.table_column_right,
                    format(403),
                    ui.get_slide_can_column(),
                ));
                rows.push(row(
                    strings.table_delete_row,
                    format(404),
                    ui.get_slide_can_delete_rows(),
                ));
                rows.push(row(
                    strings.table_delete_column,
                    format(405),
                    ui.get_slide_can_delete_columns(),
                ));
                rows.push(row(
                    strings.table_merge,
                    format(406),
                    ui.get_slide_can_merge(),
                ));
                rows.push(row(
                    strings.table_unmerge,
                    format(407),
                    ui.get_slide_can_unmerge(),
                ));
            }
        }
    }
    rows
}

// --- Why a selection cannot be grouped ---

/// The words for why a selection cannot be made into a group.
pub(crate) fn group_reason(strings: &Strings, refusal: GroupRefusal) -> &'static str {
    match refusal {
        GroupRefusal::Placeholder => strings.ctx_group_placeholder,
        GroupRefusal::Layout => strings.ctx_group_layout,
        GroupRefusal::Apart => strings.ctx_group_apart,
        GroupRefusal::Unsupported => strings.ctx_group_unsupported,
    }
}

/// What the status bar says about the selection, with the reason added when
/// several objects are selected and Group is not possible.
pub(crate) fn with_group_hint(
    strings: &Strings,
    view: &SlideView,
    selected: Option<String>,
) -> Option<String> {
    if view.is_composing() {
        return selected;
    }
    let Some(refusal) = view.group_refusal() else {
        return selected;
    };
    let hint = i18n::fill(
        strings.ctx_group_cannot,
        "reason",
        group_reason(strings, refusal),
    );
    Some(match selected {
        Some(name) => format!("{name} · {hint}"),
        None => hint,
    })
}

// --- The pointing hand ---

/// The pointer moved over the slide show (logical pixels of the window it
/// is in): the hand when a click there would follow a link, else the show's
/// own look (no pointer at all). Both windows of a show with a presenter
/// view get the same.
pub(crate) fn show_hover(ui: &AppWindow, shell: &mut Shell, x: f32, y: f32) {
    let scale = super::slides_presenter::show_scale(ui, shell);
    let Some(tab) = shell.active_slides() else {
        return;
    };
    let hand = tab
        .view
        .show_link_hover(f64::from(x) * scale, f64::from(y) * scale);
    set_show_hand(ui, shell, hand);
}

/// Show or hide the hand in the windows of the show.
pub(crate) fn set_show_hand(ui: &AppWindow, shell: &Shell, hand: bool) {
    if ui.get_show_hand() != hand {
        ui.set_show_hand(hand);
    }
    shell.slide_show.presenter.set_hand(hand);
}
