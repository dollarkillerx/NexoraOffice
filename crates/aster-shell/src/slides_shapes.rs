//! Shapes in a presentation, in the window: the Shape submenu (insert), Shape
//! Fill, Shape Outline and the arrowheads of the Format menu, the Arrange
//! submenu (rotate, flip, align, distribute), the layouts and Hide Slide of
//! the Slide menu, and the names the status bar gives a selection.
//!
//! The work is the view's (`aster_surface::slide_view`). This module asks it
//! what the menus may offer, writes the state into the properties the check
//! marks and enabled states are bound to, and carries the commands out.
//!
//! The Shape, Shape Fill and Shape Outline menus are the Word document's
//! (`writer_shapes`): they are shown for both, read the same `doc-*`
//! properties and send the same format codes (145 to 201), which
//! [`format`] answers for a presentation. Codes only a presentation has:
//! 300 and 301 open the colour dialog for the fill and the outline colour,
//! 310 to 315 and 320 to 325 set the arrowhead at the start and the end of a
//! line (none, open, triangle, stealth, oval, diamond).
//!
//! The Slide menu's numbers (`slide-command`): 10 and 11 rotate right and
//! left, 12 and 13 flip horizontally and vertically, 14 to 19 align (left,
//! centre, right, top, middle, bottom), 20 and 21 distribute horizontally
//! and vertically, 22 hide or show the slide, 23 select all shapes, 30 to 45
//! a layout of the list. 100 to 149 are answered first by the modules of the
//! shape batch: `slides_arrange` (100 to 103: group, ungroup, forward,
//! backward), `slides_fill` (110 to 135: gradient, transparency, arrowhead
//! sizes) and `slides_insert` (140: adjust shape). The shape gallery has its
//! own callback, `slide-gallery(family, index)`.
//!
//! Nothing here acts while an input method composes: the items are disabled
//! and [`format`] and [`arrange`] return.

use aster_shell::i18n::Strings;
use aster_shell::office::SlidesTab;
use aster_shell::toolbar::PALETTE;
use aster_slides::{Arrow, ArrowKind, ArrowSize, Dash, Role};
use aster_surface::slide_view::{AlignEdge, FillState, LineStyle, NewShape, Selection, SlideView};
use slint::{ModelRc, SharedString, VecModel};

use super::colour_dialog::{self, ColourFor};
use super::slides_ui::after_change;
use super::{AppWindow, Shell, i18n};

/// The shapes the Shape submenu and the toolbar list insert, in the order of
/// their items.
pub(crate) const KINDS: [NewShape; 7] = [
    NewShape::Rect,
    NewShape::RoundRect,
    NewShape::Ellipse,
    NewShape::Triangle,
    NewShape::RightArrow,
    NewShape::Line,
    NewShape::Arrow,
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

/// The arrowheads of the menu after "none", in the order of its items.
const HEADS: [ArrowKind; 5] = [
    ArrowKind::Arrow,
    ArrowKind::Triangle,
    ArrowKind::Stealth,
    ArrowKind::Oval,
    ArrowKind::Diamond,
];

/// The most layouts the Layout submenu lists.
pub(crate) const MOST_LAYOUTS: usize = 16;

/// What an outline that is switched on from none starts with: black, 0.75
/// points (as in Writer), solid.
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

/// The item of the dash menu a dash is shown as; the system dashes as their
/// plain kind, the one with two dots has no item.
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

/// The item of an arrowhead menu an end is shown as (0 none).
fn head_index(end: Option<Arrow>) -> i32 {
    match end {
        None => 0,
        Some(arrow) => HEADS
            .iter()
            .position(|k| *k == arrow.kind)
            .map_or(-1, |i| i as i32 + 1),
    }
}

/// Tell the menus what the shape items may do and which values are in
/// effect: the `doc-*` properties of the Word menus (a gradient or picture
/// fill, a colour or width the menu does not list, a selection whose shapes
/// differ: no mark), the presentation's own flags, the layouts and whether
/// the slide is hidden.
pub(crate) fn sync(ui: &AppWindow, tab: &SlidesTab) {
    let view = &tab.view;
    let idle = !view.is_composing();
    ui.set_doc_can_shape(idle && view.count() > 0);
    ui.set_slide_can_fill(idle && view.can_set_fill());
    ui.set_slide_can_line(idle && view.can_set_line());
    ui.set_doc_shape_style(idle && view.can_set_fill() && view.can_set_line());
    let fill = if idle { view.shape_fill() } else { None };
    ui.set_doc_fill(match fill {
        Some(FillState::None) => 0,
        Some(FillState::Solid(color)) => palette_index(color),
        _ => -1,
    });
    // Only what every selected shape has: shapes that differ show no mark.
    let line = if idle { view.shape_line_shared() } else { None };
    let (color, width, dash) = match line {
        Some(None) => (0, -1, -1),
        Some(Some(line)) => (
            palette_index(line.color),
            width_index(line.width),
            dash_index(line.dash),
        ),
        None => (-1, -1, -1),
    };
    ui.set_doc_lcolor(color);
    ui.set_doc_lwidth(width);
    ui.set_doc_ldash(dash);
    let (head, tail) = if idle {
        view.line_ends_shared()
    } else {
        (None, None)
    };
    ui.set_slide_can_ends(idle && view.can_set_line_ends());
    ui.set_slide_head(head.map_or(-1, head_index));
    ui.set_slide_tail(tail.map_or(-1, head_index));
    ui.set_slide_can_rotate(idle && view.can_rotate());
    ui.set_slide_can_align(idle && view.can_align());
    ui.set_slide_can_distribute(idle && view.can_distribute());
    ui.set_slide_can_hide(idle && view.can_hide());
    ui.set_slide_hidden(view.is_hidden());
    let layouts: Vec<String> = view
        .presentation()
        .layouts
        .iter()
        .take(MOST_LAYOUTS)
        .map(|layout| layout.name.clone())
        .collect();
    ui.set_slide_can_layout(idle && view.count() > 0 && !layouts.is_empty());
    set_layouts(ui, layouts);
    ui.set_slide_layout(
        view.current_layout()
            .filter(|l| *l < MOST_LAYOUTS)
            .and_then(|l| i32::try_from(l).ok())
            .unwrap_or(-1),
    );
    super::slides_arrange::sync(ui, view);
    super::slides_fill::sync(ui, view);
    super::slides_insert::sync(ui, view);
}

/// The layout names of the submenu, set only when they differ (a new list
/// builds the menu anew).
fn set_layouts(ui: &AppWindow, layouts: Vec<String>) {
    use slint::Model;
    let shown = ui.get_slide_layouts();
    let same = shown.row_count() == layouts.len()
        && layouts
            .iter()
            .enumerate()
            .all(|(i, name)| shown.row_data(i).is_some_and(|s| s.as_str() == name));
    if !same {
        let names: Vec<SharedString> = layouts.into_iter().map(SharedString::from).collect();
        ui.set_slide_layouts(ModelRc::new(VecModel::from(names)));
    }
}

/// Write what the check marks of the shape and slide menus must show into the
/// properties they are bound to (called with the other marks). The marks of
/// the fill and outline items are Writer's (`writer_shapes::sync_marks`).
pub(crate) fn sync_marks(ui: &AppWindow) {
    let head = ui.get_slide_head();
    ui.set_mark_head_0(head == 0);
    ui.set_mark_head_1(head == 1);
    ui.set_mark_head_2(head == 2);
    ui.set_mark_head_3(head == 3);
    ui.set_mark_head_4(head == 4);
    ui.set_mark_head_5(head == 5);
    let tail = ui.get_slide_tail();
    ui.set_mark_tail_0(tail == 0);
    ui.set_mark_tail_1(tail == 1);
    ui.set_mark_tail_2(tail == 2);
    ui.set_mark_tail_3(tail == 3);
    ui.set_mark_tail_4(tail == 4);
    ui.set_mark_tail_5(tail == 5);
    ui.set_mark_slide_hidden(ui.get_viewer() == 2 && ui.get_slide_hidden());
    let layout = if ui.get_viewer() == 2 {
        ui.get_slide_layout()
    } else {
        -1
    };
    ui.set_mark_layout_0(layout == 0);
    ui.set_mark_layout_1(layout == 1);
    ui.set_mark_layout_2(layout == 2);
    ui.set_mark_layout_3(layout == 3);
    ui.set_mark_layout_4(layout == 4);
    ui.set_mark_layout_5(layout == 5);
    ui.set_mark_layout_6(layout == 6);
    ui.set_mark_layout_7(layout == 7);
    ui.set_mark_layout_8(layout == 8);
    ui.set_mark_layout_9(layout == 9);
    ui.set_mark_layout_10(layout == 10);
    ui.set_mark_layout_11(layout == 11);
    ui.set_mark_layout_12(layout == 12);
    ui.set_mark_layout_13(layout == 13);
    ui.set_mark_layout_14(layout == 14);
    ui.set_mark_layout_15(layout == 15);
    super::slides_fill::sync_marks(ui);
    super::slides_picture::sync_marks(ui);
}

/// Set the fill of the selected shapes (`None`: no fill). For the colour
/// dialog and the menu.
pub(crate) fn set_fill(shell: &mut Shell, fill: Option<[u8; 4]>) -> bool {
    let Some(tab) = shell.active_slides() else {
        return false;
    };
    !tab.view.is_composing() && tab.view.set_shape_fill(fill)
}

/// Give the selected shapes' outline this colour, keeping its width and dash
/// (or starting one of the default width where there is none).
pub(crate) fn set_outline_color(shell: &mut Shell, color: [u8; 4]) -> bool {
    let Some(tab) = shell.active_slides() else {
        return false;
    };
    set_outline(&mut tab.view, |now| LineStyle { color, ..now })
}

fn set_outline(view: &mut SlideView, change: impl FnOnce(LineStyle) -> LineStyle) -> bool {
    if view.is_composing() {
        return false;
    }
    let now = view.shape_line().flatten().unwrap_or(NEW_LINE);
    view.set_shape_line(Some(change(now)))
}

/// The colour in effect for the fill, as the colour dialog opens with it.
fn current_fill(view: &SlideView) -> Option<[u8; 4]> {
    match view.shape_fill() {
        Some(FillState::Solid(color)) => Some(color),
        _ => None,
    }
}

fn current_outline(view: &SlideView) -> Option<[u8; 4]> {
    view.shape_line().flatten().map(|line| line.color)
}

/// The Format menu's codes for a presentation (see the module
/// documentation). The view refuses what does not apply where the selection
/// is; nothing then changes.
pub(crate) fn format(ui: &AppWindow, shell: &mut Shell, code: i32) {
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if tab.view.is_composing() {
        return;
    }
    let view = &mut tab.view;
    let done = match code {
        145..=151 => view.insert_shape(KINDS[(code - 145) as usize]),
        152 => view.set_shape_fill(None),
        153..=168 => view.set_shape_fill(Some(PALETTE[(code - 153) as usize])),
        169 => view.set_shape_line(None),
        170..=185 => set_outline(view, |now| LineStyle {
            color: PALETTE[(code - 170) as usize],
            ..now
        }),
        186..=194 => set_outline(view, |now| LineStyle {
            width: WIDTHS[(code - 186) as usize],
            ..now
        }),
        195..=200 => set_outline(view, |now| LineStyle {
            dash: DASHES[(code - 195) as usize],
            ..now
        }),
        300 if view.can_set_fill() => {
            let current = current_fill(view);
            colour_dialog::open(ui, shell, ColourFor::SlideFill, current);
            return;
        }
        301 if view.can_set_line() => {
            let current = current_outline(view);
            colour_dialog::open(ui, shell, ColourFor::SlideOutline, current);
            return;
        }
        310..=315 | 320..=325 => set_arrowhead(view, code >= 320, (code % 10) as usize),
        // The Table dialog and the table items.
        10 | 400..=410 => {
            super::slides_table::format(ui, shell, code);
            return;
        }
        // The text: line spacing, anchor, typeface, text colour.
        330..=379 => {
            super::slides_text::format(ui, shell, code);
            return;
        }
        // The character formats, copy formatting, More Fonts (201 to 249,
        // 253), bullets, indents and the text box (250 to 252), the lines,
        // margins, options and styles of table cells (260 to 299).
        201..=249 | 253 => {
            super::slides_chars::format(ui, shell, code);
            return;
        }
        250..=252 => {
            super::slides_para::format(ui, shell, code);
            return;
        }
        260..=299 => {
            super::slides_cells::format(ui, shell, code);
            return;
        }
        _ => false,
    };
    if done {
        after_change(ui, shell);
    }
    ui.invoke_focus_document();
}

/// Put arrowhead `kind` (0 none, then [`HEADS`]) at the end of the selected
/// lines: the start, or with `tail` the end. The other end and the size of an
/// arrowhead that is kept stay as they are.
fn set_arrowhead(view: &mut SlideView, tail: bool, kind: usize) -> bool {
    let Some((head_now, tail_now)) = view.line_ends() else {
        return false;
    };
    let old = if tail { tail_now } else { head_now };
    let new = match kind {
        0 => None,
        k => HEADS.get(k - 1).map(|kind| Arrow {
            kind: *kind,
            width: old.map_or(ArrowSize::Medium, |a| a.width),
            length: old.map_or(ArrowSize::Medium, |a| a.length),
        }),
    };
    if kind != 0 && new.is_none() {
        return false;
    }
    if tail {
        view.set_line_ends(head_now, new)
    } else {
        view.set_line_ends(new, tail_now)
    }
}

/// The Slide menu's arrange, hide, select-all and layout items (see the
/// module documentation). Returns whether the item was one of these.
pub(crate) fn arrange(ui: &AppWindow, shell: &mut Shell, item: i32) -> bool {
    // 100 to 149: groups and order, fills and arrowhead sizes, adjust values
    // (the codes of `slides_arrange`, `slides_fill` and `slides_insert`).
    if super::slides_arrange::command(ui, shell, item)
        || super::slides_fill::command(ui, shell, item)
        || super::slides_insert::command(ui, shell, item)
        || super::slides_shadow::command(ui, shell, item)
        || super::slides_guides::command(ui, shell, item)
    {
        return true;
    }
    if !matches!(item, 10..=23 | 30..=45) {
        return false;
    }
    let Some(tab) = shell.active_slides() else {
        return true;
    };
    let view = &mut tab.view;
    if view.is_composing() {
        return true;
    }
    let done = match item {
        10 => view.rotate_by(90.0),
        11 => view.rotate_by(-90.0),
        12 => view.flip(true),
        13 => view.flip(false),
        14 => view.align(AlignEdge::Left),
        15 => view.align(AlignEdge::Center),
        16 => view.align(AlignEdge::Right),
        17 => view.align(AlignEdge::Top),
        18 => view.align(AlignEdge::Middle),
        19 => view.align(AlignEdge::Bottom),
        20 => view.distribute(true),
        21 => view.distribute(false),
        22 => view.toggle_hidden(),
        23 => view.select_all(),
        layout => view.set_layout((layout - 30) as usize),
    };
    if done {
        after_change(ui, shell);
    } else {
        // A command that changed nothing still leaves the marks right.
        super::writer_ui::sync_menu_marks(ui, true);
    }
    true
}

/// Tab and Shift+Tab: select the next or previous shape of the slide when
/// one shape is selected (the shapes of the layout and master are not
/// selectable). Returns whether the selection moved.
pub(crate) fn cycle(view: &mut SlideView, backwards: bool) -> bool {
    // A group counts as one shape (see `SlideView::cycle_selection`).
    view.cycle_selection(backwards)
}

/// What the status bar calls what is selected: a shape, line, picture, table
/// or chart; "N shapes selected" for several; nothing for no selection or
/// text being typed.
pub(crate) fn selection_name(strings: &Strings, view: &SlideView) -> Option<String> {
    // A group, or several objects of which one is a group.
    if let Some(name) = super::slides_arrange::objects_name(strings, view) {
        return Some(name);
    }
    match view.selection() {
        Selection::Shape(index) => {
            let shape = view
                .presentation()
                .slides
                .get(view.current())?
                .shapes
                .get(*index)?;
            let name = match shape.role {
                Role::Picture => strings.shape_picture,
                Role::Table => strings.shape_table,
                Role::Chart => strings.shape_chart,
                Role::Graphic => strings.shape_graphic,
                // An elbow or curved connector is not a "line" to the user.
                _ if matches!(
                    shape.geometry.preset_name(),
                    Some(name) if name.starts_with("bentConnector")
                        || name.starts_with("curvedConnector")
                ) =>
                {
                    strings.shape_connector
                }
                _ if shape.geometry.is_line() => strings.shape_line,
                _ => strings.menu_shape,
            };
            Some(name.to_owned())
        }
        Selection::Shapes(shapes) | Selection::Objects { shapes, .. } => Some(i18n::fill(
            strings.slide_shapes_selected,
            "count",
            &shapes.len().to_string(),
        )),
        // The caret in a cell, a range of cells: the table's words.
        Selection::Text { .. } | Selection::Cells { .. } => {
            super::slides_table::selection_name(strings, view)
        }
        Selection::None => None,
    }
}
