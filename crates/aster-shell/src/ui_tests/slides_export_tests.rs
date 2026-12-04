//! UI tests of exporting a presentation in the window: the File menu items
//! (the PDF export in any document, the pictures only in a presentation),
//! the options dialog and what an OK writes into a folder. The place the
//! export goes to is set by the test, so that no file dialog opens.

use super::*;

fn three_slides_one_hidden() -> App {
    let app = slides_app();
    with_slides(&app, |tab| {
        assert!(tab.view.add_slide(0));
        assert!(tab.view.add_slide(0));
        assert!(tab.view.go_to(1));
        assert!(tab.view.set_hidden(true));
        tab.view.go_to(0);
    });
    app
}

fn files_in(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn export_to(app: &App, target: &std::path::Path) {
    app.shell.borrow_mut().slides_export_target = Some(target.to_owned());
    app.ui.invoke_export_accept();
}

/// Width and height of a PNG file, from its header.
fn image_size(path: &std::path::Path) -> (u32, u32) {
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    let be = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
    (be(16), be(20))
}

fn notice(app: &App) -> Option<office::SlideNotice> {
    with_slides(app, |tab| tab.notice)
}

#[test]
fn the_menu_items_work_only_where_they_apply() {
    // A spreadsheet: the pictures export does not open its dialog.
    let app = slides_app();
    {
        let mut shell = app.shell.borrow_mut();
        shell.open_untitled(DocKind::Sheets);
        after_tab_change(&app.ui, &mut shell);
    }
    assert_ne!(app.ui.get_viewer(), 2);
    app.ui.invoke_file_export_pictures();
    assert!(!app.ui.get_export_open());
    // A presentation: both open it (the items are enabled by `viewer == 2`).
    {
        let mut shell = app.shell.borrow_mut();
        shell.open_untitled(DocKind::Slides);
        after_tab_change(&app.ui, &mut shell);
    }
    assert_eq!(app.ui.get_viewer(), 2);
    app.ui.invoke_file_export_pictures();
    assert!(app.ui.get_export_open());
    assert!(app.ui.get_export_pictures());
    app.ui.invoke_export_cancel();
    assert!(!app.ui.get_export_open());
    app.ui.invoke_file_export_pdf();
    assert!(app.ui.get_export_open());
    assert!(!app.ui.get_export_pictures());
}

#[test]
fn cancelling_the_dialog_writes_nothing() {
    let app = three_slides_one_hidden();
    let dir = tempfile::tempdir().unwrap();
    app.shell.borrow_mut().slides_export_target = Some(dir.path().to_owned());
    app.ui.invoke_file_export_pictures();
    app.ui.invoke_export_cancel();
    assert!(!app.ui.get_export_open());
    assert!(files_in(dir.path()).is_empty());
    assert!(notice(&app).is_none());
    // An OK with no dialog open does nothing either.
    app.ui.invoke_export_accept();
    assert!(files_in(dir.path()).is_empty());
}

#[test]
fn a_pdf_is_written_without_the_hidden_slide() {
    let app = three_slides_one_hidden();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("out.pdf");
    app.ui.invoke_file_export_pdf();
    export_to(&app, &file);
    assert!(!app.ui.get_export_open());
    assert!(std::fs::read(&file).unwrap().starts_with(b"%PDF"));
    assert!(matches!(
        notice(&app),
        Some(office::SlideNotice::ExportedPages(2))
    ));
    // With the hidden slide included.
    let file = dir.path().join("all.pdf");
    app.ui.invoke_file_export_pdf();
    app.ui.set_export_hidden(1);
    export_to(&app, &file);
    assert!(matches!(
        notice(&app),
        Some(office::SlideNotice::ExportedPages(3))
    ));
}

#[test]
fn pictures_are_numbered_and_never_written_over_others() {
    let app = three_slides_one_hidden();
    let dir = tempfile::tempdir().unwrap();
    // All slides, 1280 wide, the hidden one left out.
    app.ui.invoke_file_export_pictures();
    app.ui.set_export_scope(1);
    app.ui.set_export_width(0);
    export_to(&app, dir.path());
    let first = files_in(dir.path());
    assert_eq!(first.len(), 2, "{first:?}");
    assert!(first[0].ends_with("-01.png"), "{first:?}");
    assert!(first[1].ends_with("-03.png"), "{first:?}");
    assert_eq!(image_size(&dir.path().join(&first[0])).0, 1280);
    assert!(matches!(
        notice(&app),
        Some(office::SlideNotice::ExportedPictures(2))
    ));
    // Again: the first set is untouched, the second has another name.
    let before: Vec<_> = first
        .iter()
        .map(|n| std::fs::read(dir.path().join(n)).unwrap())
        .collect();
    app.ui.invoke_file_export_pictures();
    app.ui.set_export_scope(1);
    app.ui.set_export_width(0);
    export_to(&app, dir.path());
    let second = files_in(dir.path());
    assert_eq!(second.len(), 4, "{second:?}");
    for (n, bytes) in first.iter().zip(&before) {
        assert_eq!(&std::fs::read(dir.path().join(n)).unwrap(), bytes);
    }
    assert!(
        second.iter().any(|n| n.contains(" (2)-01.png")),
        "{second:?}"
    );
}

#[test]
fn the_current_slide_is_exported_even_when_hidden() {
    let app = three_slides_one_hidden();
    with_slides(&app, |tab| assert!(tab.view.go_to(1)));
    let dir = tempfile::tempdir().unwrap();
    app.ui.invoke_file_export_pictures();
    assert_eq!(app.ui.get_export_scope(), 0);
    export_to(&app, dir.path());
    let names = files_in(dir.path());
    assert_eq!(names.len(), 1);
    assert!(names[0].ends_with("-02.png"), "{names:?}");
}

#[test]
fn the_status_bar_counts_the_pages_written_when_notes_add_some() {
    let app = three_slides_one_hidden();
    with_slides(&app, |tab| {
        tab.view.go_to(0);
        tab.view.set_notes("Say this first.");
        tab.view.go_to(2);
        tab.view.set_notes("And this at the end.");
        tab.view.go_to(0);
    });
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("notes.pdf");
    app.ui.invoke_file_export_pdf();
    app.ui.set_export_notes(1);
    export_to(&app, &file);
    let bytes = std::fs::read(&file).unwrap();
    let pages = aster_pdf::Document::open(bytes, "", aster_pdf::Limits::default())
        .unwrap()
        .info()
        .pages
        .len();
    // Two slides (the second is hidden) and the notes of both.
    assert!(pages > 2, "{pages}");
    assert_eq!(
        notice(&app),
        Some(office::SlideNotice::ExportedPagesOfSlides { slides: 2, pages })
    );
    for language in aster_shell::i18n::Language::ALL {
        let said = aster_shell::i18n::fill(
            &aster_shell::i18n::fill(language.strings().export_done_pdf_notes, "slides", "2"),
            "pages",
            &pages.to_string(),
        );
        assert!(!said.contains('{'), "{said}");
    }
    // Without notes the count is the slides, as before.
    let file = dir.path().join("plain.pdf");
    app.ui.invoke_file_export_pdf();
    app.ui.set_export_notes(0);
    export_to(&app, &file);
    assert_eq!(notice(&app), Some(office::SlideNotice::ExportedPages(2)));
}
