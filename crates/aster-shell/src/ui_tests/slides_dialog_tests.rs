//! UI tests of the dialogs of a presentation as a set: each takes the
//! keyboard when it opens (a letter does not reach the slide, Escape closes
//! it and changes nothing, Return accepts), they close without applying when
//! another tab comes to the front or a menu command that changes the
//! document is chosen, the date formats of the footer dialog can all be
//! reached, and the link dialog forgets an old problem.

use super::*;
use aster_slides::Presentation;
use std::sync::Arc;

fn choose(ui: &AppWindow, code: i32) {
    ui.invoke_format(code);
    ui.invoke_menu_marks();
}

fn command(ui: &AppWindow, item: i32) {
    ui.invoke_slide_command(item);
    ui.invoke_menu_marks();
}

fn form(ui: &AppWindow) -> DeckForm<'_> {
    ui.global::<DeckForm>()
}

fn slide_form(ui: &AppWindow) -> SlideForm<'_> {
    ui.global::<SlideForm>()
}

/// A new presentation in front (one window serves a whole test: the testing
/// backend starts once per thread).
fn fresh(app: &App) {
    let mut shell = app.shell.borrow_mut();
    shell.open_untitled(DocKind::Slides);
    after_tab_change(&app.ui, &mut shell);
}

fn snapshot(app: &App) -> (Arc<Presentation>, usize) {
    with_slides(app, |tab| {
        (tab.view.presentation().clone(), tab.view.depth())
    })
}

/// The first shape with some text typed in and selected as a whole.
fn text_shape(app: &App) {
    with_slides(app, |tab| {
        tab.view.select_shape(0);
        tab.view.enter(false);
        tab.view.type_text("abc");
        tab.view.select_shape(0);
    });
    let mut shell = app.shell.borrow_mut();
    slides_ui::after_change(&app.ui, &mut shell);
}

fn table_shape(app: &App) -> aster_slides::Shape {
    with_slides(app, |tab| {
        tab.view.presentation().slides[tab.view.current()]
            .shapes
            .iter()
            .find(|shape| shape.table.is_some())
            .expect("a table on the slide")
            .clone()
    })
}

/// A table with a cell clicked, so that the cell dialogs apply.
fn table_cell(app: &App) {
    let ui = &app.ui;
    choose(ui, 10);
    ui.set_table_rows("3".into());
    ui.set_table_columns("3".into());
    ui.invoke_table_accept();
    present(ui, &mut app.shell.borrow_mut());
    let shape = table_shape(app);
    let table = shape.table.as_ref().unwrap();
    let x = shape.frame.x + table.columns[0] + table.columns[1] / 2;
    let y = shape.frame.y + table.rows[0].height + table.rows[1].height / 2;
    let (x, y) = with_slides(app, |tab| tab.view.screen_point(x, y));
    let mut shell = app.shell.borrow_mut();
    slides_ui::pointer_down(ui, &mut shell, x, y, false, 1);
    slides_ui::pointer_up(ui, &mut shell);
}

/// A shape with an adjust handle, selected.
fn adjustable_shape(app: &App) {
    for index in 0..10 {
        app.ui.invoke_slide_gallery(0, index);
        if with_slides(app, |tab| tab.view.can_adjust()) {
            return;
        }
    }
    panic!("no shape with an adjust value in the first family");
}

/// One dialog: how it is made ready and opened, and whether it is open.
struct Case {
    name: &'static str,
    open: fn(&App),
    is_open: fn(&App) -> bool,
}

fn cases() -> Vec<Case> {
    vec![
        Case {
            name: "bullets",
            open: |app| {
                text_shape(app);
                choose(&app.ui, 250);
            },
            is_open: |app| slide_form(&app.ui).get_open(),
        },
        Case {
            name: "indent",
            open: |app| {
                text_shape(app);
                choose(&app.ui, 251);
            },
            is_open: |app| slide_form(&app.ui).get_open(),
        },
        Case {
            name: "text box",
            open: |app| {
                text_shape(app);
                choose(&app.ui, 252);
            },
            is_open: |app| slide_form(&app.ui).get_open(),
        },
        Case {
            name: "character spacing",
            open: |app| {
                text_shape(app);
                choose(&app.ui, 216);
            },
            is_open: |app| slide_form(&app.ui).get_open(),
        },
        Case {
            name: "more fonts",
            open: |app| {
                text_shape(app);
                choose(&app.ui, 253);
            },
            is_open: |app| slide_form(&app.ui).get_open(),
        },
        Case {
            name: "border style",
            open: |app| {
                table_cell(app);
                choose(&app.ui, 272);
            },
            is_open: |app| slide_form(&app.ui).get_open(),
        },
        Case {
            name: "cell margins",
            open: |app| {
                table_cell(app);
                choose(&app.ui, 273);
            },
            is_open: |app| slide_form(&app.ui).get_open(),
        },
        Case {
            name: "line spacing options",
            open: |app| {
                text_shape(app);
                choose(&app.ui, 336);
            },
            is_open: |app| app.ui.get_spc_open(),
        },
        Case {
            name: "gradient",
            open: |app| {
                text_shape(app);
                command(&app.ui, 110);
            },
            is_open: |app| app.ui.get_grad_open(),
        },
        Case {
            name: "transparency",
            open: |app| {
                // A rectangle: the placeholder has no fill to make clear.
                choose(&app.ui, 145);
                command(&app.ui, 117);
            },
            is_open: |app| app.ui.get_alp_open(),
        },
        Case {
            name: "adjust shape",
            open: |app| {
                adjustable_shape(app);
                command(&app.ui, 140);
            },
            is_open: |app| app.ui.get_adj_open(),
        },
        Case {
            name: "more colours",
            open: |app| {
                text_shape(app);
                choose(&app.ui, 300);
            },
            is_open: |app| app.ui.get_colour_open(),
        },
        Case {
            name: "insert table",
            open: |app| choose(&app.ui, 10),
            is_open: |app| app.ui.get_table_open(),
        },
        Case {
            name: "background",
            open: |app| command(&app.ui, 300),
            is_open: |app| form(&app.ui).get_open() == 1,
        },
        Case {
            name: "slide size",
            open: |app| command(&app.ui, 301),
            is_open: |app| form(&app.ui).get_open() == 2,
        },
        Case {
            name: "header and footer",
            open: |app| command(&app.ui, 302),
            is_open: |app| form(&app.ui).get_open() == 3,
        },
        Case {
            name: "link",
            open: |app| {
                text_shape(app);
                choose(&app.ui, 8);
            },
            is_open: |app| form(&app.ui).get_open() == 4,
        },
        Case {
            name: "advance after",
            open: |app| command(&app.ui, 308),
            is_open: |app| form(&app.ui).get_open() == 5,
        },
        Case {
            name: "export pictures",
            open: |app| app.ui.invoke_file_export_pictures(),
            is_open: |app| app.ui.get_export_open(),
        },
    ]
}

#[test]
fn every_dialog_takes_the_keyboard_a_letter_changes_nothing_and_escape_closes() {
    let app = slides_app();
    let ui = &app.ui;
    for case in cases() {
        fresh(&app);
        (case.open)(&app);
        assert!((case.is_open)(&app), "{} did not open", case.name);
        let before = snapshot(&app);
        // No click first: the keys go to the dialog.
        type_text(ui, "q");
        assert!((case.is_open)(&app), "{} closed on a letter", case.name);
        key(ui, Key::Escape);
        assert!(!(case.is_open)(&app), "{} stayed open on Escape", case.name);
        let after = snapshot(&app);
        assert_eq!(
            *before.0, *after.0,
            "{}: the presentation changed",
            case.name
        );
        assert_eq!(before.1, after.1, "{}: an undo step was added", case.name);
    }
}

#[test]
fn return_accepts_in_every_dialog() {
    let app = slides_app();
    let ui = &app.ui;
    for case in cases() {
        // The export asks the system where to save: not in a test.
        if case.name == "export pictures" {
            continue;
        }
        fresh(&app);
        (case.open)(&app);
        assert!((case.is_open)(&app), "{} did not open", case.name);
        if case.name == "link" {
            form(ui).set_lk_address("https://example.com/a".into());
        }
        if case.name == "advance after" {
            form(ui).set_pr_text("2".into());
        }
        key(ui, Key::Return);
        // The footer dialog applies and stays to say what was left out.
        let done = !(case.is_open)(&app)
            || (case.name == "header and footer" && form(ui).get_ft_applied());
        assert!(done, "{} did not take Return", case.name);
    }
}

#[test]
fn a_dialog_closes_without_applying_when_the_tab_in_front_changes() {
    let app = slides_app();
    let ui = &app.ui;
    for case in cases() {
        fresh(&app);
        let mine = app.shell.borrow().tabs.active_id().unwrap();
        (case.open)(&app);
        assert!((case.is_open)(&app), "{} did not open", case.name);
        let before = snapshot(&app);
        // A file comes to the front, as one opened from the Finder does.
        {
            let mut shell = app.shell.borrow_mut();
            shell.open_untitled(DocKind::Markdown);
            after_tab_change(ui, &mut shell);
        }
        assert!(
            !(case.is_open)(&app),
            "{} stayed open over the other tab",
            case.name
        );
        assert!(app.shell.borrow().slide_form.is_none());
        // Back in the presentation nothing was applied.
        {
            let mut shell = app.shell.borrow_mut();
            shell.tabs.activate(mine);
            after_tab_change(ui, &mut shell);
        }
        let after = snapshot(&app);
        assert_eq!(*before.0, *after.0, "{}: applied", case.name);
        assert_eq!(before.1, after.1);
    }
}

#[test]
fn closing_the_tab_from_the_menu_closes_its_dialog() {
    let app = slides_app();
    let ui = &app.ui;
    command(ui, 301);
    assert_eq!(form(ui).get_open(), 2);
    ui.invoke_file_close();
    assert_eq!(form(ui).get_open(), 0);
}

#[test]
fn a_menu_command_that_changes_the_document_closes_the_dialog_first() {
    let app = slides_app();
    let ui = &app.ui;
    // Undo, a format item and Delete slide, each behind a dialog.
    command(ui, 0);
    let slides = with_slides(&app, |tab| tab.view.count());
    assert_eq!(slides, 2);
    command(ui, 301);
    assert_eq!(form(ui).get_open(), 2);
    ui.invoke_edit_undo();
    assert_eq!(form(ui).get_open(), 0);
    assert_eq!(with_slides(&app, |tab| tab.view.count()), 1);
    text_shape(&app);
    choose(ui, 250);
    assert!(slide_form(ui).get_open());
    ui.invoke_sheet_format(0);
    assert!(!slide_form(ui).get_open());
    command(ui, 0);
    command(ui, 301);
    assert_eq!(form(ui).get_open(), 2);
    command(ui, 2);
    assert_eq!(form(ui).get_open(), 0);
    assert_eq!(with_slides(&app, |tab| tab.view.count()), 1);
}

#[test]
fn all_the_date_formats_can_be_reached_and_the_chosen_one_is_listed() {
    let app = slides_app();
    let ui = &app.ui;
    ui.window().set_size(slint::LogicalSize::new(1200.0, 800.0));
    let window = ui.window().size().width as f32 / ui.window().scale_factor();
    let card_left = (window - 460.0) / 2.0;
    // The list shows some rows and scrolls to the chosen one when it opens:
    // whichever is chosen, its row is in the dialog, inside the card, and a
    // row next to it can be clicked.
    for index in 0..13usize {
        command(ui, 302);
        assert_eq!(form(ui).get_open(), 3);
        form(ui).set_ft_date(1);
        form(ui).set_ft_date_mode(0);
        let formats = form(ui).get_ft_formats();
        assert_eq!(formats.row_count(), 13);
        form(ui).set_ft_format(index as i32);
        present(ui, &mut app.shell.borrow_mut());
        let name = formats.row_data(index).unwrap();
        let found = ElementHandle::find_by_accessible_label(ui, name.as_str())
            .next()
            .unwrap_or_else(|| {
                let all: Vec<String> = (0..formats.row_count())
                    .map(|i| {
                        let n = formats.row_data(i).unwrap();
                        format!(
                            "{n}={}",
                            ElementHandle::find_by_accessible_label(ui, n.as_str()).count()
                        )
                    })
                    .collect();
                panic!(
                    "the chosen format {name:?} is not in view: {all:?} chosen {}",
                    form(ui).get_ft_format()
                )
            });
        let at = found.absolute_position();
        let size = found.size();
        assert!(at.x >= card_left - 1.0, "{name:?} starts outside the card");
        assert!(
            at.x + size.width <= card_left + 460.0 + 1.0,
            "{name:?} ends outside the card"
        );
        assert_eq!(found.accessible_checked(), Some(true), "{name:?}");
        // The row next to it can be clicked and is chosen.
        let other = if index > 0 { index - 1 } else { 1 };
        let other_name = formats.row_data(other).unwrap();
        if let Some(next) = ElementHandle::find_by_accessible_label(ui, other_name.as_str()).next()
        {
            click_at(ui, center(&next));
            assert_eq!(form(ui).get_ft_format(), other as i32, "{other_name:?}");
        }
        key(ui, Key::Escape);
        assert_eq!(form(ui).get_open(), 0);
    }
}

#[test]
fn the_link_dialog_forgets_the_problem_when_the_kind_or_the_address_changes() {
    let app = slides_app();
    let ui = &app.ui;
    text_shape(&app);
    choose(ui, 8);
    assert_eq!(form(ui).get_open(), 4);
    form(ui).set_lk_address("ftp://nowhere".into());
    form(ui).invoke_accept(0);
    assert_eq!(form(ui).get_open(), 4);
    assert!(!form(ui).get_lk_problem().is_empty());
    // The kind is chosen in the list.
    let words = app.shell.borrow().language.strings();
    form(ui).set_lk_kind(1);
    let found = ElementHandle::find_by_accessible_label(ui, words.dk_link_kind_jump)
        .next()
        .unwrap();
    click_at(ui, center(&found));
    assert_eq!(form(ui).get_lk_kind(), 2);
    assert!(form(ui).get_lk_problem().is_empty());
    // A wrong address again, then edited.
    form(ui).set_lk_kind(0);
    form(ui).invoke_accept(0);
    assert!(!form(ui).get_lk_problem().is_empty());
    form(ui).invoke_changed(20);
    assert!(form(ui).get_lk_problem().is_empty());
}

#[test]
fn the_first_text_field_of_a_form_has_the_keyboard_and_its_text_is_replaced() {
    let app = slides_app();
    let ui = &app.ui;
    table_cell(&app);
    choose(ui, 273);
    assert!(slide_form(ui).get_open());
    assert_eq!(slide_form(ui).get_focus_row(), 0);
    // A typed digit goes into the field (it is selected, so it replaces the
    // text).
    type_text(ui, "7");
    let typed = app.shell.borrow().slide_form.as_ref().unwrap().rows[0]
        .text
        .clone();
    assert_eq!(typed, "7");
    key(ui, Key::Escape);
    assert!(!slide_form(ui).get_open());
}
