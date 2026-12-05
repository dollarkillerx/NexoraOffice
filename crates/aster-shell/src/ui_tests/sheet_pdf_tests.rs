//! UI tests of exporting a sheet as a PDF in the window: the File menu item,
//! the dialog with the defaults a file's page setup gives, what OK writes
//! (read back with the PDF reader), and the refusal of an empty sheet. The
//! place the file goes to is set by the test, so that no file dialog opens.

use super::sheet_csv_tests::{open_csv, type_into};
use super::*;
use aster_sheets::PageSetup;

fn read_pdf(path: &std::path::Path) -> (Vec<(f32, f32)>, Vec<String>) {
    let bytes = std::fs::read(path).expect("a PDF was written");
    std::thread::Builder::new()
        .stack_size(aster_pdf::STACK_BYTES)
        .spawn(move || {
            let reader =
                aster_pdf::Document::open(bytes, "", aster_pdf::Limits::default()).unwrap();
            let sizes = reader
                .info()
                .pages
                .iter()
                .map(|p| (p.width, p.height))
                .collect();
            let texts = (0..reader.info().pages.len())
                .map(|page| reader.page_text(page).unwrap().text)
                .collect();
            (sizes, texts)
        })
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn the_export_item_opens_a_dialog_that_writes_the_sheet_as_pdf() {
    let app = app();
    type_into(&app, "A1", "季度报告");
    type_into(&app, "B2", "42");
    app.ui.invoke_file_export_pdf();
    assert!(app.ui.get_sheet_pdf_open());
    assert!(!app.ui.get_sheet_pdf_range().is_empty());
    // A new workbook has no page setup: portrait, 100%, no grid lines.
    assert_eq!(app.ui.get_sheet_pdf_orientation(), 0);
    assert_eq!(app.ui.get_sheet_pdf_scale(), 0);
    assert_eq!(app.ui.get_sheet_pdf_grid(), 0);
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("out.pdf");
    app.shell.borrow_mut().sheet_export_target = Some(target.clone());
    app.ui.invoke_sheet_pdf_accept();
    assert!(!app.ui.get_sheet_pdf_open());
    let (sizes, texts) = read_pdf(&target);
    assert_eq!(sizes.len(), 1);
    assert!(sizes[0].0 < sizes[0].1, "{sizes:?}");
    let squeezed: String = texts[0].chars().filter(|c| !c.is_whitespace()).collect();
    assert!(
        squeezed.contains("季度报告") && squeezed.contains("42"),
        "{texts:?}"
    );
    // The footer is in the interface language.
    assert!(
        squeezed.contains('页') || squeezed.contains("Page"),
        "{texts:?}"
    );
}

#[test]
fn the_dialog_starts_from_the_page_setup_of_the_file_and_the_choices_count() {
    let app = app();
    type_into(&app, "A1", "x");
    with_sheet(&app, |tab| {
        let mut book = (**tab.view.workbook()).clone();
        book.sheets[0].page_setup = PageSetup {
            landscape: true,
            fit_to_page: true,
            fit_width: 1,
            fit_height: 0,
            grid_lines: true,
            ..PageSetup::default()
        };
        tab.view.set_workbook(std::sync::Arc::new(book));
    });
    app.ui.invoke_file_export_pdf();
    assert_eq!(app.ui.get_sheet_pdf_orientation(), 1);
    assert_eq!(app.ui.get_sheet_pdf_scale(), 1);
    assert_eq!(app.ui.get_sheet_pdf_grid(), 1);
    // Back to portrait before writing: the page is tall again.
    app.ui.set_sheet_pdf_orientation(0);
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("p.pdf");
    app.shell.borrow_mut().sheet_export_target = Some(target.clone());
    app.ui.invoke_sheet_pdf_accept();
    let (sizes, _) = read_pdf(&target);
    assert!(sizes[0].0 < sizes[0].1);
    // Landscape and Letter paper.
    app.ui.invoke_file_export_pdf();
    app.ui.set_sheet_pdf_orientation(1);
    app.ui.set_sheet_pdf_paper(1);
    app.shell.borrow_mut().sheet_export_target = Some(target.clone());
    app.ui.invoke_sheet_pdf_accept();
    let (sizes, _) = read_pdf(&target);
    assert!(
        (sizes[0].0 - 792.0).abs() < 0.1 && (sizes[0].1 - 612.0).abs() < 0.1,
        "{sizes:?}"
    );
}

#[test]
fn cancelling_writes_nothing_and_an_empty_sheet_is_explained() {
    let app = app();
    // Nothing on the sheet: a message, no dialog.
    app.ui.invoke_file_export_pdf();
    assert!(!app.ui.get_sheet_pdf_open());
    assert_eq!(app.ui.get_dialog_kind(), 2);
    app.ui.invoke_dialog_cancel();
    type_into(&app, "A1", "x");
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("never.pdf");
    app.shell.borrow_mut().sheet_export_target = Some(target.clone());
    app.ui.invoke_file_export_pdf();
    assert!(app.ui.get_sheet_pdf_open());
    app.ui.invoke_sheet_pdf_cancel();
    assert!(!app.ui.get_sheet_pdf_open());
    assert!(!target.exists());
}

#[test]
fn a_csv_tab_exports_its_sheet_too() {
    let app = app();
    let (_dir, _path, _id) = open_csv(&app, "t.csv", "名称,数量\n苹果,3\n".as_bytes());
    app.ui.invoke_file_export_pdf();
    assert!(app.ui.get_sheet_pdf_open());
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("t.pdf");
    app.shell.borrow_mut().sheet_export_target = Some(target.clone());
    app.ui.invoke_sheet_pdf_accept();
    let (_, texts) = read_pdf(&target);
    let squeezed: String = texts[0].chars().filter(|c| !c.is_whitespace()).collect();
    assert!(squeezed.contains("苹果"), "{texts:?}");
}

#[test]
fn the_sheet_dialogs_fit_the_smallest_window_in_every_language() {
    let app = app();
    app.ui.window().set_size(LogicalSize::new(640.0, 420.0));
    type_into(&app, "A1", "x");
    let (_dir, _path, _id) = open_csv(&app, "t.csv", b"a,b\n1,2\n");
    for language in aster_shell::i18n::Language::ALL {
        apply_language(&app.ui, language);
        app.shell.borrow_mut().language = language;
        app.ui.invoke_file_export_pdf();
        app.ui.invoke_menu_csv_import();
        for (id, open) in [
            ("SheetPdfDialog::card", app.ui.get_sheet_pdf_open()),
            ("CsvImportDialog::card", app.ui.get_csv_import_open()),
        ] {
            assert!(open, "{id} did not open in {language:?}");
            slint::platform::update_timers_and_animations();
            let card = ElementHandle::find_by_element_id(&app.ui, id)
                .next()
                .expect("the dialog's card");
            let (at, size) = (card.absolute_position(), card.size());
            assert!(
                at.x >= 0.0
                    && at.y >= 0.0
                    && at.x + size.width <= 640.0
                    && at.y + size.height <= 420.0,
                "{id} in {language:?}: {at:?} {size:?}"
            );
        }
        app.ui.invoke_sheet_pdf_cancel();
        app.ui.invoke_csv_import_cancel();
    }
}
