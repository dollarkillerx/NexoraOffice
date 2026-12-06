//! The workbook tools on a real tab: each one is dispatched as the
//! assistant would, read back, and undone in one step.

use std::sync::Arc;

use aster_sheets::{CellRef, Line, LineStyle};
use serde_json::{Value, json};

use super::run;
use crate::office::SheetTab;
use crate::theme::{ThemeMode, Tokens};

pub(super) fn tab() -> SheetTab {
    let source = crate::office::blank_workbook("en-US");
    let workbook = aster_ooxml::xlsx::read(source.clone()).unwrap();
    SheetTab::new(
        workbook,
        Arc::new(source),
        None,
        &Tokens::of(ThemeMode::Light),
    )
}

/// A tab with a small table: names, amounts and dates in A1:C6.
pub(super) fn table() -> SheetTab {
    let mut tab = tab();
    call(
        &mut tab,
        "write_cells",
        json!({"sheet": "Sheet1", "start": "A1", "rows": [
            ["Name", "Amount", "Day"],
            ["Tea", 3, "2026-12-01"],
            ["Cake", 12, "2026-12-02"],
            ["Jam", 7, "2026-12-03"],
            ["Tea", 5, "2026-12-04"],
            ["Pie", 9, "2026-12-05"]
        ]}),
    )
    .unwrap();
    tab
}

pub(super) fn call(tab: &mut SheetTab, tool: &str, args: Value) -> Result<Value, String> {
    run(tab, tool, &args, "en-US").map(|(text, _)| serde_json::from_str(&text).unwrap())
}

/// Run an editing tool and check it is one undo step: the steps before
/// grow by exactly one, and one undo brings the version back.
pub(super) fn edit(tab: &mut SheetTab, tool: &str, args: Value) -> Value {
    let depth = tab.history.depth();
    let result = call(tab, tool, args.clone()).unwrap_or_else(|e| panic!("{tool} {args}: {e}"));
    assert_eq!(result["changed"], true, "{tool} {args}: {result}");
    assert_eq!(tab.history.depth(), depth + 1, "{tool} {args} is one step");
    result
}

pub(super) fn undo(tab: &mut SheetTab) {
    let depth = tab.history.depth();
    tab.undo();
    assert_eq!(tab.history.depth(), depth - 1);
}

fn style_of(tab: &SheetTab, at: &str) -> aster_sheets::CellStyle {
    let at = CellRef::parse(at).unwrap();
    let sheet = tab.view.sheet().unwrap();
    tab.view.workbook().style(sheet.style_at(at)).clone()
}

#[test]
fn format_cells_sets_the_look_in_one_undo_step() {
    let mut tab = table();
    edit(
        &mut tab,
        "format_cells",
        json!({"sheet": "Sheet1", "range": "A1:C1", "bold": true, "fill": "#FFFF00",
               "font_color": "red", "align": "center", "font_size": 14, "border": "outline",
               "border_style": "medium"}),
    );
    let head = style_of(&tab, "B1");
    assert!(head.font.bold);
    assert_eq!(head.font.size, 14.0);
    assert!(head.fill.is_some() && head.font.color.is_some());
    assert_eq!(head.align, Some(aster_sheets::HAlign::Center));
    // The outline is on the edge of the range only.
    let medium = Some(Line {
        style: LineStyle::Medium,
        color: None,
    });
    assert_eq!(style_of(&tab, "A1").borders.left, medium);
    assert_eq!(style_of(&tab, "A1").borders.right, None);
    assert_eq!(style_of(&tab, "C1").borders.right, medium);
    assert_eq!(style_of(&tab, "B1").borders.top, medium);
    assert!(!style_of(&tab, "A2").font.bold);
    undo(&mut tab);
    assert!(!style_of(&tab, "B1").font.bold);
    assert_eq!(style_of(&tab, "A1").borders.left, None);
}

#[test]
fn format_cells_sets_numbers_sizes_merges_and_clears() {
    let mut tab = table();
    edit(
        &mut tab,
        "format_cells",
        json!({"sheet": "Sheet1", "range": "B2:B6", "number_format": "0.00"}),
    );
    let read = call(
        &mut tab,
        "read_sheet",
        json!({"sheet": "Sheet1", "range": "B2:B3"}),
    )
    .unwrap();
    assert_eq!(read["rows"], json!([["3.00"], ["12.00"]]));
    edit(
        &mut tab,
        "format_cells",
        json!({"sheet": "Sheet1", "range": "C", "column_width": 20}),
    );
    edit(
        &mut tab,
        "format_cells",
        json!({"sheet": "Sheet1", "range": "2:3", "row_height": 30}),
    );
    edit(
        &mut tab,
        "format_cells",
        json!({"sheet": "Sheet1", "range": "A8:C8", "merge": "merge"}),
    );
    assert!(
        tab.view
            .sheet()
            .unwrap()
            .merges
            .iter()
            .any(|m| m.to_string() == "A8:C8")
    );
    edit(
        &mut tab,
        "format_cells",
        json!({"sheet": "Sheet1", "range": "A8:C8", "merge": "unmerge"}),
    );
    assert!(tab.view.sheet().unwrap().merges.is_empty());
    edit(
        &mut tab,
        "format_cells",
        json!({"sheet": "Sheet1", "range": "A2:C2", "clear": "contents"}),
    );
    let read = call(
        &mut tab,
        "read_sheet",
        json!({"sheet": "Sheet1", "range": "A2:C2"}),
    )
    .unwrap();
    assert_eq!(read["rows"], json!([[]]));
}

#[test]
fn format_cells_refuses_what_it_cannot_do() {
    let mut tab = table();
    for (args, why) in [
        (json!({"sheet": "Sheet1", "range": "A1"}), "nothing to do"),
        (
            json!({"sheet": "Sheet1", "range": "A1", "font_size": 900}),
            "font_size",
        ),
        (
            json!({"sheet": "Sheet1", "range": "A1", "align": "up"}),
            "align",
        ),
        (
            json!({"sheet": "Sheet1", "range": "A:B", "border": "all"}),
            "border",
        ),
        (
            json!({"sheet": "Sheet1", "range": "A1", "fill": "nocolour"}),
            "",
        ),
        (json!({"range": "A1", "bold": true}), "name the sheet"),
        (
            json!({"sheet": "Nope", "range": "A1", "bold": true}),
            "no sheet named",
        ),
    ] {
        let err = call(&mut tab, "format_cells", args.clone()).unwrap_err();
        assert!(err.contains(why), "{args}: {err}");
    }
    // Nothing changed by any of them.
    assert_eq!(tab.history.depth(), 1);
    // Refused while a cell is being typed into.
    tab.view.begin_edit(
        aster_surface::cell_editor::EditMode::Enter,
        Some("x".into()),
    );
    let err = call(
        &mut tab,
        "format_cells",
        json!({"sheet": "Sheet1", "range": "A1", "bold": true}),
    )
    .unwrap_err();
    assert!(err.contains("typing"), "{err}");
}

fn rows(tab: &mut SheetTab, range: &str) -> Value {
    call(
        tab,
        "read_sheet",
        json!({"sheet": "Sheet1", "range": range}),
    )
    .unwrap()["rows"]
        .clone()
}

#[test]
fn edit_sheet_inserts_deletes_and_hides_lines() {
    let mut tab = table();
    edit(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "insert_rows", "range": "2:3"}),
    );
    assert_eq!(
        rows(&mut tab, "A1:A5"),
        json!([["Name"], [], [], ["Tea"], ["Cake"]])
    );
    undo(&mut tab);
    assert_eq!(
        rows(&mut tab, "A1:A3"),
        json!([["Name"], ["Tea"], ["Cake"]])
    );
    edit(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "delete_rows", "range": "2"}),
    );
    assert_eq!(rows(&mut tab, "A1:A2"), json!([["Name"], ["Cake"]]));
    edit(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "insert_columns", "range": "A"}),
    );
    assert_eq!(rows(&mut tab, "A1:B1"), json!([["", "Name"]]));
    edit(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "delete_columns", "range": "A:A"}),
    );
    edit(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "hide_rows", "range": "2:3"}),
    );
    assert!(tab.view.sheet().unwrap().row_sizes.size(1) == 0.0);
    edit(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "unhide_rows", "range": "2:3"}),
    );
    assert!(tab.view.sheet().unwrap().row_sizes.size(1) > 0.0);
    edit(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "hide_columns", "range": "B"}),
    );
    edit(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "unhide_columns", "range": "B"}),
    );
    // Cells shift too.
    edit(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "insert_cells", "range": "A2", "shift": "down"}),
    );
    assert_eq!(rows(&mut tab, "A1:A3"), json!([["Name"], [], ["Cake"]]));
    edit(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "delete_cells", "range": "A2", "shift": "up"}),
    );
    assert_eq!(rows(&mut tab, "A1:A2"), json!([["Name"], ["Cake"]]));
    // A freeze, and no freeze.
    edit(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "freeze", "rows": 1, "columns": 1}),
    );
    assert_eq!(tab.view.sheet().unwrap().frozen, (1, 1));
    edit(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "freeze", "rows": 0, "columns": 0}),
    );
}

#[test]
fn edit_sheet_works_on_whole_sheets() {
    let mut tab = table();
    let added = edit(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "add_sheet", "new_name": "Totals"}),
    );
    assert_eq!(added["new_sheet"], "Totals");
    assert_eq!(tab.view.workbook().sheets.len(), 2);
    edit(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Totals", "op": "rename_sheet", "new_name": "Sums"}),
    );
    edit(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sums", "op": "copy_sheet"}),
    );
    assert_eq!(tab.view.workbook().sheets[2].name, "Sums (2)");
    edit(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sums (2)", "op": "move_sheet", "position": 1}),
    );
    assert_eq!(tab.view.workbook().sheets[0].name, "Sums (2)");
    edit(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sums (2)", "op": "delete_sheet"}),
    );
    assert_eq!(tab.view.workbook().sheets.len(), 2);
    undo(&mut tab);
    assert_eq!(tab.view.workbook().sheets.len(), 3);
    let err = call(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "rename_sheet", "new_name": "sums"}),
    )
    .unwrap_err();
    assert!(err.contains("already called"), "{err}");
    let err = call(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "rename_sheet", "new_name": "a/b"}),
    )
    .unwrap_err();
    assert!(err.contains("cannot have"), "{err}");
}

#[test]
fn edit_sheet_sorts_and_copies() {
    let mut tab = table();
    edit(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "sort", "range": "A1:C6",
        "header": true, "keys": [{"column": "Amount", "order": "desc"}]}),
    );
    assert_eq!(
        rows(&mut tab, "A1:B6"),
        json!([
            ["Name", "Amount"],
            ["Cake", "12"],
            ["Pie", "9"],
            ["Jam", "7"],
            ["Tea", "5"],
            ["Tea", "3"]
        ])
    );
    undo(&mut tab);
    assert_eq!(rows(&mut tab, "A2:A3"), json!([["Tea"], ["Cake"]]));
    edit(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "sort", "range": "A1:C6",
        "header": true, "keys": [{"column": "A"}, {"column": "B", "order": "desc"}]}),
    );
    assert_eq!(
        rows(&mut tab, "A2:B3"),
        json!([["Cake", "12"], ["Jam", "7"]])
    );
    // Copy with and without transposing; what the person copied stays.
    tab.view.select(CellRef::parse("A1").unwrap());
    let before = tab.clip.clone();
    edit(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "copy_range", "range": "A1:B2", "to": "E1"}),
    );
    assert_eq!(
        rows(&mut tab, "E1:F2"),
        json!([["Name", "Amount"], ["Cake", "12"]])
    );
    assert_eq!(tab.clip.is_some(), before.is_some());
    edit(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "copy_range", "range": "A1:B2", "to": "H1", "transpose": true}),
    );
    assert_eq!(
        rows(&mut tab, "H1:I2"),
        json!([["Name", "Cake"], ["Amount", "12"]])
    );
    let err = call(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "sort", "range": "A1:C6",
        "keys": [{"column": "Nope"}]}),
    )
    .unwrap_err();
    assert!(err.contains("no column"), "{err}");
}

#[test]
fn edit_data_filters_rows_and_clears_the_filter() {
    let mut tab = table();
    let on = edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "filter_on", "range": "A1:C6"}),
    );
    assert_eq!(on["filter_range"], "A1:C6");
    // Filter by header text, with a test, then by values, then top.
    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "filter_set",
        "conditions": [{"column": "Amount", "test": "greater", "value": "5"}]}),
    );
    let hidden = |tab: &SheetTab| {
        tab.view
            .sheet()
            .unwrap()
            .auto_filter
            .as_ref()
            .unwrap()
            .hidden
            .len()
    };
    assert_eq!(hidden(&tab), 2);
    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "filter_set",
        "conditions": [{"column": "A", "values": ["Tea"]}, {"column": "B", "none": true}]}),
    );
    assert_eq!(hidden(&tab), 3);
    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "filter_set",
        "conditions": [{"column": "A", "none": true}, {"column": "B", "top": 2}]}),
    );
    assert_eq!(hidden(&tab), 3);
    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "filter_set",
        "conditions": [{"column": "A", "none": true}, {"column": "B", "none": true},
                       {"column": "A", "test": "begins_with", "value": "T"}]}),
    );
    assert_eq!(hidden(&tab), 3);
    undo(&mut tab);
    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "filter_clear"}),
    );
    assert_eq!(hidden(&tab), 0);
    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "filter_off"}),
    );
    assert!(tab.view.sheet().unwrap().auto_filter.is_none());
    for (args, why) in [
        (
            json!({"sheet": "Sheet1", "op": "filter_set", "conditions": [{"column": "A", "none": true}]}),
            "no filter",
        ),
        (json!({"sheet": "Sheet1", "op": "filter_off"}), "no filter"),
    ] {
        assert!(call(&mut tab, "edit_data", args).unwrap_err().contains(why));
    }
    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "filter_on", "range": "A1:C6"}),
    );
    let err = call(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "filter_set",
        "conditions": [{"column": "Z"}]}),
    )
    .unwrap_err();
    assert!(err.contains("no column"), "{err}");
    let err = call(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "filter_set",
        "conditions": [{"column": "A", "date": "someday"}]}),
    )
    .unwrap_err();
    assert!(err.contains("`date`"), "{err}");
}

#[test]
fn edit_data_date_filters_follow_the_day_the_view_was_given() {
    let mut tab = table();
    tab.set_today((2026, 12, 3));
    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "filter_on", "range": "A1:C6"}),
    );
    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "filter_set",
        "conditions": [{"column": "Day", "date": "today"}]}),
    );
    let hidden = &tab
        .view
        .sheet()
        .unwrap()
        .auto_filter
        .as_ref()
        .unwrap()
        .hidden;
    // Only the row of the 3rd stays (row index 3).
    assert_eq!(hidden.iter().copied().collect::<Vec<_>>(), vec![1, 2, 4, 5]);
}

#[test]
fn edit_data_notes_links_and_validation() {
    let mut tab = table();
    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "set_comment", "range": "B2", "text": "Check price"}),
    );
    let at = CellRef::parse("B2").unwrap();
    assert_eq!(tab.view.sheet().unwrap().comments[&at].text, "Check price");
    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "delete_comment", "range": "B2"}),
    );
    assert!(tab.view.sheet().unwrap().comments.is_empty());
    undo(&mut tab);
    assert_eq!(tab.view.sheet().unwrap().comments.len(), 1);

    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "set_link", "range": "A2",
        "url": "https://example.org/tea", "text": "Tea page"}),
    );
    assert_eq!(tab.view.sheet().unwrap().links().len(), 1);
    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "set_link", "range": "A3", "place": "Sheet1!B4"}),
    );
    assert_eq!(tab.view.sheet().unwrap().links().len(), 2);
    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "delete_link", "range": "A3"}),
    );
    assert_eq!(tab.view.sheet().unwrap().links().len(), 1);
    for (args, why) in [
        (
            json!({"sheet": "Sheet1", "op": "set_link", "range": "A4", "url": "file:///etc/passwd"}),
            "http, https or mailto",
        ),
        (
            json!({"sheet": "Sheet1", "op": "set_link", "range": "A4", "url": "javascript:alert(1)"}),
            "http, https or mailto",
        ),
        (
            json!({"sheet": "Sheet1", "op": "set_link", "range": "A4", "place": "Nowhere!A1"}),
            "not a cell",
        ),
        (
            json!({"sheet": "Sheet1", "op": "set_link", "range": "A4"}),
            "`url` or `place`",
        ),
    ] {
        assert!(
            call(&mut tab, "edit_data", args.clone())
                .unwrap_err()
                .contains(why),
            "{args}"
        );
    }

    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "set_validation", "range": "B2:B6",
        "validation": {"allow": "whole", "operator": "between", "value": 1, "value2": 100,
                       "error": "A number from 1 to 100", "input": "Amount"}}),
    );
    assert_eq!(tab.view.sheet().unwrap().validations.len(), 1);
    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "set_validation", "range": "A2:A6",
        "validation": {"allow": "list", "items": ["Tea", "Cake", "Jam"], "alert": "warning"}}),
    );
    assert_eq!(tab.view.sheet().unwrap().validations.len(), 2);
    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "set_validation", "range": "C2:C6",
        "validation": {"allow": "date", "operator": "greater_equal", "value": "2026-12-01"}}),
    );
    let date = tab
        .view
        .sheet()
        .unwrap()
        .validations
        .last()
        .unwrap()
        .first
        .clone();
    assert!(date.parse::<f64>().unwrap() > 40000.0, "{date}");
    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "clear_validation", "range": "A2:C6"}),
    );
    assert!(tab.view.sheet().unwrap().validations.is_empty());
    for (args, why) in [
        (
            json!({"sheet": "Sheet1", "op": "set_validation", "range": "A2", "validation": {"allow": "custom", "formula": "=WEBSERVICE(\"http://x\")"}}),
            "outside",
        ),
        (
            json!({"sheet": "Sheet1", "op": "set_validation", "range": "A2", "validation": {"allow": "list"}}),
            "items",
        ),
        (
            json!({"sheet": "Sheet1", "op": "set_validation", "range": "A2", "validation": {"allow": "whole", "operator": "between", "value": 1}}),
            "value2",
        ),
    ] {
        assert!(
            call(&mut tab, "edit_data", args.clone())
                .unwrap_err()
                .contains(why),
            "{args}"
        );
    }
}

fn charts(tab: &SheetTab) -> Vec<(String, Arc<aster_sheets::chart::Chart>)> {
    tab.view
        .sheet()
        .unwrap()
        .pictures
        .iter()
        .filter_map(|p| p.chart.clone().map(|c| (p.name.clone(), c)))
        .collect()
}

#[test]
fn edit_chart_inserts_changes_and_deletes() {
    let mut tab = table();
    let made = edit(
        &mut tab,
        "edit_chart",
        json!({"sheet": "Sheet1", "op": "insert", "type": "bar", "data": "A1:B6",
               "title": "Sales", "legend": "bottom", "data_labels": true, "place": "E2"}),
    );
    assert_eq!(made["name"], "Chart 1");
    assert_eq!(made["place"], "E2:L16");
    let (name, chart) = charts(&tab).remove(0);
    assert_eq!(name, "Chart 1");
    assert_eq!(chart.title.as_deref(), Some("Sales"));
    assert_eq!(chart.legend, Some(aster_sheets::chart::LegendPos::Bottom));
    // Where it stands: the cells the place names.
    let placement = tab.view.sheet().unwrap().pictures[0].placement;
    match placement {
        aster_sheets::Placement::TwoCell { from, .. } => assert_eq!(from.cell.to_string(), "E2"),
        other => panic!("{other:?}"),
    }
    undo(&mut tab);
    assert!(charts(&tab).is_empty());
    tab.redo();
    edit(
        &mut tab,
        "edit_chart",
        json!({"sheet": "Sheet1", "op": "change", "name": "chart 1", "type": "line",
               "title": "", "x_title": "Item", "y_title": "Sold", "colors": "mono2",
               "legend": "none", "series_in": "rows"}),
    );
    let (_, chart) = charts(&tab).remove(0);
    assert_eq!(chart.title, None);
    assert_eq!(chart.legend, None);
    edit(
        &mut tab,
        "edit_chart",
        json!({"sheet": "Sheet1", "op": "change", "name": "Chart 1", "data": "A1:C6", "data_labels": false}),
    );
    edit(
        &mut tab,
        "edit_chart",
        json!({"sheet": "Sheet1", "op": "delete", "name": "Chart 1"}),
    );
    assert!(charts(&tab).is_empty());
    for (args, why) in [
        (
            json!({"sheet": "Sheet1", "op": "change", "name": "Nope", "title": "x"}),
            "no chart named",
        ),
        (
            json!({"sheet": "Sheet1", "op": "change", "name": "Chart 1"}),
            "no chart named",
        ),
        (
            json!({"sheet": "Sheet1", "op": "insert", "data": "A1:B6"}),
            "`type`",
        ),
        (
            json!({"sheet": "Sheet1", "op": "insert", "type": "pie", "data": "H1:J4"}),
            "empty",
        ),
        (
            json!({"sheet": "Sheet1", "op": "insert", "type": "pie", "data": "A:B"}),
            "cells",
        ),
        (
            json!({"sheet": "Sheet1", "op": "insert", "type": "pie", "data": "Nowhere!A1:B2"}),
            "no sheet named",
        ),
    ] {
        assert!(
            call(&mut tab, "edit_chart", args.clone())
                .unwrap_err()
                .contains(why),
            "{args}"
        );
    }
    // A chart needs numbers.
    let err = call(
        &mut tab,
        "edit_chart",
        json!({"sheet": "Sheet1", "op": "insert", "type": "pie", "data": "A2:A6"}),
    )
    .unwrap_err();
    assert!(err.contains("no numbers"), "{err}");
}

fn rule_count(tab: &SheetTab) -> usize {
    tab.cond_rule_list(true).len()
}

#[test]
fn conditional_format_adds_and_deletes_every_kind() {
    let mut tab = table();
    let sheet = |extra: Value| {
        let mut a = json!({"sheet": "Sheet1", "op": "add", "range": "B2:B6"});
        a.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        a
    };
    for (n, extra) in [
        json!({"kind": "compare", "test": "greater", "value": "5"}),
        json!({"kind": "compare", "test": "between", "value": 3, "value2": "=B3", "look": "light_red_fill"}),
        json!({"kind": "text", "test": "contains", "value": "a", "range": "A2:A6"}),
        json!({"kind": "dates", "period": "this_week", "range": "C2:C6"}),
        json!({"kind": "duplicates", "unique": true, "range": "A2:A6"}),
        json!({"kind": "rank", "rank": 2, "bottom": true, "fill": "#FFCC00", "bold": true}),
        json!({"kind": "average", "above": false}),
        json!({"kind": "data_bar", "color": "#638EC6"}),
        json!({"kind": "color_scale", "colors": ["#F8696B", "#FFEB84", "#63BE7B"]}),
        json!({"kind": "icon_set", "icons": "3Arrows"}),
        json!({"kind": "formula", "formula": "=B2>B3", "font_color": "red"}),
    ]
    .into_iter()
    .enumerate()
    {
        edit(&mut tab, "conditional_format", sheet(extra));
        assert_eq!(rule_count(&tab), n + 1);
    }
    // One undo takes one rule back.
    undo(&mut tab);
    assert_eq!(rule_count(&tab), 10);
    // Delete by number (two at once is one step), by cells, then all.
    edit(
        &mut tab,
        "conditional_format",
        json!({"sheet": "Sheet1", "op": "delete", "indexes": [1, 2]}),
    );
    assert_eq!(rule_count(&tab), 8);
    edit(
        &mut tab,
        "conditional_format",
        json!({"sheet": "Sheet1", "op": "delete", "range": "A2:A6"}),
    );
    assert!(rule_count(&tab) < 8);
    edit(
        &mut tab,
        "conditional_format",
        json!({"sheet": "Sheet1", "op": "delete", "all": true}),
    );
    assert_eq!(rule_count(&tab), 0);
    undo(&mut tab);
    assert!(rule_count(&tab) > 0);
}

#[test]
fn conditional_format_refuses_bad_arguments() {
    let mut tab = table();
    for (args, why) in [
        (json!({"kind": "compare", "test": "greater"}), "`value`"),
        (
            json!({"kind": "compare", "test": "between", "value": 1}),
            "`value2`",
        ),
        (json!({"kind": "dates"}), "`period`"),
        (
            json!({"kind": "color_scale", "colors": ["red"]}),
            "`colors`",
        ),
        (json!({"kind": "icon_set", "icons": "9Arrows"}), "`icons`"),
        (json!({"kind": "formula", "formula": "B2>1"}), "with its ="),
        (
            json!({"kind": "formula", "formula": "=WEBSERVICE(\"http://x\")"}),
            "outside",
        ),
        (
            json!({"kind": "compare", "test": "equal", "value": "=HYPERLINK(\"x\")"}),
            "outside",
        ),
        (json!({"kind": "rank", "rank": 500, "percent": true}), "100"),
        (json!({"kind": "average", "fill": "nocolour"}), ""),
        (json!({}), "`kind`"),
    ] {
        let mut a = json!({"sheet": "Sheet1", "op": "add", "range": "B2:B6"});
        a.as_object_mut()
            .unwrap()
            .extend(args.as_object().unwrap().clone());
        let err = call(&mut tab, "conditional_format", a.clone()).unwrap_err();
        assert!(err.contains(why), "{a}: {err}");
    }
    assert_eq!(rule_count(&tab), 0);
    let err = call(
        &mut tab,
        "conditional_format",
        json!({"sheet": "Sheet1", "op": "delete", "indexes": [3]}),
    )
    .unwrap_err();
    assert!(err.contains("rule numbers"), "{err}");
    let err = call(
        &mut tab,
        "conditional_format",
        json!({"sheet": "Sheet1", "op": "delete"}),
    )
    .unwrap_err();
    assert!(err.contains("needs"), "{err}");
}

#[test]
fn the_words_the_catalogue_lists_are_the_words_the_tools_take() {
    // Every icon set, look and chart style the schema offers is accepted.
    let catalogue = aster_tools::catalogue::tools();
    let schema = |name: &str| {
        let spec = catalogue.iter().find(|t| t.name == name).unwrap();
        spec.schema()
    };
    let words = |schema: &Value, name: &str| -> Vec<String> {
        schema["properties"][name]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect()
    };
    let conditional = schema("conditional_format");
    let mut tab = table();
    for icons in words(&conditional, "icons") {
        edit(
            &mut tab,
            "conditional_format",
            json!({"sheet": "Sheet1", "op": "add", "range": "B2:B6", "kind": "icon_set", "icons": icons}),
        );
    }
    for look in words(&conditional, "look") {
        edit(
            &mut tab,
            "conditional_format",
            json!({"sheet": "Sheet1", "op": "add", "range": "B2:B6", "kind": "average", "look": look}),
        );
    }
    for test in words(&conditional, "test") {
        let kind = if test.contains("contain") || test.ends_with("with") {
            "text"
        } else {
            "compare"
        };
        edit(
            &mut tab,
            "conditional_format",
            json!({"sheet": "Sheet1", "op": "add", "range": "B2:B6", "kind": kind, "test": test, "value": "1", "value2": "9"}),
        );
    }
    for period in words(&conditional, "period") {
        edit(
            &mut tab,
            "conditional_format",
            json!({"sheet": "Sheet1", "op": "add", "range": "C2:C6", "kind": "dates", "period": period}),
        );
    }
    let chart = schema("edit_chart");
    for kind in words(&chart, "type") {
        edit(
            &mut tab,
            "edit_chart",
            json!({"sheet": "Sheet1", "op": "insert", "type": kind, "data": "A1:B6"}),
        );
    }
    for colors in words(&chart, "colors") {
        call(
            &mut tab,
            "edit_chart",
            json!({"sheet": "Sheet1", "op": "change", "name": "Chart 1", "colors": colors}),
        )
        .unwrap();
    }
    for legend in words(&chart, "legend") {
        call(
            &mut tab,
            "edit_chart",
            json!({"sheet": "Sheet1", "op": "change", "name": "Chart 1", "legend": legend}),
        )
        .unwrap();
    }
    let data = schema("edit_data");
    let condition = &data["properties"]["conditions"]["items"]["properties"];
    tab.view.select(CellRef::parse("A1").unwrap());
    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "filter_on", "range": "A1:C6"}),
    );
    for date in condition["date"]["enum"].as_array().unwrap() {
        call(&mut tab, "edit_data", json!({"sheet": "Sheet1", "op": "filter_set", "conditions": [{"column": "Day", "date": date}]})).unwrap();
    }
    for test in condition["test"]["enum"].as_array().unwrap() {
        call(&mut tab, "edit_data", json!({"sheet": "Sheet1", "op": "filter_set", "conditions": [{"column": "Name", "test": test, "value": "T"}]})).unwrap();
    }
    let validation = &data["properties"]["validation"]["properties"];
    for operator in validation["operator"]["enum"].as_array().unwrap() {
        call(&mut tab, "edit_data", json!({"sheet": "Sheet1", "op": "set_validation", "range": "B2:B6", "validation": {"allow": "whole", "operator": operator, "value": 1, "value2": 5}})).unwrap();
    }
    for allow in validation["allow"]["enum"].as_array().unwrap() {
        let mut v = json!({"allow": allow, "value": 1, "value2": 5, "items": ["a", "b"], "formula": "=B2>0"});
        if allow == "date" {
            v["value"] = json!("2026-01-01");
            v["value2"] = json!("2026-12-31");
        }
        call(
            &mut tab,
            "edit_data",
            json!({"sheet": "Sheet1", "op": "set_validation", "range": "B2:B6", "validation": v}),
        )
        .unwrap();
    }
    for alert in validation["alert"]["enum"].as_array().unwrap() {
        call(&mut tab, "edit_data", json!({"sheet": "Sheet1", "op": "set_validation", "range": "B2:B6", "validation": {"allow": "whole", "value": 1, "value2": 5, "alert": alert}})).unwrap();
    }
    // The words of format_cells and edit_sheet.
    let format = schema("format_cells");
    for key in [
        "align",
        "valign",
        "border",
        "border_style",
        "merge",
        "autofit",
        "clear",
    ] {
        for word in words(&format, key) {
            let mut a = json!({"sheet": "Sheet1", "range": "E2:F6"});
            a[key] = json!(word);
            if key == "border_style" {
                a["border"] = json!("all");
            }
            call(&mut tab, "format_cells", a.clone()).unwrap_or_else(|e| panic!("{a}: {e}"));
        }
    }
    let sheet = schema("edit_sheet");
    for shift in words(&sheet, "shift") {
        let op = if shift == "down" || shift == "right" {
            "insert_cells"
        } else {
            "delete_cells"
        };
        call(
            &mut tab,
            "edit_sheet",
            json!({"sheet": "Sheet1", "op": op, "range": "H8:H9", "shift": shift}),
        )
        .unwrap();
    }
    for paste in words(&sheet, "paste") {
        call(&mut tab, "edit_sheet", json!({"sheet": "Sheet1", "op": "copy_range", "range": "A1:B2", "to": "K1", "paste": paste})).unwrap();
    }
}

#[test]
fn read_sheet_includes_what_the_cells_do_not_hold() {
    let mut tab = table();
    edit(
        &mut tab,
        "format_cells",
        json!({"sheet": "Sheet1", "range": "A1:C1", "bold": true, "fill": "#FFFF00", "number_format": "@"}),
    );
    edit(
        &mut tab,
        "format_cells",
        json!({"sheet": "Sheet1", "range": "B2:B6", "number_format": "0.00", "font_color": "red", "border": "all"}),
    );
    edit(
        &mut tab,
        "format_cells",
        json!({"sheet": "Sheet1", "range": "A8:C8", "merge": "merge"}),
    );
    edit(
        &mut tab,
        "format_cells",
        json!({"sheet": "Sheet1", "range": "C", "column_width": 20}),
    );
    edit(
        &mut tab,
        "format_cells",
        json!({"sheet": "Sheet1", "range": "5", "row_height": 30}),
    );
    edit(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "hide_rows", "range": "3"}),
    );
    edit(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "freeze", "rows": 1, "columns": 0}),
    );
    edit(
        &mut tab,
        "edit_chart",
        json!({"sheet": "Sheet1", "op": "insert", "type": "line", "data": "A1:B6", "title": "Sales"}),
    );
    edit(
        &mut tab,
        "conditional_format",
        json!({"sheet": "Sheet1", "op": "add", "range": "B2:B6", "kind": "compare", "test": "greater", "value": "5", "fill": "#00FF00"}),
    );
    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "set_validation", "range": "A2:A6", "validation": {"allow": "list", "items": ["Tea", "Jam"]}}),
    );
    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "filter_on", "range": "A1:C6"}),
    );
    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "filter_set", "conditions": [{"column": "Amount", "test": "greater", "value": "4"}]}),
    );
    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "set_comment", "range": "A2", "text": "Loose leaf"}),
    );
    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "set_link", "range": "A3", "url": "https://example.org"}),
    );
    let all = [
        "formats", "merges", "objects", "rules", "filter", "layout", "comments", "links",
    ];
    let read = call(
        &mut tab,
        "read_sheet",
        json!({"sheet": "Sheet1", "include": all}),
    )
    .unwrap();
    let formats = read["formats"].as_array().unwrap();
    assert!(
        formats.iter().any(|f| f["bold"] == true
            && f["fill"] == "#FFFF00"
            && f["ranges"] == json!(["A1:C1"])),
        "{formats:?}"
    );
    assert!(
        formats.iter().any(|f| f["number_format"] == "0.00"
            && f["ranges"] == json!(["B2:B6"])
            && f["borders"]["left"] == "thin"),
        "{formats:?}"
    );
    assert_eq!(read["merges"], json!(["A8:C8"]));
    assert_eq!(read["objects"][0]["name"], "Chart 1");
    assert_eq!(read["objects"][0]["type"], "line");
    assert_eq!(read["objects"][0]["title"], "Sales");
    assert_eq!(
        read["objects"][0]["data"]
            .as_str()
            .unwrap()
            .replace('$', ""),
        "Sheet1!A1:B6"
    );
    assert_eq!(read["rules"][0]["index"], 1);
    assert_eq!(read["rules"][0]["kind"], "compare");
    assert_eq!(read["rules"][0]["test"], "greater");
    assert_eq!(read["rules"][0]["fill"], "#00FF00");
    assert_eq!(read["validation"][0]["items"], json!(["Tea", "Jam"]));
    assert_eq!(read["filter"]["range"], "A1:C6");
    assert_eq!(read["filter"]["columns"][0]["test"], "greater");
    assert_eq!(read["layout"]["frozen_rows"], 1);
    // The hidden row 3, and row 2 the filter hides.
    assert_eq!(read["layout"]["hidden_rows"], json!(["2", "3"]));
    assert_eq!(read["layout"]["column_widths"][0]["columns"], "C");
    assert_eq!(read["layout"]["column_widths"][0]["chars"], 20.0);
    assert_eq!(read["layout"]["row_heights"][0]["points"], 30.0);
    assert_eq!(read["comments"][0]["cell"], "A2");
    assert_eq!(read["links"][0]["url"], "https://example.org");
    // Without `include` there is none of it, and a bad word is refused.
    let plain = call(&mut tab, "read_sheet", json!({"sheet": "Sheet1"})).unwrap();
    for key in all {
        assert!(plain.get(key).is_none(), "{key}");
    }
    assert!(
        call(
            &mut tab,
            "read_sheet",
            json!({"sheet": "Sheet1", "include": ["colours"]})
        )
        .unwrap_err()
        .contains("`include`")
    );
    // A deleted rule's number comes from this list.
    edit(
        &mut tab,
        "conditional_format",
        json!({"sheet": "Sheet1", "op": "delete", "indexes": [read["rules"][0]["index"]]}),
    );
    let read = call(&mut tab, "read_sheet", json!({"include": ["rules"]})).unwrap();
    assert_eq!(read["rules"], json!([]));
}

#[test]
fn search_document_finds_text_in_every_sheet() {
    let mut tab = table();
    edit(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "add_sheet", "new_name": "Other"}),
    );
    call(&mut tab, "write_cells", json!({"sheet": "Other", "start": "B2", "rows": [["a tea break", "=CONCAT(\"Tea\",\"pot\")"]]})).unwrap();
    let found = call(&mut tab, "search_document", json!({"query": "TEA"})).unwrap();
    assert_eq!(found["matches"], 4);
    assert_eq!(found["found"][0]["sheet"], "Sheet1");
    assert!(
        found["found"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["sheet"] == "Other" && f["cell"] == "B2" && f["value"] == "a tea break")
    );
    let found = call(
        &mut tab,
        "search_document",
        json!({"query": "Tea", "case_sensitive": true}),
    )
    .unwrap();
    // Two cells and the formula that spells it.
    assert_eq!(found["matches"], 3);
    let err = call(
        &mut tab,
        "search_document",
        json!({"query": "T.a", "regex": true}),
    )
    .unwrap_err();
    assert!(err.contains("literally"), "{err}");
    assert_eq!(
        call(&mut tab, "search_document", json!({"query": "zzz"})).unwrap()["matches"],
        0
    );
}

#[test]
fn each_call_is_its_own_step_and_undo_takes_back_only_the_last() {
    let mut tab = table();
    edit(
        &mut tab,
        "format_cells",
        json!({"sheet": "Sheet1", "range": "A1:B1", "bold": true, "fill": "#FFFF00"}),
    );
    edit(
        &mut tab,
        "edit_chart",
        json!({"sheet": "Sheet1", "op": "insert", "type": "column", "data": "A1:B4", "place": "D2"}),
    );
    edit(
        &mut tab,
        "conditional_format",
        json!({"sheet": "Sheet1", "op": "add", "range": "B2:B4", "kind": "compare", "test": "greater", "value": 5}),
    );
    undo(&mut tab);
    undo(&mut tab);
    let read = call(
        &mut tab,
        "read_sheet",
        json!({"include": ["formats", "objects"]}),
    )
    .unwrap();
    assert_eq!(read["objects"], json!([]));
    assert!(read["formats"].to_string().contains("#FFFF00"), "{read}");
}

#[test]
fn a_call_of_several_commands_undoes_and_redoes_as_one() {
    let mut tab = table();
    // A chart with a title, a legend and labels: four commands.
    edit(
        &mut tab,
        "edit_chart",
        json!({"sheet": "Sheet1", "op": "insert", "type": "column", "data": "A1:B6",
        "title": "Sold", "legend": "top", "data_labels": true}),
    );
    let (_, chart) = charts(&tab).remove(0);
    assert_eq!(chart.title.as_deref(), Some("Sold"));
    undo(&mut tab);
    assert!(charts(&tab).is_empty());
    tab.redo();
    let (_, chart) = charts(&tab).remove(0);
    assert_eq!(chart.title.as_deref(), Some("Sold"));
    assert_eq!(chart.legend, Some(aster_sheets::chart::LegendPos::Top));
    // A filter on two columns.
    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "filter_on", "range": "A1:C6"}),
    );
    edit(
        &mut tab,
        "edit_data",
        json!({"sheet": "Sheet1", "op": "filter_set", "conditions": [
        {"column": "A", "values": ["Tea", "Jam"]}, {"column": "B", "test": "greater", "value": 3}]}),
    );
    let hidden = |tab: &SheetTab| {
        tab.view
            .sheet()
            .unwrap()
            .auto_filter
            .as_ref()
            .unwrap()
            .hidden
            .len()
    };
    assert_eq!(hidden(&tab), 3);
    undo(&mut tab);
    assert_eq!(hidden(&tab), 0);
    tab.redo();
    assert_eq!(hidden(&tab), 3);
    let filter = tab.view.sheet().unwrap().auto_filter.clone().unwrap();
    assert_eq!((filter.columns.len(), filter.rules.len()), (1, 1));
    // Formats and a fill in one call keep their styles through undo, redo.
    edit(
        &mut tab,
        "format_cells",
        json!({"sheet": "Sheet1", "range": "A1:C1", "bold": true, "fill": "#00FF00", "border": "all"}),
    );
    undo(&mut tab);
    tab.redo();
    assert!(style_of(&tab, "B1").font.bold);
    assert!(style_of(&tab, "B1").borders.left.is_some());
}

/// What the tools did reaches the file through the real writer and comes
/// back when the file is read again: looks, sizes, merges, the freeze, a
/// filter, notes, links, checks on input, rules and a chart.
#[test]
fn what_the_tools_did_survives_a_save_and_a_reload() {
    let mut tab = table();
    let sheet = |extra: Value| {
        let mut a = json!({"sheet": "Sheet1"});
        a.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        a
    };
    edit(
        &mut tab,
        "format_cells",
        sheet(json!({"range": "A1:C1", "bold": true, "fill": "#FFFF00", "align": "center"})),
    );
    edit(
        &mut tab,
        "format_cells",
        sheet(json!({"range": "B2:B6", "number_format": "0.00"})),
    );
    edit(
        &mut tab,
        "format_cells",
        sheet(json!({"range": "D", "column_width": 24})),
    );
    edit(
        &mut tab,
        "format_cells",
        sheet(json!({"range": "A8:C8", "merge": "merge"})),
    );
    edit(
        &mut tab,
        "edit_sheet",
        sheet(json!({"op": "freeze", "rows": 1, "columns": 1})),
    );
    edit(
        &mut tab,
        "edit_data",
        sheet(json!({"op": "set_comment", "range": "B2", "text": "Check price"})),
    );
    edit(
        &mut tab,
        "edit_data",
        sheet(json!({"op": "set_link", "range": "A2", "url": "https://example.org/tea"})),
    );
    edit(
        &mut tab,
        "edit_data",
        sheet(json!({"op": "set_validation", "range": "B2:B6",
        "validation": {"allow": "whole", "operator": "between", "value": 1, "value2": 100}})),
    );
    edit(
        &mut tab,
        "conditional_format",
        sheet(json!({"op": "add", "range": "B2:B6",
        "kind": "compare", "test": "greater", "value": "5"})),
    );
    edit(
        &mut tab,
        "edit_chart",
        sheet(json!({"op": "insert", "type": "bar", "data": "A1:B6",
        "title": "Sales", "place": "E2"})),
    );
    edit(
        &mut tab,
        "edit_data",
        sheet(json!({"op": "filter_on", "range": "A1:C6"})),
    );
    edit(
        &mut tab,
        "edit_data",
        sheet(json!({"op": "filter_set",
        "conditions": [{"column": "Amount", "test": "greater", "value": "5"}]})),
    );

    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("tools.xlsx");
    let job = tab.begin_save_to(Some(&file)).unwrap();
    let written = job.write(&file).unwrap();
    tab.finish_save(&job, &file, Some(written));
    let Ok(crate::office::Loaded::Workbook(again, _)) = crate::office::load(&file) else {
        panic!("the saved file loads");
    };
    let sheet = &again.sheets[0];
    let at = |a: &str| CellRef::parse(a).unwrap();
    let head = again.style(sheet.style_at(at("B1")));
    assert!(head.font.bold);
    assert!(head.fill.is_some());
    assert_ne!(
        again.style(sheet.style_at(at("B3"))).format,
        again.style(sheet.style_at(at("A3"))).format
    );
    assert_eq!(
        sheet.columns.size(3),
        tab.view.sheet().unwrap().columns.size(3)
    );
    assert_eq!(sheet.merges.len(), 1);
    assert_eq!(sheet.frozen, (1, 1));
    assert_eq!(sheet.comments[&at("B2")].text, "Check price");
    assert_eq!(sheet.links().len(), 1);
    assert_eq!(sheet.validations.len(), 1);
    assert_eq!(sheet.cond_formats.len(), 1);
    assert_eq!(
        sheet.pictures.iter().filter(|p| p.chart.is_some()).count(),
        1
    );
    assert_eq!(sheet.auto_filter.as_ref().unwrap().hidden.len(), 2);
}

fn chart_refs(
    chart: &aster_sheets::chart::Chart,
) -> Vec<(Option<String>, Option<String>, Option<String>)> {
    chart.plots[0]
        .series
        .iter()
        .map(|s| {
            let f = |x: &Option<aster_sheets::chart::Source>| {
                x.as_ref().and_then(|s| s.formula.clone())
            };
            (f(&s.name), f(&s.categories), f(&s.values))
        })
        .collect()
}

#[test]
fn edit_chart_charts_columns_that_are_not_next_to_each_other() {
    let mut tab = table();
    // Names against the third column, leaving the amounts out.
    let made = edit(
        &mut tab,
        "edit_chart",
        json!({"sheet": "Sheet1", "op": "insert", "type": "column", "data": "A1:A6,C1:C6"}),
    );
    // By default the chart stands right of the data.
    assert_eq!(made["place"], "E1:L15");
    let (_, chart) = charts(&tab).remove(0);
    assert_eq!(
        chart_refs(&chart),
        vec![(
            Some("Sheet1!$C$1".to_owned()),
            Some("Sheet1!$A$2:$A$6".to_owned()),
            Some("Sheet1!$C$2:$C$6".to_owned()),
        )]
    );
    // It reads back as the areas it was made from.
    let objects = call(
        &mut tab,
        "read_sheet",
        json!({"sheet": "Sheet1", "include": ["objects"]}),
    )
    .unwrap();
    assert_eq!(
        objects["objects"][0]["data"],
        "Sheet1!$A$1:$A$6,Sheet1!$C$1:$C$6"
    );
    // One undo step.
    undo(&mut tab);
    assert!(charts(&tab).is_empty());
    tab.redo();
    // A column put between the areas moves the second one; changing the
    // data to other areas works the same way, with the sheet named or not.
    edit(
        &mut tab,
        "edit_sheet",
        json!({"sheet": "Sheet1", "op": "insert_columns", "range": "B"}),
    );
    let (_, chart) = charts(&tab).remove(0);
    assert_eq!(chart_refs(&chart)[0].2.as_deref(), Some("Sheet1!$D$2:$D$6"));
    edit(
        &mut tab,
        "edit_chart",
        json!({"sheet": "Sheet1", "op": "change", "name": "Chart 1", "data": "Sheet1!A1:A6,Sheet1!C1:C6"}),
    );
    let (_, chart) = charts(&tab).remove(0);
    assert_eq!(chart_refs(&chart)[0].2.as_deref(), Some("Sheet1!$C$2:$C$6"));
    // Saved and read again, the formulas are the ones Excel would write.
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("areas.xlsx");
    let job = tab.begin_save_to(Some(&file)).unwrap();
    let written = job.write(&file).unwrap();
    tab.finish_save(&job, &file, Some(written));
    let Ok(crate::office::Loaded::Workbook(again, _)) = crate::office::load(&file) else {
        panic!("the saved file loads");
    };
    let chart = again.sheets[0].pictures[0].chart.clone().unwrap();
    assert_eq!(
        chart_refs(&chart),
        vec![(
            Some("Sheet1!$C$1".to_owned()),
            Some("Sheet1!$A$2:$A$6".to_owned()),
            Some("Sheet1!$C$2:$C$6".to_owned()),
        )]
    );
    assert_eq!(
        again.chart_data_text(&chart).as_deref(),
        Some("Sheet1!$A$1:$A$6,Sheet1!$C$1:$C$6")
    );
    // Areas that do not line up say so; so do series the areas forbid.
    for (data, series_in) in [("A1:A6,C1:C5", None), ("A1:A6,C1:C6", Some("rows"))] {
        let mut a = json!({"sheet": "Sheet1", "op": "insert", "type": "line", "data": data});
        if let Some(w) = series_in {
            a["series_in"] = json!(w);
        }
        let err = call(&mut tab, "edit_chart", a).unwrap_err();
        assert!(err.contains("do not line up"), "{data}: {err}");
    }
    let err = call(
        &mut tab,
        "edit_chart",
        json!({"sheet": "Sheet1", "op": "insert", "type": "line", "data": "A1:A6,Other!C1:C6"}),
    )
    .unwrap_err();
    assert!(err.contains("no sheet named"), "{err}");
}
