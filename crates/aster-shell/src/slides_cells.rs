//! The cells of a table of a presentation in the window: the lines around
//! cells (Format → Table → Borders and Border Style…), the margins of
//! cells, the direction of their text, the table options and the table
//! style, and cells on the clipboard.
//!
//! The work is the view's (`SlideView::set_cell_borders`, `set_cell_margins`,
//! `set_cell_text_direction`, `set_table_option`, `set_table_style`,
//! `copy_cells`, `paste_cells`, `paste_cells_text`). The Borders submenu
//! applies the "border look" (colour, width and dash) that Border Style…
//! sets and the window keeps (it starts as a black, solid, one point line).
//!
//! The Format menu's codes (`format` in `app.slint`): 260 all borders, 261
//! outside, 262 inside, 263 top, 264 bottom, 265 left, 266 right, 267 inside
//! horizontal, 268 inside vertical, 269 diagonal down, 270 diagonal up, 271 no
//! border (every line, diagonals too); 272 Border Style…; 273 Cell Margins…;
//! 274 to 277 the direction of the text (horizontal, rotated 90 degrees,
//! rotated 270 degrees, stacked; the three more, stacked right to left, East
//! Asian vertical and Mongolian, are codes 610 to 612 of the Slide menu's
//! channel, `slides_context`); 278 to 283 the table options (header row,
//! total row, banded rows, first column, last column, banded columns); 290 to
//! 299 the table styles the file offers (the Table Style submenu is hidden
//! when there is only one).
//!
//! The view draws the text of a cell in its direction (turned, stacked,
//! vertical) and the row grows to the longest line.
//!
//! Cells on the clipboard are `slides_clip`'s (the value kept next to the
//! clip of shapes); this module says why a paste was refused.
//!
//! Nothing here acts while an input method composes: the items are disabled
//! and the commands return.

use std::cell::RefCell;

use aster_shell::dialog_forms::{hex_text, parse_hex};
use aster_shell::office::{SlideNotice, SlidesTab};
use aster_slides::table_cells::CellsPasteError;
use aster_slides::{CellDirection, Dash, Edges, Outline, TableOption};
use aster_surface::slide_view::SlideView;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::slides_form::{self, Form, Open, Row, cm_text, typed_length};
use super::slides_ui::after_change;
use super::{AppWindow, Shell, SlideMenu};

/// The most table styles the Table Style submenu lists.
pub(crate) const MOST_STYLES: usize = 10;

/// EMU in a point.
const EMU_PER_POINT: f64 = 12_700.0;

/// The thinnest and the widest line the dialog takes, points.
const MIN_WIDTH: f32 = 0.25;
const MAX_WIDTH: f32 = 20.0;

/// The most a margin of a cell is, centimetres (two inches).
const MAX_MARGIN_CM: f32 = 5.08;

/// What a cell's margins are without one given: PowerPoint's 0.1 inch at the
/// sides and 0.05 inch above and below.
const DEFAULT_SIDES: i64 = 91_440;
const DEFAULT_ENDS: i64 = 45_720;

/// The dashes of the dialog, in the order of its choices.
const DASHES: [Dash; 5] = [
    Dash::Solid,
    Dash::Dot,
    Dash::Dash,
    Dash::DashDot,
    Dash::LongDash,
];

/// The edges of the Borders submenu (codes 260 to 271).
const EDGES: [Edges; 12] = [
    Edges::ALL,
    Edges::OUTSIDE,
    Edges::INSIDE,
    Edges::TOP,
    Edges::BOTTOM,
    Edges::LEFT,
    Edges::RIGHT,
    Edges::INSIDE_H,
    Edges::INSIDE_V,
    Edges::DIAGONAL_DOWN,
    Edges::DIAGONAL_UP,
    Edges::EVERY,
];

const DIRECTIONS: [CellDirection; 4] = [
    CellDirection::Horizontal,
    CellDirection::Rotate90,
    CellDirection::Rotate270,
    CellDirection::Stacked,
];

thread_local! {
    /// The line the Borders submenu draws.
    static LOOK: RefCell<Outline> = const { RefCell::new(Outline::new([0, 0, 0, 0xFF], 12_700)) };
}

/// The border look the Borders submenu applies.
pub(crate) fn border_look() -> Outline {
    LOOK.with(|look| *look.borrow())
}

/// Tell the menu what the items of this module may do and write the check
/// marks.
pub(crate) fn sync(ui: &AppWindow, tab: &SlidesTab) {
    let view = &tab.view;
    let idle = !view.is_composing();
    let menu = ui.global::<SlideMenu>();
    menu.set_can_borders(idle && view.can_set_cell_borders());
    menu.set_can_margins(idle && view.can_set_cell_margins());
    menu.set_can_direction(idle && view.can_set_cell_text_direction());
    menu.set_can_options(idle && view.can_set_table_option());
    let direction = if idle {
        view.cell_text_direction()
    } else {
        None
    };
    menu.set_mk_dir_0(direction == Some(DIRECTIONS[0]));
    menu.set_mk_dir_1(direction == Some(DIRECTIONS[1]));
    menu.set_mk_dir_2(direction == Some(DIRECTIONS[2]));
    menu.set_mk_dir_3(direction == Some(DIRECTIONS[3]));
    let option = |o: TableOption| idle && view.table_option(o) == Some(true);
    menu.set_mk_opt_0(option(TableOption::HeaderRow));
    menu.set_mk_opt_1(option(TableOption::TotalRow));
    menu.set_mk_opt_2(option(TableOption::BandedRows));
    menu.set_mk_opt_3(option(TableOption::FirstColumn));
    menu.set_mk_opt_4(option(TableOption::LastColumn));
    menu.set_mk_opt_5(option(TableOption::BandedColumns));
    // The styles of the file, when it has more than one.
    let choices = if idle {
        view.table_styles()
    } else {
        Vec::new()
    };
    let current = view.table_style_id();
    let styles: Vec<SharedString> = if choices.len() > 1 {
        choices
            .iter()
            .take(MOST_STYLES)
            .map(|c| SharedString::from(c.name.as_str()))
            .collect()
    } else {
        Vec::new()
    };
    let is = |i: usize| {
        choices.len() > 1
            && choices
                .get(i)
                .is_some_and(|c| current.as_deref() == Some(c.id.as_str()))
    };
    menu.set_mk_style_0(is(0));
    menu.set_mk_style_1(is(1));
    menu.set_mk_style_2(is(2));
    menu.set_mk_style_3(is(3));
    menu.set_mk_style_4(is(4));
    menu.set_mk_style_5(is(5));
    menu.set_mk_style_6(is(6));
    menu.set_mk_style_7(is(7));
    menu.set_mk_style_8(is(8));
    menu.set_mk_style_9(is(9));
    let same = {
        use slint::Model;
        let shown = menu.get_styles();
        shown.row_count() == styles.len()
            && styles
                .iter()
                .enumerate()
                .all(|(i, s)| shown.row_data(i).as_ref() == Some(s))
    };
    if !same {
        menu.set_styles(ModelRc::new(VecModel::from(styles)));
    }
}

/// The Format menu's codes (see the module documentation).
pub(crate) fn format(ui: &AppWindow, shell: &mut Shell, code: i32) {
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if tab.view.is_composing() {
        return;
    }
    let view = &mut tab.view;
    let done = match code {
        260..=271 => {
            let edges = EDGES[(code - 260) as usize];
            if edges == Edges::EVERY {
                view.set_cell_borders(Edges::EVERY, None)
            } else {
                view.set_cell_borders(edges, Some(border_look()))
            }
        }
        272 => {
            open_border_style(ui, shell);
            return;
        }
        273 => {
            open_margins(ui, shell);
            return;
        }
        274..=277 => view.set_cell_text_direction(DIRECTIONS[(code - 274) as usize]),
        278..=283 => {
            let option = TableOption::ALL[(code - 278) as usize];
            let on = view.table_option(option) == Some(true);
            view.set_table_option(option, !on)
        }
        290..=299 => {
            let id = view
                .table_styles()
                .into_iter()
                .nth((code - 290) as usize)
                .map(|choice| choice.id);
            match id {
                Some(id) => view.set_table_style(&id),
                None => false,
            }
        }
        _ => false,
    };
    if done {
        after_change(ui, shell);
    } else if let Some(tab) = shell.active_slides() {
        // A command that changed nothing leaves the menu's own mark wrong.
        sync(ui, tab);
    }
    ui.invoke_focus_document();
}

// --- Border Style ---

fn unit_pt(shell: &Shell) -> String {
    format!(" ({})", shell.language.strings().unit_word)
}

fn open_border_style(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let unit = unit_pt(shell);
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if tab.view.is_composing() || !tab.view.can_set_cell_borders() {
        return;
    }
    let look = border_look();
    let dash = DASHES.iter().position(|d| *d == look.dash).unwrap_or(0) as i32;
    let apply = vec![
        strings.sx_bs_only.to_owned(),
        strings.border_all.to_owned(),
        strings.border_outside.to_owned(),
        strings.border_inside.to_owned(),
        strings.sx_border_top.to_owned(),
        strings.sx_border_bottom.to_owned(),
        strings.sx_border_left.to_owned(),
        strings.sx_border_right.to_owned(),
        strings.sx_border_inside_h.to_owned(),
        strings.sx_border_inside_v.to_owned(),
        strings.sx_border_diag_down.to_owned(),
        strings.sx_border_diag_up.to_owned(),
    ];
    let can = tab.view.can_set_cell_borders();
    let rows = vec![
        Row::field(strings.sx_bs_colour, hex_text(look.color)),
        Row::field(
            format!("{}{}", strings.bs_width, unit),
            aster_shell::page_form::points_text((look.width as f64 / EMU_PER_POINT) as f32),
        ),
        Row::chips(
            strings.sx_bs_dash,
            vec![
                strings.dash_solid.to_owned(),
                strings.dash_dot.to_owned(),
                strings.dash_dash.to_owned(),
                strings.dash_dash_dot.to_owned(),
                strings.dash_long.to_owned(),
            ],
            dash,
        ),
        Row::list(strings.sx_bs_apply, apply, if can { 1 } else { 0 }),
    ];
    let open = Open::new(id, Form::BorderStyle, rows);
    slides_form::show(ui, shell, strings.sx_bs_title, open);
}

pub(crate) fn apply_border_style(shell: &mut Shell, open: &Open) -> Result<bool, String> {
    let strings = shell.language.strings();
    let color = parse_hex(&open.rows[0].text).ok_or_else(|| strings.sx_err_colour.to_owned())?;
    let label = strings.bs_width;
    let points = aster_shell::page_form::parse_points(&open.rows[1].text)
        .ok_or_else(|| slides_form::number_error(strings, label))?;
    if !(MIN_WIDTH..=MAX_WIDTH).contains(&points) {
        return Err(slides_form::range_error(
            strings,
            label,
            MIN_WIDTH,
            MAX_WIDTH,
            strings.unit_word,
        ));
    }
    let dash = DASHES
        .get(usize::try_from(open.rows[2].selected).unwrap_or(0))
        .copied()
        .unwrap_or_default();
    let look = Outline {
        dash,
        ..Outline::new(color, (f64::from(points) * EMU_PER_POINT).round() as i64)
    };
    LOOK.with(|kept| *kept.borrow_mut() = look);
    let target = open.rows[3].selected;
    if target < 1 {
        return Ok(false);
    }
    let Some(edges) = EDGES.get((target - 1) as usize).copied() else {
        return Ok(false);
    };
    let Some(tab) = shell.active_slides() else {
        return Ok(false);
    };
    Ok(tab.view.set_cell_borders(edges, Some(look)))
}

// --- Cell margins ---

fn open_margins(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if tab.view.is_composing() {
        return;
    }
    let Some(margins) = tab.view.cell_margins() else {
        return;
    };
    let show = |emu: Option<i64>| emu.map(cm_text).unwrap_or_default();
    let unit = format!(" ({})", strings.page_unit);
    let rows = vec![
        Row::field(
            format!("{}{unit}", strings.page_margin_left),
            show(margins.left),
        ),
        Row::field(
            format!("{}{unit}", strings.page_margin_right),
            show(margins.right),
        ),
        Row::field(
            format!("{}{unit}", strings.page_margin_top),
            show(margins.top),
        ),
        Row::field(
            format!("{}{unit}", strings.page_margin_bottom),
            show(margins.bottom),
        ),
        Row::check(strings.sx_cm_default, 0),
    ];
    let mut open = Open::new(id, Form::Margins, rows);
    open.nums = vec![margins.left, margins.right, margins.top, margins.bottom];
    slides_form::show(ui, shell, strings.sx_cm_title, open);
}

pub(crate) fn apply_margins(shell: &mut Shell, open: &Open) -> Result<bool, String> {
    let strings = shell.language.strings();
    let Some(tab) = shell.active_slides() else {
        return Ok(false);
    };
    if open.rows[4].state == 1 {
        return Ok(tab.view.set_cell_margins(
            Some(DEFAULT_SIDES),
            Some(DEFAULT_SIDES),
            Some(DEFAULT_ENDS),
            Some(DEFAULT_ENDS),
        ));
    }
    let labels = [
        strings.page_margin_left,
        strings.page_margin_right,
        strings.page_margin_top,
        strings.page_margin_bottom,
    ];
    let mut sides = [None; 4];
    for (i, side) in sides.iter_mut().enumerate() {
        if open.changed(i) {
            // A field emptied where the cells differ stays as it was.
            if open.rows[i].text.trim().is_empty() && open.nums.get(i).copied().flatten().is_none()
            {
                continue;
            }
            *side = Some(typed_length(
                strings,
                open,
                i,
                labels[i],
                (0.0, MAX_MARGIN_CM),
            )?);
        }
    }
    let Some(tab) = shell.active_slides() else {
        return Ok(false);
    };
    Ok(tab
        .view
        .set_cell_margins(sides[0], sides[1], sides[2], sides[3]))
}

// --- Cells on the clipboard ---

/// Say in the status bar why cells were not pasted.
pub(crate) fn pasted(shell: &mut Shell, error: CellsPasteError) {
    if let Some(tab) = shell.active_slides() {
        tab.notice = match error {
            CellsPasteError::CutsMergedCells => Some(SlideNotice::CellsCutMerged),
            CellsPasteError::TooLarge => Some(SlideNotice::CellsTooLarge),
            CellsPasteError::Empty => Some(SlideNotice::CellsNothing),
        };
    }
}

/// What the status bar says of a refused cell paste.
pub(crate) fn notice_text(
    strings: &aster_shell::i18n::Strings,
    notice: SlideNotice,
) -> Option<String> {
    match notice {
        SlideNotice::CellsCutMerged => Some(strings.sx_cells_cuts.to_owned()),
        SlideNotice::CellsTooLarge => Some(aster_shell::i18n::fill(
            strings.sx_cells_large,
            "max",
            &aster_slides::table::MAX_TABLE_SIDE.to_string(),
        )),
        SlideNotice::CellsNothing => Some(strings.sx_cells_none.to_owned()),
        _ => None,
    }
}

/// Whether text pasted here goes into the cells of a table, as the view
/// decides it: the selection is in a table and the text has tabs, or several
/// lines with the cells or the table selected (rather than a caret).
pub(crate) fn text_is_for_cells(view: &SlideView, text: &str) -> bool {
    use aster_surface::slide_view::Selection;
    let (in_table, caret) = match view.selection() {
        Selection::Cells { .. } => (true, false),
        Selection::Text { cell: Some(_), .. } => (true, true),
        Selection::Shape(shape) => (
            view.presentation()
                .slides
                .get(view.current())
                .and_then(|slide| slide.shapes.get(*shape))
                .is_some_and(|shape| shape.table.is_some()),
            false,
        ),
        _ => (false, false),
    };
    if !in_table {
        return false;
    }
    let tabs = text.contains('\t');
    let lines = text.lines().filter(|line| !line.is_empty()).count();
    tabs || (!caret && lines > 1)
}
