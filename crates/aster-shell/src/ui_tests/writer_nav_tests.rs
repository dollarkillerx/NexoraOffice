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
