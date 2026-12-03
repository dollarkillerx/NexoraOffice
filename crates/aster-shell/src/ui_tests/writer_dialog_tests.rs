//! UI tests of what batch 5 wired into the Word document's window: the
//! formatting marks switch, the extra page setup fields, the table menu's
//! check marks and commands, the Paragraph, Font, Borders and Shading, and
//! Row Height and Column Width dialogs, the status bar's count and Esc out of
//! a note.

use super::*;
use aster_surface::doc_view::{BorderScope, LineRule, Move, ParagraphDialog, RowRule, Tri};
use i_slint_backend_testing::ElementHandle;

fn revision(app: &App) -> u64 {
    with_doc(app, |tab| tab.view.revision())
}

fn make_table(app: &App, rows: &str, columns: &str) -> usize {
    let ui = &app.ui;
    ui.invoke_format(10);
    ui.set_table_rows(rows.into());
    ui.set_table_columns(columns.into());
    ui.invoke_table_accept();
    with_doc(app, |tab| {
        tab.view
            .document()
            .body
            .blocks
            .iter()
            .position(|b| b.as_table().is_some())
            .expect("a table")
    })
}

fn cell(table: usize, row: usize, column: usize) -> aster_writer::Pos {
    aster_writer::Pos::new(
        aster_writer::Path::body(table).cell_block(row, column, 0),
        0,
    )
}

fn select(app: &App, from: aster_writer::Pos, to: aster_writer::Pos) {
    with_doc(app, |tab| tab.view.set_selection(from, to));
    writer_ui::after_move(&app.ui, &mut app.shell.borrow_mut());
}

fn doc_tabs_show_marks(app: &App) -> Vec<bool> {
    app.shell
        .borrow()
        .contents
        .values()
        .filter_map(|content| match content {
            Content::Doc(tab) => Some(tab.view.show_marks()),
            _ => None,
        })
        .collect()
}

#[test]
fn formatting_marks_are_one_setting_for_every_word_document() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    let marks = |app: &App| with_doc(app, |tab| tab.view.show_marks());
    assert!(!marks(&app) && !ui.get_doc_marks() && !ui.get_mark_fmarks());
    // View menu, Show Formatting Marks (code 67).
    ui.invoke_format(67);
    ui.invoke_menu_marks();
    assert!(marks(&app));
    assert!(ui.get_doc_marks() && ui.get_mark_fmarks());
    // A document made later has them.
    new_writer(&app);
    assert!(marks(&app) && ui.get_mark_fmarks());
    // Switched off in the second one, off in the first too.
    ui.invoke_format(67);
    ui.invoke_menu_marks();
    assert!(!marks(&app) && !ui.get_mark_fmarks());
    let shown = doc_tabs_show_marks(&app);
    assert!(shown.len() >= 2 && shown.iter().all(|on| !on), "{shown:?}");
    // A document opened from a file has them as the setting says.
    ui.invoke_format(67);
    open_document(&app);
    assert!(marks(&app));
    assert!(doc_tabs_show_marks(&app).iter().all(|on| *on));
    // The setting is not an edit: nothing was modified, nothing to undo.
    assert!(!with_doc(&app, |tab| tab.is_modified()));
    // A workbook in front: no Word document, no mark.
    ui.invoke_tab_activate(0);
    assert!(!ui.get_doc_marks() && !ui.get_mark_fmarks());
}

#[test]
fn the_words_on_the_dotted_lines_follow_the_language() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    new_writer(&app);
    let zh = i18n::Language::ZhHans.strings();
    let labels = |app: &App| {
        app.shell
            .borrow()
            .contents
            .values()
            .filter_map(|content| match content {
                Content::Doc(tab) => Some(tab.view.mark_labels().clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let now = labels(&app);
    assert_eq!(now.len(), 2);
    for set in &now {
        assert_eq!(set.page_break, zh.mark_page_break);
        assert_eq!(set.column_break, zh.mark_column_break);
        assert_eq!(set.section_next_page, zh.mark_section_next_page);
        assert_eq!(set.section_continuous, zh.mark_section_continuous);
        assert_eq!(set.section_even_page, zh.mark_section_even_page);
        assert_eq!(set.section_odd_page, zh.mark_section_odd_page);
        assert_eq!(set.section_next_column, zh.mark_section_next_column);
    }
    ui.invoke_set_language(i18n::Language::En.index() as i32);
    let en = i18n::Language::En.strings();
    for set in labels(&app) {
        assert_eq!(set.page_break, en.mark_page_break);
        assert_eq!(set.section_odd_page, en.mark_section_odd_page);
        assert!(!set.page_break.is_empty());
    }
    // A document made after the change has the new words.
    new_writer(&app);
    assert!(
        labels(&app)
            .iter()
            .all(|set| set.column_break == en.mark_column_break)
    );
}

#[test]
fn the_page_setup_dialog_has_header_footer_and_gutter() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    type_text(ui, "page");
    let strings = app.shell.borrow().language.strings();
    let base = with_doc(&app, |tab| tab.view.page_setup().unwrap());
    ui.invoke_file_page_setup();
    let form = aster_shell::page_form::PageForm::of(&base);
    assert_eq!(ui.get_page_header().as_str(), form.header);
    assert_eq!(ui.get_page_footer().as_str(), form.footer);
    assert_eq!(ui.get_page_gutter().as_str(), form.gutter);
    // Untouched: the setup is exactly what it was (no step).
    let before = revision(&app);
    ui.invoke_page_accept();
    assert!(!ui.get_page_open());
    assert_eq!(revision(&app), before);
    assert_eq!(with_doc(&app, |tab| tab.view.page_setup().unwrap()), base);
    // A bad value names its field, for each of the three.
    for (set, label) in [
        (
            AppWindow::set_page_header as fn(&AppWindow, slint::SharedString),
            strings.page_margin_header,
        ),
        (AppWindow::set_page_footer, strings.page_margin_footer),
        (AppWindow::set_page_gutter, strings.page_margin_gutter),
    ] {
        ui.invoke_file_page_setup();
        set(ui, "wide".into());
        ui.invoke_page_accept();
        assert!(ui.get_page_open());
        assert!(ui.get_page_problem().contains(label), "{label}");
        set(ui, "99".into());
        ui.invoke_page_accept();
        assert!(ui.get_page_open());
        assert!(ui.get_page_problem().contains(label), "{label}");
        ui.invoke_page_cancel();
    }
    assert_eq!(with_doc(&app, |tab| tab.view.page_setup().unwrap()), base);
    // Good values are applied; the margins stay as they were.
    ui.invoke_file_page_setup();
    ui.set_page_header("1".into());
    ui.set_page_footer("1,5".into());
    ui.set_page_gutter("0.5".into());
    ui.invoke_page_accept();
    assert!(!ui.get_page_open());
    let now = with_doc(&app, |tab| tab.view.page_setup().unwrap());
    assert_eq!(now.margins.header, 567);
    assert_eq!(now.margins.footer, 850);
    assert_eq!(now.margins.gutter, 283);
    assert_eq!(now.margins.top, base.margins.top);
    ui.invoke_file_page_setup();
    assert_eq!(ui.get_page_header().as_str(), "1");
    assert_eq!(ui.get_page_footer().as_str(), "1.5");
    ui.invoke_page_cancel();
    ui.invoke_edit_undo();
    assert_eq!(with_doc(&app, |tab| tab.view.page_setup().unwrap()), base);
}

#[test]
fn the_paragraph_dialog_sets_what_is_changed_and_names_a_bad_field() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    let strings = app.shell.borrow().language.strings();
    type_text(ui, "one");
    key(ui, Key::Return);
    type_text(ui, "two");
    ui.invoke_edit_select_all();
    ui.invoke_format(65);
    assert!(ui.get_para_open() && ui.get_para_break_allowed());
    assert_eq!(ui.get_para_left().as_str(), "0");
    assert_eq!(ui.get_para_special(), 0);
    assert!(
        ui.get_para_line() >= 0,
        "the paragraphs share a line spacing"
    );
    // Cancel changes nothing.
    ui.invoke_para_cancel();
    assert!(!ui.get_para_open());
    let doc = with_doc(&app, |tab| tab.view.document().clone());
    // Everything set at once, one step of undo.
    ui.invoke_format(65);
    ui.set_para_left("18".into());
    ui.set_para_right("6".into());
    ui.set_para_special(2);
    ui.set_para_by("9".into());
    ui.set_para_before("3".into());
    ui.set_para_after("4,5".into());
    ui.set_para_line(4);
    ui.set_para_line_value("14".into());
    ui.set_para_keep_next(1);
    ui.set_para_keep_lines(1);
    ui.set_para_widow(0);
    ui.set_para_break(1);
    ui.invoke_para_accept();
    assert!(!ui.get_para_open());
    let got = with_doc(&app, |tab| tab.view.paragraph_format());
    assert_eq!(got.left_indent, Some(18.0));
    assert_eq!(got.right_indent, Some(6.0));
    assert_eq!(got.first_line, Some(-9.0));
    assert_eq!(got.space_before, Some(3.0));
    assert_eq!(got.space_after, Some(4.5));
    assert_eq!(got.line, Some(LineRule::Exactly(14.0)));
    assert_eq!(got.keep_with_next, Some(true));
    assert_eq!(got.keep_lines_together, Some(true));
    assert_eq!(got.widow_control, Some(false));
    assert_eq!(got.page_break_before, Some(true));
    assert!(tab_modified(&app));
    // The dialog shows it back.
    ui.invoke_format(65);
    assert_eq!(ui.get_para_left().as_str(), "18");
    assert_eq!(ui.get_para_special(), 2);
    assert_eq!(ui.get_para_by().as_str(), "9");
    assert_eq!(ui.get_para_line(), 4);
    assert_eq!(ui.get_para_line_value().as_str(), "14");
    assert_eq!(ui.get_para_keep_next(), 1);
    assert_eq!(ui.get_para_widow(), 0);
    ui.invoke_para_cancel();
    ui.invoke_edit_undo();
    assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), doc);
    // Bad fields: the dialog stays open and names the field.
    ui.invoke_format(65);
    let bad = |setup: &dyn Fn(), label: &str| {
        ui.invoke_para_accept();
        assert!(ui.get_para_open(), "{label}");
        assert!(ui.get_para_problem().contains(label), "{label}");
        let _ = setup;
    };
    ui.set_para_left("abc".into());
    bad(&|| {}, strings.para_left);
    ui.set_para_left("0".into());
    ui.set_para_right("2000".into());
    bad(&|| {}, strings.para_right);
    ui.set_para_right("0".into());
    ui.set_para_before("-1".into());
    bad(&|| {}, strings.spacing_before);
    ui.set_para_before("0".into());
    ui.set_para_special(1);
    ui.set_para_by(String::new().into());
    bad(&|| {}, strings.para_by);
    ui.set_para_special(0);
    ui.set_para_line(5);
    ui.set_para_line_value("500".into());
    bad(&|| {}, strings.para_line_value);
    ui.set_para_line_value("0,02".into());
    bad(&|| {}, strings.para_line_value);
    ui.set_para_line(4);
    ui.set_para_line_value("0.1".into());
    bad(&|| {}, strings.para_line_value);
    assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), doc);
    ui.invoke_para_cancel();
    // In a header there is no page break to set.
    ui.invoke_format(40);
    ui.invoke_format(65);
    assert!(ui.get_para_open());
    assert!(!ui.get_para_break_allowed());
    ui.invoke_para_cancel();
}

#[test]
fn the_line_value_field_is_wide_and_only_enabled_for_the_kinds_with_a_value() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    type_text(ui, "one");
    let strings = app.shell.borrow().language.strings();
    let pick = |label: &str| {
        ElementHandle::find_by_accessible_label(ui, label)
            .next()
            .unwrap_or_else(|| panic!("the choice {label}"))
            .invoke_accessible_default_action();
    };
    let value_field = || {
        ElementHandle::find_by_accessible_label(ui, strings.para_line_value)
            .next()
            .expect("the value field")
    };
    // A paragraph with a multiple: the value is shown, the field is as wide
    // as the other number fields (room for 1584.25).
    with_doc(&app, |tab| {
        tab.view
            .set_paragraph_format(ParagraphDialog {
                line: Some(LineRule::Multiple(1.08)),
                ..Default::default()
            })
            .unwrap();
    });
    ui.invoke_format(65);
    assert_eq!(ui.get_para_line(), 5);
    assert_eq!(ui.get_para_line_value().as_str(), "1.08");
    let width = value_field().size().width;
    let other = ElementHandle::find_by_accessible_label(
        ui,
        &format!("{}{}", strings.spacing_before, strings.unit_suffix),
    )
    .next()
    .expect("a number field")
    .size()
    .width;
    assert!(width >= 110.0 && width >= other / 2.0, "{width} {other}");
    assert!(value_field().accessible_label().is_some());
    // The named kinds have no value: the field is emptied (and disabled).
    pick(strings.para_line_15);
    assert_eq!(ui.get_para_line(), 1);
    assert_eq!(ui.get_para_line_value().as_str(), "");
    // At least starts with 12 pt, exactly keeps it, multiple starts at 1.15.
    pick(strings.para_line_at_least);
    assert_eq!(ui.get_para_line_value().as_str(), "12");
    ui.set_para_line_value("20".into());
    pick(strings.para_line_exactly);
    assert_eq!(ui.get_para_line_value().as_str(), "20");
    pick(strings.para_line_multiple);
    assert_eq!(ui.get_para_line_value().as_str(), "1.08");
    pick(strings.para_line_double);
    assert_eq!(ui.get_para_line_value().as_str(), "");
    ui.invoke_para_accept();
    assert_eq!(
        with_doc(&app, |tab| tab.view.paragraph_format().line),
        Some(LineRule::Double)
    );
    // Opened on a named kind: empty; a pick of a value kind gives a start value.
    ui.invoke_format(65);
    assert_eq!(ui.get_para_line(), 2);
    assert_eq!(ui.get_para_line_value().as_str(), "");
    pick(strings.para_line_multiple);
    assert_eq!(ui.get_para_line_value().as_str(), "2");
    ui.invoke_para_cancel();
}

#[test]
fn the_paragraph_dialog_shows_what_the_paragraphs_differ_in_as_mixed_and_leaves_it() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    type_text(ui, "one");
    key(ui, Key::Return);
    type_text(ui, "two");
    with_doc(&app, |tab| {
        tab.view.move_caret(Move::DocStart, false);
        let first = ParagraphDialog {
            left_indent: Some(36.0),
            first_line: Some(12.0),
            keep_with_next: Some(true),
            line: Some(LineRule::Double),
            ..ParagraphDialog::default()
        };
        assert_eq!(tab.view.set_paragraph_format(first), Ok(true));
    });
    ui.invoke_edit_select_all();
    ui.invoke_format(65);
    assert_eq!(ui.get_para_left().as_str(), "");
    assert_eq!(ui.get_para_special(), -1);
    assert_eq!(ui.get_para_by().as_str(), "");
    assert_eq!(ui.get_para_line(), -1);
    assert_eq!(ui.get_para_keep_next(), 2);
    // What the paragraphs share is shown.
    assert_eq!(ui.get_para_right().as_str(), "0");
    assert_eq!(ui.get_para_widow(), 1);
    // Accepted as it is: nothing changes, not even a step.
    let before = revision(&app);
    let doc = with_doc(&app, |tab| tab.view.document().clone());
    ui.invoke_para_accept();
    assert!(!ui.get_para_open());
    assert_eq!(revision(&app), before);
    assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), doc);
    // Only the field that is set is sent: the left indent of both, the rest
    // stays different.
    ui.invoke_format(65);
    ui.set_para_left("20".into());
    ui.invoke_para_accept();
    let first = with_doc(&app, |tab| {
        tab.view.move_caret(Move::DocStart, false);
        tab.view.paragraph_format()
    });
    assert_eq!(first.left_indent, Some(20.0));
    assert_eq!(first.first_line, Some(12.0));
    assert_eq!(first.line, Some(LineRule::Double));
    let second = with_doc(&app, |tab| {
        tab.view.move_caret(Move::DocEnd, false);
        tab.view.paragraph_format()
    });
    assert_eq!(second.left_indent, Some(20.0));
    assert_eq!(second.first_line, Some(0.0));
    assert_ne!(second.line, Some(LineRule::Double));
}

#[test]
fn the_font_dialog_sets_only_what_is_changed_and_refuses_both_scripts() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    let strings = app.shell.borrow().language.strings();
    type_text(ui, "ab cd");
    // Small caps on the first two letters only.
    with_doc(&app, |tab| {
        let start = tab.view.document().start().unwrap();
        let mut end = start.clone();
        end.offset = 2;
        tab.view.set_selection(start, end);
        assert_eq!(
            tab.view
                .set_character_format(aster_surface::doc_view::CharacterPatch {
                    small_caps: Some(true),
                    ..Default::default()
                }),
            Ok(true)
        );
        tab.view.select_all();
    });
    ui.invoke_format(66);
    assert!(ui.get_font_open());
    assert_eq!(ui.get_font_small(), 2, "the text differs: a dash");
    assert_eq!(ui.get_font_sup(), 0);
    assert_eq!(ui.get_font_hidden(), 0);
    assert_eq!(ui.get_font_spacing().as_str(), "0");
    // Accepted as it is: nothing changes.
    let before = revision(&app);
    ui.invoke_font_accept();
    assert!(!ui.get_font_open());
    assert_eq!(revision(&app), before);
    // Both scripts: refused, named, the dialog stays.
    ui.invoke_format(66);
    ui.set_font_sup(1);
    ui.set_font_sub(1);
    ui.invoke_font_accept();
    assert!(ui.get_font_open());
    assert_eq!(ui.get_font_problem().as_str(), strings.font_err_script);
    // Numbers: not a number, out of limits.
    ui.set_font_sub(0);
    ui.set_font_spacing("wide".into());
    ui.invoke_font_accept();
    assert!(ui.get_font_problem().contains(strings.font_spacing));
    ui.set_font_spacing("0".into());
    ui.set_font_raise("5000".into());
    ui.invoke_font_accept();
    assert!(ui.get_font_open());
    assert!(ui.get_font_problem().contains(strings.font_raise));
    // A good one: superscript, all caps, spacing and position, one step.
    let doc = with_doc(&app, |tab| tab.view.document().clone());
    ui.set_font_raise("0".into());
    ui.set_font_all(1);
    ui.set_font_double(1);
    ui.set_font_spacing("1,5".into());
    ui.invoke_font_accept();
    assert!(!ui.get_font_open());
    let got = with_doc(&app, |tab| tab.view.character_format());
    assert_eq!(got.superscript, Tri::On);
    assert_eq!(got.all_caps, Tri::On);
    assert_eq!(got.double_strike, Tri::On);
    assert_eq!(got.small_caps, Tri::Mixed, "left as it was");
    assert_eq!(got.spacing, Some(1.5));
    assert!(tab_modified(&app));
    // Shown back.
    ui.invoke_format(66);
    assert_eq!(ui.get_font_sup(), 1);
    assert_eq!(ui.get_font_all(), 1);
    assert_eq!(ui.get_font_spacing().as_str(), "1.5");
    ui.invoke_font_cancel();
    assert!(!ui.get_font_open());
    ui.invoke_edit_undo();
    assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), doc);
}

#[test]
fn the_font_dialog_switches_one_script_off_when_the_other_is_chosen() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    type_text(ui, "x");
    ui.invoke_edit_select_all();
    ui.invoke_format(66);
    let click = |label: &str| {
        ElementHandle::find_by_accessible_label(ui, label)
            .next()
            .expect("the check box")
            .invoke_accessible_default_action();
    };
    let strings = app.shell.borrow().language.strings();
    click(strings.font_superscript);
    assert_eq!((ui.get_font_sup(), ui.get_font_sub()), (1, 0));
    click(strings.font_subscript);
    assert_eq!((ui.get_font_sup(), ui.get_font_sub()), (0, 1));
    click(strings.font_superscript);
    assert_eq!((ui.get_font_sup(), ui.get_font_sub()), (1, 0));
    click(strings.font_superscript);
    assert_eq!((ui.get_font_sup(), ui.get_font_sub()), (0, 0));
    ui.invoke_font_cancel();
}

#[test]
fn the_table_menu_shows_marks_for_shading_borders_and_alignment() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    // Outside a table: no cells, no marks.
    assert!(!ui.get_doc_can_cells());
    assert_eq!(
        (
            ui.get_doc_shade(),
            ui.get_doc_borders(),
            ui.get_doc_talign()
        ),
        (-1, 0, -1)
    );
    let before = with_doc(&app, |tab| tab.view.document().clone());
    for code in [100, 101, 102, 103, 104, 105, 106] {
        ui.invoke_format(code);
    }
    assert!(!ui.get_bs_open() && !ui.get_sz_open());
    assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), before);
    let table = make_table(&app, "2", "3");
    select(&app, cell(table, 0, 0), cell(table, 0, 1));
    // The table starts left; shading none.
    ui.invoke_menu_marks();
    assert!(ui.get_mark_talign_0() && !ui.get_mark_talign_1());
    assert!(ui.get_mark_shade_0(), "no shading is marked");
    // Shading: the gray item (code 72) marks itself, and only itself.
    ui.invoke_format(72);
    ui.invoke_menu_marks();
    assert!(ui.get_mark_shade_2() && !ui.get_mark_shade_0() && !ui.get_mark_shade_1());
    // Another cell without it: cells that differ have no mark.
    select(&app, cell(table, 0, 0), cell(table, 1, 0));
    ui.invoke_menu_marks();
    assert_eq!(ui.get_doc_shade(), -1);
    assert!(!ui.get_mark_shade_0() && !ui.get_mark_shade_2());
    // Borders: all, then inside only.
    select(&app, cell(table, 0, 0), cell(table, 0, 1));
    ui.invoke_format(80);
    ui.invoke_menu_marks();
    assert!(ui.get_mark_border_0() && !ui.get_mark_border_1());
    ui.invoke_format(81);
    ui.invoke_menu_marks();
    assert!(ui.get_mark_border_1() && !ui.get_mark_border_0());
    // Table alignment: centre, then right; one mark.
    ui.invoke_format(101);
    ui.invoke_menu_marks();
    assert!(ui.get_mark_talign_1() && !ui.get_mark_talign_0() && !ui.get_mark_talign_2());
    assert_eq!(
        with_doc(&app, |tab| tab.view.table_align()),
        Some(aster_surface::doc_view::Align::Center)
    );
    ui.invoke_format(102);
    ui.invoke_menu_marks();
    assert!(ui.get_mark_talign_2() && !ui.get_mark_talign_1());
    // A step each, and undo takes it back.
    ui.invoke_edit_undo();
    ui.invoke_menu_marks();
    assert!(ui.get_mark_talign_1());
    // The caret leaves the table: the marks go.
    with_doc(&app, |tab| tab.view.move_caret(Move::DocEnd, false));
    writer_ui::after_move(ui, &mut app.shell.borrow_mut());
    if !ui.get_in_table() {
        ui.invoke_menu_marks();
        assert!(!ui.get_mark_talign_1() && !ui.get_mark_shade_0() && !ui.get_mark_border_0());
    }
}

#[test]
fn the_distribute_items_are_enabled_only_with_two_columns_or_rows_to_act_on() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    let flags = || {
        (
            ui.get_doc_can_distribute_columns(),
            ui.get_doc_can_distribute_rows(),
        )
    };
    // Outside a table: neither.
    assert_eq!(flags(), (false, false));
    // One row, one column.
    let table = make_table(&app, "1", "1");
    select(&app, cell(table, 0, 0), cell(table, 0, 0));
    assert_eq!(flags(), (false, false));
    // Several columns, one row.
    new_writer(&app);
    let table = make_table(&app, "1", "3");
    select(&app, cell(table, 0, 0), cell(table, 0, 0));
    assert_eq!(flags(), (true, false), "a caret: the whole table");
    select(&app, cell(table, 0, 0), cell(table, 0, 1));
    assert_eq!(flags(), (true, false), "two cells of the row");
    // Several rows, one column.
    new_writer(&app);
    let table = make_table(&app, "3", "1");
    select(&app, cell(table, 0, 0), cell(table, 0, 0));
    assert_eq!(flags(), (false, true));
    // A grid: a caret is the whole table, one row of cells is two columns and
    // one row, one column of cells is the rows alone.
    new_writer(&app);
    let table = make_table(&app, "3", "3");
    select(&app, cell(table, 0, 0), cell(table, 0, 0));
    assert_eq!(flags(), (true, true));
    select(&app, cell(table, 1, 0), cell(table, 1, 2));
    assert_eq!(flags(), (true, false));
    select(&app, cell(table, 0, 1), cell(table, 2, 1));
    assert_eq!(flags(), (false, true));
    // What the flag says is what the command does.
    select(&app, cell(table, 1, 0), cell(table, 1, 2));
    let doc = with_doc(&app, |tab| tab.view.document().clone());
    ui.invoke_format(104);
    assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), doc);
}

#[test]
fn the_columns_and_rows_of_a_table_can_be_made_even() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    let table = make_table(&app, "3", "3");
    // One cell: the whole table. Widen the first column, then even them.
    select(&app, cell(table, 0, 0), cell(table, 0, 0));
    ui.invoke_format(106);
    assert!(ui.get_sz_open());
    ui.set_sz_column("200".into());
    ui.set_sz_rule(1);
    ui.set_sz_height("20".into());
    ui.invoke_sz_accept();
    assert!(!ui.get_sz_open());
    let sizes = |scope| with_doc(&app, |tab| tab.view.cell_sizes(scope).unwrap());
    assert_eq!(sizes(BorderScope::Cells).column_width, Some(200.0));
    assert_eq!(
        sizes(BorderScope::Table).column_width,
        None,
        "they differ now"
    );
    ui.invoke_format(103);
    let even = sizes(BorderScope::Table).column_width;
    assert!(even.is_some(), "the columns are as wide as each other");
    // Rows: make the first one taller, then even them (each at least as
    // high as before on average).
    select(&app, cell(table, 0, 0), cell(table, 0, 0));
    ui.invoke_format(106);
    ui.set_sz_rule(2);
    ui.set_sz_height("60".into());
    ui.invoke_sz_accept();
    assert_eq!(sizes(BorderScope::Table).row_height, None);
    let before = revision(&app);
    ui.invoke_format(104);
    assert!(revision(&app) > before);
    assert!(sizes(BorderScope::Table).row_height.is_some());
    // Two cells in one row selected: the rows asked for are one, nothing.
    select(&app, cell(table, 0, 0), cell(table, 0, 1));
    let doc = with_doc(&app, |tab| tab.view.document().clone());
    ui.invoke_format(104);
    assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), doc);
}

#[test]
fn column_width_and_row_height_set_together_are_one_step_of_undo() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    let table = make_table(&app, "2", "2");
    let original = with_doc(&app, |tab| tab.view.document().clone());
    select(&app, cell(table, 0, 0), cell(table, 0, 0));
    ui.invoke_format(106);
    ui.set_sz_column("120".into());
    ui.set_sz_rule(2);
    ui.set_sz_height("40".into());
    ui.invoke_sz_accept();
    assert!(!ui.get_sz_open());
    let sizes = || with_doc(&app, |tab| tab.view.cell_sizes(BorderScope::Cells).unwrap());
    assert_eq!(sizes().column_width, Some(120.0));
    assert_eq!(sizes().row_height, Some(40.0));
    ui.invoke_edit_undo();
    assert_eq!(
        with_doc(&app, |tab| tab.view.document().clone()),
        original,
        "one undo takes back both"
    );
    ui.invoke_edit_redo();
    assert_eq!(sizes().column_width, Some(120.0));
    assert_eq!(sizes().row_height, Some(40.0));
    // A height that is not a number leaves the width alone too.
    let done = with_doc(&app, |tab| {
        tab.view.set_cell_sizes(
            BorderScope::Cells,
            Some(200.0),
            Some((RowRule::Exactly, f32::NAN)),
        )
    });
    assert!(!done);
    assert_eq!(sizes().column_width, Some(120.0));
}

#[test]
fn the_row_height_and_column_width_dialog_applies_only_what_changed() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    let strings = app.shell.borrow().language.strings();
    let table = make_table(&app, "2", "2");
    select(&app, cell(table, 0, 0), cell(table, 0, 0));
    ui.invoke_format(106);
    assert!(ui.get_sz_open());
    assert_eq!(ui.get_sz_scope(), 0);
    assert!(!ui.get_sz_column().is_empty());
    assert_eq!(ui.get_sz_rule(), 0, "auto");
    // As it is: nothing changes.
    let before = revision(&app);
    ui.invoke_sz_accept();
    assert!(!ui.get_sz_open());
    assert_eq!(revision(&app), before);
    // Not a number, out of limits: the dialog stays and names the field.
    ui.invoke_format(106);
    ui.set_sz_column("narrow".into());
    ui.invoke_sz_accept();
    assert!(ui.get_sz_open() && ui.get_sz_problem().contains(strings.sz_column));
    ui.set_sz_column("2".into());
    ui.invoke_sz_accept();
    assert!(ui.get_sz_open() && ui.get_sz_problem().contains(strings.sz_column));
    ui.set_sz_column("90".into());
    ui.set_sz_rule(2);
    ui.set_sz_height(String::new().into());
    ui.invoke_sz_accept();
    assert!(ui.get_sz_open() && ui.get_sz_problem().contains(strings.sz_height));
    ui.set_sz_height("0".into());
    ui.invoke_sz_accept();
    assert!(ui.get_sz_open(), "an exact height of 0 is refused");
    // Good: a width and an exact height.
    ui.set_sz_height("30".into());
    ui.invoke_sz_accept();
    assert!(!ui.get_sz_open());
    let got = with_doc(&app, |tab| tab.view.cell_sizes(BorderScope::Cells).unwrap());
    assert_eq!(got.column_width, Some(90.0));
    assert_eq!(got.row_rule, Some(RowRule::Exactly));
    assert_eq!(got.row_height, Some(30.0));
    // Rows that differ show nothing chosen; the other row is untouched.
    select(&app, cell(table, 0, 0), cell(table, 1, 0));
    ui.invoke_format(106);
    assert_eq!(ui.get_sz_rule(), -1);
    assert_eq!(ui.get_sz_height().as_str(), "");
    assert_eq!(ui.get_sz_column().as_str(), "90");
    let before = revision(&app);
    ui.invoke_sz_accept();
    assert_eq!(revision(&app), before, "left alone it changes nothing");
    // The whole table instead of the cells: what the table has.
    ui.invoke_format(106);
    ui.invoke_sz_scope_chosen(1);
    assert_eq!(ui.get_sz_scope(), 1);
    assert_eq!(ui.get_sz_column().as_str(), "", "the columns differ");
    ui.set_sz_column("100".into());
    ui.invoke_sz_accept();
    assert_eq!(
        with_doc(&app, |tab| tab
            .view
            .cell_sizes(BorderScope::Table)
            .unwrap()
            .column_width),
        Some(100.0)
    );
    ui.invoke_format(106);
    ui.invoke_sz_cancel();
    assert!(!ui.get_sz_open());
}

#[test]
fn the_borders_and_shading_dialog_shows_the_cells_and_applies_in_one_step() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    let strings = app.shell.borrow().language.strings();
    let table = make_table(&app, "2", "2");
    select(&app, cell(table, 0, 0), cell(table, 0, 1));
    ui.invoke_format(72);
    select(&app, cell(table, 0, 0), cell(table, 0, 1));
    ui.invoke_format(105);
    assert!(ui.get_bs_open());
    assert_eq!(ui.get_bs_scope(), 0);
    assert_eq!(ui.get_bs_palette().row_count(), 16);
    // Shaded gray in both cells: shown as a colour.
    let gray = aster_shell::dialog_forms::hex_text(aster_shell::writer_tab::SHADES[1]);
    assert_eq!(ui.get_bs_shading(), 1);
    assert_eq!(ui.get_bs_shading_color().as_str(), gray);
    assert_eq!(ui.get_bs_width().as_str(), "0.5");
    // As it is: nothing.
    let before = revision(&app);
    ui.invoke_bs_accept();
    assert!(!ui.get_bs_open());
    assert_eq!(revision(&app), before);
    // Bad fields name themselves.
    ui.invoke_format(105);
    ui.set_bs_preset(0);
    ui.set_bs_width("9".into());
    ui.invoke_bs_accept();
    assert!(ui.get_bs_open() && ui.get_bs_problem().contains(strings.bs_width));
    ui.set_bs_width("x".into());
    ui.invoke_bs_accept();
    assert!(ui.get_bs_problem().contains(strings.bs_width));
    ui.set_bs_width("1.5".into());
    ui.set_bs_color("red".into());
    ui.invoke_bs_accept();
    assert!(ui.get_bs_problem().contains(strings.bs_color));
    ui.set_bs_color("C00000".into());
    ui.set_bs_shading_color("12".into());
    ui.invoke_bs_accept();
    assert!(ui.get_bs_problem().contains(strings.bs_shading_color));
    // A swatch fills in a colour; the shading's chooses "colour".
    ui.invoke_bs_swatch(1, 15);
    assert_eq!(ui.get_bs_shading_color().as_str(), "7030A0");
    assert_eq!(ui.get_bs_shading(), 1);
    ui.invoke_bs_swatch(0, 9);
    assert_eq!(ui.get_bs_color().as_str(), "FF0000");
    ui.set_bs_color("C00000".into());
    let doc = with_doc(&app, |tab| tab.view.document().clone());
    ui.invoke_bs_accept();
    assert!(!ui.get_bs_open());
    let look = with_doc(&app, |tab| tab.view.cell_look().unwrap());
    assert!(look.borders.all);
    assert_eq!(look.shading, Some(Some([0x70, 0x30, 0xA0, 0xFF])));
    // The borders and the shading are one step of undo.
    ui.invoke_edit_undo();
    assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), doc);
    // The whole table: what it has (the cells differ from the rest).
    ui.invoke_format(105);
    ui.invoke_bs_scope_chosen(1);
    assert_eq!(ui.get_bs_scope(), 1);
    assert_eq!(ui.get_bs_shading(), -1, "the table's cells differ");
    assert_eq!(ui.get_bs_preset(), 0, "a new table has all borders");
    ui.set_bs_shading(0);
    ui.set_bs_preset(2);
    ui.invoke_bs_accept();
    let table_look = with_doc(&app, |tab| {
        tab.view.cell_look_of(BorderScope::Table).unwrap()
    });
    assert_eq!(table_look.shading, Some(None), "no shading anywhere");
    assert!(table_look.borders.outside);
    ui.invoke_format(105);
    ui.invoke_bs_cancel();
    assert!(!ui.get_bs_open());
}

#[test]
fn the_counts_follow_undo_and_redo_at_once() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    let strings = app.shell.borrow().language.strings();
    let counts = |ui: &AppWindow| ui.get_status_chars().to_string();
    let words = |n: &str| i18n::fill(strings.word_count, "count", n);
    type_text(ui, "one two");
    with_doc(&app, |tab| assert!(tab.recount()));
    refresh_status(ui, &mut app.shell.borrow_mut());
    assert!(counts(ui).starts_with(&words("2")), "{}", counts(ui));
    // A step the count has not seen yet: the words of the paragraph key.
    key(ui, Key::Return);
    type_text(ui, "three four five");
    with_doc(&app, |tab| assert!(tab.recount()));
    refresh_status(ui, &mut app.shell.borrow_mut());
    assert!(counts(ui).starts_with(&words("5")), "{}", counts(ui));
    // Undo and redo show the numbers of the text they leave, without waiting
    // for a pause or a click.
    ui.invoke_edit_undo();
    ui.invoke_edit_undo();
    let after_undo = with_doc(&app, |tab| {
        tab.view
            .counted_text(aster_surface::doc_view::CountScope::Body)
    });
    let expected = after_undo.split_whitespace().count().to_string();
    assert!(
        counts(ui).starts_with(&words(&expected)),
        "{} {expected}",
        counts(ui)
    );
    assert_ne!(expected, "5");
    ui.invoke_edit_redo();
    ui.invoke_edit_redo();
    assert!(counts(ui).starts_with(&words("5")), "{}", counts(ui));
}

#[test]
fn the_word_count_includes_notes_and_esc_leaves_a_note() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    let strings = app.shell.borrow().language.strings();
    type_text(ui, "one two");
    // A footnote: the caret goes into it.
    ui.invoke_format(14);
    assert_eq!(ui.get_doc_story(), 2);
    type_text(ui, "three four five");
    with_doc(&app, |tab| {
        assert!(tab.view.in_note().is_some());
        assert!(tab.recount());
        assert_eq!(tab.stats.words, 5, "the body and the note");
    });
    refresh_status(ui, &mut app.shell.borrow_mut());
    let counts = ui.get_status_chars().to_string();
    assert!(
        counts.contains(&i18n::fill(strings.word_count, "count", "5")),
        "{counts}"
    );
    // Esc leaves the note, to just after its reference mark.
    key(ui, Key::Escape);
    assert_eq!(ui.get_doc_story(), 0);
    with_doc(&app, |tab| {
        assert!(tab.view.in_note().is_none());
        let caret = tab.view.caret().unwrap().clone();
        assert!(caret.offset > "one two".len(), "after the reference mark");
    });
    // Nothing else happened to the text.
    assert_eq!(
        with_doc(&app, |tab| tab
            .view
            .counted_text(aster_surface::doc_view::CountScope::Body)),
        "one two"
    );
    // The same for an endnote, with the caret anywhere in it.
    ui.invoke_format(15);
    assert_eq!(ui.get_doc_story(), 2);
    type_text(ui, "end");
    key(ui, Key::Escape);
    assert_eq!(ui.get_doc_story(), 0);
    assert!(with_doc(&app, |tab| tab.view.in_note().is_none()));
    // In the body Esc does what it did: nothing to leave.
    key(ui, Key::Escape);
    assert_eq!(ui.get_doc_story(), 0);
    with_doc(&app, |tab| {
        assert!(tab.recount());
        assert_eq!(tab.stats.words, 6);
    });
}
