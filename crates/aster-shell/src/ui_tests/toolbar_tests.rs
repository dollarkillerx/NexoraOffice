//! UI tests of batch 6, part S: a toolbar wider than the window (the "more"
//! button and its panel, in every kind of tab), the Word toolbar's comment
//! button, the remembered formatting-marks switch, and the Format menu's
//! superscript and subscript.

use super::*;
use i_slint_backend_testing::ElementHandle;
use slint::Model;

/// The label of the "more" button in Simplified Chinese, which the tests run
/// in.
const MORE: &str = "更多工具";

/// Make the window `width` wide and let the bindings, the animations (the
/// side panels slide) and the change handlers run.
fn resize(app: &App, width: f32) {
    app.ui.window().set_size(LogicalSize::new(width, 800.0));
    for _ in 0..3 {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_secs(2));
        slint::platform::update_timers_and_animations();
    }
}

fn items(ui: &AppWindow) -> Vec<ToolItem> {
    let items = ui.get_toolbar_items();
    (0..items.row_count())
        .filter_map(|i| items.row_data(i))
        .collect()
}

fn panel_items(ui: &AppWindow) -> Vec<OverflowItem> {
    let items = ui.get_toolbar_overflow();
    (0..items.row_count())
        .filter_map(|i| items.row_data(i))
        .collect()
}

/// The controls of the bar, in order, and the controls of the panel while it
/// is open.
fn controls(ui: &AppWindow) -> (Vec<ElementHandle>, Vec<ElementHandle>) {
    let mut bar: Vec<ElementHandle> =
        ElementHandle::find_by_element_id(ui, "Toolbar::bar-control").collect();
    let mut panel: Vec<ElementHandle> =
        ElementHandle::find_by_element_id(ui, "Toolbar::panel-control").collect();
    // Reading order, which is the order of the items.
    for list in [&mut bar, &mut panel] {
        list.sort_by(|a, b| {
            let (a, b) = (a.absolute_position(), b.absolute_position());
            (a.y, a.x).partial_cmp(&(b.y, b.x)).unwrap()
        });
    }
    (bar, panel)
}

fn more_button(ui: &AppWindow) -> Option<ElementHandle> {
    ElementHandle::find_by_accessible_label(ui, MORE).next()
}

/// Commands of the items that are not gaps.
fn commands(items: &[ToolItem]) -> Vec<i32> {
    items
        .iter()
        .filter(|item| item.control != 4 && item.control != 5)
        .map(|item| item.command)
        .collect()
}

/// How the window is set for the three cases: wide (the side panels shut,
/// room for everything), medium (the window as narrow as the real one may
/// be, 640, with the sidebar open) and very narrow (that, with the
/// assistant's panel and, in a Word tab, the comments panel open too).
fn setup_width(app: &App, name: &str) {
    let ui = &app.ui;
    let narrow = name == "narrow";
    let word = app
        .shell
        .borrow()
        .tabs
        .active()
        .is_some_and(|tab| tab.kind == DocKind::Writer);
    ui.set_sidebar_open(name == "medium");
    ui.set_assistant_open(narrow && !word);
    ui.set_comments_open(narrow && word);
    resize(app, if name == "wide" { 2400.0 } else { 640.0 });
}

#[test]
fn every_kind_of_tab_keeps_the_items_that_fit_and_puts_the_rest_in_the_panel() {
    for (n, kind) in DocKind::ALL.into_iter().enumerate() {
        // The testing platform is set up once per thread.
        let app = if n == 0 {
            app_opening(kind)
        } else {
            restart(kind)
        };
        let ui = &app.ui;
        let all = items(ui);
        let every = commands(&all);
        for name in ["wide", "medium", "narrow"] {
            setup_width(&app, name);
            let width = ui.window().size().width;
            let what = format!("{kind:?} {name} {width} {}", ui.get_toolbar_available());
            let available = ui.get_toolbar_available();
            let total = all.last().unwrap().end;
            let (bar, panel) = controls(ui);
            if total <= available {
                // Everything fits: the bar is as it always was.
                assert!(more_button(ui).is_none(), "{what}");
                assert_eq!(bar.len(), all.len(), "{what}");
                assert!(panel.is_empty() && panel_items(ui).is_empty(), "{what}");
                assert_ne!(name, "narrow", "{what}: the narrow case overflows");
                continue;
            }
            assert_ne!(name, "wide", "{what}: the wide case fits");
            let more = more_button(ui).unwrap_or_else(|| panic!("{what}: a more button"));
            // The bar holds items from the front, none cut by the button
            // or by the window, and no separator at either end.
            let more_left = more.absolute_position().x;
            let window = ui.window().size().width as f32 / ui.window().scale_factor();
            for control in &bar {
                let at = control.absolute_position();
                assert!(
                    at.x + control.size().width <= more_left + 0.5,
                    "{what}: a control reaches the button"
                );
                assert!(at.x + control.size().width <= window, "{what}");
            }
            // Bar and panel together hold every command once, in order.
            let in_panel: Vec<i32> = panel_items(ui)
                .iter()
                .map(|placed| placed.item.clone())
                .filter(|item| item.control != 4 && item.control != 5)
                .map(|item| item.command)
                .collect();
            let in_bar = every.len() - in_panel.len();
            assert_eq!(in_panel, every[in_bar..], "{what}");
            let bar_commands = bar
                .iter()
                .filter(|e| (e.size().width - 9.0).abs() > 0.1)
                .count();
            assert_eq!(bar_commands, in_bar, "{what}");
            // Open the panel: its controls are the model's, wrapped into rows
            // no wider than the bar and inside the window.
            click(&more);
            let (_, opened) = controls(ui);
            assert_eq!(opened.len(), panel_items(ui).len(), "{what}");
            for control in &opened {
                let at = control.absolute_position();
                assert!(
                    at.x >= 0.0 && at.x + control.size().width <= window,
                    "{what}"
                );
            }
            key(ui, Key::Escape);
            let (_, closed) = controls(ui);
            assert!(closed.is_empty(), "{what}: Esc closes the panel");
        }
    }
}

#[test]
fn a_command_chosen_in_the_panel_reaches_the_tab() {
    let app = app();
    let ui = &app.ui;
    with_sheet(&app, |tab| {
        let at = aster_sheets::CellRef::parse("B2").unwrap();
        tab.type_cells(at, &[vec!["x".to_owned()]], "en");
        tab.view.select(at);
    });
    setup_width(&app, "narrow");
    let panel = panel_items(ui);
    let index = panel
        .iter()
        .position(|placed| placed.item.command == Command::Bold.id())
        .expect("Bold is in the panel of a narrow window");
    click(&more_button(ui).expect("a more button"));
    let (_, opened) = controls(ui);
    click(&opened[index]);
    assert!(cell_style(&app, "B2").font.bold);
    // A toggle keeps the panel open, and the panel shows the new state.
    let (_, still) = controls(ui);
    assert_eq!(still.len(), panel.len());
    assert!(
        panel_items(ui)
            .iter()
            .any(|placed| placed.item.command == Command::Bold.id() && placed.item.active)
    );
    // A command that is not a toggle closes it.
    let sum = panel_items(ui)
        .iter()
        .position(|placed| placed.item.command == Command::AutoSum.id())
        .expect("AutoSum is in the panel");
    click(&still[sum]);
    let (_, closed) = controls(ui);
    assert!(closed.is_empty(), "a plain command closes the panel");
    // Widening the window until all items fit takes the button away.
    setup_width(&app, "wide");
    assert!(more_button(ui).is_none());
    assert!(panel_items(ui).is_empty());
}

#[test]
fn the_panel_follows_the_window_and_its_state() {
    let app = app_opening(DocKind::Writer);
    let ui = &app.ui;
    setup_width(&app, "medium");
    let medium_panel = panel_items(ui).len();
    assert!(medium_panel > 0);
    setup_width(&app, "narrow");
    assert!(panel_items(ui).len() > medium_panel, "a narrower window");
    // The toolbar's state is the panel's: bold made in the document shows
    // pressed wherever the button is.
    type_text(ui, "ab");
    command(ui, "a");
    ui.invoke_sheet_format(0);
    let active = |placed: &OverflowItem| placed.item.command == Command::Bold.id();
    assert!(
        items(ui)
            .iter()
            .any(|item| item.command == Command::Bold.id() && item.active)
    );
    if let Some(placed) = panel_items(ui).iter().find(|placed| active(placed)) {
        assert!(placed.item.active);
    }
}

#[test]
fn the_comment_button_of_a_word_tab_is_the_review_menus_new_comment() {
    let app = app_opening(DocKind::Writer);
    let ui = &app.ui;
    new_writer(&app);
    type_text(ui, "word");
    // The side panels have slid in: a click does not move the room under it.
    resize(&app, 1200.0);
    let enabled = |ui: &AppWindow| {
        items(ui)
            .iter()
            .find(|item| item.command == Command::InsertComment.id())
            .map(|item| item.enabled)
    };
    assert_eq!(enabled(ui), Some(true));
    assert_eq!(
        enabled(ui),
        Some(ui.get_doc_can_comment() && ui.get_can_save())
    );
    // No second "more" button next to the one that appears when the window
    // is narrow, and none at all when it is wide.
    assert!(
        items(ui)
            .iter()
            .all(|item| item.control != 0 || item.icon != Icon::More.path()),
    );
    let control = tool(ui, Command::InsertComment);
    click(&control);
    assert!(ui.get_prompt_open(), "the comment is asked for");
    ui.set_prompt_text("fine".into());
    ui.invoke_prompt_accept();
    let comments = with_doc(&app, |tab| tab.view.comments());
    assert_eq!(comments.len(), 1);
    assert_eq!(comments[0].text, "fine");
    // Like the menu, a new comment opens the panel.
    assert!(ui.get_comments_open());
}

/// The shell started again, as the next run of the program does (the
/// testing platform is set up once per thread).
fn restart(kind: DocKind) -> App {
    let app = setup(cli::Options {
        open: vec![kind],
        ..cli::Options::default()
    })
    .expect("the window is made");
    app.ui.window().set_size(LogicalSize::new(1200.0, 800.0));
    app.ui.show().unwrap();
    app
}

#[test]
fn the_marks_switch_survives_a_restart_and_a_bad_file_gives_the_default() {
    let app = app_opening(DocKind::Writer);
    let ui = &app.ui;
    assert!(!app.shell.borrow().show_marks);
    ui.invoke_format(67);
    assert!(app.shell.borrow().show_marks);
    let file = settings_file().expect("a settings folder");
    let started = std::time::Instant::now();
    while !Settings::load(&file).show_marks {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "the switch was written"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    // The next start reads it, and its documents show the marks.
    let again = restart(DocKind::Writer);
    assert!(again.shell.borrow().show_marks);
    assert!(with_doc(&again, |tab| tab.view.show_marks()));
    // Switch it off again; the file follows.
    again.ui.invoke_format(67);
    let started = std::time::Instant::now();
    while Settings::load(&file).show_marks {
        assert!(started.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(20));
    }
    // A missing, empty or garbage file is the default.
    for text in [
        None,
        Some(""),
        Some("\u{1}\u{2}=\u{3}\n===\nshow_marks=perhaps"),
    ] {
        match text {
            None => {
                let _ = std::fs::remove_file(&file);
            }
            Some(text) => std::fs::write(&file, text).unwrap(),
        }
        let third = restart(DocKind::Writer);
        assert!(!third.shell.borrow().show_marks, "{text:?}");
    }
}

#[test]
fn superscript_and_subscript_are_in_the_format_menu_of_a_word_tab() {
    let app = app_opening(DocKind::Writer);
    let ui = &app.ui;
    new_writer(&app);
    type_text(ui, "x2");
    // Select the "2".
    with_doc(&app, |tab| {
        let end = tab.view.caret().expect("a caret").clone();
        let mut start = end.clone();
        start.offset -= 1;
        tab.view.set_selection(start, end);
    });
    writer_ui::after_move(ui, &mut app.shell.borrow_mut());
    assert!(!ui.get_doc_super() && !ui.get_doc_sub());
    ui.invoke_sheet_format(4);
    assert!(ui.get_doc_super() && !ui.get_doc_sub());
    // One step of undo each; the other one replaces it.
    ui.invoke_sheet_format(5);
    assert!(!ui.get_doc_super() && ui.get_doc_sub());
    ui.invoke_sheet_format(5);
    assert!(!ui.get_doc_super() && !ui.get_doc_sub());
    ui.invoke_sheet_format(4);
    assert!(ui.get_doc_super());
    ui.invoke_edit_undo();
    assert!(!ui.get_doc_super() && !ui.get_doc_sub());
}

#[test]
fn a_palette_and_a_click_outside_work_with_the_panel() {
    let app = app_opening(DocKind::Writer);
    let ui = &app.ui;
    new_writer(&app);
    type_text(ui, "ab");
    command(ui, "a");
    setup_width(&app, "narrow");
    assert!(
        panel_items(ui)
            .iter()
            .any(|placed| placed.item.command == Command::TextColor.id()),
        "the colour button is in the panel"
    );
    // The colour button of the panel opens its palette, and a colour
    // chosen there colours the selected text; the panel stays.
    click(&tool(ui, Command::TextColor));
    let swatches: Vec<ElementHandle> =
        ElementHandle::find_by_element_id(ui, "ToolControl::swatch").collect();
    assert!(swatches.len() > 4, "the palette is open");
    click(&swatches[3]);
    assert!(with_doc(&app, |tab| tab.look().color).is_some());
    assert!(!controls(ui).1.is_empty(), "the panel stays after a list");
    // A click outside closes it.
    let outside = LogicalPosition::new(300.0, 600.0);
    let button = PointerEventButton::Left;
    ui.window().dispatch_event(WindowEvent::PointerPressed {
        position: outside,
        button,
    });
    ui.window().dispatch_event(WindowEvent::PointerReleased {
        position: outside,
        button,
    });
    for _ in 0..2 {
        slint::platform::update_timers_and_animations();
    }
    assert!(
        controls(ui).1.is_empty(),
        "a click outside closes the panel"
    );
}
