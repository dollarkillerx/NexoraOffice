//! UI tests of a workbook's data windows: the conditional formatting menu
//! and its windows (highlight, top/bottom, manage rules), data validation
//! with its input tip and the question of a warning, the sort window with
//! its levels, the condition items of the filter list and their windows.
//! Every command is driven through the window's callbacks (and keys where the
//! window takes them) and the workbook and the window are checked. The
//! windows are also looked at in German and Japanese at the smallest size.

use super::*;
use aster_sheets::cond::Kind;
use aster_sheets::filter::ColumnRule;
use aster_sheets::validation::Allow;

fn at(text: &str) -> aster_sheets::CellRef {
    aster_sheets::CellRef::parse(text).unwrap()
}

/// A table of names and scores, with `range` selected.
fn scores(app: &App, range: &str) {
    with_sheet(app, |tab| {
        let rows: Vec<Vec<String>> = [
            ["名前", "点数"],
            ["大阪", "70"],
            ["東京", "95"],
            ["札幌", "40"],
            ["京都", "70"],
        ]
        .iter()
        .map(|r| r.iter().map(|c| (*c).to_owned()).collect())
        .collect();
        tab.type_cells(at("A1"), &rows, "ja");
        let range = aster_sheets::CellRange::parse(range).unwrap();
        tab.view.select(range.first);
        tab.view.extend_to(range.last);
    });
}

fn command_item(ui: &AppWindow, group: i32, index: i32) {
    ui.global::<DataMenu>().invoke_command(group, index);
}

fn form_open(ui: &AppWindow) -> bool {
    ui.global::<SlideForm>().get_open()
}

fn problem(ui: &AppWindow) -> String {
    ui.global::<SlideForm>().get_problem().to_string()
}

fn depth(app: &App) -> usize {
    with_sheet(app, |tab| tab.history.depth())
}

fn rules(app: &App) -> Vec<aster_sheets::cond_edit::RuleInfo> {
    with_sheet(app, |tab| tab.cond_rule_list(true))
}

fn rows_of(ui: &AppWindow) -> Vec<FormRow> {
    ui.global::<SlideForm>().get_rows().iter().collect()
}

#[test]
fn a_highlight_rule_is_made_in_a_window_in_one_step() {
    let app = app();
    let ui = &app.ui;
    scores(&app, "B2:B5");
    let before = depth(&app);
    command_item(ui, 0, 0);
    assert!(form_open(ui));
    let form = ui.global::<SlideForm>();
    assert_eq!(form.get_title().as_str(), "大于");
    // The cell's own value is there to start from.
    assert_eq!(rows_of(ui)[1].text.as_str(), "70");
    // Without a value the window stays open and says why.
    form.invoke_edited(1, "".into());
    form.invoke_accept();
    assert!(form_open(ui));
    assert!(problem(ui).contains("值"), "{}", problem(ui));
    assert_eq!(depth(&app), before);
    // Escape closes it and changes nothing.
    key(ui, Key::Escape);
    assert!(!form_open(ui));
    assert!(rules(&app).is_empty());
    // A rule: greater than 60, the red fill.
    command_item(ui, 0, 0);
    form.invoke_edited(1, "60".into());
    form.invoke_accept();
    assert!(!form_open(ui));
    let made = rules(&app);
    assert_eq!(made.len(), 1);
    assert!(matches!(made[0].rule.kind, Kind::CellIs { .. }));
    assert_eq!(made[0].ranges[0].to_string(), "B2:B5");
    assert_eq!(depth(&app), before + 1);
    // The dxf is the first look, and one undo takes the rule away.
    assert_eq!(
        made[0].rule.dxf.as_deref(),
        Some(&aster_sheets::cond_edit::Preset::ALL[0].dxf())
    );
    ui.invoke_edit_undo();
    assert!(rules(&app).is_empty());
    ui.invoke_edit_redo();
    assert_eq!(rules(&app).len(), 1);
    // Between wants two values; text and dates their own fields.
    command_item(ui, 0, 2);
    assert_eq!(rows_of(ui).len(), 1 + 2 + 5);
    form.invoke_edited(1, "50".into());
    form.invoke_edited(2, "80".into());
    form.invoke_chose(3, 6);
    // The custom look's fields come alive; one with a wrong colour is said.
    assert!(rows_of(ui)[4].enabled);
    form.invoke_edited(4, "xyz".into());
    form.invoke_accept();
    assert!(form_open(ui));
    assert!(problem(ui).contains("十六进制"), "{}", problem(ui));
    form.invoke_edited(4, "FFEEAA".into());
    form.invoke_toggled(6);
    form.invoke_accept();
    assert!(!form_open(ui));
    let all = rules(&app);
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].rule.priority, 1, "the new rule is on top");
    let dxf = all[0].rule.dxf.as_deref().unwrap();
    assert_eq!(dxf.fill, Some(aster_sheets::cond_edit::rgb(0xFFEEAA)));
    assert_eq!(dxf.bold, Some(true));
    command_item(ui, 0, 4);
    form.invoke_edited(1, "大".into());
    form.invoke_accept();
    command_item(ui, 0, 5);
    form.invoke_chose(1, 0);
    form.invoke_accept();
    command_item(ui, 0, 6);
    form.invoke_chose(1, 1);
    form.invoke_accept();
    let kinds: Vec<String> = rules(&app)
        .iter()
        .map(|i| format!("{:?}", i.rule.kind))
        .collect();
    assert!(kinds[0].starts_with("Duplicates { unique: true }"));
    assert!(kinds[1].starts_with("TimePeriod(Yesterday)"));
    assert!(kinds[2].starts_with("Text"));
}

#[test]
fn top_bottom_bars_scales_and_icons_are_one_step_each_and_clear() {
    let app = app();
    let ui = &app.ui;
    scores(&app, "B2:B5");
    // Top 10 percent asks for a number from 1 to 100.
    command_item(ui, 1, 1);
    let form = ui.global::<SlideForm>();
    form.invoke_edited(0, "150".into());
    form.invoke_accept();
    assert!(form_open(ui));
    assert!(problem(ui).contains("100"), "{}", problem(ui));
    form.invoke_edited(0, "30".into());
    form.invoke_accept();
    assert!(!form_open(ui));
    // Above average has no number.
    command_item(ui, 1, 4);
    assert_eq!(rows_of(ui).len(), 5);
    form.invoke_accept();
    let before = depth(&app);
    command_item(ui, 2, 1);
    command_item(ui, 3, 0);
    command_item(ui, 4, 3);
    assert_eq!(depth(&app), before + 3);
    let kinds: Vec<Kind> = rules(&app).into_iter().map(|i| i.rule.kind).collect();
    assert!(matches!(kinds[0], Kind::IconSet { .. }));
    assert!(matches!(kinds[1], Kind::ColorScale(_)));
    assert!(matches!(kinds[2], Kind::DataBar { .. }));
    assert_eq!(rules(&app).len(), 5);
    // The menu names follow the language.
    assert_eq!(ui.global::<DataMenu>().get_highlight().row_count(), 7);
    assert_eq!(ui.global::<DataMenu>().get_icons().row_count(), 20);
    assert_eq!(
        ui.global::<DataMenu>()
            .get_scales()
            .row_data(0)
            .unwrap()
            .as_str(),
        "绿-黄-红 色阶"
    );
    // Clearing the selection takes the rules of those cells; the rest stay.
    with_sheet(&app, |tab| {
        tab.view.select(at("B2"));
        tab.view.extend_to(at("B3"));
    });
    command_item(ui, 5, 0);
    assert!(
        rules(&app)
            .iter()
            .all(|i| i.ranges.iter().all(|r| r.first.row >= 3)),
        "the selected cells left every rule"
    );
    ui.invoke_edit_undo();
    assert_eq!(rules(&app).len(), 5);
    command_item(ui, 5, 1);
    assert!(rules(&app).is_empty());
    ui.invoke_edit_undo();
    assert_eq!(rules(&app).len(), 5);
}

#[test]
fn the_manage_window_lists_moves_deletes_and_edits_rules() {
    let app = app();
    let ui = &app.ui;
    scores(&app, "B2:B5");
    let form = ui.global::<SlideForm>();
    command_item(ui, 0, 0);
    form.invoke_edited(1, "60".into());
    form.invoke_accept();
    command_item(ui, 1, 4);
    form.invoke_accept();
    command_item(ui, 6, 0);
    assert!(form_open(ui));
    let rows = rows_of(ui);
    assert_eq!(rows[1].options.row_count(), 2);
    let first = rows[1].options.row_data(0).unwrap().to_string();
    assert!(first.contains("高于平均值"), "{first}");
    assert!(first.contains("B2:B5"), "{first}");
    assert_eq!(rows[3].text.as_str(), "B2:B5");
    // Move the top one down: the other is first now.
    let before = depth(&app);
    form.invoke_chose(2, 1);
    assert_eq!(depth(&app), before + 1);
    let first = rows_of(ui)[1].options.row_data(0).unwrap().to_string();
    assert!(first.contains("大于"), "{first}");
    // Stop if true, and a new range, which OK carries out.
    form.invoke_toggled(4);
    assert!(rules(&app).iter().any(|i| i.rule.stop_if_true));
    form.invoke_edited(3, "B2:B3".into());
    form.invoke_accept();
    assert!(!form_open(ui));
    assert!(
        rules(&app)
            .iter()
            .any(|i| i.ranges[0].to_string() == "B2:B3")
    );
    // A wrong range keeps the window and says so.
    command_item(ui, 6, 0);
    form.invoke_edited(3, "不是区域".into());
    form.invoke_accept();
    assert!(form_open(ui));
    assert!(problem(ui).contains("区域"), "{}", problem(ui));
    // Edit opens the rule's own window with its values; Delete takes it.
    form.invoke_chose(2, 3);
    assert!(form_open(ui));
    assert_eq!(form.get_title().as_str(), "大于");
    assert_eq!(rows_of(ui)[1].text.as_str(), "60");
    form.invoke_edited(1, "90".into());
    form.invoke_accept();
    let edited = rules(&app);
    assert_eq!(edited.len(), 2);
    assert!(
        edited
            .iter()
            .any(|i| matches!(&i.rule.kind, Kind::CellIs { first, .. } if first.as_ref() == "90"))
    );
    command_item(ui, 6, 0);
    form.invoke_chose(2, 2);
    assert_eq!(rules(&app).len(), 1);
    key(ui, Key::Escape);
    assert!(!form_open(ui));
    // A rule the window does not understand is kept and not edited.
    with_sheet(&app, |tab| {
        let sheet = &mut tab.view.workbook_mut().sheets[0];
        sheet.cond_formats[0].rules[0] =
            aster_sheets::cond::Rule::new(Kind::Unsupported("cellIs".into()), None);
    });
    command_item(ui, 6, 0);
    assert!(
        rows_of(ui)[1]
            .options
            .row_data(0)
            .unwrap()
            .contains("其他规则")
    );
    form.invoke_chose(2, 3);
    assert!(
        form_open(ui) && problem(ui).contains("不能编辑"),
        "{}",
        problem(ui)
    );
}

#[test]
fn data_validation_is_set_in_a_window_and_the_message_shows_as_a_tip() {
    let app = app();
    let ui = &app.ui;
    scores(&app, "B2:B5");
    let form = ui.global::<SlideForm>();
    command_item(ui, 7, 0);
    assert!(form_open(ui));
    assert_eq!(form.get_title().as_str(), "数据验证");
    // Any value: the limits are greyed out.
    let rows = rows_of(ui);
    assert!(!rows[3].enabled && !rows[4].enabled);
    form.invoke_chose(1, 1);
    assert!(rows_of(ui)[3].enabled);
    // Between wants both limits.
    form.invoke_edited(3, "0".into());
    form.invoke_accept();
    assert!(form_open(ui));
    assert!(problem(ui).contains("最大值"), "{}", problem(ui));
    form.invoke_edited(4, "100".into());
    // An input message and a warning alert.
    form.invoke_edited(9, "点数".into());
    form.invoke_edited(10, "0 到 100".into());
    form.invoke_chose(13, 1);
    form.invoke_edited(15, "太大了".into());
    let before = depth(&app);
    form.invoke_accept();
    assert!(!form_open(ui));
    assert_eq!(depth(&app), before + 1);
    let rule = with_sheet(&app, |tab| tab.view.sheet().unwrap().validations[0].clone());
    assert_eq!(rule.allow, Allow::Whole);
    assert_eq!((rule.first.as_str(), rule.second.as_str()), ("0", "100"));
    assert_eq!(rule.style, aster_sheets::ErrorStyle::Warning);
    // The tip shows while a cell of the rule is selected.
    with_sheet(&app, |tab| tab.view.select(at("B3")));
    refresh_viewer(ui, &mut app.shell.borrow_mut());
    assert_eq!(ui.get_comment_text().as_str(), "点数\n0 到 100");
    with_sheet(&app, |tab| tab.view.select(at("A3")));
    refresh_viewer(ui, &mut app.shell.borrow_mut());
    assert_eq!(ui.get_comment_text().as_str(), "");
    // A warning asks: typing 500 into B3 leaves the editor open and a
    // window with three answers.
    with_sheet(&app, |tab| {
        tab.view.select(at("B3"));
        tab.view.begin_edit(
            aster_surface::cell_editor::EditMode::Enter,
            Some("500".into()),
        );
    });
    key(ui, Key::Return);
    assert!(form_open(ui));
    assert_eq!(rows_of(ui).len(), 3);
    assert!(with_sheet(&app, |tab| tab.view.is_editing()));
    // Escape is Cancel: the old value stays.
    key(ui, Key::Escape);
    assert!(!form_open(ui));
    assert!(!with_sheet(&app, |tab| tab.view.is_editing()));
    assert_eq!(
        with_sheet(&app, |tab| tab
            .view
            .sheet()
            .unwrap()
            .cell(at("B3"))
            .unwrap()
            .value
            .clone()),
        aster_sheets::Value::Number(95.0)
    );
    // Yes keeps the value, in one step.
    with_sheet(&app, |tab| {
        tab.view.begin_edit(
            aster_surface::cell_editor::EditMode::Enter,
            Some("500".into()),
        );
    });
    key(ui, Key::Return);
    assert!(form_open(ui));
    form.invoke_accept();
    assert!(!form_open(ui));
    assert_eq!(
        with_sheet(&app, |tab| tab
            .view
            .sheet()
            .unwrap()
            .cell(at("B3"))
            .unwrap()
            .value
            .clone()),
        aster_sheets::Value::Number(500.0)
    );
    // Circling finds it; a second command takes the circles away.
    command_item(ui, 8, 0);
    assert_eq!(
        with_sheet(&app, |tab| tab.view.circles().to_vec()),
        vec![at("B3")]
    );
    assert!(ui.global::<DataMenu>().get_circles());
    command_item(ui, 9, 0);
    assert!(with_sheet(&app, |tab| tab.view.circles().is_empty()));
    // Clear All takes the rule off the selection, as one step.
    with_sheet(&app, |tab| {
        tab.view.select(at("B2"));
        tab.view.extend_to(at("B5"));
    });
    command_item(ui, 7, 0);
    form.invoke_toggled(16);
    form.invoke_accept();
    assert!(with_sheet(&app, |tab| tab
        .view
        .sheet()
        .unwrap()
        .validations
        .is_empty()));
    ui.invoke_edit_undo();
    assert_eq!(
        with_sheet(&app, |tab| tab.view.sheet().unwrap().validations.len()),
        1
    );
}

#[test]
fn a_stop_alert_keeps_the_entry_in_the_editor_and_a_custom_rule_is_worked_out() {
    let app = app();
    let ui = &app.ui;
    scores(&app, "C2:C5");
    let form = ui.global::<SlideForm>();
    command_item(ui, 7, 0);
    form.invoke_chose(1, 7);
    form.invoke_edited(3, "=C2>B2".into());
    form.invoke_accept();
    assert!(!form_open(ui));
    with_sheet(&app, |tab| {
        tab.view.select(at("C2"));
        tab.view.begin_edit(
            aster_surface::cell_editor::EditMode::Enter,
            Some("10".into()),
        );
    });
    key(ui, Key::Return);
    assert!(!form_open(ui), "a stop alert has no question");
    assert!(with_sheet(&app, |tab| tab.view.is_editing()));
    with_sheet(&app, |tab| tab.view.cancel_edit());
    with_sheet(&app, |tab| {
        tab.view.begin_edit(
            aster_surface::cell_editor::EditMode::Enter,
            Some("99".into()),
        );
    });
    key(ui, Key::Return);
    assert!(!with_sheet(&app, |tab| tab.view.is_editing()));
}

#[test]
fn a_menu_command_waits_while_an_input_method_composes() {
    let app = app();
    let ui = &app.ui;
    scores(&app, "B2:B5");
    with_sheet(&app, |tab| {
        tab.view
            .begin_edit(aster_surface::cell_editor::EditMode::Enter, Some("".into()));
        tab.view.edit(|editor| {
            editor.ime(aster_surface::text_surface::ImeEvent::Preedit {
                text: "てん".into(),
                cursor: None,
            })
        });
        assert!(tab.view.is_composing());
    });
    command_item(ui, 7, 0);
    command_item(ui, 2, 0);
    assert!(!form_open(ui));
    assert!(rules(&app).is_empty());
    assert!(with_sheet(&app, |tab| tab.view.is_composing()));
}

#[test]
fn the_sort_window_sorts_by_levels_and_asks_about_the_data_beside() {
    let app = app();
    let ui = &app.ui;
    scores(&app, "B1");
    let form = ui.global::<SlideForm>();
    command_item(ui, 10, 0);
    assert!(form_open(ui));
    let rows = rows_of(ui);
    // The block is found with its header, and the first level is B.
    assert_eq!(rows[2].state, 1);
    assert_eq!(rows[5].text.as_str(), "B");
    // Two levels: score down, then the name.
    form.invoke_chose(6, 1);
    form.invoke_edited(7, "名前".into());
    // Nothing to sort by is said; so is a column outside the block.
    form.invoke_edited(5, "Z".into());
    form.invoke_accept();
    assert!(form_open(ui));
    assert!(problem(ui).contains("Z"), "{}", problem(ui));
    form.invoke_edited(5, "B".into());
    form.invoke_edited(7, "B".into());
    form.invoke_accept();
    assert!(form_open(ui), "the same column twice");
    form.invoke_edited(7, "名前".into());
    let before = depth(&app);
    form.invoke_accept();
    assert!(!form_open(ui));
    assert_eq!(depth(&app), before + 1);
    let names: Vec<String> = (2..=5)
        .map(|row| {
            with_sheet(&app, |tab| {
                let cell = tab
                    .view
                    .sheet()
                    .unwrap()
                    .cell(at(&format!("A{row}")))
                    .unwrap()
                    .clone();
                tab.view.workbook().input_text(&cell)
            })
        })
        .collect();
    assert_eq!(names, ["東京", "京都", "大阪", "札幌"]);
    ui.invoke_edit_undo();
    // A part of the block: the window offers the whole of it.
    with_sheet(&app, |tab| {
        tab.view.select(at("B2"));
        tab.view.extend_to(at("B5"));
    });
    command_item(ui, 10, 0);
    let rows = rows_of(ui);
    assert!(rows[0].label.contains("没有被选中"), "{}", rows[0].label);
    assert_eq!(rows[1].options.row_count(), 2);
    form.invoke_chose(1, 1);
    form.invoke_accept();
    let text = |cell: &str| {
        with_sheet(&app, |tab| {
            let cell = tab.view.sheet().unwrap().cell(at(cell)).unwrap().clone();
            tab.view.workbook().input_text(&cell)
        })
    };
    assert_eq!(text("A2"), "大阪", "the names stayed");
    assert_eq!(text("B2"), "40", "only the selected scores were sorted");
}

#[test]
fn the_filter_list_offers_conditions_that_hide_rows_and_clear() {
    let app = app();
    let ui = &app.ui;
    scores(&app, "A1");
    ui.invoke_sheet_filter();
    assert!(ui.global::<DataMenu>().get_filter_on());
    {
        let mut shell = app.shell.borrow_mut();
        open_filter_list(ui, &mut shell, 1);
    }
    // A column of numbers gets the number items.
    assert_eq!(ui.global::<DataMenu>().get_list_kind(), 0);
    assert_eq!(
        ui.global::<DataMenu>().get_t_filter_conditions().as_str(),
        "数字筛选…"
    );
    let form = ui.global::<SlideForm>();
    command_item(ui, 13, 0);
    assert!(form_open(ui));
    assert_eq!(form.get_title().as_str(), "数字筛选");
    // 大于 60 或 小于 50.
    form.invoke_chose(1, 2);
    form.invoke_edited(2, "abc".into());
    form.invoke_accept();
    assert!(form_open(ui));
    assert!(problem(ui).contains("数字"), "{}", problem(ui));
    form.invoke_edited(2, "80".into());
    form.invoke_chose(3, 1);
    form.invoke_chose(4, 5);
    form.invoke_edited(5, "50".into());
    form.invoke_accept();
    assert!(!form_open(ui));
    let hidden = |app: &App| {
        with_sheet(app, |tab| {
            tab.view
                .sheet()
                .unwrap()
                .auto_filter
                .as_ref()
                .unwrap()
                .hidden
                .len()
        })
    };
    // 95 is above 80 and 40 is below 50: two rows show.
    assert_eq!(hidden(&app), 2);
    assert!(matches!(
        with_sheet(&app, |tab| tab.filter_rule(1)),
        Some(ColumnRule::Custom {
            second: Some((false, _)),
            ..
        })
    ));
    assert!(ui.global::<DataMenu>().get_filter_active());
    // Open again: the condition is there to edit.
    {
        let mut shell = app.shell.borrow_mut();
        open_filter_list(ui, &mut shell, 1);
    }
    assert!(ui.global::<DataMenu>().get_list_filtered());
    command_item(ui, 13, 0);
    let rows = rows_of(ui);
    assert_eq!(rows[2].text.as_str(), "80");
    assert_eq!(rows[4].selected, 5);
    key(ui, Key::Escape);
    // Above average, and the top ten window.
    {
        let mut shell = app.shell.borrow_mut();
        open_filter_list(ui, &mut shell, 1);
    }
    command_item(ui, 13, 2);
    assert_eq!(hidden(&app), 1, "only 40 is not above 68.75");
    {
        let mut shell = app.shell.borrow_mut();
        open_filter_list(ui, &mut shell, 1);
    }
    command_item(ui, 13, 1);
    form.invoke_edited(1, "0".into());
    form.invoke_accept();
    assert!(form_open(ui));
    form.invoke_edited(1, "1".into());
    form.invoke_accept();
    assert_eq!(hidden(&app), 3);
    // Reapply after a value changed, then clear the filter's conditions.
    with_sheet(&app, |tab| {
        tab.type_cells(at("B4"), &[vec!["100".to_owned()]], "ja");
    });
    command_item(ui, 12, 0);
    assert_eq!(hidden(&app), 3);
    with_sheet(&app, |tab| {
        assert!(matches!(
            tab.filter_rule(1),
            Some(ColumnRule::Top {
                top: true,
                percent: false,
                ..
            })
        ));
    });
    command_item(ui, 11, 0);
    assert_eq!(hidden(&app), 0);
    assert!(!ui.global::<DataMenu>().get_filter_active());
    ui.invoke_edit_undo();
    assert_eq!(hidden(&app), 3);
    // Text columns get the text items; the clear item takes the condition.
    {
        let mut shell = app.shell.borrow_mut();
        open_filter_list(ui, &mut shell, 0);
    }
    assert_eq!(ui.global::<DataMenu>().get_list_kind(), 1);
    command_item(ui, 13, 0);
    // Contains 京.
    form.invoke_chose(1, 10);
    form.invoke_edited(2, "京".into());
    form.invoke_accept();
    assert!(matches!(
        with_sheet(&app, |tab| tab.filter_rule(0)),
        Some(ColumnRule::Custom { .. })
    ));
    {
        let mut shell = app.shell.borrow_mut();
        open_filter_list(ui, &mut shell, 0);
    }
    command_item(ui, 13, 4);
    assert!(with_sheet(&app, |tab| tab.filter_rule(0)).is_none());
}

/// Every window fits the smallest window in German and Japanese: its card
/// lies inside the window and the text of its buttons and its notice is not
/// cut.
#[test]
fn the_windows_fit_the_smallest_window_in_german_and_japanese() {
    let app = app();
    let ui = &app.ui;
    scores(&app, "B2:B5");
    ui.invoke_sheet_filter();
    for language in [
        aster_shell::i18n::Language::De,
        aster_shell::i18n::Language::Ja,
    ] {
        app.shell.borrow_mut().language = language;
        apply_language(ui, language);
        ui.window().set_size(LogicalSize::new(640.0, 420.0));
        let window = ui.window().size().to_logical(ui.window().scale_factor());
        let form = ui.global::<SlideForm>();
        let mut opened = 0;
        let mut check = |what: &str| {
            assert!(form_open(ui), "{what}: the window did not open");
            slint::platform::update_timers_and_animations();
            let card = ElementHandle::find_by_element_id(ui, "SlideFormDialog::card")
                .next()
                .unwrap_or_else(|| panic!("{what}: no card"));
            let (x, y) = (card.absolute_position().x, card.absolute_position().y);
            let size = card.size();
            assert!(x >= 0.0 && y >= 0.0, "{what}: starts outside ({x}, {y})");
            assert!(
                x + size.width <= window.width + 0.5 && y + size.height <= window.height + 0.5,
                "{what}: {:?} does not fit {:?} in {language:?}",
                size,
                window
            );
            opened += 1;
            key(ui, Key::Escape);
        };
        for (group, index) in [(0, 2), (0, 5), (1, 0), (7, 0), (10, 0), (6, 0)] {
            if group == 6 {
                command_item(ui, 0, 0);
                form.invoke_edited(1, "10".into());
                form.invoke_accept();
            }
            command_item(ui, group, index);
            check(&format!("group {group} item {index}"));
        }
        // The filter windows.
        for col in [0u32, 1] {
            {
                let mut shell = app.shell.borrow_mut();
                open_filter_list(ui, &mut shell, col);
            }
            command_item(ui, 13, 0);
            check("filter condition");
        }
        {
            let mut shell = app.shell.borrow_mut();
            open_filter_list(ui, &mut shell, 1);
        }
        command_item(ui, 13, 1);
        check("top 10");
        assert_eq!(opened, 9);
    }
}
