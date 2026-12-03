//! Shapes in the window: the Format menu's Shape submenu (insert), Shape
//! Fill, Shape Outline and Add Text, and the names the status bar gives a
//! selected shape, line, group or chart.
//!
//! The work is the view's (`aster_surface::doc_view`, its `graphics.rs`). This
//! module asks it what the menu may offer, writes the current fill and
//! outline into the properties the check marks are bound to, and carries the
//! commands out. The picture commands (wrap, in front of or behind text,
//! delete, nudge, cut, copy, paste) need nothing here: the view takes shapes,
//! groups and charts as objects like pictures, and the window asks it
//! (`picture_layout`), not the kind of object.
//!
//! Format codes: 145 to 151 insert a shape (the order of [`KINDS`]), 152 no
//! fill, 153 to 168 a fill of the palette (`aster_shell::toolbar::PALETTE`), 169
//! no outline, 170 to 185 an outline colour of the palette, 186 to 194 an
//! outline width ([`WIDTHS`]), 195 to 200 a dash ([`DASHES`]), 201 add text.

use aster_shell::i18n::Strings;
use aster_shell::toolbar::PALETTE;
use aster_shell::writer_tab::DocTab;
use aster_writer::edit::{FillState, GraphicKind, LineStyle, ShapeKind};
use aster_writer::graphic::Dash;

use super::writer_ui::after_edit;
use super::{AppWindow, Shell};

/// The shapes the Shape submenu inserts, in the order of its items.
const KINDS: [ShapeKind; 7] = [
    ShapeKind::Rectangle,
    ShapeKind::RoundedRectangle,
    ShapeKind::Ellipse,
    ShapeKind::Triangle,
    ShapeKind::RightArrow,
    ShapeKind::Line,
    ShapeKind::Arrow,
];

/// The outline widths of the menu, points.
const WIDTHS: [f64; 9] = [0.25, 0.5, 0.75, 1.0, 1.5, 2.25, 3.0, 4.5, 6.0];

/// The dashes of the menu, in the order of its items.
const DASHES: [Dash; 6] = [
    Dash::Solid,
    Dash::Dot,
    Dash::Dash,
    Dash::DashDot,
    Dash::LongDash,
    Dash::LongDashDot,
];

/// What an outline that is switched on from none starts with: black, 0.75
/// points (Word's), solid.
const NEW_LINE: LineStyle = LineStyle {
    color: [0, 0, 0, 0xFF],
    width: 0.75,
    dash: Dash::Solid,
};

/// The position of a colour in the palette (1 for the first; 0 is "none"),
/// -1 for a colour it does not have.
fn palette_index(color: [u8; 4]) -> i32 {
    PALETTE
        .iter()
        .position(|c| c[..3] == color[..3])
        .map_or(-1, |i| i as i32 + 1)
}

/// The item of the dash menu a dash is shown as: the system dashes as their
/// plain kind; the one with two dots has no item.
fn dash_index(dash: Dash) -> i32 {
    let shown = match dash {
        Dash::SysDot => Dash::Dot,
        Dash::SysDash => Dash::Dash,
        Dash::SysDashDot => Dash::DashDot,
        other => other,
    };
    DASHES
        .iter()
        .position(|d| *d == shown)
        .map_or(-1, |i| i as i32)
}

fn width_index(width: f64) -> i32 {
    WIDTHS
        .iter()
        .position(|w| (w - width).abs() < 0.005)
        .map_or(-1, |i| i as i32)
}

/// Tell the menus what the shape items may do and which values are in
/// effect (a fill that is a gradient or picture, a colour or width the menu
/// does not list: no mark).
pub(crate) fn sync(ui: &AppWindow, tab: &DocTab) {
    let view = &tab.view;
    let composing = view.is_composing();
    ui.set_doc_can_shape(!composing && view.can_insert_shape());
    ui.set_doc_can_shape_text(!composing && view.can_add_shape_text());
    let fill = if composing { None } else { view.shape_fill() };
    let line = if composing { None } else { view.shape_line() };
    // Both are `None` together: the selection cannot be styled.
    ui.set_doc_shape_style(fill.is_some() && line.is_some());
    ui.set_doc_fill(match fill {
        Some(FillState::None) => 0,
        Some(FillState::Solid(color)) => palette_index(color),
        _ => -1,
    });
    let (lcolor, lwidth, ldash) = match line {
        Some(None) => (0, -1, -1),
        Some(Some(line)) => (
            palette_index(line.color),
            width_index(line.width),
            dash_index(line.dash),
        ),
        None => (-1, -1, -1),
    };
    ui.set_doc_lcolor(lcolor);
    ui.set_doc_lwidth(lwidth);
    ui.set_doc_ldash(ldash);
}

/// No Word document in front.
pub(crate) fn clear(ui: &AppWindow) {
    ui.set_doc_can_shape(false);
    ui.set_doc_can_shape_text(false);
    ui.set_doc_shape_style(false);
    ui.set_doc_fill(-1);
    ui.set_doc_lcolor(-1);
    ui.set_doc_lwidth(-1);
    ui.set_doc_ldash(-1);
}

/// What the status bar calls a selected graphic.
pub(crate) fn graphic_name(strings: &Strings, kind: GraphicKind) -> &'static str {
    match kind {
        GraphicKind::Shape => strings.menu_shape,
        GraphicKind::Line => strings.shape_line,
        GraphicKind::Group => strings.graphic_group,
        GraphicKind::Chart => strings.shape_chart,
    }
}

/// The Format menu's shape codes (see the module documentation). The view
/// refuses what does not apply where the selection is, and while an input
/// method composes; nothing then changes.
pub(crate) fn command(ui: &AppWindow, shell: &mut Shell, code: i32) {
    let Some(tab) = shell.active_doc() else {
        return;
    };
    let view = &mut tab.view;
    let done = match code {
        145..=151 => view.insert_shape(KINDS[(code - 145) as usize]),
        152 => view.set_shape_fill(None),
        153..=168 => view.set_shape_fill(Some(PALETTE[(code - 153) as usize])),
        169 => view.set_shape_line(None),
        170..=200 => {
            let now = view.shape_line().flatten().unwrap_or(NEW_LINE);
            let line = match code {
                170..=185 => LineStyle {
                    color: PALETTE[(code - 170) as usize],
                    ..now
                },
                186..=194 => LineStyle {
                    width: WIDTHS[(code - 186) as usize],
                    ..now
                },
                _ => LineStyle {
                    dash: DASHES[(code - 195) as usize],
                    ..now
                },
            };
            view.set_shape_line(Some(line))
        }
        201 => view.add_shape_text(),
        _ => false,
    };
    if done {
        after_edit(ui, shell);
    }
    ui.invoke_focus_document();
}

/// Write what the check marks of the shape menus must show into the
/// properties they are bound to (called with the other marks).
pub(crate) fn sync_marks(ui: &AppWindow) {
    let v = ui.get_doc_fill();
    ui.set_mark_fill_0(v == 0);
    ui.set_mark_fill_1(v == 1);
    ui.set_mark_fill_2(v == 2);
    ui.set_mark_fill_3(v == 3);
    ui.set_mark_fill_4(v == 4);
    ui.set_mark_fill_5(v == 5);
    ui.set_mark_fill_6(v == 6);
    ui.set_mark_fill_7(v == 7);
    ui.set_mark_fill_8(v == 8);
    ui.set_mark_fill_9(v == 9);
    ui.set_mark_fill_10(v == 10);
    ui.set_mark_fill_11(v == 11);
    ui.set_mark_fill_12(v == 12);
    ui.set_mark_fill_13(v == 13);
    ui.set_mark_fill_14(v == 14);
    ui.set_mark_fill_15(v == 15);
    ui.set_mark_fill_16(v == 16);
    let v = ui.get_doc_lcolor();
    ui.set_mark_lcolor_0(v == 0);
    ui.set_mark_lcolor_1(v == 1);
    ui.set_mark_lcolor_2(v == 2);
    ui.set_mark_lcolor_3(v == 3);
    ui.set_mark_lcolor_4(v == 4);
    ui.set_mark_lcolor_5(v == 5);
    ui.set_mark_lcolor_6(v == 6);
    ui.set_mark_lcolor_7(v == 7);
    ui.set_mark_lcolor_8(v == 8);
    ui.set_mark_lcolor_9(v == 9);
    ui.set_mark_lcolor_10(v == 10);
    ui.set_mark_lcolor_11(v == 11);
    ui.set_mark_lcolor_12(v == 12);
    ui.set_mark_lcolor_13(v == 13);
    ui.set_mark_lcolor_14(v == 14);
    ui.set_mark_lcolor_15(v == 15);
    ui.set_mark_lcolor_16(v == 16);
    let v = ui.get_doc_lwidth();
    ui.set_mark_lwidth_0(v == 0);
    ui.set_mark_lwidth_1(v == 1);
    ui.set_mark_lwidth_2(v == 2);
    ui.set_mark_lwidth_3(v == 3);
    ui.set_mark_lwidth_4(v == 4);
    ui.set_mark_lwidth_5(v == 5);
    ui.set_mark_lwidth_6(v == 6);
    ui.set_mark_lwidth_7(v == 7);
    ui.set_mark_lwidth_8(v == 8);
    let v = ui.get_doc_ldash();
    ui.set_mark_ldash_0(v == 0);
    ui.set_mark_ldash_1(v == 1);
    ui.set_mark_ldash_2(v == 2);
    ui.set_mark_ldash_3(v == 3);
    ui.set_mark_ldash_4(v == 4);
    ui.set_mark_ldash_5(v == 5);
}
