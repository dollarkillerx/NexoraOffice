//! UI tests of what batch 6 wired into the Word document's window: the
//! header and footer options, page numbers, the page setup switches, tables
//! of contents, bookmarks and links inside the document.

use super::*;
use aster_surface::doc_view::{HeaderFooterOptions, Move};
use aster_writer::{MarginalKind, MarginalSlot};

fn options(app: &App) -> HeaderFooterOptions {
    with_doc(app, |tab| tab.view.header_footer_options().unwrap())
}

fn revision(app: &App) -> u64 {
    with_doc(app, |tab| tab.view.revision())
}

/// The status bar's note about where the caret is.
fn note(ui: &AppWindow) -> String {
    ui.get_status_note().to_string()
}

/// A menu item chosen: its code, and then the marks as the item does.
fn choose(ui: &AppWindow, code: i32) {
    ui.invoke_format(code);
    ui.invoke_menu_marks();
}

/// The caret moved as a key would move it, and the window told.
fn move_caret(app: &App, movement: Move) {
    with_doc(app, |tab| tab.view.move_caret(movement, false));
    writer_ui::after_move(&app.ui, &mut app.shell.borrow_mut());
}

#[test]
fn the_header_footer_menu_switches_a_first_page_and_odd_even_pages() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    type_text(ui, "body");
    // In the body the two switches can be used, the others cannot.
    assert!(ui.get_doc_can_hf_title_page() && ui.get_doc_can_hf_odd_even());
    assert!(!ui.get_doc_can_hf_link());
    assert!(!ui.get_doc_can_remove_header() && !ui.get_doc_can_remove_footer());
    assert!(!ui.get_mark_hf_title_page() && !ui.get_mark_hf_odd_even());
    // First page different: one step, shown by the check mark.
    let before = revision(&app);
    choose(ui, 110);
    assert!(options(&app).title_page && ui.get_doc_hf_title_page());
    assert!(ui.get_mark_hf_title_page() && !ui.get_mark_hf_odd_even());
    assert!(revision(&app) > before);
    choose(ui, 111);
    assert!(options(&app).odd_even && ui.get_mark_hf_odd_even());
    // The status bar names the strip: this page is the first.
    ui.invoke_format(40);
    type_text(ui, "H");
    let zh = i18n::Language::ZhHans.strings();
    assert_eq!(note(ui), zh.story_header_first);
    // The first page's header can be taken out, and the removal undone.
    assert!(ui.get_doc_can_remove_header());
    ui.invoke_format(113);
    assert!(!ui.get_doc_can_remove_header());
    ui.invoke_edit_undo();
    assert!(ui.get_doc_can_remove_header());
    // The switch can be undone from inside the strip: the ordinary header
    // is shown then, and it is blank.
    choose(ui, 110);
    assert!(!options(&app).title_page && !ui.get_mark_hf_title_page());
    assert_eq!(note(ui), zh.story_header);
    assert!(!ui.get_doc_can_remove_header());
    ui.invoke_edit_undo();
    assert_eq!(note(ui), zh.story_header_first);
    // The footer: its own removal item.
    ui.invoke_format(41);
    type_text(ui, "F");
    assert_eq!(note(ui), zh.story_footer_first);
    assert!(ui.get_doc_can_remove_footer());
    ui.invoke_format(114);
    assert!(!ui.get_doc_can_remove_footer());
    // The same words in another language.
    ui.invoke_set_language(i18n::Language::En.index() as i32);
    ui.invoke_format(40);
    assert_eq!(note(ui), i18n::Language::En.strings().story_header_first);
}

#[test]
fn a_header_of_a_later_section_says_which_section_and_whether_it_is_linked() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    type_text(ui, "one");
    ui.invoke_format(40);
    type_text(ui, "H");
    ui.invoke_format(42);
    move_caret(&app, Move::DocEnd);
    ui.invoke_format(60);
    type_text(ui, "two");
    assert_eq!(options(&app).section_count, 2);
    let zh = i18n::Language::ZhHans.strings();
    // The second section shows the first's header: the same as previous.
    ui.invoke_format(40);
    let place = options(&app).editing.unwrap();
    assert_eq!(
        (place.kind, place.slot),
        (MarginalKind::Header, MarginalSlot::Default)
    );
    assert!(place.linked && place.can_link);
    let linked = format!(
        "{} · 第 2 节 · {}",
        zh.story_header, zh.story_same_as_previous
    );
    assert_eq!(note(ui), linked);
    assert!(ui.get_doc_can_hf_link() && ui.get_mark_hf_link());
    // Unlinking gives it a copy of its own: the check mark goes.
    choose(ui, 112);
    assert!(!options(&app).editing.unwrap().linked && !ui.get_mark_hf_link());
    assert_eq!(note(ui), format!("{} · 第 2 节", zh.story_header));
    assert!(ui.get_doc_can_hf_link());
    // Linking again takes the copy away.
    choose(ui, 112);
    assert!(options(&app).editing.unwrap().linked && ui.get_mark_hf_link());
    // In the first section the item is not offered.
    ui.invoke_format(42);
    move_caret(&app, Move::DocStart);
    ui.invoke_format(40);
    assert_eq!(options(&app).section, 0);
    assert!(!ui.get_doc_can_hf_link() && !ui.get_mark_hf_link());
    assert_eq!(note(ui), format!("{} · 第 1 节", zh.story_header));
}

/// The page fields in the headers and footers of the document, in order.
fn page_fields(app: &App) -> Vec<aster_writer::PageField> {
    with_doc(app, |tab| {
        tab.view
            .document()
            .marginals
            .iter()
            .flat_map(|story| aster_writer::paragraphs_of(&story.blocks))
            .flat_map(|(_, p)| p.runs.iter().map(|r| r.kind.clone()).collect::<Vec<_>>())
            .filter_map(|kind| match kind {
                aster_writer::Inline::PageNumber(field) => Some(field),
                _ => None,
            })
            .collect()
    })
}

#[test]
fn the_page_number_menu_inserts_the_three_fields_but_not_in_a_note() {
    use aster_writer::PageField;
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    type_text(ui, "body");
    assert!(ui.get_doc_can_page_field() && ui.get_doc_can_page_numbering());
    ui.invoke_format(41);
    ui.invoke_format(43);
    ui.invoke_format(115);
    ui.invoke_format(116);
    assert_eq!(
        page_fields(&app),
        [
            PageField::Page,
            PageField::PageCount,
            PageField::SectionPages
        ]
    );
    // One undo step each.
    ui.invoke_edit_undo();
    assert_eq!(page_fields(&app).len(), 2);
    // In a note nothing is inserted, and the format dialog is refused.
    ui.invoke_format(42);
    ui.invoke_format(14);
    assert_eq!(ui.get_doc_story(), 2);
    let before = with_doc(&app, |tab| tab.view.document().clone());
    for code in [43, 115, 116, 117] {
        ui.invoke_format(code);
    }
    assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), before);
    assert!(!ui.get_pn_open() && !ui.get_doc_can_page_numbering());
}

fn numbering(app: &App) -> aster_surface::doc_view::PageNumbering {
    with_doc(app, |tab| tab.view.page_numbering().unwrap())
}

#[test]
fn the_page_number_format_dialog_sets_the_format_and_the_start_of_the_section() {
    use aster_writer::NumberFormat;
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    type_text(ui, "body");
    let zh = i18n::Language::ZhHans.strings();
    ui.invoke_format(117);
    assert!(ui.get_pn_open());
    let formats: Vec<String> = ui
        .get_pn_formats()
        .iter()
        .map(|format| format.to_string())
        .collect();
    assert_eq!(
        formats,
        ["1, 2, 3", "a, b, c", "A, B, C", "i, ii, iii", "I, II, III"]
    );
    // One section: no section is named; the section continues.
    assert_eq!(ui.get_pn_section().as_str(), "");
    assert_eq!((ui.get_pn_format(), ui.get_pn_mode()), (0, 0));
    // Nothing changed: no step.
    let before = revision(&app);
    ui.invoke_pn_accept();
    assert!(!ui.get_pn_open());
    assert_eq!(revision(&app), before);
    // Roman numerals, starting at 7.
    ui.invoke_format(117);
    ui.invoke_pn_format_chosen(4);
    ui.invoke_pn_mode_chosen(1);
    assert_eq!((ui.get_pn_format(), ui.get_pn_mode()), (4, 1));
    ui.set_pn_start("7".into());
    ui.invoke_pn_accept();
    assert!(!ui.get_pn_open());
    let now = numbering(&app);
    assert_eq!((now.format, now.start), (NumberFormat::UpperRoman, Some(7)));
    // The dialog shows it again, and going on after the section before
    // takes the start away.
    ui.invoke_format(117);
    assert_eq!((ui.get_pn_format(), ui.get_pn_mode()), (4, 1));
    assert_eq!(ui.get_pn_start().as_str(), "7");
    ui.invoke_pn_mode_chosen(0);
    ui.invoke_pn_accept();
    assert_eq!(numbering(&app).start, None);
    // A start that is no number, or too large, names the field and keeps
    // the dialog open; cancel changes nothing.
    for bad in ["x", "", "-1", "32768", "1.5"] {
        ui.invoke_format(117);
        ui.invoke_pn_mode_chosen(1);
        ui.set_pn_start(bad.into());
        ui.invoke_pn_accept();
        assert!(ui.get_pn_open(), "{bad}");
        assert!(ui.get_pn_problem().contains(zh.pn_start_at), "{bad}");
        assert!(ui.get_pn_problem().contains("32767"), "{bad}");
        ui.invoke_pn_cancel();
        assert!(!ui.get_pn_open());
    }
    assert_eq!(numbering(&app).start, None);
    ui.invoke_format(117);
    ui.invoke_pn_mode_chosen(1);
    ui.set_pn_start("0".into());
    ui.invoke_pn_accept();
    assert_eq!(numbering(&app).start, Some(0));
    // Undo brings the earlier numbering back.
    ui.invoke_edit_undo();
    assert_eq!(numbering(&app).start, None);
}

/// The sample document with the last section's pages numbered `01, 02`
/// (a format the dialog does not list), opened as a tab.
fn open_sample_with_zero_padded_numbers(app: &App) {
    let mut parts = docx_sample::parts();
    for (name, data) in &mut parts {
        if name == "word/document.xml" {
            let xml = String::from_utf8(std::mem::take(data)).unwrap();
            let marker = r#"<w:cols w:space="425"/></w:sectPr></w:body>"#;
            assert!(xml.contains(marker));
            *data = xml
                .replace(
                    marker,
                    r#"<w:pgNumType w:fmt="decimalZero"/><w:cols w:space="425"/></w:sectPr></w:body>"#,
                )
                .into_bytes();
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("numbers.docx");
    std::fs::write(&path, docx_sample::zip(&parts)).unwrap();
    let loaded = office::load(&path).expect("the document loads");
    let mut shell = app.shell.borrow_mut();
    shell.open_office(path, loaded);
    after_tab_change(&app.ui, &mut shell);
}

#[test]
fn the_page_number_format_dialog_names_the_section_and_keeps_a_format_it_does_not_offer() {
    use aster_writer::NumberFormat;
    let app = app();
    let ui = &app.ui;
    open_sample_with_zero_padded_numbers(&app);
    ui.invoke_focus_document();
    move_caret(&app, Move::DocEnd);
    let sections = options(&app).section_count;
    assert!(sections > 1);
    ui.invoke_format(117);
    assert_eq!(
        ui.get_pn_section().as_str(),
        format!("第 {sections} 节").as_str()
    );
    // Shown as "the format in the document" and chosen.
    assert_eq!(ui.get_pn_formats().row_count(), 6);
    assert_eq!(ui.get_pn_format(), 5);
    assert_eq!(
        ui.get_pn_formats().row_data(5).unwrap().as_str(),
        i18n::Language::ZhHans.strings().pn_other_format
    );
    // Only the start is changed: the format stays.
    ui.invoke_pn_mode_chosen(1);
    ui.set_pn_start("3".into());
    ui.invoke_pn_accept();
    let kept = numbering(&app);
    assert_eq!(
        (kept.format, kept.start),
        (NumberFormat::DecimalZero, Some(3))
    );
    // Another format replaces it; the other sections are not touched.
    ui.invoke_format(117);
    ui.invoke_pn_format_chosen(2);
    ui.invoke_pn_accept();
    assert_eq!(numbering(&app).format, NumberFormat::UpperLetter);
    let first = with_doc(&app, |tab| {
        aster_writer::edit::page_numbering(tab.view.document(), 0).unwrap()
    });
    assert_eq!(first.format, NumberFormat::Decimal);
}

#[test]
fn the_page_setup_dialog_has_mirror_margins_and_a_gutter_at_the_top_for_the_whole_document() {
    let app = app();
    let ui = &app.ui;
    open_sample_with_zero_padded_numbers(&app);
    ui.invoke_focus_document();
    move_caret(&app, Move::DocEnd);
    let sections = options(&app).section_count;
    assert!(sections > 1);
    let strings = app.shell.borrow().language.strings();
    let field = |label: &str| format!("{label} ({})", strings.page_unit);
    let find = |label: &str| ElementHandle::find_by_accessible_label(ui, &field(label)).count();
    // Off in the file: the margins are left and right.
    ui.invoke_file_page_setup();
    assert!(ui.get_page_open());
    assert_eq!((ui.get_page_mirror(), ui.get_page_gutter_top()), (0, 0));
    assert!(find(strings.page_margin_left) > 0);
    assert_eq!(find(strings.page_inside), 0);
    // Mirror margins on: the two fields are inside and outside, and an error
    // names them so.
    ui.set_page_mirror(1);
    assert_eq!(find(strings.page_margin_left), 0);
    assert!(find(strings.page_inside) > 0 && find(strings.page_outside) > 0);
    ui.set_page_left("wide".into());
    ui.invoke_page_accept();
    assert!(ui.get_page_open());
    assert!(ui.get_page_problem().contains(strings.page_inside));
    assert!(!ui.get_page_problem().contains(strings.page_margin_left));
    ui.invoke_page_cancel();
    // Nothing was changed by that.
    assert!(!with_doc(&app, |tab| tab.view.page_setup().unwrap().mirror));
    // "This section" is chosen, yet the switches are the document's.
    ui.invoke_file_page_setup();
    assert_eq!(ui.get_page_scope(), 0);
    ui.set_page_mirror(1);
    ui.set_page_gutter_top(1);
    let before = revision(&app);
    ui.invoke_page_accept();
    assert!(!ui.get_page_open());
    assert!(revision(&app) > before);
    with_doc(&app, |tab| {
        assert!(tab.view.document().settings.mirror_margins);
        assert!(tab.view.document().settings.gutter_at_top);
        for section in 0..sections {
            let setup = tab.view.page_setup_of(section).unwrap();
            assert!(setup.mirror && setup.gutter_at_top, "section {section}");
        }
    });
    // Re-read: the dialog shows them, from the first section too.
    move_caret(&app, Move::DocStart);
    ui.invoke_file_page_setup();
    assert_eq!((ui.get_page_mirror(), ui.get_page_gutter_top()), (1, 1));
    assert!(find(strings.page_inside) > 0);
    // Untouched: no step. One of them off: the other stays.
    let before = revision(&app);
    ui.invoke_page_accept();
    assert_eq!(revision(&app), before);
    ui.invoke_file_page_setup();
    ui.set_page_mirror(0);
    ui.invoke_page_accept();
    with_doc(&app, |tab| {
        let setup = tab.view.page_setup().unwrap();
        assert!(!setup.mirror && setup.gutter_at_top);
    });
    // Both undone, one at a time.
    ui.invoke_edit_undo();
    ui.invoke_edit_undo();
    with_doc(&app, |tab| {
        let setup = tab.view.page_setup().unwrap();
        assert!(!setup.mirror && !setup.gutter_at_top);
    });
}
