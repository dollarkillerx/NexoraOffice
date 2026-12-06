//! `edit_chart`: put a chart on a sheet, change one, or take it off.

use aster_sheets::chart::LegendPos;
use aster_sheets::chart_make::{AxisRole, ChartError, ChartKind, ChartStyle, TitleSet};
use aster_sheets::{CellRange, CellRef, Change};
use serde_json::{Map, Value, json};

use super::args;
use super::scene;
use crate::office::SheetTab;
use crate::sheet_objects::{ChartOp, ObjectError};

/// Columns and rows a chart covers when `place` is one cell.
const SIZE: (u32, u32) = (8, 15);

pub(super) fn kind_of(word: &str) -> Option<ChartKind> {
    Some(match word.to_ascii_lowercase().as_str() {
        "column" => ChartKind::Column,
        "stacked_column" => ChartKind::ColumnStacked,
        "bar" => ChartKind::Bar,
        "line" => ChartKind::Line,
        "pie" => ChartKind::Pie,
        "doughnut" => ChartKind::Doughnut,
        "area" => ChartKind::Area,
        "scatter" => ChartKind::Scatter,
        _ => return None,
    })
}

/// The word `type` uses for a kind.
pub(super) fn kind_word(kind: ChartKind) -> &'static str {
    match kind {
        ChartKind::Column => "column",
        ChartKind::ColumnStacked => "stacked_column",
        ChartKind::Bar => "bar",
        ChartKind::Line => "line",
        ChartKind::Pie => "pie",
        ChartKind::Doughnut => "doughnut",
        ChartKind::Area => "area",
        ChartKind::Scatter => "scatter",
    }
}

const KINDS: &[&str] = &[
    "column",
    "stacked_column",
    "bar",
    "line",
    "pie",
    "doughnut",
    "area",
    "scatter",
];

fn style_of(word: &str) -> Option<ChartStyle> {
    Some(match word {
        "colorful" => ChartStyle::Colorful,
        "shifted" => ChartStyle::ColorfulShifted,
        w => {
            let n: u8 = w.strip_prefix("mono")?.parse().ok()?;
            if !(1..=6).contains(&n) {
                return None;
            }
            ChartStyle::Mono(n - 1)
        }
    })
}

pub(super) fn problem(err: &ChartError) -> String {
    match err {
        ChartError::Empty => "there is nothing to plot: the cells are empty".to_owned(),
        ChartError::NoNumbers => "the cells hold no numbers to plot".to_owned(),
        ChartError::TooManySeries => "there are more series than a chart holds".to_owned(),
        ChartError::BadRange => {
            "`data` is not a range of cells like A1:C6, or areas like A1:A13,C1:C13".to_owned()
        }
        ChartError::AreasDoNotLineUp => "the areas of `data` do not line up: give areas with the same rows (series in columns, like A1:A13,C1:D13) or the same columns (series in rows), and a `series_in` that fits".to_owned(),
        ChartError::UnknownSheet(name) => format!("the data names a sheet that is not here: {name:?}"),
        ChartError::NewStyle => {
            "this chart is of a newer kind (waterfall, histogram ...): it can be moved and deleted, not changed here".to_owned()
        }
        ChartError::Parts(parts) => format!(
            "the chart has parts that would be lost when saved ({}); change it in the spreadsheet app",
            parts.join(", ")
        ),
        ChartError::Irregular => "the chart's cells do not form one block that can be named".to_owned(),
        ChartError::NoAxes => "this chart has no axes (a pie or doughnut), so no axis titles".to_owned(),
    }
}

fn object_problem(err: &ObjectError) -> String {
    match err {
        ObjectError::Chart(err) => problem(err),
        ObjectError::NothingSelected | ObjectError::NotAChart => "that is not a chart".to_owned(),
        ObjectError::Composing => "the user is typing; try again in a moment".to_owned(),
        ObjectError::BadPicture | ObjectError::NothingToPaste => {
            "the picture or chart command was not carried out".to_owned()
        }
    }
}

/// `data` as one or several areas, `A1:A13,C1:C13` or `Sheet2!A1:C6`: the
/// sheet (the one called by default) and the areas, which must all be on
/// the same sheet.
fn data_areas(
    tab: &SheetTab,
    text: &str,
    default: usize,
) -> Result<(usize, Vec<CellRange>), String> {
    let (mut quoted, mut start) = (false, 0usize);
    let mut parts = Vec::new();
    for (i, c) in text.char_indices() {
        match c {
            '\'' => quoted = !quoted,
            ',' if !quoted => {
                parts.push(&text[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    if parts.len() > 32 {
        return Err("`data` names more than 32 areas".to_owned());
    }
    let mut sheet = None;
    let mut areas = Vec::new();
    for part in parts {
        // Without a sheet of its own an area is on the sheet of the others.
        let named = part.contains('!');
        let (here, range) = data_range(tab, part, default)?;
        if named {
            if sheet.is_some_and(|s| s != here) {
                return Err("the areas of `data` must all be on one sheet".to_owned());
            }
            sheet = Some(here);
        }
        areas.push(range);
    }
    Ok((sheet.unwrap_or(default), areas))
}

/// `Sheet2!A1:C6` or `A1:C6`: the sheet (the one called by default) and the
/// cells.
fn data_range(tab: &SheetTab, text: &str, default: usize) -> Result<(usize, CellRange), String> {
    let text = text.trim();
    let (sheet, cells) = match text.rsplit_once('!') {
        Some((name, cells)) => {
            let name = name.trim().trim_matches('\'').replace("''", "'");
            let index = tab
                .view
                .workbook()
                .sheets
                .iter()
                .position(|s| s.name.eq_ignore_ascii_case(&name))
                .ok_or_else(|| format!("no sheet named {name:?} in `data`"))?;
            (index, cells)
        }
        None => (default, text),
    };
    let target = args::parse_target(cells)?;
    Ok((sheet, scene_cells(target)?))
}

fn scene_cells(target: args::Target) -> Result<CellRange, String> {
    scene::cells_only(target, "`data`")
}

fn place_range(a: &Value, data: CellRange, same_sheet: bool) -> Result<CellRange, String> {
    let (w, h) = SIZE;
    let clamp = |at: CellRef| CellRange::new(at, scene::at(at.row + h - 1, at.col + w - 1));
    match args::text(a, "place") {
        Some(text) => {
            let target = args::parse_target(text)?;
            let range = scene::cells_only(target, "`place`")?;
            Ok(if range.first == range.last {
                clamp(range.first)
            } else {
                range
            })
        }
        None => {
            let col = if same_sheet { data.last.col + 2 } else { 0 };
            Ok(clamp(scene::at(data.first.row, col)))
        }
    }
}

pub(super) fn run(tab: &mut SheetTab, a: &Value) -> Result<(String, Vec<Change>), String> {
    let op = args::word(a, "op", &["insert", "change", "delete"])?
        .ok_or("`op` is needed: insert, change or delete")?
        .to_ascii_lowercase();
    let sheet = super::sheet_index(tab, a)?;
    let scene = scene::begin(tab, sheet)?;
    if sheet != tab.view.sheet_index() {
        tab.view.set_sheet(sheet);
    }
    let mut extra = Map::new();
    match op.as_str() {
        "insert" => {
            let kind = args::word(a, "type", KINDS)?
                .and_then(kind_of)
                .ok_or_else(|| format!("`type` is needed: one of {}", KINDS.join(", ")))?;
            let data =
                args::text(a, "data").ok_or("`data` is needed: the cells to plot, like A1:C6")?;
            let (data_sheet, areas) = data_areas(tab, data, sheet)?;
            let reach = areas.iter().fold(areas[0], |all, area| all.union(area));
            let by_rows = args::word(a, "series_in", &["columns", "rows"])?
                .map(|w| w.eq_ignore_ascii_case("rows"));
            let place = place_range(a, reach, data_sheet == sheet)?;
            tab.insert_chart_placed(kind, "Chart", data_sheet, &areas, by_rows, place)
                .map_err(|e| object_problem(&e))?;
            // The options of the call apply to the new chart too.
            let index = tab.selected_object().ok_or("the chart was not made")?;
            options(tab, a, false)?;
            extra.insert("name".into(), json!(picture_name(tab, index)));
            extra.insert("place".into(), json!(place.to_string()));
        }
        "change" | "delete" => {
            let name = args::text(a, "name")
                .ok_or("`name` is needed: the chart's name from read_sheet")?;
            select_chart(tab, name)?;
            if op == "delete" {
                tab.delete_object().map_err(|e| object_problem(&e))?;
            } else {
                options(tab, a, true)?;
            }
            extra.insert("name".into(), json!(name));
        }
        _ => unreachable!(),
    }
    // The chart stays selected only while it exists; the cells are what the
    // person works on.
    tab.clear_object_selection();
    scene::finish(tab, scene, extra)
}

fn picture_name(tab: &SheetTab, index: usize) -> String {
    tab.view
        .sheet()
        .and_then(|s| s.pictures.get(index))
        .map_or_else(String::new, |p| p.name.clone())
}

fn select_chart(tab: &mut SheetTab, name: &str) -> Result<(), String> {
    let sheet = tab.view.sheet().ok_or("no sheet")?;
    let charts: Vec<&str> = sheet
        .pictures
        .iter()
        .filter(|p| p.chart.is_some())
        .map(|p| p.name.as_str())
        .collect();
    let index = sheet
        .pictures
        .iter()
        .position(|p| p.chart.is_some() && p.name.eq_ignore_ascii_case(name))
        .ok_or_else(|| {
            format!("no chart named {name:?} on this sheet; the charts are {charts:?}")
        })?;
    tab.view.select_object(Some(index));
    Ok(())
}

/// The changes a call asks of the selected chart, each its own command and
/// all joined into the call's one step by `finish`. `needed`: at least one.
fn options(tab: &mut SheetTab, a: &Value, needed: bool) -> Result<(), String> {
    let mut ops = Vec::new();
    if let Some(kind) = args::word(a, "type", KINDS)?.and_then(kind_of)
        && needed
    {
        ops.push(ChartOp::Kind(kind));
    }
    if let Some(data) = args::text(a, "data")
        && needed
    {
        ops.push(ChartOp::Data(data.to_owned()));
    }
    if let Some(w) = args::word(a, "series_in", &["columns", "rows"])?
        && needed
    {
        let by_rows = w.eq_ignore_ascii_case("rows");
        // Switching only when the direction is not already as asked.
        let current_rows = current_by_rows(tab);
        if current_rows != Some(by_rows) {
            ops.push(ChartOp::SwitchRowsColumns);
        }
    }
    if let Some(title) = args::text_or_empty(a, "title")? {
        ops.push(ChartOp::Title(if title.is_empty() {
            TitleSet::Off
        } else {
            TitleSet::Text(title.to_owned())
        }));
    }
    if let Some(w) = args::word(a, "legend", &["none", "right", "top", "bottom", "left"])? {
        ops.push(ChartOp::Legend(match w.to_ascii_lowercase().as_str() {
            "right" => Some(LegendPos::Right),
            "top" => Some(LegendPos::Top),
            "bottom" => Some(LegendPos::Bottom),
            "left" => Some(LegendPos::Left),
            _ => None,
        }));
    }
    if let Some(on) = args::flag(a, "data_labels")? {
        ops.push(ChartOp::DataLabels(on));
    }
    for (name, role) in [
        ("x_title", AxisRole::Horizontal),
        ("y_title", AxisRole::Vertical),
    ] {
        if let Some(text) = args::text_or_empty(a, name)? {
            ops.push(ChartOp::AxisTitle(
                role,
                (!text.is_empty()).then(|| text.to_owned()),
            ));
        }
    }
    if let Some(w) = args::text(a, "colors") {
        let style = style_of(&w.to_ascii_lowercase())
            .ok_or("`colors` must be one of colorful, shifted, mono1 to mono6")?;
        ops.push(ChartOp::Style(style));
    }
    if ops.is_empty() && needed {
        return Err("nothing to change: give type, data, series_in, title, legend, data_labels, x_title, y_title or colors".to_owned());
    }
    for op in ops {
        tab.change_chart(op).map_err(|e| object_problem(&e))?;
    }
    Ok(())
}

/// Whether the selected chart's series run along rows.
fn current_by_rows(tab: &SheetTab) -> Option<bool> {
    let index = tab.selected_object()?;
    let chart = tab.view.sheet()?.pictures.get(index)?.chart.clone()?;
    tab.view.workbook().chart_data(&chart).map(|d| d.by_rows)
}
