//! UI tests of the date and the time of day the presentations show: every
//! presentation tab is given the local date and time, the window's timer
//! keeps them current, and the footer dialog lists the date formats with
//! them. The "now" is a fixed value the test sets (`ClockDriver::fake`).

use super::*;
use crate::slides_clock::{self, Now};
use aster_slides::footers::{DateOption, FooterOptions, FooterScope};
use aster_surface::slide_view::NewShape;

fn at(date: (i32, u32, u32), time: (u32, u32, u32)) -> Now {
    Now { date, time }
}

fn set_now(app: &App, now: Now) {
    app.shell.borrow_mut().clock.fake = Some(now);
}

fn tick(app: &App) {
    let mut shell = app.shell.borrow_mut();
    slides_clock::tick(&app.ui, &mut shell);
}

fn form(ui: &AppWindow) -> DeckForm<'_> {
    ui.global::<DeckForm>()
}

/// A new presentation tab made after the clock was set.
fn new_deck(app: &App) {
    let mut shell = app.shell.borrow_mut();
    shell.open_untitled(DocKind::Slides);
    after_tab_change(&app.ui, &mut shell);
}

/// Give every slide the date of format `kind` in its footer.
fn date_footer(app: &App, kind: u8) {
    with_slides(app, |tab| {
        let options = FooterOptions {
            date: DateOption::Auto(kind),
            ..Default::default()
        };
        assert!(tab.view.set_footers(&options, FooterScope::All).slides > 0);
    });
}

/// The cached text of the date of the first slide.
fn date_text(app: &App) -> Option<String> {
    with_slides(app, |tab| {
        tab.view.presentation().slides[0]
            .shapes
            .iter()
            .find(|s| s.placeholder.as_ref().is_some_and(|p| p.kind == "dt"))
            .and_then(|s| s.text.as_ref())
            .map(|t| t.plain_text())
    })
}

/// An edit that writes the slide again (and so refreshes what its date
/// fields cache).
fn touch_slide(app: &App) {
    with_slides(app, |tab| assert!(tab.view.insert_shape(NewShape::Rect)));
}

#[test]
fn a_new_presentation_tab_gets_the_local_date_and_time() {
    let app = app();
    set_now(&app, at((2026, 12, 4), (9, 5, 7)));
    new_deck(&app);
    date_footer(&app, 10);
    touch_slide(&app);
    // H:mm of the clock the shell gave, not of the machine's.
    assert_eq!(date_text(&app).as_deref(), Some("9:05"));
}

#[test]
fn the_timer_tick_moves_the_time_and_the_day_of_every_presentation() {
    let app = app();
    set_now(&app, at((2026, 12, 4), (9, 5, 7)));
    new_deck(&app);
    date_footer(&app, 10);
    touch_slide(&app);
    assert_eq!(date_text(&app).as_deref(), Some("9:05"));
    // A while later: the same text until the tick says so.
    set_now(&app, at((2026, 12, 4), (10, 30, 0)));
    touch_slide(&app);
    assert_eq!(date_text(&app).as_deref(), Some("9:05"));
    tick(&app);
    touch_slide(&app);
    assert_eq!(date_text(&app).as_deref(), Some("10:30"));
    // The day changes too: the numeric date follows.
    date_footer(&app, 1);
    set_now(&app, at((2027, 1, 2), (0, 1, 0)));
    tick(&app);
    touch_slide(&app);
    assert_eq!(date_text(&app).as_deref(), Some("1/2/2027"));
}

#[test]
fn the_tick_does_nothing_without_a_presentation_and_never_makes_a_change() {
    let app = app();
    // A workbook only: nothing to tell.
    tick(&app);
    new_deck(&app);
    let modified = with_slides(&app, |tab| tab.view.is_modified());
    let can_undo = app.ui.get_can_undo();
    set_now(&app, at((2030, 6, 1), (23, 59, 59)));
    tick(&app);
    assert_eq!(with_slides(&app, |tab| tab.view.is_modified()), modified);
    assert_eq!(app.ui.get_can_undo(), can_undo);
}

#[test]
fn the_footer_dialog_lists_every_format_with_the_local_date_and_time() {
    let app = app();
    set_now(&app, at((2026, 12, 4), (15, 5, 7)));
    new_deck(&app);
    app.ui.invoke_slide_command(302);
    assert_eq!(form(&app.ui).get_open(), 3);
    let rows: Vec<String> = form(&app.ui)
        .get_ft_formats()
        .iter()
        .map(|row| row.to_string())
        .collect();
    assert_eq!(rows.len(), 13);
    assert_eq!(rows[0], "12/4/2026");
    assert_eq!(rows[1], "Friday, December 04, 2026");
    assert_eq!(rows[7], "12/4/2026 3:05 PM");
    assert_eq!(rows[8], "12/4/2026 3:05:07 PM");
    assert_eq!(rows[9], "15:05");
    assert_eq!(rows[10], "15:05:07");
    assert_eq!(rows[11], "3:05 PM");
    assert_eq!(rows[12], "3:05:07 PM");
    form(&app.ui).invoke_cancel();
}
