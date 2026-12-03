//! UI tests of the dialogs of batch 6: the buttons stay where they are when
//! a message comes or goes, the Styles dialog has a Cancel button, and the
//! error line of the new style form goes when the name is edited.

use super::*;

fn strings(app: &App) -> &'static i18n::Strings {
    app.shell.borrow().language.strings()
}

fn choose(ui: &AppWindow, code: i32) {
    ui.invoke_format(code);
    ui.invoke_menu_marks();
}

/// Where the first element with this accessible label is, in the window.
fn at(ui: &AppWindow, label: &str) -> (f32, f32) {
    let found = ElementHandle::find_by_accessible_label(ui, label)
        .next()
        .unwrap_or_else(|| panic!("no element labelled {label:?}"));
    let p = found.absolute_position();
    (p.x, p.y)
}

/// A button's place is the same with no message, a short one, one of two
/// hundred characters and none again.
fn buttons_stay(ui: &AppWindow, label: &str, set: impl Fn(&str)) {
    set("");
    let none = at(ui, label);
    for message in ["Short.", &"long ".repeat(60), ""] {
        set(message);
        assert_eq!(at(ui, label), none, "{label:?} moved for {message:?}");
    }
}

fn click_label(ui: &AppWindow, label: &str) {
    let found = ElementHandle::find_by_accessible_label(ui, label)
        .next()
        .unwrap_or_else(|| panic!("no element labelled {label:?}"));
    // A pointer press at its middle, as a hand would (the element itself is
    // the button's text, not the area that takes the click).
    click_at(ui, center(&found));
}

#[test]
fn the_buttons_of_the_dialogs_do_not_move_when_a_message_comes() {
    let app = app();
    let ui = &app.ui;
    let words = strings(&app);
    new_writer(&app);
    // Bookmarks.
    ui.set_bm_open(true);
    buttons_stay(ui, words.bm_delete, |m| ui.set_bm_problem(m.into()));
    ui.set_bm_open(false);
    // Tab stops.
    ui.set_tstop_open(true);
    buttons_stay(ui, words.tabs_add, |m| ui.set_tstop_problem(m.into()));
    ui.set_tstop_open(false);
    // The page number format.
    ui.set_pn_open(true);
    buttons_stay(ui, words.button_ok, |m| ui.set_pn_problem(m.into()));
    ui.set_pn_open(false);
    // The question for one line of text (the numbering value).
    ui.set_prompt_open(true);
    buttons_stay(ui, words.button_ok, |m| ui.set_prompt_problem(m.into()));
    ui.set_prompt_open(false);
    // Styles: the problem, and what was done, in the list form.
    type_text(ui, "x");
    choose(ui, 123);
    assert!(ui.get_sty_open());
    buttons_stay(ui, words.style_new, |m| ui.set_sty_problem(m.into()));
    buttons_stay(ui, words.style_new, |m| ui.set_sty_info(m.into()));
}

#[test]
fn the_styles_dialog_has_the_same_size_in_both_forms_and_a_long_name_stays_on_one_line() {
    let app = app();
    let ui = &app.ui;
    let words = strings(&app);
    new_writer(&app);
    type_text(ui, "x");
    choose(ui, 123);
    let card = |ui: &AppWindow| {
        ElementHandle::find_by_element_id(ui, "StyleDialog::card")
            .next()
            .expect("the dialog's card")
            .size()
    };
    let normal = card(ui);
    // The message of a style with a long name.
    ui.set_sty_info(i18n::fill(words.style_made, "name", &"名".repeat(100)).into());
    assert_eq!(card(ui), normal);
    // The new style form.
    ui.invoke_sty_new();
    assert_eq!(ui.get_sty_mode(), 1);
    assert_eq!(card(ui), normal);
    ui.invoke_sty_create();
    assert_eq!(ui.get_sty_name_problem().as_str(), words.style_err_empty);
    assert_eq!(card(ui), normal);
}

#[test]
fn cancel_closes_the_styles_dialog_and_drops_what_was_not_applied() {
    let app = app();
    let ui = &app.ui;
    let words = strings(&app);
    new_writer(&app);
    type_text(ui, "x");
    let default = with_doc(&app, |tab| tab.view.default_style_id());
    let before = with_doc(&app, |tab| tab.view.style_format(&default).unwrap().size);
    choose(ui, 123);
    ui.set_sty_size("33".into());
    click_label(ui, words.button_cancel);
    assert!(!ui.get_sty_open());
    assert_eq!(
        with_doc(&app, |tab| tab.view.style_format(&default).unwrap().size),
        before
    );
    // OK applies what was typed and closes.
    choose(ui, 123);
    ui.set_sty_size("33".into());
    click_label(ui, words.button_ok);
    assert!(!ui.get_sty_open());
    assert_eq!(
        with_doc(&app, |tab| tab.view.style_format(&default).unwrap().size),
        33.0
    );
    // An entry that is refused keeps the dialog open, with the reason.
    choose(ui, 123);
    ui.set_sty_size("abc".into());
    click_label(ui, words.button_ok);
    assert!(ui.get_sty_open());
    assert_ne!(ui.get_sty_problem().as_str(), "");
    // Escape does what Cancel does.
    ui.set_sty_problem(slint::SharedString::new());
    ui.set_sty_size("40".into());
    key(ui, Key::Escape);
    assert!(!ui.get_sty_open());
    assert_eq!(
        with_doc(&app, |tab| tab.view.style_format(&default).unwrap().size),
        33.0
    );
}

#[test]
fn the_error_under_the_name_of_a_new_style_goes_when_the_name_is_edited() {
    let app = app();
    let ui = &app.ui;
    let words = strings(&app);
    new_writer(&app);
    type_text(ui, "x");
    choose(ui, 123);
    ui.invoke_sty_new();
    ui.invoke_sty_create();
    assert_eq!(ui.get_sty_name_problem().as_str(), words.style_err_empty);
    let field = ElementHandle::find_by_accessible_label(ui, words.style_new_name)
        .find(|e| e.type_name().is_some_and(|t| t == "TextInput"))
        .expect("the name field");
    click_at(ui, center(&field));
    type_text(ui, "N");
    assert_eq!(ui.get_sty_name_problem().as_str(), "");
}
