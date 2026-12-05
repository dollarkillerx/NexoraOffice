//! The dialogs of Markdown, Word and Sheets tabs, as one set: whether one is
//! open, and closing all of them without applying anything when another tab
//! comes to the front (a file opened from the Finder, the single-instance
//! hand-over, a tab closed from the menu, a recovered file).
//!
//! A dialog belongs to the tab it was opened in. Pressing OK in one after
//! another tab came to the front would find the wrong document (the apply
//! code refuses, but the dialog should not stay on the screen); this is the
//! counterpart of `slides_dialogs::close_all` for the other kinds. It is
//! called from `after_tab_change`, the one place that notices a different
//! tab in front.
//!
//! The dialogs are the ones with their own cancel (Escape, the Cancel
//! button): each is closed by the function its Cancel runs, so the state the
//! dialog keeps in the shell goes with it. Menus and popups that close
//! themselves on a click elsewhere (the filter list, the cell drop-down, the
//! recent-file menus) are not listed.

use super::{
    AppWindow, Shell, hide_prompt, sheet_files, sheet_pdf_ui, writer_borders, writer_dialogs,
    writer_lists, writer_marginal, writer_nav, writer_styles,
};

/// Whether a dialog of a Markdown, Word or Sheets tab is open.
pub(crate) fn any_open(ui: &AppWindow) -> bool {
    ui.get_prompt_open()
        || ui.get_link_open()
        || ui.get_split_open()
        || ui.get_reviewer_open()
        || ui.get_para_open()
        || ui.get_font_open()
        || ui.get_bs_open()
        || ui.get_pb_open()
        || ui.get_crop_open()
        || ui.get_sz_open()
        || ui.get_page_open()
        || ui.get_pn_open()
        || ui.get_toc_open()
        || ui.get_bm_open()
        || ui.get_sty_open()
        || ui.get_ll_open()
        || ui.get_tstop_open()
        || ui.get_encoding_open()
        || ui.get_copy_open()
        || ui.get_csv_import_open()
        || ui.get_sheet_pdf_open()
}

/// Close every dialog of a Markdown, Word or Sheets tab without applying
/// it (as Cancel does).
pub(crate) fn close_all(ui: &AppWindow, shell: &mut Shell) {
    if !any_open(ui) {
        return;
    }
    if ui.get_csv_import_open() {
        sheet_files::cancel_import(ui, shell);
    }
    if ui.get_sheet_pdf_open() {
        sheet_pdf_ui::cancel(ui, shell);
    }
    if ui.get_prompt_open() {
        hide_prompt(ui, shell);
    }
    if ui.get_link_open() {
        ui.set_link_open(false);
        shell.link_edit = None;
        shell.doc_link_for = None;
    }
    if ui.get_split_open() {
        ui.set_split_open(false);
        shell.doc_split_for = None;
    }
    if ui.get_reviewer_open() {
        ui.set_reviewer_open(false);
    }
    if ui.get_para_open() {
        writer_dialogs::cancel_paragraph(ui, shell);
    }
    if ui.get_font_open() {
        writer_dialogs::cancel_font(ui, shell);
    }
    if ui.get_bs_open() {
        writer_dialogs::cancel_borders(ui, shell);
    }
    if ui.get_pb_open() {
        writer_borders::cancel(ui, shell);
    }
    if ui.get_crop_open() {
        writer_dialogs::cancel_crop(ui, shell);
    }
    if ui.get_sz_open() {
        writer_dialogs::cancel_sizes(ui, shell);
    }
    if ui.get_page_open() {
        ui.set_page_open(false);
        shell.doc_page = None;
    }
    if ui.get_pn_open() {
        writer_marginal::cancel_number(ui, shell);
    }
    if ui.get_toc_open() {
        writer_nav::cancel_toc(ui, shell);
    }
    if ui.get_bm_open() {
        writer_nav::close_bookmarks(ui, shell);
    }
    if ui.get_sty_open() {
        writer_styles::style_close(ui, shell);
    }
    if ui.get_ll_open() {
        writer_lists::level_close(ui, shell);
    }
    if ui.get_tstop_open() {
        writer_styles::tab_cancel(ui, shell);
    }
    if ui.get_encoding_open() {
        shell.encoding_for = None;
        ui.set_encoding_open(false);
    }
    if ui.get_copy_open() {
        shell.move_copy = None;
        ui.set_copy_open(false);
    }
}
