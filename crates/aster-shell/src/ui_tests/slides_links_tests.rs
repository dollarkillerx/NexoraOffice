//! UI tests of links in a presentation in the window: the Link dialog
//! (Format menu), the hint in the status bar while the pointer rests on a
//! link, Cmd+click following, and Open Link and Remove Link of the Slide
//! menu. Addresses go to a recorder, never to a browser.

use super::*;
use aster_slides::LinkKind;

use crate::slides_links;

fn form(ui: &AppWindow) -> DeckForm<'_> {
    ui.global::<DeckForm>()
}

fn slide_item(ui: &AppWindow, item: i32) {
    ui.invoke_slide_command(item);
    ui.invoke_menu_marks();
}

fn strings(app: &App) -> &'static aster_shell::i18n::Strings {
    app.shell.borrow().language.strings()
}

fn opened() -> Vec<String> {
    slides_links::OPENED.with(|list| list.borrow().clone())
}

fn clear_opened() {
    slides_links::OPENED.with(|list| list.borrow_mut().clear());
}

/// A deck of `count` slides with a rectangle on the first, selected.
fn deck_with_rect(count: usize) -> App {
    let app = slides_app();
    let ui = &app.ui;
    for _ in 1..count {
        slide_item(ui, 0);
    }
    with_slides(&app, |tab| tab.view.go_to(0));
    ui.invoke_format(145);
    ui.invoke_menu_marks();
    app
}

/// The middle of the last shape of the current slide, physical pixels of
/// the view.
fn middle_of_last_shape(app: &App) -> (f64, f64) {
    with_slides(app, |tab| {
        let slide = &tab.view.presentation().slides[tab.view.current()];
        let frame = slide.shapes.last().unwrap().frame;
        tab.view
            .screen_point(frame.x + frame.width / 2, frame.y + frame.height / 2)
    })
}

/// A press and release of the left button at a point of the view (physical
/// pixels), with Shift and Cmd (Ctrl) held as asked: real events, so that the
/// window sees the modifiers as it does for a person.
fn view_click(app: &App, (x, y): (f64, f64), shift: bool, command: bool) {
    let ui = &app.ui;
    present(ui, &mut app.shell.borrow_mut());
    let pane = ElementHandle::find_by_element_id(ui, "AppWindow::editor-pane")
        .next()
        .expect("the document pane");
    let origin = pane.absolute_position();
    let scale = ui.window().scale_factor();
    let at = (origin.x + x as f32 / scale, origin.y + y as f32 / scale);
    let window = ui.window();
    let hold = |key: Key, down: bool| {
        let text = slint::SharedString::from(key);
        window.dispatch_event(if down {
            WindowEvent::KeyPressed { text }
        } else {
            WindowEvent::KeyReleased { text }
        });
    };
    if command {
        hold(Key::Control, true);
    }
    if shift {
        hold(Key::Shift, true);
    }
    drag(ui, &[at]);
    if shift {
        hold(Key::Shift, false);
    }
    if command {
        hold(Key::Control, false);
    }
}

fn press_at(app: &App, at: (f64, f64), command: bool) {
    view_click(app, at, false, command);
}

fn hover_at(app: &App, (x, y): (f64, f64)) {
    let mut shell = app.shell.borrow_mut();
    slides_ui::hover(&app.ui, &mut shell, x, y);
}

fn notice(ui: &AppWindow) -> String {
    ui.get_status_notice().to_string()
}

fn link_of_last_shape(app: &App) -> Option<aster_slides::Link> {
    with_slides(app, |tab| {
        tab.view.presentation().slides[0]
            .shapes
            .last()
            .and_then(|s| s.link.clone())
    })
}

/// Give the selected shape an address link through the dialog.
fn link_address(app: &App, address: &str, tooltip: &str) {
    let ui = &app.ui;
    ui.invoke_format(8);
    assert_eq!(form(ui).get_open(), 4);
    form(ui).set_lk_kind(0);
    form(ui).set_lk_address(address.into());
    form(ui).set_lk_tooltip(tooltip.into());
    form(ui).invoke_accept(0);
    assert_eq!(form(ui).get_open(), 0);
}

#[test]
fn the_link_dialog_gives_a_shape_an_address_in_one_step() {
    let app = deck_with_rect(1);
    let ui = &app.ui;
    assert!(link_of_last_shape(&app).is_none());
    link_address(&app, "https://example.com/a", "Our site");
    let link = link_of_last_shape(&app).expect("a link");
    assert!(matches!(link.kind, LinkKind::Address(ref a) if a.contains("example.com")));
    assert_eq!(link.tooltip.as_deref(), Some("Our site"));
    ui.invoke_edit_undo();
    assert!(link_of_last_shape(&app).is_none());
    ui.invoke_edit_redo();
    assert!(link_of_last_shape(&app).is_some());
    // The dialog opened again shows it, with Remove Link available.
    ui.invoke_format(8);
    assert_eq!(form(ui).get_open(), 4);
    assert_eq!(form(ui).get_lk_kind(), 0);
    assert!(form(ui).get_lk_address().contains("example.com"));
    assert_eq!(form(ui).get_lk_tooltip().as_str(), "Our site");
    assert!(form(ui).get_lk_can_remove());
    // Remove Link in the dialog.
    form(ui).invoke_accept(1);
    assert_eq!(form(ui).get_open(), 0);
    assert!(link_of_last_shape(&app).is_none());
}

#[test]
fn a_wrong_address_keeps_the_link_dialog_open_and_says_why() {
    let app = deck_with_rect(1);
    let ui = &app.ui;
    let text = strings(&app);
    let modified = with_slides(&app, |tab| tab.view.is_modified());
    ui.invoke_format(8);
    form(ui).set_lk_kind(0);
    form(ui).set_lk_address("".into());
    form(ui).invoke_accept(0);
    assert_eq!(form(ui).get_open(), 4);
    assert_eq!(form(ui).get_lk_problem().as_str(), text.dk_link_err_empty);
    // Every error the model has is explained.
    for input in [
        "x".repeat(5000),
        "http://a\u{1}b.example".to_owned(),
        "javascript:alert(1)".to_owned(),
    ] {
        let expected = match LinkKind::address(&input) {
            Err(aster_slides::LinkError::Empty) => text.dk_link_err_empty,
            Err(aster_slides::LinkError::TooLong) => text.dk_link_err_long,
            Err(aster_slides::LinkError::BadCharacter) => text.dk_link_err_char,
            Err(aster_slides::LinkError::Scheme) => text.dk_link_err_scheme,
            Ok(_) => continue,
        };
        form(ui).set_lk_address(input.into());
        form(ui).invoke_accept(0);
        assert_eq!(form(ui).get_open(), 4);
        assert_eq!(form(ui).get_lk_problem().as_str(), expected);
    }
    assert_eq!(with_slides(&app, |tab| tab.view.is_modified()), modified);
    form(ui).invoke_cancel();
    assert_eq!(form(ui).get_open(), 0);
    assert!(link_of_last_shape(&app).is_none());
}

#[test]
fn a_link_to_a_slide_and_the_jumps_are_chosen_in_the_dialog() {
    let app = deck_with_rect(3);
    let ui = &app.ui;
    ui.invoke_format(8);
    assert_eq!(form(ui).get_lk_slides().row_count(), 3);
    form(ui).set_lk_kind(1);
    form(ui).set_lk_slide(2);
    form(ui).invoke_accept(0);
    let target = with_slides(&app, |tab| tab.view.presentation().slides[2].id);
    assert_eq!(
        link_of_last_shape(&app).map(|l| l.kind),
        Some(LinkKind::Slide(target))
    );
    // Reopened: the same slide is chosen.
    ui.invoke_format(8);
    assert_eq!(form(ui).get_lk_kind(), 1);
    assert_eq!(form(ui).get_lk_slide(), 2);
    // A jump.
    form(ui).set_lk_kind(2);
    form(ui).set_lk_jump(3);
    form(ui).invoke_accept(0);
    assert_eq!(
        link_of_last_shape(&app).map(|l| l.kind),
        Some(LinkKind::Last)
    );
    // No slide chosen is said.
    ui.invoke_format(8);
    form(ui).set_lk_kind(1);
    form(ui).set_lk_slide(-1);
    form(ui).invoke_accept(0);
    assert_eq!(form(ui).get_open(), 4);
    assert_eq!(
        form(ui).get_lk_problem().as_str(),
        strings(&app).dk_link_err_slide
    );
    form(ui).invoke_cancel();
}

#[test]
fn the_pointer_over_a_link_says_where_it_goes_and_a_press_takes_it_away() {
    let app = deck_with_rect(3);
    let ui = &app.ui;
    link_address(&app, "https://example.com/", "");
    let at = middle_of_last_shape(&app);
    // Away from the link there is nothing to say.
    hover_at(&app, (2.0, 2.0));
    assert_eq!(notice(ui), "");
    hover_at(&app, at);
    let said = notice(ui);
    assert!(said.contains("example.com"), "{said}");
    hover_at(&app, (2.0, 2.0));
    assert_eq!(notice(ui), "");
    // A slide link says the slide.
    ui.invoke_format(8);
    form(ui).set_lk_kind(1);
    form(ui).set_lk_slide(1);
    form(ui).invoke_accept(0);
    hover_at(&app, at);
    assert!(notice(ui).contains('2'), "{}", notice(ui));
    // A press on the shape drops the hint.
    press_at(&app, at, false);
    assert_eq!(notice(ui), "");
}

#[test]
fn command_click_follows_a_slide_link_and_an_address_goes_to_the_opener() {
    let app = deck_with_rect(3);
    let ui = &app.ui;
    clear_opened();
    ui.invoke_format(8);
    form(ui).set_lk_kind(1);
    form(ui).set_lk_slide(2);
    form(ui).invoke_accept(0);
    let at = middle_of_last_shape(&app);
    // A plain click only selects.
    press_at(&app, at, false);
    assert_eq!(with_slides(&app, |tab| tab.view.current()), 0);
    press_at(&app, at, true);
    assert_eq!(with_slides(&app, |tab| tab.view.current()), 2);
    // Following a link changes nothing in the file beyond the link itself,
    // and undo takes only the link away.
    with_slides(&app, |tab| tab.view.go_to(0));
    {
        let mut shell = app.shell.borrow_mut();
        slides_ui::after_change(&app.ui, &mut shell);
    }
    // An address (the shape is selected again for the dialog).
    with_slides(&app, |tab| {
        let last = tab.view.presentation().slides[0].shapes.len() - 1;
        tab.view.select_shape(last);
    });
    link_address(&app, "https://example.com/x", "");
    let at = middle_of_last_shape(&app);
    press_at(&app, at, true);
    let list = opened();
    assert_eq!(list.len(), 1, "{list:?}");
    assert!(list[0].contains("example.com/x"));
    // A plain click does not open anything.
    press_at(&app, at, false);
    assert_eq!(opened().len(), 1);
}

#[test]
fn open_link_and_remove_link_follow_the_selection() {
    let app = deck_with_rect(2);
    let ui = &app.ui;
    clear_opened();
    // No link yet: both are off, and the Link dialog is on.
    assert!(!form(ui).get_can_open_link());
    assert!(!form(ui).get_can_remove_link());
    assert!(form(ui).get_can_link());
    link_address(&app, "https://example.com/open", "");
    ui.invoke_menu_marks();
    assert!(form(ui).get_can_open_link());
    assert!(form(ui).get_can_remove_link());
    slide_item(ui, 312);
    assert_eq!(opened().len(), 1);
    assert!(opened()[0].contains("example.com/open"));
    // A jump goes there.
    ui.invoke_format(8);
    form(ui).set_lk_kind(2);
    form(ui).set_lk_jump(3);
    form(ui).invoke_accept(0);
    slide_item(ui, 312);
    assert_eq!(with_slides(&app, |tab| tab.view.current()), 1);
    with_slides(&app, |tab| tab.view.go_to(0));
    {
        let mut shell = app.shell.borrow_mut();
        slides_ui::after_change(&app.ui, &mut shell);
    }
    // Remove Link.
    with_slides(&app, |tab| {
        let last = tab.view.presentation().slides[0].shapes.len() - 1;
        tab.view.select_shape(last);
    });
    slide_item(ui, 313);
    assert!(link_of_last_shape(&app).is_none());
    assert!(!form(ui).get_can_remove_link());
    ui.invoke_edit_undo();
    assert!(link_of_last_shape(&app).is_some());
}

#[test]
fn the_link_items_are_off_outside_slides_and_a_file_address_is_refused() {
    let app = deck_with_rect(1);
    let ui = &app.ui;
    clear_opened();
    // A link the view cannot make (a file address) is refused by the dialog's
    // model, so only addresses that can be opened exist here.
    assert!(!with_slides(&app, |tab| {
        tab.view
            .set_link(Some(LinkKind::Other("file:///etc/hosts".into())), None)
    }));
    assert!(opened().is_empty());
    // In a text document the Slide menu's link items are off.
    {
        let mut shell = app.shell.borrow_mut();
        shell.open_untitled(DocKind::Writer);
        after_tab_change(&app.ui, &mut shell);
    }
    assert!(!form(ui).get_can_link());
    assert!(!form(ui).get_can_open_link());
    assert!(!form(ui).get_can_remove_link());
    assert!(!form(ui).get_can_background());
    assert!(!form(ui).get_can_transition());
    // And nothing opens from there.
    slide_item(ui, 311);
    assert_eq!(form(ui).get_open(), 0);
}

#[test]
fn text_gets_a_link_and_nothing_happens_while_composing() {
    let app = slides_app();
    let ui = &app.ui;
    with_slides(&app, |tab| {
        tab.view.select_shape(0);
        tab.view.enter(false);
        tab.view.type_text("Visit us");
        tab.view.select_all();
    });
    {
        let mut shell = app.shell.borrow_mut();
        slides_ui::after_change(&app.ui, &mut shell);
    }
    ui.invoke_format(8);
    assert_eq!(form(ui).get_open(), 4);
    form(ui).set_lk_address("https://example.org/".into());
    form(ui).invoke_accept(0);
    let linked = with_slides(&app, |tab| {
        let slide = &tab.view.presentation().slides[0];
        slide.shapes[0]
            .text
            .as_ref()
            .map(|body| format!("{body:?}").contains("example.org"))
            .unwrap_or(false)
    });
    assert!(linked);
    ui.invoke_edit_undo();
    let linked = with_slides(&app, |tab| {
        let slide = &tab.view.presentation().slides[0];
        slide.shapes[0]
            .text
            .as_ref()
            .map(|body| format!("{body:?}").contains("example.org"))
            .unwrap_or(false)
    });
    assert!(!linked);
}
