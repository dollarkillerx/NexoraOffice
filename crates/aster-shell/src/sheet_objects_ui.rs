//! Pictures and charts of a workbook in the window: the Insert and Chart
//! menus, the right-click menu, the pointer and the keys on an object, the
//! clipboard, the questions (a range, a title) and the status bar.
//!
//! The work is in `aster_shell::sheet_objects` (one undo step each, refusals
//! as values); this module turns what the window reports into those calls
//! and puts the answer on screen. The menus call [`act`] with a code:
//!
//! * 1 Insert → Picture…, 10 to 17 Insert → Chart (the eight kinds in the
//!   order of `ChartKind::ALL`);
//! * 20 to 27 Change Chart Type, 30 Switch Row/Column, 31 Select Data…,
//!   32 add or remove the chart title, 33 edit it, 34 to 38 the legend
//!   (none, right, top, bottom, left), 39 data labels, 40 and 41 the titles
//!   of the horizontal and vertical axis, 50 to 57 the colour presets;
//! * 60 Delete.
//!
//! The right-click menu is the one Slint draws (`ContextMenu`); its rows are
//! the same codes plus 3000. Cut, Copy and Paste of the Edit menu come here
//! first (see [`edit`]) and act on the object when one is selected.
//!
//! Nothing acts while an input method composes: the tab refuses with
//! `ObjectError::Composing` and the menu items are greyed out.

use std::cell::Cell;
use std::sync::Arc;

use aster_platform::dialogs::{self, FileType};
use aster_sheets::chart::LegendPos;
use aster_sheets::chart_make::{AxisRole, ChartError, ChartKind, ChartStyle, TitleSet};
use aster_sheets::object::Grip;
use aster_shell::i18n::{self, Language};
use aster_shell::i18n_chart::ChartText;
use aster_shell::office::{Refusal, SheetTab};
use aster_shell::sheet_objects::{self, ChartOp, NUDGE, NUDGE_BIG, ObjectError, ObjectInfo};
use aster_shell::tabs::TabId;
use aster_shell::toolbar::{Command, Item};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::{
    AppWindow, ChartUi, Content, ContextEntry, ContextForm, Prompt, Shell, after_sheet_change,
    deliver, refresh_tabs, show_dialog, show_prompt,
};

/// What a question asks about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChartPrompt {
    /// The range of the chart's data.
    Data,
    /// The text of the chart's title.
    Title,
    /// The title of one axis.
    Axis(AxisRole),
}

/// Which of the Edit menu's three commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edit {
    Cut,
    Copy,
    Paste,
}

thread_local! {
    /// Whether Shift is held, from the window's modifier events: a drag
    /// that keeps the shape of the object while it is.
    static SHIFT: Cell<bool> = const { Cell::new(false) };
}

/// The window's modifier keys changed.
pub(crate) fn modifiers_changed(shift: bool) {
    SHIFT.with(|s| s.set(shift));
}

fn shift_held() -> bool {
    SHIFT.with(Cell::get)
}

/// Put the words of a language into the window.
pub(crate) fn install_text(ui: &AppWindow, language: Language) {
    let t = ui.global::<ChartUi>();
    let s = language.chart_text();
    t.set_t_menu_insert(s.menu_insert.into());
    t.set_t_menu_picture(s.menu_picture.into());
    t.set_t_menu_chart(s.menu_chart.into());
    t.set_t_kind_column(s.kind_column.into());
    t.set_t_kind_column_stacked(s.kind_column_stacked.into());
    t.set_t_kind_bar(s.kind_bar.into());
    t.set_t_kind_line(s.kind_line.into());
    t.set_t_kind_pie(s.kind_pie.into());
    t.set_t_kind_doughnut(s.kind_doughnut.into());
    t.set_t_kind_area(s.kind_area.into());
    t.set_t_kind_scatter(s.kind_scatter.into());
    t.set_t_menu_change_type(s.menu_change_type.into());
    t.set_t_switch_rows_columns(s.switch_rows_columns.into());
    t.set_t_select_data(s.select_data.into());
    t.set_t_title_add(s.title_add.into());
    t.set_t_title_remove(s.title_remove.into());
    t.set_t_title_edit(s.title_edit.into());
    t.set_t_menu_legend(s.menu_legend.into());
    t.set_t_legend_none(s.legend_none.into());
    t.set_t_legend_right(s.legend_right.into());
    t.set_t_legend_top(s.legend_top.into());
    t.set_t_legend_bottom(s.legend_bottom.into());
    t.set_t_legend_left(s.legend_left.into());
    t.set_t_labels_show(s.labels_show.into());
    t.set_t_labels_hide(s.labels_hide.into());
    t.set_t_axis_h(s.axis_h.into());
    t.set_t_axis_v(s.axis_v.into());
    t.set_t_menu_style(s.menu_style.into());
    t.set_t_style_colorful(s.style_colorful.into());
    t.set_t_style_shifted(s.style_shifted.into());
    t.set_t_style_mono_1(i18n::fill(s.style_mono, "n", "1").into());
    t.set_t_style_mono_2(i18n::fill(s.style_mono, "n", "2").into());
    t.set_t_style_mono_3(i18n::fill(s.style_mono, "n", "3").into());
    t.set_t_style_mono_4(i18n::fill(s.style_mono, "n", "4").into());
    t.set_t_style_mono_5(i18n::fill(s.style_mono, "n", "5").into());
    t.set_t_style_mono_6(i18n::fill(s.style_mono, "n", "6").into());
    t.set_t_delete_object(s.delete_object.into());
}

/// The wires from the menus to this module.
pub(crate) fn connect(ui: &AppWindow, shell: &std::rc::Rc<std::cell::RefCell<Shell>>) {
    let shell = shell.clone();
    let weak = ui.as_weak();
    ui.global::<ChartUi>().on_act(move |code| {
        let (Some(ui), Ok(mut shell)) = (weak.upgrade(), shell.try_borrow_mut()) else {
            return;
        };
        act(&ui, &mut shell, code);
    });
}

/// The kinds in the order of the menus.
fn kind_of(index: i32) -> Option<ChartKind> {
    usize::try_from(index)
        .ok()
        .and_then(|i| ChartKind::ALL.get(i).copied())
}

fn legend_of(index: i32) -> Option<Option<LegendPos>> {
    Some(match index {
        0 => None,
        1 => Some(LegendPos::Right),
        2 => Some(LegendPos::Top),
        3 => Some(LegendPos::Bottom),
        4 => Some(LegendPos::Left),
        _ => return None,
    })
}

fn style_of(index: i32) -> Option<ChartStyle> {
    usize::try_from(index)
        .ok()
        .and_then(|i| ChartStyle::ALL.get(i).copied())
}

/// Carry out a menu code on the active workbook.
pub(crate) fn act(ui: &AppWindow, shell: &mut Shell, code: i32) {
    let language = shell.language;
    let text = language.chart_text();
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let tag = language.tag();
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    if tab.view.is_composing() {
        tab.refusal = Some(Refusal::Object(ObjectError::Composing));
        after_sheet_change(ui, shell, Vec::new());
        return;
    }
    // What was being typed goes in first, as with every other command; an
    // entry the sheet refuses stays open and nothing else happens.
    let changes = if tab.view.is_editing() {
        tab.commit_checked(tag)
    } else {
        Vec::new()
    };
    if tab.view.is_editing() {
        after_sheet_change(ui, shell, changes);
        return;
    }
    let info = tab.object_info();
    let result: Result<(), ObjectError> = match code {
        1 => {
            insert_picture(ui, shell);
            after_sheet_change(ui, shell, changes);
            return;
        }
        10..=17 => match kind_of(code - 10) {
            Some(kind) => tab.insert_chart(kind, text.name_chart),
            None => return,
        },
        20..=27 => match kind_of(code - 20) {
            Some(kind) => tab.change_chart(ChartOp::Kind(kind)),
            None => return,
        },
        30 => tab.change_chart(ChartOp::SwitchRowsColumns),
        31 => {
            if let Err(err) = editable(&info) {
                Err(err)
            } else {
                ask(
                    ui,
                    shell,
                    id,
                    ChartPrompt::Data,
                    text.dialog_data_title,
                    text.dialog_data_label,
                    info.data.clone(),
                );
                after_sheet_change(ui, shell, changes);
                return;
            }
        }
        32 => tab.change_chart(ChartOp::Title(if info.title_on {
            TitleSet::Off
        } else {
            TitleSet::Auto
        })),
        33 => {
            if let Err(err) = editable(&info) {
                Err(err)
            } else {
                ask(
                    ui,
                    shell,
                    id,
                    ChartPrompt::Title,
                    text.dialog_title_title,
                    text.dialog_title_label,
                    info.title.clone(),
                );
                after_sheet_change(ui, shell, changes);
                return;
            }
        }
        34..=38 => match legend_of(code - 34) {
            Some(position) => tab.change_chart(ChartOp::Legend(position)),
            None => return,
        },
        39 => tab.change_chart(ChartOp::DataLabels(!info.labels_on)),
        40 | 41 => {
            let (role, shown, title) = if code == 40 {
                (
                    AxisRole::Horizontal,
                    info.h_title.clone(),
                    text.dialog_axis_h_title,
                )
            } else {
                (
                    AxisRole::Vertical,
                    info.v_title.clone(),
                    text.dialog_axis_v_title,
                )
            };
            if let Err(err) = editable(&info) {
                Err(err)
            } else if !info.has_axes {
                Err(ObjectError::Chart(ChartError::NoAxes))
            } else {
                ask(
                    ui,
                    shell,
                    id,
                    ChartPrompt::Axis(role),
                    title,
                    text.dialog_axis_label,
                    shown.unwrap_or_default(),
                );
                after_sheet_change(ui, shell, changes);
                return;
            }
        }
        50..=57 => match style_of(code - 50) {
            Some(style) => tab.change_chart(ChartOp::Style(style)),
            None => return,
        },
        60 => tab.delete_object(),
        _ => return,
    };
    finish(ui, shell, result, changes);
}

/// Why a chart cannot be changed, if it cannot.
fn editable(info: &ObjectInfo) -> Result<(), ObjectError> {
    if !info.selected {
        return Err(ObjectError::NothingSelected);
    }
    if !info.chart {
        return Err(ObjectError::NotAChart);
    }
    match &info.blocked {
        Some(err) => Err(ObjectError::Chart(err.clone())),
        None => Ok(()),
    }
}

/// After a command: a refusal goes to the status bar, a change to the tab
/// marks.
fn finish(
    ui: &AppWindow,
    shell: &mut Shell,
    result: Result<(), ObjectError>,
    changes: Vec<aster_sheets::Change>,
) {
    if let Some(tab) = shell.active_sheet()
        && let Err(err) = result
    {
        tab.refusal = Some(Refusal::Object(err));
    }
    if shell.sync_modified() {
        refresh_tabs(ui, shell);
    }
    after_sheet_change(ui, shell, changes);
}

/// Open the one-line question.
fn ask(
    ui: &AppWindow,
    shell: &mut Shell,
    id: TabId,
    what: ChartPrompt,
    title: &str,
    label: &str,
    text: String,
) {
    show_prompt(
        ui,
        shell,
        Prompt::Chart(id, what),
        title.to_owned(),
        label.to_owned(),
        text,
    );
}

/// The answer to a question. A wrong range stays open with the reason.
pub(crate) fn accept(ui: &AppWindow, shell: &mut Shell, id: TabId, what: ChartPrompt) {
    let language = shell.language;
    let typed = ui.get_prompt_text().to_string();
    let result = {
        let Some(Content::Sheet(tab)) = shell.contents.get_mut(&id) else {
            super::hide_prompt(ui, shell);
            return;
        };
        if tab.view.is_composing() {
            return;
        }
        match what {
            ChartPrompt::Data => tab.change_chart(ChartOp::Data(typed)),
            ChartPrompt::Title => {
                let trimmed = typed.trim();
                tab.change_chart(ChartOp::Title(if trimmed.is_empty() {
                    TitleSet::Off
                } else {
                    TitleSet::Text(trimmed.to_owned())
                }))
            }
            ChartPrompt::Axis(role) => {
                let trimmed = typed.trim();
                tab.change_chart(ChartOp::AxisTitle(
                    role,
                    (!trimmed.is_empty()).then(|| trimmed.to_owned()),
                ))
            }
        }
    };
    match result {
        Err(ObjectError::Chart(err)) if what == ChartPrompt::Data => {
            // The reason, beside the field; the question stays.
            ui.set_prompt_problem(problem_text(language, &err).into());
        }
        other => {
            super::hide_prompt(ui, shell);
            finish(ui, shell, other, Vec::new());
        }
    }
}

/// Why a chart cannot be made or changed, in words.
pub(crate) fn problem_text(language: Language, err: &ChartError) -> String {
    let t = language.chart_text();
    match err {
        ChartError::Empty => t.problem_empty.to_owned(),
        ChartError::NoNumbers => t.problem_no_numbers.to_owned(),
        ChartError::TooManySeries => t.problem_too_many.to_owned(),
        ChartError::BadRange => t.problem_bad_range.to_owned(),
        ChartError::UnknownSheet(name) => i18n::fill(t.problem_unknown_sheet, "name", name),
        ChartError::NewStyle => t.problem_new_style.to_owned(),
        ChartError::Parts(parts) => i18n::fill(t.problem_parts, "parts", &parts.join(", ")),
        ChartError::Irregular => t.problem_irregular.to_owned(),
        ChartError::NoAxes => t.problem_no_axes.to_owned(),
        ChartError::AreasDoNotLineUp => t.problem_areas.to_owned(),
    }
}

/// What the status bar says of a refusal.
pub(crate) fn refusal_text(language: Language, err: &ObjectError) -> String {
    match err {
        ObjectError::Chart(err) => problem_text(language, err),
        ObjectError::BadPicture => language.strings().picture_failed_body.to_owned(),
        ObjectError::NotAChart
        | ObjectError::NothingSelected
        | ObjectError::Composing
        | ObjectError::NothingToPaste => String::new(),
    }
}

/// The status bar names the selected object.
pub(crate) fn status(language: Language, tab: &SheetTab) -> Option<String> {
    let info = tab.object_info();
    if !info.selected {
        return None;
    }
    let t = language.chart_text();
    Some(i18n::fill(
        if info.chart {
            t.status_chart
        } else {
            t.status_picture
        },
        "name",
        &info.name,
    ))
}

/// Keep the menus' state in step with the active workbook.
pub(crate) fn sync(ui: &AppWindow, language: Language, tab: &SheetTab) {
    let g = ui.global::<ChartUi>();
    let info = tab.object_info();
    let text = language.chart_text();
    let worksheet = tab
        .view
        .sheet()
        .is_some_and(|s| s.kind == aster_sheets::SheetKind::Worksheet);
    let idle = !tab.view.is_composing();
    g.set_can_insert(worksheet && idle);
    g.set_object_selected(info.selected && idle);
    g.set_chart_selected(info.chart);
    g.set_chart_editable(info.editable && idle);
    g.set_title_on(info.title_on);
    g.set_labels_on(info.labels_on);
    g.set_has_axes(info.has_axes);
    let note = match &info.blocked {
        Some(ChartError::NewStyle) => text.note_new_style,
        Some(_) => text.note_parts,
        None => "",
    };
    g.set_note(note.into());
}

/// Nothing selected, no workbook: the menus are greyed out.
pub(crate) fn reset(ui: &AppWindow) {
    let g = ui.global::<ChartUi>();
    g.set_can_insert(false);
    g.set_object_selected(false);
    g.set_chart_selected(false);
    g.set_chart_editable(false);
    g.set_note(SharedString::new());
}

/// The chart button of the toolbar lists the eight kinds.
pub(crate) fn fill_lists(items: &mut [Item], language: Language, enabled: bool) {
    let t = language.chart_text();
    let names = [
        t.kind_column,
        t.kind_column_stacked,
        t.kind_bar,
        t.kind_line,
        t.kind_pie,
        t.kind_doughnut,
        t.kind_area,
        t.kind_scatter,
    ];
    for item in items {
        if item.command == Some(Command::InsertChart) {
            item.options = names.iter().map(|n| (*n).to_owned()).collect();
            item.enabled = enabled;
        }
    }
}

/// A kind chosen from the toolbar's list.
pub(crate) fn toolbar_chart(ui: &AppWindow, shell: &mut Shell, index: i32) {
    if let Some(code) = u8::try_from(index).ok().filter(|i| *i < 8) {
        act(ui, shell, 10 + i32::from(code));
    }
}

// --- Insert → Picture… ---------------------------------------------------

fn insert_picture(ui: &AppWindow, shell: &mut Shell) {
    let strings = shell.language.strings();
    let language = shell.language;
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let weak = ui.as_weak();
    let _ = slint::spawn_local(async move {
        let types = [FileType {
            name: strings.file_type_picture,
            extensions: &["png", "jpg", "jpeg"],
        }];
        let Some(path) = dialogs::pick_file_to_open(strings.insert_picture_dialog, &types).await
        else {
            return;
        };
        // Read and measured on a worker thread: a photo can be large.
        std::thread::spawn(move || {
            let read = std::fs::read(&path).ok().and_then(|bytes| {
                let kind = aster_image::sniff(&bytes);
                if !matches!(kind, aster_image::Kind::Png | aster_image::Kind::Jpeg) {
                    return None;
                }
                let size = super::slides_ui::picture_size(&bytes).or_else(|| {
                    let image = aster_image::decode(&bytes, 64).ok()?;
                    Some((image.width, image.height))
                })?;
                Some((bytes, size))
            });
            let _ = weak.upgrade_in_event_loop(move |ui| {
                deliver(
                    ui,
                    Box::new(move |ui, shell| {
                        deliver_picture(ui, shell, id, language, &path, read)
                    }),
                );
            });
        });
    });
}

fn deliver_picture(
    ui: &AppWindow,
    shell: &mut Shell,
    id: TabId,
    language: Language,
    path: &std::path::Path,
    read: Option<(Vec<u8>, (u32, u32))>,
) {
    let strings = language.strings();
    let Some((bytes, size)) = read else {
        let title = i18n::fill(
            strings.picture_failed,
            "name",
            &aster_shell::files::display_name(path),
        );
        show_dialog(ui, shell, 2, title, strings.picture_failed_body.into());
        return;
    };
    let name = language.chart_text().name_picture;
    let result = match shell.contents.get_mut(&id) {
        Some(Content::Sheet(tab)) => tab.insert_picture(Arc::from(bytes), size, name),
        _ => return,
    };
    // A picture goes in the workbook it was asked for, which may no longer
    // be the one in front.
    if shell.tabs.active_id() == Some(id) {
        finish(ui, shell, result, Vec::new());
    } else if shell.sync_modified() {
        refresh_tabs(ui, shell);
    }
}

// --- The pointer ---------------------------------------------------------

/// A press (physical pixels) in a workbook. Returns whether an object took
/// it; if not, an object that was selected is left.
pub(crate) fn pointer_down(ui: &AppWindow, shell: &mut Shell, x: f64, y: f64) -> bool {
    let language = shell.language.tag();
    let Some(tab) = shell.active_sheet() else {
        return false;
    };
    if tab.view.object_hit(x, y).is_none() {
        if tab.clear_object_selection() {
            after_sheet_change(ui, shell, Vec::new());
        }
        return false;
    }
    // A click on an object keeps what was being typed.
    let changes = if tab.view.is_editing() {
        tab.commit_checked(language)
    } else {
        Vec::new()
    };
    let Some(tab) = shell.active_sheet() else {
        return true;
    };
    if tab.view.is_editing() {
        after_sheet_change(ui, shell, changes);
        return true;
    }
    tab.press_object(x, y);
    after_sheet_change(ui, shell, changes);
    true
}

/// The pointer moved with the button down. Returns whether an object drag
/// is going on.
pub(crate) fn pointer_drag(ui: &AppWindow, shell: &mut Shell, x: f64, y: f64) -> bool {
    let Some(tab) = shell.active_sheet() else {
        return false;
    };
    if !tab.objects.dragging() {
        return false;
    }
    if tab.drag_object(x, y, shift_held()) {
        super::present(ui, shell);
    }
    true
}

/// The button went up. Returns whether an object drag ended.
pub(crate) fn pointer_up(ui: &AppWindow, shell: &mut Shell) -> bool {
    let Some(tab) = shell.active_sheet() else {
        return false;
    };
    if !tab.objects.dragging() {
        return false;
    }
    tab.release_object();
    if shell.sync_modified() {
        refresh_tabs(ui, shell);
    }
    after_sheet_change(ui, shell, Vec::new());
    true
}

/// The cursor over an object: 0 when there is none.
pub(crate) fn hover_cursor(tab: &SheetTab, x: f64, y: f64) -> i32 {
    match tab.view.object_hit(x, y) {
        None => 0,
        Some((_, Grip::Body)) => 8,
        Some((_, Grip::NorthWest | Grip::SouthEast)) => 6,
        Some((_, Grip::NorthEast | Grip::SouthWest)) => 7,
        Some((_, Grip::East | Grip::West)) => 1,
        Some((_, Grip::North | Grip::South)) => 2,
    }
}

// --- The keys ------------------------------------------------------------

/// A key while a picture or chart is selected (and no cell is being
/// typed in). `Some(used)` when the keys of the object decided; `None` to
/// let the cells have it.
pub(crate) fn key(
    ui: &AppWindow,
    shell: &mut Shell,
    text: &str,
    shift: bool,
    primary: bool,
) -> Option<bool> {
    use slint::platform::Key;

    let tab = shell.active_sheet()?;
    tab.selected_object()?;
    let is = |key: Key| text.chars().eq(std::iter::once(char::from(key)));
    let mut result: Result<bool, ObjectError> = Ok(true);
    let mut changed = false;
    if is(Key::Escape) {
        if !tab.cancel_object_drag() {
            tab.clear_object_selection();
        }
    } else if is(Key::Tab) || is(Key::Backtab) {
        tab.select_next_object(shift || is(Key::Backtab));
    } else if is(Key::Delete) || is(Key::Backspace) {
        result = tab.delete_object().map(|()| true);
        changed = true;
    } else if !primary
        && (is(Key::UpArrow) || is(Key::DownArrow) || is(Key::LeftArrow) || is(Key::RightArrow))
    {
        let step = if shift { NUDGE_BIG } else { NUDGE };
        let (dx, dy) = if is(Key::UpArrow) {
            (0.0, -step)
        } else if is(Key::DownArrow) {
            (0.0, step)
        } else if is(Key::LeftArrow) {
            (-step, 0.0)
        } else {
            (step, 0.0)
        };
        result = tab.nudge_object(dx, dy);
        changed = true;
    } else if !primary && (is(Key::Return) || is(Key::F2) || super::is_typed(text)) {
        // Typing or Return goes back to the cells, as in Excel.
        tab.clear_object_selection();
        return None;
    } else {
        return None;
    }
    if let Err(err) = result
        && let Some(tab) = shell.active_sheet()
    {
        tab.refusal = Some(Refusal::Object(err));
    }
    if changed && shell.sync_modified() {
        refresh_tabs(ui, shell);
    }
    after_sheet_change(ui, shell, Vec::new());
    Some(true)
}

// --- Cut, copy, paste ----------------------------------------------------

/// Cut, Copy or Paste of the Edit menu. Returns whether an object took it:
/// the selected one is copied or cut; a Paste with an object waiting puts it
/// on the sheet. Copying cells forgets the object.
pub(crate) fn edit(ui: &AppWindow, shell: &mut Shell, which: Edit) -> bool {
    let Some(tab) = shell.active_sheet() else {
        return false;
    };
    if tab.view.is_composing() {
        return false;
    }
    let result = match which {
        Edit::Copy | Edit::Cut if tab.selected_object().is_some() => {
            if which == Edit::Copy {
                tab.copy_object()
            } else {
                tab.cut_object()
            }
        }
        Edit::Copy | Edit::Cut => {
            sheet_objects::forget_clip();
            return false;
        }
        Edit::Paste if sheet_objects::has_clip() && !tab.view.is_editing() => tab.paste_object(),
        Edit::Paste => return false,
    };
    finish(ui, shell, result, Vec::new());
    true
}

// --- The right-click menu ------------------------------------------------

/// A right click in a workbook: on an object it is selected and its menu
/// opens. Returns whether it did.
pub(crate) fn requested(ui: &AppWindow, shell: &mut Shell, x: f32, y: f32) -> bool {
    if ui.get_dialog_kind() != 0 || ui.get_prompt_open() {
        return false;
    }
    let scale = f64::from(ui.window().scale_factor());
    let language = shell.language;
    let Some(tab) = shell.active_sheet() else {
        return false;
    };
    if tab.view.is_editing() || tab.view.is_composing() {
        return false;
    }
    let Some((index, _)) = tab
        .view
        .object_hit(f64::from(x) * scale, f64::from(y) * scale)
    else {
        return false;
    };
    tab.select_object(index);
    let info = tab.object_info();
    let rows = context_rows(
        language.strings(),
        language.chart_text(),
        &info,
        sheet_objects::has_clip(),
    );
    after_sheet_change(ui, shell, Vec::new());
    let form = ui.global::<ContextForm>();
    form.set_entries(ModelRc::new(VecModel::from(rows)));
    form.set_x(x);
    form.set_y(y);
    ui.invoke_show_context();
    true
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

/// The rows of the menu of an object: Cut, Copy, Paste, Delete, and for a
/// chart what the Chart menu has. Menu codes plus 3000.
fn context_rows(
    strings: &i18n::Strings,
    t: &ChartText,
    info: &ObjectInfo,
    paste: bool,
) -> Vec<ContextEntry> {
    let mut rows = vec![
        row(strings.menu_cut, 1, true),
        row(strings.menu_copy, 2, true),
        row(strings.menu_paste, 3, paste),
        row(t.delete_object, 3060, true),
    ];
    if !info.chart {
        return rows;
    }
    rows.push(rule());
    let note = match &info.blocked {
        Some(ChartError::NewStyle) => Some(t.note_new_style),
        Some(_) => Some(t.note_parts),
        None => None,
    };
    if let Some(note) = note {
        rows.push(row(note, 0, false));
        return rows;
    }
    rows.push(row(t.switch_rows_columns, 3030, true));
    rows.push(row(t.select_data, 3031, true));
    rows.push(row(
        if info.title_on {
            t.title_remove
        } else {
            t.title_add
        },
        3032,
        true,
    ));
    rows.push(row(t.title_edit, 3033, true));
    rows.push(row(
        if info.labels_on {
            t.labels_hide
        } else {
            t.labels_show
        },
        3039,
        true,
    ));
    rows.push(rule());
    rows.push(row(t.kind_header, 0, false));
    let kinds = [
        t.kind_column,
        t.kind_column_stacked,
        t.kind_bar,
        t.kind_line,
        t.kind_pie,
        t.kind_doughnut,
        t.kind_area,
        t.kind_scatter,
    ];
    for (i, name) in kinds.iter().enumerate() {
        rows.push(row(name, 3020 + i as i32, true));
    }
    rows
}
