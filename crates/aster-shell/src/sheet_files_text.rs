//! Copies the texts of `i18n_csv` into the `CsvText` layer of the window
//! (generated from the table of texts: one line per text).

use super::{AppWindow, CsvText};
use slint::ComponentHandle;

/// Put the texts of a language into the window (called with the others when
/// the language is chosen).
pub(crate) fn install_text(ui: &AppWindow, language: aster_shell::i18n::Language) {
    let t = ui.global::<CsvText>();
    let s = language.csv_strings();
    t.set_t_menu_export_csv(s.menu_export_csv.into());
    t.set_t_menu_export_csv_bom(s.menu_export_csv_bom.into());
    t.set_t_menu_export_tsv(s.menu_export_tsv.into());
    t.set_t_menu_save_as_workbook(s.menu_save_as_workbook.into());
    t.set_t_menu_csv_import(s.menu_csv_import.into());
    t.set_t_file_type_csv(s.file_type_csv.into());
    t.set_t_loss_title(s.loss_title.into());
    t.set_t_loss_body(s.loss_body.into());
    t.set_t_loss_keep(s.loss_keep.into());
    t.set_t_loss_sheets(s.loss_sheets.into());
    t.set_t_loss_formats(s.loss_formats.into());
    t.set_t_loss_merges(s.loss_merges.into());
    t.set_t_loss_formulas(s.loss_formulas.into());
    t.set_t_loss_comments(s.loss_comments.into());
    t.set_t_loss_pictures(s.loss_pictures.into());
    t.set_t_loss_other(s.loss_other.into());
    t.set_t_list_separator(s.list_separator.into());
    t.set_t_partial_title(s.partial_title.into());
    t.set_t_partial_note(s.partial_note.into());
    t.set_t_left_rows(s.left_rows.into());
    t.set_t_left_columns(s.left_columns.into());
    t.set_t_left_cut(s.left_cut.into());
    t.set_t_left_cells(s.left_cells.into());
    t.set_t_left_bytes(s.left_bytes.into());
    t.set_t_left_save(s.left_save.into());
    t.set_t_unterminated(s.unterminated.into());
    t.set_t_format_label(s.format_label.into());
    t.set_t_guessed_note(s.guessed_note.into());
    t.set_t_delim_comma(s.delim_comma.into());
    t.set_t_delim_semicolon(s.delim_semicolon.into());
    t.set_t_delim_tab(s.delim_tab.into());
    t.set_t_delim_pipe(s.delim_pipe.into());
    t.set_t_import_title(s.import_title.into());
    t.set_t_import_delimiter(s.import_delimiter.into());
    t.set_t_import_encoding(s.import_encoding.into());
    t.set_t_import_preview(s.import_preview.into());
    t.set_t_import_ok(s.import_ok.into());
    t.set_t_import_modified_title(s.import_modified_title.into());
    t.set_t_import_modified_body(s.import_modified_body.into());
    t.set_t_pdf_title(s.pdf_title.into());
    t.set_t_pdf_orientation(s.pdf_orientation.into());
    t.set_t_pdf_portrait(s.pdf_portrait.into());
    t.set_t_pdf_landscape(s.pdf_landscape.into());
    t.set_t_pdf_scale(s.pdf_scale.into());
    t.set_t_pdf_scale_100(s.pdf_scale_100.into());
    t.set_t_pdf_scale_width(s.pdf_scale_width.into());
    t.set_t_pdf_scale_page(s.pdf_scale_page.into());
    t.set_t_pdf_paper(s.pdf_paper.into());
    t.set_t_pdf_grid(s.pdf_grid.into());
    t.set_t_pdf_title_row(s.pdf_title_row.into());
    t.set_t_pdf_range(s.pdf_range.into());
    t.set_t_pdf_range_area(s.pdf_range_area.into());
    t.set_t_pdf_page_of(s.pdf_page_of.into());
    t.set_t_pdf_nothing(s.pdf_nothing.into());
    t.set_t_pdf_too_many(s.pdf_too_many.into());
    t.set_t_button_export(s.button_export.into());
}
