//! UI tests of what batch 6 wired into the Word document's window for styles,
//! lists and numbering, tab stops, clearing formatting, and the words the
//! status bar says of tracked changes.

use super::*;
use aster_surface::doc_view::{ListKind, Move};
use aster_writer::{Path, Pos, TabAlign, TabLeader};

/// A menu item chosen: its code, and then the marks as the item does.
fn choose(ui: &AppWindow, code: i32) {
    ui.invoke_format(code);
    ui.invoke_menu_marks();
}

fn strings(app: &App) -> &'static i18n::Strings {
    app.shell.borrow().language.strings()
}

fn select(app: &App, from: Pos, to: Pos) {
    with_doc(app, |tab| tab.view.set_selection(from, to));
    writer_ui::after_move(&app.ui, &mut app.shell.borrow_mut());
}

fn move_caret(app: &App, movement: Move) {
    with_doc(app, |tab| tab.view.move_caret(movement, false));
    writer_ui::after_move(&app.ui, &mut app.shell.borrow_mut());
}

fn paragraph_start(index: usize) -> Pos {
    Pos::new(Path::body(index), 0)
}

/// A document of three paragraphs, "one", "two" and "three", the caret in the
/// last.
fn three_paragraphs(app: &App) {
    let ui = &app.ui;
    new_writer(app);
    type_text(ui, "one");
    key(ui, Key::Return);
    type_text(ui, "two");
    key(ui, Key::Return);
    type_text(ui, "three");
}

/// The entries of the toolbar's paragraph style list.
fn style_options(ui: &AppWindow) -> Vec<String> {
    let items = ui.get_toolbar_items();
    (0..items.row_count())
        .filter_map(|i| items.row_data(i))
        .find(|item| item.command == Command::ParagraphStyle.id())
        .map(|item| item.options.iter().map(|o| o.to_string()).collect())
        .unwrap_or_default()
}

fn rows(model: slint::ModelRc<slint::SharedString>) -> Vec<String> {
    model.iter().map(|row| row.to_string()).collect()
}

// --- Lists ---

#[test]
fn a_list_kind_is_set_checked_and_taken_off_again() {
    let app = app();
    let ui = &app.ui;
    three_paragraphs(&app);
    // Nothing is a list yet: no kind is marked, and "none" is greyed out.
    ui.invoke_menu_marks();
    assert_eq!(ui.get_doc_list_kind(), -1);
    assert!(!ui.get_doc_can_list_off());
    assert!(ui.get_doc_can_styles());
    // Every item of the two submenus, in the order of ListKind::ALL, sets its
    // kind, and only that kind is marked.
    for (index, kind) in ListKind::ALL.into_iter().enumerate() {
        choose(ui, 130 + index as i32);
        assert_eq!(with_doc(&app, |tab| tab.view.list_kind()), Some(kind));
        assert_eq!(ui.get_doc_list_kind(), index as i32);
        let marks = [
            ui.get_mark_list_0(),
            ui.get_mark_list_1(),
            ui.get_mark_list_2(),
            ui.get_mark_list_3(),
            ui.get_mark_list_4(),
            ui.get_mark_list_5(),
            ui.get_mark_list_6(),
            ui.get_mark_list_7(),
            ui.get_mark_list_8(),
            ui.get_mark_list_9(),
            ui.get_mark_list_10(),
            ui.get_mark_list_11(),
            ui.get_mark_list_12(),
            ui.get_mark_list_13(),
        ];
        assert_eq!(
            marks.iter().filter(|m| **m).count(),
            1,
            "{kind:?}: {marks:?}"
        );
        assert!(marks[index], "{kind:?}");
        // The toolbar's buttons are pressed as before: bullets for the
        // bulleted kinds, numbers for the others.
        let look = with_doc(&app, |tab| tab.look());
        assert_eq!(
            (look.bullets, look.numbering),
            (kind.is_bullet(), !kind.is_bullet())
        );
        assert!(ui.get_doc_can_list_off());
    }
    // The list goes off, as one step; undo brings the last kind back.
    choose(ui, 126);
    assert_eq!(with_doc(&app, |tab| tab.view.list_kind()), None);
    assert_eq!(ui.get_doc_list_kind(), -1);
    assert!(!ui.get_mark_list_13() && !ui.get_doc_can_list_off());
    ui.invoke_edit_undo();
    assert_eq!(
        with_doc(&app, |tab| tab.view.list_kind()),
        Some(ListKind::CircledNumber)
    );
    assert_eq!(ui.get_doc_list_kind(), 13);
}

#[test]
fn restart_continue_and_set_value_follow_the_numbering_state() {
    let app = app();
    let ui = &app.ui;
    three_paragraphs(&app);
    // Not a list: the three items are greyed out.
    assert!(!ui.get_doc_can_restart() && !ui.get_doc_can_continue() && !ui.get_doc_can_set_value());
    select(&app, paragraph_start(0), paragraph_start(2));
    choose(ui, 130 + 5);
    select(&app, paragraph_start(2), paragraph_start(2));
    assert_eq!(
        with_doc(&app, |tab| tab.view.numbering_state().number),
        Some(3)
    );
    assert!(ui.get_doc_can_restart() && ui.get_doc_can_set_value());
    // Restart: the third item is 1 again, and now it can go on counting.
    choose(ui, 127);
    assert_eq!(
        with_doc(&app, |tab| tab.view.numbering_state().number),
        Some(1)
    );
    assert!(ui.get_doc_can_continue());
    choose(ui, 128);
    assert_eq!(
        with_doc(&app, |tab| tab.view.numbering_state().number),
        Some(3)
    );
    // Set the value: a small question with the current number in it.
    choose(ui, 129);
    assert!(ui.get_prompt_open());
    let en = i18n::Language::ZhHans.strings();
    assert_eq!(
        ui.get_prompt_title().as_str(),
        en.numval_title,
        "{}",
        ui.get_prompt_title()
    );
    assert_eq!(ui.get_prompt_text().as_str(), "3");
    for bad in ["0", "32768", "x", "2.5", ""] {
        ui.set_prompt_text(bad.into());
        ui.invoke_prompt_accept();
        assert!(ui.get_prompt_open(), "{bad:?} keeps the question open");
        assert_eq!(
            ui.get_prompt_problem().as_str(),
            i18n::fill(&i18n::fill(en.numval_invalid, "min", "1"), "max", "32767")
        );
    }
    ui.set_prompt_text("7".into());
    ui.invoke_prompt_accept();
    assert!(!ui.get_prompt_open());
    assert_eq!(
        with_doc(&app, |tab| tab.view.numbering_state().number),
        Some(7)
    );
    // One step of undo.
    ui.invoke_edit_undo();
    assert_eq!(
        with_doc(&app, |tab| tab.view.numbering_state().number),
        Some(3)
    );
}

#[test]
fn the_list_commands_wait_while_an_input_method_composes() {
    let app = app();
    let ui = &app.ui;
    three_paragraphs(&app);
    with_doc(&app, |tab| {
        tab.view
            .ime(aster_surface::text_surface::ImeEvent::Preedit {
                text: "ni".into(),
                cursor: None,
            })
    });
    writer_ui::after_move(ui, &mut app.shell.borrow_mut());
    assert!(!ui.get_doc_can_styles());
    let before = revision(&app);
    for code in [123, 124, 125, 126, 127, 128, 129, 130, 135] {
        ui.invoke_format(code);
    }
    assert!(!ui.get_sty_open() && !ui.get_tstop_open() && !ui.get_prompt_open());
    assert_eq!(with_doc(&app, |tab| tab.view.list_kind()), None);
    assert_eq!(revision(&app), before);
}

fn revision(app: &App) -> u64 {
    with_doc(app, |tab| tab.view.revision())
}

// --- Clear formatting ---

#[test]
fn clear_formatting_takes_direct_formatting_off_and_undo_brings_it_back() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    type_text(ui, "plain bold");
    with_doc(&app, |tab| tab.view.select_all());
    writer_ui::after_move(ui, &mut app.shell.borrow_mut());
    assert!(with_doc(&app, |tab| tab.run(Command::Bold)));
    writer_ui::after_edit(ui, &mut app.shell.borrow_mut());
    assert!(with_doc(&app, |tab| tab.look().bold));
    choose(ui, 125);
    assert!(!with_doc(&app, |tab| tab.look().bold));
    assert_eq!(with_doc(&app, |tab| tab.view.selected_text()), "plain bold");
    ui.invoke_edit_undo();
    assert!(with_doc(&app, |tab| tab.look().bold));
    // Nothing left to clear after the second time: no change, no step.
    choose(ui, 125);
    let before = revision(&app);
    choose(ui, 125);
    assert_eq!(revision(&app), before);
}

// --- Tab stops ---

#[test]
fn tab_stops_are_set_listed_and_cleared_from_the_dialog() {
    let app = app();
    let ui = &app.ui;
    let zh = i18n::Language::ZhHans.strings();
    new_writer(&app);
    type_text(ui, "x");
    choose(ui, 124);
    assert!(ui.get_tstop_open());
    assert!(!ui.get_tstop_mixed());
    assert_eq!(ui.get_tstop_rows().row_count(), 0);
    // A right-aligned stop with dots at 72 pt, and another at 36 pt: the list
    // keeps them in order.
    ui.set_tstop_position("72".into());
    ui.set_tstop_align(2);
    ui.set_tstop_leader(1);
    ui.invoke_tstop_add();
    ui.set_tstop_position("36".into());
    ui.set_tstop_align(0);
    ui.set_tstop_leader(0);
    ui.invoke_tstop_add();
    assert_eq!(
        rows(ui.get_tstop_rows()),
        vec![
            format!("36 {} · {}", zh.unit_word, zh.align_left),
            format!(
                "72 {} · {} · {}",
                zh.unit_word, zh.align_right, zh.tabs_leader_dots
            ),
        ]
    );
    // A stop at the same place is replaced.
    ui.set_tstop_position("72".into());
    ui.set_tstop_align(1);
    ui.set_tstop_leader(2);
    ui.invoke_tstop_add();
    assert_eq!(ui.get_tstop_rows().row_count(), 2);
    // A click on a row puts its stop in the fields.
    ui.invoke_tstop_row_chosen(1);
    assert_eq!(ui.get_tstop_position().as_str(), "72");
    assert_eq!((ui.get_tstop_align(), ui.get_tstop_leader()), (1, 2));
    ui.set_tstop_default("30".into());
    ui.invoke_tstop_accept();
    assert!(!ui.get_tstop_open());
    let stops = with_doc(&app, |tab| tab.view.tab_stops()).expect("the same for the paragraph");
    assert_eq!(stops.len(), 2);
    assert_eq!(
        (stops[0].position, stops[0].align, stops[0].leader),
        (36.0, TabAlign::Left, TabLeader::None)
    );
    assert_eq!(
        (stops[1].position, stops[1].align, stops[1].leader),
        (72.0, TabAlign::Center, TabLeader::Hyphens)
    );
    assert_eq!(with_doc(&app, |tab| tab.view.default_tab()), 30.0);
    // Opened again, the dialog lists them; Remove takes the marked one and
    // Clear All the rest.
    choose(ui, 124);
    assert_eq!(ui.get_tstop_rows().row_count(), 2);
    assert_eq!(ui.get_tstop_default().as_str(), "30");
    ui.invoke_tstop_row_chosen(0);
    ui.invoke_tstop_remove();
    assert_eq!(ui.get_tstop_rows().row_count(), 1);
    ui.invoke_tstop_clear();
    assert_eq!(ui.get_tstop_rows().row_count(), 0);
    ui.invoke_tstop_accept();
    assert_eq!(with_doc(&app, |tab| tab.view.tab_stops()), Some(Vec::new()));
    // Cancel changes nothing.
    choose(ui, 124);
    ui.set_tstop_position("10".into());
    ui.invoke_tstop_add();
    ui.invoke_tstop_cancel();
    assert!(!ui.get_tstop_open());
    assert_eq!(with_doc(&app, |tab| tab.view.tab_stops()), Some(Vec::new()));
}

#[test]
fn the_tab_dialog_names_what_is_wrong_in_the_user_language() {
    let app = app();
    let ui = &app.ui;
    let zh = i18n::Language::ZhHans.strings();
    new_writer(&app);
    type_text(ui, "x");
    choose(ui, 124);
    let problem = |ui: &AppWindow| ui.get_tstop_problem().to_string();
    ui.set_tstop_position("abc".into());
    ui.invoke_tstop_add();
    assert!(problem(ui).contains(zh.tabs_position), "{}", problem(ui));
    ui.set_tstop_position("1585".into());
    ui.invoke_tstop_add();
    assert!(problem(ui).contains("1584"), "{}", problem(ui));
    assert_eq!(ui.get_tstop_rows().row_count(), 0);
    // Two stops closer than a point.
    ui.set_tstop_position("36".into());
    ui.invoke_tstop_add();
    ui.set_tstop_position("36.5".into());
    ui.invoke_tstop_add();
    assert_eq!(
        problem(ui),
        i18n::fill(zh.tabs_err_close, "min", "1"),
        "{}",
        problem(ui)
    );
    assert_eq!(ui.get_tstop_rows().row_count(), 1);
    // Too many: 50 are allowed.
    for n in 1..50 {
        ui.set_tstop_position(format!("{}", 36 + n * 10).into());
        ui.invoke_tstop_add();
        assert_eq!(problem(ui), "", "stop {n}");
    }
    assert_eq!(ui.get_tstop_rows().row_count(), 50);
    ui.set_tstop_position("900".into());
    ui.invoke_tstop_add();
    assert_eq!(problem(ui), i18n::fill(zh.tabs_err_many, "max", "50"));
    assert_eq!(ui.get_tstop_rows().row_count(), 50);
    // The default distance: out of range keeps the dialog open.
    ui.set_tstop_default("2000".into());
    ui.invoke_tstop_accept();
    assert!(ui.get_tstop_open());
    assert!(problem(ui).contains(zh.tabs_default) && problem(ui).contains("1584"));
    ui.set_tstop_default("0".into());
    ui.invoke_tstop_accept();
    assert!(ui.get_tstop_open());
    ui.invoke_tstop_cancel();
    assert_eq!(with_doc(&app, |tab| tab.view.tab_stops()), Some(Vec::new()));
}

#[test]
fn paragraphs_with_different_tab_stops_start_with_an_empty_list_and_say_so() {
    let app = app();
    let ui = &app.ui;
    three_paragraphs(&app);
    select(&app, paragraph_start(0), paragraph_start(0));
    choose(ui, 124);
    ui.set_tstop_position("50".into());
    ui.invoke_tstop_add();
    ui.invoke_tstop_accept();
    select(&app, paragraph_start(0), paragraph_start(1));
    assert_eq!(with_doc(&app, |tab| tab.view.tab_stops()), None);
    choose(ui, 124);
    assert!(ui.get_tstop_mixed());
    assert_eq!(ui.get_tstop_rows().row_count(), 0);
    // Accepted untouched, the paragraphs keep their own.
    let before = revision(&app);
    ui.invoke_tstop_accept();
    assert_eq!(revision(&app), before);
    assert_eq!(with_doc(&app, |tab| tab.view.tab_stops()), None);
    // Setting a stop replaces them all.
    choose(ui, 124);
    ui.set_tstop_position("20".into());
    ui.invoke_tstop_add();
    ui.invoke_tstop_accept();
    let stops = with_doc(&app, |tab| tab.view.tab_stops()).expect("the same now");
    assert_eq!(stops.len(), 1);
    assert_eq!(stops[0].position, 20.0);
}

// --- Styles ---

#[test]
fn the_styles_dialog_opens_on_the_style_of_the_paragraph_and_changing_it_is_one_undoable_step() {
    let app = app();
    let ui = &app.ui;
    let zh = strings(&app);
    new_writer(&app);
    type_text(ui, "styled text");
    // The paragraph is of the default style; the dialog marks it.
    let default = with_doc(&app, |tab| tab.view.default_style_id());
    choose(ui, 123);
    assert!(ui.get_sty_open());
    let names = rows(ui.get_sty_rows());
    let styles = with_doc(&app, |tab| tab.view.paragraph_styles());
    assert_eq!(names.len(), styles.len());
    let at = styles.iter().position(|(id, _)| *id == default).unwrap();
    assert_eq!(ui.get_sty_selected(), at as i32);
    assert_eq!(
        ui.get_sty_name().as_str(),
        aster_shell::writer_tab::shown_style_name(zh, styles[at].1.clone())
    );
    let size_before = with_doc(&app, |tab| tab.view.style_format(&default).unwrap().size);
    assert_eq!(ui.get_sty_size().as_str(), format!("{size_before}"));
    // Nothing edited: nothing changes.
    let before = revision(&app);
    ui.invoke_sty_apply();
    assert_eq!(revision(&app), before);
    assert_eq!(ui.get_sty_info().as_str(), zh.style_unchanged);
    // A new size and bold: the paragraph looks as the style says.
    ui.set_sty_size("21".into());
    ui.set_sty_bold(1);
    ui.invoke_sty_apply();
    assert_eq!(ui.get_sty_problem().as_str(), "");
    assert_eq!(
        ui.get_sty_info().as_str(),
        i18n::fill(zh.style_applied, "name", ui.get_sty_name().as_str())
    );
    let now = with_doc(&app, |tab| tab.view.style_format(&default).unwrap());
    assert_eq!((now.size, now.bold), (21.0, true));
    assert_eq!(with_doc(&app, |tab| tab.look().size), 21.0);
    assert!(with_doc(&app, |tab| tab.look().bold));
    // The change is not a tracked change.
    assert!(with_doc(&app, |tab| tab.view.changes().is_empty()));
    ui.invoke_sty_close();
    assert!(!ui.get_sty_open());
    // One step of undo brings the old look back.
    ui.invoke_edit_undo();
    let back = with_doc(&app, |tab| tab.view.style_format(&default).unwrap());
    assert_eq!((back.size, back.bold), (size_before, false));
    assert_eq!(with_doc(&app, |tab| tab.look().size), size_before);
}

#[test]
fn the_styles_dialog_names_a_field_that_is_wrong() {
    let app = app();
    let ui = &app.ui;
    let zh = strings(&app);
    new_writer(&app);
    type_text(ui, "x");
    choose(ui, 123);
    let revision_before = revision(&app);
    let problem = |ui: &AppWindow| ui.get_sty_problem().to_string();
    for (field, size) in [("0", "1638"), ("2000", "1638"), ("1639", "1638")] {
        ui.set_sty_size(field.into());
        ui.invoke_sty_apply();
        assert!(problem(ui).contains(zh.style_size), "{}", problem(ui));
        assert!(
            problem(ui).contains(size) && problem(ui).contains('1'),
            "{}",
            problem(ui)
        );
    }
    ui.set_sty_size("12".into());
    ui.set_sty_color("not a colour".into());
    ui.invoke_sty_apply();
    assert!(
        problem(ui).contains(zh.approval_word_color),
        "{}",
        problem(ui)
    );
    ui.set_sty_color("".into());
    ui.set_sty_left("abc".into());
    ui.invoke_sty_apply();
    assert!(problem(ui).contains(zh.para_left), "{}", problem(ui));
    ui.set_sty_left("5000".into());
    ui.invoke_sty_apply();
    assert!(problem(ui).contains("1584"), "{}", problem(ui));
    assert_eq!(revision(&app), revision_before, "nothing was applied");
    assert!(ui.get_sty_open());
}

#[test]
fn a_new_style_is_named_checked_made_and_offered_in_the_toolbar() {
    let app = app();
    let ui = &app.ui;
    let zh = strings(&app);
    new_writer(&app);
    type_text(ui, "styled text");
    with_doc(&app, |tab| tab.run(Command::Italic));
    with_doc(&app, |tab| tab.view.select_all());
    writer_ui::after_move(ui, &mut app.shell.borrow_mut());
    with_doc(&app, |tab| tab.run(Command::Italic));
    writer_ui::after_edit(ui, &mut app.shell.borrow_mut());
    choose(ui, 123);
    let count = ui.get_sty_rows().row_count();
    ui.invoke_sty_new();
    assert_eq!(ui.get_sty_mode(), 1);
    // The names that are not allowed are said under the field.
    ui.set_sty_new_name("  ".into());
    ui.invoke_sty_create();
    assert_eq!(ui.get_sty_name_problem().as_str(), zh.style_err_empty);
    ui.set_sty_new_name("x".repeat(101).into());
    ui.invoke_sty_create();
    assert_eq!(
        ui.get_sty_name_problem().as_str(),
        i18n::fill(zh.style_err_long, "max", "100")
    );
    let taken = with_doc(&app, |tab| tab.view.paragraph_styles()[0].1.clone());
    ui.set_sty_new_name(taken.to_uppercase().into());
    ui.invoke_sty_create();
    assert_eq!(
        ui.get_sty_name_problem().as_str(),
        i18n::fill(zh.style_err_taken, "name", &taken.to_uppercase())
    );
    assert_eq!(ui.get_sty_rows().row_count(), count);
    // A good name, with the formatting of the paragraph.
    let toolbar_before = style_options(ui);
    assert!(!toolbar_before.iter().any(|name| name == "My Style"));
    ui.set_sty_new_name("My Style".into());
    ui.set_sty_from_caret(1);
    ui.invoke_sty_create();
    assert_eq!(ui.get_sty_name_problem().as_str(), "");
    assert_eq!(ui.get_sty_mode(), 0);
    assert_eq!(ui.get_sty_rows().row_count(), count + 1);
    assert_eq!(ui.get_sty_name().as_str(), "My Style");
    assert_eq!(
        ui.get_sty_info().as_str(),
        i18n::fill(zh.style_made, "name", "My Style")
    );
    assert_eq!(ui.get_sty_italic(), 1, "it took the paragraph's italic");
    // The toolbar offers it, and the paragraph has it.
    assert!(style_options(ui).iter().any(|name| name == "My Style"));
    assert_eq!(with_doc(&app, |tab| tab.look().style), "My Style");
    // Its fields can be edited like any other style's.
    ui.set_sty_size("30".into());
    ui.invoke_sty_apply();
    assert_eq!(with_doc(&app, |tab| tab.look().size), 30.0);
    ui.invoke_sty_close();
    // Undo takes the edit and then the style away; the toolbar follows.
    ui.invoke_edit_undo();
    assert_ne!(with_doc(&app, |tab| tab.look().size), 30.0);
    ui.invoke_edit_undo();
    assert!(!style_options(ui).iter().any(|name| name == "My Style"));
}

#[test]
fn a_style_takes_the_selection_and_chooses_the_style_of_the_next_paragraph() {
    let app = app();
    let ui = &app.ui;
    let zh = strings(&app);
    new_writer(&app);
    type_text(ui, "text");
    choose(ui, 123);
    let styles = with_doc(&app, |tab| tab.view.paragraph_styles());
    let own = ui.get_sty_selected() as usize;
    let other = (0..styles.len()).find(|i| *i != own).unwrap();
    // The next paragraph's style is picked from the list.
    ui.invoke_sty_pick_next();
    assert!(ui.get_sty_pick());
    ui.invoke_sty_row_chosen(other as i32);
    assert!(!ui.get_sty_pick());
    assert_eq!(
        ui.get_sty_next_name().as_str(),
        aster_shell::writer_tab::shown_style_name(zh, styles[other].1.clone())
    );
    ui.invoke_sty_apply();
    assert_eq!(ui.get_sty_problem().as_str(), "");
    let next = with_doc(&app, |tab| {
        tab.view.style_format(&styles[own].0).unwrap().next
    });
    assert_eq!(next.as_deref(), Some(styles[other].0.as_str()));
    // Choosing the style itself means the same style.
    ui.invoke_sty_pick_next();
    ui.invoke_sty_row_chosen(own as i32);
    assert_eq!(ui.get_sty_next_name().as_str(), zh.style_same);
    // Update to match selection: after making the paragraph bold, the style
    // is bold too.
    with_doc(&app, |tab| tab.view.select_all());
    with_doc(&app, |tab| tab.run(Command::Bold));
    writer_ui::after_edit(ui, &mut app.shell.borrow_mut());
    ui.invoke_sty_update();
    assert_eq!(ui.get_sty_problem().as_str(), "");
    assert!(with_doc(&app, |tab| tab
        .view
        .style_format(&styles[own].0)
        .unwrap()
        .bold));
    assert_eq!(ui.get_sty_bold(), 1);
    assert_eq!(
        ui.get_sty_info().as_str(),
        i18n::fill(zh.style_updated, "name", ui.get_sty_name().as_str())
    );
    // Back out of the form to make a new style returns to the styles.
    ui.invoke_sty_new();
    assert_eq!(ui.get_sty_mode(), 1);
    ui.invoke_sty_back();
    assert_eq!(ui.get_sty_mode(), 0);
    ui.invoke_sty_close();
}

// --- Review ---

#[test]
fn stepping_to_a_change_says_whose_it_is_and_what_kind_and_no_changes_is_said_too() {
    review::fix_clock(Some("2031-02-03T04:05:06Z"));
    let app = app();
    let ui = &app.ui;
    let zh = strings(&app);
    new_writer(&app);
    set_reviewer(&app, "Ann Lee", "AL");
    type_text(ui, "base ");
    // No changes: the status bar says so, and the words go at the next move.
    ui.invoke_review(2);
    assert_eq!(ui.get_status_notice().as_str(), zh.status_no_changes);
    ui.invoke_review(1);
    assert_eq!(ui.get_status_notice().as_str(), zh.status_no_changes);
    move_caret(&app, Move::DocStart);
    assert_eq!(ui.get_status_notice().as_str(), "");
    // A tracked insertion, found by the arrow of the Review menu.
    ui.invoke_review(8);
    move_caret(&app, Move::DocEnd);
    type_text(ui, "added");
    move_caret(&app, Move::DocStart);
    assert!(!ui.get_status_note().contains(zh.change_inserted));
    ui.invoke_review(2);
    let note = ui.get_status_note().to_string();
    let expected = i18n::fill(
        &i18n::fill(zh.status_change, "author", "Ann Lee"),
        "what",
        zh.change_inserted,
    );
    assert!(note.contains(&expected), "{note}");
    assert!(note.contains("2031-02-03 04:05"), "{note}");
    // The same words while the caret simply sits in the change; gone outside.
    move_caret(&app, Move::Left);
    assert!(ui.get_status_note().contains(&expected));
    move_caret(&app, Move::DocStart);
    assert!(!ui.get_status_note().contains(&expected));
    // Another language says it in its own words.
    ui.invoke_review(2);
    ui.invoke_set_language(i18n::Language::En.index() as i32);
    let en = i18n::Language::En.strings();
    let line = i18n::fill(
        &i18n::fill(en.status_change, "author", "Ann Lee"),
        "what",
        en.change_inserted,
    );
    assert!(
        ui.get_status_note().contains(&line),
        "{}",
        ui.get_status_note()
    );
    review::fix_clock(None);
}

#[test]
fn switching_tracking_on_or_off_does_not_scroll_the_page() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    for i in 0..120 {
        type_text(ui, &format!("line {i}"));
        key(ui, Key::Return);
    }
    // The caret is at the end; the reader has scrolled to the top.
    with_doc(&app, |tab| tab.view.set_scroll(0.0));
    let (before, max) = with_doc(&app, |tab| tab.view.scroll_range());
    assert!(max > 1000.0 && before == 0.0, "{before} {max}");
    // A little further down, so that "the top" is not the clamp.
    with_doc(&app, |tab| tab.view.set_scroll(500.0));
    ui.invoke_review(8);
    assert!(with_doc(&app, |tab| tab.view.is_tracking()));
    assert_eq!(with_doc(&app, |tab| tab.view.scroll_range().0), 500.0);
    ui.invoke_review(8);
    assert!(!with_doc(&app, |tab| tab.view.is_tracking()));
    assert_eq!(with_doc(&app, |tab| tab.view.scroll_range().0), 500.0);
}

#[test]
fn a_change_of_a_table_cell_is_named_in_the_status_bar() {
    review::fix_clock(Some("2031-02-03T04:05:06Z"));
    let app = app();
    let ui = &app.ui;
    let zh = strings(&app);
    new_writer(&app);
    set_reviewer(&app, "Bo", "B");
    ui.invoke_format(10);
    ui.set_table_rows("2".into());
    ui.set_table_columns("2".into());
    ui.invoke_table_accept();
    ui.invoke_review(8);
    let table = with_doc(&app, |tab| {
        tab.view
            .document()
            .body
            .blocks
            .iter()
            .position(|b| b.as_table().is_some())
            .expect("a table")
    });
    let cell = |row, column| Pos::new(Path::body(table).cell_block(row, column, 0), 0);
    select(&app, cell(0, 0), cell(0, 0));
    ui.invoke_format(72);
    assert!(with_doc(&app, |tab| tab.view.has_tracked_changes()));
    move_caret(&app, Move::DocStart);
    ui.invoke_review(2);
    let kinds: Vec<_> = with_doc(&app, |tab| {
        tab.view.changes().iter().map(|c| c.kind).collect()
    });
    assert!(
        kinds.contains(&aster_writer::track::ChangeKind::CellFormatting),
        "{kinds:?}"
    );
    let note = ui.get_status_note().to_string();
    assert!(note.contains("Bo"), "{note}");
    assert!(note.contains(zh.change_cell_formatting), "{note}");
    review::fix_clock(None);
}

#[test]
fn the_new_menu_strings_follow_the_language() {
    let app = app();
    let ui = &app.ui;
    for language in i18n::Language::ALL {
        ui.invoke_set_language(language.index() as i32);
        let s = language.strings();
        let g = ui.global::<Strings>();
        assert_eq!(g.get_format_styles().as_str(), s.format_styles);
        assert_eq!(g.get_menu_bullets().as_str(), s.menu_bullets);
        assert_eq!(g.get_menu_numbering().as_str(), s.menu_numbering);
        assert_eq!(g.get_format_tabs().as_str(), s.format_tabs);
        assert_eq!(g.get_format_clear().as_str(), s.format_clear);
        assert_eq!(g.get_numbering_set_value().as_str(), s.numbering_set_value);
        assert_eq!(g.get_style_title().as_str(), s.style_title);
        assert_eq!(g.get_tabs_default().as_str(), s.tabs_default);
    }
}
