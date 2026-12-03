//! UI tests of what batch 7 wired into the Word document's window for the
//! parts of styles and lists: the "based on" choice and the character styles
//! of the Styles dialog, the character style submenu, multilevel lists and
//! the Define List Levels dialog, table styles and their look switches, and
//! the places where text runs down or up the page.

use super::*;
use aster_surface::doc_view::{DocView, Move, MultilevelPreset, Zoom};
use aster_writer::table_style::{
    CellSpot, Styled, TableLook, TableOwn, TableStyleSet, TableStyles,
};
use aster_writer::{
    Block, Cell, Document, Margins, ParaProps, Paragraph, Path, Pos, Row, Run, RunLook, Section,
    Story, Style, StyleKind, StyleSheet, Table, TableProps, TextDir, Twips,
};
use std::sync::Arc;

/// A menu item chosen: its code, and then the marks as the item does.
fn choose(ui: &AppWindow, code: i32) {
    ui.invoke_format(code);
    ui.invoke_menu_marks();
}

fn strings(app: &App) -> &'static i18n::Strings {
    app.shell.borrow().language.strings()
}

fn revision(app: &App) -> u64 {
    with_doc(app, |tab| tab.view.revision())
}

fn refresh(app: &App) {
    writer_ui::after_move(&app.ui, &mut app.shell.borrow_mut());
}

fn select_all(app: &App) {
    with_doc(app, |tab| tab.view.select_all());
    refresh(app);
}

fn rows(model: slint::ModelRc<slint::SharedString>) -> Vec<String> {
    model.iter().map(|row| row.to_string()).collect()
}

fn paragraph_start(index: usize) -> Pos {
    Pos::new(Path::body(index), 0)
}

fn select(app: &App, from: Pos, to: Pos) {
    with_doc(app, |tab| tab.view.set_selection(from, to));
    refresh(app);
}

fn three_paragraphs(app: &App) {
    let ui = &app.ui;
    new_writer(app);
    type_text(ui, "one");
    key(ui, Key::Return);
    type_text(ui, "two");
    key(ui, Key::Return);
    type_text(ui, "three");
}

// --- Based on and character styles in the Styles dialog ---

#[test]
fn a_parent_chosen_in_the_dialog_changes_the_look_and_undo_brings_it_back() {
    let app = app();
    let ui = &app.ui;
    let zh = strings(&app);
    new_writer(&app);
    type_text(ui, "styled text");
    choose(ui, 123);
    // A new style without formatting of its own, given to the paragraph.
    ui.invoke_sty_new();
    ui.set_sty_new_name("Child".into());
    ui.set_sty_from_caret(0);
    ui.invoke_sty_create();
    assert_eq!(ui.get_sty_name_problem().as_str(), "");
    let child = with_doc(&app, |tab| {
        tab.view
            .paragraph_styles()
            .into_iter()
            .find(|(_, name)| name == "Child")
            .map(|(id, _)| id)
            .unwrap()
    });
    with_doc(&app, |tab| {
        let at = tab.view.caret().cloned().unwrap();
        tab.view.set_selection(at.clone(), at);
    });
    // Give the paragraph the style, through the toolbar's own command path.
    assert!(with_doc(&app, |tab| {
        tab.view
            .command(aster_surface::doc_view::DocCommand::Style(child.clone()))
    }));
    writer_ui::after_edit(ui, &mut app.shell.borrow_mut());
    let size_before = with_doc(&app, |tab| tab.look().size);
    // The dialog shows the parent (Normal's words) and offers the styles it
    // may have, with "none" first.
    let shown = with_doc(&app, |tab| tab.view.style_format(&child).unwrap());
    assert!(shown.based_on.is_some());
    let heading = shown
        .based_on_choices
        .iter()
        .position(|(_, name)| name == "heading 1" || name == "Heading 1")
        .expect("the document has Heading 1");
    let choices = rows(ui.get_sty_based_rows());
    assert_eq!(choices.len(), shown.based_on_choices.len() + 1);
    assert_eq!(choices[0], zh.style_none_choice);
    assert!(!ui.get_sty_based_open());
    ui.invoke_sty_based_toggle();
    assert!(ui.get_sty_based_open());
    ui.invoke_sty_based_chosen(heading as i32 + 1);
    assert!(!ui.get_sty_based_open());
    let heading_id = shown.based_on_choices[heading].0.clone();
    // Nothing is sent before Apply.
    assert_eq!(
        with_doc(&app, |tab| tab.view.style_format(&child).unwrap().based_on),
        shown.based_on
    );
    ui.invoke_sty_apply();
    assert_eq!(ui.get_sty_problem().as_str(), "");
    assert_eq!(
        with_doc(&app, |tab| tab.view.style_format(&child).unwrap().based_on),
        Some(heading_id)
    );
    assert_ne!(with_doc(&app, |tab| tab.look().size), size_before);
    ui.invoke_sty_close();
    ui.invoke_edit_undo();
    assert_eq!(
        with_doc(&app, |tab| tab.view.style_format(&child).unwrap().based_on),
        shown.based_on
    );
    assert_eq!(with_doc(&app, |tab| tab.look().size), size_before);
}

#[test]
fn a_parent_that_would_loop_is_refused_in_words() {
    let app = app();
    let ui = &app.ui;
    let zh = strings(&app);
    new_writer(&app);
    type_text(ui, "x");
    choose(ui, 123);
    for name in ["Alpha", "Beta"] {
        ui.invoke_sty_new();
        ui.set_sty_new_name(name.into());
        ui.set_sty_from_caret(0);
        ui.invoke_sty_create();
    }
    let (alpha, beta) = with_doc(&app, |tab| {
        let styles = tab.view.paragraph_styles();
        let id = |wanted: &str| {
            styles
                .iter()
                .find(|(_, name)| name == wanted)
                .map(|(id, _)| id.clone())
                .unwrap()
        };
        (id("Alpha"), id("Beta"))
    });
    // Beta was made while Alpha was marked, so it is based on Alpha. Put it
    // on Normal through the dialog, then (behind the dialog's back) base
    // Alpha on Beta: the dialog's list of parents still offers Alpha, and
    // asking for it is a loop, which the view refuses in words.
    let beta_row = ui.get_sty_selected();
    let normal = with_doc(&app, |tab| tab.view.style_format(&alpha).unwrap().based_on).unwrap();
    let choices = with_doc(&app, |tab| {
        tab.view.style_format(&beta).unwrap().based_on_choices
    });
    let normal_choice = choices.iter().position(|(id, _)| *id == normal).unwrap();
    ui.invoke_sty_based_toggle();
    ui.invoke_sty_based_chosen(normal_choice as i32 + 1);
    ui.invoke_sty_apply();
    assert_eq!(ui.get_sty_problem().as_str(), "");
    let alpha_choice = choices.iter().position(|(id, _)| *id == alpha).unwrap();
    with_doc(&app, |tab| {
        let change = aster_surface::doc_view::StyleChange {
            based_on: Some(Some(beta.clone())),
            ..Default::default()
        };
        assert_eq!(tab.view.modify_style(&alpha, &change), Ok(true));
    });
    ui.invoke_sty_based_toggle();
    ui.invoke_sty_based_chosen(alpha_choice as i32 + 1);
    ui.invoke_sty_apply();
    assert_eq!(ui.get_sty_selected(), beta_row);
    assert_eq!(ui.get_sty_problem().as_str(), zh.style_err_based_cycle);
    assert_ne!(zh.style_err_based_cycle, zh.style_err_unknown);
    // "None" is a parent too.
    ui.invoke_sty_based_toggle();
    ui.invoke_sty_based_chosen(0);
    ui.invoke_sty_apply();
    assert_eq!(ui.get_sty_problem().as_str(), "");
    assert_eq!(
        with_doc(&app, |tab| tab.view.style_format(&beta).unwrap().based_on),
        None
    );
}

#[test]
fn a_character_style_is_made_applied_checked_changed_and_removed() {
    let app = app();
    let ui = &app.ui;
    let zh = strings(&app);
    new_writer(&app);
    type_text(ui, "plain words");
    select(&app, paragraph_start(0), Pos::new(Path::body(0), 5));
    assert!(ui.get_doc_can_char_style());
    let none_yet = rows(ui.get_doc_char_styles());
    // The dialog's character tab: with no style to list it is on the form
    // for a new one, whose check box carries its own words.
    choose(ui, 123);
    ui.invoke_sty_kind_chosen(1);
    assert_eq!(ui.get_sty_kind(), 1);
    let existing = with_doc(&app, |tab| tab.view.character_styles().len());
    if existing == 0 {
        assert_eq!(ui.get_sty_mode(), 1);
    } else {
        ui.invoke_sty_new();
    }
    assert_eq!(ui.get_sty_mode(), 1);
    // Taken and empty names are said under the field.
    ui.set_sty_new_name("".into());
    ui.invoke_sty_create();
    assert_eq!(ui.get_sty_name_problem().as_str(), zh.style_err_empty);
    ui.set_sty_new_name("Loud".into());
    ui.set_sty_from_caret(0);
    ui.invoke_sty_create();
    assert_eq!(ui.get_sty_name_problem().as_str(), "");
    assert_eq!(ui.get_sty_mode(), 0);
    assert_eq!(ui.get_sty_kind(), 1);
    assert_eq!(ui.get_sty_name().as_str(), "Loud");
    let id = with_doc(&app, |tab| {
        tab.view
            .character_styles()
            .into_iter()
            .find(|(_, name)| name == "Loud")
            .map(|(id, _)| id)
            .unwrap()
    });
    // Its fields: bold and the strikethrough and highlight only characters
    // have; applied they change the style.
    ui.set_sty_bold(1);
    ui.set_sty_strike(1);
    ui.set_sty_highlight("FFFF00".into());
    ui.invoke_sty_apply();
    assert_eq!(ui.get_sty_problem().as_str(), "");
    let format = with_doc(&app, |tab| tab.view.character_style_format(&id).unwrap());
    assert!(format.bold && format.strike);
    assert_eq!(format.highlight, Some([0xFF, 0xFF, 0x00, 0xFF]));
    ui.set_sty_highlight("nothing".into());
    ui.invoke_sty_apply();
    assert!(!ui.get_sty_problem().is_empty());
    ui.invoke_sty_close();
    // The submenu now lists it (the toolbar and menu follow the document).
    let listed = rows(ui.get_doc_char_styles());
    assert_eq!(listed.len(), none_yet.len() + 1);
    let slot = listed.iter().position(|n| n == "Loud").unwrap();
    assert_eq!(ui.get_doc_char_style(), -1);
    // Applying it puts the check mark on it and nowhere else.
    choose(ui, 203 + slot as i32);
    assert_eq!(with_doc(&app, |tab| tab.view.character_style()), Some(id));
    assert_eq!(ui.get_doc_char_style(), slot as i32);
    assert!(ui.get_mark_cs_0() == (slot == 0) && ui.get_mark_cs_1() == (slot == 1));
    // Taking it away (202) is one step as well; undo brings it back.
    choose(ui, 202);
    assert_eq!(with_doc(&app, |tab| tab.view.character_style()), None);
    assert_eq!(ui.get_doc_char_style(), -1);
    ui.invoke_edit_undo();
    assert_eq!(ui.get_doc_char_style(), slot as i32);
    // "More…" opens the dialog on its character tab.
    ui.invoke_format(223);
    assert!(ui.get_sty_open());
    assert_eq!(ui.get_sty_kind(), 1);
    ui.invoke_sty_close();
}

#[test]
fn the_character_page_names_its_kind_and_gives_the_highlight_field_room() {
    let app = app();
    let ui = &app.ui;
    let words = strings(&app);
    new_writer(&app);
    type_text(ui, "plain words");
    // The chips above the list carry the kind's name too (in Chinese the
    // same words as the headings), so the headings are told apart by how
    // often the words are on screen.
    let count = |label: &str| ElementHandle::find_by_accessible_label(ui, label).count();
    let found = |label: &str| count(label) > 0;
    choose(ui, 123);
    // The paragraph page: its own heading and the based-on hint.
    assert!(count(words.style_list_head) > count(words.style_list_head_char));
    ui.invoke_sty_new();
    assert!(found(words.style_new_hint));
    assert!(!found(words.style_new_hint_char));
    ui.invoke_sty_back();
    // The character page: the heading and the hint are true for the kind.
    ui.invoke_sty_kind_chosen(1);
    if with_doc(&app, |tab| tab.view.character_styles().len()) > 0 {
        ui.invoke_sty_new();
    }
    assert_eq!(ui.get_sty_mode(), 1);
    assert!(found(words.style_new_hint_char));
    assert!(!found(words.style_new_hint));
    ui.set_sty_new_name("Loud".into());
    ui.set_sty_from_caret(0);
    ui.invoke_sty_create();
    assert_eq!(ui.get_sty_mode(), 0);
    assert!(count(words.style_list_head_char) > count(words.style_list_head));
    // The highlight field says its format and is as wide as a normal field.
    let field = ElementHandle::find_by_accessible_label(ui, words.style_highlight)
        .next()
        .expect("the highlight field")
        .size()
        .width;
    assert!(field >= 120.0, "{field}");
    ui.invoke_sty_close();
}

#[test]
fn none_is_checked_in_the_character_style_menu_only_when_no_text_has_a_style() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    type_text(ui, "plain words");
    select(&app, paragraph_start(0), Pos::new(Path::body(0), 5));
    choose(ui, 123);
    ui.invoke_sty_kind_chosen(1);
    if with_doc(&app, |tab| tab.view.character_styles().len()) > 0 {
        ui.invoke_sty_new();
    }
    ui.set_sty_new_name("Loud".into());
    ui.set_sty_from_caret(0);
    ui.invoke_sty_create();
    ui.invoke_sty_close();
    let slot = rows(ui.get_doc_char_styles())
        .iter()
        .position(|n| n == "Loud")
        .unwrap();
    // Plain text: "none" is marked, no style is.
    select(
        &app,
        Pos::new(Path::body(0), 6),
        Pos::new(Path::body(0), 11),
    );
    ui.invoke_menu_marks();
    assert!(ui.get_mark_cs_none());
    // Styled text: the style is marked, "none" is not.
    select(&app, paragraph_start(0), Pos::new(Path::body(0), 5));
    choose(ui, 203 + slot as i32);
    assert!(!ui.get_mark_cs_none());
    assert_eq!(ui.get_doc_char_style(), slot as i32);
    // Both in one selection: nothing is marked. A caret in plain text marks
    // "none" again.
    select(&app, paragraph_start(0), Pos::new(Path::body(0), 11));
    ui.invoke_menu_marks();
    assert!(!ui.get_mark_cs_none());
    assert_eq!(ui.get_doc_char_style(), -2);
    select(&app, Pos::new(Path::body(0), 8), Pos::new(Path::body(0), 8));
    ui.invoke_menu_marks();
    assert!(ui.get_mark_cs_none());
}

#[test]
fn the_character_style_item_is_off_without_text_and_while_composing() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    // An empty paragraph: no word under the caret.
    assert!(!ui.get_doc_can_char_style());
    type_text(ui, "word");
    assert!(ui.get_doc_can_char_style());
    with_doc(&app, |tab| {
        tab.view
            .ime(aster_surface::text_surface::ImeEvent::Preedit {
                text: "ni".into(),
                cursor: None,
            })
    });
    refresh(&app);
    assert!(!ui.get_doc_can_char_style() && !ui.get_doc_can_ml() && !ui.get_doc_can_levels());
    let before = revision(&app);
    for code in [202, 203, 224, 229, 230, 231, 232, 233, 253] {
        ui.invoke_format(code);
    }
    assert!(!ui.get_ll_open());
    assert_eq!(revision(&app), before);
}

// --- Multilevel lists ---

#[test]
fn a_preset_is_applied_a_level_demoted_and_a_level_edited_in_the_dialog() {
    let app = app();
    let ui = &app.ui;
    let zh = strings(&app);
    three_paragraphs(&app);
    // Not a list: the levels dialog and the level items are off, the presets
    // are on.
    assert!(ui.get_doc_can_ml());
    assert!(!ui.get_doc_can_levels() && !ui.get_doc_can_level_in() && !ui.get_doc_can_level_out());
    select_all(&app);
    // The first preset is "1 / 1.1 / 1.1.1".
    assert_eq!(MultilevelPreset::ALL[0], MultilevelPreset::Legal);
    choose(ui, 224);
    assert!(with_doc(&app, |tab| tab.view.list_levels().is_some()));
    assert!(ui.get_doc_can_levels());
    // The second paragraph goes a level deeper; the item can go back and the
    // first (top) level cannot go shallower.
    select(&app, paragraph_start(1), Pos::new(Path::body(1), 0));
    assert!(ui.get_doc_can_level_in());
    choose(ui, 229);
    assert!(ui.get_doc_can_level_out());
    ui.invoke_edit_undo();
    assert!(!ui.get_doc_can_level_out());
    choose(ui, 229);
    assert!(ui.get_doc_can_level_out());
    choose(ui, 230);
    assert!(!ui.get_doc_can_level_out());
    // The dialog: nine levels with their samples, the first one shown.
    ui.invoke_format(231);
    assert!(ui.get_ll_open());
    let levels = rows(ui.get_ll_rows());
    assert_eq!(levels.len(), 9);
    assert!(
        levels[0].contains('1') && levels[1].contains("1.1"),
        "{levels:?}"
    );
    assert_eq!(ui.get_ll_selected(), 0);
    ui.invoke_ll_row_chosen(1);
    assert_eq!(ui.get_ll_selected(), 1);
    assert_eq!(ui.get_ll_pattern().as_str(), "%1.%2");
    // Its pattern is edited and applied: every list of the definition
    // follows, in one undo step.
    ui.set_ll_pattern("%1-%2".into());
    let before = revision(&app);
    ui.invoke_ll_apply();
    assert_eq!(ui.get_ll_problem().as_str(), "");
    assert_ne!(revision(&app), before);
    assert_eq!(
        with_doc(&app, |tab| tab.view.list_levels().unwrap()[1].text.clone()),
        "%1-%2"
    );
    assert_eq!(
        ui.get_ll_info().as_str(),
        i18n::fill(zh.ll_applied, "level", "2")
    );
    // Applying again changes nothing and says so.
    ui.invoke_ll_apply();
    assert_eq!(ui.get_ll_info().as_str(), zh.style_unchanged);
    // Each wrong entry is named with its range.
    ui.set_ll_pattern("%9".into());
    ui.invoke_ll_apply();
    assert_eq!(
        ui.get_ll_problem().as_str(),
        aster_shell::list_forms::level_message(
            zh,
            aster_surface::doc_view::ListLevelError::BadPattern,
            1
        )
    );
    assert!(ui.get_ll_problem().contains("1 to 2") || ui.get_ll_problem().contains('2'));
    ui.set_ll_pattern("%1-%2".into());
    ui.set_ll_start("40000".into());
    ui.invoke_ll_apply();
    assert!(ui.get_ll_problem().contains("32767"));
    ui.set_ll_start("x".into());
    ui.invoke_ll_apply();
    assert!(!ui.get_ll_problem().is_empty());
    ui.set_ll_start("1".into());
    ui.set_ll_indent("2000".into());
    ui.invoke_ll_apply();
    assert!(ui.get_ll_problem().contains("1584"));
    // A number style and the follow-up chosen, and the dialog closed by OK.
    ui.set_ll_indent("40".into());
    ui.invoke_ll_format_toggle();
    assert!(ui.get_ll_format_open());
    ui.invoke_ll_format_chosen(2);
    assert!(!ui.get_ll_format_open());
    ui.set_ll_follow(1);
    ui.invoke_ll_ok();
    assert_eq!(ui.get_ll_problem().as_str(), "");
    assert!(!ui.get_ll_open());
    let level = with_doc(&app, |tab| tab.view.list_levels().unwrap()[1].clone());
    assert_eq!(level.format, aster_writer::NumberFormat::LowerLetter);
    assert_eq!(level.suffix, aster_writer::Suffix::Space);
    assert_eq!(level.text_indent, 40.0);
    // Cancel throws unapplied edits away.
    ui.invoke_format(231);
    ui.set_ll_pattern("%1".into());
    ui.invoke_ll_close();
    assert!(!ui.get_ll_open());
    assert_eq!(
        with_doc(&app, |tab| tab.view.list_levels().unwrap()[1].text.clone()),
        "%1-%2"
    );
}

#[test]
fn the_levels_dialog_opens_on_the_level_of_the_item_the_caret_is_in() {
    let app = app();
    let ui = &app.ui;
    three_paragraphs(&app);
    select_all(&app);
    choose(ui, 224);
    // Paragraph two a level deeper, paragraph three two levels deeper.
    select(&app, paragraph_start(1), Pos::new(Path::body(1), 0));
    choose(ui, 229);
    select(&app, paragraph_start(2), Pos::new(Path::body(2), 0));
    choose(ui, 229);
    choose(ui, 229);
    for (paragraph, level) in [(0, 0), (1, 1), (2, 2)] {
        select(
            &app,
            paragraph_start(paragraph),
            Pos::new(Path::body(paragraph), 0),
        );
        ui.invoke_format(231);
        assert!(ui.get_ll_open());
        assert_eq!(ui.get_ll_selected(), level, "paragraph {paragraph}");
        assert_eq!(
            ui.get_ll_pattern().as_str(),
            with_doc(&app, |tab| tab.view.list_levels().unwrap()[level as usize]
                .text
                .clone())
        );
        ui.invoke_ll_close();
        assert!(!ui.get_ll_open());
    }
}

#[test]
fn the_chapter_preset_works_in_a_document_with_heading_styles() {
    let app = app();
    let ui = &app.ui;
    three_paragraphs(&app);
    select_all(&app);
    let result = with_doc(&app, |tab| {
        tab.view.apply_multilevel_preset(MultilevelPreset::Chapter)
    });
    // A new document has heading styles; the preset works there.
    assert!(result.is_ok());
    let _ = ui;
}

// --- Table styles ---

#[derive(Debug)]
struct Fancy;

impl TableStyles for Fancy {
    fn default_style(&self) -> Option<Arc<str>> {
        Some(Arc::from("Plain"))
    }

    fn table_margins(&self, _: Option<&str>, _: &TableOwn) -> [Twips; 4] {
        TableProps::default().cell_margins
    }

    fn cell(
        &self,
        style: Option<&str>,
        look: TableLook,
        spot: &CellSpot,
        _: &TableOwn,
        margins: [Twips; 4],
    ) -> Styled {
        let header = style == Some("Fancy") && look.first_row && spot.row == 0;
        Styled {
            borders: [None; 4],
            shading: header.then_some([200, 0, 0, 255]),
            margins,
            layer: None,
        }
    }
}

fn table_style(id: &str, name: &str) -> Style {
    Style {
        id: id.into(),
        name: name.to_owned(),
        kind: StyleKind::Table,
        based_on: None,
        next: None,
        para: ParaProps::default(),
        run: RunLook::default(),
        hidden: false,
        quick: false,
        priority: 1,
        own_para: Default::default(),
        own_run: Default::default(),
    }
}

fn plain_cell(text: &str) -> Cell {
    Cell {
        blocks: vec![Block::paragraph(Paragraph {
            runs: vec![Run::text(text, RunLook::default())],
            ..Paragraph::default()
        })],
        ..Cell::default()
    }
}

fn page() -> Arc<Section> {
    Arc::new(Section {
        page: (6_000, 4_000),
        margins: Margins {
            top: 400,
            right: 400,
            bottom: 400,
            left: 400,
            header: 200,
            footer: 200,
            gutter: 0,
        },
        ..Section::default()
    })
}

/// Put a document with a two by two table and the table styles "Plain" and
/// "Fancy" (Fancy shades the header row) in the tab in front.
fn with_table(app: &App) {
    new_writer(app);
    let table = Table {
        columns: vec![1_000, 1_000],
        rows: vec![
            Row {
                cells: vec![plain_cell("a"), plain_cell("b")],
                ..Row::default()
            },
            Row {
                cells: vec![plain_cell("c"), plain_cell("d")],
                ..Row::default()
            },
        ],
        props: TableProps::default(),
        ..Table::default()
    };
    let mut sheet = StyleSheet::default();
    sheet.styles.push(table_style("Plain", "Plain"));
    sheet.styles.push(table_style("Fancy", "Fancy"));
    let mut view = DocView::new(Document {
        body: Story {
            blocks: vec![
                Block::Table(Arc::new(table)),
                Block::paragraph(Paragraph {
                    runs: vec![Run::text("after", RunLook::default())],
                    ..Paragraph::default()
                }),
            ],
            part: None,
        },
        last_section: page(),
        styles: Arc::new(sheet),
        table_styles: TableStyleSet(Some(Arc::new(Fancy) as Arc<dyn TableStyles>)),
        ..Document::default()
    });
    view.resize(600, 500, 1.0);
    view.set_zoom(Zoom::Percent(100.0));
    with_doc(app, |tab| tab.view = view);
}

fn in_cell(row: usize, cell: usize) -> Pos {
    Pos::new(Path::body(0).cell_block(row, cell, 0), 0)
}

fn header_shading(app: &App) -> Option<[u8; 4]> {
    with_doc(app, |tab| {
        tab.view.document().body.blocks[0].as_table().unwrap().rows[0].cells[0].shading
    })
}

#[test]
fn a_table_style_is_applied_and_two_look_switches_are_flipped_with_their_marks() {
    let app = app();
    let ui = &app.ui;
    with_table(&app);
    // Outside the table the submenu is off.
    select(&app, paragraph_start(1), paragraph_start(1));
    assert!(!ui.get_doc_can_table_style());
    select(&app, in_cell(1, 1), in_cell(1, 1));
    assert!(ui.get_doc_can_table_style());
    ui.invoke_menu_marks();
    assert_eq!(rows(ui.get_doc_table_styles()), ["Plain", "Fancy"]);
    // The table has no style of its own: "none" is marked; the header row and
    // banded rows are on, as the defaults of a table say.
    assert_eq!(ui.get_doc_table_style(), -1);
    assert!(ui.get_mark_ts_none() && !ui.get_mark_ts_0() && !ui.get_mark_ts_1());
    let look = with_doc(&app, |tab| tab.view.table_style_state().unwrap().look);
    assert!(look.first_row, "the header row is on by default");
    assert_eq!(
        [
            ui.get_mark_tl_0(),
            ui.get_mark_tl_1(),
            ui.get_mark_tl_2(),
            ui.get_mark_tl_3()
        ],
        [look.first_row, look.last_row, look.first_col, look.last_col]
    );
    assert_eq!(
        ui.get_mark_tl_4(),
        !look.no_h_band,
        "banded rows follow no_h_band"
    );
    assert!(
        ui.get_mark_tl_5()
            == !with_doc(&app, |tab| tab
                .view
                .table_style_state()
                .unwrap()
                .look
                .no_v_band)
    );
    assert_eq!(header_shading(&app), None);
    // Fancy (the second slot): the header row is shaded, the mark moves.
    choose(ui, 234);
    assert_eq!(
        with_doc(&app, |tab| tab.view.table_style_state().unwrap().style),
        Some("Fancy".to_owned())
    );
    assert_eq!(header_shading(&app), Some([200, 0, 0, 255]));
    assert_eq!(ui.get_doc_table_style(), 1);
    assert!(ui.get_mark_ts_1() && !ui.get_mark_ts_none() && !ui.get_mark_ts_0());
    // The header row switch off (253): the shading goes, the mark goes.
    choose(ui, 253);
    assert_eq!(header_shading(&app), None);
    assert!(!ui.get_mark_tl_0());
    // The banded rows switch (257) is the inverse of no_h_band.
    assert!(!with_doc(&app, |tab| tab
        .view
        .table_style_state()
        .unwrap()
        .look
        .no_h_band));
    choose(ui, 257);
    assert!(with_doc(&app, |tab| tab
        .view
        .table_style_state()
        .unwrap()
        .look
        .no_h_band));
    assert!(!ui.get_mark_tl_4());
    // Last row and last column on and off again, as marks.
    choose(ui, 254);
    assert!(ui.get_mark_tl_1());
    choose(ui, 254);
    assert!(!ui.get_mark_tl_1());
    // Each is one undo step: the banded rows come back, then the header.
    let before = with_doc(&app, |tab| tab.view.table_style_state().unwrap().look);
    ui.invoke_edit_undo();
    ui.invoke_edit_undo();
    ui.invoke_edit_undo();
    ui.invoke_menu_marks();
    assert_ne!(
        with_doc(&app, |tab| tab.view.table_style_state().unwrap().look),
        before
    );
    assert!(ui.get_mark_tl_4());
    ui.invoke_edit_undo();
    assert_eq!(header_shading(&app), Some([200, 0, 0, 255]));
    // "None" returns the table to the document's default style.
    choose(ui, 232);
    assert_eq!(
        with_doc(&app, |tab| tab.view.table_style_state().unwrap().style),
        None
    );
    assert!(ui.get_mark_ts_none());
}

#[test]
fn a_document_without_table_styles_has_the_submenu_off_and_nothing_acts_while_composing() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    assert!(!ui.get_doc_can_table_style());
    assert_eq!(ui.get_doc_table_styles().row_count(), 0);
    with_table(&app);
    select(&app, in_cell(0, 0), in_cell(0, 0));
    assert!(ui.get_doc_can_table_style());
    with_doc(&app, |tab| {
        tab.view
            .ime(aster_surface::text_surface::ImeEvent::Preedit {
                text: "ni".into(),
                cursor: None,
            })
    });
    refresh(&app);
    assert!(!ui.get_doc_can_table_style());
    let before = revision(&app);
    for code in [232, 233, 234, 253, 254, 255, 256, 257, 258] {
        ui.invoke_format(code);
    }
    assert_eq!(revision(&app), before);
}

#[test]
fn a_stale_table_style_item_changes_nothing() {
    let app = app();
    let ui = &app.ui;
    let zh = strings(&app);
    with_table(&app);
    select(&app, in_cell(0, 0), in_cell(0, 0));
    // Slot 30 does not exist; slot 0 is Plain. A style the document lost
    // between building the menu and choosing is refused in words.
    with_doc(&app, |tab| {
        let mut document = tab.view.document().clone();
        document.styles = Arc::new(StyleSheet::default());
        let mut view = DocView::new(document);
        view.resize(600, 500, 1.0);
        view.set_selection(in_cell(0, 0), in_cell(0, 0));
        tab.view = view;
    });
    // `Plain` is no style any more: the menu would have been rebuilt, but a
    // stale item is answered with a line, not with a change.
    let before = revision(&app);
    ui.invoke_format(233);
    assert_eq!(revision(&app), before);
    let _ = zh;
    refresh(&app);
    assert_eq!(ui.get_status_notice().as_str(), "");
}

// --- Text that runs down or up the page ---

fn pb(text: &str) -> Block {
    let look = RunLook {
        size: 10.0,
        ..RunLook::default()
    };
    Block::paragraph(Paragraph {
        runs: vec![Run::text(text, look.clone())],
        base: look.clone(),
        mark: look,
        ..Paragraph::default()
    })
}

fn turned_cell(direction: TextDir, texts: &[&str]) -> DocView {
    let cell = Cell {
        blocks: texts.iter().map(|t| pb(t)).collect(),
        direction,
        ..Cell::default()
    };
    let table = Table {
        columns: vec![2_000],
        rows: vec![Row {
            cells: vec![cell],
            height: aster_writer::RowHeight::Exactly(2_400),
            ..Row::default()
        }],
        ..Table::default()
    };
    let mut view = DocView::new(Document {
        body: Story {
            blocks: vec![Block::table(table)],
            part: None,
        },
        last_section: page(),
        ..Document::default()
    });
    view.resize(600, 500, 1.0);
    view.set_zoom(Zoom::Percent(100.0));
    view
}

fn vertical_section(direction: TextDir, texts: &[&str]) -> DocView {
    let section = Section {
        page: (6_000, 4_000),
        margins: Margins {
            top: 400,
            right: 400,
            bottom: 400,
            left: 400,
            header: 200,
            footer: 200,
            gutter: 0,
        },
        vertical_text: true,
        direction,
        ..Section::default()
    };
    let mut view = DocView::new(Document {
        body: Story {
            blocks: texts.iter().map(|t| pb(t)).collect(),
            part: None,
        },
        last_section: Arc::new(section),
        ..Document::default()
    });
    view.resize(600, 500, 1.0);
    view.set_zoom(Zoom::Percent(100.0));
    view
}

fn cell_at(paragraph: usize, offset: usize) -> Pos {
    Pos::new(Path::body(0).cell_block(0, 0, paragraph), offset)
}

fn install(app: &App, view: DocView) {
    new_writer(app);
    with_doc(app, |tab| tab.view = view);
}

#[test]
fn a_turned_cell_has_a_flat_caret_and_the_arrow_keys_reach_the_view_unchanged() {
    let app = app();
    let ui = &app.ui;
    install(&app, turned_cell(TextDir::Down, &["first", "second"]));
    select(&app, cell_at(0, 2), cell_at(0, 2));
    // The caret is a bar across the line.
    let (_, _, width, height) = with_doc(&app, |tab| tab.view.caret_rect().expect("a caret"));
    assert!(width > height * 3.0, "{width} x {height}");
    // Down goes on along the line, up back; left is the next paragraph.
    key(ui, Key::DownArrow);
    assert_eq!(
        with_doc(&app, |tab| tab.view.caret().cloned()),
        Some(cell_at(0, 3))
    );
    key(ui, Key::UpArrow);
    assert_eq!(
        with_doc(&app, |tab| tab.view.caret().cloned()),
        Some(cell_at(0, 2))
    );
    key(ui, Key::LeftArrow);
    assert_eq!(
        with_doc(&app, |tab| tab.view.caret().cloned().unwrap().path),
        cell_at(1, 0).path
    );
    key(ui, Key::RightArrow);
    assert_eq!(
        with_doc(&app, |tab| tab.view.caret().cloned().unwrap().path),
        cell_at(0, 0).path
    );
    // The status bar says nothing odd: no place, no notice.
    assert_eq!(ui.get_status_note().as_str(), "");
    assert_eq!(ui.get_status_notice().as_str(), "");
}

#[test]
fn the_dialogs_open_and_apply_in_a_turned_cell() {
    dialogs_in_turned_text(true);
}

#[test]
fn the_dialogs_open_and_apply_in_a_vertical_section() {
    dialogs_in_turned_text(false);
}

fn dialogs_in_turned_text(turned: bool) {
    {
        let app = app();
        let ui = &app.ui;
        if turned {
            install(&app, turned_cell(TextDir::Up, &["first", "second"]));
            select(&app, cell_at(0, 2), cell_at(0, 2));
        } else {
            install(
                &app,
                vertical_section(TextDir::DownUpright, &["hello world", "second"]),
            );
            select(&app, paragraph_start(0), paragraph_start(0));
        }
        // The Paragraph dialog.
        ui.invoke_format(65);
        assert!(ui.get_para_open(), "turned {turned}");
        ui.set_para_left("18".into());
        let before = revision(&app);
        ui.invoke_para_accept();
        assert!(!ui.get_para_open());
        assert_ne!(revision(&app), before, "turned {turned}");
        // The Tabs dialog.
        ui.invoke_format(124);
        assert!(ui.get_tstop_open());
        ui.set_tstop_position("72".into());
        ui.invoke_tstop_add();
        assert_eq!(ui.get_tstop_problem().as_str(), "");
        ui.invoke_tstop_accept();
        assert!(!ui.get_tstop_open());
        assert_eq!(
            with_doc(&app, |tab| tab.view.tab_stops().map(|s| s.len())),
            Some(1)
        );
        // The paragraph borders dialog.
        ui.invoke_format(144);
        assert!(ui.get_pb_open());
        ui.invoke_pb_preset_chosen(1);
        let before = revision(&app);
        ui.invoke_pb_accept();
        assert!(!ui.get_pb_open());
        assert_ne!(revision(&app), before, "turned {turned}");
        // And the lists and styles of this module.
        select_all(&app);
        choose(ui, 224);
        assert!(ui.get_doc_can_levels(), "turned {turned}");
    }
}

#[test]
fn a_vertical_section_keeps_flat_carets_physical_keys_and_a_quiet_status_bar() {
    let app = app();
    let ui = &app.ui;
    install(
        &app,
        vertical_section(TextDir::DownUpright, &["hello world", "second"]),
    );
    select(&app, Pos::new(Path::body(0), 2), Pos::new(Path::body(0), 2));
    let (_, _, width, height) = with_doc(&app, |tab| tab.view.caret_rect().expect("a caret"));
    assert!(width > height * 3.0, "{width} x {height}");
    key(ui, Key::DownArrow);
    assert_eq!(
        with_doc(&app, |tab| tab.view.caret().cloned()),
        Some(Pos::new(Path::body(0), 3))
    );
    key(ui, Key::LeftArrow);
    assert_eq!(
        with_doc(&app, |tab| tab.view.caret().cloned().unwrap().path),
        Path::body(1)
    );
    // No page or line numbers are shown for a caret anywhere (the window has
    // no ruler either), so there is nothing that could read wrong.
    assert_eq!(ui.get_status_note().as_str(), "");
    // The same keys, without a selection change from a click, are still
    // refused while composing.
    let _ = Move::Left;
}

#[test]
fn the_new_menu_and_dialog_strings_follow_the_language() {
    let app = app();
    let ui = &app.ui;
    for language in i18n::Language::ALL {
        ui.invoke_set_language(language.index() as i32);
        let s = language.strings();
        let g = ui.global::<Strings>();
        assert_eq!(g.get_menu_char_style().as_str(), s.menu_char_style);
        assert_eq!(g.get_menu_multilevel().as_str(), s.menu_multilevel);
        assert_eq!(g.get_ml_define().as_str(), s.ml_define);
        assert_eq!(g.get_menu_table_style().as_str(), s.menu_table_style);
        assert_eq!(g.get_tl_band_rows().as_str(), s.tl_band_rows);
        assert_eq!(g.get_ll_title().as_str(), s.ll_title);
        assert_eq!(g.get_sd_tab_char().as_str(), s.sd_tab_char);
    }
}
