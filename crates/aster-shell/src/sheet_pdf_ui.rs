//! File, Export as PDF on a workbook tab: a small dialog asks for the
//! orientation, the scaling, the paper, grid lines and the repeated first
//! row (its starting values come from what the file says about printing the
//! sheet), then where to save. The work is
//! `aster_surface::sheet_view::export_sheet_pdf`; it runs on a worker thread
//! from a copy of the workbook taken when OK is pressed, so editing may go
//! on. Only the sheet in front is exported.

use aster_platform::dialogs::{self, FileType};
use aster_sheets::PageSetup;
use aster_shell::i18n;
use aster_shell::tabs::TabId;
use aster_surface::pdf::PdfPage;
use aster_surface::sheet_view::{
    PDF_MAX_PAGES, PdfScale, SheetPdfError, SheetPdfOptions, export_sheet_pdf, print_ranges,
};
use slint::ComponentHandle;

use super::{AppWindow, Content, Shell, deliver, files, show_dialog};

/// What the open dialog is about.
pub(crate) struct Open {
    pub id: TabId,
    /// The scale of the file's own page setup, kept for "100%".
    pub percent: u32,
}

/// The dialog's scale choice for what a file says: 0 for a scale, 1 for fit
/// to the pages' width, 2 for fit to one page.
fn scale_choice(setup: &PageSetup) -> i32 {
    if !setup.fit_to_page {
        0
    } else if setup.fit_height == 0 {
        1
    } else {
        2
    }
}

/// Letter where people print on it, A4 elsewhere.
fn paper_is_letter() -> bool {
    matches!(
        aster_platform::locale::region(),
        Some(region) if aster_platform::locale::uses_letter_paper(&region)
    )
}

pub(crate) fn open(ui: &AppWindow, shell: &mut Shell) {
    let language = shell.language;
    let tag = language.tag();
    let words = language.csv_strings();
    let Some(id) = shell.tabs.active_id() else {
        return;
    };
    let Some(Content::Sheet(tab)) = shell.contents.get_mut(&id) else {
        return;
    };
    if tab.view.is_composing() {
        return;
    }
    // What is being typed goes in first, as saving does.
    if tab.view.is_editing() {
        let changes = tab.commit(tag);
        tab.recalc(&changes);
    }
    let Some(sheet) = tab.view.sheet() else {
        return;
    };
    let ranges = print_ranges(sheet);
    if ranges.is_empty() {
        show_dialog(
            ui,
            shell,
            2,
            language
                .strings()
                .menu_export_pdf
                .trim_end_matches('…')
                .to_owned(),
            words.pdf_nothing.to_owned(),
        );
        return;
    }
    let names: Vec<String> = ranges.iter().map(ToString::to_string).collect();
    let range = names.join(", ");
    let line = if sheet.print_area.is_empty() {
        range
    } else {
        i18n::fill(words.pdf_range_area, "range", &range)
    };
    let setup = sheet.page_setup;
    ui.set_sheet_pdf_range(i18n::fill(words.pdf_range, "range", &line).into());
    ui.set_sheet_pdf_orientation(i32::from(setup.landscape));
    ui.set_sheet_pdf_scale(scale_choice(&setup));
    ui.set_sheet_pdf_paper(i32::from(paper_is_letter()));
    ui.set_sheet_pdf_grid(i32::from(setup.grid_lines));
    ui.set_sheet_pdf_title_row(0);
    shell.sheet_pdf = Some(Open {
        id,
        percent: setup.scale,
    });
    ui.set_sheet_pdf_open(true);
}

pub(crate) fn cancel(ui: &AppWindow, shell: &mut Shell) {
    shell.sheet_pdf = None;
    ui.set_sheet_pdf_open(false);
    if shell.active_surface().is_some() {
        ui.invoke_focus_document();
    }
}

/// The text a failed export says.
fn failure_text(words: &aster_shell::i18n_csv::CsvStrings, error: &SheetPdfError) -> String {
    match error {
        SheetPdfError::Nothing | SheetPdfError::NotASheet => words.pdf_nothing.to_owned(),
        SheetPdfError::TooManyPages(_) => i18n::fill(
            words.pdf_too_many,
            "count",
            &super::group_digits(PDF_MAX_PAGES),
        ),
        SheetPdfError::Write(reason) => reason.clone(),
    }
}

/// OK: ask where to save and write the PDF.
pub(crate) fn accept(ui: &AppWindow, shell: &mut Shell) {
    let Some(Open { id, percent }) = shell.sheet_pdf.take() else {
        ui.set_sheet_pdf_open(false);
        return;
    };
    ui.set_sheet_pdf_open(false);
    let language = shell.language;
    let words = language.csv_strings();
    let strings = language.strings();
    let (workbook, sheet, suggested) = {
        let title = shell
            .tabs
            .get(id)
            .map(|tab| tab.title.clone())
            .unwrap_or_default();
        let existing = shell
            .contents
            .get(&id)
            .and_then(|c| c.path().map(ToOwned::to_owned));
        let Some(Content::Sheet(tab)) = shell.contents.get(&id) else {
            return;
        };
        let mut suggested = existing.unwrap_or_else(|| files::suggested_file_name(&title));
        suggested.set_extension("pdf");
        (
            tab.view.workbook().clone(),
            tab.view.sheet_index(),
            suggested,
        )
    };
    let chart_words = match shell.contents.get(&id) {
        Some(Content::Sheet(tab)) => tab.chart_words.clone(),
        _ => Default::default(),
    };
    let page = if ui.get_sheet_pdf_paper() == 1 {
        PdfPage::LETTER
    } else {
        PdfPage::A4
    };
    let options = SheetPdfOptions {
        page_width_pt: page.width_pt,
        page_height_pt: page.height_pt,
        landscape: ui.get_sheet_pdf_orientation() == 1,
        margin_pt: 43.0,
        scale: match ui.get_sheet_pdf_scale() {
            1 => PdfScale::FitWidth,
            2 => PdfScale::FitPage,
            _ => PdfScale::Percent(percent),
        },
        grid_lines: ui.get_sheet_pdf_grid() == 1,
        repeat_title_row: ui.get_sheet_pdf_title_row() == 1,
        footer: words.pdf_page_of.to_owned(),
        chart_words,
    };
    // A test names the file itself, so that no file dialog opens.
    #[cfg(test)]
    if let Some(target) = shell.sheet_export_target.take() {
        let written = export_sheet_pdf(workbook, sheet, &options)
            .map_err(|error| failure_text(words, &error))
            .and_then(|bytes| {
                aster_storage::write_atomically(&target, &bytes).map_err(|err| err.to_string())
            });
        if let Err(reason) = written {
            failed(ui, shell, &target, reason);
        }
        return;
    }
    let weak = ui.as_weak();
    let _ = slint::spawn_local(async move {
        let types = [FileType {
            name: strings.file_type_pdf,
            extensions: &["pdf"],
        }];
        let Some(path) =
            dialogs::pick_file_to_save(strings.menu_export_pdf, &suggested, &types).await
        else {
            return;
        };
        // Drawing every page takes a moment.
        std::thread::spawn(move || {
            let written = export_sheet_pdf(workbook, sheet, &options)
                .map_err(|error| failure_text(words, &error))
                .and_then(|bytes| {
                    aster_storage::write_atomically(&path, &bytes).map_err(|err| err.to_string())
                });
            if let Err(reason) = written {
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    deliver(
                        ui,
                        Box::new(move |ui, shell| failed(ui, shell, &path, reason)),
                    );
                });
            }
        });
    });
}

fn failed(ui: &AppWindow, shell: &mut Shell, path: &std::path::Path, reason: String) {
    let strings = shell.language.strings();
    let title = i18n::fill(strings.export_failed, "name", &files::display_name(path));
    show_dialog(ui, shell, 2, title, reason);
}
