//! The window side of pictures and charts on a sheet, driven through the
//! window: Insert → Chart, a click, a drag with the mouse, the keys of a
//! selected object, the right-click menu, the questions of the Chart menu
//! and the greyed-out states. What the tab does with each (one undo step,
//! the refusals) is tested in `sheet_objects.rs`.

use super::*;
use aster_sheets::chart_make::ChartKind;

fn chart_ui(ui: &AppWindow) -> ChartUi<'_> {
    ui.global::<ChartUi>()
}

fn act(app: &App, code: i32) {
    chart_ui(&app.ui).invoke_act(code);
}

fn pictures(app: &App) -> usize {
    with_sheet(app, |tab| tab.view.sheet().unwrap().pictures.len())
}

fn fill(app: &App) {
    with_sheet(app, |tab| {
        let rows: Vec<Vec<String>> = [["名", "值"], ["北", "10"], ["南", "30"], ["东", "20"]]
            .iter()
            .map(|r| r.iter().map(|c| (*c).to_owned()).collect())
            .collect();
        tab.type_cells(aster_sheets::CellRef::new(0, 0), &rows, "zh");
        tab.view.select(aster_sheets::CellRef::new(1, 1));
    });
    present(&app.ui, &mut app.shell.borrow_mut());
}

/// Where a point of the sheet (logical pixels from the corner of A1) is in
/// the window.
fn on_sheet(app: &App, x: f64, y: f64) -> (f32, f32) {
    let ui = &app.ui;
    present(ui, &mut app.shell.borrow_mut());
    let pane = ElementHandle::find_by_element_id(ui, "AppWindow::editor-pane")
        .next()
        .expect("the document pane");
    let origin = pane.absolute_position();
    let scale = f64::from(ui.window().scale_factor());
    let (cx, cy, _, _) = with_sheet(app, |tab| {
        tab.view
            .cell_box(aster_sheets::CellRef::new(0, 0))
            .expect("A1 is in view")
    });
    (
        origin.x + ((cx + x * scale) / scale) as f32,
        origin.y + ((cy + y * scale) / scale) as f32,
    )
}

fn frame(app: &App) -> aster_sheets::object::Rect {
    with_sheet(app, |tab| {
        let i = tab.selected_object().expect("an object is selected");
        tab.view.object_frame(i).unwrap()
    })
}

fn press_key(ui: &AppWindow, key: Key) {
    type_text(ui, &char::from(key).to_string());
}

fn notice(app: &App) -> String {
    app.ui.get_status_notice().to_string()
}

#[test]
fn insert_chart_makes_a_chart_selects_it_and_the_menus_follow() {
    let app = app();
    fill(&app);
    let ui = &app.ui;
    let ch = chart_ui(ui);
    assert!(ch.get_can_insert());
    assert!(!ch.get_object_selected());
    assert!(!ch.get_chart_selected());
    act(&app, 10);
    assert_eq!(pictures(&app), 1);
    assert!(ch.get_object_selected() && ch.get_chart_selected() && ch.get_chart_editable());
    // The status bar names it.
    let language = app.shell.borrow().language;
    let name = with_sheet(&app, |tab| tab.object_info().name);
    assert_eq!(
        notice(&app),
        i18n::fill(language.chart_text().status_chart, "name", &name)
    );
    // One undo step; the toolbar's Undo takes it away and the menus clear.
    ui.invoke_toolbar_command(Command::Undo.id());
    assert_eq!(pictures(&app), 0);
    assert!(!ch.get_object_selected());
}

#[test]
fn every_kind_of_the_insert_menu_makes_that_kind() {
    let app = app();
    fill(&app);
    for (i, kind) in ChartKind::ALL.into_iter().enumerate() {
        act(&app, 10 + i as i32);
        let made = with_sheet(&app, |tab| {
            let p = tab.view.sheet().unwrap().pictures.last().cloned().unwrap();
            ChartKind::of(p.chart.as_ref().unwrap())
        });
        assert_eq!(made, Some(kind));
    }
    assert_eq!(pictures(&app), 8);
}

#[test]
fn a_chart_of_empty_cells_is_refused_in_the_status_bar() {
    let app = app();
    with_sheet(&app, |tab| {
        tab.view.select(aster_sheets::CellRef::new(30, 5))
    });
    present(&app.ui, &mut app.shell.borrow_mut());
    act(&app, 10);
    assert_eq!(pictures(&app), 0);
    let language = app.shell.borrow().language;
    assert_eq!(notice(&app), language.chart_text().problem_empty);
}

#[test]
fn the_mouse_selects_moves_resizes_and_a_click_on_a_cell_leaves() {
    let app = app();
    fill(&app);
    let ui = &app.ui;
    act(&app, 10);
    let before = frame(&app);
    // A click on a cell far from the chart leaves the object.
    let far = on_sheet(&app, 40.0, 10.0);
    click_at(ui, far);
    assert_eq!(with_sheet(&app, |tab| tab.selected_object()), None);
    assert!(!chart_ui(ui).get_object_selected());
    // A click on the chart selects it, with no change to the sheet.
    let depth = with_sheet(&app, |tab| tab.history.depth());
    let inside = on_sheet(&app, before.x + 40.0, before.y + 40.0);
    click_at(ui, inside);
    assert_eq!(with_sheet(&app, |tab| tab.selected_object()), Some(0));
    assert_eq!(with_sheet(&app, |tab| tab.history.depth()), depth);
    // A drag moves it, as one step.
    let to = (inside.0 + 60.0, inside.1 + 30.0);
    drag(ui, &[inside, (inside.0 + 20.0, inside.1 + 10.0), to]);
    let moved = frame(&app);
    assert!(
        (moved.x - before.x - 60.0).abs() < 2.0,
        "{moved:?} {before:?}"
    );
    assert!((moved.y - before.y - 30.0).abs() < 2.0);
    assert_eq!((moved.w, moved.h), (before.w, before.h));
    assert_eq!(with_sheet(&app, |tab| tab.history.depth()), depth + 1);
    // The south east handle resizes.
    let corner = on_sheet(&app, moved.right(), moved.bottom());
    drag(ui, &[corner, (corner.0 + 40.0, corner.1 + 20.0)]);
    let bigger = frame(&app);
    assert!(
        (bigger.w - moved.w - 40.0).abs() < 2.0,
        "{bigger:?} {moved:?}"
    );
    assert!((bigger.h - moved.h - 20.0).abs() < 2.0);
    assert_eq!(with_sheet(&app, |tab| tab.history.depth()), depth + 2);
    // Two undos bring it back where it was inserted.
    ui.invoke_toolbar_command(Command::Undo.id());
    ui.invoke_toolbar_command(Command::Undo.id());
    with_sheet(&app, |tab| {
        let back = tab.view.object_frame(0).unwrap();
        assert!((back.x - before.x).abs() < 0.01 && (back.w - before.w).abs() < 0.01);
    });
}

#[test]
fn keys_nudge_cycle_leave_and_delete_the_selected_object() {
    let app = app();
    fill(&app);
    let ui = &app.ui;
    act(&app, 10);
    act(&app, 13);
    // The pie is selected; Tab goes to the next, which wraps to the first.
    assert_eq!(with_sheet(&app, |tab| tab.selected_object()), Some(1));
    press_key(ui, Key::Tab);
    assert_eq!(with_sheet(&app, |tab| tab.selected_object()), Some(0));
    let before = frame(&app);
    press_key(ui, Key::RightArrow);
    press_key(ui, Key::DownArrow);
    let nudged = frame(&app);
    assert!((nudged.x - before.x - 1.0).abs() < 0.6 && (nudged.y - before.y - 1.0).abs() < 0.6);
    // Escape leaves the object and the cells have the keys again.
    press_key(ui, Key::Escape);
    assert_eq!(with_sheet(&app, |tab| tab.selected_object()), None);
    let cell = with_sheet(&app, |tab| tab.view.selected());
    press_key(ui, Key::DownArrow);
    assert_ne!(with_sheet(&app, |tab| tab.view.selected()), cell);
    // Delete removes the selected one only.
    with_sheet(&app, |tab| {
        tab.select_object(1);
    });
    press_key(ui, Key::Delete);
    assert_eq!(pictures(&app), 1);
    ui.invoke_toolbar_command(Command::Undo.id());
    assert_eq!(pictures(&app), 2);
}

#[test]
fn the_right_click_menu_of_an_object_has_its_commands() {
    let app = app();
    fill(&app);
    let ui = &app.ui;
    act(&app, 10);
    let f = frame(&app);
    with_sheet(&app, |tab| {
        tab.clear_object_selection();
    });
    let at = on_sheet(&app, f.x + 30.0, f.y + 30.0);
    ui.invoke_context_requested(at.0, at.1);
    let rows = ui.global::<ContextForm>().get_entries();
    let actions: Vec<i32> = (0..rows.row_count())
        .map(|i| rows.row_data(i).unwrap().action)
        .collect();
    assert!(actions.contains(&3060), "delete: {actions:?}");
    assert!(actions.contains(&3031), "select data: {actions:?}");
    assert!(
        actions.contains(&3020) && actions.contains(&3027),
        "{actions:?}"
    );
    assert_eq!(with_sheet(&app, |tab| tab.selected_object()), Some(0));
    // A row of the menu is the same command as the menu bar's.
    ui.invoke_context_run(3000 + 39);
    assert!(with_sheet(&app, |tab| tab.object_info().labels_on));
    // Not on an object: the cell menu comes, without the commands of an object.
    ui.global::<ContextForm>()
        .set_entries(ModelRc::new(VecModel::from(Vec::new())));
    let off = on_sheet(&app, 40.0, 600.0);
    ui.invoke_context_requested(off.0, off.1);
    let rows = ui.global::<ContextForm>().get_entries();
    let actions: Vec<i32> = (0..rows.row_count())
        .map(|i| rows.row_data(i).unwrap().action)
        .collect();
    assert!(
        !actions.contains(&3060) && !actions.contains(&3031),
        "{actions:?}"
    );
}

#[test]
fn the_chart_menu_changes_the_chart_and_the_questions_explain_a_wrong_range() {
    let app = app();
    fill(&app);
    let ui = &app.ui;
    act(&app, 10);
    let info = || with_sheet(&app, |tab| tab.object_info());
    // The title, the legend, the labels, the kind and the style.
    assert!(info().title_on, "a new chart has its automatic title");
    act(&app, 32);
    assert!(!info().title_on);
    act(&app, 32);
    assert!(info().title_on);
    act(&app, 36);
    assert_eq!(info().legend, Some(aster_sheets::chart::LegendPos::Top));
    act(&app, 34);
    assert_eq!(info().legend, None);
    act(&app, 39);
    assert!(info().labels_on);
    act(&app, 23);
    assert_eq!(info().kind, Some(ChartKind::Line));
    act(&app, 52);
    // The title asks a question; the answer is the text.
    act(&app, 33);
    assert!(ui.get_prompt_open());
    ui.set_prompt_text("销售 <额>".into());
    ui.invoke_prompt_accept();
    assert!(!ui.get_prompt_open());
    assert_eq!(info().title, "销售 <额>");
    // The data: a wrong range stays open with the reason, a right one goes.
    act(&app, 31);
    assert!(ui.get_prompt_open());
    assert_eq!(
        ui.get_prompt_text(),
        "Sheet1!$A$1:$B$4".replace("Sheet1", &sheet_name(&app))
    );
    let language = app.shell.borrow().language;
    ui.set_prompt_text("nonsense".into());
    ui.invoke_prompt_accept();
    assert!(ui.get_prompt_open());
    assert_eq!(
        ui.get_prompt_problem(),
        language.chart_text().problem_bad_range
    );
    ui.set_prompt_text("Nope!A1:B2".into());
    ui.invoke_prompt_accept();
    assert!(ui.get_prompt_open());
    assert!(ui.get_prompt_problem().contains("Nope"));
    ui.set_prompt_text("A1:B3".into());
    ui.invoke_prompt_accept();
    assert!(!ui.get_prompt_open());
    assert!(info().data.ends_with("$A$1:$B$3"));
    // Escape leaves a question as it was.
    act(&app, 40);
    assert!(ui.get_prompt_open());
    ui.invoke_prompt_cancel();
    assert!(!ui.get_prompt_open());
}

fn sheet_name(app: &App) -> String {
    with_sheet(app, |tab| tab.view.sheet().unwrap().name.clone())
}

#[test]
fn a_picture_is_copied_to_another_workbook_and_pasted_there() {
    let app = app();
    fill(&app);
    let ui = &app.ui;
    act(&app, 10);
    ui.invoke_edit_copy();
    app.shell.borrow_mut().open_untitled(DocKind::Sheets);
    present(ui, &mut app.shell.borrow_mut());
    assert_eq!(pictures(&app), 0);
    ui.invoke_edit_paste();
    assert_eq!(pictures(&app), 1);
    assert!(with_sheet(&app, |tab| tab.object_info().chart));
    // Copying cells forgets the object.
    with_sheet(&app, |tab| {
        tab.clear_object_selection();
    });
    ui.invoke_edit_copy();
    assert!(!aster_shell::sheet_objects::has_clip());
}

#[test]
fn nothing_acts_while_an_input_method_composes() {
    let app = app();
    fill(&app);
    let ui = &app.ui;
    act(&app, 10);
    with_sheet(&app, |tab| {
        tab.view
            .begin_edit(aster_surface::cell_editor::EditMode::Edit, None);
        tab.view.ime(ImeEvent::Preedit {
            text: "ni".into(),
            cursor: Some((2, 2)),
        });
        assert!(tab.view.is_composing());
    });
    refresh_viewer(ui, &mut app.shell.borrow_mut());
    assert!(!chart_ui(ui).get_can_insert());
    assert!(!chart_ui(ui).get_chart_editable());
    act(&app, 39);
    assert!(!with_sheet(&app, |tab| tab.object_info().labels_on));
    act(&app, 60);
    assert_eq!(pictures(&app), 1);
}
