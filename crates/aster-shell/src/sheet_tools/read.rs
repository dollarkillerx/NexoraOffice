//! What `read_sheet` adds on request (`include`), and the workbook-wide
//! search: everything a tool can change that is not a cell's value, so
//! that the caller reads before it edits.

use std::collections::BTreeMap;

use aster_sheets::cond::{Kind, Period};
use aster_sheets::filter::{ColumnRule, DateFilter, FilterOp};
use aster_sheets::validation::{Allow, ErrorStyle, ListSource};
use aster_sheets::{CellRange, CellRef, Placement, Rgba, SheetKind, column_name};
use serde_json::{Map, Value, json};

use super::args;
use crate::office::SheetTab;

/// The most entries a part of the result lists.
const MAX_ITEMS: usize = 60;
/// The most cells looked at for formats.
const MAX_FORMAT_CELLS: usize = 200_000;
/// The most matches a search lists.
const MAX_FOUND: usize = 200;
/// The most cells a search looks at.
const MAX_SEARCHED: usize = 2_000_000;
const FOUND_CHARS: usize = 200;

pub(super) const PARTS: &[&str] = &[
    "formats", "merges", "objects", "rules", "filter", "layout", "comments", "links",
];

/// The parts asked for in `include`.
pub(super) fn parts(a: &Value) -> Result<Vec<&'static str>, String> {
    let Some(list) = a.get("include").filter(|v| !v.is_null()) else {
        return Ok(Vec::new());
    };
    let list = list.as_array().ok_or("`include` must be a list of words")?;
    let mut out = Vec::new();
    for item in list {
        let word = item.as_str().unwrap_or_default().to_ascii_lowercase();
        let part = PARTS
            .iter()
            .find(|p| **p == word)
            .ok_or_else(|| format!("`include` takes {}; got {item}", PARTS.join(", ")))?;
        if !out.contains(part) {
            out.push(*part);
        }
    }
    Ok(out)
}

pub(super) fn hex(c: Rgba) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

fn capped(items: Vec<Value>, what: &str, result: &mut Map<String, Value>) -> Value {
    let total = items.len();
    if total > MAX_ITEMS {
        result.insert(
            format!("{what}_note"),
            json!(format!("only the first {MAX_ITEMS} of {total} are listed")),
        );
    }
    Value::Array(items.into_iter().take(MAX_ITEMS).collect())
}

/// Add the parts to `result`. `range` is what was read (formats, merges
/// and the like are limited to it).
pub(super) fn add(
    tab: &SheetTab,
    sheet_index: usize,
    range: Option<CellRange>,
    parts: &[&str],
    result: &mut Map<String, Value>,
) {
    let workbook = tab.view.workbook();
    let sheet = &workbook.sheets[sheet_index];
    // Only the active sheet's view state (e.g. the day) is known to the tab;
    // everything below is the sheet's own data.
    let within = |r: &CellRange| range.is_none_or(|read| read.intersects(r));
    for part in parts {
        match *part {
            "formats" => {
                let value = formats(tab, sheet_index, range, result);
                result.insert("formats".into(), value);
            }
            "merges" => {
                let items: Vec<Value> = sheet
                    .merges
                    .iter()
                    .filter(|m| within(m))
                    .map(|m| json!(m.to_string()))
                    .collect();
                let value = capped(items, "merges", result);
                result.insert("merges".into(), value);
            }
            "objects" => {
                let items: Vec<Value> =
                    sheet.pictures.iter().map(|p| object_json(tab, p)).collect();
                let value = capped(items, "objects", result);
                result.insert("objects".into(), value);
            }
            "rules" => {
                let rules = rules(tab, sheet_index, result);
                result.insert("rules".into(), rules.0);
                result.insert("validation".into(), rules.1);
            }
            "filter" => {
                let value = sheet
                    .auto_filter
                    .as_ref()
                    .map_or(Value::Null, |f| filter(tab, sheet_index, f));
                result.insert("filter".into(), value);
            }
            "layout" => {
                let value = layout(tab, sheet_index);
                result.insert("layout".into(), value);
            }
            "comments" => {
                let items: Vec<Value> = sheet
                    .comments
                    .iter()
                    .filter(|(at, _)| range.is_none_or(|r| r.contains(**at)))
                    .map(|(at, c)| {
                        json!({"cell": at.to_string(), "text": c.text, "author": c.author,
                               "threaded": c.threaded})
                    })
                    .collect();
                let value = capped(items, "comments", result);
                result.insert("comments".into(), value);
            }
            "links" => {
                let items: Vec<Value> = sheet
                    .links()
                    .iter()
                    .filter(|l| within(&l.range))
                    .map(|l| {
                        let mut o = Map::new();
                        o.insert("range".into(), json!(l.range.to_string()));
                        if let Some(a) = &l.address {
                            // An address comes from the file: data.
                            o.insert("url".into(), json!(a));
                        }
                        if let Some(p) = &l.location {
                            o.insert("place".into(), json!(p));
                        }
                        Value::Object(o)
                    })
                    .collect();
                let value = capped(items, "links", result);
                result.insert("links".into(), value);
            }
            _ => {}
        }
    }
}

fn formats(
    tab: &SheetTab,
    sheet_index: usize,
    range: Option<CellRange>,
    result: &mut Map<String, Value>,
) -> Value {
    let workbook = tab.view.workbook();
    let sheet = &workbook.sheets[sheet_index];
    let Some(area) = range.or_else(|| sheet.used_range()) else {
        return json!([]);
    };
    let plain = workbook.style(0);
    // Cells by style, as their rows' runs.
    let mut by_style: BTreeMap<u32, BTreeMap<u32, Vec<u32>>> = BTreeMap::new();
    let mut seen = 0usize;
    for (at, cell) in sheet.cells_in(area) {
        seen += 1;
        if seen > MAX_FORMAT_CELLS {
            result.insert(
                "formats_note".into(),
                json!("only part of the cells were looked at"),
            );
            break;
        }
        if cell.style != 0 {
            by_style
                .entry(cell.style)
                .or_default()
                .entry(at.row)
                .or_default()
                .push(at.col);
        }
    }
    let mut out = Vec::new();
    for (style, rows) in by_style {
        let s = workbook.style(style);
        let mut look = Map::new();
        if s.format.code() != plain.format.code() {
            look.insert("number_format".into(), json!(s.format.code()));
        }
        if s.font.bold != plain.font.bold && s.font.bold {
            look.insert("bold".into(), json!(true));
        }
        if s.font.italic && !plain.font.italic {
            look.insert("italic".into(), json!(true));
        }
        if s.font.underline && !plain.font.underline {
            look.insert("underline".into(), json!(true));
        }
        if s.font.strike && !plain.font.strike {
            look.insert("strike".into(), json!(true));
        }
        if (s.font.size - plain.font.size).abs() > f32::EPSILON {
            look.insert("font_size".into(), json!(s.font.size));
        }
        if s.font.name != plain.font.name
            && let Some(name) = &s.font.name
        {
            look.insert("font".into(), json!(&**name));
        }
        if s.font.color != plain.font.color
            && let Some(c) = s.font.color
        {
            look.insert("font_color".into(), json!(hex(c)));
        }
        if s.fill != plain.fill
            && let Some(c) = s.fill
        {
            look.insert("fill".into(), json!(hex(c)));
        }
        if s.align != plain.align
            && let Some(a) = s.align
        {
            look.insert("align".into(), json!(format!("{a:?}").to_ascii_lowercase()));
        }
        if s.valign != plain.valign {
            look.insert(
                "valign".into(),
                json!(format!("{:?}", s.valign).to_ascii_lowercase()),
            );
        }
        if s.wrap && !plain.wrap {
            look.insert("wrap".into(), json!(true));
        }
        if s.indent != 0 {
            look.insert("indent".into(), json!(s.indent));
        }
        if s.rotation != 0 {
            look.insert("rotation".into(), json!(s.rotation));
        }
        let sides = [
            ("left", s.borders.left),
            ("right", s.borders.right),
            ("top", s.borders.top),
            ("bottom", s.borders.bottom),
        ];
        let borders: Map<String, Value> = sides
            .iter()
            .filter_map(|(n, l)| {
                l.map(|l| {
                    (
                        (*n).to_owned(),
                        json!(format!("{:?}", l.style).to_ascii_lowercase()),
                    )
                })
            })
            .collect();
        if !borders.is_empty() {
            look.insert("borders".into(), Value::Object(borders));
        }
        if look.is_empty() {
            continue;
        }
        look.insert("ranges".into(), json!(row_runs(&rows)));
        out.push(Value::Object(look));
    }
    capped(out, "formats", result)
}

/// Rows with the same column runs, joined: `B2:B6`.
fn row_runs(rows: &BTreeMap<u32, Vec<u32>>) -> Vec<String> {
    let mut runs: Vec<(u32, u32, u32, u32)> = Vec::new();
    for (row, cols) in rows {
        let mut cols = cols.clone();
        cols.sort_unstable();
        let mut i = 0;
        while i < cols.len() {
            let start = cols[i];
            let mut end = start;
            while i + 1 < cols.len() && cols[i + 1] == end + 1 {
                i += 1;
                end = cols[i];
            }
            i += 1;
            // Extend the run above when it has the same columns.
            if let Some(above) = runs
                .iter_mut()
                .find(|r| r.2 == start && r.3 == end && r.1 + 1 == *row)
            {
                above.1 = *row;
            } else {
                runs.push((*row, *row, start, end));
            }
        }
    }
    runs.into_iter()
        .take(MAX_ITEMS)
        .map(|(r0, r1, c0, c1)| {
            CellRange::new(CellRef::new(r0, c0), CellRef::new(r1, c1)).to_string()
        })
        .collect()
}

pub(super) fn object_json(tab: &SheetTab, picture: &aster_sheets::Picture) -> Value {
    let mut o = Map::new();
    o.insert("name".into(), json!(picture.name));
    o.insert(
        "kind".into(),
        json!(if picture.chart.is_some() {
            "chart"
        } else {
            "picture"
        }),
    );
    let place = match picture.placement {
        Placement::TwoCell { from, to } => Some(CellRange::new(
            from.cell,
            CellRef::new(
                to.cell.row.max(from.cell.row),
                to.cell.col.max(from.cell.col),
            ),
        )),
        Placement::OneCell { from, .. } => Some(CellRange::single(from.cell)),
        Placement::Absolute { .. } => None,
    };
    if let Some(place) = place {
        o.insert("place".into(), json!(place.to_string()));
    }
    if let Some(chart) = &picture.chart {
        if let Some(kind) = aster_sheets::chart_make::ChartKind::of(chart) {
            o.insert("type".into(), json!(super::chart::kind_word(kind)));
        }
        if let Some(title) = &chart.title {
            o.insert("title".into(), json!(title));
        }
        if let Some(data) = tab.view.workbook().chart_data_text(chart) {
            o.insert("data".into(), json!(data));
        }
    }
    Value::Object(o)
}

fn compare_word(op: aster_sheets::cond::Compare) -> String {
    format!("{op:?}").chars().fold(String::new(), |mut s, c| {
        if c.is_ascii_uppercase() && !s.is_empty() {
            s.push('_');
        }
        s.push(c.to_ascii_lowercase());
        s
    })
}

fn period_word(p: Period) -> &'static str {
    match p {
        Period::Yesterday => "yesterday",
        Period::Today => "today",
        Period::Tomorrow => "tomorrow",
        Period::Last7Days => "last_7_days",
        Period::LastWeek => "last_week",
        Period::ThisWeek => "this_week",
        Period::NextWeek => "next_week",
        Period::LastMonth => "last_month",
        Period::ThisMonth => "this_month",
        Period::NextMonth => "next_month",
    }
}

/// A conditional rule in the words `conditional_format` takes.
pub(super) fn rule_json(index: usize, info: &aster_sheets::cond_edit::RuleInfo) -> Value {
    let mut o = Map::new();
    o.insert("index".into(), json!(index));
    o.insert(
        "ranges".into(),
        json!(
            info.ranges
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        ),
    );
    match &info.rule.kind {
        Kind::CellIs { op, first, second } => {
            o.insert("kind".into(), json!("compare"));
            o.insert("test".into(), json!(compare_word(*op)));
            o.insert(
                "value".into(),
                json!(aster_sheets::cond_edit::operand_text(first)),
            );
            if let Some(second) = second {
                o.insert(
                    "value2".into(),
                    json!(aster_sheets::cond_edit::operand_text(second)),
                );
            }
        }
        Kind::Expression(f) => {
            o.insert("kind".into(), json!("formula"));
            o.insert("formula".into(), json!(format!("={f}")));
        }
        Kind::Text { test, text } => {
            o.insert("kind".into(), json!("text"));
            let word = match test {
                aster_sheets::cond::TextTest::Contains => "contains",
                aster_sheets::cond::TextTest::NotContains => "not_contains",
                aster_sheets::cond::TextTest::Begins => "begins_with",
                aster_sheets::cond::TextTest::Ends => "ends_with",
            };
            o.insert("test".into(), json!(word));
            o.insert("value".into(), json!(&**text));
        }
        Kind::Blanks(b) => {
            o.insert(
                "kind".into(),
                json!(if *b { "blanks" } else { "no_blanks" }),
            );
        }
        Kind::Errors(b) => {
            o.insert(
                "kind".into(),
                json!(if *b { "errors" } else { "no_errors" }),
            );
        }
        Kind::Duplicates { unique } => {
            o.insert("kind".into(), json!("duplicates"));
            o.insert("unique".into(), json!(unique));
        }
        Kind::Top {
            rank,
            percent,
            bottom,
        } => {
            o.insert("kind".into(), json!("rank"));
            o.insert("rank".into(), json!(rank));
            o.insert("bottom".into(), json!(bottom));
            o.insert("percent".into(), json!(percent));
        }
        Kind::Average { above, .. } => {
            o.insert("kind".into(), json!("average"));
            o.insert("above".into(), json!(above));
        }
        Kind::ColorScale(stops) => {
            o.insert("kind".into(), json!("color_scale"));
            o.insert(
                "colors".into(),
                json!(stops.iter().map(|(_, c)| hex(*c)).collect::<Vec<_>>()),
            );
        }
        Kind::DataBar { color, .. } => {
            o.insert("kind".into(), json!("data_bar"));
            o.insert("color".into(), json!(hex(*color)));
        }
        Kind::IconSet { set, .. } => {
            o.insert("kind".into(), json!("icon_set"));
            o.insert("icons".into(), json!(set.name()));
        }
        Kind::TimePeriod(p) => {
            o.insert("kind".into(), json!("dates"));
            o.insert("period".into(), json!(period_word(*p)));
        }
        Kind::Unsupported(what) => {
            o.insert("kind".into(), json!("other"));
            o.insert("detail".into(), json!(what));
        }
    }
    if let Some(dxf) = &info.rule.dxf {
        if let Some(c) = dxf.fill {
            o.insert("fill".into(), json!(hex(c)));
        }
        if let Some(c) = dxf.font_color {
            o.insert("font_color".into(), json!(hex(c)));
        }
        if dxf.bold == Some(true) {
            o.insert("bold".into(), json!(true));
        }
        if dxf.italic == Some(true) {
            o.insert("italic".into(), json!(true));
        }
    }
    if info.rule.stop_if_true {
        o.insert("stop_if_true".into(), json!(true));
    }
    Value::Object(o)
}

fn rules(tab: &SheetTab, sheet_index: usize, result: &mut Map<String, Value>) -> (Value, Value) {
    let sheet = &tab.view.workbook().sheets[sheet_index];
    // The numbers `conditional_format` deletes by are the list's, from the
    // top down; the list is the sheet's own, whichever sheet is in front.
    let list = sheet.cond_rules();
    let items: Vec<Value> = list
        .iter()
        .enumerate()
        .map(|(i, info)| rule_json(i + 1, info))
        .collect();
    let rules = capped(items, "rules", result);
    let items: Vec<Value> = sheet
        .validations
        .iter()
        .map(|v| {
            let mut o = Map::new();
            o.insert(
                "ranges".into(),
                json!(v.ranges.iter().map(ToString::to_string).collect::<Vec<_>>()),
            );
            o.insert("allow".into(), json!(allow_word(v.allow)));
            if matches!(v.allow, Allow::List) {
                match &v.source {
                    ListSource::Items(items) => o.insert("items".into(), json!(items)),
                    ListSource::Formula(f) => o.insert("source".into(), json!(format!("={f}"))),
                };
            } else if matches!(v.allow, Allow::Custom) {
                o.insert("formula".into(), json!(format!("={}", v.first)));
            } else if v.allow != Allow::Any {
                o.insert("operator".into(), json!(format!("{:?}", v.operator)));
                o.insert("value".into(), json!(v.first));
                if !v.second.is_empty() {
                    o.insert("value2".into(), json!(v.second));
                }
            }
            o.insert("allow_blank".into(), json!(v.allow_blank));
            o.insert(
                "alert".into(),
                json!(if !v.show_error {
                    "none"
                } else {
                    match v.style {
                        ErrorStyle::Stop => "stop",
                        ErrorStyle::Warning => "warning",
                        ErrorStyle::Information => "information",
                    }
                }),
            );
            if !v.error.is_empty() {
                o.insert("error".into(), json!(v.error));
            }
            if !v.input.is_empty() {
                o.insert("input".into(), json!(v.input));
            }
            Value::Object(o)
        })
        .collect();
    (rules, capped(items, "validation", result))
}

fn allow_word(a: Allow) -> &'static str {
    match a {
        Allow::Any => "any",
        Allow::Whole => "whole",
        Allow::Decimal => "decimal",
        Allow::List => "list",
        Allow::Date => "date",
        Allow::Time => "time",
        Allow::Length => "length",
        Allow::Custom => "custom",
    }
}

fn filter(tab: &SheetTab, sheet_index: usize, f: &aster_sheets::AutoFilter) -> Value {
    let _ = (tab, sheet_index);
    let mut columns = Vec::new();
    for (col, shown) in &f.columns {
        columns.push(json!({
            "column": column_name(*col),
            "values": shown.values,
            "blanks": shown.blanks,
        }));
    }
    for (col, rule) in &f.rules {
        let mut o = Map::new();
        o.insert("column".into(), json!(column_name(*col)));
        match rule {
            ColumnRule::Custom { first, second } => {
                o.insert("test".into(), json!(op_word(first.op)));
                o.insert("value".into(), json!(first.value));
                if let Some((and, c)) = second {
                    o.insert("test2".into(), json!(op_word(c.op)));
                    o.insert("value2".into(), json!(c.value));
                    o.insert("join".into(), json!(if *and { "and" } else { "or" }));
                }
            }
            ColumnRule::Top {
                top,
                percent,
                count,
            } => {
                o.insert(if *top { "top" } else { "bottom" }.into(), json!(count));
                o.insert("percent".into(), json!(percent));
            }
            ColumnRule::Average { above } => {
                o.insert(
                    "average".into(),
                    json!(if *above { "above" } else { "below" }),
                );
            }
            ColumnRule::Dates(d) => {
                o.insert("date".into(), json!(date_word(*d)));
            }
        }
        columns.push(Value::Object(o));
    }
    json!({
        "range": f.range.to_string(),
        "columns": columns,
        "rows_hidden": f.hidden.len(),
    })
}

fn op_word(op: FilterOp) -> &'static str {
    match op {
        FilterOp::Equal => "equal",
        FilterOp::NotEqual => "not_equal",
        FilterOp::Greater => "greater",
        FilterOp::GreaterEqual => "greater_equal",
        FilterOp::Less => "less",
        FilterOp::LessEqual => "less_equal",
    }
}

fn date_word(d: DateFilter) -> String {
    let mut out = String::new();
    for c in d.name().chars() {
        if c.is_ascii_uppercase() {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

fn layout(tab: &SheetTab, sheet_index: usize) -> Value {
    let sheet = &tab.view.workbook().sheets[sheet_index];
    let mut hidden_rows = Vec::new();
    let mut tall = Vec::new();
    for (start, end, size) in sheet.row_sizes.runs() {
        let range = format!("{}:{}", start + 1, end);
        if size == 0.0 {
            hidden_rows.push(if end == start + 1 {
                (start + 1).to_string()
            } else {
                range
            });
        } else {
            tall.push(json!({"rows": range, "points": (size * 0.75 * 10.0).round() / 10.0}));
        }
    }
    let mut hidden_columns = Vec::new();
    let mut wide = Vec::new();
    for (start, end, size) in sheet.columns.runs() {
        let range = if end == start + 1 {
            column_name(start)
        } else {
            format!("{}:{}", column_name(start), column_name(end - 1))
        };
        if size == 0.0 {
            hidden_columns.push(range);
        } else {
            wide.push(
                json!({"columns": range, "chars": (tab.px_to_chars(size) * 10.0).round() / 10.0}),
            );
        }
    }
    let mut o = Map::new();
    o.insert("frozen_rows".into(), json!(sheet.frozen.0));
    o.insert("frozen_columns".into(), json!(sheet.frozen.1));
    o.insert(
        "hidden_rows".into(),
        json!(hidden_rows.into_iter().take(MAX_ITEMS).collect::<Vec<_>>()),
    );
    o.insert(
        "hidden_columns".into(),
        json!(
            hidden_columns
                .into_iter()
                .take(MAX_ITEMS)
                .collect::<Vec<_>>()
        ),
    );
    o.insert(
        "row_heights".into(),
        json!(tall.into_iter().take(MAX_ITEMS).collect::<Vec<_>>()),
    );
    o.insert(
        "column_widths".into(),
        json!(wide.into_iter().take(MAX_ITEMS).collect::<Vec<_>>()),
    );
    o.insert(
        "print_area".into(),
        json!(
            sheet
                .print_area
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        ),
    );
    Value::Object(o)
}

/// `search_document` on a workbook: literal text in every sheet, by what
/// the cells show or hold (a formula's text too).
pub(super) fn search(tab: &SheetTab, a: &Value) -> Result<String, String> {
    if a["regex"].as_bool().unwrap_or(false) {
        return Err(
            "regular expressions are not supported in a spreadsheet: the text is looked for literally"
                .to_owned(),
        );
    }
    let query = args::text(a, "query").ok_or("nothing to look for")?;
    let sensitive = a["case_sensitive"].as_bool().unwrap_or(false);
    let needle = if sensitive {
        query.to_owned()
    } else {
        query.to_lowercase()
    };
    let workbook = tab.view.workbook();
    let mut found = Vec::new();
    let mut total = 0usize;
    let mut looked = 0usize;
    'sheets: for sheet in &workbook.sheets {
        if sheet.kind != SheetKind::Worksheet {
            continue;
        }
        for (at, cell) in sheet.cells_in(CellRange::new(
            CellRef::new(0, 0),
            CellRef::new(aster_sheets::MAX_ROWS - 1, aster_sheets::MAX_COLUMNS - 1),
        )) {
            looked += 1;
            if looked > MAX_SEARCHED {
                break 'sheets;
            }
            let shown = workbook.display(cell).map_or_else(String::new, |d| d.text);
            let held = workbook.input_text(cell);
            let hit = |text: &str| {
                if sensitive {
                    text.contains(&needle)
                } else {
                    text.to_lowercase().contains(&needle)
                }
            };
            if hit(&shown) || hit(&held) {
                total += 1;
                if found.len() < MAX_FOUND {
                    let mut o = Map::new();
                    o.insert("sheet".into(), json!(sheet.name));
                    o.insert("cell".into(), json!(at.to_string()));
                    o.insert(
                        "value".into(),
                        json!(shown.chars().take(FOUND_CHARS).collect::<String>()),
                    );
                    if cell.formula.is_some() {
                        o.insert(
                            "formula".into(),
                            json!(held.chars().take(FOUND_CHARS).collect::<String>()),
                        );
                    }
                    found.push(Value::Object(o));
                }
            }
        }
    }
    let mut result = Map::new();
    result.insert("matches".into(), json!(total));
    result.insert("found".into(), Value::Array(found));
    if total > MAX_FOUND {
        result.insert(
            "note".into(),
            json!(format!("{} more matches are not listed", total - MAX_FOUND)),
        );
    }
    if looked > MAX_SEARCHED {
        result.insert(
            "note".into(),
            json!("the workbook is large; only part of it was searched"),
        );
    }
    Ok(Value::Object(result).to_string())
}
