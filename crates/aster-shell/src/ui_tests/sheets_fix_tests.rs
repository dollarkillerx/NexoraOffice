//! Window tests of fixes found when the Excel batch was tried in the real
//! window: the status bar's statistics after a drag, the refusal wording of
//! each rule type, what a press taken by something else does to the
//! selection, and the insert and delete cells keys.

use super::*;
use aster_sheets::validation::Allow;
use aster_sheets::validation::Operator;
use aster_sheets::{CellRef, ErrorStyle, Validation};

use crate::slides_links;

fn at(text: &str) -> CellRef {
    CellRef::parse(text).unwrap()
}

fn put(app: &App, cell: &str, text: &str) {
    with_sheet(app, |tab| {
        tab.type_cells(at(cell), &[vec![text.to_owned()]], "en");
    });
}

fn select(app: &App, from: &str, to: &str) {
    with_sheet(app, |tab| {
        tab.view.select(at(from));
        tab.view.extend_to(at(to));
    });
}

/// The middle of a cell, in the logical pixels the pointer callbacks take.
fn centre(app: &App, cell: &str) -> (f32, f32) {
    present(&app.ui, &mut app.shell.borrow_mut());
    let (x, y, right, bottom) = with_sheet(app, |tab| {
        tab.view.cell_box(at(cell)).expect("cell on screen")
    });
    let scale = app.ui.window().scale_factor();
    (
        ((x + right) / 2.0) as f32 / scale,
        ((y + bottom) / 2.0) as f32 / scale,
    )
}

fn press(ui: &AppWindow, key: Key) {
    type_text(ui, &char::from(key).to_string());
}

fn selection(app: &App) -> String {
    with_sheet(app, |tab| tab.view.selection().to_string())
}

/// A key with Cmd and Shift held.
fn command_shift(ui: &AppWindow, key: &str) {
    let window = ui.window();
    for held in [Key::Control, Key::Shift] {
        window.dispatch_event(WindowEvent::KeyPressed {
            text: slint::SharedString::from(held),
        });
    }
    window.dispatch_event(WindowEvent::KeyPressed { text: key.into() });
    window.dispatch_event(WindowEvent::KeyReleased { text: key.into() });
    for held in [Key::Shift, Key::Control] {
        window.dispatch_event(WindowEvent::KeyReleased {
            text: slint::SharedString::from(held),
        });
    }
}

#[test]
fn a_drag_over_cells_puts_the_statistics_in_the_status_bar_on_release() {
    let app = app();
    let ui = &app.ui;
    for (cell, text) in [("C2", "10"), ("C3", "20"), ("C4", "30")] {
        put(&app, cell, text);
    }
    select(&app, "A1", "A1");
    let (x0, y0) = centre(&app, "C2");
    let (x1, y1) = centre(&app, "C4");
    ui.invoke_pointer_down(x0, y0, false);
    ui.invoke_pointer_drag(x1, y1);
    ui.invoke_pointer_up();
    assert_eq!(selection(&app), "C2:C4");
    let sum = app.shell.borrow().language.cell_strings().stat_sum;
    let shown = ui.get_status_chars().to_string();
    assert!(shown.contains(sum) && shown.contains("60"), "{shown}");
    // A plain click takes them away again.
    ui.invoke_pointer_down(x0, y0, false);
    ui.invoke_pointer_up();
    assert!(!ui.get_status_chars().to_string().contains(sum));
    // Shift+click stretches and shows them too.
    ui.invoke_pointer_down(x1, y1, true);
    ui.invoke_pointer_up();
    assert!(ui.get_status_chars().to_string().contains("60"));
}

#[test]
fn a_refused_entry_says_what_fits_its_rule() {
    let app = app();
    let ui = &app.ui;
    ui.invoke_focus_document();
    let rule = |allow, first: &str, second: &str, error: &str| Validation {
        allow,
        operator: Operator::Between,
        first: first.into(),
        second: second.into(),
        show_error: true,
        style: ErrorStyle::Stop,
        error: error.into(),
        ..Validation::default()
    };
    let try_entry = |cell: &str, text: &str| {
        with_sheet(&app, |tab| tab.view.select(at(cell)));
        type_text(ui, text);
        type_text(ui, &char::from(Key::Return).to_string());
        let said = ui.get_status_notice().to_string();
        assert!(
            with_sheet(&app, |tab| tab.view.is_editing()),
            "{cell} refused"
        );
        type_text(ui, &char::from(Key::Escape).to_string());
        said
    };
    with_sheet(&app, |tab| {
        tab.view.select(at("C2"));
        tab.set_validation(Some(rule(Allow::Whole, "0", "100", "")));
        tab.view.select(at("D2"));
        tab.set_validation(Some(rule(Allow::Whole, "0", "100", "Pick 0 to 100")));
    });
    let (list, default) = {
        let shell = app.shell.borrow();
        (
            shell.language.strings().list_refused,
            shell.language.data_strings().a_default,
        )
    };
    assert_eq!(try_entry("C2", "150"), default);
    assert_ne!(default, list);
    assert_eq!(try_entry("D2", "150"), "Pick 0 to 100");
}

#[test]
fn every_language_has_excels_default_message_and_the_list_keeps_its_own() {
    for language in crate::i18n::Language::ALL {
        let said = language.data_strings().a_default;
        assert!(said.chars().count() > 10, "{}", language.tag());
        assert_ne!(said, language.strings().list_refused, "{}", language.tag());
    }
}

#[test]
fn a_press_taken_by_a_filter_button_does_not_stretch_the_selection() {
    let app = app();
    let ui = &app.ui;
    for (cell, text) in [
        ("A1", "n"),
        ("B1", "m"),
        ("C1", "k"),
        ("A2", "1"),
        ("B2", "2"),
        ("C2", "3"),
    ] {
        put(&app, cell, text);
    }
    select(&app, "A1", "A1");
    assert!(with_sheet(&app, |tab| tab.toggle_filter()));
    select(&app, "B5", "B5");
    // Row 1 and B5 on screen together, however small the pane is.
    with_sheet(&app, |tab| {
        tab.view.resize(900, 600, 1.0);
        tab.view.scroll_by(0.0, -10_000.0);
    });
    let scale = ui.window().scale_factor();
    let (x0, x1, bottom) =
        with_sheet(&app, |tab| tab.view.filter_button_point(2)).expect("a button in C1");
    let button = (
        ((x0 + x1) / 2.0) as f32 / scale,
        (bottom - 6.0) as f32 / scale,
    );
    ui.invoke_pointer_down(button.0, button.1, false);
    // The list opened; the button is still down while the pointer moves.
    let (x, y) = centre(&app, "C4");
    ui.invoke_pointer_drag(x, y);
    ui.invoke_pointer_up();
    assert_eq!(selection(&app), "B5");
    // The next cell press drags as usual.
    let (x0, y0) = centre(&app, "B5");
    ui.invoke_pointer_down(x0, y0, false);
    ui.invoke_pointer_drag(x, y);
    ui.invoke_pointer_up();
    assert_eq!(selection(&app), "B4:C5");
}

#[test]
fn cmd_click_on_an_internal_link_leaves_only_the_target_selected() {
    let app = app();
    let ui = &app.ui;
    slides_links::OPENED.with(|list| list.borrow_mut().clear());
    select(&app, "A1", "A1");
    ui.global::<CellsState>().invoke_insert_link();
    ui.global::<CellsState>().set_lk_kind(1);
    ui.global::<CellsState>().set_lk_cell("C5".into());
    ui.global::<CellsState>().set_lk_display("go".into());
    ui.global::<CellsState>().invoke_lk_accept();
    let (x, y) = centre(&app, "A1");
    let pane = ElementHandle::find_by_element_id(ui, "AppWindow::editor-pane")
        .next()
        .expect("the document pane");
    let origin = pane.absolute_position();
    let at_point = |dx: f32| LogicalPosition::new(origin.x + x + dx, origin.y + y);
    let window = ui.window();
    let hold = |down: bool| {
        let text = slint::SharedString::from(Key::Control);
        window.dispatch_event(if down {
            WindowEvent::KeyPressed { text }
        } else {
            WindowEvent::KeyReleased { text }
        });
    };
    // Cmd+press jumps; the pointer then moves a little over the clicked
    // cell with the button still down.
    hold(true);
    window.dispatch_event(WindowEvent::PointerMoved {
        position: at_point(0.0),
    });
    window.dispatch_event(WindowEvent::PointerPressed {
        position: at_point(0.0),
        button: PointerEventButton::Left,
    });
    window.dispatch_event(WindowEvent::PointerMoved {
        position: at_point(3.0),
    });
    window.dispatch_event(WindowEvent::PointerReleased {
        position: at_point(3.0),
        button: PointerEventButton::Left,
    });
    hold(false);
    assert_eq!(selection(&app), "C5");
}

#[test]
fn cmd_shift_equals_inserts_cells_and_cmd_minus_deletes_them() {
    let app = app();
    let ui = &app.ui;
    let state = ui.global::<CellsState>();
    ui.invoke_focus_document();
    select(&app, "B2", "B2");
    let zoom = |app: &App| with_sheet(app, |tab| tab.view.zoom_percent());
    // The key as a Mac may send it: the key's own character, or shifted.
    for key in ["=", "+"] {
        command_shift(ui, key);
        assert!(state.get_ic_open(), "{key} opens it");
        assert!(!state.get_ic_delete());
        assert_eq!(zoom(&app), 100, "no zoom");
        type_text(ui, &char::from(Key::Escape).to_string());
        assert!(!state.get_ic_open());
    }
    command(ui, "-");
    assert!(state.get_ic_open());
    assert!(state.get_ic_delete());
    assert_eq!(zoom(&app), 100);
    type_text(ui, &char::from(Key::Escape).to_string());
    command_shift(ui, "_");
    assert!(state.get_ic_delete());
    type_text(ui, &char::from(Key::Escape).to_string());
    // Cmd+= and Cmd+0 still zoom.
    command(ui, "=");
    assert_eq!(zoom(&app), 110);
    command(ui, "0");
    assert_eq!(zoom(&app), 100);
}

#[test]
fn every_other_way_of_selecting_shows_the_statistics_too() {
    let app = app();
    let ui = &app.ui;
    for (cell, text) in [("A1", "1"), ("A2", "2"), ("A3", "3")] {
        put(&app, cell, text);
    }
    ui.invoke_focus_document();
    let sum = app.shell.borrow().language.cell_strings().stat_sum;
    let shows = |ui: &AppWindow| ui.get_status_chars().to_string().contains(sum);
    select(&app, "A1", "A1");
    assert!(!shows(ui));
    // Shift+Down, twice.
    let window = ui.window();
    let shift = slint::SharedString::from(Key::Shift);
    window.dispatch_event(WindowEvent::KeyPressed {
        text: shift.clone(),
    });
    press(ui, Key::DownArrow);
    press(ui, Key::DownArrow);
    window.dispatch_event(WindowEvent::KeyReleased { text: shift });
    assert_eq!(selection(&app), "A1:A3");
    assert!(shows(ui), "keys");
    // Select all, after a click that took it away.
    let (x, y) = centre(&app, "C5");
    ui.invoke_pointer_down(x, y, false);
    ui.invoke_pointer_up();
    assert!(!shows(ui));
    command(ui, "a");
    assert!(shows(ui), "select all");
}
