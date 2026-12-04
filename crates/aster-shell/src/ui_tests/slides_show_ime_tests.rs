//! UI tests of the input method during the slide show: it is switched off
//! when the show starts (`ime_off_for_show` records that the window was told;
//! the testing backend has no system window to ask), stays off on the blank
//! and end screens, comes back when the show ends however it ends, and an
//! event that still arrives during the show changes nothing.

use super::*;
use aster_surface::ImeEvent;

fn deck(count: usize) -> App {
    let app = slides_app();
    for _ in 1..count {
        app.ui.invoke_slide_command(0);
    }
    with_slides(&app, |tab| tab.view.go_to(0));
    app
}

fn show_key(ui: &AppWindow, text: &str) {
    ui.invoke_show_key(text.into(), false);
}

fn off(app: &App) -> bool {
    app.shell.borrow().ime_off_for_show
}

#[test]
fn the_input_method_is_off_for_the_whole_show_and_on_again_after_it() {
    let app = deck(2);
    let ui = &app.ui;
    assert!(!off(&app));
    // Escape.
    ui.invoke_slide_command(303);
    assert!(ui.get_presenting() && off(&app));
    // The blank screens (B, W) and back.
    show_key(ui, "b");
    assert!(off(&app));
    show_key(ui, "b");
    show_key(ui, "w");
    assert!(ui.get_presenting() && off(&app));
    show_key(ui, "w");
    show_key(ui, &char::from(Key::Escape).to_string());
    assert!(!ui.get_presenting() && !off(&app));
    // The end screen, then a key leaves.
    ui.invoke_slide_command(303);
    show_key(ui, &char::from(Key::RightArrow).to_string());
    show_key(ui, &char::from(Key::RightArrow).to_string());
    assert!(ui.global::<DeckForm>().get_show_ended());
    assert!(ui.get_presenting() && off(&app));
    show_key(ui, &char::from(Key::RightArrow).to_string());
    assert!(!ui.get_presenting() && !off(&app));
}

#[test]
fn an_input_method_event_during_the_show_changes_nothing() {
    let app = deck(1);
    let ui = &app.ui;
    with_slides(&app, |tab| {
        tab.view.select_shape(0);
        tab.view.enter(false);
    });
    ui.invoke_slide_command(303);
    assert!(ui.get_presenting());
    let before = with_slides(&app, |tab| {
        (tab.view.presentation().clone(), tab.view.depth())
    });
    {
        let mut shell = app.shell.borrow_mut();
        slides_ui::ime(
            ui,
            &mut shell,
            ImeEvent::Preedit {
                text: "ni".into(),
                cursor: None,
            },
        );
        slides_ui::ime(ui, &mut shell, ImeEvent::Commit("你".into()));
    }
    let after = with_slides(&app, |tab| {
        (tab.view.presentation().clone(), tab.view.depth())
    });
    assert!(std::sync::Arc::ptr_eq(&before.0, &after.0));
    assert_eq!(before.1, after.1);
    assert!(!with_slides(&app, |tab| tab.view.is_composing()));
}
