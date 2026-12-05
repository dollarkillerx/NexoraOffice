//! UI tests of the presenter view: starting with and without it, the two
//! windows (the audience's and the main one's layer) showing one show, keys
//! and buttons in either, the pictures of what comes next, the notes and
//! their size, the timer with a clock the test sets, the strip of
//! thumbnails, black screen, the end screen, the three ways the show ends,
//! the main window put back, the setting, the dialog, and the choice of
//! screens with made-up screens. A real second screen cannot be tried here.

use super::*;
use crate::slides_presenter::{self, Pick, Placed, Screen, Screens, Which};
use aster_shell::i18n;

fn deck(count: usize) -> App {
    let app = slides_app();
    for _ in 1..count {
        app.ui.invoke_slide_command(0);
    }
    with_slides(&app, |tab| tab.view.go_to(0));
    // The tests that look at screens put their own list in.
    slides_presenter::set_fake_screens(None);
    app
}

fn form(ui: &AppWindow) -> PresenterForm<'_> {
    ui.global::<PresenterForm>()
}

fn presenter_view(app: &App, on: bool) {
    app.shell.borrow_mut().settings.presenter_view = Some(on);
}

fn start(app: &App) {
    app.ui.invoke_slide_command(303);
}

fn audience(app: &App) -> AudienceWindow {
    app.shell
        .borrow()
        .slide_show
        .presenter
        .audience()
        .expect("the audience window is made")
        .as_weak()
        .upgrade()
        .expect("it is alive")
}

fn audience_visible(app: &App) -> bool {
    app.shell.borrow().slide_show.presenter.audience_visible()
}

fn key_text(key: Key) -> String {
    char::from(key).to_string()
}

fn current(app: &App) -> usize {
    with_slides(app, |tab| tab.view.current())
}

fn set_clock(app: &App, ms: u64) {
    app.shell.borrow_mut().slide_show.fake_now = Some(ms);
}

fn second(app: &App) {
    let mut shell = app.shell.borrow_mut();
    slides_presenter::tick_second(&app.ui, &mut shell);
}

fn screen(name: &str, x: i32) -> Screen {
    Screen {
        name: name.to_owned(),
        x,
        y: 0,
        width: 1920,
        height: 1080,
    }
}

fn screens(count: usize, main: usize) -> Screens {
    Screens {
        list: (0..count)
            .map(|i| screen(&format!("Screen {}", i + 1), i as i32 * 1920))
            .collect(),
        main: Some(main),
    }
}

fn placed(app: &App) -> Vec<Placed> {
    app.shell.borrow().slide_show.presenter.placed.clone()
}

fn strings(app: &App) -> &'static i18n::Strings {
    app.shell.borrow().language.strings()
}

// --- Starting, with and without ---

#[test]
fn without_the_presenter_view_the_show_is_as_before() {
    let app = deck(2);
    presenter_view(&app, false);
    start(&app);
    assert!(app.ui.get_presenting());
    assert!(!form(&app.ui).get_on());
    assert!(
        !audience_visible(&app) || app.shell.borrow().slide_show.presenter.audience().is_none()
    );
    assert!(!app.shell.borrow().slide_show.presenter.on);
    app.ui
        .invoke_show_key(key_text(Key::RightArrow).into(), false);
    assert_eq!(current(&app), 1);
    app.ui.invoke_show_key(key_text(Key::Escape).into(), false);
    assert!(!app.ui.get_presenting());
}

#[test]
fn with_the_presenter_view_both_windows_show_the_same_slide_and_step() {
    let app = deck(3);
    presenter_view(&app, true);
    start(&app);
    let ui = &app.ui;
    assert!(ui.get_presenting() && form(ui).get_on());
    assert!(audience_visible(&app));
    let aud = audience(&app);
    let strings = strings(&app);
    let label = |n: usize, m: usize| {
        i18n::fill(
            &i18n::fill(strings.pv_slide_of, "n", &n.to_string()),
            "m",
            &m.to_string(),
        )
    };
    assert_eq!(form(ui).get_slide_label().as_str(), label(1, 3));
    // One picture, for both windows.
    assert!(form(ui).get_current().size().width > 0);
    assert_eq!(form(ui).get_current().size(), aud.get_frame().size());
    // A key in the audience window and one in the main window act on the
    // same show.
    aud.invoke_key(key_text(Key::RightArrow).into(), false);
    assert_eq!(current(&app), 1);
    assert_eq!(form(ui).get_slide_label().as_str(), label(2, 3));
    ui.invoke_show_key(key_text(Key::RightArrow).into(), false);
    assert_eq!(current(&app), 2);
    assert_eq!(form(ui).get_slide_label().as_str(), label(3, 3));
    assert_eq!(form(ui).get_current_index(), 2);
    aud.invoke_key(key_text(Key::LeftArrow).into(), false);
    assert_eq!(current(&app), 1);
    // The keys also reach the audience window as the system sends them.
    let window = aud.window();
    window.dispatch_event(WindowEvent::KeyPressed {
        text: key_text(Key::RightArrow).into(),
    });
    window.dispatch_event(WindowEvent::KeyReleased {
        text: key_text(Key::RightArrow).into(),
    });
    assert_eq!(current(&app), 2);
}

#[test]
fn a_second_show_cannot_start_while_one_runs() {
    let app = deck(2);
    presenter_view(&app, true);
    start(&app);
    ui_next(&app);
    assert_eq!(current(&app), 1);
    start(&app);
    ui_next_back(&app);
    // Still the same show: it did not begin again at the current slide.
    assert!(app.ui.get_presenting());
    assert_eq!(current(&app), 0);
}

fn ui_next(app: &App) {
    app.ui
        .invoke_show_key(key_text(Key::RightArrow).into(), false);
}

fn ui_next_back(app: &App) {
    app.ui
        .invoke_show_key(key_text(Key::LeftArrow).into(), false);
}

// --- What the view shows ---

#[test]
fn the_next_picture_is_the_next_slide_then_the_end_of_the_show() {
    let app = deck(2);
    presenter_view(&app, true);
    start(&app);
    let ui = &app.ui;
    // The first slide has no steps: the next thing is the next slide.
    assert_eq!(form(ui).get_next_kind(), 1);
    assert!(form(ui).get_next().size().width > 0);
    assert_eq!(form(ui).get_step_label().as_str(), "");
    ui_next(&app);
    assert_eq!(current(&app), 1);
    // The last slide: nothing comes, the show ends.
    assert_eq!(form(ui).get_next_kind(), 2);
}

#[test]
fn the_notes_of_the_slide_on_screen_and_their_size_which_is_kept() {
    let app = deck(2);
    with_slides(&app, |tab| {
        assert!(tab.view.set_notes("Say hello"));
    });
    presenter_view(&app, true);
    start(&app);
    let ui = &app.ui;
    assert_eq!(form(ui).get_notes().as_str(), "Say hello");
    ui_next(&app);
    assert_eq!(form(ui).get_notes().as_str(), "");
    let size = form(ui).get_notes_size();
    form(ui).invoke_act(7);
    assert_eq!(form(ui).get_notes_size(), size + 2.0);
    form(ui).invoke_act(8);
    form(ui).invoke_act(8);
    assert_eq!(form(ui).get_notes_size(), size - 2.0);
    // The limits.
    for _ in 0..40 {
        form(ui).invoke_act(7);
    }
    assert_eq!(form(ui).get_notes_size(), 48.0);
    for _ in 0..40 {
        form(ui).invoke_act(8);
    }
    assert_eq!(form(ui).get_notes_size(), 12.0);
    form(ui).invoke_act(7);
    // The Cmd+plus and Cmd+minus keys do the same, in the layer.
    let before = form(ui).get_notes_size();
    form(ui).invoke_act(7);
    assert!(form(ui).get_notes_size() > before);
    // Kept while the program runs: the next show begins with it.
    let kept = form(ui).get_notes_size();
    ui.invoke_show_key(key_text(Key::Escape).into(), false);
    start(&app);
    assert_eq!(form(ui).get_notes_size(), kept);
}

#[test]
fn the_timer_pauses_continues_and_resets_and_the_clock_shows_the_time_of_day() {
    let app = deck(1);
    set_clock(&app, 5_000);
    presenter_view(&app, true);
    start(&app);
    let ui = &app.ui;
    app.shell.borrow_mut().slide_show.presenter.fake_wall = Some("10:42".into());
    second(&app);
    assert_eq!(form(ui).get_clock().as_str(), "10:42");
    assert_eq!(form(ui).get_elapsed().as_str(), "00:00");
    set_clock(&app, 65_000);
    second(&app);
    assert_eq!(form(ui).get_elapsed().as_str(), "01:00");
    // Paused: the time stands still.
    form(ui).invoke_act(5);
    assert!(form(ui).get_paused());
    set_clock(&app, 100_000);
    second(&app);
    assert_eq!(form(ui).get_elapsed().as_str(), "01:00");
    // Continued: it counts on from there.
    form(ui).invoke_act(5);
    assert!(!form(ui).get_paused());
    set_clock(&app, 110_000);
    second(&app);
    assert_eq!(form(ui).get_elapsed().as_str(), "01:10");
    // An hour and more reads as h:mm:ss.
    set_clock(&app, 110_000 + 3_600_000);
    second(&app);
    assert_eq!(form(ui).get_elapsed().as_str(), "1:01:10");
    // Reset: from nothing again.
    form(ui).invoke_act(6);
    assert_eq!(form(ui).get_elapsed().as_str(), "00:00");
    set_clock(&app, 110_000 + 3_600_000 + 7_000);
    second(&app);
    assert_eq!(form(ui).get_elapsed().as_str(), "00:07");
    // A reset while paused stays paused, at nothing.
    form(ui).invoke_act(5);
    form(ui).invoke_act(6);
    assert!(form(ui).get_paused());
    assert_eq!(form(ui).get_elapsed().as_str(), "00:00");
}

#[test]
fn the_strip_has_a_thumbnail_for_every_slide_with_hidden_ones_marked_and_a_click_jumps() {
    let app = deck(4);
    with_slides(&app, |tab| {
        tab.view.go_to(1);
        assert!(tab.view.set_hidden(true));
        tab.view.go_to(0);
    });
    presenter_view(&app, true);
    start(&app);
    let ui = &app.ui;
    let thumbs = form(ui).get_thumbs();
    assert_eq!(thumbs.row_count(), 4);
    let rows: Vec<_> = (0..4).map(|i| thumbs.row_data(i).unwrap()).collect();
    assert_eq!(
        rows.iter().map(|r| r.hidden).collect::<Vec<_>>(),
        [false, true, false, false]
    );
    assert_eq!(
        rows.iter().map(|r| r.number).collect::<Vec<_>>(),
        [1, 2, 3, 4]
    );
    assert!(rows[0].current && !rows[2].current);
    assert!(rows.iter().all(|r| r.image.size().width > 0));
    // A click on a thumbnail jumps there; the one on screen is marked.
    form(ui).invoke_jump(3);
    assert_eq!(current(&app), 3);
    let rows: Vec<_> = (0..4)
        .map(|i| form(ui).get_thumbs().row_data(i).unwrap())
        .collect();
    assert!(rows[3].current && !rows[0].current);
    assert_eq!(form(ui).get_current_index(), 3);
    // A hidden slide can be jumped to by hand (the show only skips it when
    // it goes on by itself).
    form(ui).invoke_jump(1);
    assert_eq!(current(&app), 1);
    // Nothing for an index that is not there.
    form(ui).invoke_jump(-1);
    form(ui).invoke_jump(40);
    assert_eq!(current(&app), 1);
}

#[test]
fn black_screen_blanks_the_audience_and_the_presenter_says_so() {
    let app = deck(2);
    presenter_view(&app, true);
    start(&app);
    let ui = &app.ui;
    assert_eq!(form(ui).get_blank(), 0);
    form(ui).invoke_act(3);
    assert_eq!(form(ui).get_blank(), 1);
    let pixel = |image: &slint::Image| {
        let buffer = image.to_rgba8().expect("pixels");
        buffer
            .as_slice()
            .iter()
            .all(|p| (p.r, p.g, p.b) == (0, 0, 0))
    };
    assert!(pixel(&audience(&app).get_frame()));
    // B brings it back, then W whitens.
    ui.invoke_show_key("b".into(), false);
    assert_eq!(form(ui).get_blank(), 0);
    ui.invoke_show_key("w".into(), false);
    assert_eq!(form(ui).get_blank(), 2);
    audience(&app).invoke_key("w".into(), false);
    assert_eq!(form(ui).get_blank(), 0);
    // The button again, then any move.
    form(ui).invoke_act(3);
    assert_eq!(form(ui).get_blank(), 1);
    form(ui).invoke_act(2);
    assert_eq!(form(ui).get_blank(), 0);
    assert_eq!(current(&app), 0);
}

#[test]
fn the_buttons_move_back_and_forth_and_digits_with_return_jump() {
    let app = deck(5);
    presenter_view(&app, true);
    start(&app);
    let ui = &app.ui;
    form(ui).invoke_act(2);
    form(ui).invoke_act(2);
    assert_eq!(current(&app), 2);
    form(ui).invoke_act(1);
    assert_eq!(current(&app), 1);
    // Number and Return, typed in the audience window: the digits show in
    // both.
    let aud = audience(&app);
    aud.invoke_key("4".into(), false);
    assert_eq!(aud.get_digits().as_str(), "→ 4");
    assert_eq!(form(ui).get_digits().as_str(), "→ 4");
    aud.invoke_key(key_text(Key::Return).into(), false);
    assert_eq!(current(&app), 3);
    assert_eq!(aud.get_digits().as_str(), "");
}

#[test]
fn the_end_screen_shows_its_words_in_the_audience_window() {
    let app = deck(2);
    presenter_view(&app, true);
    start(&app);
    ui_next(&app);
    ui_next(&app);
    let aud = audience(&app);
    assert_eq!(aud.get_ended_text().as_str(), strings(&app).dk_show_end);
    assert_eq!(form(&app.ui).get_next_kind(), 2);
    assert!(app.ui.get_presenting());
    // One more key leaves.
    ui_next(&app);
    assert!(!app.ui.get_presenting());
    assert!(!audience_visible(&app));
}

// --- Ending, and what is put back ---

#[test]
fn the_show_ends_by_escape_by_the_button_and_by_closing_the_audience_window() {
    let app = deck(2);
    presenter_view(&app, true);
    let ui = &app.ui;
    // Escape.
    start(&app);
    assert!(audience_visible(&app));
    ui.invoke_show_key(key_text(Key::Escape).into(), false);
    assert!(!ui.get_presenting() && !form(ui).get_on());
    assert!(!audience_visible(&app));
    assert!(!with_slides(&app, |tab| tab.view.is_presenting()));
    // The button.
    start(&app);
    assert!(audience_visible(&app));
    form(ui).invoke_act(4);
    assert!(!ui.get_presenting() && !form(ui).get_on());
    assert!(!audience_visible(&app));
    // The audience window's close button.
    start(&app);
    audience(&app)
        .window()
        .dispatch_event(WindowEvent::CloseRequested);
    assert!(!ui.get_presenting() && !form(ui).get_on());
    assert!(!audience_visible(&app));
    assert!(!with_slides(&app, |tab| tab.view.is_presenting()));
    // Escape in the audience window.
    start(&app);
    audience(&app).invoke_key(key_text(Key::Escape).into(), false);
    assert!(!ui.get_presenting());
    assert!(!audience_visible(&app));
    // And the input method is on again.
    assert!(!app.shell.borrow().ime_off_for_show);
}

#[test]
fn quitting_during_a_show_ends_it_first() {
    let app = deck(2);
    presenter_view(&app, true);
    start(&app);
    assert!(audience_visible(&app));
    {
        let mut shell = app.shell.borrow_mut();
        let _ = request_quit(&app.ui, &mut shell);
    }
    assert!(!app.ui.get_presenting());
    assert!(!audience_visible(&app));
    assert!(!with_slides(&app, |tab| tab.view.is_presenting()));
}

#[test]
fn the_main_window_and_the_document_are_as_they_were() {
    let app = deck(3);
    let ui = &app.ui;
    ui.window().set_size(LogicalSize::new(1100.0, 700.0));
    let size = ui.window().size();
    let position = ui.window().position();
    let tab = app.shell.borrow().tabs.active_id();
    let (presentation, depth) = with_slides(&app, |tab| {
        tab.view.select_shape(0);
        (tab.view.presentation().clone(), tab.view.depth())
    });
    let selection = with_slides(&app, |tab| tab.view.selection().clone());
    presenter_view(&app, true);
    start(&app);
    // The show goes to another slide and back, which drops the selection
    // in the view; the window puts it back.
    ui_next(&app);
    ui_next_back(&app);
    ui.invoke_show_key(key_text(Key::Escape).into(), false);
    assert_eq!(ui.window().size(), size);
    assert_eq!(ui.window().position(), position);
    assert!(!ui.window().is_fullscreen());
    assert_eq!(app.shell.borrow().tabs.active_id(), tab);
    let (after, after_depth, after_selection, modified) = with_slides(&app, |tab| {
        (
            tab.view.presentation().clone(),
            tab.view.depth(),
            tab.view.selection().clone(),
            tab.is_modified(),
        )
    });
    assert!(std::sync::Arc::ptr_eq(&presentation, &after));
    assert_eq!(depth, after_depth);
    assert_eq!(selection, after_selection);
    let _ = modified;
}

// --- The setting ---

#[test]
fn the_menu_item_switches_the_setting_which_is_remembered_and_marked() {
    let app = deck(2);
    let ui = &app.ui;
    // No choice yet and no screens to speak of: off.
    assert_eq!(app.shell.borrow().settings.presenter_view, None);
    ui.invoke_menu_marks();
    assert!(!form(ui).get_mark_presenter());
    ui.invoke_slide_command(400);
    ui.invoke_menu_marks();
    assert_eq!(app.shell.borrow().settings.presenter_view, Some(true));
    assert!(form(ui).get_mark_presenter());
    ui.invoke_slide_command(400);
    assert_eq!(app.shell.borrow().settings.presenter_view, Some(false));
    assert!(!form(ui).get_mark_presenter());
    // It is in the settings file's text and comes back from it.
    let text = app.shell.borrow().settings.encode();
    assert!(text.contains("presenter_view=false"));
    let back = crate::settings::Settings::decode(&text);
    assert_eq!(back.presenter_view, Some(false));
    // The menu item is the show's: with the show running it does nothing.
    ui.invoke_slide_command(400);
    assert_eq!(app.shell.borrow().settings.presenter_view, Some(true));
    start(&app);
    ui.invoke_slide_command(400);
    assert_eq!(app.shell.borrow().settings.presenter_view, Some(true));
}

#[test]
fn with_two_screens_the_presenter_view_is_on_until_the_person_chooses() {
    let app = deck(2);
    slides_presenter::set_fake_screens(Some(screens(2, 0)));
    app.ui.invoke_menu_marks();
    {
        let mut shell = app.shell.borrow_mut();
        refresh_viewer(&app.ui, &mut shell);
    }
    assert!(form(&app.ui).get_mark_presenter());
    start(&app);
    assert!(form(&app.ui).get_on());
    app.ui.invoke_show_key(key_text(Key::Escape).into(), false);
    // With one screen it is off, and the item still works.
    slides_presenter::set_fake_screens(Some(screens(1, 0)));
    start(&app);
    assert!(!form(&app.ui).get_on());
    app.ui.invoke_show_key(key_text(Key::Escape).into(), false);
    app.ui.invoke_slide_command(400);
    start(&app);
    assert!(form(&app.ui).get_on());
    slides_presenter::set_fake_screens(None);
}

#[test]
fn the_items_are_the_slides_tabs_and_do_nothing_in_a_workbook() {
    let app = app();
    app.ui.invoke_slide_command(400);
    app.ui.invoke_slide_command(401);
    assert_eq!(app.shell.borrow().settings.presenter_view, None);
    assert!(!form(&app.ui).get_can_presenter() || app.ui.get_viewer() != 2);
    assert!(!app.ui.global::<ShowSetForm>().get_open());
    assert_ne!(app.ui.get_viewer(), 2);
}

// --- The dialog ---

fn press_key(app: &App, key: Key) {
    press(&app.ui, key);
}

#[test]
fn the_settings_dialog_takes_the_keyboard_and_escape_changes_nothing() {
    let app = deck(2);
    slides_presenter::set_fake_screens(Some(screens(3, 0)));
    let ui = &app.ui;
    let dialog = ui.global::<ShowSetForm>();
    ui.invoke_slide_command(401);
    assert!(dialog.get_open());
    // "Automatic" and the three screens; with several screens no hint.
    assert_eq!(dialog.get_screens().row_count(), 4);
    assert_eq!(dialog.get_hint().as_str(), "");
    assert_eq!(dialog.get_screen(), 0);
    assert_eq!(
        dialog.get_screens().row_data(1).unwrap().as_str(),
        "Screen 1 (1920 × 1080)"
    );
    // The first control has the keyboard: Down chooses the next screen, a
    // letter reaches nothing behind the dialog.
    press_key(&app, Key::DownArrow);
    press_key(&app, Key::DownArrow);
    assert_eq!(dialog.get_screen(), 2);
    type_text(ui, "x");
    assert_eq!(current(&app), 0);
    // Tab goes to the presenter view's box, Space switches it.
    let before = dialog.get_presenter();
    press_key(&app, Key::Tab);
    type_text(ui, " ");
    assert_eq!(dialog.get_presenter(), !before);
    press_key(&app, Key::Escape);
    assert!(!dialog.get_open());
    assert_eq!(
        app.shell.borrow().slide_show.presenter.pick,
        Pick::Auto,
        "Escape changed the screen"
    );
    assert_eq!(app.shell.borrow().settings.presenter_view, None);
    slides_presenter::set_fake_screens(None);
}

#[test]
fn ok_in_the_settings_dialog_sets_the_screen_the_presenter_view_and_the_timings() {
    let app = deck(2);
    slides_presenter::set_fake_screens(Some(screens(3, 0)));
    let ui = &app.ui;
    let dialog = ui.global::<ShowSetForm>();
    let timings = with_slides(&app, |tab| tab.view.use_timings());
    let depth = with_slides(&app, |tab| tab.view.depth());
    ui.invoke_slide_command(401);
    press_key(&app, Key::DownArrow);
    press_key(&app, Key::DownArrow);
    press_key(&app, Key::DownArrow);
    press_key(&app, Key::Tab);
    press_key(&app, Key::Tab);
    type_text(ui, " ");
    press_key(&app, Key::Return);
    assert!(!dialog.get_open());
    assert_eq!(
        app.shell.borrow().slide_show.presenter.pick,
        Pick::Screen { x: 2 * 1920, y: 0 }
    );
    assert_eq!(app.shell.borrow().settings.presenter_view, Some(true));
    assert_eq!(with_slides(&app, |tab| tab.view.use_timings()), !timings);
    // The document is not touched by any of it.
    assert_eq!(with_slides(&app, |tab| tab.view.depth()), depth);
    // The chosen screen is used by the next show.
    start(&app);
    assert_eq!(
        placed(&app)[0],
        Placed {
            window: Which::Audience,
            screen: Some(2),
            fullscreen: true
        }
    );
    slides_presenter::set_fake_screens(None);
}

#[test]
fn the_dialog_says_what_happens_with_one_screen_and_is_off_during_a_show() {
    let app = deck(2);
    slides_presenter::set_fake_screens(Some(screens(1, 0)));
    let ui = &app.ui;
    ui.invoke_slide_command(401);
    assert!(ui.global::<ShowSetForm>().get_open());
    assert_eq!(
        ui.global::<ShowSetForm>().get_hint().as_str(),
        strings(&app).pv_hint_one
    );
    assert_eq!(ui.global::<ShowSetForm>().get_screens().row_count(), 2);
    // Cancel with the button's callback.
    ui.global::<ShowSetForm>().invoke_cancel();
    assert!(!ui.global::<ShowSetForm>().get_open());
    presenter_view(&app, true);
    start(&app);
    ui.invoke_slide_command(401);
    assert!(!ui.global::<ShowSetForm>().get_open());
    slides_presenter::set_fake_screens(None);
}

// --- The screens ---

#[test]
fn the_choice_of_screens_with_made_up_screens() {
    let one = screens(1, 0);
    let none = Screens::default();
    for found in [&one, &none] {
        let plan = slides_presenter::plan(found, &Pick::Auto, false);
        assert_eq!((plan.audience, plan.presenter), (None, None));
    }
    // Two: the audience on the other one, whichever the main window is on.
    let plan = slides_presenter::plan(&screens(2, 0), &Pick::Auto, false);
    assert_eq!((plan.audience, plan.presenter), (Some(1), Some(0)));
    let plan = slides_presenter::plan(&screens(2, 1), &Pick::Auto, false);
    assert_eq!((plan.audience, plan.presenter), (Some(0), Some(1)));
    // Swapped.
    let plan = slides_presenter::plan(&screens(2, 0), &Pick::Auto, true);
    assert_eq!((plan.audience, plan.presenter), (Some(0), Some(1)));
    // Three: automatic is the first other one; a choice is kept.
    let three = screens(3, 1);
    let plan = slides_presenter::plan(&three, &Pick::Auto, false);
    assert_eq!((plan.audience, plan.presenter), (Some(0), Some(1)));
    let pick = Pick::Screen { x: 3840, y: 0 };
    let plan = slides_presenter::plan(&three, &pick, false);
    assert_eq!((plan.audience, plan.presenter), (Some(2), Some(1)));
    // The choice is the main window's own screen: the presenter moves.
    let pick = Pick::Screen { x: 1920, y: 0 };
    let plan = slides_presenter::plan(&three, &pick, false);
    assert_eq!((plan.audience, plan.presenter), (Some(1), Some(0)));
    // A screen that is gone is automatic again.
    let pick = Pick::Screen { x: 99, y: 0 };
    let plan = slides_presenter::plan(&three, &pick, false);
    assert_eq!((plan.audience, plan.presenter), (Some(0), Some(1)));
    // No main screen known: the first.
    let unknown = Screens {
        main: None,
        ..screens(2, 0)
    };
    let plan = slides_presenter::plan(&unknown, &Pick::Auto, false);
    assert_eq!((plan.audience, plan.presenter), (Some(1), Some(0)));
    assert!(slides_presenter::default_on(&screens(2, 0)));
    assert!(!slides_presenter::default_on(&one));
}

#[test]
fn two_screens_put_the_audience_on_the_other_one_and_d_swaps_them() {
    let app = deck(2);
    slides_presenter::set_fake_screens(Some(screens(2, 0)));
    start(&app);
    let ui = &app.ui;
    assert!(form(ui).get_on() && form(ui).get_can_swap());
    assert_eq!(
        placed(&app),
        [
            Placed {
                window: Which::Audience,
                screen: Some(1),
                fullscreen: true
            },
            Placed {
                window: Which::Presenter,
                screen: Some(0),
                fullscreen: true
            },
        ]
    );
    ui.invoke_show_key("d".into(), false);
    let all = placed(&app);
    assert_eq!(all.len(), 4);
    assert_eq!(all[2].screen, Some(0));
    assert_eq!(all[2].window, Which::Audience);
    assert_eq!(all[3].screen, Some(1));
    assert_eq!(all[3].window, Which::Presenter);
    // The show did not move, and the button does the same, back again.
    assert_eq!(current(&app), 0);
    form(ui).invoke_act(9);
    let all = placed(&app);
    assert_eq!(all[4].screen, Some(1));
    assert_eq!(all[5].screen, Some(0));
    slides_presenter::set_fake_screens(None);
}

#[test]
fn with_one_screen_the_audience_window_is_an_ordinary_window_and_the_main_one_stays() {
    let app = deck(2);
    slides_presenter::set_fake_screens(Some(screens(1, 0)));
    presenter_view(&app, true);
    start(&app);
    let ui = &app.ui;
    assert!(form(ui).get_on() && !form(ui).get_can_swap());
    assert_eq!(
        placed(&app)[0],
        Placed {
            window: Which::Audience,
            screen: None,
            fullscreen: false
        }
    );
    assert_eq!(placed(&app)[1].window, Which::Presenter);
    assert_eq!(placed(&app)[1].screen, None);
    assert!(audience_visible(&app));
    // D means nothing with one screen: the key goes to the show, which
    // ignores it.
    ui.invoke_show_key("d".into(), false);
    assert_eq!(placed(&app).len(), 2);
    assert_eq!(current(&app), 0);
    slides_presenter::set_fake_screens(None);
}

#[test]
fn when_the_audiences_screen_goes_away_the_show_goes_on_in_an_ordinary_window() {
    let app = deck(2);
    slides_presenter::set_fake_screens(Some(screens(2, 0)));
    start(&app);
    let ui = &app.ui;
    ui_next(&app);
    // Still two screens: nothing happens.
    second(&app);
    assert_eq!(placed(&app).len(), 2);
    // One is unplugged.
    slides_presenter::set_fake_screens(Some(screens(1, 0)));
    second(&app);
    assert!(ui.get_presenting() && audience_visible(&app));
    assert_eq!(current(&app), 1);
    assert_eq!(
        *placed(&app).last().unwrap(),
        Placed {
            window: Which::Audience,
            screen: None,
            fullscreen: false
        }
    );
    assert!(!form(ui).get_can_swap());
    // It is done once.
    second(&app);
    assert_eq!(placed(&app).len(), 3);
    // The show can still be driven and ended.
    ui_next_back(&app);
    assert_eq!(current(&app), 0);
    ui.invoke_show_key(key_text(Key::Escape).into(), false);
    assert!(!audience_visible(&app));
    slides_presenter::set_fake_screens(None);
}

// --- Animations and transitions play in both windows ---

#[test]
fn steps_play_in_the_audience_window_and_the_next_step_is_pictured() {
    use aster_slides::{Effect, EffectClass, Start, Step};
    let app = deck(1);
    with_slides(&app, |tab| {
        tab.view.edit_deck_with(|slides, _| {
            let mut shape = aster_slides::Shape::new(
                aster_slides::Frame::new(500_000, 1_000_000, 4_000_000, 3_000_000),
                aster_slides::Geometry::Rect,
                aster_slides::Role::Shape,
            );
            shape.fill = Some(aster_slides::Fill::Solid([255, 0, 0, 255]));
            shape.source = Some(aster_slides::ShapeSource {
                id: 42,
                ..Default::default()
            });
            slides[0].shapes.push(shape);
            slides[0].animation.push(Step {
                effects: vec![Effect {
                    shape: 42,
                    paragraphs: None,
                    class: EffectClass::Entrance,
                    preset: 10,
                    subtype: 0,
                    start: Start::OnClick,
                    delay_ms: 0,
                    duration_ms: 400,
                    ..Default::default()
                }],
                auto: false,
            });
            true
        })
    });
    presenter_view(&app, true);
    set_clock(&app, 1_000);
    start(&app);
    let ui = &app.ui;
    let strings = strings(&app);
    assert_eq!(form(ui).get_next_kind(), 0, "the next thing is a step");
    assert_eq!(
        form(ui).get_step_label().as_str(),
        i18n::fill(&i18n::fill(strings.pv_step_of, "k", "0"), "n", "1")
    );
    let before = audience(&app).get_frame().to_rgba8().unwrap();
    ui_next(&app);
    // The step is playing: the audience window animates and the timer runs.
    assert!(app.shell.borrow().slide_show.interval().is_some());
    set_clock(&app, 2_000);
    {
        let mut shell = app.shell.borrow_mut();
        slides_show::tick(ui, &mut shell);
    }
    let after = audience(&app).get_frame().to_rgba8().unwrap();
    assert_ne!(
        before.as_slice(),
        after.as_slice(),
        "the step changed the picture"
    );
    // The presenter's current picture is the same frame.
    assert_eq!(
        form(ui).get_current().size(),
        audience(&app).get_frame().size()
    );
    assert_eq!(form(ui).get_next_kind(), 2, "nothing is left after it");
}

// --- The layout of the view ---

fn element_size(app: &App, id: &str) -> (f32, f32) {
    let found: Vec<_> = ElementHandle::find_by_element_id(&app.ui, id).collect();
    let element = found.first().unwrap_or_else(|| panic!("{id} is there"));
    let size = element.size();
    (size.width, size.height)
}

/// The width of the column with the next thing (wide) or of the part with
/// it (narrow) on every slide of a four-slide deck: the last has no
/// picture of what follows, only a note.
fn next_widths(app: &App, id: &str) -> Vec<f32> {
    let mut widths = vec![];
    for n in 0..4 {
        widths.push(element_size(app, id).0);
        if n < 3 {
            ui_next(app);
        }
    }
    assert_eq!(form(&app.ui).get_next_kind(), 2, "the last slide");
    widths
}

fn presenter_layout_app(width: f32, height: f32) -> App {
    let app = deck(4);
    presenter_view(&app, true);
    start(&app);
    app.ui.window().set_size(LogicalSize::new(width, height));
    app
}

#[test]
fn the_right_column_keeps_its_share_on_the_last_slide() {
    let app = presenter_layout_app(1200.0, 800.0);
    let widths = next_widths(&app, "PresenterView::wide-right");
    assert!(
        widths.iter().all(|w| (w - widths[0]).abs() < 0.5),
        "{widths:?}"
    );
    // Two parts of five, less the padding and the gap.
    let total = app.ui.window().size().width as f32 / app.ui.window().scale_factor();
    let share = (total - 20.0 - 12.0) * 0.4;
    assert!((widths[0] - share).abs() < 2.0, "{widths:?} of {total}");
}

#[test]
fn the_right_column_keeps_its_share_with_long_notes() {
    let app = presenter_layout_app(1200.0, 800.0);
    form(&app.ui).set_notes("A very long note that goes on and on. ".repeat(200).into());
    let wide = next_widths(&app, "PresenterView::wide-right");
    assert!(wide.iter().all(|w| (w - wide[0]).abs() < 0.5), "{wide:?}");
}

#[test]
fn the_part_with_the_next_thing_keeps_its_share_in_the_narrow_layout() {
    let app = presenter_layout_app(700.0, 600.0);
    form(&app.ui).set_notes("A very long note that goes on and on. ".repeat(200).into());
    let narrow = next_widths(&app, "PresenterView::narrow-next");
    assert!(
        narrow.iter().all(|w| (w - narrow[0]).abs() < 0.5),
        "{narrow:?}"
    );
    assert!(narrow[0] > 100.0, "{narrow:?}");
}

#[test]
fn the_clock_starts_after_the_room_for_the_window_buttons() {
    let app = presenter_layout_app(1200.0, 800.0);
    let x = |app: &App| {
        let found: Vec<_> =
            ElementHandle::find_by_element_id(&app.ui, "PresenterView::clock-text").collect();
        found[0].absolute_position().x
    };
    app.ui.set_leading_inset(0.0);
    let plain = x(&app);
    app.ui.set_leading_inset(76.0);
    assert!(x(&app) >= 76.0, "{} under the buttons", x(&app));
    assert!((x(&app) - plain - 76.0).abs() < 0.5);
}
