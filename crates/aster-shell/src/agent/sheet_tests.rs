//! The workbook tools through the whole chain: a scripted model asks for a
//! format, a chart and a rule; the user is asked about each and says yes;
//! each is one undo step; and the cards that ask are worded in the
//! interface language and void once the workbook has changed.

use super::bridge::window;
use super::e2e_tests::{call_of, read, says, turn, undo};
use super::*;
use aster_shell::i18n::Language;
use aster_shell::theme::ThemeMode;

fn call(
    ui: &AppWindow,
    shell: &mut Shell,
    id: TabId,
    tool: &str,
    mut args: Value,
    expect: Option<&str>,
) -> Result<Value, String> {
    args["document"] = json!(id.0.to_string());
    run_on_document(ui, shell, id, tool, &args, expect)
        .map(|text| serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

fn workbook(ui: &AppWindow, shell: &mut Shell) -> TabId {
    let id = shell.open_untitled(DocKind::Sheets);
    after_tab_change(ui, shell);
    let sheet = read(ui, shell, id, "read_sheet", json!({}))["sheet"]
        .as_str()
        .unwrap()
        .to_owned();
    call(
        ui,
        shell,
        id,
        "write_cells",
        json!({"sheet": sheet, "start": "A1", "rows": [
            ["Item", "Sold"], ["Tea", 3], ["Cake", 12], ["Jam", 7]]}),
        None,
    )
    .unwrap();
    id
}

fn sheet_name(ui: &AppWindow, shell: &mut Shell, id: TabId) -> String {
    read(ui, shell, id, "read_sheet", json!({}))["sheet"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn a_model_formats_a_range_inserts_a_chart_and_adds_a_rule_after_the_user_says_yes() {
    let ui = window();
    let mut shell = Shell::new(ThemeMode::Light, Language::En);
    let id = workbook(&ui, &mut shell);
    let sheet = sheet_name(&ui, &mut shell, id);
    let doc = id.0.to_string();
    let outcome = turn(
        &mut shell,
        &[(id, Level::Ask)],
        vec![
            call_of(
                "format_cells",
                json!({"document": doc, "sheet": sheet, "range": "A1:B1", "bold": true, "fill": "#FFFF00"}),
            ),
            call_of(
                "edit_chart",
                json!({"document": doc, "sheet": sheet, "op": "insert", "type": "column",
                       "data": "A1:B4", "title": "Sold", "place": "D2"}),
            ),
            call_of(
                "conditional_format",
                json!({"document": doc, "sheet": sheet, "op": "add", "range": "B2:B4",
                       "kind": "compare", "test": "greater", "value": 5}),
            ),
            says("Done: formatted, charted and highlighted."),
        ],
        Approval::Allow,
        None,
        None,
    );
    assert_eq!(outcome.end.unwrap(), aster_ai::TurnEnd::Finished);
    assert_eq!(
        outcome.asked,
        [
            ("format_cells", Reason::Edit),
            ("edit_chart", Reason::Edit),
            ("conditional_format", Reason::Edit)
        ]
    );
    assert!(
        outcome.results.iter().all(|(_, error)| !error),
        "{:?}",
        outcome.results
    );
    // The first request offered the tools of a workbook.
    for tool in [
        "read_sheet",
        "format_cells",
        "edit_sheet",
        "edit_chart",
        "edit_data",
        "conditional_format",
        "search_document",
    ] {
        assert!(outcome.offered[0].contains(&tool.to_owned()), "{tool}");
    }
    let all = ["formats", "objects", "rules"];
    let after = read(&ui, &mut shell, id, "read_sheet", json!({"include": all}));
    assert!(after["formats"].to_string().contains("#FFFF00"), "{after}");
    assert_eq!(after["objects"][0]["type"], "column");
    assert_eq!(after["rules"][0]["test"], "greater");
    // Each is one undo step, the last first.
    undo(&mut shell);
    let step = read(&ui, &mut shell, id, "read_sheet", json!({"include": all}));
    assert_eq!(step["rules"], json!([]));
    assert_eq!(step["objects"].as_array().unwrap().len(), 1);
    undo(&mut shell);
    let step = read(&ui, &mut shell, id, "read_sheet", json!({"include": all}));
    assert_eq!(step["objects"], json!([]));
    assert!(step["formats"].to_string().contains("#FFFF00"), "{step}");
    undo(&mut shell);
    let step = read(&ui, &mut shell, id, "read_sheet", json!({"include": all}));
    assert_eq!(step["formats"], json!([]));
}

#[test]
fn a_no_to_a_workbook_edit_changes_nothing_and_its_card_is_worded_in_the_interface_language() {
    let ui = window();
    let mut shell = Shell::new(ThemeMode::Light, Language::En);
    let id = workbook(&ui, &mut shell);
    let sheet = sheet_name(&ui, &mut shell, id);
    let doc = id.0.to_string();
    let outcome = turn(
        &mut shell,
        &[(id, Level::Ask)],
        vec![
            call_of(
                "format_cells",
                json!({"document": doc, "sheet": sheet, "range": "A1:B1", "bold": true, "font_size": 14}),
            ),
            call_of(
                "edit_sheet",
                json!({"document": doc, "sheet": sheet, "op": "delete_rows", "range": "2:3"}),
            ),
            says("Understood."),
        ],
        Approval::Deny,
        None,
        None,
    );
    assert_eq!(outcome.requests.len(), 2);
    assert!(outcome.results.iter().all(|(_, error)| *error));
    let plain = read(
        &ui,
        &mut shell,
        id,
        "read_sheet",
        json!({"include": ["formats"]}),
    );
    assert_eq!(plain["formats"], json!([]));
    assert_eq!(plain["rows"][1], json!(["Tea", "3"]));

    let (facts, before, after) = effect(&mut shell, &outcome.requests[0]);
    assert_eq!(facts, format!("{sheet} · Format cells · A1:B1"));
    assert!(
        before.contains("Bold: No") && before.contains("Font size: 11"),
        "{before}"
    );
    assert!(
        after.contains("Bold: Yes") && after.contains("Font size: 14"),
        "{after}"
    );
    let (facts, before, after) = effect(&mut shell, &outcome.requests[1]);
    assert_eq!(facts, format!("{sheet} · Delete rows · 2:3"));
    assert_eq!(before, "Tea\t3\nCake\t12");
    assert_eq!(after, Language::En.strings().approval_nothing);

    shell.language = Language::ZhHans;
    let (facts, before, after) = effect(&mut shell, &outcome.requests[0]);
    assert_eq!(facts, format!("{sheet} · 设置单元格格式 · A1:B1"));
    assert!(
        before.contains("加粗: 否") && before.contains("字号: 11"),
        "{before}"
    );
    assert!(
        after.contains("加粗: 是") && after.contains("字号: 14"),
        "{after}"
    );
    let (facts, ..) = effect(&mut shell, &outcome.requests[1]);
    assert_eq!(facts, format!("{sheet} · 删除行 · 2:3"));
    shell.language = Language::De;
    let (facts, _, after) = effect(&mut shell, &outcome.requests[0]);
    assert_eq!(facts, format!("{sheet} · Zellen formatieren · A1:B1"));
    assert!(after.contains("Fett: ja"), "{after}");
}

#[test]
fn an_approval_is_void_once_the_workbook_has_changed_and_edits_wait_for_typing() {
    let ui = window();
    let mut shell = Shell::new(ThemeMode::Light, Language::En);
    let id = workbook(&ui, &mut shell);
    let sheet = sheet_name(&ui, &mut shell, id);
    let args = json!({"document": id.0.to_string(), "sheet": sheet, "range": "A1", "bold": true});
    let shown = fingerprint_of(&mut shell, id, "format_cells", &args).unwrap();
    // The person works on while the card is open.
    call(
        &ui,
        &mut shell,
        id,
        "write_cells",
        json!({"sheet": sheet, "start": "D1", "rows": [["x"]]}),
        None,
    )
    .unwrap();
    let err = call(
        &ui,
        &mut shell,
        id,
        "format_cells",
        args.clone(),
        Some(&shown),
    )
    .unwrap_err();
    assert_eq!(err, aster_tools::CHANGED_WHILE_ASKING);
    // The card shown again is the one that is honoured.
    let shown = fingerprint_of(&mut shell, id, "format_cells", &args).unwrap();
    call(
        &ui,
        &mut shell,
        id,
        "format_cells",
        args.clone(),
        Some(&shown),
    )
    .unwrap();
    // A reading by anyone is not a change; an undo is.
    let after = fingerprint_of(&mut shell, id, "format_cells", &args).unwrap();
    assert_ne!(after, shown);
    undo(&mut shell);
    assert_ne!(
        fingerprint_of(&mut shell, id, "format_cells", &args).unwrap(),
        after
    );
    // While a cell is typed into, nothing is changed.
    if let Some(Content::Sheet(tab)) = shell.contents.get_mut(&id) {
        tab.view.begin_edit(
            aster_surface::cell_editor::EditMode::Enter,
            Some("7".into()),
        );
    }
    for (tool, extra) in [
        ("format_cells", json!({"range": "A1", "bold": true})),
        ("edit_sheet", json!({"op": "insert_rows", "range": "2"})),
        (
            "edit_data",
            json!({"op": "set_comment", "range": "A1", "text": "x"}),
        ),
        (
            "edit_chart",
            json!({"op": "insert", "type": "pie", "data": "A1:B4"}),
        ),
        ("conditional_format", json!({"op": "delete", "all": true})),
    ] {
        let mut a = json!({"sheet": sheet});
        a.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let err = call(&ui, &mut shell, id, tool, a, None).unwrap_err();
        assert!(err.contains("typing"), "{tool}: {err}");
    }
}

#[test]
fn a_formula_that_reaches_outside_is_refused_in_a_rule_a_list_and_a_cell() {
    let ui = window();
    let mut shell = Shell::new(ThemeMode::Light, Language::En);
    let id = workbook(&ui, &mut shell);
    let sheet = sheet_name(&ui, &mut shell, id);
    let before = read(
        &ui,
        &mut shell,
        id,
        "read_sheet",
        json!({"include": ["rules"]}),
    );
    for (tool, extra) in [
        (
            "conditional_format",
            json!({"op": "add", "range": "B2:B4", "kind": "formula", "formula": "=WEBSERVICE(\"http://x\")"}),
        ),
        (
            "edit_data",
            json!({"op": "set_validation", "range": "B2:B4", "validation": {"allow": "custom", "formula": "=HYPERLINK(\"http://x\")"}}),
        ),
        (
            "edit_data",
            json!({"op": "set_validation", "range": "B2:B4", "validation": {"allow": "list", "source": "=[Other.xlsx]Sheet1!A1:A9"}}),
        ),
        (
            "write_cells",
            json!({"start": "D1", "rows": [["=WEBSERVICE(\"http://x\")"]]}),
        ),
    ] {
        let mut a = json!({"sheet": sheet});
        a.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let err = call(&ui, &mut shell, id, tool, a, None).unwrap_err();
        assert!(err.contains("outside"), "{tool}: {err}");
    }
    let after = read(
        &ui,
        &mut shell,
        id,
        "read_sheet",
        json!({"include": ["rules"]}),
    );
    assert_eq!(before["rules"], after["rules"]);
    assert_eq!(after["validation"], json!([]));
}

#[test]
fn another_kind_of_document_refuses_the_workbook_tools() {
    let ui = window();
    let mut shell = Shell::new(ThemeMode::Light, Language::En);
    let md = shell.open_untitled(DocKind::Markdown);
    after_tab_change(&ui, &mut shell);
    for (tool, args) in [
        (
            "format_cells",
            json!({"sheet": "S", "range": "A1", "bold": true}),
        ),
        (
            "edit_sheet",
            json!({"sheet": "S", "op": "insert_rows", "range": "2"}),
        ),
        ("edit_data", json!({"sheet": "S", "op": "filter_off"})),
        (
            "edit_chart",
            json!({"sheet": "S", "op": "delete", "name": "Chart 1"}),
        ),
        (
            "conditional_format",
            json!({"sheet": "S", "op": "delete", "all": true}),
        ),
    ] {
        let mut args = args;
        args["document"] = json!(md.0.to_string());
        let outcome = turn(
            &mut shell,
            &[(md, Level::Ask)],
            vec![call_of(tool, args), says("ok")],
            Approval::Allow,
            None,
            None,
        );
        // The host refuses it, whatever the policy asked first.
        assert!(outcome.results[0].1, "{tool}: {:?}", outcome.results);
        assert!(
            outcome.results[0].0.contains("does not work on this kind"),
            "{tool}: {:?}",
            outcome.results
        );
    }
}
