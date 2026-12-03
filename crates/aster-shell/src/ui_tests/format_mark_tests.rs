//! UI tests of the check marks of the Format menu's character, list and
//! heading items and of the File menu's line endings. Only an item with
//! `checkable: true` shows a mark in the native macOS menu, and such an item
//! is bound to a `fmt-…` property that Rust writes.

use super::*;

/// A menu item chosen: Slint flips its mark (done by hand here), the command
/// runs, and the marks are made right as the item's `activated` does.
fn choose(ui: &AppWindow, flip: impl Fn(&AppWindow), command: impl Fn(&AppWindow)) {
    flip(ui);
    command(ui);
    ui.invoke_menu_marks();
}

fn select_all(ui: &AppWindow) {
    command(ui, "a");
}

#[test]
fn the_format_items_of_a_markdown_tab_show_their_marks() {
    let app = app_opening(DocKind::Markdown);
    let ui = &app.ui;
    type_text(ui, "AB");
    select_all(ui);
    ui.invoke_menu_marks();
    assert!(!ui.get_fmt_bold());
    assert!(ui.get_fmt_heading_0());
    // Bold, italic, strikethrough, code: each a mark of its own.
    choose(ui, |ui| ui.set_fmt_bold(true), |ui| ui.invoke_format(0));
    assert!(ui.get_fmt_bold());
    choose(ui, |ui| ui.set_fmt_italic(true), |ui| ui.invoke_format(1));
    assert!(ui.get_fmt_italic() && ui.get_fmt_bold());
    choose(ui, |ui| ui.set_fmt_strike(true), |ui| ui.invoke_format(2));
    assert!(ui.get_fmt_strike());
    choose(ui, |ui| ui.set_fmt_code(true), |ui| ui.invoke_format(3));
    assert!(ui.get_fmt_code());
    // Markdown has no underline, no superscript and no subscript.
    assert!(!ui.get_fmt_underline() && !ui.get_fmt_super() && !ui.get_fmt_sub());
    // Lists and the quote: one block kind at a time.
    for (code, name) in [(4, "bullet"), (5, "numbered"), (6, "task"), (7, "quote")] {
        ui.invoke_format(code);
        ui.invoke_menu_marks();
        let marks = [
            ui.get_fmt_bullet(),
            ui.get_fmt_numbered(),
            ui.get_fmt_task(),
            ui.get_fmt_quote(),
        ];
        assert_eq!(marks.iter().filter(|m| **m).count(), 1, "{name} {marks:?}");
        assert!(marks[code as usize - 4], "{name} {marks:?}");
    }
    // Headings: body text is mark 0, heading n mark n.
    for level in 1..=6 {
        ui.invoke_format(20 + level);
        ui.invoke_menu_marks();
        let marks = [
            ui.get_fmt_heading_0(),
            ui.get_fmt_heading_1(),
            ui.get_fmt_heading_2(),
            ui.get_fmt_heading_3(),
            ui.get_fmt_heading_4(),
            ui.get_fmt_heading_5(),
            ui.get_fmt_heading_6(),
        ];
        assert_eq!(marks.iter().filter(|m| **m).count(), 1, "{marks:?}");
        assert!(marks[level as usize], "{marks:?}");
    }
    ui.invoke_format(20);
    ui.invoke_menu_marks();
    assert!(ui.get_fmt_heading_0() && !ui.get_fmt_heading_1());
}

#[test]
fn the_line_ending_items_show_the_documents_line_endings() {
    let app = app_opening(DocKind::Markdown);
    let ui = &app.ui;
    type_text(ui, "AB");
    ui.invoke_menu_marks();
    assert!(ui.get_fmt_lf() && !ui.get_fmt_crlf());
    choose(
        ui,
        |ui| ui.set_fmt_crlf(true),
        |ui| ui.invoke_menu_line_endings(true),
    );
    assert!(ui.get_fmt_crlf() && !ui.get_fmt_lf());
    choose(
        ui,
        |ui| ui.set_fmt_lf(true),
        |ui| ui.invoke_menu_line_endings(false),
    );
    assert!(ui.get_fmt_lf() && !ui.get_fmt_crlf());
}

#[test]
fn the_format_items_of_a_workbook_show_the_cells_marks() {
    let app = app_opening(DocKind::Sheets);
    let ui = &app.ui;
    ui.invoke_menu_marks();
    assert!(!ui.get_fmt_bold() && !ui.get_fmt_underline());
    // A workbook has no line endings to show.
    assert!(!ui.get_fmt_lf() && !ui.get_fmt_crlf());
    choose(
        ui,
        |ui| ui.set_fmt_bold(true),
        |ui| ui.invoke_sheet_format(0),
    );
    assert!(ui.get_fmt_bold());
    choose(
        ui,
        |ui| ui.set_fmt_italic(true),
        |ui| ui.invoke_sheet_format(1),
    );
    assert!(ui.get_fmt_italic());
    choose(
        ui,
        |ui| ui.set_fmt_underline(true),
        |ui| ui.invoke_sheet_format(2),
    );
    assert!(ui.get_fmt_underline());
    choose(
        ui,
        |ui| ui.set_fmt_strike(true),
        |ui| ui.invoke_sheet_format(3),
    );
    assert!(ui.get_fmt_strike());
    // Taking one off.
    choose(
        ui,
        |ui| ui.set_fmt_bold(false),
        |ui| ui.invoke_sheet_format(0),
    );
    assert!(!ui.get_fmt_bold() && ui.get_fmt_italic());
    // The Markdown-only items show nothing in a workbook.
    assert!(!ui.get_fmt_code() && !ui.get_fmt_bullet() && !ui.get_fmt_heading_0());
}

#[test]
fn the_format_items_of_a_word_tab_show_the_selections_marks() {
    let app = app();
    new_writer(&app);
    let ui = &app.ui;
    type_text(ui, "AB");
    select_all(ui);
    ui.invoke_menu_marks();
    assert!(!ui.get_fmt_bold() && !ui.get_fmt_super());
    for (code, get) in [
        (0, AppWindow::get_fmt_bold as fn(&AppWindow) -> bool),
        (1, AppWindow::get_fmt_italic),
        (2, AppWindow::get_fmt_underline),
        (3, AppWindow::get_fmt_strike),
        (4, AppWindow::get_fmt_super),
    ] {
        choose(
            ui,
            |ui| match code {
                0 => ui.set_fmt_bold(true),
                1 => ui.set_fmt_italic(true),
                2 => ui.set_fmt_underline(true),
                3 => ui.set_fmt_strike(true),
                _ => ui.set_fmt_super(true),
            },
            |ui| ui.invoke_sheet_format(code),
        );
        assert!(get(ui), "item {code}");
    }
    // Subscript replaces superscript.
    choose(
        ui,
        |ui| ui.set_fmt_sub(true),
        |ui| ui.invoke_sheet_format(5),
    );
    assert!(ui.get_fmt_sub() && !ui.get_fmt_super());
    // Nothing is chosen in the Markdown-only items.
    assert!(!ui.get_fmt_code() && !ui.get_fmt_bullet() && !ui.get_fmt_heading_0());
    assert!(!ui.get_fmt_lf() && !ui.get_fmt_crlf());
}
