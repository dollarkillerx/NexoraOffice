//! Copies the texts of `i18n_cells` into the `CellsText` layer of the window
//! (generated from the table of texts: one line per text).

use super::{AppWindow, CellsText};
use slint::ComponentHandle;

/// Put the texts of a language into the window (called with the others when
/// the language is chosen).
pub(crate) fn install_text(ui: &AppWindow, language: aster_shell::i18n::Language) {
    let t = ui.global::<CellsText>();
    let s = language.cells_strings();
    t.set_t_ok(s.ok.into());
    t.set_t_cancel(s.cancel.into());
    t.set_t_menu_paste_special(s.menu_paste_special.into());
    t.set_t_menu_paste_values(s.menu_paste_values.into());
    t.set_t_menu_paste_formats(s.menu_paste_formats.into());
    t.set_t_menu_paste_transpose(s.menu_paste_transpose.into());
    t.set_t_menu_painter(s.menu_painter.into());
    t.set_t_menu_link(s.menu_link.into());
    t.set_t_menu_link_edit(s.menu_link_edit.into());
    t.set_t_menu_link_remove(s.menu_link_remove.into());
    t.set_t_menu_link_open(s.menu_link_open.into());
    t.set_t_menu_insert_cells(s.menu_insert_cells.into());
    t.set_t_menu_delete_cells(s.menu_delete_cells.into());
    t.set_t_ps_title(s.ps_title.into());
    t.set_t_ps_paste(s.ps_paste.into());
    t.set_t_ps_what(s.ps_what.into());
    t.set_t_ps_all(s.ps_all.into());
    t.set_t_ps_formulas(s.ps_formulas.into());
    t.set_t_ps_values(s.ps_values.into());
    t.set_t_ps_formats(s.ps_formats.into());
    t.set_t_ps_comments(s.ps_comments.into());
    t.set_t_ps_validation(s.ps_validation.into());
    t.set_t_ps_widths(s.ps_widths.into());
    t.set_t_ps_formulas_nf(s.ps_formulas_nf.into());
    t.set_t_ps_values_nf(s.ps_values_nf.into());
    t.set_t_ps_all_but_borders(s.ps_all_but_borders.into());
    t.set_t_ps_operation(s.ps_operation.into());
    t.set_t_ps_op_none(s.ps_op_none.into());
    t.set_t_ps_op_add(s.ps_op_add.into());
    t.set_t_ps_op_sub(s.ps_op_sub.into());
    t.set_t_ps_op_mul(s.ps_op_mul.into());
    t.set_t_ps_op_div(s.ps_op_div.into());
    t.set_t_ps_skip_blanks(s.ps_skip_blanks.into());
    t.set_t_ps_transpose(s.ps_transpose.into());
    t.set_t_ps_external(s.ps_external.into());
    t.set_t_ps_merged(s.ps_merged.into());
    t.set_t_ps_nothing(s.ps_nothing.into());
    t.set_t_lk_title_insert(s.lk_title_insert.into());
    t.set_t_lk_title_edit(s.lk_title_edit.into());
    t.set_t_lk_kind_address(s.lk_kind_address.into());
    t.set_t_lk_kind_place(s.lk_kind_place.into());
    t.set_t_lk_address(s.lk_address.into());
    t.set_t_lk_sheet(s.lk_sheet.into());
    t.set_t_lk_cell(s.lk_cell.into());
    t.set_t_lk_display(s.lk_display.into());
    t.set_t_lk_tooltip(s.lk_tooltip.into());
    t.set_t_lk_empty(s.lk_empty.into());
    t.set_t_lk_no_place(s.lk_no_place.into());
    t.set_t_lk_formula(s.lk_formula.into());
    t.set_t_lk_refused(s.lk_refused.into());
    t.set_t_lk_missing(s.lk_missing.into());
    t.set_t_ic_insert(s.ic_insert.into());
    t.set_t_ic_delete(s.ic_delete.into());
    t.set_t_ic_shift_right(s.ic_shift_right.into());
    t.set_t_ic_shift_down(s.ic_shift_down.into());
    t.set_t_ic_shift_left(s.ic_shift_left.into());
    t.set_t_ic_shift_up(s.ic_shift_up.into());
    t.set_t_ic_row(s.ic_row.into());
    t.set_t_ic_column(s.ic_column.into());
    t.set_t_ic_merged(s.ic_merged.into());
    t.set_t_ic_filter(s.ic_filter.into());
    t.set_t_painter_on(s.painter_on.into());
    t.set_t_painter_sticky(s.painter_sticky.into());
    t.set_t_link_tip_open(s.link_tip_open.into());
    t.set_t_menu_zoom_in(s.menu_zoom_in.into());
    t.set_t_menu_zoom_out(s.menu_zoom_out.into());
    t.set_t_menu_zoom_reset(s.menu_zoom_reset.into());
}
