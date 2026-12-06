//! The windows of a workbook's data commands: conditional formats (the
//! highlight, top/bottom and manage rules windows), data validation, the
//! sort window with its levels, the filter condition windows, and the
//! question a warning or information alert asks.
//!
//! They all use the one form dialog of the presentation tab (`SlideForm`
//! and `slide_form.slint`): the window draws rows and reports what was typed
//! or chosen, this module keeps the rows' values, checks them when OK is
//! pressed and carries them out on the tab (`office/data.rs`), each as one
//! step of undo. A value that is wrong keeps the dialog open and is said in
//! it. The menus (`data_menu.slint`) call [`command`].

use std::cell::RefCell;
use std::rc::Rc;

use aster_sheets::cond::{Compare, Dxf, IconFamily, Kind, Period, Rule, TextTest};
use aster_sheets::cond_edit::{
    self, BAR_COLORS, CondRefusal, Highlight, ICON_SETS, Ranking, RuleId, RuleInfo, SCALES,
    operand_text, rgb,
};
use aster_sheets::filter::{ColumnRule, Condition, DateFilter, FilterOp};
use aster_sheets::sort::{SortLevel, SortOptions};
use aster_sheets::validation::{Allow, ListSource, Operator};
use aster_sheets::{CellRange, ErrorStyle, Validation};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use aster_shell::i18n::{self, Language};
use aster_shell::i18n_data::DataStrings;
use aster_shell::office::{self, ColumnKind, ManageOp, SheetTab, SortSetup};
use aster_shell::tabs::TabId;

use super::slides_form::{Kind as RowKind, Row};
use super::{AppWindow, DataMenu, FormRow, Shell, SlideForm};

/// The windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Form {
    /// A highlight cells rule: its place in the menu.
    Highlight(usize),
    /// A top/bottom rule: its place in the menu.
    Ranking(usize),
    Manage,
    Validation,
    /// A warning or information alert asks whether to keep the entry.
    Alert(ErrorStyle),
    Sort,
    /// A condition filter of a column.
    Filter(u32, ColumnKind),
    Top10(u32),
}

/// A window that is open.
pub(crate) struct Open {
    tab: TabId,
    form: Form,
    rows: Vec<Row>,
    /// A rule being edited (the highlight and top/bottom windows).
    edit: Option<RuleId>,
    /// The rules the manage window lists.
    rules: Vec<RuleInfo>,
    /// What the sort window opened with.
    setup: Option<SortSetup>,
    /// What the manage window showed as the cells of the rule picked.
    applies: String,
}

/// The kinds of highlight rule, in the order of the menu.
const HIGHLIGHT_COMPARES: [Option<Compare>; 7] = [
    Some(Compare::Greater),
    Some(Compare::Less),
    Some(Compare::Between),
    Some(Compare::Equal),
    None,
    None,
    None,
];

const ALLOWS: [Allow; 8] = [
    Allow::Any,
    Allow::Whole,
    Allow::Decimal,
    Allow::List,
    Allow::Date,
    Allow::Time,
    Allow::Length,
    Allow::Custom,
];

const STYLES: [ErrorStyle; 3] = [
    ErrorStyle::Stop,
    ErrorStyle::Warning,
    ErrorStyle::Information,
];

fn texts(shell: &Shell) -> &'static DataStrings {
    shell.language.data_strings()
}

fn owned(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

fn title_of(text: &str) -> String {
    text.trim_end_matches('…').to_owned()
}

// --- The words of the menus ---

/// Put the words of the data menu and the filter list into the window.
pub(crate) fn install_text(ui: &AppWindow, language: Language) {
    let d = language.data_strings();
    let m = ui.global::<DataMenu>();
    m.set_t_cond(d.menu_cond.into());
    m.set_t_highlight(d.cond_highlight.into());
    m.set_t_top(d.cond_top.into());
    m.set_t_bars(d.cond_bars.into());
    m.set_t_scales(d.cond_scales.into());
    m.set_t_icons(d.cond_icons.into());
    m.set_t_clear(d.cond_clear.into());
    m.set_t_clear_selection(d.cond_clear_selection.into());
    m.set_t_clear_sheet(d.cond_clear_sheet.into());
    m.set_t_manage(d.cond_manage.into());
    m.set_t_validation(d.menu_validation.into());
    m.set_t_circle(d.validation_circle.into());
    m.set_t_clear_circles(d.validation_clear_circles.into());
    m.set_t_sort(d.menu_sort.into());
    m.set_t_filter_clear(d.filter_clear.into());
    m.set_t_filter_reapply(d.filter_reapply.into());
    m.set_t_filter_top(d.filter_top.into());
    m.set_t_filter_above(d.filter_above.into());
    m.set_t_filter_below(d.filter_below.into());
    m.set_t_filter_clear_column(d.filter_clear_column.into());
    let model = |items: Vec<String>| {
        ModelRc::new(VecModel::from(
            items
                .into_iter()
                .map(SharedString::from)
                .collect::<Vec<_>>(),
        ))
    };
    m.set_highlight(model(owned(&d.hl)));
    m.set_top(model(owned(&d.top)));
    m.set_bars(model(owned(&d.bar_colors)));
    m.set_scales(model(
        SCALES
            .iter()
            .map(|scale| format!("{} {}", scale_name(d, scale), d.scale_word))
            .collect(),
    ));
    m.set_icons(model(
        ICON_SETS.iter().map(|set| icon_name(d, *set)).collect(),
    ));
    set_list_kind(ui, d, ColumnKind::Number);
}

fn set_list_kind(ui: &AppWindow, d: &DataStrings, kind: ColumnKind) {
    let m = ui.global::<DataMenu>();
    m.set_list_kind(match kind {
        ColumnKind::Number => 0,
        ColumnKind::Text => 1,
        ColumnKind::Date => 2,
    });
    m.set_t_filter_conditions(
        match kind {
            ColumnKind::Number => d.filter_number,
            ColumnKind::Text => d.filter_text,
            ColumnKind::Date => d.filter_date,
        }
        .into(),
    );
}

/// What the menus may do now, from the workbook in front.
pub(crate) fn sync(ui: &AppWindow, tab: &SheetTab) {
    let m = ui.global::<DataMenu>();
    m.set_filter_on(tab.view.sheet().is_some_and(|s| s.auto_filter.is_some()));
    m.set_filter_active(tab.filter_is_active());
    m.set_circles(!tab.view.circles().is_empty());
}

fn colour_word(d: &DataStrings, color: [u8; 4]) -> String {
    let value = (u32::from(color[0]) << 16) | (u32::from(color[1]) << 8) | u32::from(color[2]);
    let index = match value {
        0x63BE7B | 0x63C384 => Some(0),
        0xFFEB84 | 0xFFEF9C => Some(1),
        0xF8696B => Some(2),
        0xFCFCFF => Some(3),
        0x5A8AC6 => Some(4),
        _ => None,
    };
    index.map_or_else(|| format!("#{value:06X}"), |i| d.colours[i].to_owned())
}

/// A colour scale named from its highest value down, as Excel does.
fn scale_name(d: &DataStrings, scale: &cond_edit::ScalePreset) -> String {
    let mut names = vec![colour_word(d, rgb(scale.high))];
    if let Some(middle) = scale.middle {
        names.push(colour_word(d, rgb(middle)));
    }
    names.push(colour_word(d, rgb(scale.low)));
    names.join("-")
}

fn icon_name(d: &DataStrings, set: aster_sheets::cond::IconSet) -> String {
    let family = match set.family {
        IconFamily::Arrows => 0,
        IconFamily::ArrowsGray => 1,
        IconFamily::TrafficLights => 2,
        IconFamily::TrafficLightsRimmed => 3,
        IconFamily::RedToBlack => 4,
        IconFamily::Signs => 5,
        IconFamily::Symbols => 6,
        IconFamily::SymbolsPlain => 7,
        IconFamily::Flags => 8,
        IconFamily::Stars => 9,
        IconFamily::Triangles => 10,
        IconFamily::Quarters => 11,
        IconFamily::Boxes => 12,
        IconFamily::Rating => 13,
    };
    format!("{} {}", set.count, d.icon_families[family])
}

// --- Showing a form ---

fn show(ui: &AppWindow, shell: &mut Shell, title: &str, open: Open) {
    // The input method stops composing, as for any dialog.
    shell.leave_active_document();
    super::stop_platform_composition(ui);
    let form = ui.global::<SlideForm>();
    let rows: Vec<FormRow> = open.rows.iter().map(Row::to_window).collect();
    form.set_title(title.into());
    form.set_rows(ModelRc::new(VecModel::from(rows)));
    form.set_problem(SharedString::new());
    let first = open
        .rows
        .iter()
        .position(|row| row.kind == RowKind::Field && !row.disabled)
        .map_or(-1, |i| i as i32);
    form.set_focus_row(first);
    form.set_open(true);
    shell.data_form = Some(open);
}

fn push(ui: &AppWindow, open: &Open, index: usize) {
    let rows = ui.global::<SlideForm>().get_rows();
    if let Some(row) = open.rows.get(index) {
        rows.set_row_data(index, row.to_window());
    }
}

fn problem(ui: &AppWindow, text: String) {
    ui.global::<SlideForm>().set_problem(text.into());
}

fn close(ui: &AppWindow, shell: &mut Shell) {
    shell.data_form = None;
    let form = ui.global::<SlideForm>();
    form.set_open(false);
    form.set_problem(SharedString::new());
    form.set_rows(ModelRc::new(VecModel::<FormRow>::default()));
}

/// The commands of the data menu and the filter list.
pub(crate) fn command(ui: &AppWindow, shell: &mut Shell, group: i32, index: i32) {
    let language = shell.language.tag();
    let d = texts(shell);
    let index = index.max(0) as usize;
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    // Nothing is done under a composition: the input method keeps the keys.
    if tab.view.is_composing() {
        return;
    }
    let mut changes = if tab.view.is_editing() {
        tab.commit(language)
    } else {
        Vec::new()
    };
    tab.recalc(&changes);
    let mut done = false;
    match group {
        0 => return open_highlight(ui, shell, index, None),
        1 => return open_ranking(ui, shell, index, None),
        2..=4 => {
            let kind = match group {
                2 => cond_edit::data_bar(rgb(BAR_COLORS[index.min(5)])),
                3 => SCALES[index.min(11)].kind(),
                _ => cond_edit::icon_set(ICON_SETS[index.min(19)]),
            };
            done = true;
            if let Err(refusal) = tab.add_cond_rule(kind, None) {
                tab.refusal = Some(office::Refusal::Data(refusal_text(d, refusal)));
            }
        }
        5 => {
            tab.clear_cond_rules(index == 1);
            done = true;
        }
        6 => return open_manage(ui, shell),
        7 => return open_validation(ui, shell),
        8 => {
            let count = tab.circle_invalid();
            let text = if count == 0 {
                d.n_none_invalid.to_owned()
            } else {
                i18n::fill(d.n_circled, "count", &count.to_string())
            };
            tab.refusal = Some(office::Refusal::Data(text));
            done = true;
        }
        9 => {
            tab.clear_circles();
            done = true;
        }
        10 => return open_sort(ui, shell),
        11 => {
            tab.clear_filter_conditions();
            done = true;
        }
        12 => {
            tab.reapply_filter();
            done = true;
        }
        13 => return filter_item(ui, shell, index),
        _ => {}
    }
    if done {
        finish(ui, shell, std::mem::take(&mut changes));
    }
}

fn finish(ui: &AppWindow, shell: &mut Shell, changes: Vec<aster_sheets::Change>) {
    if shell.sync_modified() {
        super::refresh_tabs(ui, shell);
    }
    super::after_sheet_change(ui, shell, changes);
}

fn refusal_text(d: &DataStrings, refusal: CondRefusal) -> String {
    match refusal {
        CondRefusal::TooMany => d.n_too_many,
        CondRefusal::Missing => d.n_missing,
        CondRefusal::Pinned => d.n_pinned,
        CondRefusal::NoRange => d.n_missing,
    }
    .to_owned()
}

// --- Highlight cells and top/bottom rules ---

/// The rows that choose the look, and the custom look's fields.
fn look_rows(d: &DataStrings, dxf: Option<&Dxf>) -> Vec<Row> {
    let preset = dxf.and_then(|dxf| {
        cond_edit::Preset::ALL
            .iter()
            .position(|preset| preset.dxf() == *dxf)
    });
    let custom = dxf.is_some() && preset.is_none();
    let hex = |color: Option<[u8; 4]>| {
        color.map_or_else(String::new, |c| {
            format!("{:02X}{:02X}{:02X}", c[0], c[1], c[2])
        })
    };
    let mut fill = Row::field(d.f_fill, dxf.map_or_else(String::new, |x| hex(x.fill)));
    let mut font = Row::field(
        d.f_font,
        dxf.map_or_else(String::new, |x| hex(x.font_color)),
    );
    fill.disabled = !custom;
    font.disabled = !custom;
    vec![
        Row::chips(
            d.f_look,
            owned(&d.looks),
            preset.map_or(if custom { 6 } else { 0 }, |p| p as i32),
        ),
        fill,
        font,
        Row::check(
            d.f_bold,
            i32::from(dxf.is_some_and(|x| x.bold == Some(true))),
        ),
        Row::check(
            d.f_italic,
            i32::from(dxf.is_some_and(|x| x.italic == Some(true))),
        ),
    ]
}

/// The look the window's last five rows chose.
fn read_look(d: &DataStrings, rows: &[Row]) -> Result<Dxf, String> {
    let base = rows.len().saturating_sub(5);
    let choice = rows[base].selected.max(0) as usize;
    if choice < cond_edit::Preset::ALL.len() {
        return Ok(cond_edit::Preset::ALL[choice].dxf());
    }
    let colour = |index: usize, label: &str| -> Result<Option<[u8; 4]>, String> {
        let text = rows[index].text.trim().trim_start_matches('#');
        if text.is_empty() {
            return Ok(None);
        }
        if text.len() == 6
            && let Ok(value) = u32::from_str_radix(text, 16)
        {
            return Ok(Some(rgb(value)));
        }
        Err(i18n::fill(d.err_colour, "field", label))
    };
    let dxf = Dxf {
        fill: colour(base + 1, d.f_fill)?,
        font_color: colour(base + 2, d.f_font)?,
        bold: (rows[base + 3].state == 1).then_some(true),
        italic: (rows[base + 4].state == 1).then_some(true),
        ..Dxf::default()
    };
    if dxf == Dxf::default() {
        return Err(i18n::fill(d.err_value, "field", &title_of(d.looks[6])));
    }
    Ok(dxf)
}

fn open_highlight(ui: &AppWindow, shell: &mut Shell, index: usize, edit: Option<RuleId>) {
    let d = texts(shell);
    let index = index.min(6);
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    let old = edit.and_then(|id| {
        tab.cond_rule_list(true)
            .into_iter()
            .find(|info| info.id == id)
            .map(|info| info.rule)
    });
    let active = tab
        .view
        .sheet()
        .and_then(|s| s.cell(tab.view.selected()))
        .map(|c| tab.view.workbook().input_text(c))
        .unwrap_or_default();
    let mut rows = vec![Row::note(d.hl_notes[index])];
    let (first, second, dxf) = match old.as_ref().map(|r| (&r.kind, r.dxf.as_ref())) {
        Some((Kind::CellIs { first, second, .. }, dxf)) => (
            operand_text(first),
            second.as_deref().map_or_else(String::new, operand_text),
            dxf,
        ),
        Some((Kind::Text { text, .. }, dxf)) => (text.to_string(), String::new(), dxf),
        Some((_, dxf)) => (String::new(), String::new(), dxf),
        None => (active, String::new(), None),
    };
    match index {
        0 | 1 | 3 => rows.push(Row::field(d.f_value, first)),
        2 => {
            rows.push(Row::field(d.f_min, first));
            rows.push(Row::field(d.f_max, second));
        }
        4 => rows.push(Row::field(d.f_text, first)),
        5 => {
            let at = match old.as_ref().map(|r| &r.kind) {
                Some(Kind::TimePeriod(p)) => Period::ALL.iter().position(|q| q == p),
                _ => None,
            };
            rows.push(Row::chips(
                d.f_period,
                owned(&d.periods),
                at.unwrap_or(1) as i32,
            ));
        }
        _ => {
            let unique = matches!(
                old.as_ref().map(|r| &r.kind),
                Some(Kind::Duplicates { unique: true })
            );
            rows.push(Row::chips(
                d.f_value,
                owned(&d.dup_kinds),
                i32::from(unique),
            ));
        }
    }
    rows.extend(look_rows(d, dxf.map(|x| &**x)));
    let open = Open {
        tab: id,
        form: Form::Highlight(index),
        rows,
        edit,
        rules: Vec::new(),
        setup: None,
        applies: String::new(),
    };
    show(ui, shell, &title_of(d.hl[index]), open);
}

fn open_ranking(ui: &AppWindow, shell: &mut Shell, index: usize, edit: Option<RuleId>) {
    let d = texts(shell);
    let index = index.min(5);
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    let old = edit.and_then(|id| {
        tab.cond_rule_list(true)
            .into_iter()
            .find(|info| info.id == id)
            .map(|info| info.rule)
    });
    let count = match old.as_ref().map(|r| &r.kind) {
        Some(Kind::Top { rank, .. }) => rank.to_string(),
        _ => "10".to_owned(),
    };
    let mut rows = Vec::new();
    if index < 4 {
        rows.push(Row::field(d.f_count, count));
    }
    rows.extend(look_rows(d, old.as_ref().and_then(|r| r.dxf.as_deref())));
    let open = Open {
        tab: id,
        form: Form::Ranking(index),
        rows,
        edit,
        rules: Vec::new(),
        setup: None,
        applies: String::new(),
    };
    show(ui, shell, &title_of(d.top[index]), open);
}

/// The rule a highlight or top/bottom window makes.
fn read_rule(d: &DataStrings, open: &Open) -> Result<Rule, String> {
    let text = |i: usize| open.rows[i].text.trim().to_owned();
    let need = |i: usize, label: &str| -> Result<String, String> {
        let value = text(i);
        if value.is_empty() {
            Err(i18n::fill(d.err_value, "field", label))
        } else {
            Ok(value)
        }
    };
    let kind = match open.form {
        Form::Highlight(index) => {
            let highlight = match HIGHLIGHT_COMPARES[index] {
                Some(Compare::Between) => {
                    Highlight::Compare(Compare::Between, need(1, d.f_min)?, Some(need(2, d.f_max)?))
                }
                Some(op) => Highlight::Compare(op, need(1, d.f_value)?, None),
                None if index == 4 => Highlight::Text(need(1, d.f_text)?),
                None if index == 5 => {
                    let at = open.rows[1].selected.max(0) as usize;
                    Highlight::Dates(Period::ALL[at.min(Period::ALL.len() - 1)])
                }
                None => Highlight::Duplicates {
                    unique: open.rows[1].selected == 1,
                },
            };
            highlight
                .kind()
                .ok_or_else(|| i18n::fill(d.err_value, "field", d.f_value))?
        }
        Form::Ranking(index) => {
            let number = if index < 4 {
                let value = text(0);
                match value.parse::<u32>() {
                    Ok(n) if (1..=1000).contains(&n) && (index % 2 == 0 || n <= 100) => n,
                    _ => {
                        let max = if index % 2 == 0 { 1000 } else { 100 };
                        let text = i18n::fill(d.err_count, "field", d.f_count);
                        return Err(i18n::fill(&text, "max", &max.to_string()));
                    }
                }
            } else {
                0
            };
            match index {
                0 => Ranking::Top(number),
                1 => Ranking::TopPercent(number),
                2 => Ranking::Bottom(number),
                3 => Ranking::BottomPercent(number),
                4 => Ranking::Above,
                _ => Ranking::Below,
            }
            .kind()
        }
        _ => return Err(String::new()),
    };
    Ok(Rule::new(kind, Some(read_look(d, &open.rows)?)))
}

// --- Manage rules ---

/// What a rule says in the list.
fn describe(d: &DataStrings, info: &RuleInfo) -> String {
    let rule = &info.rule;
    let what = if rule.is_pinned() {
        d.d_other.to_owned()
    } else {
        match &rule.kind {
            Kind::CellIs { op, first, second } => {
                let name = match op {
                    Compare::Between => d.ops[0],
                    Compare::NotBetween => d.ops[1],
                    Compare::Equal => d.ops[2],
                    Compare::NotEqual => d.ops[3],
                    Compare::Greater => d.ops[4],
                    Compare::Less => d.ops[5],
                    Compare::GreaterEqual => d.ops[6],
                    Compare::LessEqual => d.ops[7],
                };
                match second {
                    Some(second) => {
                        let text = i18n::fill(d.d_between, "op", name);
                        let text = i18n::fill(&text, "a", &operand_text(first));
                        i18n::fill(&text, "b", &operand_text(second))
                    }
                    None => {
                        let text = i18n::fill(d.d_value, "op", name);
                        i18n::fill(&text, "a", &operand_text(first))
                    }
                }
            }
            Kind::Expression(formula) => i18n::fill(d.d_formula, "formula", formula),
            Kind::Text { test, text } => {
                let at = match test {
                    TextTest::Contains => 0,
                    TextTest::NotContains => 1,
                    TextTest::Begins => 2,
                    TextTest::Ends => 3,
                };
                i18n::fill(d.d_text[at], "text", text)
            }
            Kind::Blanks(true) => d.d_blanks.to_owned(),
            Kind::Blanks(false) => d.d_no_blanks.to_owned(),
            Kind::Errors(true) => d.d_errors.to_owned(),
            Kind::Errors(false) => d.d_no_errors.to_owned(),
            Kind::Duplicates { unique: false } => d.d_dup.to_owned(),
            Kind::Duplicates { unique: true } => d.d_unique.to_owned(),
            Kind::Top {
                rank,
                percent,
                bottom,
            } => {
                let text = match (bottom, percent) {
                    (false, false) => d.d_top,
                    (false, true) => d.d_top_pct,
                    (true, false) => d.d_bottom,
                    (true, true) => d.d_bottom_pct,
                };
                i18n::fill(text, "n", &rank.to_string())
            }
            Kind::Average { above: true, .. } => d.d_above.to_owned(),
            Kind::Average { above: false, .. } => d.d_below.to_owned(),
            Kind::ColorScale(stops) => {
                let mut names: Vec<String> = stops
                    .iter()
                    .map(|(_, color)| colour_word(d, *color))
                    .collect();
                names.reverse();
                i18n::fill(d.d_scale, "name", &names.join("-"))
            }
            Kind::DataBar { .. } => d.d_bar.to_owned(),
            Kind::IconSet { set, .. } => i18n::fill(d.d_icons, "name", &icon_name(d, *set)),
            Kind::TimePeriod(period) => {
                let at = Period::ALL.iter().position(|p| p == period).unwrap_or(0);
                i18n::fill(d.d_dates, "period", d.periods[at])
            }
            Kind::Unsupported(_) => d.d_other.to_owned(),
        }
    };
    let ranges: Vec<String> = info.ranges.iter().map(|r| r.to_string()).collect();
    format!("{what}  [{}]", ranges.join(","))
}

fn ranges_text(info: &RuleInfo) -> String {
    let ranges: Vec<String> = info.ranges.iter().map(|r| r.to_string()).collect();
    ranges.join(",")
}

fn open_manage(ui: &AppWindow, shell: &mut Shell) {
    let d = texts(shell);
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    let rules = tab.cond_rule_list(false);
    let mut open = Open {
        tab: id,
        form: Form::Manage,
        rows: Vec::new(),
        edit: None,
        rules,
        setup: None,
        applies: String::new(),
    };
    open.rows = vec![
        Row::chips(d.manage_scope, owned(&d.scopes), 0),
        Row::list(d.manage_rules, Vec::new(), -1),
        Row::chips(d.manage_title, owned(&d.manage_actions), -1),
        Row::field(d.manage_applies, ""),
        Row::check(d.manage_stop, 0),
    ];
    // The actions have their own label: the window's title says the rest.
    open.rows[2].label = String::new();
    let first = if open.rules.is_empty() { -1 } else { 0 };
    fill_manage(d, &mut open, first);
    show(ui, shell, d.manage_title, open);
}

/// The list and the fields under it, for the rule at `picked` of the list.
fn fill_manage(d: &DataStrings, open: &mut Open, picked: i32) {
    let options: Vec<String> = open.rules.iter().map(|info| describe(d, info)).collect();
    let picked = if open.rules.is_empty() {
        -1
    } else {
        picked.clamp(0, open.rules.len() as i32 - 1)
    };
    open.rows[1].label = if open.rules.is_empty() {
        d.manage_empty.to_owned()
    } else {
        d.manage_rules.to_owned()
    };
    open.rows[1].options = options;
    open.rows[1].selected = picked;
    let rule = usize::try_from(picked).ok().and_then(|i| open.rules.get(i));
    open.applies = rule.map_or_else(String::new, ranges_text);
    open.rows[3].text = open.applies.clone();
    open.rows[3].disabled = rule.is_none();
    open.rows[4].state = i32::from(rule.is_some_and(|r| r.rule.stop_if_true));
    open.rows[2].selected = -1;
}

fn refresh_manage(ui: &AppWindow, shell: &mut Shell, picked: i32) {
    let d = texts(shell);
    let Some(mut open) = shell.data_form.take() else {
        return;
    };
    let whole = open.rows[0].selected == 1;
    if let Some(tab) = shell.active_sheet() {
        open.rules = tab.cond_rule_list(whole);
    }
    fill_manage(d, &mut open, picked);
    for i in 0..open.rows.len() {
        push(ui, &open, i);
    }
    shell.data_form = Some(open);
}

fn manage_action(ui: &AppWindow, shell: &mut Shell, choice: usize) {
    let d = texts(shell);
    let Some(open) = shell.data_form.as_ref() else {
        return;
    };
    let picked = open.rows[1].selected;
    let Some(info) = usize::try_from(picked).ok().and_then(|i| open.rules.get(i)) else {
        return;
    };
    let id = info.id;
    let kept = info.rule.stop_if_true;
    let _ = kept;
    if choice == 3 {
        return edit_rule(ui, shell, id);
    }
    let op = match choice {
        0 => ManageOp::Move(id, true),
        1 => ManageOp::Move(id, false),
        _ => ManageOp::Delete(id),
    };
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    let result = tab.manage_cond_rule(op);
    let moved_to = if choice == 2 {
        picked
    } else {
        // Follow the rule: its place in the new order.
        let whole = shell
            .data_form
            .as_ref()
            .is_some_and(|o| o.rows[0].selected == 1);
        shell
            .active_sheet()
            .and_then(|tab| tab.cond_rule_list(whole).iter().position(|i| i.id == id))
            .map_or(picked, |p| p as i32)
    };
    match result {
        Ok(_) => {
            refresh_manage(ui, shell, moved_to);
            problem(ui, String::new());
        }
        Err(refusal) => problem(ui, refusal_text(d, refusal)),
    }
    let (mods, _) = (shell.sync_modified(), ());
    if mods {
        super::refresh_tabs(ui, shell);
    }
    super::present(ui, shell);
}

/// Edit the rule at `id` in the window of its kind.
fn edit_rule(ui: &AppWindow, shell: &mut Shell, id: RuleId) {
    let d = texts(shell);
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    let Some(rule) = tab
        .cond_rule_list(true)
        .into_iter()
        .find(|info| info.id == id)
        .map(|info| info.rule)
    else {
        return problem(ui, d.n_missing.to_owned());
    };
    let form = if rule.is_pinned() {
        None
    } else {
        match &rule.kind {
            Kind::CellIs { op, .. } => HIGHLIGHT_COMPARES
                .iter()
                .position(|c| *c == Some(*op))
                .map(|i| (true, i)),
            Kind::Text {
                test: TextTest::Contains,
                ..
            } => Some((true, 4)),
            Kind::TimePeriod(_) => Some((true, 5)),
            Kind::Duplicates { .. } => Some((true, 6)),
            Kind::Top {
                percent, bottom, ..
            } => Some((false, usize::from(*bottom) * 2 + usize::from(*percent))),
            Kind::Average {
                above,
                equal: false,
                std_dev: 0,
            } => Some((false, if *above { 4 } else { 5 })),
            _ => None,
        }
    };
    let Some((highlight, index)) = form else {
        return problem(ui, d.n_pinned.to_owned());
    };
    close(ui, shell);
    if highlight {
        open_highlight(ui, shell, index, Some(id));
    } else {
        open_ranking(ui, shell, index, Some(id));
    }
}

fn apply_manage(shell: &mut Shell, open: &Open) -> Result<bool, String> {
    let d = texts(shell);
    let Some(info) = usize::try_from(open.rows[1].selected)
        .ok()
        .and_then(|i| open.rules.get(i))
    else {
        return Ok(false);
    };
    let text = open.rows[3].text.trim();
    if text == open.applies {
        return Ok(false);
    }
    let mut ranges = Vec::new();
    for part in text.split([',', '，', ';']) {
        let part = part.trim().replace('$', "");
        match CellRange::parse(&part) {
            Some(range) => ranges.push(range),
            None => return Err(i18n::fill(d.err_range, "field", d.manage_applies)),
        }
    }
    let Some(tab) = shell.active_sheet() else {
        return Ok(false);
    };
    tab.manage_cond_rule(ManageOp::Ranges(info.id, ranges))
        .map_err(|refusal| refusal_text(d, refusal))
}

// --- Data validation ---

fn open_validation(ui: &AppWindow, shell: &mut Shell) {
    let d = texts(shell);
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    let (rule, mixed) = tab.validation_setup();
    let allow = ALLOWS.iter().position(|a| *a == rule.allow).unwrap_or(0);
    let operator = Operator::ALL
        .iter()
        .position(|o| *o == rule.operator)
        .unwrap_or(0);
    let (first, second) = match (&rule.allow, &rule.source) {
        (Allow::List, ListSource::Items(items)) => (items.join(","), String::new()),
        (Allow::List, ListSource::Formula(formula)) => (format!("={formula}"), String::new()),
        _ => (rule.first.clone(), rule.second.clone()),
    };
    let style = STYLES.iter().position(|s| *s == rule.style).unwrap_or(0);
    let rows = vec![
        Row::note(if mixed { d.v_mixed } else { "" }),
        Row::chips(d.v_allow, owned(&d.allows), allow as i32),
        Row::chips(d.v_operator, owned(&d.ops), operator as i32),
        Row::field(d.v_value, first),
        Row::field(d.v_max, second),
        Row::check(d.v_ignore_blank, i32::from(rule.allow_blank)),
        Row::check(d.v_arrow, i32::from(rule.show_arrow)),
        Row::note(d.v_sect_input),
        Row::check(d.v_show_input, i32::from(rule.show_input)),
        Row::field(d.v_input_title, rule.input_title),
        Row::field(d.v_input_message, rule.input),
        Row::note(d.v_sect_error),
        Row::check(d.v_show_error, i32::from(rule.show_error)),
        Row::chips(d.v_style, owned(&d.styles), style as i32),
        Row::field(d.v_error_title, rule.error_title),
        Row::field(d.v_error_message, rule.error),
        Row::check(d.v_clear_all, 0),
    ];
    let mut open = Open {
        tab: id,
        form: Form::Validation,
        rows,
        edit: None,
        rules: Vec::new(),
        setup: None,
        applies: String::new(),
    };
    validation_labels(d, &mut open.rows);
    show(ui, shell, d.v_title, open);
}

/// The labels and the greying of the limit fields for what is allowed.
fn validation_labels(d: &DataStrings, rows: &mut [Row]) {
    let allow = ALLOWS[rows[1].selected.clamp(0, 7) as usize];
    let operator = Operator::ALL[rows[2].selected.clamp(0, 7) as usize];
    let (first, second, second_on) = if allow.compares() {
        if operator.two() {
            (d.v_min, d.v_max, true)
        } else {
            (d.v_value, d.v_max, false)
        }
    } else if allow == Allow::List {
        (d.v_source, d.v_max, false)
    } else if allow == Allow::Custom {
        (d.v_formula, d.v_max, false)
    } else {
        (d.v_value, d.v_max, false)
    };
    rows[3].label = first.to_owned();
    rows[3].disabled = allow == Allow::Any;
    rows[4].label = second.to_owned();
    rows[4].disabled = !second_on;
    rows[5].state = rows[5].state.min(1);
    // Excel offers the in-cell arrow only for a list; the choice is kept.
    rows[6].hidden = allow != Allow::List;
}

/// What a limit typed in the window is in the file: a date or time is its
/// number, anything else (a number, a reference, a formula) as typed.
fn limit_text(text: &str, allow: Allow, reading: &aster_sheets::input::Reading) -> String {
    let text = text.trim().trim_start_matches('=').trim();
    if text.parse::<f64>().is_ok() || !matches!(allow, Allow::Date | Allow::Time) {
        return text.to_owned();
    }
    match aster_sheets::input::read(text, reading).0 {
        aster_sheets::input::Entry::Value(aster_sheets::Value::Number(n)) => {
            if n.fract() == 0.0 {
                format!("{n:.0}")
            } else {
                format!("{n}")
            }
        }
        _ => text.to_owned(),
    }
}

fn apply_validation(shell: &mut Shell, open: &Open) -> Result<bool, String> {
    let d = texts(shell);
    let language = shell.language.tag();
    let rows = &open.rows;
    let Some(tab) = shell.active_sheet() else {
        return Ok(false);
    };
    if rows[16].state == 1 {
        return Ok(tab.set_validation(None));
    }
    let allow = ALLOWS[rows[1].selected.clamp(0, 7) as usize];
    let operator = Operator::ALL[rows[2].selected.clamp(0, 7) as usize];
    let reading = tab.reading(language);
    let need = |text: &str, label: &str| -> Result<String, String> {
        if text.trim().is_empty() {
            Err(i18n::fill(d.err_value, "field", label))
        } else {
            Ok(text.trim().to_owned())
        }
    };
    let mut rule = Validation {
        allow,
        operator,
        allow_blank: rows[5].state == 1,
        show_arrow: rows[6].state == 1,
        show_input: rows[8].state == 1,
        input_title: rows[9].text.clone(),
        input: rows[10].text.clone(),
        show_error: rows[12].state == 1,
        style: STYLES[rows[13].selected.clamp(0, 2) as usize],
        error_title: rows[14].text.clone(),
        error: rows[15].text.clone(),
        ..Validation::default()
    };
    if allow.compares() {
        let one = if operator.two() { d.v_min } else { d.v_value };
        rule.first = limit_text(&need(&rows[3].text, one)?, allow, &reading);
        if operator.two() {
            rule.second = limit_text(&need(&rows[4].text, d.v_max)?, allow, &reading);
        }
    } else if allow == Allow::List {
        let text = need(&rows[3].text, d.v_source)?;
        rule.source = match text.strip_prefix('=') {
            Some(formula) => ListSource::Formula(formula.trim().to_owned()),
            None => ListSource::Items(
                text.split([',', '，'])
                    .map(|item| item.trim().to_owned())
                    .filter(|item| !item.is_empty())
                    .collect(),
            ),
        };
    } else if allow == Allow::Custom {
        rule.first = need(&rows[3].text, d.v_formula)?
            .trim_start_matches('=')
            .to_owned();
    }
    Ok(tab.set_validation(Some(rule)))
}

fn validation_chose(ui: &AppWindow, shell: &mut Shell, index: usize) {
    let d = texts(shell);
    let Some(mut open) = shell.data_form.take() else {
        return;
    };
    if index == 1 || index == 2 {
        validation_labels(d, &mut open.rows);
        for i in [3, 4, 6] {
            push(ui, &open, i);
        }
    }
    shell.data_form = Some(open);
}

// --- Sorting ---

fn open_sort(ui: &AppWindow, shell: &mut Shell) {
    let d = texts(shell);
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    let setup = tab.sort_setup();
    let key = aster_sheets::column_name(tab.view.selected().col);
    let mut rows = vec![
        Row::note(if setup.expand.is_some() {
            d.s_expand_note
        } else {
            ""
        }),
        Row::chips(
            "",
            if setup.expand.is_some() {
                owned(&d.s_expand)
            } else {
                Vec::new()
            },
            0,
        ),
        Row::check(d.s_header, i32::from(setup.header)),
        Row::check(d.s_case, 0),
        Row::check(d.s_by_row, 0),
    ];
    for level in 0..3 {
        let label = i18n::fill(d.s_key, "n", &(level + 1).to_string());
        rows.push(Row::field(
            label,
            if level == 0 { key.as_str() } else { "" },
        ));
        rows.push(Row::chips("", owned(&d.s_orders), 0));
    }
    let open = Open {
        tab: id,
        form: Form::Sort,
        rows,
        edit: None,
        rules: Vec::new(),
        setup: Some(setup),
        applies: String::new(),
    };
    show(ui, shell, d.s_title, open);
}

/// The column or row a sort level's text names, by index.
fn sort_key(
    tab: &SheetTab,
    range: CellRange,
    header: bool,
    by_row: bool,
    text: &str,
) -> Option<u32> {
    let text = text.trim();
    if by_row {
        let row: u32 = text.parse().ok()?;
        let row = row.checked_sub(1)?;
        return (range.first.row..=range.last.row)
            .contains(&row)
            .then_some(row);
    }
    let in_range = |col: u32| (range.first.col..=range.last.col).contains(&col);
    if let Some(col) = aster_sheets::address::column_index(text).filter(|c| in_range(*c))
        && text.chars().all(|c| c.is_ascii_alphabetic())
    {
        return Some(col);
    }
    if header {
        return (range.first.col..=range.last.col).find(|col| {
            tab.header_text(range, *col)
                .is_some_and(|name| name.trim().eq_ignore_ascii_case(text))
        });
    }
    None
}

fn apply_sort(shell: &mut Shell, open: &Open) -> Result<Vec<aster_sheets::Change>, String> {
    let d = texts(shell);
    let Some(setup) = open.setup.clone() else {
        return Ok(Vec::new());
    };
    let rows = &open.rows;
    let expand = setup.expand.filter(|_| rows[1].selected == 0);
    let range = expand.unwrap_or(setup.range);
    let header = rows[2].state == 1;
    let options = SortOptions {
        case_sensitive: rows[3].state == 1,
        by_row: rows[4].state == 1,
    };
    let Some(tab) = shell.active_sheet() else {
        return Ok(Vec::new());
    };
    let mut levels: Vec<SortLevel> = Vec::new();
    for level in 0..3 {
        let text = rows[5 + level * 2].text.trim();
        if text.is_empty() {
            continue;
        }
        let Some(key) = sort_key(tab, range, header, options.by_row, text) else {
            return Err(if options.by_row {
                i18n::fill(d.s_err_row, "n", &(level + 1).to_string())
            } else {
                i18n::fill(d.s_err_key, "key", text)
            });
        };
        if levels.iter().any(|l| l.key == key) {
            return Err(i18n::fill(d.s_err_dup, "key", text));
        }
        let order = rows[6 + level * 2].selected.max(0);
        levels.push(SortLevel {
            key,
            descending: order == 1,
            custom: match order {
                2 => Some(owned(&d.weekdays)),
                3 => Some(owned(&d.months)),
                _ => None,
            },
        });
    }
    if levels.is_empty() {
        return Err(d.s_err_none.to_owned());
    }
    match tab.sort_by_levels(range, header, &levels, options) {
        Ok(changes) => Ok(changes),
        Err(refusal) => {
            tab.refusal = Some(refusal);
            Ok(Vec::new())
        }
    }
}

// --- Filter conditions ---

fn filter_item(ui: &AppWindow, shell: &mut Shell, item: usize) {
    let Some(list) = shell.filter_list.take() else {
        return;
    };
    let col = list.col;
    let d = texts(shell);
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    match item {
        0 => {
            let kind = tab.column_kind(col);
            open_filter(ui, shell, col, kind);
        }
        1 => open_top10(ui, shell, col),
        4 => {
            tab.filter_column(col, None);
            finish(ui, shell, Vec::new());
        }
        _ => {
            tab.filter_by_rule(col, Some(ColumnRule::Average { above: item == 2 }));
            finish(ui, shell, Vec::new());
        }
    }
    let _ = d;
}

/// The comparison a window row stands for, and the value typed.
fn condition_at(index: usize, value: &str) -> Condition {
    const PLAIN: [FilterOp; 6] = [
        FilterOp::Equal,
        FilterOp::NotEqual,
        FilterOp::Greater,
        FilterOp::GreaterEqual,
        FilterOp::Less,
        FilterOp::LessEqual,
    ];
    if index < 6 {
        return Condition {
            op: PLAIN[index],
            value: value.to_owned(),
        };
    }
    let escaped: String = value
        .chars()
        .flat_map(|c| {
            if matches!(c, '~' | '*' | '?') {
                vec!['~', c]
            } else {
                vec![c]
            }
        })
        .collect();
    let (op, value) = match index - 6 {
        0 => (FilterOp::Equal, format!("{escaped}*")),
        1 => (FilterOp::NotEqual, format!("{escaped}*")),
        2 => (FilterOp::Equal, format!("*{escaped}")),
        3 => (FilterOp::NotEqual, format!("*{escaped}")),
        4 => (FilterOp::Equal, format!("*{escaped}*")),
        _ => (FilterOp::NotEqual, format!("*{escaped}*")),
    };
    Condition { op, value }
}

/// The row and the text a condition shows as in the window.
fn row_of_condition(condition: &Condition) -> (usize, String) {
    let value = condition.value.as_str();
    let plain = |op: FilterOp| match op {
        FilterOp::Equal => 0,
        FilterOp::NotEqual => 1,
        FilterOp::Greater => 2,
        FilterOp::GreaterEqual => 3,
        FilterOp::Less => 4,
        FilterOp::LessEqual => 5,
    };
    let unescape = |text: &str| -> Option<String> {
        let mut out = String::new();
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            match c {
                '~' => out.push(chars.next()?),
                '*' | '?' => return None,
                c => out.push(c),
            }
        }
        Some(out)
    };
    if matches!(condition.op, FilterOp::Equal | FilterOp::NotEqual) && value.contains('*') {
        let not = usize::from(condition.op == FilterOp::NotEqual);
        let starts = value.starts_with('*');
        let ends = value.ends_with('*') && !value.ends_with("~*");
        let inner = value
            .strip_prefix('*')
            .unwrap_or(value)
            .strip_suffix('*')
            .unwrap_or(value.strip_prefix('*').unwrap_or(value));
        if let Some(text) = unescape(inner) {
            let base = match (starts, ends) {
                (false, true) => Some(6),
                (true, false) => Some(8),
                (true, true) => Some(10),
                _ => None,
            };
            if let Some(base) = base {
                return (base + not, text);
            }
        }
    }
    (plain(condition.op), value.to_owned())
}

fn open_filter(ui: &AppWindow, shell: &mut Shell, col: u32, kind: ColumnKind) {
    let d = texts(shell);
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    let old = tab.filter_rule(col);
    let (rows, title) = if kind == ColumnKind::Date {
        let at = match &old {
            Some(ColumnRule::Dates(filter)) => DateFilter::ALL.iter().position(|f| f == filter),
            _ => None,
        };
        (
            vec![Row::chips(
                d.fl_date,
                owned(&d.date_filters),
                at.map_or(-1, |a| a as i32),
            )],
            title_of(d.filter_date),
        )
    } else {
        let text = kind == ColumnKind::Text;
        let ops: Vec<String> = d.fops[..if text { 12 } else { 6 }]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        let mut none_ops = vec![d.fl_none.to_owned()];
        none_ops.extend(ops.iter().cloned());
        let (first, second) = match &old {
            Some(ColumnRule::Custom { first, second }) => (
                Some(row_of_condition(first)),
                second
                    .as_ref()
                    .map(|(and, condition)| (*and, row_of_condition(condition))),
            ),
            _ => (None, None),
        };
        let (op1, value1) = first.unwrap_or((0, String::new()));
        let (join, op2, value2) = second.map_or((true, 0, String::new()), |(and, (op, value))| {
            (and, op + 1, value)
        });
        (
            vec![
                Row::note(if text { d.fl_wild } else { "" }),
                Row::chips(d.fl_op1, ops, op1.min(if text { 11 } else { 5 }) as i32),
                Row::field(d.f_value, value1),
                Row::chips(
                    d.fl_join,
                    vec![d.fl_and.to_owned(), d.fl_or.to_owned()],
                    i32::from(!join),
                ),
                Row::chips(
                    d.fl_op2,
                    none_ops,
                    op2.min(if text { 12 } else { 6 }) as i32,
                ),
                Row::field(d.f_value, value2),
            ],
            title_of(if text { d.filter_text } else { d.filter_number }),
        )
    };
    let open = Open {
        tab: id,
        form: Form::Filter(col, kind),
        rows,
        edit: None,
        rules: Vec::new(),
        setup: None,
        applies: String::new(),
    };
    show(ui, shell, &title, open);
}

fn apply_filter(
    shell: &mut Shell,
    open: &Open,
    col: u32,
    kind: ColumnKind,
) -> Result<bool, String> {
    let d = texts(shell);
    let rows = &open.rows;
    let rule = if kind == ColumnKind::Date {
        let Some(filter) = usize::try_from(rows[0].selected)
            .ok()
            .and_then(|i| DateFilter::ALL.get(i))
        else {
            return Err(i18n::fill(d.err_value, "field", d.fl_date));
        };
        ColumnRule::Dates(*filter)
    } else {
        let numbers = kind == ColumnKind::Number;
        let value = |i: usize, label: &str| -> Result<String, String> {
            let text = rows[i].text.trim().to_owned();
            if text.is_empty() {
                return Err(i18n::fill(d.err_value, "field", label));
            }
            if numbers && text.parse::<f64>().is_err() {
                return Err(i18n::fill(d.err_number, "field", label));
            }
            Ok(text)
        };
        let first = condition_at(rows[1].selected.max(0) as usize, &value(2, d.fl_op1)?);
        let second = match rows[4].selected {
            n if n > 0 => Some((
                rows[3].selected == 0,
                condition_at(n as usize - 1, &value(5, d.fl_op2)?),
            )),
            _ => None,
        };
        ColumnRule::Custom { first, second }
    };
    let Some(tab) = shell.active_sheet() else {
        return Ok(false);
    };
    Ok(tab.filter_by_rule(col, Some(rule)))
}

fn open_top10(ui: &AppWindow, shell: &mut Shell, col: u32) {
    let d = texts(shell);
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    let (top, percent, count) = match tab.filter_rule(col) {
        Some(ColumnRule::Top {
            top,
            percent,
            count,
        }) => (top, percent, format!("{count}")),
        _ => (true, false, "10".to_owned()),
    };
    let rows = vec![
        Row::chips(d.filter_top, owned(&d.ft_show), i32::from(!top)),
        Row::field(d.f_count, count),
        Row::chips("", owned(&d.ft_unit), i32::from(percent)),
    ];
    let open = Open {
        tab: id,
        form: Form::Top10(col),
        rows,
        edit: None,
        rules: Vec::new(),
        setup: None,
        applies: String::new(),
    };
    show(ui, shell, &title_of(d.filter_top), open);
}

fn apply_top10(shell: &mut Shell, open: &Open, col: u32) -> Result<bool, String> {
    let d = texts(shell);
    let percent = open.rows[2].selected == 1;
    let max = if percent { 100 } else { 500 };
    let count = match open.rows[1].text.trim().parse::<u32>() {
        Ok(n) if (1..=max).contains(&n) => n,
        _ => {
            let text = i18n::fill(d.err_count, "field", d.f_count);
            return Err(i18n::fill(&text, "max", &max.to_string()));
        }
    };
    let rule = ColumnRule::Top {
        top: open.rows[0].selected != 1,
        percent,
        count: f64::from(count),
    };
    let Some(tab) = shell.active_sheet() else {
        return Ok(false);
    };
    Ok(tab.filter_by_rule(col, Some(rule)))
}

// --- The alert that asks ---

/// A warning or information alert is waiting: ask whether to keep the entry.
pub(crate) fn ask_alert(ui: &AppWindow, shell: &mut Shell) {
    let d = texts(shell);
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    let Some(alert) = tab.alert.take() else {
        return;
    };
    if shell.data_form.is_some() {
        return;
    }
    let choices = if alert.style == ErrorStyle::Warning {
        owned(&d.a_warning)
    } else {
        owned(&d.a_info)
    };
    let message = if alert.message.is_empty() {
        d.a_default
    } else {
        alert.message.as_str()
    };
    let rows = vec![
        Row::note(message),
        Row::note(d.a_question),
        Row::chips("", choices, 0),
    ];
    let title = if alert.title.is_empty() {
        d.a_title.to_owned()
    } else {
        alert.title
    };
    let open = Open {
        tab: id,
        form: Form::Alert(alert.style),
        rows,
        edit: None,
        rules: Vec::new(),
        setup: None,
        applies: String::new(),
    };
    show(ui, shell, &title, open);
}

// --- What the form dialog reports ---

pub(crate) fn edited(shell: &mut Shell, index: usize, text: &str) {
    if let Some(row) = shell
        .data_form
        .as_mut()
        .and_then(|open| open.rows.get_mut(index))
    {
        row.text = text.to_owned();
    }
}

pub(crate) fn chose(ui: &AppWindow, shell: &mut Shell, index: usize, choice: i32) {
    let Some(open) = shell.data_form.as_mut() else {
        return;
    };
    let Some(row) = open.rows.get_mut(index) else {
        return;
    };
    row.selected = choice;
    push(ui, open, index);
    let form = open.form;
    match form {
        Form::Highlight(_) | Form::Ranking(_) => {
            // The custom look's fields are only for the custom look.
            let base = open.rows.len() - 5;
            if index == base {
                for i in [base + 1, base + 2] {
                    open.rows[i].disabled = choice != 6;
                    push(ui, open, i);
                }
            }
        }
        Form::Validation => validation_chose(ui, shell, index),
        Form::Manage => match index {
            0 => refresh_manage(ui, shell, 0),
            1 => refresh_manage(ui, shell, choice),
            2 => manage_action(ui, shell, choice.max(0) as usize),
            _ => {}
        },
        _ => {}
    }
}

pub(crate) fn toggled(ui: &AppWindow, shell: &mut Shell, index: usize) {
    let Some(open) = shell.data_form.as_mut() else {
        return;
    };
    let Some(row) = open.rows.get_mut(index) else {
        return;
    };
    row.state = if row.state == 1 { 0 } else { 1 };
    push(ui, open, index);
    // Stop if true acts at once, as every action of the manage window does.
    if open.form == Form::Manage && index == 4 {
        let stop = open.rows[4].state == 1;
        let picked = open.rows[1].selected;
        let id = usize::try_from(picked)
            .ok()
            .and_then(|i| open.rules.get(i))
            .map(|info| info.id);
        if let (Some(id), Some(tab)) = (id, shell.active_sheet()) {
            let _ = tab.manage_cond_rule(ManageOp::Stop(id, stop));
            refresh_manage(ui, shell, picked);
            super::present(ui, shell);
        }
    }
}

pub(crate) fn accept(ui: &AppWindow, shell: &mut Shell) {
    let Some(open) = shell.data_form.take() else {
        close(ui, shell);
        return;
    };
    let d = texts(shell);
    let active = shell.tabs.active_id() == Some(open.tab);
    let language = shell.language.tag();
    let result: Result<Vec<aster_sheets::Change>, String> = if !active {
        Ok(Vec::new())
    } else {
        match open.form {
            Form::Highlight(_) | Form::Ranking(_) => read_rule(d, &open).and_then(|rule| {
                let Some(tab) = shell.active_sheet() else {
                    return Ok(Vec::new());
                };
                let result = match open.edit {
                    Some(id) => {
                        let stop = tab
                            .cond_rule_list(true)
                            .into_iter()
                            .find(|info| info.id == id)
                            .is_some_and(|info| info.rule.stop_if_true);
                        let mut rule = rule;
                        rule.stop_if_true = stop;
                        tab.manage_cond_rule(ManageOp::Replace(id, Box::new(rule)))
                            .map(|_| ())
                    }
                    None => {
                        let kind = rule.kind.clone();
                        tab.add_cond_rule(kind, rule.dxf.as_deref().cloned())
                    }
                };
                result
                    .map(|()| Vec::new())
                    .map_err(|refusal| refusal_text(d, refusal))
            }),
            Form::Manage => apply_manage(shell, &open).map(|_| Vec::new()),
            Form::Validation => apply_validation(shell, &open).map(|_| Vec::new()),
            Form::Sort => apply_sort(shell, &open),
            Form::Filter(col, kind) => apply_filter(shell, &open, col, kind).map(|_| Vec::new()),
            Form::Top10(col) => apply_top10(shell, &open, col).map(|_| Vec::new()),
            Form::Alert(style) => {
                let choice = open.rows[2].selected.max(0);
                let Some(tab) = shell.active_sheet() else {
                    return close(ui, shell);
                };
                let keep = choice == 0;
                let back = (style == ErrorStyle::Warning && choice == 2)
                    || (style == ErrorStyle::Information && choice == 1);
                let changes = if keep {
                    tab.commit(language)
                } else {
                    Vec::new()
                };
                if back {
                    tab.view.cancel_edit();
                }
                Ok(changes)
            }
        }
    };
    match result {
        Ok(changes) => {
            close(ui, shell);
            finish(ui, shell, changes);
            ui.invoke_focus_document();
        }
        Err(text) => {
            problem(ui, text);
            shell.data_form = Some(open);
        }
    }
}

pub(crate) fn cancel(ui: &AppWindow, shell: &mut Shell) {
    // Escape on a question about an entry puts the old value back, as
    // Excel's Cancel does.
    if let Some(open) = &shell.data_form
        && matches!(open.form, Form::Alert(_))
        && let Some(tab) = shell.active_sheet()
    {
        tab.view.cancel_edit();
    }
    close(ui, shell);
    super::present(ui, shell);
    ui.invoke_focus_document();
}

/// Connect the window's callbacks to the shell.
pub(crate) fn wire(ui: &AppWindow, shell: &Rc<RefCell<Shell>>) {
    let (shell, weak) = (shell.clone(), ui.as_weak());
    ui.global::<DataMenu>().on_command(move |group, index| {
        if let (Some(ui), Ok(mut shell)) = (weak.upgrade(), shell.try_borrow_mut()) {
            command(&ui, &mut shell, group, index);
        }
    });
}

/// The filter list of `col` opened: which condition items it offers and
/// whether the column is filtered now.
pub(crate) fn list_opened(ui: &AppWindow, shell: &mut Shell, col: u32) {
    let d = texts(shell);
    let Some(tab) = shell.active_sheet() else {
        return;
    };
    let kind = tab.column_kind(col);
    let filtered = tab
        .view
        .sheet()
        .and_then(|s| s.auto_filter.as_ref())
        .is_some_and(|f| {
            f.columns.contains_key(&col) || f.rules.contains_key(&col) || f.others.contains(&col)
        });
    set_list_kind(ui, d, kind);
    ui.global::<DataMenu>().set_list_filtered(filtered);
}

#[cfg(test)]
mod arrow_tests {
    use super::*;

    #[test]
    fn the_dropdown_arrow_choice_is_offered_for_a_list_only_and_kept() {
        let d = Language::En.data_strings();
        let mut rows = vec![Row::default(); 17];
        rows[6] = Row::check(d.v_arrow, 1);
        for (index, allow) in ALLOWS.iter().enumerate() {
            rows[1].selected = index as i32;
            validation_labels(d, &mut rows);
            assert_eq!(rows[6].hidden, *allow != Allow::List, "{allow:?}");
            // A hidden row is shown as an empty note, its state is kept.
            let shown = rows[6].to_window();
            assert_eq!(shown.kind == 4, rows[6].hidden);
            assert_eq!(rows[6].state, 1);
        }
    }
}
