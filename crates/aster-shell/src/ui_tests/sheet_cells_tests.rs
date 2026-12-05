//! Window tests of the Format Cells dialog, the number buttons, Clear, the
//! column width and row height commands, the double click that fits a column
//! and the status bar's statistics of a workbook.

use super::*;
use i_slint_backend_testing::ElementHandle;
use slint::Model;

fn cell(text: &str) -> aster_sheets::CellRef {
    aster_sheets::CellRef::parse(text).unwrap()
}

/// Type values into cells, one each, as a person would enter them.
fn put(app: &App, cells: &[(&str, &str)]) {
    with_sheet(app, |tab| {
        for (at, text) in cells {
            tab.type_cells(cell(at), &[vec![(*text).to_owned()]], "en");
        }
    });
}

fn select(app: &App, from: &str, to: &str) {
    with_sheet(app, |tab| {
        tab.view.select(cell(from));
        tab.view.extend_to(cell(to));
    });
}

fn code_of(app: &App, at: &str) -> String {
    cell_style(app, at).format.code().to_owned()
}

fn press(ui: &AppWindow, key: Key) {
    let text = slint::SharedString::from(char::from(key).to_string());
    ui.window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text });
}

fn depth(app: &App) -> usize {
    with_sheet(app, |tab| tab.history.depth())
}

fn form(ui: &AppWindow) -> CellForm<'_> {
    ui.global::<CellForm>()
}

/// A workbook in front with numbers in A1:A3 and B1, focused on the cells.
fn app_with_numbers() -> App {
    let app = app();
    put(
        &app,
        &[("A1", "1234.5"), ("A2", "-2"), ("A3", "0.25"), ("B1", "x")],
    );
    app.ui.invoke_focus_document();
    app
}

#[test]
fn command_1_opens_the_dialog_and_return_applies_to_the_whole_selection_in_one_step() {
    let app = app_with_numbers();
    let ui = &app.ui;
    select(&app, "A1", "A3");
    let before = depth(&app);
    command(ui, "1");
    assert!(form(ui).get_open(), "Cmd+1 opens the dialog");
    // It opens on the active cell's category, with its sample.
    assert_eq!(form(ui).get_category(), 0);
    assert_eq!(form(ui).get_sample(), "1234.5");
    // Number, two decimals, a thousands separator.
    form(ui).invoke_category_chosen(1);
    form(ui).set_thousands(1);
    form(ui).invoke_edited();
    assert_eq!(form(ui).get_sample(), "1,234.50");
    assert_eq!(form(ui).get_decimals(), "2");
    press(ui, Key::Return);
    assert!(!form(ui).get_open(), "Return closes it");
    for at in ["A1", "A2", "A3"] {
        assert_eq!(code_of(&app, at), "#,##0.00", "{at}");
    }
    assert_eq!(code_of(&app, "B1"), "General", "outside the selection");
    assert_eq!(depth(&app), before + 1, "one undo step");
    ui.invoke_edit_undo();
    for at in ["A1", "A2", "A3"] {
        assert_eq!(code_of(&app, at), "General", "{at} after undo");
    }
}

#[test]
fn escape_cancels_and_changes_nothing() {
    let app = app_with_numbers();
    let ui = &app.ui;
    select(&app, "A1", "A2");
    let before = depth(&app);
    command(ui, "1");
    form(ui).invoke_category_chosen(6);
    press(ui, Key::Escape);
    assert!(!form(ui).get_open());
    assert_eq!(code_of(&app, "A1"), "General");
    assert_eq!(depth(&app), before);
}

#[test]
fn wrong_decimals_are_explained_and_the_dialog_stays_open() {
    let app = app_with_numbers();
    let ui = &app.ui;
    select(&app, "A1", "A1");
    command(ui, "1");
    form(ui).invoke_category_chosen(1);
    form(ui).set_decimals("31".into());
    press(ui, Key::Return);
    assert!(form(ui).get_open(), "the dialog stays");
    let words = app.shell.borrow().language.cell_strings();
    assert_eq!(form(ui).get_problem(), words.err_decimals);
    assert_eq!(code_of(&app, "A1"), "General");
    // The problem goes with the next change; a good value is taken.
    form(ui).set_decimals("3".into());
    press(ui, Key::Return);
    assert!(!form(ui).get_open());
    assert_eq!(code_of(&app, "A1"), "0.000");
}

#[test]
fn a_mixed_selection_shows_empty_values_and_leaves_untouched_things_alone() {
    let app = app_with_numbers();
    let ui = &app.ui;
    with_sheet(&app, |tab| {
        tab.view.select(cell("A1"));
        tab.format(&aster_sheets::StyleEdit::Align(Some(
            aster_sheets::HAlign::Center,
        )));
        tab.view.select(cell("A2"));
        tab.format(&aster_sheets::StyleEdit::Wrap(true));
    });
    select(&app, "A1", "A3");
    command(ui, "1");
    // The number formats are all General; the alignment page differs.
    assert_eq!(form(ui).get_category(), 0);
    form(ui).invoke_page_chosen(1);
    assert_eq!(form(ui).get_halign(), -1, "alignments differ");
    assert_eq!(form(ui).get_wrap(), 2, "wrap differs");
    // Shrink alone is changed.
    form(ui).set_shrink(1);
    press(ui, Key::Return);
    for at in ["A1", "A2", "A3"] {
        assert!(cell_style(&app, at).shrink, "{at}");
    }
    assert_eq!(
        cell_style(&app, "A1").align,
        Some(aster_sheets::HAlign::Center),
        "what was not touched stays"
    );
    assert!(cell_style(&app, "A2").wrap);
    assert!(!cell_style(&app, "A3").wrap);
    assert!(cell_style(&app, "A3").align.is_none());
}

#[test]
fn the_alignment_page_merges_rotates_and_explains_a_wrong_angle() {
    let app = app_with_numbers();
    let ui = &app.ui;
    select(&app, "C1", "D2");
    command(ui, "1");
    form(ui).invoke_page_chosen(1);
    form(ui).set_halign(6);
    form(ui).set_degrees("100".into());
    press(ui, Key::Return);
    let words = app.shell.borrow().language.cell_strings();
    assert!(form(ui).get_open());
    assert_eq!(form(ui).get_problem(), words.err_degrees);
    form(ui).set_degrees("45".into());
    form(ui).set_merge(1);
    press(ui, Key::Return);
    assert!(!form(ui).get_open());
    let style = cell_style(&app, "C1");
    assert_eq!(style.spread, aster_sheets::Spread::CenterContinuous);
    assert_eq!(style.rotation, 45);
    let merged = with_sheet(&app, |tab| tab.view.sheet().unwrap().merges.clone());
    assert_eq!(
        merged,
        vec![aster_sheets::CellRange::parse("C1:D2").unwrap()]
    );
    // Merging without centring: the alignment is what the dialog said.
    ui.invoke_edit_undo();
    let merged = with_sheet(&app, |tab| tab.view.sheet().unwrap().merges.clone());
    assert!(
        merged.is_empty(),
        "the merge went with the formats, in one step"
    );
    assert_eq!(cell_style(&app, "C1").rotation, 0);
}

fn click_tool(app: &App, command: Command) {
    let button = tool(&app.ui, command);
    click(&button);
}

#[test]
fn the_number_buttons_work_from_the_displayed_format() {
    let app = app_with_numbers();
    select(&app, "A1", "A1");
    click_tool(&app, Command::DecimalMore);
    assert_eq!(
        code_of(&app, "A1"),
        "0.00",
        "General 1234.5 shows one decimal, so two now"
    );
    click_tool(&app, Command::DecimalMore);
    assert_eq!(code_of(&app, "A1"), "0.000");
    click_tool(&app, Command::DecimalLess);
    click_tool(&app, Command::DecimalLess);
    click_tool(&app, Command::DecimalLess);
    assert_eq!(code_of(&app, "A1"), "0", "down to none, and no further");
    click_tool(&app, Command::DecimalLess);
    assert_eq!(code_of(&app, "A1"), "0");
    click_tool(&app, Command::Comma);
    assert_eq!(cell_style(&app, "A1").format_id, 43);
    click_tool(&app, Command::Percent);
    assert_eq!(code_of(&app, "A1"), "0%");
    click_tool(&app, Command::DecimalMore);
    assert_eq!(code_of(&app, "A1"), "0.0%", "the % stays");
    // Accounting: the currency of the interface language.
    click_tool(&app, Command::Currency);
    assert!(code_of(&app, "A1").contains("¥"), "{}", code_of(&app, "A1"));
    // Text and dates have no decimals to change.
    put(&app, &[("E1", "text")]);
    select(&app, "E1", "E1");
    let before = depth(&app);
    click_tool(&app, Command::DecimalMore);
    assert_eq!(depth(&app), before, "nothing changed, no step");
}

#[test]
fn command_shift_5_is_the_percent_style() {
    let app = app_with_numbers();
    let ui = &app.ui;
    select(&app, "A3", "A3");
    let control = slint::SharedString::from(Key::Control);
    let window = ui.window();
    window.dispatch_event(WindowEvent::KeyPressed {
        text: control.clone(),
    });
    window.dispatch_event(WindowEvent::KeyPressed { text: "%".into() });
    window.dispatch_event(WindowEvent::KeyReleased { text: "%".into() });
    window.dispatch_event(WindowEvent::KeyReleased { text: control });
    assert_eq!(code_of(&app, "A3"), "0%");
}

#[test]
fn the_new_buttons_survive_a_narrow_toolbar() {
    let app = app_with_numbers();
    let ui = &app.ui;
    ui.window().set_size(LogicalSize::new(640.0, 700.0));
    for _ in 0..3 {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_secs(2));
        slint::platform::update_timers_and_animations();
    }
    select(&app, "A2", "A2");
    click_tool(&app, Command::DecimalMore);
    assert_eq!(code_of(&app, "A2"), "0.0");
    click_tool(&app, Command::DecimalLess);
    assert_eq!(code_of(&app, "A2"), "0");
}

/// The x of the right edge of a column's header, found by asking the view.
fn header_edge(app: &App, col: u32) -> f64 {
    with_sheet(app, |tab| {
        (0..2000)
            .map(f64::from)
            .find(|x| {
                tab.view.resize_hit(*x, 5.0) == Some(aster_surface::sheet_view::Resize::Column(col))
            })
            .expect("the column has an edge on screen")
    })
}

fn column_width(app: &App, col: u32) -> f64 {
    with_sheet(app, |tab| tab.view.sheet().unwrap().columns.size(col))
}

#[test]
fn a_double_click_on_a_header_edge_fits_the_column_and_the_selected_ones() {
    let app = app();
    let ui = &app.ui;
    put(
        &app,
        &[
            ("A1", "a rather long piece of text in column A"),
            ("B1", "short"),
            ("C1", "a different rather long piece of text in column C"),
        ],
    );
    let narrow = column_width(&app, 0);
    let before = depth(&app);
    let x = header_edge(&app, 0);
    ui.invoke_pointer_double(x as f32, 5.0);
    let fitted = column_width(&app, 0);
    assert!(fitted > narrow + 40.0, "{narrow} -> {fitted}");
    assert_eq!(column_width(&app, 1), narrow, "the others stay");
    assert_eq!(depth(&app), before + 1);
    // The width is the view's own measure of the text.
    let measured = with_sheet(&app, |tab| tab.view.autofit_width(0).unwrap());
    assert_eq!(fitted, measured);
    // On a selected column's edge, all the selected columns are fitted.
    with_sheet(&app, |tab| {
        tab.view.select(cell("A1"));
        tab.view.extend_to(cell("C1"));
    });
    ui.global::<CellForm>().invoke_menu(8);
    assert!(column_width(&app, 1) < fitted, "B is the short one");
    assert_ne!(column_width(&app, 2), narrow);
    ui.invoke_edit_undo();
    assert_eq!(
        column_width(&app, 2),
        narrow,
        "one undo step for all of them"
    );
    ui.invoke_edit_undo();
    assert_eq!(column_width(&app, 0), narrow);
}

fn prompt_answer(app: &App, text: &str) {
    let ui = &app.ui;
    assert!(ui.get_prompt_open());
    ui.set_prompt_text(text.into());
    ui.invoke_prompt_accept();
}

#[test]
fn column_width_row_height_and_default_width_are_asked_in_characters_and_points() {
    let app = app_with_numbers();
    let ui = &app.ui;
    let words = app.shell.borrow().language.cell_strings();
    select(&app, "B2", "C3");
    form(ui).invoke_menu(6);
    assert!(ui.get_prompt_open());
    assert_eq!(ui.get_prompt_title(), words.title_column_width);
    // A wrong answer is explained and the question stays.
    for wrong in ["0", "300", "abc", ""] {
        prompt_answer(&app, wrong);
        assert!(ui.get_prompt_open(), "{wrong}");
        assert_eq!(ui.get_prompt_problem(), words.err_width, "{wrong}");
    }
    let before = depth(&app);
    prompt_answer(&app, "20");
    assert!(!ui.get_prompt_open());
    assert_eq!(depth(&app), before + 1);
    let width = column_width(&app, 1);
    assert_eq!(width, column_width(&app, 2), "both columns");
    // Characters again: the dialog shows what was set.
    form(ui).invoke_menu(6);
    assert_eq!(ui.get_prompt_text(), "20");
    ui.invoke_prompt_cancel();
    form(ui).invoke_menu(7);
    assert_eq!(ui.get_prompt_title(), words.title_row_height);
    prompt_answer(&app, "30,5");
    let height = with_sheet(&app, |tab| tab.view.sheet().unwrap().row_sizes.size(1));
    assert_eq!(height, 30.5 / 0.75);
    form(ui).invoke_menu(10);
    prompt_answer(&app, "12");
    let default = with_sheet(&app, |tab| tab.view.sheet().unwrap().columns.size(9));
    assert!(default > width * 0.5 && default != width, "{default}");
    ui.invoke_edit_undo();
    ui.invoke_edit_undo();
    ui.invoke_edit_undo();
    assert_eq!(column_width(&app, 1), column_width(&app, 5));
}

#[test]
fn clear_has_four_commands_each_one_undo_step_on_the_whole_selection() {
    let app = app_with_numbers();
    let ui = &app.ui;
    with_sheet(&app, |tab| {
        tab.view.select(cell("A1"));
        tab.format(&aster_sheets::StyleEdit::Bold(true));
        tab.view.select(cell("A2"));
        tab.set_comment(Some("a note")).unwrap();
        tab.view.select(cell("A3"));
        tab.set_comment(Some("another")).unwrap();
    });
    let comments = |app: &App| with_sheet(app, |tab| tab.view.sheet().unwrap().comments.len());
    select(&app, "A1", "A3");
    // Contents: the values go, the formats stay.
    let before = depth(&app);
    form(ui).invoke_menu(22);
    assert_eq!(depth(&app), before + 1);
    assert!(cell_style(&app, "A1").font.bold);
    assert_eq!(
        with_sheet(&app, |t| t
            .view
            .sheet()
            .unwrap()
            .cell(cell("A1"))
            .map(|c| c.value.clone())),
        Some(aster_sheets::Value::Empty)
    );
    ui.invoke_edit_undo();
    // Comments only.
    select(&app, "A1", "A3");
    let before = depth(&app);
    form(ui).invoke_menu(23);
    assert_eq!(depth(&app), before + 1);
    assert_eq!(comments(&app), 0);
    assert!(cell_style(&app, "A1").font.bold);
    ui.invoke_edit_undo();
    assert_eq!(comments(&app), 2);
    // Formats only.
    select(&app, "A1", "A3");
    let before = depth(&app);
    form(ui).invoke_menu(21);
    assert_eq!(depth(&app), before + 1);
    assert!(!cell_style(&app, "A1").font.bold);
    assert_eq!(comments(&app), 2, "notes stay");
    ui.invoke_edit_undo();
    assert!(cell_style(&app, "A1").font.bold);
    // All of it.
    select(&app, "A1", "A3");
    let before = depth(&app);
    form(ui).invoke_menu(20);
    assert_eq!(depth(&app), before + 1);
    assert!(!cell_style(&app, "A1").font.bold);
    assert_eq!(comments(&app), 0);
    assert!(with_sheet(&app, |t| t
        .view
        .sheet()
        .unwrap()
        .cell(cell("A1"))
        .is_none()));
    ui.invoke_edit_undo();
    assert!(cell_style(&app, "A1").font.bold);
    assert_eq!(comments(&app), 2);
    assert_eq!(
        with_sheet(&app, |t| t
            .view
            .sheet()
            .unwrap()
            .cell(cell("A1"))
            .map(|c| c.value.clone())),
        Some(aster_sheets::Value::Number(1234.5))
    );
}

#[test]
fn the_status_bar_shows_average_count_and_sum_in_the_active_cells_format() {
    let app = app_with_numbers();
    let ui = &app.ui;
    let words = app.shell.borrow().language.cell_strings();
    // One cell: nothing.
    with_sheet(&app, |tab| tab.view.select(cell("A1")));
    {
        let mut shell = app.shell.borrow_mut();
        refresh_status(ui, &mut shell);
    }
    assert_eq!(ui.get_status_chars(), "");
    select(&app, "A1", "B3");
    {
        let mut shell = app.shell.borrow_mut();
        refresh_status(ui, &mut shell);
    }
    let shown = ui.get_status_chars().to_string();
    assert!(shown.contains(words.stat_sum), "{shown}");
    // 1234.5 - 2 + 0.25 = 1232.75 over three numbers; "x" is counted too.
    assert!(shown.contains("1232.75"), "{shown}");
    assert!(
        shown.contains(&format!("{}: 4", words.stat_count)),
        "{shown}"
    );
    // With a number format, the numbers show in it.
    with_sheet(&app, |tab| {
        tab.view.select(cell("A1"));
        tab.format(&aster_sheets::StyleEdit::Format(
            2,
            std::sync::Arc::new(aster_sheets::Format::builtin(2)),
        ));
        tab.view.extend_to(cell("A3"));
    });
    {
        let mut shell = app.shell.borrow_mut();
        refresh_status(ui, &mut shell);
    }
    let shown = ui.get_status_chars().to_string();
    assert!(shown.contains("1232.75"), "{shown}");
    assert!(shown.contains("410.92"), "average in the format: {shown}");
    // Text only: nothing.
    select(&app, "B1", "B2");
    {
        let mut shell = app.shell.borrow_mut();
        refresh_status(ui, &mut shell);
    }
    assert_eq!(ui.get_status_chars(), "");
}

#[test]
fn the_context_menu_of_a_cell_has_format_cells_and_opens_the_dialog() {
    let app = app_with_numbers();
    let ui = &app.ui;
    let words = app.shell.borrow().language.cell_strings();
    ui.invoke_context_requested(60.0, 60.0);
    let rows: Vec<ContextEntry> = ui.global::<ContextForm>().get_entries().iter().collect();
    let format = rows
        .iter()
        .find(|row| row.label == words.menu_format_cells)
        .expect("Format Cells is in the menu");
    assert!(format.enabled);
    ui.invoke_context_run(format.action);
    assert!(form(ui).get_open());
}

#[test]
fn the_dialog_fits_the_smallest_window_in_german_and_japanese() {
    let app = app_with_numbers();
    let ui = &app.ui;
    for language in [i18n::Language::De, i18n::Language::Ja] {
        ui.invoke_set_language(language.index() as i32);
        ui.window().set_size(LogicalSize::new(640.0, 420.0));
        i_slint_backend_testing::mock_elapsed_time(Duration::from_secs(1));
        select(&app, "A1", "A2");
        ui.invoke_focus_document();
        command(ui, "1");
        assert!(form(ui).get_open(), "{language:?}");
        for page in [0, 1] {
            form(ui).invoke_page_chosen(page);
            slint::platform::update_timers_and_animations();
            let card = ElementHandle::find_by_element_id(ui, "CellFormatDialog::card")
                .next()
                .expect("the dialog's card");
            let (at, size) = (card.absolute_position(), card.size());
            assert!(
                at.y >= 0.0
                    && at.y + size.height <= 420.0
                    && at.x >= 0.0
                    && at.x + size.width <= 640.0,
                "{language:?} page {page}: {at:?} {size:?}"
            );
        }
        press(ui, Key::Escape);
    }
}
