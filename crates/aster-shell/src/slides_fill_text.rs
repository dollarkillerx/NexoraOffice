//! Copies the texts of `i18n_fill` into the `FillText` layer of the window
//! (generated from the table of texts: one line per text).

use super::{AppWindow, FillText};
use slint::ComponentHandle;

/// Put the texts of a language into the window (called with the others when
/// the language is chosen).
pub(crate) fn install_text(ui: &AppWindow, language: aster_shell::i18n::Language) {
    let t = ui.global::<FillText>();
    let s = language.fill_strings();
    t.set_t_menu_picture_fill(s.menu_picture_fill.into());
    t.set_t_menu_picture_stretch(s.menu_picture_stretch.into());
    t.set_t_menu_picture_tile(s.menu_picture_tile.into());
    t.set_t_menu_shadow(s.menu_shadow.into());
    t.set_t_shadow_none(s.shadow_none.into());
    t.set_t_shadow_br(s.shadow_br.into());
    t.set_t_shadow_b(s.shadow_b.into());
    t.set_t_shadow_bl(s.shadow_bl.into());
    t.set_t_shadow_r(s.shadow_r.into());
    t.set_t_shadow_c(s.shadow_c.into());
    t.set_t_shadow_l(s.shadow_l.into());
    t.set_t_shadow_tr(s.shadow_tr.into());
    t.set_t_shadow_t(s.shadow_t.into());
    t.set_t_shadow_tl(s.shadow_tl.into());
    t.set_t_shadow_options(s.shadow_options.into());
    t.set_t_menu_arrow_width_start(s.menu_arrow_width_start.into());
    t.set_t_menu_arrow_length_start(s.menu_arrow_length_start.into());
    t.set_t_menu_arrow_width_end(s.menu_arrow_width_end.into());
    t.set_t_menu_arrow_length_end(s.menu_arrow_length_end.into());
    t.set_t_menu_smart_guides(s.menu_smart_guides.into());
    t.set_t_menu_guides(s.menu_guides.into());
    t.set_t_menu_guide_add_v(s.menu_guide_add_v.into());
    t.set_t_menu_guide_add_h(s.menu_guide_add_h.into());
    t.set_t_menu_guide_clear(s.menu_guide_clear.into());
    t.set_t_grad_kind(s.grad_kind.into());
    t.set_t_grad_linear(s.grad_linear.into());
    t.set_t_grad_radial(s.grad_radial.into());
    t.set_t_grad_rect(s.grad_rect.into());
    t.set_t_grad_path(s.grad_path.into());
    t.set_t_grad_focus(s.grad_focus.into());
    t.set_t_focus_center(s.focus_center.into());
    t.set_t_focus_tl(s.focus_tl.into());
    t.set_t_focus_tr(s.focus_tr.into());
    t.set_t_focus_bl(s.focus_bl.into());
    t.set_t_focus_br(s.focus_br.into());
    t.set_t_grad_rotate(s.grad_rotate.into());
    t.set_t_grad_scaled(s.grad_scaled.into());
    t.set_t_grad_differs(s.grad_differs.into());
    t.set_t_grad_transparency(s.grad_transparency.into());
    t.set_t_grad_err_transparency(s.grad_err_transparency.into());
    t.set_t_grad_background_more(s.grad_background_more.into());
    t.set_t_pic_fill_unreadable(s.pic_fill_unreadable.into());
    t.set_t_pic_fill_large(s.pic_fill_large.into());
    t.set_t_shadow_title(s.shadow_title.into());
    t.set_t_shadow_colour(s.shadow_colour.into());
    t.set_t_shadow_transparency(s.shadow_transparency.into());
    t.set_t_shadow_blur(s.shadow_blur.into());
    t.set_t_shadow_distance(s.shadow_distance.into());
    t.set_t_shadow_angle(s.shadow_angle.into());
    t.set_t_shadow_rotate(s.shadow_rotate.into());
    t.set_t_shadow_differs(s.shadow_differs.into());
    t.set_t_shadow_err_colour(s.shadow_err_colour.into());
    t.set_t_shadow_err_transparency(s.shadow_err_transparency.into());
    t.set_t_shadow_err_blur(s.shadow_err_blur.into());
    t.set_t_shadow_err_distance(s.shadow_err_distance.into());
    t.set_t_shadow_err_angle(s.shadow_err_angle.into());
    t.set_t_guide_status_v(s.guide_status_v.into());
    t.set_t_guide_status_h(s.guide_status_h.into());
    t.set_t_guide_status_delete(s.guide_status_delete.into());
}
