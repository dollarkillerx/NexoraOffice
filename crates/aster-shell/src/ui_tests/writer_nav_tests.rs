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

fn tocs(app: &App) -> Vec<aster_writer::edit::Toc> {
    with_doc(app, |tab| tab.view.document().tocs())
}

/// The message dialog's text, and the dialog closed.
fn dialog_text(ui: &AppWindow) -> (String, String) {
    assert_eq!(ui.get_dialog_kind(), 2, "a message is shown");
    let said = (
        ui.get_dialog_title().to_string(),
        ui.get_dialog_body().to_string(),
    );
    ui.invoke_dialog_cancel();
    assert_eq!(ui.get_dialog_kind(), 0);
    said
}

fn count(text: &str, part: &str) -> usize {
    text.matches(part).count()
}

#[test]
fn the_table_of_contents_menu_inserts_updates_and_says_why_not() {
    let app = app();
    let ui = &app.ui;
    open_document(&app);
    ui.invoke_focus_document();
    let zh = i18n::Language::ZhHans.strings();
    assert!(tocs(&app).is_empty() && !ui.get_doc_has_toc());
    // Insert: levels 1 to 3 at the caret, one step, the caret in it.
    let doc = with_doc(&app, |tab| tab.view.document().clone());
    let before = revision(&app);
    ui.invoke_format(118);
    assert_eq!(ui.get_dialog_kind(), 0);
    let made = tocs(&app);
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].levels, 1..=3);
    assert!(ui.get_doc_has_toc());
    assert!(with_doc(&app, |tab| tab.view.toc_at_caret()));
    assert!(revision(&app) > before);
    // The entries show the headings.
    let text = with_doc(&app, |tab| tab.view.document().plain_text());
    assert_eq!(count(&text, "Heading two"), 2, "{text}");
    // Inside it another cannot be inserted: the reason is told, nothing changes.
    let inside = with_doc(&app, |tab| tab.view.document().clone());
    for code in [118, 119] {
        ui.invoke_format(code);
        assert_eq!(
            dialog_text(ui),
            (zh.format_toc.to_owned(), zh.toc_err_inside.to_owned())
        );
        assert!(!ui.get_toc_open());
    }
    assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), inside);
    // A heading is changed; Update (and Update All) bring the entry along.
    let heading = with_doc(&app, |tab| {
        aster_writer::paragraphs_of(&tab.view.document().body.blocks)
            .into_iter()
            .find(|(_, p)| p.text() == "第一章 Introduction")
            .map(|(path, _)| path)
            .unwrap()
    });
    with_doc(&app, |tab| {
        tab.view.go_to(&aster_writer::Pos::new(heading.clone(), 0));
    });
    writer_ui::after_move(ui, &mut app.shell.borrow_mut());
    type_text(ui, "Z");
    let text = with_doc(&app, |tab| tab.view.document().plain_text());
    assert_eq!(count(&text, "Z第一章"), 1);
    ui.invoke_format(120);
    assert_eq!(ui.get_dialog_kind(), 0);
    let text = with_doc(&app, |tab| tab.view.document().plain_text());
    assert_eq!(count(&text, "Z第一章"), 2, "updated");
    type_text(ui, "Y");
    ui.invoke_format(121);
    let text = with_doc(&app, |tab| tab.view.document().plain_text());
    assert_eq!(count(&text, "ZY第一章"), 2, "all updated");
    // Not in the body: the reason is told.
    ui.invoke_format(40);
    ui.invoke_format(118);
    assert_eq!(dialog_text(ui).1, zh.toc_err_not_body);
    ui.invoke_format(119);
    assert_eq!(dialog_text(ui).1, zh.toc_err_not_body);
    ui.invoke_format(42);
    // Undo takes the table of contents away again.
    for _ in 0..12 {
        ui.invoke_edit_undo();
    }
    assert!(tocs(&app).is_empty() && !ui.get_doc_has_toc());
    assert_eq!(
        with_doc(&app, |tab| tab.view.document().plain_text()),
        doc.plain_text()
    );
}

#[test]
fn a_table_of_contents_without_headings_or_to_update_is_refused_with_words() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    type_text(ui, "no headings here");
    let zh = i18n::Language::ZhHans.strings();
    let doc = with_doc(&app, |tab| tab.view.document().clone());
    ui.invoke_format(118);
    assert_eq!(
        dialog_text(ui),
        (zh.format_toc.to_owned(), zh.toc_err_no_headings.to_owned())
    );
    // From the dialog too: the dialog closes, then the message.
    ui.invoke_format(119);
    assert!(ui.get_toc_open());
    ui.invoke_toc_accept();
    assert!(!ui.get_toc_open());
    assert_eq!(dialog_text(ui).1, zh.toc_err_no_headings);
    // Nothing to update (the item is greyed out; the command still answers).
    assert!(!ui.get_doc_has_toc());
    ui.invoke_format(120);
    assert_eq!(dialog_text(ui).1, zh.toc_err_no_toc);
    ui.invoke_format(121);
    assert_eq!(dialog_text(ui).1, zh.toc_err_no_toc);
    assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), doc);
    // The words are in every language and never leave a marker.
    for language in i18n::Language::ALL {
        let s = language.strings();
        for error in [
            aster_surface::doc_view::TocError::NoHeadings,
            aster_surface::doc_view::TocError::NotSupported('t'),
            aster_surface::doc_view::TocError::NotSupportedLayout,
            aster_surface::doc_view::TocError::NoToc,
            aster_surface::doc_view::TocError::NotInBody,
            aster_surface::doc_view::TocError::InsideToc,
        ] {
            let text = writer_nav::toc_message(s, &error);
            assert!(
                !text.is_empty() && !text.contains('{'),
                "{}",
                language.tag()
            );
        }
        assert!(
            writer_nav::toc_message(s, &aster_surface::doc_view::TocError::NotSupported('t'))
                .contains("\\t")
        );
    }
}

#[test]
fn the_table_of_contents_dialog_takes_levels_from_one_to_nine() {
    let app = app();
    let ui = &app.ui;
    open_document(&app);
    ui.invoke_focus_document();
    let zh = i18n::Language::ZhHans.strings();
    ui.invoke_format(119);
    assert!(ui.get_toc_open());
    assert_eq!(
        (ui.get_toc_first().as_str(), ui.get_toc_last().as_str()),
        ("1", "3")
    );
    // Levels that are not 1 to 9, or backwards, keep the dialog open.
    for (first, last) in [
        ("0", "3"),
        ("1", "10"),
        ("x", "2"),
        ("", "2"),
        ("3", "2"),
        ("1", "-1"),
    ] {
        ui.set_toc_first(first.into());
        ui.set_toc_last(last.into());
        ui.invoke_toc_accept();
        assert!(ui.get_toc_open(), "{first}-{last}");
        assert_eq!(ui.get_toc_problem().as_str(), zh.toc_err_levels);
    }
    assert!(tocs(&app).is_empty());
    // Cancel leaves the document alone.
    ui.invoke_toc_cancel();
    assert!(!ui.get_toc_open() && tocs(&app).is_empty());
    // Levels 1 to 2: the third level's heading is not listed.
    ui.invoke_format(119);
    ui.set_toc_first(" 1 ".into());
    ui.set_toc_last("2".into());
    ui.invoke_toc_accept();
    assert!(!ui.get_toc_open());
    let made = tocs(&app);
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].levels, 1..=2);
    let text = with_doc(&app, |tab| tab.view.document().plain_text());
    assert_eq!(count(&text, "Heading two"), 2);
    assert_eq!(count(&text, "Heading three"), 1);
    assert_eq!(writer_nav::levels_of("2", "9"), Some(2..=9));
    assert_eq!(writer_nav::levels_of("5", "5"), Some(5..=5));
}

#[test]
fn a_table_of_contents_that_cannot_be_rebuilt_names_the_switch() {
    let app = app();
    let ui = &app.ui;
    let mut parts = docx_sample::parts();
    for (name, data) in &mut parts {
        if name == "word/document.xml" {
            let xml = String::from_utf8(std::mem::take(data)).unwrap();
            let field = concat!(
                r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r>"#,
                r#"<w:r><w:instrText xml:space="preserve"> TOC \o "1-3" \t "Heading 9,1" </w:instrText></w:r>"#,
                r#"<w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>entry</w:t></w:r></w:p>"#,
                r#"<w:p><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#,
            );
            *data = xml
                .replacen("<w:body>", &format!("<w:body>{field}"), 1)
                .into_bytes();
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("switch.docx");
    std::fs::write(&path, docx_sample::zip(&parts)).unwrap();
    let loaded = office::load(&path).expect("the document loads");
    {
        let mut shell = app.shell.borrow_mut();
        shell.open_office(path, loaded);
        after_tab_change(ui, &mut shell);
    }
    ui.invoke_focus_document();
    assert!(ui.get_doc_has_toc());
    let doc = with_doc(&app, |tab| tab.view.document().clone());
    ui.invoke_format(120);
    let (title, body) = dialog_text(ui);
    assert_eq!(title, i18n::Language::ZhHans.strings().format_toc);
    assert_eq!(
        body,
        i18n::fill(
            i18n::Language::ZhHans.strings().toc_err_switch,
            "switch",
            "\\t"
        )
    );
    assert_eq!(with_doc(&app, |tab| tab.view.document().clone()), doc);
}

fn bookmark_rows(ui: &AppWindow) -> Vec<String> {
    ui.get_bm_rows().iter().map(|row| row.to_string()).collect()
}

fn bookmark_names(app: &App, hidden: bool) -> Vec<String> {
    with_doc(app, |tab| {
        tab.view
            .bookmarks(hidden)
            .into_iter()
            .map(|b| b.name)
            .collect()
    })
}

/// The path of the paragraph of the sample with this text.
fn paragraph_path(app: &App, text: &str) -> aster_writer::Path {
    with_doc(app, |tab| {
        aster_writer::paragraphs_of(&tab.view.document().body.blocks)
            .into_iter()
            .find(|(_, p)| p.text() == text)
            .map(|(path, _)| path)
            .unwrap()
    })
}

#[test]
fn the_bookmarks_dialog_lists_adds_goes_to_and_deletes() {
    let app = app();
    let ui = &app.ui;
    open_document(&app);
    ui.invoke_focus_document();
    let zh = i18n::Language::ZhHans.strings();
    // The text "第二级标题 Heading two" selected: three characters.
    let two = paragraph_path(&app, "第二级标题 Heading two");
    let (from, to) = (
        aster_writer::Pos::new(two.clone(), 0),
        aster_writer::Pos::new(two, 3),
    );
    with_doc(&app, |tab| tab.view.set_selection(from.clone(), to.clone()));
    writer_ui::after_move(ui, &mut app.shell.borrow_mut());
    ui.invoke_format(122);
    assert!(ui.get_bm_open());
    // The file's bookmark, with its page.
    let page = i18n::fill(zh.bm_page, "n", "1");
    assert_eq!(bookmark_rows(ui), [format!("intro  ·  {page}")]);
    assert_eq!(ui.get_bm_selected(), -1);
    // A row puts its name in the field and is marked.
    ui.invoke_bm_row_chosen(0);
    assert_eq!(ui.get_bm_name().as_str(), "intro");
    assert_eq!(ui.get_bm_selected(), 0);
    // Names that are not allowed are told under the field, in the language.
    let long = "a".repeat(41);
    for (name, said) in [
        ("", zh.bm_err_empty.to_owned()),
        ("1abc", zh.bm_err_start.to_owned()),
        ("a b", zh.bm_err_char.to_owned()),
        ("a-b", zh.bm_err_char.to_owned()),
        (long.as_str(), i18n::fill(zh.bm_err_long, "max", "40")),
    ] {
        ui.set_bm_name(name.into());
        ui.invoke_bm_add();
        assert_eq!(ui.get_bm_problem().as_str(), said, "{name:?}");
        assert!(ui.get_bm_open());
    }
    assert_eq!(bookmark_names(&app, true), ["intro"]);
    // Added over the selection; one step; the list follows.
    let before = revision(&app);
    ui.set_bm_name(" 第二个_mark ".into());
    ui.invoke_bm_add();
    assert_eq!(ui.get_bm_problem().as_str(), "");
    assert!(revision(&app) > before);
    assert_eq!(bookmark_names(&app, false), ["intro", "第二个_mark"]);
    let added = with_doc(&app, |tab| tab.view.bookmarks(false)[1].clone());
    assert_eq!(added.range, (from.clone(), to.clone()));
    assert_eq!(bookmark_rows(ui).len(), 2);
    assert_eq!(ui.get_bm_selected(), 1);
    // A name that exists (any case) is moved, and the dialog says so.
    let one = paragraph_path(&app, "第一章 Introduction");
    with_doc(&app, |tab| {
        tab.view.set_selection(
            aster_writer::Pos::new(one.clone(), 0),
            aster_writer::Pos::new(one.clone(), 2),
        );
    });
    ui.set_bm_name("INTRO".into());
    ui.invoke_bm_add();
    assert_eq!(
        ui.get_bm_problem().as_str(),
        i18n::fill(zh.bm_moved, "name", "INTRO")
    );
    assert_eq!(bookmark_names(&app, true).len(), 2);
    // The hidden ones are listed only on request.
    ui.set_bm_name("_hidden1".into());
    ui.invoke_bm_add();
    assert_eq!(bookmark_rows(ui).len(), 2);
    ui.set_bm_hidden(1);
    ui.invoke_bm_hidden_edited();
    assert_eq!(bookmark_rows(ui).len(), 3);
    ui.set_bm_hidden(0);
    ui.invoke_bm_hidden_edited();
    assert_eq!(bookmark_rows(ui).len(), 2);
    // Go To closes the dialog and selects the bookmark's text.
    ui.set_bm_name("第二个_mark".into());
    ui.invoke_bm_go();
    assert!(!ui.get_bm_open());
    let selected = with_doc(&app, |tab| {
        tab.view.selection().map(|(a, b)| (a.clone(), b.clone()))
    });
    assert_eq!(selected, Some((from.clone(), to.clone())));
    // A name that is no bookmark: said, the dialog stays.
    ui.invoke_format(122);
    ui.set_bm_name("nothing".into());
    ui.invoke_bm_go();
    assert!(ui.get_bm_open());
    assert_eq!(
        ui.get_bm_problem().as_str(),
        i18n::fill(zh.notice_bookmark_missing, "name", "nothing")
    );
    ui.invoke_bm_remove();
    assert_eq!(
        ui.get_bm_problem().as_str(),
        i18n::fill(zh.notice_bookmark_missing, "name", "nothing")
    );
    // Delete takes the bookmark, not the text; one step; undo brings it back.
    let text = with_doc(&app, |tab| tab.view.document().plain_text());
    ui.set_bm_name("第二个_mark".into());
    ui.invoke_bm_remove();
    // (The moved bookmark is spelled as it was typed.)
    assert_eq!(bookmark_names(&app, false), ["INTRO"]);
    assert_eq!(bookmark_rows(ui).len(), 1);
    assert_eq!(ui.get_bm_name().as_str(), "");
    assert_eq!(with_doc(&app, |tab| tab.view.document().plain_text()), text);
    ui.invoke_bm_close();
    assert!(!ui.get_bm_open());
    ui.invoke_edit_undo();
    assert_eq!(bookmark_names(&app, false), ["INTRO", "第二个_mark"]);
}

#[test]
fn every_bookmark_error_has_words_in_every_language() {
    use aster_surface::doc_view::BookmarkError;
    for language in i18n::Language::ALL {
        let s = language.strings();
        for error in [
            BookmarkError::Empty,
            BookmarkError::BadStart,
            BookmarkError::BadCharacter,
            BookmarkError::TooLong,
            BookmarkError::NoRange,
        ] {
            let text = writer_nav::bookmark_message(s, &error);
            assert!(
                !text.is_empty() && !text.contains('{'),
                "{}",
                language.tag()
            );
        }
    }
}

/// A click on the document with the command key held.
fn command_click(app: &App, at: (f64, f64)) {
    let ui = &app.ui;
    let control = slint::SharedString::from(slint::platform::Key::Control);
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::KeyPressed {
            text: control.clone(),
        });
    click_document(app, at);
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::KeyReleased { text: control });
}

fn key_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    }
}

#[test]
fn the_link_dialog_of_a_word_document_picks_a_bookmark() {
    let app = app();
    let ui = &app.ui;
    open_document(&app);
    ui.invoke_focus_document();
    let two = paragraph_path(&app, "第二级标题 Heading two");
    let (from, to) = (
        aster_writer::Pos::new(two.clone(), 0),
        aster_writer::Pos::new(two, 3),
    );
    with_doc(&app, |tab| tab.view.set_selection(from.clone(), to.clone()));
    writer_ui::after_move(ui, &mut app.shell.borrow_mut());
    ui.invoke_format(8);
    assert!(ui.get_link_open());
    let names: Vec<String> = ui
        .get_link_bookmarks()
        .iter()
        .map(|n| n.to_string())
        .collect();
    assert_eq!(names, ["intro"]);
    ui.invoke_link_bookmark_chosen(0);
    assert_eq!(ui.get_link_address().as_str(), "#intro");
    ui.invoke_link_accept();
    let target = with_doc(&app, |tab| tab.link_info().target);
    assert_eq!(target.as_deref(), Some("#intro"));
    // A Markdown tab's dialog has no bookmarks.
    ui.invoke_new_document(DocKind::Markdown.index() as i32);
    ui.invoke_format(8);
    assert!(ui.get_link_open());
    assert_eq!(ui.get_link_bookmarks().row_count(), 0);
    ui.invoke_link_cancel();
}

#[test]
fn a_command_click_on_a_link_to_a_bookmark_goes_there_and_the_status_bar_says_how() {
    let app = app();
    let ui = &app.ui;
    open_document(&app);
    ui.invoke_focus_document();
    let zh = i18n::Language::ZhHans.strings();
    // A table of contents: its entries are links to hidden bookmarks.
    ui.invoke_format(118);
    let entry = find_point(&app, |view, x, y| {
        view.link_at(x, y).is_some_and(|t| t.starts_with("#_Toc"))
    });
    let target = with_doc(&app, |tab| tab.view.link_at(entry.0, entry.1).unwrap());
    let pane = ElementHandle::find_by_element_id(ui, "AppWindow::editor-pane")
        .next()
        .unwrap();
    let origin = pane.absolute_position();
    let scale = f64::from(ui.window().scale_factor());
    ui.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(
            origin.x + (entry.0 / scale) as f32,
            origin.y + (entry.1 / scale) as f32,
        ),
    });
    let name = target.trim_start_matches('#');
    // A hidden bookmark: the text of its heading, and the page it is on.
    let hint = with_doc(&app, |tab| tab.view.link_hint(&target));
    let aster_surface::doc_view::LinkHint::Place { text, page } = hint else {
        panic!("a place");
    };
    assert!(!text.is_empty());
    let page = page.expect("the heading is on a page");
    assert_eq!(
        ui.get_status_notice().as_str(),
        i18n::fill(
            &i18n::fill(
                &i18n::fill(zh.link_follow_place_page, "key", key_name()),
                "text",
                &text
            ),
            "page",
            &page
        )
    );
    command_click(&app, entry);
    let caret_in_heading = with_doc(&app, |tab| {
        let bookmark = tab.view.document().bookmark(name).unwrap();
        tab.view
            .selection()
            .map(|(a, _)| a.clone())
            .or(tab.view.caret().cloned())
            == Some(bookmark.start.clone())
            || tab.view.caret() == Some(&bookmark.start)
    });
    assert!(caret_in_heading);
    assert!(!with_doc(&app, |tab| tab.view.toc_at_caret()));
    // A link to a bookmark that is not there: nothing moves, the bar says so.
    let heading = paragraph_path(&app, "第一章 Introduction");
    with_doc(&app, |tab| {
        tab.view.set_selection(
            aster_writer::Pos::new(heading.clone(), 0),
            aster_writer::Pos::new(heading.clone(), 2),
        );
    });
    ui.invoke_format(8);
    ui.set_link_address("#gone".into());
    ui.invoke_link_accept();
    with_doc(&app, |tab| {
        tab.view.go_to(&aster_writer::Pos::new(heading.clone(), 5));
    });
    let gone = find_point(&app, |view, x, y| {
        view.link_at(x, y).as_deref() == Some("#gone")
    });
    let gone_scroll = with_doc(&app, |tab| tab.view.scroll_range().0);
    // Over it, and on a click, the bar says the bookmark is not there.
    let missing = i18n::fill(zh.link_missing, "name", "gone");
    let origin = ElementHandle::find_by_element_id(ui, "AppWindow::editor-pane")
        .next()
        .unwrap()
        .absolute_position();
    let scale = f64::from(ui.window().scale_factor());
    ui.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(
            origin.x + (gone.0 / scale) as f32,
            origin.y + (gone.1 / scale) as f32,
        ),
    });
    assert_eq!(ui.get_status_notice().as_str(), missing);
    command_click(&app, gone);
    assert_eq!(ui.get_status_notice().as_str(), missing);
    // The click's notice does not outlast the pointer's moving on: over
    // another link the bar says what that one does; over none it is empty.
    let pointer_to = |at: (f64, f64)| {
        ui.window().dispatch_event(WindowEvent::PointerMoved {
            position: LogicalPosition::new(
                origin.x + (at.0 / scale) as f32,
                origin.y + (at.1 / scale) as f32,
            ),
        });
    };
    // Over another link (the contents entry, at the top) the hint of that
    // link replaces it.
    with_doc(&app, |tab| tab.view.set_scroll(0.0));
    let entry = find_point(&app, |view, x, y| {
        view.link_at(x, y).is_some_and(|t| t.starts_with("#_Toc"))
    });
    pointer_to(entry);
    assert_ne!(ui.get_status_notice().as_str(), missing);
    assert!(
        ui.get_status_notice().contains(&text),
        "{}",
        ui.get_status_notice()
    );
    // Over no link at all the bar is empty.
    with_doc(&app, |tab| tab.view.set_scroll(gone_scroll));
    let blank = find_point(&app, |view, x, y| {
        view.is_over_page(x, y) && view.link_at(x, y).is_none()
    });
    pointer_to(gone);
    command_click(&app, gone);
    assert_eq!(ui.get_status_notice().as_str(), missing);
    pointer_to(blank);
    assert_eq!(ui.get_status_notice().as_str(), "");
    // Nor does it outlast a scroll.
    with_doc(&app, |tab| tab.view.set_scroll(gone_scroll));
    pointer_to(gone);
    command_click(&app, gone);
    assert_eq!(ui.get_status_notice().as_str(), missing);
    ui.invoke_scrolled(0.0, -40.0, 0.0);
    assert_eq!(ui.get_status_notice().as_str(), "");
}

#[test]
fn word_documents_get_the_chart_words_of_the_interface_language() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    open_document(&app);
    let words = |app: &App| {
        app.shell
            .borrow()
            .contents
            .values()
            .filter_map(|content| match content {
                Content::Doc(tab) => Some(tab.chart_words.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let zh = i18n::Language::ZhHans.strings();
    let now = words(&app);
    assert_eq!(now.len(), 2);
    for set in &now {
        assert_eq!(set.series, zh.chart_series);
        assert_eq!(set.not_shown, zh.chart_partial);
    }
    ui.invoke_set_language(i18n::Language::En.index() as i32);
    let en = i18n::Language::En.strings();
    for set in words(&app) {
        assert_eq!(set.series, en.chart_series);
        assert_eq!(set.not_shown, en.chart_partial);
    }
    // A document made later has them, and the PDF export takes them.
    new_writer(&app);
    assert!(words(&app).iter().all(|set| set.series == en.chart_series));
    let pdf = with_doc(&app, |tab| tab.pdf_job("t").bytes());
    assert!(pdf.is_ok_and(|bytes| bytes.starts_with(b"%PDF")));
}

#[test]
fn a_bookmark_between_blocks_has_its_own_refusal_in_every_language() {
    for language in i18n::Language::ALL {
        let strings = language.strings();
        let said = writer_nav::bookmark_message(
            strings,
            &aster_writer::edit::bookmark::BookmarkError::BetweenBlocks,
        );
        assert_eq!(said, strings.bm_err_between);
        assert_ne!(said, strings.bm_err_range);
    }
}

#[test]
fn a_language_switch_gives_workbooks_documents_and_presentations_the_chart_words() {
    let app = app();
    let ui = &app.ui;
    ui.invoke_new_document(DocKind::Writer.index() as i32);
    ui.invoke_new_document(DocKind::Sheets.index() as i32);
    ui.invoke_new_document(DocKind::Slides.index() as i32);
    let words = |app: &App| {
        let shell = app.shell.borrow();
        let mut found = vec![];
        for content in shell.contents.values() {
            match content {
                Content::Doc(tab) => found.push(("doc", tab.chart_words.clone())),
                Content::Sheet(tab) => found.push(("sheet", tab.chart_words.clone())),
                Content::Slides(tab) => found.push(("slides", tab.chart_words.clone())),
                _ => {}
            }
        }
        found
    };
    for language in i18n::Language::ALL {
        ui.invoke_set_language(language.index() as i32);
        let strings = language.strings();
        let now = words(&app);
        assert!(now.iter().any(|(kind, _)| *kind == "doc"));
        assert!(now.iter().any(|(kind, _)| *kind == "sheet"));
        assert!(now.iter().any(|(kind, _)| *kind == "slides"));
        for (kind, set) in now {
            assert_eq!(set.series, strings.chart_series, "{kind} {language:?}");
            assert_eq!(set.title, strings.chart_title, "{kind} {language:?}");
            assert_eq!(set.not_shown, strings.chart_partial, "{kind} {language:?}");
            assert_eq!(set.increase, strings.chart_increase, "{kind} {language:?}");
            assert_eq!(set.decrease, strings.chart_decrease, "{kind} {language:?}");
            assert_eq!(set.total, strings.chart_total, "{kind} {language:?}");
        }
    }
    // Excel's own words for the Chinese waterfall.
    let zh = i18n::Language::ZhHans.strings();
    assert_eq!(
        (zh.chart_increase, zh.chart_decrease, zh.chart_total),
        ("增加", "减少", "汇总")
    );
}
