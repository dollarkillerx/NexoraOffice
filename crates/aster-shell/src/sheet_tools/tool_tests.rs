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
    let medium = Some(Line { style: LineStyle::Medium, color: None });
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
    let read = call(&mut tab, "read_sheet", json!({"sheet": "Sheet1", "range": "B2:B3"})).unwrap();
    assert_eq!(read["rows"], json!([["3.00"], ["12.00"]]));
    edit(&mut tab, "format_cells", json!({"sheet": "Sheet1", "range": "C", "column_width": 20}));
    edit(&mut tab, "format_cells", json!({"sheet": "Sheet1", "range": "2:3", "row_height": 30}));
    edit(&mut tab, "format_cells", json!({"sheet": "Sheet1", "range": "A8:C8", "merge": "merge"}));
    assert!(tab.view.sheet().unwrap().merges.iter().any(|m| m.to_string() == "A8:C8"));
    edit(&mut tab, "format_cells", json!({"sheet": "Sheet1", "range": "A8:C8", "merge": "unmerge"}));
    assert!(tab.view.sheet().unwrap().merges.is_empty());
    edit(&mut tab, "format_cells", json!({"sheet": "Sheet1", "range": "A2:C2", "clear": "contents"}));
    let read = call(&mut tab, "read_sheet", json!({"sheet": "Sheet1", "range": "A2:C2"})).unwrap();
    assert_eq!(read["rows"], json!([[]]));
}

#[test]
fn format_cells_refuses_what_it_cannot_do() {
    let mut tab = table();
    for (args, why) in [
        (json!({"sheet": "Sheet1", "range": "A1"}), "nothing to do"),
        (json!({"sheet": "Sheet1", "range": "A1", "font_size": 900}), "font_size"),
        (json!({"sheet": "Sheet1", "range": "A1", "align": "up"}), "align"),
        (json!({"sheet": "Sheet1", "range": "A:B", "border": "all"}), "border"),
        (json!({"sheet": "Sheet1", "range": "A1", "fill": "nocolour"}), ""),
        (json!({"range": "A1", "bold": true}), "name the sheet"),
        (json!({"sheet": "Nope", "range": "A1", "bold": true}), "no sheet named"),
    ] {
        let err = call(&mut tab, "format_cells", args.clone()).unwrap_err();
        assert!(err.contains(why), "{args}: {err}");
    }
    // Nothing changed by any of them.
    assert_eq!(tab.history.depth(), 1);
    // Refused while a cell is being typed into.
    tab.view.begin_edit(aster_surface::cell_editor::EditMode::Enter, Some("x".into()));
    let err = call(&mut tab, "format_cells", json!({"sheet": "Sheet1", "range": "A1", "bold": true}))
        .unwrap_err();
    assert!(err.contains("typing"), "{err}");
}
