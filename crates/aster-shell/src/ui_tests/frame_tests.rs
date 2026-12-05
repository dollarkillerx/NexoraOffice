//! UI tests of when the document area is drawn: with the program's real
//! behaviour (`frames::defer_in_tests`) a request to draw waits for
//! `draw_frame`, however many come before it, and a frame with nothing new
//! keeps the picture Slint already has.

use super::*;

fn needs_render(app: &App) -> bool {
    let mut shell = app.shell.borrow_mut();
    shell.active_surface().expect("a surface").needs_render()
}

fn draw(app: &App) {
    let mut shell = app.shell.borrow_mut();
    draw_frame(&app.ui, &mut shell);
}

/// Puts the tests' behaviour back when the test ends, also by a panic.
struct Deferring;

impl Deferring {
    fn on() -> Self {
        frames::defer_in_tests(true);
        Deferring
    }
}

impl Drop for Deferring {
    fn drop(&mut self) {
        frames::defer_in_tests(false);
    }
}

#[test]
fn ten_requests_draw_one_frame_with_the_newest_state() {
    let app = app();
    let _deferring = Deferring::on();
    draw(&app);
    assert!(!needs_render(&app), "the first frame is drawn");
    {
        let mut shell = app.shell.borrow_mut();
        for row in 1..=10 {
            shell
                .active_sheet()
                .expect("a sheet")
                .view
                .select(aster_sheets::CellRef::new(row, 2));
            present(&app.ui, &mut shell);
        }
    }
    assert_eq!(frames::pending(), 10, "ten requests are waiting");
    assert!(needs_render(&app), "nothing was drawn for them yet");
    draw(&app);
    assert_eq!(frames::pending(), 0);
    assert!(!needs_render(&app), "one frame shows the last selection");
}

#[test]
fn a_frame_with_nothing_new_keeps_the_picture() {
    let app = app();
    let _deferring = Deferring::on();
    draw(&app);
    let before = app.ui.get_frame();
    {
        let mut shell = app.shell.borrow_mut();
        present(&app.ui, &mut shell);
    }
    draw(&app);
    let after = app.ui.get_frame();
    assert_eq!(before.size(), after.size());
    assert!(before.size().width > 0, "a picture was handed over");
}
