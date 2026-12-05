//! `edit_data`: filters, notes, links and data validation, through the
//! commands the Data and Insert menus run.

use aster_sheets::filter::{Condition, DateFilter, FilterOp, Shown};
use aster_sheets::validation::{Allow, ErrorStyle, ListSource, Operator, Validation};
use aster_sheets::{CellRange, CellRef, Change, ColumnRule};
use serde_json::{Map, Value, json};

use super::args;
use super::scene::{self, Scene};
use crate::office::SheetTab;
use crate::office::cells::{LinkEdit, LinkRefusal};

const OPS: &[&str] = &[
    "filter_on",
    "filter_off",
    "filter_set",
    "filter_clear",
    "set_comment",
    "delete_comment",
    "set_link",
    "delete_link",
    "set_validation",
    "clear_validation",
];

pub(super) fn run(tab: &mut SheetTab, a: &Value) -> Result<(String, Vec<Change>), String> {
    let op = args::word(a, "op", OPS)?
        .ok_or_else(|| format!("`op` is needed: one of {}", OPS.join(", ")))?
        .to_ascii_lowercase();
    let sheet = super::sheet_index(tab, a)?;
    let mut scene = scene::begin(tab, sheet)?;
    let mut extra = Map::new();
    match op.as_str() {
        "filter_on" => {
            let range = match args::optional_target(a, "range")? {
                Some(t) => scene::cells_only(t, "`range`")?,
                None => CellRange::single(tab.view.selected()),
            };
            if tab.view.workbook().sheets[sheet].auto_filter.is_some() {
                return Err(
                    "the sheet already has a filter; use filter_set or filter_clear".into(),
                );
            }
            scene::aim(tab, sheet, range);
            tab.refusal = None;
            tab.toggle_filter();
            if let Some(r) = tab.refusal.take() {
                return Err(scene::refusal_text(&r));
            }
            if let Some(f) = &tab.view.workbook().sheets[sheet].auto_filter {
                extra.insert("filter_range".into(), json!(f.range.to_string()));
            }
        }
        "filter_off" => {
            if tab.view.workbook().sheets[sheet].auto_filter.is_none() {
                return Err("the sheet has no filter".into());
            }
            tab.toggle_filter();
        }
        "filter_clear" => {
            filter_of(tab, sheet)?;
            tab.clear_filter_conditions();
        }
        "filter_set" => filter_set(tab, sheet, a, &mut extra)?,
        "set_comment" | "delete_comment" => {
            let at = one_cell(a)?;
            scene::aim(tab, sheet, CellRange::single(at));
            let text = if op == "set_comment" {
                Some(args::text(a, "text").ok_or("`text` is needed: what the note says")?)
            } else {
                None
            };
            tab.set_comment(text).map_err(|r| scene::refusal_text(&r))?;
            extra.insert("cell".into(), json!(at.to_string()));
        }
        "set_link" | "delete_link" => link(tab, &mut scene, &op, a, &mut extra)?,
        "set_validation" | "clear_validation" => {
            let target = args::target(a, "range")?;
            let range = scene::cells_only(target, "`range`")?;
            scene::aim(tab, sheet, range);
            if op == "clear_validation" {
                tab.set_validation(None);
            } else {
                let rule = validation(tab, a)?;
                tab.set_validation(Some(rule));
            }
            extra.insert("range".into(), json!(range.to_string()));
        }
        _ => unreachable!("the op was checked against the list"),
    }
    scene::finish(tab, scene, extra)
}

fn one_cell(a: &Value) -> Result<CellRef, String> {
    let text = args::text(a, "range").ok_or("`range` is needed: one cell like B2")?;
    args::cell(text, "range")
}

fn filter_of(tab: &SheetTab, sheet: usize) -> Result<CellRange, String> {
    tab.view.workbook().sheets[sheet]
        .auto_filter
        .as_ref()
        .map(|f| f.range)
        .ok_or_else(|| "the sheet has no filter; turn one on with filter_on".to_owned())
}

/// A filter column by header text or letter.
fn filter_column(tab: &SheetTab, range: CellRange, text: &str) -> Result<u32, String> {
    let wanted = text.trim();
    let workbook = tab.view.workbook();
    if let Some(sheet) = tab.view.sheet() {
        for col in range.first.col..=range.last.col {
            let header = sheet
                .cell(CellRef::new(range.first.row, col))
                .map(|cell| workbook.input_text(cell))
                .unwrap_or_default();
            if header.trim().eq_ignore_ascii_case(wanted) {
                return Ok(col);
            }
        }
    }
    if let Some(col) = aster_sheets::address::column_index(&wanted.to_ascii_uppercase())
        && (range.first.col..=range.last.col).contains(&col)
    {
        return Ok(col);
    }
    Err(format!(
        "no column {wanted:?} in the filter {range}: name a letter or a header"
    ))
}

/// What one comparison of a filter stands for: `*` and `?` are wildcards
/// in a filter's text, so what is typed is escaped first.
fn condition(test: &str, value: &str) -> Result<Condition, String> {
    let escaped = value
        .replace('~', "~~")
        .replace('*', "~*")
        .replace('?', "~?");
    let (op, value) = match test.to_ascii_lowercase().as_str() {
        "equal" => (FilterOp::Equal, value.to_owned()),
        "not_equal" => (FilterOp::NotEqual, value.to_owned()),
        "greater" => (FilterOp::Greater, value.to_owned()),
        "greater_equal" => (FilterOp::GreaterEqual, value.to_owned()),
        "less" => (FilterOp::Less, value.to_owned()),
        "less_equal" => (FilterOp::LessEqual, value.to_owned()),
        "begins_with" => (FilterOp::Equal, format!("{escaped}*")),
        "ends_with" => (FilterOp::Equal, format!("*{escaped}")),
        "contains" => (FilterOp::Equal, format!("*{escaped}*")),
        "not_contains" => (FilterOp::NotEqual, format!("*{escaped}*")),
        other => {
            return Err(format!(
                "`test` must be one of equal, not_equal, greater, greater_equal, less, less_equal, begins_with, ends_with, contains, not_contains; got {other:?}"
            ));
        }
    };
    Ok(Condition { op, value })
}

fn date_filter(name: &str) -> Result<DateFilter, String> {
    DateFilter::ALL
        .iter()
        .copied()
        .find(|d| snake(d.name()) == name.to_ascii_lowercase())
        .ok_or_else(|| format!("`date` must be one of today, yesterday, tomorrow, this_week, last_week, next_week, this_month, last_month, next_month, this_quarter, last_quarter, next_quarter, this_year, last_year, next_year, year_to_date; got {name:?}"))
}

/// `thisWeek` as `this_week`.
fn snake(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_uppercase() {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

fn filter_set(
    tab: &mut SheetTab,
    sheet: usize,
    a: &Value,
    extra: &mut Map<String, Value>,
) -> Result<(), String> {
    let range = filter_of(tab, sheet)?;
    let list = a["conditions"]
        .as_array()
        .filter(|l| !l.is_empty())
        .ok_or("`conditions` is needed: one object per column")?;
    // Every column is read before any is applied.
    enum Set {
        Values(Shown),
        Rule(ColumnRule),
        Off,
    }
    let mut plan = Vec::new();
    for item in list {
        let column = item["column"]
            .as_str()
            .ok_or("each condition needs a `column`")?;
        let col = filter_column(tab, range, column)?;
        let set = if item["none"].as_bool() == Some(true) {
            Set::Off
        } else if let Some(values) = item["values"].as_array() {
            let mut shown = Shown::default();
            for v in values {
                let text = match v {
                    Value::String(s) => s.clone(),
                    Value::Number(n) => n.to_string(),
                    _ => return Err("`values` must be texts".into()),
                };
                if text.is_empty() {
                    shown.blanks = true;
                } else {
                    shown.values.insert(text);
                }
            }
            Set::Values(shown)
        } else if let Some(test) = args::text(item, "test") {
            let value = item["value"]
                .as_str()
                .map(str::to_owned)
                .or_else(|| item["value"].is_number().then(|| item["value"].to_string()));
            let first = condition(test, &value.ok_or("`value` is needed with `test`")?)?;
            let second = match args::text(item, "test2") {
                None => None,
                Some(test2) => {
                    let value2 = item["value2"].as_str().map(str::to_owned).or_else(|| {
                        item["value2"]
                            .is_number()
                            .then(|| item["value2"].to_string())
                    });
                    let and = args::word(item, "join", &["and", "or"])?
                        .is_none_or(|j| j.eq_ignore_ascii_case("and"));
                    Some((
                        and,
                        condition(test2, &value2.ok_or("`value2` is needed with `test2`")?)?,
                    ))
                }
            };
            Set::Rule(ColumnRule::Custom { first, second })
        } else if item["top"].is_number() || item["bottom"].is_number() {
            let top = item["top"].is_number();
            let count = args::number(item, if top { "top" } else { "bottom" })?.unwrap_or(10.0);
            let percent = args::flag(item, "percent")?.unwrap_or(false);
            if count < 1.0 || count > if percent { 100.0 } else { 1000.0 } {
                return Err("`top` or `bottom` is from 1 to 1000 items, or to 100 percent".into());
            }
            Set::Rule(ColumnRule::Top {
                top,
                percent,
                count,
            })
        } else if let Some(av) = args::word(item, "average", &["above", "below"])? {
            Set::Rule(ColumnRule::Average {
                above: av.eq_ignore_ascii_case("above"),
            })
        } else if let Some(date) = args::text(item, "date") {
            Set::Rule(ColumnRule::Dates(date_filter(date)?))
        } else {
            return Err("a condition needs `values`, `test` with `value`, `top`, `bottom`, `average`, `date` or `none`".into());
        };
        plan.push((col, set));
    }
    let depth = tab.history.depth();
    for (col, set) in plan {
        match set {
            Set::Values(shown) => tab.filter_column(col, Some(shown)),
            Set::Rule(rule) => tab.filter_by_rule(col, Some(rule)),
            Set::Off => {
                let a = tab.filter_column(col, None);
                let b = tab.filter_by_rule(col, None);
                a || b
            }
        };
    }
    tab.join_steps(depth);
    let hidden = tab.view.workbook().sheets[sheet]
        .auto_filter
        .as_ref()
        .map_or(0, |f| f.hidden.len());
    extra.insert("rows_hidden".into(), json!(hidden));
    Ok(())
}

fn link(
    tab: &mut SheetTab,
    scene: &mut Scene,
    op: &str,
    a: &Value,
    extra: &mut Map<String, Value>,
) -> Result<(), String> {
    let target = args::target(a, "range")?;
    let range = scene::cells_only(target, "`range`")?;
    scene::aim(tab, scene.sheet, range);
    if op == "delete_link" {
        tab.remove_link();
        return Ok(());
    }
    let url = args::text(a, "url");
    let place = args::text(a, "place");
    let edit = match (url, place) {
        (Some(_), Some(_)) => return Err("give `url` or `place`, not both".into()),
        (None, None) => return Err("`url` or `place` is needed".into()),
        (Some(url), None) => {
            let address = crate::office::cells::normalized_address(url);
            let lower = address.to_ascii_lowercase();
            if !(lower.starts_with("http://")
                || lower.starts_with("https://")
                || lower.starts_with("mailto:"))
            {
                return Err("a link goes to an http, https or mailto address, or to a place in the workbook".into());
            }
            LinkEdit {
                address,
                display: args::text(a, "text").unwrap_or_default().to_owned(),
                ..LinkEdit::default()
            }
        }
        (None, Some(place)) => LinkEdit {
            location: place.to_owned(),
            display: args::text(a, "text").unwrap_or_default().to_owned(),
            ..LinkEdit::default()
        },
    };
    let changes = tab.set_link(&edit).map_err(|r| match r {
        LinkRefusal::Empty => "`url` or `place` is needed".to_owned(),
        LinkRefusal::NoPlace => {
            "`place` is not a cell or range of this workbook, like Sheet2!B3".to_owned()
        }
        LinkRefusal::Formula => "the cell holds a formula; its text would be lost".to_owned(),
    })?;
    scene.changes.extend(changes);
    extra.insert("range".into(), json!(range.to_string()));
    Ok(())
}

/// A limit as the file writes it: a number, a date or time as its serial
/// number, or a reference or formula without its `=`.
fn limit(tab: &SheetTab, text: &str, name: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err(format!("`{name}` is needed"));
    }
    if let Some(why) = super::reaches_outside(text.trim_start_matches('=')) {
        return Err(format!(
            "`{name}` could reach outside the workbook ({why}); only the user enters formulas like that"
        ));
    }
    if let Some(formula) = text.strip_prefix('=') {
        return Ok(formula.to_owned());
    }
    if text.parse::<f64>().is_ok() {
        return Ok(text.to_owned());
    }
    // 2026-12-31 and 18:30.
    let date1904 = tab.view.workbook().date1904;
    let parts: Vec<&str> = text.split('-').collect();
    if let [y, m, d] = parts[..]
        && let (Ok(y), Ok(m), Ok(d)) = (y.parse::<i64>(), m.parse::<u32>(), d.parse::<u32>())
        && let Some(serial) = aster_sheets::format::date_serial(y, m, d, date1904)
    {
        return Ok(serial.to_string());
    }
    if let Some((h, m)) = text.split_once(':')
        && let (Ok(h), Ok(m)) = (h.parse::<f64>(), m.parse::<f64>())
        && (0.0..24.0).contains(&h)
        && (0.0..60.0).contains(&m)
    {
        return Ok(((h * 60.0 + m) / 1440.0).to_string());
    }
    Ok(text.to_owned())
}

fn validation(tab: &SheetTab, a: &Value) -> Result<Validation, String> {
    let v = a
        .get("validation")
        .filter(|v| v.is_object())
        .ok_or("`validation` is needed: an object with `allow`")?;
    let allow = args::word(
        v,
        "allow",
        &[
            "whole", "decimal", "list", "date", "time", "length", "custom",
        ],
    )?
    .ok_or("`validation.allow` is needed")?
    .to_ascii_lowercase();
    let mut rule = Validation {
        allow: match allow.as_str() {
            "whole" => Allow::Whole,
            "decimal" => Allow::Decimal,
            "list" => Allow::List,
            "date" => Allow::Date,
            "time" => Allow::Time,
            "length" => Allow::Length,
            _ => Allow::Custom,
        },
        ..Validation::default()
    };
    let text_of = |name: &str| {
        v[name]
            .as_str()
            .or(v[name].is_number().then_some(""))
            .map(|s| {
                if s.is_empty() {
                    v[name].to_string()
                } else {
                    s.to_owned()
                }
            })
    };
    match rule.allow {
        Allow::List => {
            if let Some(items) = v["items"].as_array().filter(|i| !i.is_empty()) {
                let items: Vec<String> = items
                    .iter()
                    .map(|i| {
                        i.as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| i.to_string())
                    })
                    .collect();
                if items.iter().any(|i| i.contains(',') || i.contains('"')) {
                    return Err(
                        "list `items` cannot hold commas or quotes; use `source` cells instead"
                            .into(),
                    );
                }
                if items.iter().map(|i| i.chars().count() + 1).sum::<usize>() > 255 {
                    return Err(
                        "the list `items` are longer than 255 characters; use `source` cells"
                            .into(),
                    );
                }
                rule.source = ListSource::Items(items);
            } else if let Some(source) = args::text(v, "source") {
                let source = limit(tab, source, "source")?;
                rule.source = ListSource::Formula(source);
            } else {
                return Err("a list needs `items` or a `source` like =Sheet2!A1:A9".into());
            }
        }
        Allow::Custom => {
            let formula = text_of("formula").ok_or("a custom rule needs a `formula`")?;
            rule.first = limit(tab, &formula, "formula")?;
        }
        _ => {
            rule.operator = match args::word(
                v,
                "operator",
                &[
                    "between",
                    "not_between",
                    "equal",
                    "not_equal",
                    "greater",
                    "less",
                    "greater_equal",
                    "less_equal",
                ],
            )?
            .unwrap_or("between")
            .to_ascii_lowercase()
            .as_str()
            {
                "between" => Operator::Between,
                "not_between" => Operator::NotBetween,
                "equal" => Operator::Equal,
                "not_equal" => Operator::NotEqual,
                "greater" => Operator::Greater,
                "less" => Operator::Less,
                "greater_equal" => Operator::GreaterEqual,
                _ => Operator::LessEqual,
            };
            let first = text_of("value").ok_or("`value` is needed (the limit)")?;
            rule.first = limit(tab, &first, "value")?;
            if matches!(rule.operator, Operator::Between | Operator::NotBetween) {
                let second = text_of("value2").ok_or("`value2` is needed for between")?;
                rule.second = limit(tab, &second, "value2")?;
            }
        }
    }
    rule.allow_blank = args::flag(v, "allow_blank")?.unwrap_or(true);
    match args::word(v, "alert", &["stop", "warning", "information", "none"])?
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("none") => rule.show_error = false,
        Some("warning") => rule.style = ErrorStyle::Warning,
        Some("information") => rule.style = ErrorStyle::Information,
        _ => {}
    }
    if let Some(error) = args::text(v, "error") {
        rule.error = error.to_owned();
    }
    if let Some(input) = args::text(v, "input") {
        rule.input = input.to_owned();
        rule.show_input = true;
    }
    Ok(rule)
}
