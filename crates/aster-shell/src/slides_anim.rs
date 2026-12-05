//! The animations of a presentation in the window: the Slide menu's
//! Animation items, the animation pane, and the preview.
//!
//! The work is the view's (`aster_surface::slide_view`, `animate.rs`):
//! adding, changing, moving and removing effects, the queries for the pane
//! and the preview. This module asks it (`can_…`, `animation_pane`,
//! `selected_effects`), shows what it says in `AnimForm` (`ui/anim_pane.slint`)
//! and in the menu, and carries the answers out. Every command is one step
//! of undo and is refused while an input method composes and while a show or
//! a preview runs; a refused command changes nothing.
//!
//! # The Slide menu's codes (`slide-command`, 450 to 499)
//!
//! - 450 to 465 add the effect of the catalogue at that place (the order of
//!   `aster_slides::animate::CATALOGUE`; the menus and the pane's list
//!   group them by class), 466 to 469 add a motion path of one line up,
//!   down, left or right; the added effects start on a click;
//! - 470 to 485 change the selected effect into the catalogue's effect at
//!   that place (`replace_effect`);
//! - 486 to 489 give the selected effect the first to fourth direction its
//!   preset has (`set_effect_subtype`);
//! - 490 shows or hides the animation pane, 491 takes away the effects of
//!   the shapes selected on the slide, 492 switches "by paragraph", 493
//!   previews, 494 and 495 move the selected effect earlier or later, 497
//!   takes away the rows selected in the pane.
//!
//! 305 and 306 (remove all, of this slide or of all) stay `slides_show`'s.
//!
//! # The pane and the selection
//!
//! The pane has a selection of rows of its own. It follows the slide's
//! selection (the rows of the shapes selected there are marked) whenever the
//! slide's selection changes, and a click on a row selects the shapes of the
//! selected rows on the slide, so the two stay together; a row of a group
//! (the slide cannot select groups from here) or of a shape that is gone
//! selects nothing on the slide. After adding, the new rows are selected.
//! The fields (start, duration, delay), the direction, "change" and the
//! move buttons act on **one** selected row: with several rows selected they
//! are off (one effect is one step of undo). Remove and preview take any
//! number of rows (preview takes all rows when none is selected).
//!
//! The pane's model is rebuilt only when the list of rows really changed.
//! The fields are written when the selected effect or its values change, so
//! what the person is typing is not overwritten.
//!
//! # The preview
//!
//! A preview is a one-slide show of the view (`preview_effects`): it covers
//! the window like the show does (without taking the full screen) and ends
//! by itself a moment after the last effect, or on any key or click. The
//! timer is the show's (`slides_show`): it ticks while the preview runs and
//! stops with it.

use aster_shell::i18n::{self, Language, Strings};
use aster_shell::i18n_anim::{self, AnimText};
use aster_slides::animate::{
    CATALOGUE, EffectInfo, LineDirection, MAX_DELAY_MS, MAX_EFFECT_MS, MIN_EFFECT_MS, Move,
    OptionKind, Options, by_key,
};
use aster_slides::{AnimationLock, EffectClass, Role, Slide, Start};
use aster_surface::slide_view::{AddEffect, AnimationScope, Selection};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use super::slides_ui::after_change;
use super::{AnimChoice, AnimForm, AnimRow, AppWindow, Shell, slides_composing, slides_show};

/// The first and last code of the Slide menu this module answers.
pub(crate) const FIRST_CODE: i32 = 450;
pub(crate) const LAST_CODE: i32 = 499;

const ADD_FIRST: i32 = 450;
const ADD_PATH_FIRST: i32 = 466;
const CHANGE_FIRST: i32 = 470;
const DIRECTION_FIRST: i32 = 486;
const TOGGLE_PANE: i32 = 490;
const REMOVE_OF_SELECTION: i32 = 491;
const TOGGLE_PARAGRAPH: i32 = 492;
const PREVIEW: i32 = 493;
const MOVE_EARLIER: i32 = 494;
const MOVE_LATER: i32 = 495;
const REMOVE_ROWS: i32 = 497;

/// The longest direction list a preset has.
const MAX_DIRECTIONS: usize = 4;

/// What a row of the pane shows (what [`AnimRow`] holds, comparable).
#[derive(Clone, Debug, PartialEq, Default)]
struct RowData {
    click: String,
    nested: bool,
    class: i32,
    name: String,
    shape: String,
    timing: String,
    selected: bool,
    dim: bool,
    label: String,
}

/// A line of the lists behind "Add" and "Change".
#[derive(Clone, Debug, PartialEq)]
struct ChoiceData {
    name: String,
    header: bool,
    code: i32,
    enabled: bool,
}

/// The pane's state: its selection, what it last showed.
#[derive(Default)]
pub(crate) struct AnimState {
    /// The selected rows, ascending.
    sel: Vec<usize>,
    /// Where a range selection starts and where the keys are.
    anchor: usize,
    head: usize,
    /// The slide's selection when `sel` was taken from it.
    seen: Option<Selection>,
    /// The slide the state is about, and how many effects it had.
    slide: Option<(crate::TabId, usize)>,
    count: usize,
    rows: Vec<RowData>,
    add_list: Vec<ChoiceData>,
    change_list: Vec<ChoiceData>,
    /// What the fields show now: the row, its duration and delay (ms).
    shown: Option<(usize, u32, u32)>,
    /// New effects are added one for each paragraph.
    pub(crate) by_paragraph: bool,
    /// How many times the rows' model was made again (the tests).
    pub(crate) rebuilds: u32,
}

// --- Texts ---

fn seconds_text(ms: u32) -> String {
    let text = format!("{:.2}", f64::from(ms) / 1000.0);
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Seconds typed (a dot or a comma is the decimal mark, at most two
/// decimals) from `min` to `max` seconds, as milliseconds.
fn parse_seconds(text: &str, min: f64, max: f64) -> Option<u32> {
    let text = text.trim().replace(',', ".");
    if text.is_empty() || text.starts_with(['+', '-']) {
        return None;
    }
    if text.split_once('.').is_some_and(|(_, frac)| frac.len() > 2) {
        return None;
    }
    let value: f64 = text.parse().ok()?;
    (value.is_finite() && (min..=max).contains(&value)).then(|| (value * 1000.0).round() as u32)
}

fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

fn strs(items: Vec<String>) -> ModelRc<SharedString> {
    model(items.into_iter().map(SharedString::from).collect())
}

/// The name of an effect: the catalogue's, else "Custom (class)".
fn effect_name(language: Language, text: &AnimText, info: &EffectInfo) -> String {
    if let Some(name) = info
        .preset_key
        .and_then(|key| i18n_anim::preset_name(language, key))
    {
        return name.to_owned();
    }
    i18n::fill(text.custom_effect, "class", class_word(text, info.class))
}

fn class_word(text: &AnimText, class: EffectClass) -> &'static str {
    match class {
        EffectClass::Entrance => text.class_entrance,
        EffectClass::Emphasis => text.class_emphasis,
        EffectClass::Exit => text.class_exit,
        EffectClass::Path => text.class_path,
        EffectClass::Other => text.class_other,
    }
}

fn class_number(class: EffectClass) -> i32 {
    match class {
        EffectClass::Entrance => 0,
        EffectClass::Emphasis => 1,
        EffectClass::Exit => 2,
        EffectClass::Path => 3,
        EffectClass::Other => 4,
    }
}

fn start_word(text: &AnimText, start: Start) -> &'static str {
    match start {
        Start::OnClick => text.start_click,
        Start::WithPrevious => text.start_with,
        Start::AfterPrevious => text.start_after,
    }
}

fn start_number(start: Start) -> i32 {
    match start {
        Start::OnClick => 0,
        Start::WithPrevious => 1,
        Start::AfterPrevious => 2,
    }
}

/// What the status bar calls a shape (see `slides_shapes::selection_name`),
/// for the row of its effect.
fn kind_word(strings: &Strings, shape: &aster_slides::Shape) -> &'static str {
    match shape.role {
        Role::Picture => strings.shape_picture,
        Role::Table => strings.shape_table,
        Role::Chart => strings.shape_chart,
        Role::Graphic => strings.shape_graphic,
        _ if matches!(
            shape.geometry.preset_name(),
            Some(name) if name.starts_with("bentConnector") || name.starts_with("curvedConnector")
        ) =>
        {
            strings.shape_connector
        }
        _ if shape.geometry.is_line() => strings.shape_line,
        _ => strings.menu_shape,
    }
}

/// The first words of a shape's text, to tell shapes of one kind apart.
fn snippet(shape: &aster_slides::Shape) -> Option<String> {
    let text = shape.text.as_ref()?.plain_text();
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    let mut out: String = line.chars().take(18).collect();
    if line.chars().count() > 18 {
        out.push('…');
    }
    Some(out)
}

/// What the row says its effect is for: the shape (its kind and the start
/// of its text), a group, or a shape that is gone, with the paragraphs.
fn shape_label(strings: &Strings, text: &AnimText, slide: &Slide, info: &EffectInfo) -> String {
    let base = if let Some(shape) = info.shape_index.and_then(|i| slide.shapes.get(i)) {
        let kind = kind_word(strings, shape);
        match snippet(shape) {
            Some(snippet) => format!("{kind} “{snippet}”"),
            None => kind.to_owned(),
        }
    } else if let Some(group) = slide
        .groups
        .iter()
        .find(|g| g.source.as_ref().is_some_and(|s| s.id == info.shape))
    {
        if group.name.is_empty() {
            strings.shape_group.to_owned()
        } else {
            group.name.clone()
        }
    } else {
        text.shape_gone.to_owned()
    };
    match info.paragraphs {
        Some((from, to)) => {
            let paragraph = if from == to {
                i18n::fill(text.paragraph_one, "n", &(from + 1).to_string())
            } else {
                i18n::fill(
                    &i18n::fill(text.paragraph_range, "from", &(from + 1).to_string()),
                    "to",
                    &(to + 1).to_string(),
                )
            };
            i18n::fill(
                &i18n::fill(text.shape_paragraph, "shape", &base),
                "paragraph",
                &paragraph,
            )
        }
        None => base,
    }
}

fn timing_label(text: &AnimText, info: &EffectInfo) -> String {
    let mut out = start_word(text, info.start).to_owned();
    if info.duration_ms > 1 {
        out.push_str(&format!("  ·  {} s", seconds_text(info.duration_ms)));
    }
    if info.delay_ms > 0 {
        out.push_str(&format!("  ·  +{} s", seconds_text(info.delay_ms)));
    }
    out
}

fn lock_text(text: &AnimText, lock: AnimationLock) -> &'static str {
    match lock {
        AnimationLock::Structure => text.lock_structure,
        AnimationLock::Effect => text.lock_effect,
        AnimationLock::Unreadable => text.lock_unreadable,
    }
}

/// The class headings and effects of the lists behind "Add" (with the four
/// motion lines) and "Change" (without them).
fn choices(
    language: Language,
    text: &AnimText,
    enabled: &dyn Fn(usize) -> bool,
    paths: bool,
) -> Vec<ChoiceData> {
    let mut out = Vec::new();
    let base = if paths { ADD_FIRST } else { CHANGE_FIRST };
    let groups: [(&str, EffectClass); 3] = [
        (text.menu_entrance, EffectClass::Entrance),
        (text.menu_emphasis, EffectClass::Emphasis),
        (text.menu_exit, EffectClass::Exit),
    ];
    for (title, class) in groups {
        out.push(ChoiceData {
            name: title.to_owned(),
            header: true,
            code: 0,
            enabled: false,
        });
        for (i, preset) in CATALOGUE
            .iter()
            .enumerate()
            .filter(|(_, p)| p.class == class)
        {
            out.push(ChoiceData {
                name: i18n_anim::preset_name(language, preset.key)
                    .unwrap_or(preset.key)
                    .to_owned(),
                header: false,
                code: base + i as i32,
                enabled: enabled(i),
            });
        }
    }
    if paths {
        out.push(ChoiceData {
            name: text.menu_paths.to_owned(),
            header: true,
            code: 0,
            enabled: false,
        });
        let path = CATALOGUE.iter().position(|p| p.class == EffectClass::Path);
        for (k, name) in [
            text.path_up,
            text.path_down,
            text.path_left,
            text.path_right,
        ]
        .into_iter()
        .enumerate()
        {
            out.push(ChoiceData {
                name: name.to_owned(),
                header: false,
                code: ADD_PATH_FIRST + k as i32,
                enabled: path.is_some_and(enabled),
            });
        }
    }
    out
}

fn choice_model(from: &[ChoiceData]) -> ModelRc<AnimChoice> {
    model(
        from.iter()
            .map(|c| AnimChoice {
                name: c.name.as_str().into(),
                header: c.header,
                code: c.code,
                enabled: c.enabled,
            })
            .collect(),
    )
}

/// Copy the words of a language into [`AnimForm`] (called with the others
/// when the language is chosen).
pub(crate) fn install_text(ui: &AppWindow, language: Language) {
    let t = i18n_anim::text(language);
    let form = ui.global::<AnimForm>();
    form.set_m_pane(t.menu_pane.into());
    form.set_m_add(t.menu_add.into());
    form.set_m_change(t.menu_change.into());
    form.set_m_direction(t.menu_direction.into());
    form.set_m_by_paragraph(t.menu_by_paragraph.into());
    form.set_m_remove(t.menu_remove.into());
    form.set_m_earlier(t.menu_move_earlier.into());
    form.set_m_later(t.menu_move_later.into());
    form.set_m_preview(t.menu_preview.into());
    form.set_m_entrance(t.menu_entrance.into());
    form.set_m_emphasis(t.menu_emphasis.into());
    form.set_m_exit(t.menu_exit.into());
    form.set_m_paths(t.menu_paths.into());
    form.set_m_path_up(t.path_up.into());
    form.set_m_path_down(t.path_down.into());
    form.set_m_path_left(t.path_left.into());
    form.set_m_path_right(t.path_right.into());
    form.set_t_title(t.pane_title.into());
    form.set_t_empty(t.pane_empty.into());
    form.set_t_add(t.pane_add.into());
    form.set_t_change(t.pane_change.into());
    form.set_t_remove(t.pane_remove.into());
    form.set_t_remove_all(t.pane_remove_all.into());
    form.set_t_up(t.pane_up.into());
    form.set_t_down(t.pane_down.into());
    form.set_t_preview(t.pane_preview.into());
    form.set_t_close(t.pane_close.into());
    form.set_t_direction(t.pane_direction.into());
    form.set_t_start(t.pane_start.into());
    form.set_t_duration(t.pane_duration.into());
    form.set_t_delay(t.pane_delay.into());
    form.set_t_one_row(t.pane_one_row.into());
    form.set_t_by_paragraph(t.menu_by_paragraph.into());
    form.set_t_starts(strs(vec![
        t.start_click.to_owned(),
        t.start_with.to_owned(),
        t.start_after.to_owned(),
    ]));
    form.set_t_classes(strs(vec![
        t.class_entrance.to_owned(),
        t.class_emphasis.to_owned(),
        t.class_exit.to_owned(),
        t.class_path.to_owned(),
        t.class_other.to_owned(),
    ]));
    form.set_names(strs(
        CATALOGUE
            .iter()
            .map(|p| {
                i18n_anim::preset_name(language, p.key)
                    .unwrap_or(p.key)
                    .to_owned()
            })
            .collect(),
    ));
}

/// The pane's callbacks.
pub(crate) fn connect(ui: &AppWindow, shell: &std::rc::Rc<std::cell::RefCell<Shell>>) {
    macro_rules! on {
        ($setter:ident, |$ui:ident, $shell:ident $(, $arg:ident)*| $body:block) => {{
            let shell = shell.clone();
            let weak = ui.as_weak();
            ui.global::<AnimForm>().$setter(move |$($arg),*| {
                let (Some($ui), Ok(mut $shell)) = (weak.upgrade(), shell.try_borrow_mut()) else {
                    return;
                };
                let $shell = &mut *$shell;
                $body
            });
        }};
    }
    on!(on_command, |ui, shell, code| {
        if slides_composing(shell) {
            return;
        }
        super::slides_dialogs::close_all(&ui, shell);
        super::slides_ui::menu(&ui, shell, code);
    });
    on!(on_row_clicked, |ui, shell, row, shift, primary| {
        click_row(&ui, shell, row, shift, primary);
    });
    on!(on_key, |ui, shell, text, shift, primary| {
        key(&ui, shell, text.as_str(), shift, primary);
    });
    on!(on_set_start, |ui, shell, index| {
        set_start(&ui, shell, index);
    });
    on!(on_commit, |ui, shell, field, text| {
        commit(&ui, shell, field, text.as_str());
    });
}

// --- The window's state ---

/// Tell the menu and the pane what the presentation in front allows and
/// shows. `idle`: no input method composes and no show runs.
pub(crate) fn sync(ui: &AppWindow, shell: &mut Shell, idle: bool) {
    let language = shell.language;
    let strings = language.strings();
    let text = i18n_anim::text(language);
    let id = shell.tabs.active_id();
    let mut st = std::mem::take(&mut shell.anim);
    let form = ui.global::<AnimForm>();
    let Some(tab) = shell.active_slides() else {
        shell.anim = st;
        return;
    };
    let view = &tab.view;
    let slide = view.presentation().slides.get(view.current());
    let infos = view.animation_pane();
    let lock = view.animation_lock();

    // Another slide or tab: nothing is selected in the pane.
    let place = id.map(|id| (id, view.current()));
    if st.slide != place {
        st.slide = place;
        st.seen = None;
        st.shown = None;
        st.count = infos.len();
        st.sel.clear();
    }
    // The selection of the slide moved, or effects came and went (undo):
    // the rows are those of the selected shapes.
    let selection = view.selection().clone();
    if st.seen.as_ref() != Some(&selection) || st.count != infos.len() {
        st.sel = view.selected_effects();
        st.anchor = st.sel.first().copied().unwrap_or(0);
        st.head = st.anchor;
        st.seen = Some(selection);
        st.count = infos.len();
        st.shown = None;
    }
    st.sel.retain(|&i| i < infos.len());

    let one = (st.sel.len() == 1).then(|| st.sel[0]);
    let editable = idle && lock.is_none();

    // The menu.
    let by_paragraph = st.by_paragraph;
    let add_on: Vec<bool> = CATALOGUE
        .iter()
        .map(|p| {
            let mut spec = AddEffect::new(p.key);
            spec.by_paragraph = by_paragraph;
            idle && view.can_add_effect(&spec)
        })
        .collect();
    let change_on: Vec<bool> = CATALOGUE
        .iter()
        .map(|p| idle && one.is_some_and(|i| view.can_replace_effect(i, p.key)))
        .collect();
    let mut para = AddEffect::new("fade");
    para.by_paragraph = true;
    form.set_can_pane(idle && view.count() > 0);
    form.set_add_on(model(add_on.clone()));
    form.set_change_on(model(change_on.clone()));
    form.set_can_add(add_on.iter().any(|&on| on));
    form.set_can_change(change_on.iter().any(|&on| on));
    form.set_can_para(idle && view.can_add_effect(&para));
    form.set_mark_para(st.by_paragraph);
    form.set_can_remove(idle && view.can_remove_effects_of_selection());
    form.set_can_remove_rows(idle && view.can_remove_effects(&st.sel));
    form.set_can_remove_all(idle && view.has_animations(AnimationScope::Slide));
    form.set_can_up(idle && one.is_some_and(|i| view.can_move_effect(i, Move::Earlier)));
    form.set_can_down(idle && one.is_some_and(|i| view.can_move_effect(i, Move::Later)));
    let preview_rows: Vec<usize> = if st.sel.is_empty() {
        (0..infos.len()).collect()
    } else {
        st.sel.clone()
    };
    form.set_can_preview(idle && view.can_preview_effects(&preview_rows));

    // The directions of the selected effect.
    let mut names: Vec<String> = Vec::new();
    let mut on: Vec<bool> = Vec::new();
    let mut marks: Vec<bool> = Vec::new();
    if let Some(info) = one.and_then(|i| infos.get(i))
        && let Some(preset) = info.preset_key.and_then(by_key)
        && preset.option == OptionKind::None
        && preset.subtypes.iter().filter(|s| !s.key.is_empty()).count() > 1
    {
        for sub in preset.subtypes.iter().take(MAX_DIRECTIONS) {
            names.push(
                i18n_anim::subtype_name(language, sub.key)
                    .unwrap_or(sub.key)
                    .to_owned(),
            );
            on.push(idle && view.can_set_effect_subtype(info.index, sub.value));
            marks.push(sub.value == info.subtype);
        }
    }
    form.set_has_directions(!names.is_empty());
    form.set_sub_names(strs(names));
    form.set_sub_on(model(on));
    form.set_sub_mark(model(marks));

    // The pane.
    form.set_one_row(one.is_some());
    if let Some(info) = one.and_then(|i| infos.get(i)) {
        form.set_start_index(start_number(info.start));
        form.set_can_start(editable && view.can_set_effect_delay(info.index));
        form.set_can_duration(idle && view.can_set_effect_duration(info.index));
        form.set_can_delay(idle && view.can_set_effect_delay(info.index));
        let key = (info.index, info.duration_ms, info.delay_ms);
        if st.shown != Some(key) {
            st.shown = Some(key);
            form.set_dur_text(if info.duration_editable {
                seconds_text(info.duration_ms).into()
            } else {
                SharedString::new()
            });
            form.set_delay_text(seconds_text(info.delay_ms).into());
            form.set_problem(SharedString::new());
        }
    } else {
        form.set_start_index(-1);
        form.set_can_start(false);
        form.set_can_duration(false);
        form.set_can_delay(false);
        st.shown = None;
        form.set_problem(SharedString::new());
    }
    form.set_lock_text(lock.map_or("", |l| lock_text(text, l)).into());
    let clicks = infos.iter().map(|i| i.click).max().unwrap_or(0);
    let summary = if infos.is_empty() {
        String::new()
    } else {
        let effects = if infos.len() == 1 {
            text.effects_one.to_owned()
        } else {
            i18n::fill(text.effects_many, "count", &infos.len().to_string())
        };
        let clicks = if clicks == 1 {
            text.clicks_one.to_owned()
        } else {
            i18n::fill(text.clicks_many, "count", &clicks.to_string())
        };
        format!("{effects}, {clicks}")
    };
    form.set_summary(summary.into());

    // The rows and the lists, only when they changed.
    if form.get_open() {
        let mut rows: Vec<RowData> = Vec::with_capacity(infos.len());
        for (n, info) in infos.iter().enumerate() {
            let first_of_step = n == 0 || infos[n - 1].step != info.step;
            rows.push(RowData {
                click: if info.click == 0 || !first_of_step {
                    String::new()
                } else {
                    info.click.to_string()
                },
                nested: info.start != Start::OnClick && !first_of_step,
                class: class_number(info.class),
                name: effect_name(language, text, info),
                shape: slide
                    .map(|s| shape_label(strings, text, s, info))
                    .unwrap_or_default(),
                timing: timing_label(text, info),
                selected: st.sel.contains(&n),
                dim: !info.plays,
                label: i18n::fill(text.row_label, "n", &(n + 1).to_string()),
            });
        }
        if rows != st.rows {
            form.set_rows(model(
                rows.iter()
                    .map(|r| AnimRow {
                        click: r.click.as_str().into(),
                        nested: r.nested,
                        class: r.class,
                        name: r.name.as_str().into(),
                        shape: r.shape.as_str().into(),
                        timing: r.timing.as_str().into(),
                        selected: r.selected,
                        dim: r.dim,
                        label: r.label.as_str().into(),
                    })
                    .collect(),
            ));
            st.rows = rows;
            st.rebuilds += 1;
        }
        let add = choices(language, text, &|i| add_on[i], true);
        if add != st.add_list {
            form.set_add_list(choice_model(&add));
            st.add_list = add;
        }
        let change = choices(language, text, &|i| change_on[i], false);
        if change != st.change_list {
            form.set_change_list(choice_model(&change));
            st.change_list = change;
        }
    }
    shell.anim = st;
}

/// The two number boxes show the selected effect's values again at the next
/// `sync` (after an undo or redo, whatever was typed in them).
pub(crate) fn show_fields_again(shell: &mut Shell) {
    shell.anim.shown = None;
}

/// The menu's check marks, from what [`sync`] stored.
pub(crate) fn sync_marks(ui: &AppWindow) {
    let form = ui.global::<AnimForm>();
    form.set_mark_pane(form.get_open());
    let marks = form.get_sub_mark();
    let mark = |k: usize| marks.row_data(k).unwrap_or(false);
    form.set_mark_sub_0(mark(0));
    form.set_mark_sub_1(mark(1));
    form.set_mark_sub_2(mark(2));
    form.set_mark_sub_3(mark(3));
}

// --- The menu and the pane's commands ---

/// The Slide menu's codes 450 to 499.
pub(crate) fn menu(ui: &AppWindow, shell: &mut Shell, code: i32) {
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if tab.view.is_composing() || tab.view.is_presenting() {
        return;
    }
    match code {
        TOGGLE_PANE => {
            let form = ui.global::<AnimForm>();
            let open = !form.get_open();
            form.set_open(open);
            form.set_mark_pane(open);
            if !open {
                ui.invoke_focus_document();
            }
            super::refresh_viewer(ui, shell);
        }
        TOGGLE_PARAGRAPH => {
            shell.anim.by_paragraph = !shell.anim.by_paragraph;
            super::refresh_viewer(ui, shell);
        }
        PREVIEW => preview(ui, shell),
        ADD_FIRST..=465 => add(ui, shell, (code - ADD_FIRST) as usize, None),
        ADD_PATH_FIRST..=469 => {
            let direction = [
                LineDirection::Up,
                LineDirection::Down,
                LineDirection::Left,
                LineDirection::Right,
            ][(code - ADD_PATH_FIRST) as usize];
            let path = CATALOGUE.iter().position(|p| p.class == EffectClass::Path);
            if let Some(path) = path {
                add(ui, shell, path, Some(Options::line(direction)));
            }
        }
        CHANGE_FIRST..=485 => change(ui, shell, (code - CHANGE_FIRST) as usize),
        DIRECTION_FIRST..=489 => direction(ui, shell, (code - DIRECTION_FIRST) as usize),
        REMOVE_OF_SELECTION => {
            let Some(tab) = shell.active_slides() else {
                return;
            };
            if tab.view.remove_effects_of_selection() {
                shell.anim.sel.clear();
                after_change(ui, shell);
            }
        }
        MOVE_EARLIER => move_selected(ui, shell, Move::Earlier),
        MOVE_LATER => move_selected(ui, shell, Move::Later),
        REMOVE_ROWS => {
            let rows = shell.anim.sel.clone();
            let Some(tab) = shell.active_slides() else {
                return;
            };
            if tab.view.remove_effects(&rows) {
                shell.anim.sel.clear();
                after_change(ui, shell);
            }
        }
        _ => {}
    }
}

/// How many effects the current slide has.
fn effect_count(shell: &mut Shell) -> usize {
    shell
        .active_slides()
        .map_or(0, |tab| tab.view.animation_pane().len())
}

fn add(ui: &AppWindow, shell: &mut Shell, preset: usize, options: Option<Options>) {
    let Some(preset) = CATALOGUE.get(preset) else {
        return;
    };
    let by_paragraph = shell.anim.by_paragraph;
    let before = effect_count(shell);
    let Some(tab) = shell.active_slides() else {
        return;
    };
    let mut spec = AddEffect::new(preset.key);
    spec.by_paragraph = by_paragraph;
    if let Some(options) = options {
        spec.options = options;
    }
    let added = tab.view.add_effect(&spec);
    if added == 0 {
        return;
    }
    // The new rows are the selection.
    let st = &mut shell.anim;
    st.sel = (before..before + added).collect();
    st.anchor = before;
    st.head = before + added - 1;
    st.count = before + added;
    st.shown = None;
    after_change(ui, shell);
}

fn change(ui: &AppWindow, shell: &mut Shell, preset: usize) {
    let (Some(preset), [row]) = (CATALOGUE.get(preset), shell.anim.sel.as_slice()) else {
        return;
    };
    let (key, row) = (preset.key, *row);
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if tab.view.replace_effect(row, key) {
        shell.anim.shown = None;
        after_change(ui, shell);
    }
}

fn direction(ui: &AppWindow, shell: &mut Shell, k: usize) {
    let [row] = shell.anim.sel.as_slice() else {
        return;
    };
    let row = *row;
    let Some(tab) = shell.active_slides() else {
        return;
    };
    let Some(preset) = tab
        .view
        .animation_pane()
        .get(row)
        .and_then(|i| i.preset_key)
        .and_then(by_key)
    else {
        return;
    };
    let Some(sub) = preset.subtypes.get(k) else {
        return;
    };
    if tab.view.set_effect_subtype(row, sub.value) {
        shell.anim.shown = None;
        after_change(ui, shell);
    }
}

fn move_selected(ui: &AppWindow, shell: &mut Shell, to: Move) {
    let [row] = shell.anim.sel.as_slice() else {
        return;
    };
    let row = *row;
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if let Some(now) = tab.view.move_effect(row, to) {
        let st = &mut shell.anim;
        st.sel = vec![now];
        st.anchor = now;
        st.head = now;
        st.shown = None;
        after_change(ui, shell);
    }
}

fn set_start(ui: &AppWindow, shell: &mut Shell, index: i32) {
    let [row] = shell.anim.sel.as_slice() else {
        return;
    };
    let row = *row;
    let start = match index {
        0 => Start::OnClick,
        1 => Start::WithPrevious,
        2 => Start::AfterPrevious,
        _ => return,
    };
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if tab.view.is_composing() || tab.view.is_presenting() {
        return;
    }
    if tab.view.set_effect_start(row, start) {
        shell.anim.shown = None;
        after_change(ui, shell);
    }
}

/// A number typed in the pane (0 the duration, 1 the delay), taken with
/// Return or when the field loses the keyboard. A wrong value stays in the
/// field and the pane says what is allowed.
fn commit(ui: &AppWindow, shell: &mut Shell, field: i32, typed: &str) {
    let text = i18n_anim::text(shell.language);
    let [row] = shell.anim.sel.as_slice() else {
        return;
    };
    let row = *row;
    let form = ui.global::<AnimForm>();
    let (min, max) = if field == 0 {
        (
            f64::from(MIN_EFFECT_MS) / 1000.0,
            f64::from(MAX_EFFECT_MS) / 1000.0,
        )
    } else {
        (0.0, f64::from(MAX_DELAY_MS) / 1000.0)
    };
    let Some(ms) = parse_seconds(typed, min, max) else {
        let message = i18n::fill(
            &i18n::fill(
                text.field_error,
                "min",
                &seconds_text((min * 1000.0) as u32),
            ),
            "max",
            &seconds_text((max * 1000.0) as u32),
        );
        form.set_problem(message.into());
        return;
    };
    form.set_problem(SharedString::new());
    let Some(tab) = shell.active_slides() else {
        return;
    };
    if tab.view.is_composing() || tab.view.is_presenting() {
        return;
    }
    let changed = if field == 0 {
        tab.view.set_effect_duration(row, ms)
    } else {
        tab.view.set_effect_delay(row, ms)
    };
    if changed {
        shell.anim.shown = None;
        after_change(ui, shell);
    } else {
        // Nothing to change: the field shows the value as it is.
        shell.anim.shown = None;
        super::refresh_viewer(ui, shell);
    }
}

// --- Rows: clicks and keys ---

/// Select the rows of `[from, to]` ... as the keys and clicks do, then the
/// shapes of the rows on the slide.
fn select_rows(ui: &AppWindow, shell: &mut Shell, sel: Vec<usize>, anchor: usize, head: usize) {
    let Some(tab) = shell.active_slides() else {
        return;
    };
    let infos = tab.view.animation_pane();
    let mut sel: Vec<usize> = sel.into_iter().filter(|&i| i < infos.len()).collect();
    sel.sort_unstable();
    sel.dedup();
    if !tab.view.is_composing() && !tab.view.is_presenting() {
        let mut shapes: Vec<usize> = sel
            .iter()
            .filter_map(|&i| infos.get(i).and_then(|i| i.shape_index))
            .collect();
        shapes.sort_unstable();
        shapes.dedup();
        if !shapes.is_empty() {
            tab.view.select_shapes(&shapes);
        }
    }
    let seen = tab.view.selection().clone();
    let st = &mut shell.anim;
    st.sel = sel;
    st.anchor = anchor;
    st.head = head;
    st.seen = Some(seen);
    st.shown = None;
    after_change(ui, shell);
}

fn click_row(ui: &AppWindow, shell: &mut Shell, row: i32, shift: bool, primary: bool) {
    if slides_composing(shell) {
        return;
    }
    let row = row.max(0) as usize;
    let st = &shell.anim;
    let (sel, anchor) = if shift {
        let (a, b) = (st.anchor.min(row), st.anchor.max(row));
        ((a..=b).collect(), st.anchor)
    } else if primary {
        let mut sel = st.sel.clone();
        if let Some(at) = sel.iter().position(|&i| i == row) {
            sel.remove(at);
        } else {
            sel.push(row);
        }
        (sel, row)
    } else {
        (vec![row], row)
    };
    select_rows(ui, shell, sel, anchor, row);
}

/// A key while the list of the pane has the keyboard: Up and Down move the
/// selection (Shift extends it), Delete and Backspace take the selected
/// rows away, Cmd+A selects all.
fn key(ui: &AppWindow, shell: &mut Shell, text: &str, shift: bool, primary: bool) {
    use slint::platform::Key;
    if slides_composing(shell) {
        return;
    }
    let is = |key: Key| text.chars().eq(std::iter::once(char::from(key)));
    let count = effect_count(shell);
    if count == 0 {
        return;
    }
    let st = &shell.anim;
    if is(Key::UpArrow) || is(Key::DownArrow) {
        let head = if is(Key::UpArrow) {
            st.head.saturating_sub(1)
        } else {
            (st.head + 1).min(count - 1)
        };
        let head = head.min(count - 1);
        let (sel, anchor) = if shift {
            let (a, b) = (st.anchor.min(head), st.anchor.max(head));
            ((a..=b).collect(), st.anchor)
        } else {
            (vec![head], head)
        };
        select_rows(ui, shell, sel, anchor, head);
    } else if is(Key::Delete) || is(Key::Backspace) {
        menu(ui, shell, REMOVE_ROWS);
    } else if primary && (text == "a" || text == "A") {
        select_rows(ui, shell, (0..count).collect(), 0, count - 1);
    }
}

// --- The preview ---

fn preview(ui: &AppWindow, shell: &mut Shell) {
    let count = effect_count(shell);
    let rows: Vec<usize> = if shell.anim.sel.is_empty() {
        (0..count).collect()
    } else {
        shell.anim.sel.clone()
    };
    slides_show::start_preview(ui, shell, &rows);
}
