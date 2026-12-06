//! What an approval card says of a workbook edit: the sheet, what is done
//! and to what; what the cells hold or are now; and what the call would
//! make them. Read from the workbook as it is, worded in the interface
//! language by the same tables as the tool rows.

use aster_sheets::{CellRange, CellRef};
use serde_json::{Map, Value};

use super::args;
use super::read;
use super::words;
use crate::i18n::Language;
use crate::office::SheetTab;

/// Rows and columns of cells shown as "before".
const SHOWN_ROWS: u32 = 8;
const SHOWN_COLUMNS: u32 = 12;
/// A value longer than this is cut.
const VALUE_CHARS: usize = 120;

/// The tools this module words cards for.
pub fn is_sheet_edit(tool: &str) -> bool {
    matches!(
        tool,
        "format_cells" | "edit_sheet" | "edit_data" | "edit_chart" | "conditional_format"
    )
}

/// The key of the operation in `OP_KEYS`.
fn op_key(tool: &str, args: &Value) -> String {
    let op = args["op"].as_str().unwrap_or_default().to_ascii_lowercase();
    match tool {
        "format_cells" => "format".to_owned(),
        "edit_chart" => format!("chart_{op}"),
        "conditional_format" => format!("rule_{op}"),
        _ => op,
    }
}

pub fn card(tab: &SheetTab, tool: &str, a: &Value, language: Language) -> (String, String, String) {
    let index = super::sheet_named(tab, a, true).ok();
    let workbook = tab.view.workbook();
    let sheet_name = index
        .and_then(|i| workbook.sheets.get(i))
        .map_or_else(String::new, |s| s.name.clone());
    let action = words::op(language, &op_key(tool, a));
    let target = ["range", "name", "place"]
        .iter()
        .find_map(|k| args::text(a, k))
        .unwrap_or_default();
    let facts = [sheet_name.as_str(), action.as_str(), target]
        .iter()
        .filter(|p| !p.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" · ");
    let before = index.map_or_else(String::new, |i| before(tab, i, tool, a, language));
    let after = after(tool, a, language);
    (facts, before, after)
}

fn yes_no(lang: Language, on: bool) -> &'static str {
    let text = lang.sheet_tool_text();
    if on { text.yes } else { text.no }
}

fn cut(value: &str) -> String {
    if value.chars().count() > VALUE_CHARS {
        let head: String = value.chars().take(VALUE_CHARS).collect();
        format!("{head}…")
    } else {
        value.to_owned()
    }
}

/// A JSON value on one line: `a=1, b=2` for objects, `x; y` for lists. The
/// words of the argument `key` are the interface language's.
fn flat(value: &Value, key: &str, lang: Language) -> String {
    match value {
        Value::String(s) => cut(&words::value(lang, key, s).unwrap_or_else(|| s.clone())),
        Value::Bool(b) => yes_no(lang, *b).to_owned(),
        Value::Number(n) => n.to_string(),
        Value::Null => String::new(),
        Value::Array(items) => items
            .iter()
            .map(|v| flat(v, key, lang))
            .collect::<Vec<_>>()
            .join("; "),
        Value::Object(map) => map
            .iter()
            .map(|(k, v)| format!("{}={}", words::prop(lang, k), flat(v, k, lang)))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// What the call would set, as lines of `name: value`.
fn after(tool: &str, a: &Value, lang: Language) -> String {
    let Some(map) = a.as_object() else {
        return String::new();
    };
    let op = a["op"].as_str().unwrap_or_default();
    if op.starts_with("delete") || op.starts_with("clear") || op.starts_with("unhide") {
        return String::new();
    }
    if tool == "edit_sheet" && op == "freeze" {
        let count = |key: &str| a[key].as_u64().unwrap_or(0);
        return words::freeze(lang, count("rows"), count("columns"));
    }
    let skipped: &[&str] = match tool {
        "edit_chart" if op != "insert" => &["document", "sheet", "op", "name"],
        _ => &["document", "sheet", "op", "range", "name"],
    };
    map.iter()
        .filter(|(k, v)| !skipped.contains(&k.as_str()) && !v.is_null())
        .map(|(k, v)| format!("{}: {}", words::prop(lang, k), flat(v, k, lang)))
        .collect::<Vec<_>>()
        .join("\n")
}

/// What the cells of `range` hold now, as tab-separated rows.
fn held(tab: &SheetTab, sheet: usize, range: CellRange) -> String {
    let workbook = tab.view.workbook();
    let Some(sheet) = workbook.sheets.get(sheet) else {
        return String::new();
    };
    let last_row = range.last.row.min(range.first.row + SHOWN_ROWS - 1);
    let last_col = range.last.col.min(range.first.col + SHOWN_COLUMNS - 1);
    let mut lines = Vec::new();
    for row in range.first.row..=last_row {
        let fields: Vec<String> = (range.first.col..=last_col)
            .map(|col| {
                sheet
                    .cell(CellRef::new(row, col))
                    .map_or_else(String::new, |cell| cut(&workbook.input_text(cell)))
            })
            .collect();
        lines.push(fields.join("\t"));
    }
    while lines
        .last()
        .is_some_and(|line| line.trim_matches('\t').is_empty())
    {
        lines.pop();
    }
    let mut out = lines.join("\n");
    if range.last.row > last_row || range.last.col > last_col {
        out.push_str("\n…");
    }
    out
}

/// A range argument as cells to look at: whole lines are cut down to the
/// part that holds something.
fn looked_at(tab: &SheetTab, sheet: usize, a: &Value) -> Option<CellRange> {
    let target = args::target(a, "range").ok()?;
    let used = tab.view.workbook().sheets.get(sheet)?.used_range()?;
    let range = target.range;
    let first = CellRef::new(
        range.first.row.max(used.first.row),
        range.first.col.max(used.first.col),
    );
    let last = CellRef::new(
        range.last.row.min(used.last.row),
        range.last.col.min(used.last.col),
    );
    (first.row <= last.row && first.col <= last.col).then(|| CellRange::new(first, last))
}

/// The borders of a cell: the sides that have a line, or its style or colour.
fn borders_of(borders: &aster_sheets::Borders, key: &str, lang: Language) -> String {
    let sides = [
        ("top", &borders.top),
        ("bottom", &borders.bottom),
        ("left", &borders.left),
        ("right", &borders.right),
    ];
    let first = sides.iter().find_map(|(_, line)| line.as_ref());
    let say = |key: &str, word: String| words::value(lang, key, &word).unwrap_or(word);
    match key {
        "border_style" => first.map_or_else(
            || say("border", "none".to_owned()),
            |line| {
                say(
                    "border_style",
                    format!("{:?}", line.style).to_ascii_lowercase(),
                )
            },
        ),
        "border_color" => first
            .and_then(|line| line.color)
            .map_or_else(String::new, read::hex),
        _ => {
            let drawn: Vec<String> = sides
                .iter()
                .filter(|(_, line)| line.is_some())
                .map(|(side, _)| say("border", (*side).to_owned()))
                .collect();
            if drawn.is_empty() {
                say("border", "none".to_owned())
            } else {
                drawn.join(", ")
            }
        }
    }
}

fn lines(items: Vec<(String, String)>) -> String {
    items
        .into_iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// What stands where the call acts.
fn before(tab: &SheetTab, sheet: usize, tool: &str, a: &Value, lang: Language) -> String {
    let workbook = tab.view.workbook();
    let op = a["op"].as_str().unwrap_or_default();
    match tool {
        "format_cells" => {
            let Ok(target) = args::target(a, "range") else {
                return String::new();
            };
            let first = target.range.first;
            let sheet_ref = &workbook.sheets[sheet];
            let style = workbook.style(sheet_ref.style_at(first));
            let mut items = Vec::new();
            for key in a.as_object().into_iter().flat_map(Map::keys) {
                let value = match key.as_str() {
                    "number_format" => Some(style.format.code().to_owned()),
                    "bold" => Some(yes_no(lang, style.font.bold).to_owned()),
                    "italic" => Some(yes_no(lang, style.font.italic).to_owned()),
                    "underline" => Some(yes_no(lang, style.font.underline).to_owned()),
                    "strike" => Some(yes_no(lang, style.font.strike).to_owned()),
                    "font_size" => Some(style.font.size.to_string()),
                    "font" => style.font.name.as_deref().map(str::to_owned),
                    "font_color" => style.font.color.map(read::hex),
                    "fill" => style.fill.map(read::hex),
                    "align" => {
                        let word = style.align.map_or("general".to_owned(), |h| {
                            format!("{h:?}").to_ascii_lowercase()
                        });
                        Some(words::value(lang, "align", &word).unwrap_or(word))
                    }
                    "valign" => {
                        let word = format!("{:?}", style.valign).to_ascii_lowercase();
                        Some(words::value(lang, "valign", &word).unwrap_or(word))
                    }
                    "border" | "border_style" | "border_color" => {
                        Some(borders_of(&style.borders, key, lang))
                    }
                    "wrap" => Some(yes_no(lang, style.wrap).to_owned()),
                    "indent" => Some(style.indent.to_string()),
                    "rotation" => Some(style.rotation.to_string()),
                    "merge" => Some(yes_no(lang, sheet_ref.merge_at(first).is_some()).to_owned()),
                    "column_width" => Some(format!(
                        "{:.1}",
                        tab.px_to_chars(sheet_ref.columns.size(first.col))
                    )),
                    "row_height" => {
                        Some(format!("{:.1}", sheet_ref.row_sizes.size(first.row) * 0.75))
                    }
                    _ => None,
                };
                if let Some(value) = value {
                    items.push((words::prop(lang, key), value));
                }
            }
            let mut out = lines(items);
            if a["clear"].is_string()
                && let Some(range) = looked_at(tab, sheet, a)
            {
                let held = held(tab, sheet, range);
                if !held.is_empty() {
                    if !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str(&held);
                }
            }
            out
        }
        "edit_sheet" => match op {
            "delete_rows" | "delete_columns" | "delete_cells" | "sort" => {
                looked_at(tab, sheet, a).map_or_else(String::new, |r| held(tab, sheet, r))
            }
            "delete_sheet" => {
                let cells = workbook.sheets[sheet]
                    .cells_in(
                        workbook.sheets[sheet]
                            .used_range()
                            .unwrap_or(CellRange::single(CellRef::new(0, 0))),
                    )
                    .count();
                format!("{} ({cells})", workbook.sheets[sheet].name)
            }
            "rename_sheet" => workbook.sheets[sheet].name.clone(),
            "move_sheet" => (sheet + 1).to_string(),
            "freeze" => {
                let (r, c) = workbook.sheets[sheet].frozen;
                words::freeze(lang, u64::from(r), u64::from(c))
            }
            "copy_range" => args::text(a, "to")
                .and_then(|t| args::cell(t, "to").ok())
                .and_then(|to| {
                    let source = args::target(a, "range").ok()?.range;
                    let (rows, cols) = if a["transpose"].as_bool() == Some(true) {
                        (source.cols(), source.rows())
                    } else {
                        (source.rows(), source.cols())
                    };
                    let range =
                        CellRange::new(to, super::scene::at(to.row + rows - 1, to.col + cols - 1));
                    Some(held(tab, sheet, range))
                })
                .unwrap_or_default(),
            _ => String::new(),
        },
        "edit_data" => {
            let at = args::text(a, "range").and_then(|t| args::parse_target(t).ok());
            let sheet_ref = &workbook.sheets[sheet];
            match op {
                "set_comment" | "delete_comment" => at
                    .and_then(|t| sheet_ref.comments.get(&t.range.first))
                    .map_or_else(String::new, |c| cut(&c.text)),
                "set_link" | "delete_link" => at
                    .map(|t| {
                        sheet_ref
                            .links()
                            .iter()
                            .filter(|l| l.range.intersects(&t.range))
                            .map(|l| {
                                l.address
                                    .clone()
                                    .or_else(|| l.location.clone())
                                    .unwrap_or_default()
                            })
                            .collect::<Vec<_>>()
                            .join("; ")
                    })
                    .unwrap_or_default(),
                "set_validation" | "clear_validation" => {
                    let mut map = Map::new();
                    read::add(tab, sheet, at.map(|t| t.range), &["rules"], &mut map);
                    let rules = map.get("validation").cloned().unwrap_or(Value::Null);
                    let here: Vec<Value> = rules
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|v| {
                            at.is_none_or(|t| {
                                v["ranges"].as_array().into_iter().flatten().any(|r| {
                                    r.as_str()
                                        .and_then(|r| args::parse_target(r).ok())
                                        .is_some_and(|r| r.range.intersects(&t.range))
                                })
                            })
                        })
                        .map(|v| {
                            let mut v = v.clone();
                            if let Some(o) = v.as_object_mut() {
                                o.remove("ranges");
                            }
                            v
                        })
                        .collect();
                    flat(&Value::Array(here), "", lang)
                }
                "filter_set" | "filter_clear" | "filter_off" => {
                    let mut map = Map::new();
                    read::add(tab, sheet, None, &["filter"], &mut map);
                    map.get("filter")
                        .map_or_else(String::new, |f| flat(f, "", lang))
                }
                _ => String::new(),
            }
        }
        "edit_chart" => {
            let name = args::text(a, "name").unwrap_or_default();
            workbook.sheets[sheet]
                .pictures
                .iter()
                .find(|p| p.chart.is_some() && p.name.eq_ignore_ascii_case(name))
                .map_or_else(String::new, |p| {
                    let mut value = read::object_json(tab, p);
                    if let Some(o) = value.as_object_mut() {
                        o.remove("name");
                        o.remove("kind");
                    }
                    flat(&value, "", lang)
                })
        }
        "conditional_format" => {
            let rules = workbook.sheets[sheet].cond_rules();
            let shown: Vec<Value> = match op {
                "delete" if a["all"].as_bool() == Some(true) => rules
                    .iter()
                    .enumerate()
                    .map(|(i, r)| read::rule_json(i + 1, r))
                    .collect(),
                "delete" => {
                    let indexes: Vec<usize> = a["indexes"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|n| n.as_u64().map(|n| n as usize))
                        .collect();
                    let at = args::text(a, "range").and_then(|t| args::parse_target(t).ok());
                    rules
                        .iter()
                        .enumerate()
                        .filter(|(i, r)| {
                            indexes.contains(&(i + 1))
                                || at.is_some_and(|t| {
                                    r.ranges.iter().any(|x| x.intersects(&t.range))
                                })
                        })
                        .map(|(i, r)| read::rule_json(i + 1, r))
                        .collect()
                }
                _ => Vec::new(),
            };
            shown
                .iter()
                .map(|v| {
                    let mut v = v.clone();
                    if let Some(o) = v.as_object_mut() {
                        o.remove("index");
                    }
                    flat(&v, "", lang)
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
        _ => String::new(),
    }
}
