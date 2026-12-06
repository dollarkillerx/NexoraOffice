//! The words of the values and arguments an approval card names, in the
//! interface language. The values the Sheets menus and dialogs already name
//! (chart types, legend places, colour styles, rule looks and tests,
//! periods, icon sets, validation kinds, sort orders, clear and paste
//! choices, number-format categories, shifts) are read from those tables;
//! the few they lack come from `i18n_sheet_words`.

use super::args;
use super::read;
use crate::i18n::{self, Language};
use crate::i18n_sheet_tools::{OP_KEYS, PROP_KEYS};
use crate::i18n_sheet_words::{EXTRA_PROP_KEYS, RULE_KINDS};

/// A word compared without case and underscores, so `Not_Equal` and
/// `notequal` are the same.
fn norm(word: &str) -> String {
    word.chars()
        .filter(|c| *c != '_' && *c != '-' && *c != ' ')
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn index(list: &[&str], raw: &str) -> Option<usize> {
    let raw = norm(raw);
    list.iter().position(|w| norm(w) == raw)
}

/// What an argument is called; the key itself when nothing names it.
pub fn prop(language: Language, key: &str) -> String {
    if let Some(at) = PROP_KEYS.iter().position(|k| *k == key) {
        return language.sheet_tool_text().props[at].to_owned();
    }
    if let Some(at) = EXTRA_PROP_KEYS.iter().position(|k| *k == key) {
        return language.sheet_words().props[at].to_owned();
    }
    key.to_owned()
}

/// What an operation is called.
pub fn op(language: Language, key: &str) -> String {
    debug_assert!(OP_KEYS.contains(&key) || !key.is_empty());
    language.sheet_tool_text().op(key).to_owned()
}

/// Whether the argument holds a colour.
fn is_colour(key: &str) -> bool {
    matches!(
        key,
        "fill" | "font_color" | "border_color" | "color" | "colors"
    )
}

/// A colour as `#RRGGBB`.
fn colour(raw: &str) -> Option<String> {
    match args::colour(raw) {
        Ok(Some(c)) => Some(read::hex(c)),
        Ok(None) => Some(raw.trim().to_owned()),
        Err(_) => None,
    }
}

/// The name of an icon set, like `3Arrows` or `5Rating`.
fn icon_set(language: Language, raw: &str) -> Option<String> {
    let d = language.data_strings();
    let count = raw.chars().next().filter(char::is_ascii_digit)?;
    let family = match norm(&raw[1..]).as_str() {
        "arrows" => 0,
        "arrowsgray" => 1,
        "trafficlights" => 2,
        "trafficlights2" => 3,
        "redtoblack" => 4,
        "signs" => 5,
        "symbols" => 6,
        "symbols2" => 7,
        "flags" => 8,
        "stars" => 9,
        "triangles" => 10,
        "quarters" => 11,
        "boxes" => 12,
        "rating" => 13,
        _ => return None,
    };
    Some(format!("{count} {}", d.icon_families[family]))
}

/// A number format: a preset with its decimals in words, a code as it is.
fn number_format(language: Language, raw: &str) -> Option<String> {
    let cells = language.cell_strings();
    let (head, decimals) = match raw.split_once(':') {
        Some((head, n)) => (head, Some(n)),
        None => (raw, None),
    };
    let name = match norm(head).as_str() {
        "general" => cells.cat_general,
        "number" => cells.cat_number,
        "currency" => cells.cat_currency,
        "accounting" => cells.cat_accounting,
        "percent" => cells.cat_percent,
        "scientific" => cells.cat_scientific,
        "fraction" => cells.cat_fraction,
        "date" => cells.cat_date,
        "time" => cells.cat_time,
        "text" => cells.cat_text,
        _ => return None,
    };
    Some(
        match decimals.filter(|n| n.chars().all(|c| c.is_ascii_digit())) {
            Some(n) if !n.is_empty() => format!("{name} · {} {n}", cells.decimals),
            _ => name.to_owned(),
        },
    )
}

/// A value of the argument `key`, worded; `None` when it is free text or a
/// number the card shows as it is.
pub fn value(language: Language, key: &str, raw: &str) -> Option<String> {
    let chart = language.chart_text();
    let cells = language.cell_strings();
    let clip = language.cells_strings();
    let data = language.data_strings();
    let words = language.sheet_words();
    if is_colour(key) {
        // A chart's `colors` is a style name; a colour scale's are colours.
        if key == "colors" {
            let style = match norm(raw).as_str() {
                "colorful" => Some(chart.style_colorful.to_owned()),
                "shifted" => Some(chart.style_shifted.to_owned()),
                other => other
                    .strip_prefix("mono")
                    .filter(|n| matches!(*n, "1" | "2" | "3" | "4" | "5" | "6"))
                    .map(|n| i18n::fill(chart.style_mono, "n", n)),
            };
            if style.is_some() {
                return style;
            }
        }
        return colour(raw);
    }
    let pick = |list: &[&str], texts: &[&'static str]| -> Option<String> {
        index(list, raw).map(|at| texts[at].to_owned())
    };
    match key {
        "type" => pick(
            &[
                "column",
                "stacked_column",
                "bar",
                "line",
                "pie",
                "doughnut",
                "area",
                "scatter",
            ],
            &[
                chart.kind_column,
                chart.kind_column_stacked,
                chart.kind_bar,
                chart.kind_line,
                chart.kind_pie,
                chart.kind_doughnut,
                chart.kind_area,
                chart.kind_scatter,
            ],
        ),
        "legend" => pick(
            &["none", "right", "top", "bottom", "left"],
            &[
                chart.legend_none,
                chart.legend_right,
                chart.legend_top,
                chart.legend_bottom,
                chart.legend_left,
            ],
        ),
        "series_in" => pick(&["columns", "rows"], &words.series_in),
        "align" => pick(
            &["general", "left", "center", "right", "justify"],
            &[
                cells.h_general,
                words.align_left,
                cells.h_center,
                words.align_right,
                cells.h_justify,
            ],
        ),
        "valign" => pick(
            &["top", "center", "bottom"],
            &[cells.v_top, cells.v_center, cells.v_bottom],
        ),
        "border" => pick(
            &[
                "outline", "inside", "all", "none", "top", "bottom", "left", "right",
            ],
            &words.borders,
        ),
        "border_style" => pick(
            &[
                "thin", "medium", "thick", "double", "dashed", "dotted", "hair",
            ],
            &words.border_styles,
        ),
        "merge" => pick(&["merge", "unmerge"], &words.merge),
        "autofit" => pick(&["columns", "rows", "both"], &words.autofit),
        "clear" => pick(
            &["all", "formats", "contents", "comments"],
            &[
                cells.clear_all,
                cells.clear_formats,
                cells.clear_contents,
                cells.clear_comments,
            ],
        ),
        "shift" => pick(
            &["down", "right", "up", "left"],
            &[
                clip.ic_shift_down,
                clip.ic_shift_right,
                clip.ic_shift_up,
                clip.ic_shift_left,
            ],
        ),
        "paste" => pick(
            &[
                "all",
                "values",
                "formulas",
                "formats",
                "comments",
                "validation",
                "column_widths",
            ],
            &[
                clip.ps_all,
                clip.ps_values,
                clip.ps_formulas,
                clip.ps_formats,
                clip.ps_comments,
                clip.ps_validation,
                clip.ps_widths,
            ],
        ),
        "order" => pick(&["asc", "desc"], &data.s_orders[..2]),
        "number_format" => number_format(language, raw),
        "kind" => pick(&RULE_KINDS, &words.rule_kinds),
        "test" | "test2" => {
            const TESTS: [&str; 10] = [
                "equal",
                "not_equal",
                "greater",
                "greater_equal",
                "less",
                "less_equal",
                "begins_with",
                "ends_with",
                "contains",
                "not_contains",
            ];
            const AT: [usize; 10] = [0, 1, 2, 3, 4, 5, 6, 8, 10, 11];
            index(&TESTS, raw)
                .map(|i| data.fops[AT[i]].to_owned())
                .or_else(|| pick(&["between", "not_between"], &[data.ops[0], data.ops[1]]))
        }
        "operator" => pick(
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
            &[
                data.ops[0],
                data.ops[1],
                data.ops[2],
                data.ops[3],
                data.ops[4],
                data.ops[5],
                data.ops[6],
                data.ops[7],
            ],
        ),
        "period" => pick(
            &[
                "yesterday",
                "today",
                "tomorrow",
                "last_7_days",
                "last_week",
                "this_week",
                "next_week",
                "last_month",
                "this_month",
                "next_month",
            ],
            &data.periods,
        ),
        "look" => pick(
            &[
                "red_fill_dark_red_text",
                "yellow_fill_dark_yellow_text",
                "green_fill_dark_green_text",
                "light_red_fill",
                "red_text",
                "red_border",
            ],
            &data.looks[..6],
        ),
        "icons" => icon_set(language, raw),
        "date" => pick(
            &[
                "today",
                "yesterday",
                "tomorrow",
                "this_week",
                "last_week",
                "next_week",
                "this_month",
                "last_month",
                "next_month",
                "this_quarter",
                "last_quarter",
                "next_quarter",
                "this_year",
                "last_year",
                "next_year",
                "year_to_date",
            ],
            &data.date_filters,
        ),
        "average" => pick(&["above", "below"], &[data.filter_above, data.filter_below]),
        "join" => pick(&["and", "or"], &[data.fl_and, data.fl_or]),
        "allow" => pick(
            &[
                "any", "whole", "decimal", "list", "date", "time", "length", "custom",
            ],
            &data.allows,
        ),
        "alert" => pick(
            &["stop", "warning", "information", "none"],
            &[data.styles[0], data.styles[1], data.styles[2], words.none],
        ),
        _ => None,
    }
}

/// The words of a freeze: `rows` and `columns` kept in place.
pub fn freeze(language: Language, rows: u64, columns: u64) -> String {
    let words = language.sheet_words();
    let mut parts = Vec::new();
    if rows > 0 {
        parts.push(i18n::fill(words.freeze_rows, "n", &rows.to_string()));
    }
    if columns > 0 {
        parts.push(i18n::fill(words.freeze_columns, "n", &columns.to_string()));
    }
    if parts.is_empty() {
        words.freeze_off.to_owned()
    } else {
        parts.join(", ")
    }
}
