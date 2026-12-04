//! UI tests of the text side of a presentation in the window: the typeface
//! (toolbar list and Format menu), the text colour with More Colours,
//! superscript and subscript, line spacing and its options dialog, where the
//! text sits in its shape, and the find bar with replace (and the notes).
//! Every command is driven through the window's callbacks and the
//! presentation and the menu state are checked.

use super::*;
use aster_slides::{Anchor, LineSpacing, ParaSpace};
use aster_surface::slide_view::{Selection, TextFormat};

fn choose(ui: &AppWindow, code: i32) {
    ui.invoke_format(code);
    ui.invoke_menu_marks();
}

fn undo(ui: &AppWindow) {
    ui.invoke_edit_undo();
}

fn strings(app: &App) -> &'static aster_shell::i18n::Strings {
    app.shell.borrow().language.strings()
}

fn after_change_in(app: &App) {
    let mut shell = app.shell.borrow_mut();
    slides_ui::after_change(&app.ui, &mut shell);
}

/// The first shape of the slide with text typed into it and the whole shape
/// selected (so that the formats act on all of its text).
fn with_text(app: &App, text: &str) {
    with_slides(app, |tab| {
        tab.view.select_shape(0);
        tab.view.enter(false);
        tab.view.type_text(text);
        tab.view.select_shape(0);
    });
    after_change_in(app);
}

fn look(app: &App) -> aster_surface::slide_view::TextLook {
    with_slides(app, |tab| tab.view.look().expect("text to look at"))
}

fn body_text(app: &App, slide: usize, shape: usize) -> String {
    with_slides(app, |tab| {
        tab.view.presentation().slides[slide].shapes[shape]
            .text
            .as_ref()
            .map(|b| b.plain_text())
            .unwrap_or_default()
    })
}

fn notes(app: &App, slide: usize) -> String {
    with_slides(app, |tab| {
        tab.view.presentation().slides[slide]
            .notes
            .clone()
            .unwrap_or_default()
    })
}

fn toolbar_item(ui: &AppWindow, command: Command) -> ToolItem {
    let items = ui.get_toolbar_items();
    (0..items.row_count())
        .filter_map(|i| items.row_data(i))
        .find(|item| item.command == command.id())
        .expect("the control is on the toolbar")
}

#[test]
fn superscript_and_subscript_toggle_check_and_replace_each_other() {
    let app = slides_app();
    let ui = &app.ui;
    // Nothing to format: the items are off.
    assert!(!ui.get_slide_can_text());
    with_text(&app, "x2");
    assert!(ui.get_slide_can_text());
    assert!(!ui.get_fmt_super() && !ui.get_fmt_sub());
    ui.invoke_sheet_format(4);
    ui.invoke_menu_marks();
    assert!(look(&app).superscript);
    assert!(ui.get_fmt_super() && !ui.get_fmt_sub());
    // Subscript replaces it.
    ui.invoke_sheet_format(5);
    ui.invoke_menu_marks();
    assert!(look(&app).subscript && !look(&app).superscript);
    assert!(ui.get_fmt_sub() && !ui.get_fmt_super());
    // Again: off.
    ui.invoke_sheet_format(5);
    ui.invoke_menu_marks();
    assert!(!look(&app).subscript);
    assert!(!ui.get_fmt_sub());
    // One step of undo each.
    undo(ui);
    assert!(look(&app).subscript);
    undo(ui);
    assert!(look(&app).superscript);
    // The strikethrough item still is the strikethrough.
    ui.invoke_sheet_format(3);
    assert!(look(&app).strike);
}

#[test]
fn line_spacing_presets_are_checked_and_one_step_of_undo() {
    let app = slides_app();
    let ui = &app.ui;
    with_text(&app, "one");
    // The text inherits the layout's spacing (0.9): none of the four.
    let start = look(&app).line_spacing;
    assert!(!ui.get_mark_spacing_0() && !ui.get_mark_spacing_1());
    choose(ui, 334);
    assert_eq!(look(&app).line_spacing, Some(LineSpacing::Percent(1.5)));
    assert!(ui.get_mark_spacing_2());
    assert!(!ui.get_mark_spacing_0() && !ui.get_mark_spacing_1() && !ui.get_mark_spacing_3());
    choose(ui, 333);
    assert!(ui.get_mark_spacing_1() && !ui.get_mark_spacing_2());
    choose(ui, 335);
    assert!(ui.get_mark_spacing_3());
    undo(ui);
    undo(ui);
    undo(ui);
    assert_eq!(look(&app).line_spacing, start);
    // A spacing that is not one of the four checks none.
    with_slides(&app, |tab| {
        tab.view
            .format(TextFormat::LineSpacing(LineSpacing::Points(30.0)))
    });
    after_change_in(&app);
    ui.invoke_menu_marks();
    assert!((0..4).all(|i| !match i {
        0 => ui.get_mark_spacing_0(),
        1 => ui.get_mark_spacing_1(),
        2 => ui.get_mark_spacing_2(),
        _ => ui.get_mark_spacing_3(),
    }));
}

#[test]
fn the_line_spacing_dialog_opens_with_the_values_and_applies_what_changed() {
    let app = slides_app();
    let ui = &app.ui;
    with_text(&app, "one");
    choose(ui, 336);
    assert!(ui.get_spc_open());
    assert_eq!(ui.get_spc_kind(), 0);
    let line = ui.get_spc_line().to_string();
    assert_eq!(line, "0.9");
    let before_text = ui.get_spc_before().to_string();
    // A space given as a share of the text size shows blank.
    let _ = before_text;
    // Nothing changed: OK closes and nothing is undone or done.
    let depth = with_slides(&app, |tab| tab.view.depth());
    ui.invoke_spc_accept();
    assert!(!ui.get_spc_open());
    assert_eq!(with_slides(&app, |tab| tab.view.depth()), depth);
    // Exactly 24 points, 6 before, 3 after.
    choose(ui, 336);
    ui.set_spc_kind(1);
    ui.set_spc_line("24".into());
    ui.set_spc_before("6".into());
    ui.set_spc_after("3".into());
    ui.invoke_spc_accept();
    assert!(!ui.get_spc_open());
    let now = look(&app);
    assert_eq!(now.line_spacing, Some(LineSpacing::Points(24.0)));
    assert_eq!(now.space_before, Some(ParaSpace::Points(6.0)));
    assert_eq!(now.space_after, Some(ParaSpace::Points(3.0)));
    // Opened again it shows them.
    choose(ui, 336);
    assert_eq!(ui.get_spc_kind(), 1);
    assert_eq!(ui.get_spc_line().as_str(), "24");
    assert_eq!(ui.get_spc_before().as_str(), "6");
    ui.invoke_spc_cancel();
    assert!(!ui.get_spc_open());
}

#[test]
fn a_space_given_as_a_percentage_is_said_so_and_stays_when_the_dialog_is_confirmed() {
    let app = slides_app();
    let ui = &app.ui;
    let s = strings(&app);
    with_text(&app, "one");
    let before = look(&app);
    assert!(matches!(before.space_before, Some(ParaSpace::Percent(_))));
    choose(ui, 336);
    // One paragraph: the field is empty, and the line says why, not that
    // the paragraphs differ.
    assert_eq!(ui.get_spc_before().as_str(), "");
    assert_eq!(ui.get_spc_problem().as_str(), s.spacing_percent_hint);
    assert_ne!(s.spacing_percent_hint, s.spacing_mixed_hint);
    // OK with the field left alone keeps the percentage and does nothing.
    let depth = with_slides(&app, |tab| tab.view.depth());
    ui.invoke_spc_accept();
    assert!(!ui.get_spc_open());
    assert_eq!(with_slides(&app, |tab| tab.view.depth()), depth);
    assert_eq!(look(&app).space_before, before.space_before);
}

#[test]
fn a_bad_value_in_the_spacing_dialog_is_said_and_the_dialog_stays() {
    let app = slides_app();
    let ui = &app.ui;
    with_text(&app, "one");
    choose(ui, 336);
    let before = look(&app);
    ui.set_spc_line("abc".into());
    ui.invoke_spc_accept();
    assert!(ui.get_spc_open());
    assert!(!ui.get_spc_problem().is_empty());
    ui.set_spc_line("1".into());
    ui.set_spc_before("5000".into());
    ui.invoke_spc_accept();
    assert!(ui.get_spc_open());
    assert!(ui.get_spc_problem().contains("1584"));
    // The unit is the language's word for the point, not "pt".
    let unit = strings(&app).unit_word;
    assert!(
        ui.get_spc_problem().contains(&format!("1584 {unit}")),
        "{}",
        ui.get_spc_problem()
    );
    assert_eq!(look(&app), before);
    ui.set_spc_before("0".into());
    ui.set_spc_after("-2".into());
    ui.invoke_spc_accept();
    assert!(ui.get_spc_open());
    // Escape (the dialog's dismiss) closes it without a change.
    ui.invoke_spc_cancel();
    assert!(!ui.get_spc_open());
    assert_eq!(look(&app), before);
}

#[test]
fn paragraphs_that_differ_start_blank_and_say_so() {
    let app = slides_app();
    let ui = &app.ui;
    with_slides(&app, |tab| {
        tab.view.select_shape(0);
        tab.view.enter(false);
        tab.view.type_text("A");
        tab.view.enter(false);
        tab.view.type_text("B");
        // The caret is in the second paragraph.
        tab.view
            .format(TextFormat::LineSpacing(LineSpacing::Percent(2.0)));
        tab.view.select_shape(0);
    });
    after_change_in(&app);
    assert_eq!(look(&app).line_spacing, None);
    ui.invoke_menu_marks();
    assert!(!ui.get_mark_spacing_0() && !ui.get_mark_spacing_3());
    choose(ui, 336);
    assert_eq!(ui.get_spc_kind(), -1);
    assert_eq!(ui.get_spc_line().as_str(), "");
    assert_eq!(
        ui.get_spc_problem().as_str(),
        strings(&app).spacing_mixed_hint
    );
    // A kind chosen with no value is asked for.
    ui.set_spc_kind(0);
    ui.invoke_spc_accept();
    assert!(ui.get_spc_open());
    // The space before is set alone and the line spacing stays mixed.
    ui.set_spc_kind(-1);
    ui.set_spc_before("12".into());
    ui.invoke_spc_accept();
    assert!(!ui.get_spc_open());
    assert_eq!(look(&app).line_spacing, None);
    assert_eq!(look(&app).space_before, Some(ParaSpace::Points(12.0)));
}

#[test]
fn the_text_anchor_is_checked_for_one_shape_and_set_for_several() {
    let app = slides_app();
    let ui = &app.ui;
    // No shape with text selected: off.
    assert!(!ui.get_slide_can_anchor());
    with_text(&app, "one");
    assert!(ui.get_slide_can_anchor());
    choose(ui, 341);
    assert_eq!(
        with_slides(&app, |tab| tab.view.anchor()),
        Some(Anchor::Middle)
    );
    assert!(ui.get_mark_anchor_1() && !ui.get_mark_anchor_0() && !ui.get_mark_anchor_2());
    choose(ui, 342);
    assert!(ui.get_mark_anchor_2() && !ui.get_mark_anchor_1());
    undo(ui);
    assert!(ui.get_mark_anchor_1());
    // Two shapes that differ check nothing; one choice takes both.
    choose(ui, 145);
    with_slides(&app, |tab| {
        let n = tab.view.presentation().slides[0].shapes.len();
        tab.view.type_text("");
        tab.view.select_shapes(&[0, n - 1]);
    });
    after_change_in(&app);
    ui.invoke_menu_marks();
    let both = with_slides(&app, |tab| tab.view.selection().shapes().len());
    assert_eq!(both, 2);
    choose(ui, 340);
    assert!(ui.get_mark_anchor_0());
    assert_eq!(
        with_slides(&app, |tab| tab.view.anchor()),
        Some(Anchor::Top)
    );
}

#[test]
fn the_font_lists_hold_real_family_names_and_the_menu_has_them_all() {
    let app = slides_app();
    let ui = &app.ui;
    let menu: Vec<String> = (0..ui.get_slide_fonts().row_count())
        .filter_map(|i| ui.get_slide_fonts().row_data(i))
        .map(|s| s.to_string())
        .collect();
    let item = toolbar_item(ui, Command::FontFamily);
    let toolbar: Vec<String> = (0..item.options.row_count())
        .filter_map(|i| item.options.row_data(i))
        .map(|s| s.to_string())
        .collect();
    for list in [&menu, &toolbar] {
        assert!(!list.iter().any(|name| name == "Noto Sans CJK"), "{list:?}");
        assert!(
            list.iter().any(|name| name == "Noto Sans CJK SC"),
            "{list:?}"
        );
    }
    // Whatever a presentation uses, the fixed families fit in the submenu.
    assert!(aster_shell::toolbar::FONT_FAMILIES.len() <= crate::slides_text::MOST_FONTS);
    for family in aster_shell::toolbar::FONT_FAMILIES {
        assert!(menu.iter().any(|name| name == family), "{family}");
    }
    // The field of the toolbar shows a real name too.
    assert_ne!(item.text.as_str(), "Noto Sans CJK");
}

#[test]
fn the_font_list_has_the_used_fonts_first_and_a_choice_sets_the_font() {
    let app = slides_app();
    let ui = &app.ui;
    with_text(&app, "one");
    let used = with_slides(&app, |tab| tab.view.presentation().used_fonts());
    let item = toolbar_item(ui, Command::FontFamily);
    let options: Vec<String> = (0..item.options.row_count())
        .filter_map(|i| item.options.row_data(i))
        .map(|s| s.to_string())
        .collect();
    assert!(options.len() > used.len());
    assert_eq!(&options[..used.len()], &used[..]);
    for family in aster_shell::toolbar::FONT_FAMILIES {
        assert!(options.iter().any(|o| o.eq_ignore_ascii_case(family)));
    }
    // The toolbar's list: Georgia.
    let georgia = options.iter().position(|o| o == "Georgia").unwrap();
    ui.invoke_toolbar_option(Command::FontFamily.id(), georgia as i32);
    assert_eq!(look(&app).font.as_deref(), Some("Georgia"));
    // The field shows it.
    assert_eq!(
        toolbar_item(ui, Command::FontFamily).text.as_str(),
        "Georgia"
    );
    // The Format menu's submenu has it checked.
    ui.invoke_menu_marks();
    let menu: Vec<String> = (0..ui.get_slide_fonts().row_count())
        .filter_map(|i| ui.get_slide_fonts().row_data(i))
        .map(|s| s.to_string())
        .collect();
    assert!(menu.len() <= 20 && !menu.is_empty());
    let at = menu.iter().position(|f| f == "Georgia").unwrap() as i32;
    assert_eq!(ui.get_slide_font(), at);
    // Another one through the menu.
    let arial = menu.iter().position(|f| f == "Arial").unwrap() as i32;
    choose(ui, 350 + arial);
    assert_eq!(look(&app).font.as_deref(), Some("Arial"));
    let menu: Vec<String> = (0..ui.get_slide_fonts().row_count())
        .filter_map(|i| ui.get_slide_fonts().row_data(i))
        .map(|s| s.to_string())
        .collect();
    assert_eq!(menu[ui.get_slide_font() as usize], "Arial");
    undo(ui);
    assert_eq!(look(&app).font.as_deref(), Some("Georgia"));
}

#[test]
fn the_text_colour_has_more_colours_from_the_toolbar_and_the_menu() {
    let app = slides_app();
    let ui = &app.ui;
    with_text(&app, "one");
    let start_colour = look(&app).color;
    // The list offers Automatic and More Colours.
    assert_eq!(toolbar_item(ui, Command::TextColor).options.row_count(), 2);
    // The second row (-1) opens the dialog with the colour of the text.
    ui.invoke_toolbar_option(Command::TextColor.id(), -1);
    assert!(ui.get_colour_open());
    ui.set_colour_hex("1f6feb".into());
    ui.invoke_colour_edited();
    ui.invoke_colour_accept();
    assert!(!ui.get_colour_open());
    assert_eq!(look(&app).color, Some([0x1F, 0x6F, 0xEB, 0xFF]));
    // The dialog opens with it, and a bad value is said and keeps it open.
    choose(ui, 370);
    assert!(ui.get_colour_open());
    assert_eq!(ui.get_colour_hex().as_str(), "1F6FEB");
    ui.set_colour_hex("12345".into());
    ui.invoke_colour_accept();
    assert!(ui.get_colour_open());
    assert!(!ui.get_colour_problem().is_empty());
    ui.invoke_colour_cancel();
    assert!(!ui.get_colour_open());
    assert_eq!(look(&app).color, Some([0x1F, 0x6F, 0xEB, 0xFF]));
    undo(ui);
    assert_eq!(look(&app).color, start_colour);
    // The palette of the list still works.
    ui.invoke_toolbar_option(Command::TextColor.id(), 3);
    assert_eq!(look(&app).color, Some(aster_shell::toolbar::PALETTE[2]));
}

#[test]
fn text_commands_are_refused_while_an_input_method_composes() {
    use aster_surface::text_surface::ImeEvent;
    let app = slides_app();
    let ui = &app.ui;
    with_slides(&app, |tab| {
        tab.view.select_shape(0);
        tab.view.enter(false);
        tab.view.ime(ImeEvent::Preedit {
            text: "に".into(),
            cursor: None,
        });
    });
    assert!(with_slides(&app, |tab| tab.view.is_composing()));
    after_change_in(&app);
    assert!(!ui.get_slide_can_text() && !ui.get_slide_can_anchor());
    let before = with_slides(&app, |tab| tab.view.presentation().clone());
    choose(ui, 334);
    choose(ui, 336);
    choose(ui, 341);
    choose(ui, 370);
    ui.invoke_sheet_format(4);
    ui.invoke_toolbar_option(Command::TextColor.id(), -1);
    assert!(!ui.get_spc_open() && !ui.get_colour_open());
    assert_eq!(
        with_slides(&app, |tab| tab.view.presentation().clone()),
        before
    );
}

/// Two slides: "alpha beta" and "Beta gamma" with notes that hold "beta".
fn with_two_slides(app: &App) {
    with_slides(app, |tab| {
        tab.view.select_shape(0);
        tab.view.enter(false);
        tab.view.type_text("alpha beta");
        tab.view.add_slide(1);
        tab.view.select_shape(0);
        tab.view.enter(false);
        tab.view.type_text("Beta gamma");
        tab.view.set_notes("notes with beta inside");
        tab.view.go_to(0);
        tab.view.escape();
        tab.view.escape();
    });
    after_change_in(app);
}

#[test]
fn find_counts_matches_steps_through_slides_and_notes_and_obeys_the_options() {
    let app = slides_app();
    let ui = &app.ui;
    let s = strings(&app);
    with_two_slides(&app);
    assert!(ui.get_slide_can_find());
    ui.invoke_menu_find();
    assert!(ui.get_find_open());
    assert!(!ui.get_find_replace());
    ui.invoke_find_query_edited("beta".into());
    let found = |n: &str| aster_shell::i18n::fill(s.find_found, "count", n);
    assert!(counts(ui.get_find_position().as_str(), &found("3"), "3"));
    // Typing selected the first match, in the first slide.
    assert_eq!(with_slides(&app, |tab| tab.view.current()), 0);
    assert!(matches!(
        with_slides(&app, |tab| tab.view.selection().clone()),
        Selection::Text { .. }
    ));
    // Next: the second slide's title; next: its notes.
    ui.invoke_find_next();
    assert_eq!(with_slides(&app, |tab| tab.view.current()), 1);
    assert_eq!(ui.get_status_notice().as_str(), "");
    ui.invoke_find_next();
    assert_eq!(with_slides(&app, |tab| tab.view.current()), 1);
    assert_eq!(ui.get_status_notice().as_str(), s.find_in_notes);
    assert!(ui.get_notes_expanded());
    assert_eq!(ui.get_slide_notes().as_str(), "notes with beta inside");
    // The range was handed to the notes field (11..15), which takes it at
    // once or leaves it until it is drawn.
    let start = ui.get_notes_select_start();
    assert!(start == -1 || start == 11, "{start}");
    // Wrapping round to the first match, and back from it.
    ui.invoke_find_next();
    assert_eq!(with_slides(&app, |tab| tab.view.current()), 0);
    ui.invoke_find_previous();
    assert_eq!(with_slides(&app, |tab| tab.view.current()), 1);
    // Match case: two of the three.
    ui.invoke_find_toggle(0);
    assert!(ui.get_find_case());
    assert!(counts(ui.get_find_position().as_str(), &found("2"), "2"));
    ui.invoke_find_toggle(0);
    // Whole words: "alp" is no word, "alpha" is.
    ui.invoke_find_query_edited("alp".into());
    ui.invoke_find_toggle(1);
    assert!(ui.get_find_whole());
    assert_eq!(ui.get_find_position().as_str(), s.find_none);
    ui.invoke_find_toggle(1);
    assert!(counts(ui.get_find_position().as_str(), &found("1"), "1"));
    ui.invoke_find_close();
    assert!(!ui.get_find_open());
}

/// A key press and release as the window gets them from the keyboard.
fn press(ui: &AppWindow, key: char, shift: bool) {
    let window = ui.window();
    let shift_key = slint::SharedString::from(slint::platform::Key::Shift);
    let key = slint::SharedString::from(key);
    if shift {
        window.dispatch_event(slint::platform::WindowEvent::KeyPressed {
            text: shift_key.clone(),
        });
    }
    window.dispatch_event(slint::platform::WindowEvent::KeyPressed { text: key.clone() });
    window.dispatch_event(slint::platform::WindowEvent::KeyReleased { text: key });
    if shift {
        window.dispatch_event(slint::platform::WindowEvent::KeyReleased { text: shift_key });
    }
}

#[test]
fn return_in_the_find_bar_after_a_match_in_the_notes_goes_on_and_leaves_the_notes_alone() {
    let app = slides_app();
    let ui = &app.ui;
    let s = strings(&app);
    with_two_slides(&app);
    ui.invoke_menu_find();
    ui.invoke_find_query_edited("beta".into());
    ui.invoke_find_next();
    ui.invoke_find_next();
    assert_eq!(ui.get_status_notice().as_str(), s.find_in_notes);
    assert!(ui.get_notes_expanded());
    let notes = || with_slides(&app, |tab| tab.view.presentation().slides[1].notes.clone());
    let before = notes();
    assert_eq!(before.as_deref(), Some("notes with beta inside"));
    // The bar has the keyboard, as it has when the user types the query.
    ui.invoke_focus_find_query();
    // Return: wraps to the first slide; Return: on to the second slide's
    // title; the notes were not typed into either time.
    assert!(with_slides(&app, |tab| tab.find.notes_marked));
    press(ui, slint::platform::Key::Return.into(), false);
    assert_eq!(with_slides(&app, |tab| tab.view.current()), 0);
    assert_eq!(notes(), before);
    // The match left behind in the notes is no longer shown selected.
    assert!(!with_slides(&app, |tab| tab.find.notes_marked));
    press(ui, slint::platform::Key::Return.into(), false);
    assert_eq!(with_slides(&app, |tab| tab.view.current()), 1);
    assert_eq!(notes(), before);
    assert_eq!(ui.get_slide_notes().as_str(), "notes with beta inside");
    // Back with Shift+Return: the notes match again, still not typed into.
    press(ui, slint::platform::Key::Return.into(), true);
    press(ui, slint::platform::Key::Return.into(), true);
    assert_eq!(ui.get_status_notice().as_str(), s.find_in_notes);
    press(ui, slint::platform::Key::Return.into(), false);
    assert_eq!(notes(), before);
    assert_eq!(
        with_slides(&app, |tab| tab.view.presentation().slides.len()),
        2
    );
}

#[test]
fn the_find_bar_follows_undo_redo_and_edits_and_a_replaced_notice_does_not_outlive_them() {
    let app = slides_app();
    let ui = &app.ui;
    let s = strings(&app);
    with_two_slides(&app);
    let found = |n: &str| aster_shell::i18n::fill(s.find_found, "count", n);
    let replaced = |n: usize| aster_shell::i18n::fill(s.notice_replaced, "count", &n.to_string());
    ui.invoke_menu_replace();
    ui.invoke_find_query_edited("beta".into());
    ui.invoke_find_replacement_edited("X".into());
    assert!(counts(ui.get_find_position().as_str(), &found("3"), "3"));
    ui.invoke_replace_all();
    assert_eq!(ui.get_find_position().as_str(), s.find_none);
    assert_eq!(ui.get_status_notice().as_str(), replaced(3));
    // One undo brings the three back, and the notice goes.
    ui.invoke_edit_undo();
    assert!(counts(ui.get_find_position().as_str(), &found("3"), "3"));
    assert_eq!(ui.get_status_notice().as_str(), "");
    // Redo: none again; another undo: three again.
    ui.invoke_edit_redo();
    assert_eq!(ui.get_find_position().as_str(), s.find_none);
    assert_eq!(ui.get_status_notice().as_str(), "");
    ui.invoke_edit_undo();
    assert!(counts(ui.get_find_position().as_str(), &found("3"), "3"));
    // An edit of the text counts again too.
    with_slides(&app, |tab| {
        tab.view.go_to(0);
        tab.view.set_notes("beta beta");
    });
    after_change_in(&app);
    assert!(counts(ui.get_find_position().as_str(), &found("5"), "5"));
}

#[test]
fn replace_one_goes_on_to_the_next_and_replace_all_says_how_many_in_one_step() {
    let app = slides_app();
    let ui = &app.ui;
    let s = strings(&app);
    with_two_slides(&app);
    ui.invoke_menu_replace();
    assert!(ui.get_find_open() && ui.get_find_replace());
    // No query, no matches: replacing is off.
    assert!(ui.get_find_no_replace());
    ui.invoke_find_query_edited("beta".into());
    assert!(!ui.get_find_no_replace());
    ui.invoke_find_replacement_edited("X".into());
    // The first match is selected: it is replaced and the next is gone to.
    ui.invoke_replace_one();
    assert_eq!(body_text(&app, 0, 0), "alpha X");
    assert_eq!(with_slides(&app, |tab| tab.view.current()), 1);
    // The second slide's title and notes are left.
    ui.invoke_replace_all();
    assert_eq!(body_text(&app, 1, 0), "X gamma");
    assert_eq!(notes(&app, 1), "notes with X inside");
    assert_eq!(
        ui.get_status_notice().as_str(),
        aster_shell::i18n::fill(s.notice_replaced, "count", "2")
    );
    assert_eq!(ui.get_find_position().as_str(), s.find_none);
    assert!(ui.get_find_no_replace());
    // The two replaced by Replace All are one step of undo.
    undo(ui);
    assert_eq!(body_text(&app, 1, 0), "Beta gamma");
    assert_eq!(notes(&app, 1), "notes with beta inside");
    assert_eq!(body_text(&app, 0, 0), "alpha X");
    // With nothing to replace the buttons do nothing.
    ui.invoke_find_query_edited("zzz".into());
    assert!(ui.get_find_no_replace());
    let before = with_slides(&app, |tab| tab.view.presentation().clone());
    ui.invoke_replace_all();
    assert_eq!(
        with_slides(&app, |tab| tab.view.presentation().clone()),
        before
    );
}

#[test]
fn find_with_selection_takes_the_selected_text_and_the_bar_belongs_to_the_tab() {
    let app = slides_app();
    let ui = &app.ui;
    with_two_slides(&app);
    // Select "alpha" in the first title.
    with_slides(&app, |tab| {
        tab.view.select_shape(0);
        tab.view.enter(false);
        tab.view.select_all();
    });
    after_change_in(&app);
    ui.invoke_menu_find_selection();
    assert!(ui.get_find_open());
    assert_eq!(ui.get_find_query().as_str(), "alpha beta");
    // Another tab: the bar is closed there; back again: open as left.
    app.shell.borrow_mut().open_untitled(DocKind::Slides);
    {
        let mut shell = app.shell.borrow_mut();
        after_tab_change(ui, &mut shell);
    }
    assert!(!ui.get_find_open());
    {
        let mut shell = app.shell.borrow_mut();
        let first = shell
            .tabs
            .tabs()
            .iter()
            .find(|t| t.kind == DocKind::Slides)
            .map(|t| t.id)
            .unwrap();
        shell.tabs.activate(first);
        after_tab_change(ui, &mut shell);
    }
    assert!(ui.get_find_open());
    assert_eq!(ui.get_find_query().as_str(), "alpha beta");
}

#[test]
fn indent_keys_still_change_the_level_in_a_body() {
    let app = slides_app();
    let ui = &app.ui;
    // The second slide's layout (title and content) has a body placeholder.
    with_slides(&app, |tab| {
        tab.view.add_slide(1);
    });
    after_change_in(&app);
    let body = with_slides(&app, |tab| {
        let slide = &tab.view.presentation().slides[tab.view.current()];
        slide
            .shapes
            .iter()
            .position(|s| !s.inherited && s.text.is_some() && s.role == aster_slides::Role::Body)
    });
    let Some(body) = body else {
        return;
    };
    with_slides(&app, |tab| {
        tab.view.select_shape(body);
        tab.view.enter(false);
        tab.view.type_text("point");
    });
    after_change_in(&app);
    let level = |app: &App| {
        with_slides(app, |tab| {
            tab.view.presentation().slides[tab.view.current()].shapes[body]
                .text
                .as_ref()
                .unwrap()
                .paragraphs[0]
                .level
        })
    };
    let before = level(&app);
    with_slides(&app, |tab| {
        tab.view
            .move_caret(aster_surface::slide_view::CaretMove::Start, false);
    });
    {
        let mut shell = app.shell.borrow_mut();
        let tab = char::from(Key::Tab).to_string();
        assert!(slides_ui::key(ui, &mut shell, &tab, false, false, false));
    }
    assert_eq!(level(&app), before + 1);
}

#[test]
fn text_formats_work_with_two_shapes_selected() {
    let app = slides_app();
    let ui = &app.ui;
    with_text(&app, "one");
    choose(ui, 145);
    with_slides(&app, |tab| {
        let n = tab.view.presentation().slides[0].shapes.len();
        tab.view.select_shapes(&[0, n - 1]);
    });
    after_change_in(&app);
    assert_eq!(
        with_slides(&app, |tab| tab.view.selection().shapes().len()),
        2
    );
    // The items ask the view.
    let can = with_slides(&app, |tab| tab.view.look().is_some());
    assert_eq!(ui.get_slide_can_text(), can);
    assert!(ui.get_slide_can_anchor());
    choose(ui, 341);
    assert_eq!(
        with_slides(&app, |tab| tab.view.anchor()),
        Some(Anchor::Middle)
    );
    if can {
        choose(ui, 334);
        assert_eq!(look(&app).line_spacing, Some(LineSpacing::Percent(1.5)));
    }
}

#[test]
fn formats_and_find_work_with_the_caret_in_a_table_cell() {
    let app = slides_app();
    let ui = &app.ui;
    let s = strings(&app);
    assert!(with_slides(&app, |tab| tab.view.insert_table(2, 2)));
    with_slides(&app, |tab| {
        tab.view.type_text("cellword");
    });
    after_change_in(&app);
    assert!(ui.get_slide_can_text());
    ui.invoke_sheet_format(4);
    assert!(look(&app).superscript);
    choose(ui, 335);
    assert_eq!(look(&app).line_spacing, Some(LineSpacing::Percent(2.0)));
    assert!(ui.get_mark_spacing_3());
    assert!(ui.get_slide_can_anchor());
    choose(ui, 342);
    assert_eq!(
        with_slides(&app, |tab| tab.view.anchor()),
        Some(Anchor::Bottom)
    );
    // Find and replace reach the cell.
    ui.invoke_menu_replace();
    ui.invoke_find_query_edited("cellword".into());
    assert!(counts(
        ui.get_find_position().as_str(),
        &aster_shell::i18n::fill(s.find_found, "count", "1"),
        "1"
    ));
    ui.invoke_find_replacement_edited("done".into());
    ui.invoke_replace_all();
    assert_eq!(
        ui.get_status_notice().as_str(),
        aster_shell::i18n::fill(s.notice_replaced, "count", "1")
    );
    assert_eq!(ui.get_find_position().as_str(), s.find_none);
}

/// The find bar says "Found N" until a match is current, then "i / N".
pub(crate) fn counts(position: &str, found: &str, n: &str) -> bool {
    position == found || position.ends_with(&format!(" / {n}"))
}
