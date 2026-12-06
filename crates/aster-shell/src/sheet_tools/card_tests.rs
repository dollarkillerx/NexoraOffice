//! The approval cards of the workbook tools: worded in the interface
//! language, with no English field name or enum value left in them.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::card::card;
use super::tool_tests::{call, table};
use super::words;
use crate::i18n::Language;
use crate::i18n_sheet_tools::{OP_KEYS, PROP_KEYS};
use crate::i18n_sheet_words::EXTRA_PROP_KEYS;

const TOOLS: [&str; 5] = [
    "format_cells",
    "edit_sheet",
    "edit_data",
    "edit_chart",
    "conditional_format",
];

/// Every `(property, enum value)` of the schemas of the workbook tools,
/// nested objects and arrays included, without the `op` and `document`.
fn enums(schema: &Value, key: &str, out: &mut BTreeSet<(String, String)>) {
    if let Some(values) = schema["enum"].as_array() {
        for value in values.iter().filter_map(Value::as_str) {
            out.insert((key.to_owned(), value.to_owned()));
        }
    }
    if let Some(props) = schema["properties"].as_object() {
        for (name, child) in props {
            enums(child, name, out);
        }
    }
    if schema["items"].is_object() {
        enums(&schema["items"], key, out);
    }
}

fn properties(schema: &Value, out: &mut BTreeSet<String>) {
    if let Some(props) = schema["properties"].as_object() {
        for (name, child) in props {
            out.insert(name.clone());
            properties(child, out);
        }
    }
    if schema["items"].is_object() {
        properties(&schema["items"], out);
    }
}

fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .collect()
}

#[test]
fn every_enum_value_of_the_workbook_schemas_has_words_in_every_language() {
    let mut found = BTreeSet::new();
    for tool in TOOLS {
        let spec = aster_tools::catalogue::find(tool).unwrap();
        enums(&spec.schema(), "", &mut found);
    }
    assert!(found.len() > 100, "{}", found.len());
    for (key, value) in &found {
        if key == "op" || key == "document" {
            continue;
        }
        for language in Language::ALL {
            let said = words::value(language, key, value)
                .unwrap_or_else(|| panic!("{language:?}: {key} = {value} has no words"));
            // The words are not the English enum word again; the languages
            // that share Latin words (formats, text) may use the same one
            // inside longer words only.
            let latin = matches!(language, Language::Fr | Language::De | Language::Es);
            if language == Language::En {
                continue;
            }
            if latin {
                assert_ne!(&said, value, "{language:?}: {key} = {value}");
            } else {
                assert!(
                    !tokens(&said).contains(value),
                    "{language:?}: {key} = {value} says {said}"
                );
            }
        }
    }
}

#[test]
fn every_operation_and_property_of_the_workbook_tools_has_a_name() {
    let mut names = BTreeSet::new();
    for tool in TOOLS {
        let spec = aster_tools::catalogue::find(tool).unwrap();
        properties(&spec.schema(), &mut names);
    }
    // Arguments every card leaves out, and the ones named by the facts line.
    for skipped in ["document", "sheet", "op", "name", "range"] {
        names.remove(skipped);
    }
    for name in &names {
        assert!(
            PROP_KEYS.contains(&name.as_str()) || EXTRA_PROP_KEYS.contains(&name.as_str()),
            "{name} has no name on the cards"
        );
    }
    for key in OP_KEYS {
        assert_ne!(words::op(Language::ZhHans, key), key);
    }
}

/// One call for every operation of the workbook tools.
fn every_operation() -> Vec<(&'static str, Value)> {
    let s = "Sheet1";
    vec![
        (
            "format_cells",
            json!({"sheet": s, "range": "A1:C1", "bold": true, "fill": "#FFFF00", "font_color": "red", "align": "center", "valign": "top", "border": "outline", "border_style": "thin", "border_color": "blue", "merge": "merge", "autofit": "both", "number_format": "currency:2"}),
        ),
        (
            "format_cells",
            json!({"sheet": s, "range": "A1:C3", "clear": "formats"}),
        ),
        (
            "edit_sheet",
            json!({"sheet": s, "op": "insert_rows", "range": "2:3"}),
        ),
        (
            "edit_sheet",
            json!({"sheet": s, "op": "delete_rows", "range": "2"}),
        ),
        (
            "edit_sheet",
            json!({"sheet": s, "op": "insert_columns", "range": "B"}),
        ),
        (
            "edit_sheet",
            json!({"sheet": s, "op": "delete_columns", "range": "B"}),
        ),
        (
            "edit_sheet",
            json!({"sheet": s, "op": "insert_cells", "range": "B2:C3", "shift": "down"}),
        ),
        (
            "edit_sheet",
            json!({"sheet": s, "op": "delete_cells", "range": "B2:C3", "shift": "left"}),
        ),
        (
            "edit_sheet",
            json!({"sheet": s, "op": "hide_rows", "range": "2"}),
        ),
        (
            "edit_sheet",
            json!({"sheet": s, "op": "unhide_rows", "range": "2"}),
        ),
        (
            "edit_sheet",
            json!({"sheet": s, "op": "hide_columns", "range": "B"}),
        ),
        (
            "edit_sheet",
            json!({"sheet": s, "op": "unhide_columns", "range": "B"}),
        ),
        (
            "edit_sheet",
            json!({"sheet": s, "op": "freeze", "rows": 1, "columns": 0}),
        ),
        (
            "edit_sheet",
            json!({"sheet": s, "op": "add_sheet", "new_name": "Notes"}),
        ),
        (
            "edit_sheet",
            json!({"sheet": s, "op": "rename_sheet", "new_name": "Data"}),
        ),
        ("edit_sheet", json!({"sheet": s, "op": "delete_sheet"})),
        (
            "edit_sheet",
            json!({"sheet": s, "op": "move_sheet", "position": 1}),
        ),
        ("edit_sheet", json!({"sheet": s, "op": "copy_sheet"})),
        (
            "edit_sheet",
            json!({"sheet": s, "op": "sort", "range": "A1:C6", "header": true, "keys": [{"column": "B", "order": "desc"}]}),
        ),
        (
            "edit_sheet",
            json!({"sheet": s, "op": "copy_range", "range": "A1:C2", "to": "E1", "paste": "values", "transpose": true}),
        ),
        (
            "edit_data",
            json!({"sheet": s, "op": "filter_on", "range": "A1:C6"}),
        ),
        ("edit_data", json!({"sheet": s, "op": "filter_off"})),
        (
            "edit_data",
            json!({"sheet": s, "op": "filter_set", "conditions": [{"column": "B", "test": "greater", "value": 5, "join": "or", "test2": "less", "value2": 1}, {"column": "C", "date": "this_week"}, {"column": "A", "average": "above"}]}),
        ),
        ("edit_data", json!({"sheet": s, "op": "filter_clear"})),
        (
            "edit_data",
            json!({"sheet": s, "op": "set_comment", "range": "A1", "text": "Hi"}),
        ),
        (
            "edit_data",
            json!({"sheet": s, "op": "delete_comment", "range": "A1"}),
        ),
        (
            "edit_data",
            json!({"sheet": s, "op": "set_link", "range": "A1", "url": "https://example.com", "text": "x"}),
        ),
        (
            "edit_data",
            json!({"sheet": s, "op": "delete_link", "range": "A1"}),
        ),
        (
            "edit_data",
            json!({"sheet": s, "op": "set_validation", "range": "B2:B6", "validation": {"allow": "whole", "operator": "between", "value": 1, "value2": 9, "alert": "stop", "allow_blank": true}}),
        ),
        (
            "edit_data",
            json!({"sheet": s, "op": "clear_validation", "range": "B2:B6"}),
        ),
        (
            "edit_chart",
            json!({"sheet": s, "op": "insert", "data": "A1:B6", "type": "bar", "legend": "bottom", "series_in": "columns", "colors": "mono2", "place": "E2:K12", "title": "T", "data_labels": true}),
        ),
        (
            "edit_chart",
            json!({"sheet": s, "op": "change", "name": "Chart 1", "type": "pie"}),
        ),
        (
            "edit_chart",
            json!({"sheet": s, "op": "delete", "name": "Chart 1"}),
        ),
        (
            "conditional_format",
            json!({"sheet": s, "op": "add", "range": "B2:B6", "kind": "compare", "test": "greater", "value": 90, "look": "red_fill_dark_red_text"}),
        ),
        (
            "conditional_format",
            json!({"sheet": s, "op": "add", "range": "B2:B6", "kind": "icon_set", "icons": "3Arrows"}),
        ),
        (
            "conditional_format",
            json!({"sheet": s, "op": "add", "range": "B2:B6", "kind": "rank", "rank": 3, "bottom": true}),
        ),
        (
            "conditional_format",
            json!({"sheet": s, "op": "add", "range": "B2:B6", "kind": "color_scale", "colors": ["#FF0000", "#00FF00"]}),
        ),
        (
            "conditional_format",
            json!({"sheet": s, "op": "add", "range": "C2:C6", "kind": "dates", "period": "this_month"}),
        ),
        (
            "conditional_format",
            json!({"sheet": s, "op": "delete", "indexes": [1]}),
        ),
    ]
}

fn card_text(tab: &crate::office::SheetTab, tool: &str, args: &Value, lang: Language) -> String {
    let (facts, before, after) = card(tab, tool, args, lang);
    format!("{facts}\n{before}\n{after}")
}

#[test]
fn every_operation_has_a_card_in_two_languages_without_field_names() {
    let mut tab = table();
    // Something for the change and delete cards to find.
    call(
        &mut tab,
        "edit_chart",
        json!({"sheet": "Sheet1", "op": "insert", "data": "A1:B6", "type": "column"}),
    )
    .unwrap();
    call(
        &mut tab,
        "conditional_format",
        json!({"sheet": "Sheet1", "op": "add", "range": "B2:B6", "kind": "compare", "test": "greater", "value": 5}),
    )
    .unwrap();
    let chart = call(
        &mut tab,
        "read_sheet",
        json!({"sheet": "Sheet1", "include": ["objects"]}),
    )
    .unwrap()["objects"][0]["name"]
        .as_str()
        .unwrap()
        .to_owned();
    let raw: BTreeSet<&str> = PROP_KEYS
        .iter()
        .chain(EXTRA_PROP_KEYS.iter())
        .copied()
        .filter(|k| k.contains('_'))
        .collect();
    for language in [Language::ZhHans, Language::En, Language::De] {
        for (tool, mut args) in every_operation() {
            if args["name"] == "Chart 1" {
                args["name"] = json!(chart);
            }
            let text = card_text(&tab, tool, &args, language);
            assert!(!text.trim().is_empty(), "{language:?} {args}");
            for token in tokens(&text) {
                assert!(
                    !raw.contains(token.as_str()),
                    "{language:?} {tool} {args}: `{token}` in\n{text}"
                );
            }
            // Facts name the sheet and what is done.
            let (facts, _, _) = card(&tab, tool, &args, language);
            assert!(facts.starts_with("Sheet1"), "{facts}");
        }
    }
}

#[test]
fn the_cards_say_what_a_person_reads_in_their_language() {
    let mut tab = table();
    call(
        &mut tab,
        "conditional_format",
        json!({"sheet": "Sheet1", "op": "add", "range": "B2:B6", "kind": "compare", "test": "greater", "value": 5}),
    )
    .unwrap();
    let say = |tab: &crate::office::SheetTab, tool: &str, args: Value, lang| {
        card_text(tab, tool, &args, lang)
    };
    let chart = say(
        &tab,
        "edit_chart",
        json!({"sheet": "Sheet1", "op": "insert", "data": "A1:B6", "type": "bar"}),
        Language::ZhHans,
    );
    assert!(!chart.contains("bar"), "{chart}");
    assert!(
        chart.contains(Language::ZhHans.chart_text().kind_bar),
        "{chart}"
    );
    let rule = say(
        &tab,
        "conditional_format",
        json!({"sheet": "Sheet1", "op": "add", "range": "B2:B6", "kind": "compare", "test": "greater", "value": 90}),
        Language::ZhHans,
    );
    assert!(rule.contains("种类: 单元格值"), "{rule}");
    assert!(rule.contains("判断: 大于"), "{rule}");
    assert!(rule.contains("值: 90"), "{rule}");
    let freeze = say(
        &tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "freeze", "rows": 1, "columns": 0}),
        Language::ZhHans,
    );
    assert!(freeze.contains("冻结 1 行"), "{freeze}");
    assert!(freeze.contains("未冻结窗格"), "{freeze}");
    let freeze = say(
        &tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "freeze", "rows": 2, "columns": 1}),
        Language::En,
    );
    assert!(
        freeze.contains("Freeze top 2 rows, Freeze first 1 columns"),
        "{freeze}"
    );
    // The old rule is the "before" of its deletion.
    let gone = say(
        &tab,
        "conditional_format",
        json!({"sheet": "Sheet1", "op": "delete", "indexes": [1]}),
        Language::En,
    );
    assert!(gone.contains("Cell value"), "{gone}");
    assert!(gone.contains("is greater than"), "{gone}");
    // A format's colours are shown as they will be set.
    let format = say(
        &tab,
        "format_cells",
        json!({"sheet": "Sheet1", "range": "A1:C1", "fill": "yellow", "align": "left", "border": "all"}),
        Language::En,
    );
    assert!(format.contains("#"), "{format}");
    assert!(format.contains("All borders"), "{format}");
    assert!(format.contains("Alignment: Left"), "{format}");
    // The rename card shows the name it replaces.
    let rename = say(
        &tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "rename_sheet", "new_name": "Data"}),
        Language::En,
    );
    assert!(
        rename.contains("Sheet1") && rename.contains("Data"),
        "{rename}"
    );
}
