//! UI tests of the slide show and what leads to it in the window: the
//! Transition submenu (kinds, directions, duration, advance after, on click,
//! apply to all), Use Timings, Remove Animations, Play from Start, and the
//! show itself: keys, clicks, the end screen, the digits, the timer that runs
//! only while something needs it, and a show that never changes the file.
//! The show's clock is a number the test sets (`ShowDriver::fake_now`).

use super::*;
use aster_slides::{Effect, EffectClass, Scope, Start, Step, Transition, TransitionKind};

use crate::slides_show;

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

fn deck(count: usize) -> App {
    let app = slides_app();
    for _ in 1..count {
        slide_item(&app.ui, 0);
    }
    with_slides(&app, |tab| tab.view.go_to(0));
    app
}

fn current(app: &App) -> usize {
    with_slides(app, |tab| tab.view.current())
}

fn transition(app: &App, slide: usize) -> Option<Transition> {
    with_slides(app, |tab| {
        tab.view.presentation().slides[slide].transition.clone()
    })
}

fn key(ui: &AppWindow, key: Key) {
    ui.invoke_show_key(char::from(key).to_string().into(), false);
}

fn set_clock(app: &App, ms: u64) {
    app.shell.borrow_mut().slide_show.fake_now = Some(ms);
}

fn tick(app: &App) {
    let mut shell = app.shell.borrow_mut();
    slides_show::tick(&app.ui, &mut shell);
}

fn interval(app: &App) -> Option<std::time::Duration> {
    app.shell.borrow().slide_show.interval()
}

fn ms(n: u64) -> Option<std::time::Duration> {
    Some(std::time::Duration::from_millis(n))
}

// --- The Transition submenu ---

#[test]
fn the_transition_submenu_marks_the_kind_and_each_choice_is_one_step() {
    let app = deck(2);
    let ui = &app.ui;
    with_slides(&app, |tab| tab.view.go_to(1));
    ui.invoke_menu_marks();
    assert!(form(ui).get_can_transition());
    // No transition: "None" is marked and the duration is off.
    assert!(form(ui).get_mark_tr_0());
    assert!(!form(ui).get_can_duration());
    // Fade.
    slide_item(ui, 321);
    assert_eq!(
        transition(&app, 1).map(|t| t.kind),
        Some(TransitionKind::Fade)
    );
    assert!(form(ui).get_mark_tr_1());
    assert!(!form(ui).get_mark_tr_0());
    assert!(!form(ui).get_mark_tr_2());
    assert!(form(ui).get_can_duration());
    // Through black is its own item.
    slide_item(ui, 322);
    assert!(transition(&app, 1).unwrap().through_black);
    assert!(form(ui).get_mark_tr_2());
    assert!(!form(ui).get_mark_tr_1());
    ui.invoke_edit_undo();
    assert!(!transition(&app, 1).unwrap().through_black);
    ui.invoke_edit_undo();
    assert_eq!(transition(&app, 1), None);
    // Every kind the menu lists can be chosen and is marked on its own.
    for code in 321..=338 {
        slide_item(ui, code);
        let t = transition(&app, 1).expect("a transition");
        let index = (code - 320) as usize;
        let marks = [
            form(ui).get_mark_tr_0(),
            form(ui).get_mark_tr_1(),
            form(ui).get_mark_tr_2(),
            form(ui).get_mark_tr_3(),
            form(ui).get_mark_tr_4(),
            form(ui).get_mark_tr_5(),
            form(ui).get_mark_tr_6(),
            form(ui).get_mark_tr_7(),
            form(ui).get_mark_tr_8(),
            form(ui).get_mark_tr_9(),
            form(ui).get_mark_tr_10(),
            form(ui).get_mark_tr_11(),
            form(ui).get_mark_tr_12(),
            form(ui).get_mark_tr_13(),
            form(ui).get_mark_tr_14(),
            form(ui).get_mark_tr_15(),
            form(ui).get_mark_tr_16(),
            form(ui).get_mark_tr_17(),
            form(ui).get_mark_tr_18(),
        ];
        assert_eq!(marks.iter().filter(|m| **m).count(), 1, "{t:?}");
        assert!(marks[index], "code {code}: {t:?}");
    }
    // None takes it away again.
    slide_item(ui, 320);
    assert_eq!(transition(&app, 1), None);
    assert!(form(ui).get_mark_tr_0());
}

#[test]
fn directions_are_on_only_where_the_kind_has_them() {
    let app = deck(2);
    let ui = &app.ui;
    with_slides(&app, |tab| tab.view.go_to(1));
    // Fade has no direction.
    slide_item(ui, 321);
    assert!(!form(ui).get_dir_on_0());
    assert!(!form(ui).get_dir_on_3());
    // Push has four.
    slide_item(ui, 323);
    let on = [
        form(ui).get_dir_on_0(),
        form(ui).get_dir_on_1(),
        form(ui).get_dir_on_2(),
        form(ui).get_dir_on_3(),
        form(ui).get_dir_on_4(),
    ];
    assert_eq!(on, [true, true, true, true, false]);
    let before = transition(&app, 1);
    // A direction the kind does not have changes nothing.
    slide_item(ui, 344);
    assert_eq!(transition(&app, 1), before);
    // Up.
    slide_item(ui, 342);
    assert_eq!(
        transition(&app, 1).unwrap().direction,
        Some(aster_slides::Direction::Up)
    );
    assert!(form(ui).get_mark_dir_2());
    assert!(!form(ui).get_mark_dir_0());
    ui.invoke_edit_undo();
    assert_ne!(
        transition(&app, 1).unwrap().direction,
        Some(aster_slides::Direction::Up)
    );
    // With no transition on the slide the submenu is off.
    slide_item(ui, 320);
    assert!(form(ui).get_can_transition());
}

#[test]
fn duration_and_advance_ask_for_seconds_and_say_what_is_wrong() {
    let app = deck(2);
    let ui = &app.ui;
    let text = strings(&app);
    with_slides(&app, |tab| tab.view.go_to(1));
    // Duration needs a transition.
    slide_item(ui, 307);
    assert_eq!(form(ui).get_open(), 0);
    slide_item(ui, 321);
    slide_item(ui, 307);
    assert_eq!(form(ui).get_open(), 5);
    assert_eq!(form(ui).get_pr_title().as_str(), text.dk_duration_title);
    form(ui).set_pr_text("abc".into());
    form(ui).invoke_accept(0);
    assert_eq!(form(ui).get_open(), 5);
    assert!(!form(ui).get_pr_problem().is_empty());
    form(ui).set_pr_text("1.234".into());
    form(ui).invoke_accept(0);
    assert_eq!(form(ui).get_open(), 5);
    form(ui).set_pr_text("-1".into());
    form(ui).invoke_accept(0);
    assert_eq!(form(ui).get_open(), 5);
    form(ui).set_pr_text("9999".into());
    form(ui).invoke_accept(0);
    assert_eq!(form(ui).get_open(), 5);
    // A comma is a decimal mark too.
    form(ui).set_pr_text("2,5".into());
    form(ui).invoke_accept(0);
    assert_eq!(form(ui).get_open(), 0);
    assert_eq!(transition(&app, 1).unwrap().duration_ms, 2500);
    ui.invoke_edit_undo();
    assert_ne!(transition(&app, 1).unwrap().duration_ms, 2500);
    // Cancel changes nothing.
    slide_item(ui, 307);
    form(ui).set_pr_text("4".into());
    form(ui).invoke_cancel();
    assert_ne!(transition(&app, 1).unwrap().duration_ms, 4000);

    // Advance after: empty for none.
    slide_item(ui, 308);
    assert_eq!(form(ui).get_open(), 5);
    assert_eq!(form(ui).get_pr_title().as_str(), text.dk_advance_title);
    assert_eq!(form(ui).get_pr_text().as_str(), "");
    form(ui).set_pr_text("3".into());
    form(ui).invoke_accept(0);
    assert_eq!(transition(&app, 1).unwrap().after_ms, Some(3000));
    assert!(form(ui).get_timings());
    slide_item(ui, 308);
    assert_eq!(form(ui).get_pr_text().as_str(), "3");
    form(ui).set_pr_text("".into());
    form(ui).invoke_accept(0);
    assert_eq!(transition(&app, 1).unwrap().after_ms, None);
}

#[test]
fn a_timing_on_a_slide_with_no_transition_makes_a_cut_and_on_click_toggles() {
    let app = deck(2);
    let ui = &app.ui;
    with_slides(&app, |tab| tab.view.go_to(1));
    slide_item(ui, 308);
    form(ui).set_pr_text("5".into());
    form(ui).invoke_accept(0);
    let t = transition(&app, 1).expect("a cut holding the time");
    assert_eq!(t.kind, TransitionKind::Cut);
    assert_eq!(t.after_ms, Some(5000));
    // It is still "None" in the menu.
    assert!(form(ui).get_mark_tr_0());
    // On click is marked and toggles.
    assert!(form(ui).get_mark_adv_click());
    slide_item(ui, 310);
    assert!(!transition(&app, 1).unwrap().on_click);
    assert!(!form(ui).get_mark_adv_click());
    slide_item(ui, 310);
    assert!(transition(&app, 1).unwrap().on_click);
    // Taking the time away takes the empty cut away.
    slide_item(ui, 308);
    form(ui).set_pr_text("".into());
    form(ui).invoke_accept(0);
    assert_eq!(transition(&app, 1), None);
}

#[test]
fn apply_to_all_gives_every_slide_the_transition_in_one_step() {
    let app = deck(3);
    let ui = &app.ui;
    with_slides(&app, |tab| tab.view.go_to(1));
    slide_item(ui, 324);
    slide_item(ui, 309);
    let all: Vec<_> = (0..3).map(|i| transition(&app, i)).collect();
    assert!(all.iter().all(|t| t == &all[1] && t.is_some()), "{all:?}");
    ui.invoke_edit_undo();
    assert_eq!(transition(&app, 0), None);
    assert_eq!(transition(&app, 2), None);
    assert!(transition(&app, 1).is_some());
}

#[test]
fn use_timings_is_a_check_item_and_not_a_change_of_the_file() {
    let app = deck(2);
    let ui = &app.ui;
    let modified = with_slides(&app, |tab| tab.view.is_modified());
    let on = with_slides(&app, |tab| tab.view.use_timings());
    assert_eq!(form(ui).get_mark_timings(), on);
    slide_item(ui, 304);
    assert_eq!(with_slides(&app, |tab| tab.view.use_timings()), !on);
    assert_eq!(form(ui).get_mark_timings(), !on);
    assert_eq!(with_slides(&app, |tab| tab.view.is_modified()), modified);
    slide_item(ui, 304);
    assert_eq!(with_slides(&app, |tab| tab.view.use_timings()), on);
}

#[test]
fn remove_animations_takes_them_from_the_slide_or_from_all() {
    let app = deck(3);
    let ui = &app.ui;
    // Nothing to remove on a plain deck.
    assert!(!form(ui).get_can_remove_anim());
    assert!(!form(ui).get_can_remove_anim_all());
    // Two slides get an effect on their first shape.
    with_slides(&app, |tab| {
        tab.view.edit_deck_with(|slides, _| {
            for slide in slides.iter_mut().take(2) {
                slide.shapes[0].source = Some(aster_slides::ShapeSource {
                    id: 42,
                    ..Default::default()
                });
                slide.animation.push(Step {
                    effects: vec![Effect {
                        shape: 42,
                        paragraphs: None,
                        class: EffectClass::Entrance,
                        preset: 10,
                        subtype: 0,
                        start: Start::OnClick,
                        delay_ms: 0,
                        duration_ms: 500,
                        ..Default::default()
                    }],
                    auto: false,
                });
            }
            true
        })
    });
    {
        let mut shell = app.shell.borrow_mut();
        slides_ui::after_change(&app.ui, &mut shell);
    }
    ui.invoke_menu_marks();
    assert!(form(ui).get_can_remove_anim());
    assert!(form(ui).get_can_remove_anim_all());
    // The status bar counts the slide's animations.
    let words = ui.get_status_words().to_string();
    assert!(words.contains('1'), "{words}");
    slide_item(ui, 305);
    let left = |app: &App| -> Vec<usize> {
        with_slides(app, |tab| {
            tab.view
                .presentation()
                .slides
                .iter()
                .map(|s| s.animation.len())
                .collect()
        })
    };
    assert_eq!(left(&app), vec![0, 1, 0]);
    assert!(!form(ui).get_can_remove_anim());
    assert!(form(ui).get_can_remove_anim_all());
    ui.invoke_edit_undo();
    assert_eq!(left(&app), vec![1, 1, 0]);
    // All slides at once, one step.
    slide_item(ui, 306);
    assert_eq!(left(&app), vec![0, 0, 0]);
    assert!(!form(ui).get_can_remove_anim_all());
    ui.invoke_edit_undo();
    assert_eq!(left(&app), vec![1, 1, 0]);
}

#[test]
fn the_items_are_off_while_the_show_runs_and_in_other_documents() {
    let app = deck(2);
    let ui = &app.ui;
    slide_item(ui, 9);
    assert!(ui.get_presenting());
    // Commands of the deck do nothing while presenting.
    slide_item(ui, 300);
    slide_item(ui, 307);
    assert_eq!(form(ui).get_open(), 0);
    key(ui, Key::Escape);
    assert!(!ui.get_presenting());
    {
        let mut shell = app.shell.borrow_mut();
        shell.open_untitled(DocKind::Writer);
        after_tab_change(&app.ui, &mut shell);
    }
    slide_item(ui, 303);
    assert!(!ui.get_presenting());
}

// --- The show ---

#[test]
fn play_from_start_goes_to_the_first_slide_and_present_from_the_current() {
    let app = deck(3);
    let ui = &app.ui;
    with_slides(&app, |tab| tab.view.go_to(2));
    slide_item(ui, 9);
    assert!(ui.get_presenting());
    assert_eq!(current(&app), 2);
    key(ui, Key::Escape);
    assert!(!ui.get_presenting());
    slide_item(ui, 303);
    assert!(ui.get_presenting());
    assert_eq!(current(&app), 0);
    key(ui, Key::RightArrow);
    assert_eq!(current(&app), 1);
    key(ui, Key::LeftArrow);
    assert_eq!(current(&app), 0);
    key(ui, Key::Escape);
    assert!(!ui.get_presenting());
    assert!(!with_slides(&app, |tab| tab.view.is_presenting()));
}

#[test]
fn the_end_screen_comes_after_the_last_slide_and_a_key_leaves_it() {
    let app = deck(2);
    let ui = &app.ui;
    slide_item(ui, 303);
    key(ui, Key::RightArrow);
    assert!(!form(ui).get_show_ended());
    key(ui, Key::RightArrow);
    assert!(form(ui).get_show_ended());
    assert!(ui.get_presenting());
    assert!(!strings(&app).dk_show_end.is_empty());
    key(ui, Key::RightArrow);
    assert!(!ui.get_presenting());
    assert!(!form(ui).get_show_ended());
}

#[test]
fn typing_a_number_and_return_jumps_and_the_overlay_shows_the_digits() {
    let app = deck(4);
    let ui = &app.ui;
    slide_item(ui, 303);
    ui.invoke_show_key("3".into(), false);
    assert_eq!(form(ui).get_show_digits().as_str(), "→ 3");
    key(ui, Key::Return);
    assert_eq!(form(ui).get_show_digits().as_str(), "");
    assert_eq!(current(&app), 2);
    // Escape clears digits that were typed, then leaves.
    ui.invoke_show_key("1".into(), false);
    assert_eq!(form(ui).get_show_digits().as_str(), "→ 1");
    key(ui, Key::Escape);
    assert!(ui.get_presenting());
    assert_eq!(form(ui).get_show_digits().as_str(), "");
    key(ui, Key::Escape);
    assert!(!ui.get_presenting());
}

#[test]
fn a_click_moves_on_and_the_show_never_changes_the_file() {
    let app = deck(3);
    let ui = &app.ui;
    let modified = with_slides(&app, |tab| tab.view.is_modified());
    let can_undo = ui.get_can_undo();
    slide_item(ui, 303);
    ui.invoke_show_click(10.0, 10.0);
    assert_eq!(current(&app), 1);
    ui.invoke_show_click(10.0, 10.0);
    assert_eq!(current(&app), 2);
    key(ui, Key::Escape);
    assert!(!ui.get_presenting());
    assert_eq!(with_slides(&app, |tab| tab.view.is_modified()), modified);
    assert_eq!(ui.get_can_undo(), can_undo);
}

#[test]
fn the_timer_runs_only_while_a_transition_plays_or_a_timed_advance_waits() {
    let app = deck(3);
    let ui = &app.ui;
    // Slide 1 has a fade; slide 0 moves on by itself after 2 seconds.
    with_slides(&app, |tab| {
        tab.view
            .set_transition(Some(Transition::new(TransitionKind::Fade)), Scope::Current);
    });
    // (the current slide is 0: the fade is into slide 0; move it to slide 1)
    with_slides(&app, |tab| {
        tab.view.set_transition(None, Scope::Current);
        tab.view.go_to(1);
        tab.view
            .set_transition(Some(Transition::new(TransitionKind::Fade)), Scope::Current);
        tab.view.go_to(0);
    });
    slide_item(ui, 308);
    form(ui).set_pr_text("2".into());
    form(ui).invoke_accept(0);
    assert_eq!(transition(&app, 0).unwrap().after_ms, Some(2000));
    // Use Timings is on.
    assert!(with_slides(&app, |tab| tab.view.use_timings()));

    set_clock(&app, 0);
    slide_item(ui, 303);
    assert!(ui.get_presenting());
    // The slide waits for its time: a slow timer.
    assert_eq!(interval(&app), ms(100));
    set_clock(&app, 1000);
    tick(&app);
    assert_eq!(current(&app), 0);
    assert_eq!(interval(&app), ms(100));
    // The time comes: the show moves to slide 1 and the fade plays, so the
    // timer is a fast one.
    set_clock(&app, 2100);
    tick(&app);
    assert_eq!(current(&app), 1);
    assert_eq!(interval(&app), ms(16));
    // The fade runs to its end, then nothing needs the timer.
    set_clock(&app, 20_000);
    tick(&app);
    assert!(!with_slides(&app, |tab| tab.view.show_animating()));
    assert_eq!(interval(&app), None);
    // Leaving stops it for good.
    key(ui, Key::Escape);
    assert_eq!(interval(&app), None);
}

#[test]
fn without_use_timings_a_timed_slide_waits_for_a_key_and_the_timer_is_off() {
    let app = deck(2);
    let ui = &app.ui;
    slide_item(ui, 308);
    form(ui).set_pr_text("1".into());
    form(ui).invoke_accept(0);
    slide_item(ui, 304);
    assert!(!with_slides(&app, |tab| tab.view.use_timings()));
    set_clock(&app, 0);
    slide_item(ui, 303);
    assert_eq!(interval(&app), None);
    set_clock(&app, 60_000);
    tick(&app);
    assert_eq!(current(&app), 0);
    key(ui, Key::Escape);
}

#[test]
fn a_key_is_given_the_time_so_a_waiting_advance_is_not_missed() {
    let app = deck(3);
    let ui = &app.ui;
    slide_item(ui, 308);
    form(ui).set_pr_text("1".into());
    form(ui).invoke_accept(0);
    set_clock(&app, 0);
    slide_item(ui, 303);
    // The timer has not fired, but a key arrives after the time: the view
    // is told the time first, then the key.
    set_clock(&app, 1500);
    key(ui, Key::RightArrow);
    assert!(current(&app) >= 1);
    key(ui, Key::Escape);
}

// --- Links in the show ---

/// How a link is made in the dialog: an address, a slide (by position) or
/// a jump (position in the dialog's list: next, previous, first, last, end).
enum Aim {
    Address(&'static str),
    Slide(i32),
    Jump(i32),
}

/// A deck of `count` slides with a rectangle on slide `at` that carries the
/// link, and the show running from that slide.
fn linked_show(count: usize, at: usize, aim: Aim) -> App {
    let app = deck(count);
    let ui = &app.ui;
    with_slides(&app, |tab| tab.view.go_to(at));
    ui.invoke_format(145);
    ui.invoke_format(8);
    match aim {
        Aim::Address(address) => {
            form(ui).set_lk_kind(0);
            form(ui).set_lk_address(address.into());
        }
        Aim::Slide(index) => {
            form(ui).set_lk_kind(1);
            form(ui).set_lk_slide(index);
        }
        Aim::Jump(index) => {
            form(ui).set_lk_kind(2);
            form(ui).set_lk_jump(index);
        }
    }
    form(ui).invoke_accept(0);
    assert_eq!(form(ui).get_open(), 0);
    slide_item(ui, 9);
    assert!(ui.get_presenting());
    assert_eq!(current(&app), at);
    app
}

/// Click the middle of the linked rectangle (last shape of the current
/// slide) in the show, as the window gets it: logical pixels.
fn click_link(app: &App) {
    let (x, y) = with_slides(app, |tab| {
        let slide = &tab.view.presentation().slides[tab.view.current()];
        let frame = slide.shapes.last().unwrap().frame;
        tab.view
            .screen_point(frame.x + frame.width / 2, frame.y + frame.height / 2)
    });
    let scale = f64::from(app.ui.window().scale_factor());
    app.ui
        .invoke_show_click((x / scale) as f32, (y / scale) as f32);
}

fn opened_addresses() -> Vec<String> {
    crate::slides_links::OPENED.with(|list| list.borrow().clone())
}

fn clear_opened() {
    crate::slides_links::OPENED.with(|list| list.borrow_mut().clear());
}

#[test]
fn a_click_on_a_link_in_the_show_follows_it() {
    let app = deck(3);
    let ui = &app.ui;
    ui.invoke_format(145);
    ui.invoke_format(8);
    form(ui).set_lk_kind(1);
    form(ui).set_lk_slide(2);
    form(ui).invoke_accept(0);
    slide_item(ui, 303);
    click_link(&app);
    assert_eq!(current(&app), 2);
    assert!(ui.get_presenting());
    key(ui, Key::Escape);
    assert!(!ui.get_presenting());
}

/// A click on a link that jumps: the slide the show is on after it (`None`
/// where the show is over), starting from slide `at` of `count`.
fn jump_from(count: usize, at: usize, jump: i32) -> Option<usize> {
    let app = linked_show(count, at, Aim::Jump(jump));
    click_link(&app);
    let over = !app.ui.get_presenting();
    assert_eq!(
        over,
        !with_slides(&app, |tab| tab.view.is_presenting()),
        "window and view agree"
    );
    if over {
        assert!(!form(&app.ui).get_show_ended());
        None
    } else {
        let now = current(&app);
        key(&app.ui, Key::Escape);
        Some(now)
    }
}

#[test]
fn a_link_to_the_next_slide_goes_there() {
    assert_eq!(jump_from(4, 1, 0), Some(2));
}

#[test]
fn a_link_to_the_previous_slide_goes_back() {
    assert_eq!(jump_from(4, 2, 1), Some(1));
}

#[test]
fn a_link_to_the_first_and_the_last_slide_goes_there() {
    assert_eq!(jump_from(4, 2, 2), Some(0));
}

#[test]
fn a_link_to_the_last_slide_goes_to_the_last() {
    assert_eq!(jump_from(4, 1, 3), Some(3));
}

#[test]
fn a_link_that_ends_the_show_leaves_it() {
    assert_eq!(jump_from(4, 1, 4), None);
}

#[test]
fn next_from_a_link_on_the_last_slide_shows_the_end_screen() {
    let app = linked_show(2, 1, Aim::Jump(0));
    click_link(&app);
    assert!(app.ui.get_presenting());
    assert!(form(&app.ui).get_show_ended());
    key(&app.ui, Key::RightArrow);
    assert!(!app.ui.get_presenting());
}

#[test]
fn an_address_link_in_the_show_goes_to_the_opener_and_stays_on_the_slide() {
    clear_opened();
    let app = linked_show(3, 1, Aim::Address("https://example.com/talk"));
    click_link(&app);
    assert_eq!(
        opened_addresses(),
        vec!["https://example.com/talk".to_owned()]
    );
    assert_eq!(current(&app), 1);
    assert!(app.ui.get_presenting());
    key(&app.ui, Key::Escape);
}

#[test]
fn a_click_that_is_not_on_a_link_is_the_next_step_and_nothing_is_opened() {
    clear_opened();
    let app = linked_show(3, 0, Aim::Address("https://example.com/talk"));
    // The corner of the window is not on the rectangle.
    app.ui.invoke_show_click(2.0, 2.0);
    assert_eq!(current(&app), 1);
    assert!(opened_addresses().is_empty());
    key(&app.ui, Key::Escape);
}

#[test]
fn a_click_during_a_blank_screen_brings_the_slide_back_and_follows_nothing() {
    clear_opened();
    let app = linked_show(3, 0, Aim::Slide(2));
    app.ui.invoke_show_key("b".into(), false);
    assert!(with_slides(&app, |tab| tab.view.show_blank().is_some()));
    click_link(&app);
    assert!(with_slides(&app, |tab| tab.view.show_blank().is_none()));
    assert_eq!(current(&app), 0);
    // The next click is on the link again.
    click_link(&app);
    assert_eq!(current(&app), 2);
    assert!(opened_addresses().is_empty());
    key(&app.ui, Key::Escape);
}
