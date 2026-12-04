//! UI tests of the characters, paragraphs and text boxes of a presentation
//! in the window (batch 3): the installed fonts on the toolbar and in More
//! Fonts…, the character formats of the Format menu with their check
//! marks, change case, clear formatting, Copy and Paste Formatting, the
//! Bullets and Numbering, Indent and Text Box dialogs, Character Spacing, and
//! "3 of 12" in the find bar. Every command is driven through the window's
//! callbacks and the presentation and the menu state are checked. The list of
//! installed fonts is a fixed one, so the machine's fonts do not matter.

use super::*;
use aster_slides::{AutoFit, BulletSize, Caps, UnderlineKind};
use aster_surface::slide_view::{BulletChoice, Strike};
use aster_text::FamilyInfo;

fn choose(ui: &AppWindow, code: i32) {
    ui.invoke_format(code);
    ui.invoke_menu_marks();
}

fn undo(ui: &AppWindow) {
    ui.invoke_edit_undo();
}

fn strings(app: &App) -> &'static aster_shell::i18n::Strings {
    app.shell.borrow().language.strings()
}

fn after_change_in(app: &App) {
    let mut shell = app.shell.borrow_mut();
    slides_ui::after_change(&app.ui, &mut shell);
}

fn depth(app: &App) -> usize {
    with_slides(app, |tab| tab.view.depth())
}

/// Text typed into shape `shape` of the slide, which ends up selected as a
/// whole (so that the commands act on all of its text).
fn with_text_in(app: &App, shape: usize, text: &str) {
    with_slides(app, |tab| {
        tab.view.select_shape(shape);
        tab.view.enter(false);
        tab.view.type_text(text);
        tab.view.select_shape(shape);
    });
    after_change_in(app);
}

fn with_text(app: &App, text: &str) {
    with_text_in(app, 0, text);
}

fn char_state(app: &App) -> aster_surface::slide_view::CharState {
    with_slides(app, |tab| tab.view.char_state().expect("text to look at"))
}

fn look(app: &App) -> aster_surface::slide_view::TextLook {
    with_slides(app, |tab| tab.view.look().expect("text to look at"))
}

fn body_text(app: &App, shape: usize) -> String {
    with_slides(app, |tab| {
        tab.view.presentation().slides[tab.view.current()].shapes[shape]
            .text
            .as_ref()
            .map(|b| b.plain_text())
            .unwrap_or_default()
    })
}

fn form_row_text(ui: &AppWindow, row: usize) -> String {
    ui.global::<SlideForm>()
        .get_rows()
        .row_data(row)
        .map(|r| r.text.to_string())
        .unwrap_or_default()
}

fn form_row_selected(ui: &AppWindow, row: usize) -> i32 {
    ui.global::<SlideForm>()
        .get_rows()
        .row_data(row)
        .map_or(-2, |r| r.selected)
}

fn type_in_form(ui: &AppWindow, row: usize, text: &str) {
    ui.global::<SlideForm>()
        .invoke_edited(row as i32, text.into());
}

fn family(name: &str, localized: &[(&str, &str)]) -> FamilyInfo {
    FamilyInfo {
        name: name.to_owned(),
        localized: localized
            .iter()
            .map(|(tag, name)| ((*tag).to_owned(), (*name).to_owned()))
            .collect(),
        han: false,
        kana: false,
        hangul: false,
        latin: true,
    }
}

fn fixed_fonts() {
    slides_chars::set_installed(vec![
        family("Alpha Sans", &[("zh-CN", "阿尔法体")]),
        family("Beta Serif", &[]),
        family("Gamma Mono", &[("ja", "ガンマ")]),
    ]);
}

fn toolbar_fonts(ui: &AppWindow) -> Vec<String> {
    let items = ui.get_toolbar_items();
    let item = (0..items.row_count())
        .filter_map(|i| items.row_data(i))
        .find(|item| item.command == Command::FontFamily.id())
        .expect("the font field");
    (0..item.options.row_count())
        .filter_map(|i| item.options.row_data(i))
        .map(|s| s.to_string())
        .collect()
}

#[test]
fn the_toolbar_lists_every_installed_family_by_its_name_in_the_language() {
    let app = slides_app();
    let ui = &app.ui;
    with_text(&app, "one");
    fixed_fonts();
    after_change_in(&app);
    let list = toolbar_fonts(ui);
    // The interface starts in Simplified Chinese: the name the font gives
    // for it, else the family name.
    for shown in ["阿尔法体", "Beta Serif", "Gamma Mono"] {
        assert!(list.iter().any(|name| name == shown), "{shown} {list:?}");
    }
    // The stored name is the family's own.
    let index = list.iter().position(|n| n == "阿尔法体").unwrap();
    ui.invoke_toolbar_option(Command::FontFamily.id(), index as i32);
    assert_eq!(look(&app).font.as_deref(), Some("Alpha Sans"));
    // The field shows the translated name again.
    let items = ui.get_toolbar_items();
    let field = (0..items.row_count())
        .filter_map(|i| items.row_data(i))
        .find(|item| item.command == Command::FontFamily.id())
        .unwrap();
    assert_eq!(field.text.as_str(), "阿尔法体");
    undo(ui);
    assert_ne!(look(&app).font.as_deref(), Some("Alpha Sans"));
}

#[test]
fn more_fonts_searches_the_names_in_every_language_and_applies_one() {
    let app = slides_app();
    let ui = &app.ui;
    fixed_fonts();
    with_text(&app, "one");
    let start = depth(&app);
    choose(ui, 253);
    assert!(ui.global::<SlideForm>().get_open());
    let all = ui.global::<SlideForm>().get_rows().row_data(1).unwrap();
    assert!(all.options.row_count() >= 3);
    // A search finds a family by a name it has in another language.
    type_in_form(ui, 0, "ガンマ");
    let found = ui.global::<SlideForm>().get_rows().row_data(1).unwrap();
    assert_eq!(found.options.row_count(), 1);
    // OK with nothing chosen says so and stays.
    ui.global::<SlideForm>().invoke_accept();
    assert!(ui.global::<SlideForm>().get_open());
    assert_eq!(
        ui.global::<SlideForm>().get_problem().as_str(),
        strings(&app).sx_err_pick
    );
    ui.global::<SlideForm>().invoke_chose(1, 0);
    ui.global::<SlideForm>().invoke_accept();
    assert!(!ui.global::<SlideForm>().get_open());
    assert_eq!(look(&app).font.as_deref(), Some("Gamma Mono"));
    assert_eq!(depth(&app), start + 1);
    undo(ui);
    assert_eq!(depth(&app), start);
    // Cancel changes nothing.
    choose(ui, 253);
    ui.global::<SlideForm>().invoke_cancel();
    assert!(!ui.global::<SlideForm>().get_open());
    assert_eq!(depth(&app), start);
}

#[test]
fn the_character_formats_are_checked_from_the_text_and_toggle() {
    let app = slides_app();
    let ui = &app.ui;
    let menu = ui.global::<SlideMenu>();
    assert!(!menu.get_can_char());
    with_text(&app, "one two");
    assert!(menu.get_can_char());
    // Kinds of underline: the checked one switches off.
    choose(ui, 205);
    assert_eq!(
        char_state(&app).underline,
        Some(Some(UnderlineKind::Dashed))
    );
    assert!(menu.get_mk_ul_4() && !menu.get_mk_ul_0());
    choose(ui, 206);
    assert!(menu.get_mk_ul_5() && !menu.get_mk_ul_4());
    choose(ui, 206);
    assert_eq!(char_state(&app).underline, Some(None));
    assert!(!menu.get_mk_ul_5());
    // Double strikethrough and the single item are one thing: either on
    // switches the other's line to its own kind.
    choose(ui, 208);
    assert_eq!(char_state(&app).strike, Some(Strike::Double));
    assert!(menu.get_mk_strike_dbl());
    ui.invoke_sheet_format(3);
    assert_eq!(char_state(&app).strike, Some(Strike::None));
    ui.invoke_sheet_format(3);
    assert_eq!(char_state(&app).strike, Some(Strike::Single));
    assert!(!menu.get_mk_strike_dbl());
    // Capitals.
    choose(ui, 209);
    assert_eq!(char_state(&app).caps, Some(Caps::Small));
    assert!(menu.get_mk_small_caps() && !menu.get_mk_all_caps());
    choose(ui, 210);
    assert!(menu.get_mk_all_caps() && !menu.get_mk_small_caps());
    choose(ui, 210);
    assert_eq!(char_state(&app).caps, Some(Caps::None));
    // Character spacing (PowerPoint's values) and its marks.
    choose(ui, 211);
    assert_eq!(char_state(&app).spacing, Some(-3.0));
    assert!(menu.get_mk_sp_0());
    choose(ui, 215);
    assert_eq!(char_state(&app).spacing, Some(6.0));
    assert!(menu.get_mk_sp_4() && !menu.get_mk_sp_0());
    choose(ui, 213);
    assert!(menu.get_mk_sp_2());
    // Highlight.
    choose(ui, 225);
    assert_eq!(
        char_state(&app).highlight,
        Some(Some([0xFF, 0xFF, 0x00, 0xFF]))
    );
    assert!(menu.get_mk_hl_0() && !menu.get_mk_hl_none());
    choose(ui, 233);
    assert_eq!(char_state(&app).highlight, Some(None));
    assert!(menu.get_mk_hl_none());
    // Every command was one step of undo.
    let steps = depth(&app);
    undo(ui);
    assert_eq!(depth(&app), steps - 1);
}

#[test]
fn a_format_that_changes_nothing_leaves_the_marks_as_the_text_has_them() {
    let app = slides_app();
    let ui = &app.ui;
    let menu = ui.global::<SlideMenu>();
    with_text(&app, "one");
    // Spacing normal on text that has it: nothing changes, nothing is
    // undone, and the check stays on.
    choose(ui, 213);
    let steps = depth(&app);
    choose(ui, 213);
    assert_eq!(depth(&app), steps);
    assert!(menu.get_mk_sp_2());
}

#[test]
fn change_case_and_clear_formatting() {
    let app = slides_app();
    let ui = &app.ui;
    with_text(&app, "hello world");
    choose(ui, 240);
    assert_eq!(body_text(&app, 0), "HELLO WORLD");
    choose(ui, 241);
    assert_eq!(body_text(&app, 0), "hello world");
    choose(ui, 242);
    assert_eq!(body_text(&app, 0), "Hello World");
    choose(ui, 243);
    assert_eq!(body_text(&app, 0), "Hello world");
    choose(ui, 244);
    assert_eq!(body_text(&app, 0), "hELLO WORLD");
    undo(ui);
    assert_eq!(body_text(&app, 0), "Hello world");
    // Clear formatting takes the marks off.
    choose(ui, 205);
    choose(ui, 225);
    assert!(char_state(&app).underline != Some(None));
    choose(ui, 245);
    let state = char_state(&app);
    assert_eq!(state.underline, Some(None));
    assert_eq!(state.highlight, Some(None));
    assert_eq!(body_text(&app, 0), "Hello world");
}

#[test]
fn copy_formatting_is_kept_for_any_tab_and_pastes_as_one_step() {
    let app = slides_app();
    let ui = &app.ui;
    let menu = ui.global::<SlideMenu>();
    with_text_in(&app, 0, "from");
    with_text_in(&app, 1, "to");
    // Nothing kept yet: paste is off.
    with_slides(&app, |tab| tab.view.select_shape(0));
    after_change_in(&app);
    assert!(menu.get_can_copy_look());
    assert!(!menu.get_can_paste_look());
    ui.invoke_sheet_format(0);
    choose(ui, 205);
    choose(ui, 246);
    assert!(menu.get_can_paste_look());
    with_slides(&app, |tab| tab.view.select_shape(1));
    after_change_in(&app);
    assert!(!look(&app).bold);
    let steps = depth(&app);
    choose(ui, 247);
    assert!(look(&app).bold);
    assert_eq!(
        char_state(&app).underline,
        Some(Some(UnderlineKind::Dashed))
    );
    assert_eq!(depth(&app), steps + 1);
    undo(ui);
    assert!(!look(&app).bold);
    assert_eq!(depth(&app), steps);
}

#[test]
fn the_bullets_dialog_opens_with_the_state_and_applies_what_changed_as_one_step() {
    let app = slides_app();
    let ui = &app.ui;
    let s = strings(&app);
    let menu = ui.global::<SlideMenu>();
    assert!(!menu.get_can_bullets());
    with_text(&app, "one");
    assert!(menu.get_can_bullets());
    choose(ui, 250);
    assert!(ui.global::<SlideForm>().get_open());
    assert_eq!(
        ui.global::<SlideForm>().get_title().as_str(),
        s.sx_bul_title
    );
    // Nothing changed: OK does nothing.
    let steps = depth(&app);
    ui.global::<SlideForm>().invoke_accept();
    assert!(!ui.global::<SlideForm>().get_open());
    assert_eq!(depth(&app), steps);
    // Numbers of the fifth scheme (roman capitals) from 3, in a colour at
    // half the size: one step.
    choose(ui, 250);
    let schemes = ui.global::<SlideForm>().get_rows().row_data(2).unwrap();
    assert_eq!(
        schemes.options.row_data(4).unwrap().as_str(),
        "I.  II.  III."
    );
    ui.global::<SlideForm>().invoke_chose(2, 4);
    type_in_form(ui, 3, "3");
    type_in_form(ui, 4, "1F6FEB");
    type_in_form(ui, 5, "50");
    ui.global::<SlideForm>().invoke_accept();
    assert!(!ui.global::<SlideForm>().get_open());
    assert_eq!(depth(&app), steps + 1);
    let state = with_slides(&app, |tab| tab.view.bullet_state().unwrap());
    assert_eq!(
        state.choice,
        Some(BulletChoice::Number {
            scheme: "romanUcPeriod".into(),
            start: 3
        })
    );
    assert_eq!(state.color, Some(Some([0x1F, 0x6F, 0xEB, 0xFF])));
    assert_eq!(state.size, Some(BulletSize::Percent(0.5)));
    // Opened again it shows them; a bullet character takes the numbers away.
    choose(ui, 250);
    assert_eq!(form_row_selected(ui, 2), 4);
    assert_eq!(form_row_text(ui, 3), "3");
    assert_eq!(form_row_text(ui, 4), "1F6FEB");
    assert_eq!(form_row_text(ui, 5), "50");
    ui.global::<SlideForm>().invoke_chose(0, 2);
    assert_eq!(form_row_selected(ui, 2), -1);
    ui.global::<SlideForm>().invoke_accept();
    let state = with_slides(&app, |tab| tab.view.bullet_state().unwrap());
    assert_eq!(
        state.choice,
        Some(BulletChoice::Char {
            text: "◦".into(),
            font: Some("Arial".into())
        })
    );
    undo(ui);
    let state = with_slides(&app, |tab| tab.view.bullet_state().unwrap());
    assert!(matches!(state.choice, Some(BulletChoice::Number { .. })));
}

#[test]
fn a_wrong_value_in_the_bullets_dialog_is_said_and_the_dialog_stays() {
    let app = slides_app();
    let ui = &app.ui;
    let s = strings(&app);
    with_text(&app, "one");
    choose(ui, 250);
    // "Other" with two characters.
    ui.global::<SlideForm>().invoke_chose(0, 7);
    type_in_form(ui, 1, "ab");
    ui.global::<SlideForm>().invoke_accept();
    assert!(ui.global::<SlideForm>().get_open());
    assert_eq!(
        ui.global::<SlideForm>().get_problem().as_str(),
        s.sx_err_char
    );
    type_in_form(ui, 1, "★");
    type_in_form(ui, 4, "12345");
    ui.global::<SlideForm>().invoke_accept();
    assert_eq!(
        ui.global::<SlideForm>().get_problem().as_str(),
        s.sx_err_colour
    );
    type_in_form(ui, 4, "");
    type_in_form(ui, 5, "900");
    ui.global::<SlideForm>().invoke_accept();
    assert_eq!(
        ui.global::<SlideForm>().get_problem().as_str(),
        s.sx_err_percent
    );
    type_in_form(ui, 5, "");
    ui.global::<SlideForm>().invoke_accept();
    assert!(!ui.global::<SlideForm>().get_open());
    let state = with_slides(&app, |tab| tab.view.bullet_state().unwrap());
    assert_eq!(
        state.choice,
        Some(BulletChoice::Char {
            text: "★".into(),
            font: Some("Arial".into())
        })
    );
    // Escape and Cancel change nothing.
    let steps = depth(&app);
    choose(ui, 250);
    ui.global::<SlideForm>().invoke_chose(0, 0);
    ui.global::<SlideForm>().invoke_cancel();
    assert_eq!(depth(&app), steps);
}

#[test]
fn the_indent_dialog_takes_centimetres_and_one_step_of_undo() {
    let app = slides_app();
    let ui = &app.ui;
    with_text(&app, "one");
    let steps = depth(&app);
    choose(ui, 251);
    assert!(ui.global::<SlideForm>().get_open());
    type_in_form(ui, 0, "2");
    type_in_form(ui, 1, "-1");
    ui.global::<SlideForm>().invoke_accept();
    assert!(!ui.global::<SlideForm>().get_open());
    assert_eq!(depth(&app), steps + 1);
    let state = with_slides(&app, |tab| tab.view.indent_state().unwrap());
    assert_eq!(state.left, Some(720_000));
    assert_eq!(state.first_line, Some(-360_000));
    // It shows them in centimetres; a word where a number goes is said.
    choose(ui, 251);
    assert_eq!(form_row_text(ui, 0), "2");
    assert_eq!(form_row_text(ui, 1), "-1");
    type_in_form(ui, 0, "wide");
    ui.global::<SlideForm>().invoke_accept();
    assert!(ui.global::<SlideForm>().get_open());
    assert!(!ui.global::<SlideForm>().get_problem().is_empty());
    type_in_form(ui, 0, "500");
    ui.global::<SlideForm>().invoke_accept();
    assert!(ui.global::<SlideForm>().get_open());
    assert!(ui.global::<SlideForm>().get_problem().contains("142.24"));
    ui.global::<SlideForm>().invoke_cancel();
    undo(ui);
    let state = with_slides(&app, |tab| tab.view.indent_state().unwrap());
    assert_ne!(state.left, Some(720_000));
}

#[test]
fn the_text_box_dialog_sets_fit_insets_wrap_and_columns_together() {
    let app = slides_app();
    let ui = &app.ui;
    let menu = ui.global::<SlideMenu>();
    assert!(!menu.get_can_box());
    with_text(&app, "one");
    assert!(menu.get_can_box());
    let steps = depth(&app);
    let fit_before = with_slides(&app, |tab| tab.view.text_box().unwrap().fit);
    choose(ui, 252);
    assert!(ui.global::<SlideForm>().get_open());
    ui.global::<SlideForm>().invoke_chose(0, 1);
    type_in_form(ui, 1, "1");
    type_in_form(ui, 2, "0.5");
    ui.global::<SlideForm>().invoke_toggled(5);
    type_in_form(ui, 6, "2");
    type_in_form(ui, 7, "0.75");
    ui.global::<SlideForm>().invoke_accept();
    assert!(!ui.global::<SlideForm>().get_open());
    assert_eq!(depth(&app), steps + 1);
    let options = with_slides(&app, |tab| tab.view.text_box().unwrap());
    assert_eq!(options.fit, Some(AutoFit::Shrink));
    let insets = options.insets.unwrap();
    assert_eq!((insets[0], insets[1]), (360_000, 180_000));
    assert_eq!(options.columns, Some((2, 270_000)));
    // A wrong number keeps the dialog open.
    choose(ui, 252);
    type_in_form(ui, 6, "40");
    ui.global::<SlideForm>().invoke_accept();
    assert!(ui.global::<SlideForm>().get_open());
    ui.global::<SlideForm>().invoke_cancel();
    undo(ui);
    let options = with_slides(&app, |tab| tab.view.text_box().unwrap());
    assert_eq!(options.fit, fit_before);
}

#[test]
fn the_character_spacing_dialog_takes_points() {
    let app = slides_app();
    let ui = &app.ui;
    with_text(&app, "one");
    choose(ui, 216);
    assert!(ui.global::<SlideForm>().get_open());
    assert_eq!(form_row_text(ui, 0), "0");
    type_in_form(ui, 0, "abc");
    ui.global::<SlideForm>().invoke_accept();
    assert!(ui.global::<SlideForm>().get_open());
    type_in_form(ui, 0, "2.5");
    ui.global::<SlideForm>().invoke_accept();
    assert!(!ui.global::<SlideForm>().get_open());
    assert_eq!(char_state(&app).spacing, Some(2.5));
    undo(ui);
    assert_eq!(char_state(&app).spacing, Some(0.0));
}

#[test]
fn the_new_commands_are_refused_while_an_input_method_composes() {
    use aster_surface::text_surface::ImeEvent;
    let app = slides_app();
    let ui = &app.ui;
    with_slides(&app, |tab| {
        tab.view.select_shape(0);
        tab.view.enter(false);
        tab.view.ime(ImeEvent::Preedit {
            text: "に".into(),
            cursor: None,
        });
    });
    after_change_in(&app);
    let menu = ui.global::<SlideMenu>();
    assert!(!menu.get_can_char() && !menu.get_can_bullets() && !menu.get_can_box());
    let before = with_slides(&app, |tab| tab.view.presentation().clone());
    for code in [
        205, 208, 209, 211, 216, 225, 240, 245, 246, 247, 250, 251, 252, 253,
    ] {
        choose(ui, code);
    }
    assert!(!ui.global::<SlideForm>().get_open());
    assert_eq!(
        with_slides(&app, |tab| tab.view.presentation().clone()),
        before
    );
}

#[test]
fn the_find_bar_says_where_the_search_stands() {
    let app = slides_app();
    let ui = &app.ui;
    let s = strings(&app);
    with_text(&app, "ab ab ab");
    with_slides(&app, |tab| tab.view.escape());
    after_change_in(&app);
    ui.invoke_menu_find();
    ui.invoke_find_query_edited("ab".into());
    let text = ui.get_find_position().to_string();
    let expect = |index: &str| {
        aster_shell::i18n::fill(
            &aster_shell::i18n::fill(s.find_position, "index", index),
            "count",
            "3",
        )
    };
    assert_eq!(text, expect("1"), "{text}");
    ui.invoke_find_next();
    assert_eq!(ui.get_find_position().to_string(), expect("2"));
    ui.invoke_find_next();
    ui.invoke_find_next();
    assert_eq!(ui.get_find_position().to_string(), expect("1"));
}
