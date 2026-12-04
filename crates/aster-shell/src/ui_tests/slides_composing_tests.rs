//! UI tests of the rule that while an input method composes in a
//! presentation every command is refused: the menus, the toolbar and the
//! shortcuts change nothing and the composition goes on; and that leaving
//! the tab drops the composition.

use super::*;
use aster_surface::ImeEvent;
use std::sync::Arc;

fn composing_app() -> App {
    let app = slides_app();
    with_slides(&app, |tab| {
        tab.view.select_shape(0);
        tab.view.enter(false);
        tab.view.type_text("ab");
        tab.view.ime(ImeEvent::Preedit {
            text: "ni".into(),
            cursor: Some((2, 2)),
        });
        assert!(tab.view.is_composing());
    });
    app
}

fn state(app: &App) -> (String, bool) {
    with_slides(app, |tab| {
        (
            format!("{:?}", tab.view.selection()),
            tab.view.is_composing(),
        )
    })
}

#[test]
fn no_menu_code_or_toolbar_command_runs_while_composing() {
    let app = composing_app();
    let ui = &app.ui;
    let before = state(&app);
    let deck = with_slides(&app, |tab| tab.view.presentation().clone());
    let depth = with_slides(&app, |tab| tab.view.depth());
    for code in 0..420 {
        ui.invoke_format(code);
        ui.invoke_sheet_format(code);
        ui.invoke_slide_command(code);
    }
    for family in 0..8 {
        for index in 0..30 {
            ui.invoke_slide_gallery(family, index);
        }
    }
    for id in 0..200 {
        ui.invoke_toolbar_command(id);
        for option in 0..3 {
            ui.invoke_toolbar_option(id, option);
        }
    }
    ui.invoke_edit_undo();
    ui.invoke_edit_redo();
    ui.invoke_edit_cut();
    ui.invoke_edit_copy();
    ui.invoke_edit_paste();
    ui.invoke_edit_select_all();
    ui.invoke_file_export_pdf();
    ui.invoke_file_export_pictures();
    ui.invoke_replace_one();
    ui.invoke_replace_all();
    command(ui, "b");
    command(ui, "d");
    assert_eq!(state(&app), before);
    assert_eq!(with_slides(&app, |tab| tab.view.depth()), depth);
    assert!(Arc::ptr_eq(
        &deck,
        &with_slides(&app, |tab| tab.view.presentation().clone())
    ));
    assert!(!ui.get_export_open());
    // The commit is the only way the composed text gets in.
    with_slides(&app, |tab| tab.view.ime(ImeEvent::Commit("你".into())));
    assert!(!with_slides(&app, |tab| tab.view.is_composing()));
}

#[test]
fn leaving_the_tab_drops_the_composition() {
    let app = composing_app();
    let slides = app.shell.borrow().tabs.active_id().unwrap();
    let mut shell = app.shell.borrow_mut();
    shell.open_untitled(DocKind::Writer);
    match shell.contents.get_mut(&slides) {
        Some(Content::Slides(tab)) => assert!(!tab.view.is_composing()),
        _ => panic!("a presentation tab"),
    }
}
