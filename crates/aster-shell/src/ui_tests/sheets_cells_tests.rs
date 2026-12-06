//! UI tests of the Sheets clipboard, link, cell and zoom commands in the
//! window: the paste special dialog, the link dialog and Cmd+click, the
//! format painter, the insert cells dialog and the zoom keys. Addresses go
//! to a recorder, never to a browser.

use super::*;
use aster_sheets::{CellRef, Value};

use crate::slides_links;

fn state(ui: &AppWindow) -> CellsState<'_> {
    ui.global::<CellsState>()
}

fn at(text: &str) -> CellRef {
    CellRef::parse(text).unwrap()
}

fn put(app: &App, cell: &str, text: &str) {
    with_sheet(app, |tab| {
        tab.type_cells(at(cell), &[vec![text.to_owned()]], "en");
    });
}

fn value(app: &App, cell: &str) -> Option<Value> {
    with_sheet(app, |tab| {
        tab.view
            .sheet()
            .and_then(|s| s.cell(at(cell)))
            .map(|c| c.value.clone())
    })
}

fn select(app: &App, from: &str, to: &str) {
    with_sheet(app, |tab| {
        tab.view.select(at(from));
        tab.view.extend_to(at(to));
    });
}

fn opened() -> Vec<String> {
    slides_links::OPENED.with(|list| list.borrow().clone())
}

/// A press and release at a cell, with Cmd held as asked.
fn click_cell(app: &App, cell: &str, command: bool) {
    let ui = &app.ui;
    present(ui, &mut app.shell.borrow_mut());
    // The box is its corners, in physical pixels of the view.
    let (x, y, right, bottom) = with_sheet(app, |tab| {
        tab.view.cell_box(at(cell)).expect("cell on screen")
    });
    let (w, h) = (right - x, bottom - y);
    let pane = ElementHandle::find_by_element_id(ui, "AppWindow::editor-pane")
        .next()
        .expect("the document pane");
    let origin = pane.absolute_position();
    let scale = ui.window().scale_factor();
    let point = (
        origin.x + (x + w / 2.0) as f32 / scale,
        origin.y + (y + h / 2.0) as f32 / scale,
    );
    let window = ui.window();
    let hold = |down: bool| {
        let text = slint::SharedString::from(Key::Control);
        window.dispatch_event(if down {
            WindowEvent::KeyPressed { text }
        } else {
            WindowEvent::KeyReleased { text }
        });
    };
    if command {
        hold(true);
    }
    drag(ui, &[point]);
    if command {
        hold(false);
    }
}

#[test]
fn paste_special_dialog_pastes_values_with_an_operation() {
    let app = app();
    let ui = &app.ui;
    put(&app, "A1", "4");
    put(&app, "C1", "10");
    select(&app, "A1", "A1");
    ui.invoke_edit_copy();
    select(&app, "C1", "C1");
    state(ui).invoke_paste_special();
    assert!(state(ui).get_ps_open());
    assert!(!state(ui).get_ps_external());
    state(ui).set_ps_what(2);
    state(ui).set_ps_op(1);
    state(ui).invoke_ps_accept();
    assert!(!state(ui).get_ps_open());
    assert_eq!(value(&app, "C1"), Some(Value::Number(14.0)));
    // One undo takes it back.
    ui.invoke_edit_undo();
    assert_eq!(value(&app, "C1"), Some(Value::Number(10.0)));
}

#[test]
fn paste_special_of_foreign_text_offers_only_values_and_escape_cancels() {
    let app = app();
    let ui = &app.ui;
    ui.invoke_copy_to_clipboard("7\t8".into());
    select(&app, "B2", "B2");
    state(ui).invoke_paste_special();
    assert!(state(ui).get_ps_open());
    assert!(state(ui).get_ps_external());
    type_text(ui, &char::from(Key::Escape).to_string());
    assert!(!state(ui).get_ps_open());
    assert_eq!(value(&app, "B2"), None);
    state(ui).invoke_paste_special();
    state(ui).set_ps_transpose(true);
    state(ui).invoke_ps_accept();
    assert_eq!(value(&app, "B2"), Some(Value::Number(7.0)));
    assert_eq!(value(&app, "B3"), Some(Value::Number(8.0)));
}

#[test]
fn the_link_dialog_makes_a_link_and_cmd_click_opens_it() {
    let app = app();
    let ui = &app.ui;
    slides_links::OPENED.with(|list| list.borrow_mut().clear());
    put(&app, "B2", "Site");
    select(&app, "B2", "B2");
    ui.invoke_focus_document();
    command(ui, "k");
    assert!(state(ui).get_lk_open());
    state(ui).set_lk_kind(0);
    state(ui).set_lk_address("https://example.org".into());
    state(ui).invoke_lk_accept();
    assert!(!state(ui).get_lk_open());
    assert!(with_sheet(&app, |tab| tab.active_link().is_some()));
    // A plain click only selects.
    click_cell(&app, "B2", false);
    assert!(opened().is_empty());
    // Cmd+click opens.
    click_cell(&app, "B2", true);
    assert_eq!(opened(), vec!["https://example.org".to_owned()]);
    // The status bar shows where it goes.
    assert!(ui.get_status_notice().contains("https://example.org"));
    // An address of another kind is refused, never opened.
    select(&app, "D4", "D4");
    state(ui).invoke_insert_link();
    state(ui).set_lk_address("file:///etc/passwd".into());
    state(ui).set_lk_display("x".into());
    state(ui).invoke_lk_accept();
    click_cell(&app, "D4", true);
    assert_eq!(opened().len(), 1);
}

#[test]
fn a_link_to_a_place_jumps_to_it_and_a_missing_place_is_refused() {
    let app = app();
    let ui = &app.ui;
    select(&app, "A1", "A1");
    state(ui).invoke_insert_link();
    assert!(state(ui).get_lk_open());
    state(ui).set_lk_kind(1);
    state(ui).set_lk_cell("not a cell".into());
    state(ui).invoke_lk_accept();
    // Still open, with the reason.
    assert!(state(ui).get_lk_open());
    assert!(!state(ui).get_lk_error().is_empty());
    state(ui).set_lk_cell("C5".into());
    state(ui).set_lk_display("go".into());
    state(ui).invoke_lk_accept();
    assert!(!state(ui).get_lk_open());
    click_cell(&app, "A1", true);
    assert_eq!(with_sheet(&app, |tab| tab.view.selected()), at("C5"));
}

#[test]
fn the_painter_button_paints_once_and_a_double_press_keeps_it() {
    let app = app();
    let ui = &app.ui;
    put(&app, "A1", "x");
    select(&app, "A1", "A1");
    ui.invoke_toolbar_command(Command::Bold.id());
    ui.invoke_focus_document();
    // One press: the next selection is painted, once.
    ui.invoke_toolbar_command(Command::FormatPainter.id());
    assert_eq!(state(ui).get_painter(), 1);
    click_cell(&app, "C1", false);
    let bold = |cell: &str| cell_style(&app, cell).font.bold;
    assert!(bold("C1"));
    assert_eq!(state(ui).get_painter(), 0);
    click_cell(&app, "E1", false);
    assert!(!bold("E1"));
    // Two presses at once: it stays on until Esc.
    select(&app, "A1", "A1");
    ui.invoke_toolbar_command(Command::FormatPainter.id());
    ui.invoke_toolbar_command(Command::FormatPainter.id());
    assert_eq!(state(ui).get_painter(), 2);
    click_cell(&app, "G1", false);
    click_cell(&app, "G3", false);
    assert!(bold("G1") && bold("G3"));
    assert_eq!(state(ui).get_painter(), 2);
    ui.invoke_focus_document();
    type_text(ui, &char::from(Key::Escape).to_string());
    assert_eq!(state(ui).get_painter(), 0);
    click_cell(&app, "I1", false);
    assert!(!bold("I1"));
}

#[test]
fn the_insert_cells_dialog_shifts_cells_and_says_why_it_cannot() {
    let app = app();
    let ui = &app.ui;
    put(&app, "A1", "1");
    put(&app, "A2", "2");
    select(&app, "A1", "A1");
    state(ui).invoke_insert_cells();
    assert!(state(ui).get_ic_open());
    // Shift down.
    state(ui).set_ic_choice(1);
    state(ui).invoke_ic_accept();
    assert!(!state(ui).get_ic_open());
    assert_eq!(value(&app, "A2"), Some(Value::Number(1.0)));
    assert_eq!(value(&app, "A3"), Some(Value::Number(2.0)));
    ui.invoke_edit_undo();
    assert_eq!(value(&app, "A1"), Some(Value::Number(1.0)));
    // Delete, shift up.
    select(&app, "A1", "A1");
    state(ui).invoke_delete_cells();
    assert!(state(ui).get_ic_delete());
    state(ui).set_ic_choice(1);
    state(ui).invoke_ic_accept();
    assert_eq!(value(&app, "A1"), Some(Value::Number(2.0)));
    // A merged area that would be cut.
    with_sheet(&app, |tab| {
        tab.view.select(at("B3"));
        tab.view.extend_to(at("C4"));
        tab.merge();
        tab.view.select(at("C1"));
    });
    state(ui).invoke_insert_cells();
    state(ui).set_ic_choice(1);
    state(ui).invoke_ic_accept();
    let merged = app.shell.borrow().language.cells_strings().ic_merged;
    assert_eq!(ui.get_status_notice().as_str(), merged);
}

#[test]
fn the_zoom_keys_scale_the_sheet_and_show_in_the_status_bar() {
    let app = app();
    let ui = &app.ui;
    ui.invoke_focus_document();
    let zoom = |app: &App| with_sheet(app, |tab| tab.view.zoom_percent());
    assert_eq!(zoom(&app), 100);
    command(ui, "=");
    assert_eq!(zoom(&app), 110);
    assert_eq!(ui.get_status_zoom().as_str(), "110%");
    assert!(ui.get_zoom_enabled());
    // Cmd+- deletes cells on a workbook (as in Excel); zooming out is the
    // status bar's and the View menu's.
    ui.invoke_zoom_out();
    ui.invoke_zoom_out();
    assert_eq!(zoom(&app), 90);
    command(ui, "0");
    assert_eq!(zoom(&app), 100);
    // The view menu's commands and the status bar's buttons.
    state(ui).invoke_zoom(1);
    assert_eq!(zoom(&app), 110);
    ui.invoke_zoom_out();
    assert_eq!(zoom(&app), 100);
    // The cells under the pointer are still the right ones at 200%.
    for _ in 0..5 {
        ui.invoke_zoom_in();
    }
    assert_eq!(zoom(&app), 200);
    click_cell(&app, "B2", false);
    assert_eq!(with_sheet(&app, |tab| tab.view.selected()), at("B2"));
}

#[test]
fn the_dialogs_fit_the_smallest_window_in_every_language() {
    let app = app();
    let ui = &app.ui;
    ui.window().set_size(LogicalSize::new(640.0, 420.0));
    put(&app, "A1", "1");
    ui.invoke_copy_to_clipboard("1\t2".into());
    for language in aster_shell::i18n::Language::ALL {
        ui.invoke_set_language(language.index() as i32);
        select(&app, "A1", "A1");
        let fits = |id: &str| {
            let card = ElementHandle::find_by_element_id(ui, id)
                .next()
                .unwrap_or_else(|| panic!("{id} in {language:?}"));
            let (at, size) = (card.absolute_position(), card.size());
            assert!(
                at.x >= 0.0
                    && at.y >= 40.0
                    && at.x + size.width <= 640.0
                    && at.y + size.height <= 420.0,
                "{id} in {language:?}: {at:?} {size:?}"
            );
        };
        state(ui).invoke_paste_special();
        slint::platform::update_timers_and_animations();
        fits("PasteSpecial::card");
        state(ui).invoke_ps_cancel();
        state(ui).invoke_insert_link();
        state(ui).set_lk_kind(1);
        state(ui).set_lk_error("x".repeat(60).into());
        slint::platform::update_timers_and_animations();
        fits("LinkForm::card");
        state(ui).invoke_lk_cancel();
        state(ui).invoke_insert_cells();
        slint::platform::update_timers_and_animations();
        fits("CellsForm::card");
        state(ui).invoke_ic_cancel();
    }
}
