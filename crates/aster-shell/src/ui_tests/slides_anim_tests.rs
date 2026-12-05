//! UI tests of the animations of a presentation in the window: the animation
//! pane (opening, its rows, its selection and keys, the fields with a wrong
//! value), adding effects of every class from the Slide menu and the pane's
//! lists, by paragraph, changing, direction, moving, removing, undo and
//! redo, a slide whose animation is locked, effects the catalogue does not
//! know, the preview with a clock the test sets, the show and the preview
//! not running together, the menu while composing and in a Word tab, and
//! the saved file read back. Every command is driven through the window's
//! callbacks and the presentation and the pane's model are checked.

use super::*;
use aster_shell::i18n_anim;
use aster_slides::{AnimationLock, Effect, EffectClass, Start};
use aster_surface::ImeEvent;
use aster_surface::slide_view::NewShape;

// The Slide menu's codes of `slides_anim`.
const ADD_FADE: i32 = 451;
const ADD_FLY_IN: i32 = 452;
const ADD_APPEAR: i32 = 450;
const ADD_GROW_SHRINK: i32 = 464;
const ADD_FADE_OUT: i32 = 462;
const ADD_PATH_DOWN: i32 = 467;
const ADD_ZOOM: i32 = 457;
const CHANGE_FADE: i32 = 471;
const CHANGE_WIPE: i32 = 473;
const CHANGE_GROW_SHRINK: i32 = 484;
const CHANGE_FILL_COLOR: i32 = 485;
const DIRECTION_0: i32 = 486;
const TOGGLE_PANE: i32 = 490;
const REMOVE_OF_SELECTION: i32 = 491;
const BY_PARAGRAPH: i32 = 492;
const PREVIEW: i32 = 493;
const EARLIER: i32 = 494;
const LATER: i32 = 495;
const REMOVE_ROWS: i32 = 497;

fn form(ui: &AppWindow) -> AnimForm<'_> {
    ui.global::<AnimForm>()
}

fn item(app: &App, code: i32) {
    app.ui.invoke_slide_command(code);
    app.ui.invoke_menu_marks();
}

fn language(app: &App) -> aster_shell::i18n::Language {
    app.shell.borrow().language
}

fn rows(app: &App) -> Vec<AnimRow> {
    let model = form(&app.ui).get_rows();
    (0..model.row_count())
        .filter_map(|i| model.row_data(i))
        .collect()
}

fn names(app: &App) -> Vec<String> {
    rows(app).iter().map(|r| r.name.to_string()).collect()
}

fn selected_rows(app: &App) -> Vec<usize> {
    rows(app)
        .iter()
        .enumerate()
        .filter(|(_, r)| r.selected)
        .map(|(i, _)| i)
        .collect()
}

fn preset(app: &App, key: &str) -> String {
    i18n_anim::preset_name(language(app), key)
        .unwrap()
        .to_owned()
}

fn effects(app: &App) -> Vec<Effect> {
    with_slides(app, |tab| {
        let slide = &tab.view.presentation().slides[tab.view.current()];
        slide.effects().cloned().collect()
    })
}

fn refresh(app: &App) {
    let mut shell = app.shell.borrow_mut();
    slides_ui::after_change(&app.ui, &mut shell);
}

/// A rectangle on the slide, selected, and the pane open.
fn rectangle(app: &App) -> usize {
    app.ui.invoke_toolbar_option(Command::InsertShape.id(), 0);
    with_slides(app, |tab| tab.view.selection().shape().expect("selected"))
}

fn open_pane(app: &App) {
    if !form(&app.ui).get_open() {
        item(app, TOGGLE_PANE);
    }
    assert!(form(&app.ui).get_open());
}

/// A text box of three paragraphs, selected as a shape.
fn three_paragraphs(app: &App) -> usize {
    with_slides(app, |tab| {
        assert!(tab.view.insert_shape(NewShape::TextBox));
        tab.view.type_text("one");
        tab.view.enter(false);
        tab.view.type_text("two");
        tab.view.enter(false);
        tab.view.type_text("three");
        tab.view.escape();
        let shape = tab.view.selection().shapes()[0];
        tab.view.select_shape(shape);
        shape
    })
}

fn undo(app: &App) {
    app.ui.invoke_edit_undo();
}

fn redo(app: &App) {
    app.ui.invoke_edit_redo();
}

fn depth(app: &App) -> usize {
    with_slides(app, |tab| tab.view.depth())
}

fn click_row(app: &App, row: i32) {
    form(&app.ui).invoke_row_clicked(row, false, false);
}

fn key(app: &App, key: Key, shift: bool) {
    form(&app.ui).invoke_key(char::from(key).to_string().into(), shift, false);
}

// --- The pane ---

#[test]
fn the_pane_opens_and_closes_from_the_menu_and_its_button() {
    let app = slides_app();
    let f = form(&app.ui);
    assert!(!f.get_open());
    item(&app, TOGGLE_PANE);
    assert!(f.get_open() && f.get_mark_pane());
    // Its close button is the same command.
    f.invoke_command(TOGGLE_PANE);
    app.ui.invoke_menu_marks();
    assert!(!f.get_open() && !f.get_mark_pane());
    // The pane never changes the document.
    assert!(!with_slides(&app, |tab| tab.is_modified()));
}

#[test]
fn a_slide_without_effects_says_so_and_offers_nothing_to_change() {
    let app = slides_app();
    open_pane(&app);
    let f = form(&app.ui);
    assert!(rows(&app).is_empty());
    assert!(!f.get_can_add() && !f.get_can_remove_all() && !f.get_can_preview());
    assert!(!f.get_one_row());
    assert_eq!(f.get_summary(), "");
    assert_eq!(
        f.get_t_empty().as_str(),
        i18n_anim::text(language(&app)).pane_empty
    );
}

#[test]
fn adding_an_effect_of_each_class_lists_it_and_selects_its_row() {
    let app = slides_app();
    rectangle(&app);
    open_pane(&app);
    let f = form(&app.ui);
    assert!(f.get_can_add());
    // The lists name the catalogue's effects and every one of the four
    // motion lines.
    item(&app, ADD_FADE);
    item(&app, ADD_GROW_SHRINK);
    item(&app, ADD_FADE_OUT);
    item(&app, ADD_PATH_DOWN);
    let list = rows(&app);
    assert_eq!(list.len(), 4);
    assert_eq!(
        list.iter().map(|r| r.class).collect::<Vec<_>>(),
        [0, 1, 2, 3]
    );
    assert_eq!(list[0].name.as_str(), preset(&app, "fade"));
    assert_eq!(list[1].name.as_str(), preset(&app, "grow-shrink"));
    assert_eq!(list[2].name.as_str(), preset(&app, "fade-out"));
    assert_eq!(list[3].name.as_str(), preset(&app, "path"));
    // Each is on its own click, the last row is the selected one.
    assert_eq!(
        list.iter().map(|r| r.click.to_string()).collect::<Vec<_>>(),
        ["1", "2", "3", "4"]
    );
    assert_eq!(selected_rows(&app), [3]);
    assert!(list.iter().all(|r| !r.nested && !r.dim));
    let model = effects(&app);
    assert_eq!(model.len(), 4);
    assert_eq!(model[3].class, EffectClass::Path);
    assert_eq!(f.get_summary().as_str(), {
        let t = i18n_anim::text(language(&app));
        format!(
            "{}, {}",
            aster_shell::i18n::fill(t.effects_many, "count", "4"),
            aster_shell::i18n::fill(t.clicks_many, "count", "4")
        )
    });
    assert!(with_slides(&app, |tab| tab.is_modified()));
}

#[test]
fn every_catalogue_effect_can_be_added_from_the_menu_codes() {
    use aster_slides::animate::CATALOGUE;
    let app = slides_app();
    rectangle(&app);
    for (i, preset) in CATALOGUE.iter().enumerate() {
        let before = effects(&app).len();
        // The path has its own four codes.
        let code = if preset.key == "path" {
            466
        } else {
            450 + i as i32
        };
        item(&app, code);
        assert_eq!(effects(&app).len(), before + 1, "{}", preset.key);
        let added = effects(&app).pop().unwrap();
        assert_eq!(added.class, preset.class, "{}", preset.key);
        assert_eq!(added.preset, preset.preset, "{}", preset.key);
    }
    // The menu's flags say they were all possible.
    assert!(form(&app.ui).get_add_on().iter().all(|on| on));
}

#[test]
fn the_pane_lists_the_catalogue_in_four_groups_for_add_and_three_for_change() {
    let app = slides_app();
    rectangle(&app);
    open_pane(&app);
    let f = form(&app.ui);
    let add = f.get_add_list();
    let headers = add.iter().filter(|c| c.header).count();
    let items = add.iter().filter(|c| !c.header).count();
    // Entrance, Emphasis, Exit, Motion Paths; 16 effects and 4 lines.
    assert_eq!((headers, items), (4, 20));
    assert!(add.iter().filter(|c| !c.header).all(|c| c.enabled));
    // Choosing from the list is the menu command.
    let fade = add
        .iter()
        .find(|c| c.name.as_str() == preset(&app, "fade") && !c.header)
        .unwrap();
    f.invoke_command(fade.code);
    assert_eq!(names(&app), [preset(&app, "fade")]);
    // Change has no motion paths.
    let change = f.get_change_list();
    assert_eq!(change.iter().filter(|c| c.header).count(), 3);
    assert_eq!(change.iter().filter(|c| !c.header).count(), 16);
}

#[test]
fn nothing_can_be_added_without_a_shape() {
    let app = slides_app();
    with_slides(&app, |tab| tab.view.escape());
    refresh(&app);
    let f = form(&app.ui);
    assert!(!f.get_can_add());
    item(&app, ADD_FADE);
    assert!(effects(&app).is_empty());
    assert!(!with_slides(&app, |tab| tab.is_modified()));
}

#[test]
fn by_paragraph_adds_one_effect_for_each_paragraph() {
    let app = slides_app();
    three_paragraphs(&app);
    open_pane(&app);
    let f = form(&app.ui);
    assert!(f.get_can_para());
    assert!(!f.get_mark_para());
    item(&app, BY_PARAGRAPH);
    assert!(f.get_mark_para());
    item(&app, ADD_FADE);
    let list = rows(&app);
    assert_eq!(list.len(), 3);
    let t = i18n_anim::text(language(&app));
    for (n, row) in list.iter().enumerate() {
        assert!(
            row.shape.contains(&aster_shell::i18n::fill(
                t.paragraph_one,
                "n",
                &(n + 1).to_string()
            )),
            "{}",
            row.shape
        );
        assert_eq!(row.click.to_string(), (n + 1).to_string());
    }
    // The three new rows are selected: moving and the fields are off, remove
    // and preview work.
    assert_eq!(selected_rows(&app), [0, 1, 2]);
    assert!(!f.get_one_row() && !f.get_can_up() && !f.get_can_down());
    assert!(f.get_can_remove_rows() && f.get_can_preview());
    // Off again: the next one is one effect for the whole box.
    item(&app, BY_PARAGRAPH);
    assert!(!f.get_mark_para());
    item(&app, ADD_APPEAR);
    assert_eq!(rows(&app).len(), 4);
    // The one for the whole box names no paragraph.
    assert!(
        !rows(&app)[3]
            .shape
            .contains(&aster_shell::i18n::fill(t.paragraph_one, "n", "1"))
    );
}

#[test]
fn by_paragraph_is_refused_for_effects_that_cannot_have_paragraphs() {
    let app = slides_app();
    three_paragraphs(&app);
    item(&app, BY_PARAGRAPH);
    // Grow/Shrink is an emphasis effect of the whole shape.
    assert!(!form(&app.ui).get_add_on().row_data(14).unwrap());
    item(&app, ADD_GROW_SHRINK);
    assert!(effects(&app).is_empty());
}

#[test]
fn a_shape_without_text_has_no_paragraphs_to_add() {
    let app = slides_app();
    rectangle(&app);
    assert!(!form(&app.ui).get_can_para());
}

#[test]
fn rows_follow_the_slide_selection_and_a_click_selects_the_shape() {
    let app = slides_app();
    let first = rectangle(&app);
    item(&app, ADD_FADE);
    let second = rectangle(&app);
    item(&app, ADD_FLY_IN);
    open_pane(&app);
    assert_eq!(selected_rows(&app), [1]);
    // Selecting the other shape on the slide marks its row.
    with_slides(&app, |tab| tab.view.select_shape(first));
    refresh(&app);
    assert_eq!(selected_rows(&app), [0]);
    // A click on a row selects its shape on the slide.
    click_row(&app, 1);
    assert_eq!(selected_rows(&app), [1]);
    assert_eq!(
        with_slides(&app, |tab| tab.view.selection().shape()),
        Some(second)
    );
    // Shift and Cmd select more rows and shapes.
    form(&app.ui).invoke_row_clicked(0, false, true);
    assert_eq!(selected_rows(&app), [0, 1]);
    assert_eq!(
        with_slides(&app, |tab| tab.view.selection().shapes().len()),
        2
    );
    form(&app.ui).invoke_row_clicked(1, false, true);
    assert_eq!(selected_rows(&app), [0]);
    click_row(&app, 0);
    form(&app.ui).invoke_row_clicked(1, true, false);
    assert_eq!(selected_rows(&app), [0, 1]);
}

#[test]
fn the_keys_of_the_list_move_the_selection_and_delete_removes() {
    let app = slides_app();
    rectangle(&app);
    item(&app, ADD_FADE);
    item(&app, ADD_FLY_IN);
    item(&app, ADD_ZOOM);
    open_pane(&app);
    click_row(&app, 0);
    key(&app, Key::DownArrow, false);
    assert_eq!(selected_rows(&app), [1]);
    key(&app, Key::DownArrow, true);
    assert_eq!(selected_rows(&app), [1, 2]);
    key(&app, Key::UpArrow, false);
    assert_eq!(selected_rows(&app), [1]);
    key(&app, Key::UpArrow, false);
    key(&app, Key::UpArrow, false);
    assert_eq!(selected_rows(&app), [0], "stops at the first");
    form(&app.ui).invoke_key("a".into(), false, true);
    assert_eq!(selected_rows(&app), [0, 1, 2]);
    // None of this typed into the slide or changed the document.
    assert_eq!(effects(&app).len(), 3);
    click_row(&app, 1);
    let before = depth(&app);
    key(&app, Key::Delete, false);
    assert_eq!(effects(&app).len(), 2);
    assert_eq!(depth(&app), before + 1, "one step");
    undo(&app);
    assert_eq!(effects(&app).len(), 3);
    redo(&app);
    assert_eq!(effects(&app).len(), 2);
}

#[test]
fn remove_takes_away_the_selected_rows_in_one_step() {
    let app = slides_app();
    rectangle(&app);
    item(&app, ADD_FADE);
    item(&app, ADD_FLY_IN);
    item(&app, ADD_ZOOM);
    open_pane(&app);
    click_row(&app, 0);
    form(&app.ui).invoke_row_clicked(2, false, true);
    let before = depth(&app);
    item(&app, REMOVE_ROWS);
    assert_eq!(names(&app), [preset(&app, "fly-in")]);
    assert_eq!(depth(&app), before + 1);
    undo(&app);
    assert_eq!(effects(&app).len(), 3);
}

#[test]
fn remove_animation_takes_away_the_effects_of_the_selected_shapes() {
    let app = slides_app();
    let first = rectangle(&app);
    item(&app, ADD_FADE);
    item(&app, ADD_FLY_IN);
    rectangle(&app);
    item(&app, ADD_ZOOM);
    assert!(form(&app.ui).get_can_remove());
    with_slides(&app, |tab| tab.view.select_shape(first));
    refresh(&app);
    item(&app, REMOVE_OF_SELECTION);
    assert_eq!(effects(&app).len(), 1);
    assert_eq!(effects(&app)[0].preset, 53);
    assert!(!form(&app.ui).get_can_remove());
    undo(&app);
    assert_eq!(effects(&app).len(), 3);
}

#[test]
fn move_earlier_and_later_change_the_order_by_one_step_each() {
    let app = slides_app();
    rectangle(&app);
    item(&app, ADD_FADE);
    item(&app, ADD_FLY_IN);
    item(&app, ADD_ZOOM);
    open_pane(&app);
    let f = form(&app.ui);
    assert_eq!(selected_rows(&app), [2]);
    assert!(f.get_can_up() && !f.get_can_down());
    let before = depth(&app);
    item(&app, EARLIER);
    assert_eq!(
        names(&app),
        [
            preset(&app, "fade"),
            preset(&app, "zoom"),
            preset(&app, "fly-in")
        ]
    );
    assert_eq!(selected_rows(&app), [1], "the moved row stays selected");
    assert_eq!(depth(&app), before + 1);
    item(&app, EARLIER);
    assert!(!f.get_can_up() && f.get_can_down());
    item(&app, LATER);
    assert_eq!(names(&app)[1], preset(&app, "zoom"));
    undo(&app);
    undo(&app);
    undo(&app);
    assert_eq!(
        names(&app),
        [
            preset(&app, "fade"),
            preset(&app, "fly-in"),
            preset(&app, "zoom")
        ]
    );
    // At the ends the command changes nothing.
    click_row(&app, 0);
    let before = depth(&app);
    item(&app, EARLIER);
    assert_eq!(depth(&app), before);
}

#[test]
fn the_start_chips_make_an_effect_start_with_or_after_the_previous() {
    let app = slides_app();
    rectangle(&app);
    item(&app, ADD_FADE);
    item(&app, ADD_FLY_IN);
    open_pane(&app);
    let f = form(&app.ui);
    assert!(f.get_one_row() && f.get_can_start());
    assert_eq!(f.get_start_index(), 0);
    f.invoke_set_start(1);
    assert_eq!(f.get_start_index(), 1);
    let list = rows(&app);
    // With the first effect: no click of its own, drawn under it.
    assert_eq!(list[1].click.as_str(), "");
    assert!(list[1].nested);
    assert_eq!(effects(&app)[1].start, Start::WithPrevious);
    f.invoke_set_start(2);
    assert_eq!(effects(&app)[1].start, Start::AfterPrevious);
    f.invoke_set_start(0);
    assert_eq!(effects(&app)[1].start, Start::OnClick);
    assert_eq!(rows(&app)[1].click.as_str(), "2");
    undo(&app);
    assert_eq!(effects(&app)[1].start, Start::AfterPrevious);
}

#[test]
fn duration_and_delay_are_checked_like_a_dialog_value() {
    let app = slides_app();
    rectangle(&app);
    item(&app, ADD_FADE);
    open_pane(&app);
    let f = form(&app.ui);
    assert_eq!(f.get_dur_text(), "0.5");
    assert_eq!(f.get_delay_text(), "0");
    assert!(f.get_can_duration() && f.get_can_delay());
    let before = depth(&app);
    // A good value is one step; a comma works as the decimal mark.
    f.invoke_commit(0, "1,25".into());
    assert_eq!(effects(&app)[0].duration_ms, 1250);
    assert_eq!(f.get_dur_text(), "1.25");
    assert_eq!(depth(&app), before + 1);
    f.invoke_commit(1, "2".into());
    assert_eq!(effects(&app)[0].own_delay_ms, 2000);
    assert_eq!(f.get_delay_text(), "2");
    assert!(rows(&app)[0].timing.contains("1.25 s") && rows(&app)[0].timing.contains("+2 s"));
    // Wrong values change nothing, say what is allowed, and the field keeps
    // what was typed (the pane does not overwrite it).
    let depth_now = depth(&app);
    for (field, wrong) in [
        (0, "0"),
        (0, "601"),
        (0, "abc"),
        (0, "-1"),
        (0, ""),
        (0, "1.234"),
        (1, "3601"),
        (1, "x"),
        (1, "-0.5"),
    ] {
        f.set_dur_text(if field == 0 {
            wrong.into()
        } else {
            f.get_dur_text()
        });
        f.invoke_commit(field, wrong.into());
        assert!(!f.get_problem().is_empty(), "{field} {wrong:?}");
        assert_eq!(depth(&app), depth_now, "{field} {wrong:?}");
        if field == 0 {
            assert_eq!(f.get_dur_text().as_str(), wrong);
        }
    }
    let t = i18n_anim::text(language(&app));
    assert_eq!(
        f.get_problem().as_str(),
        aster_shell::i18n::fill(
            &aster_shell::i18n::fill(t.field_error, "min", "0"),
            "max",
            "3600"
        )
    );
    // The right value afterwards clears it.
    f.invoke_commit(0, "0.01".into());
    assert!(f.get_problem().is_empty());
    assert_eq!(effects(&app)[0].duration_ms, 10);
    f.invoke_commit(0, "600".into());
    assert_eq!(effects(&app)[0].duration_ms, 600_000);
    f.invoke_commit(1, "3600".into());
    assert_eq!(effects(&app)[0].own_delay_ms, 3_600_000);
    f.invoke_commit(1, "0".into());
    assert_eq!(effects(&app)[0].own_delay_ms, 0);
}

#[test]
fn an_effect_that_plays_for_no_time_has_no_duration_to_set() {
    let app = slides_app();
    rectangle(&app);
    item(&app, ADD_APPEAR);
    open_pane(&app);
    let f = form(&app.ui);
    assert!(!f.get_can_duration() && f.get_can_delay());
    assert_eq!(f.get_dur_text(), "");
}

#[test]
fn direction_and_change_effect_keep_the_effect_in_its_place() {
    let app = slides_app();
    rectangle(&app);
    item(&app, ADD_FLY_IN);
    item(&app, ADD_FADE);
    click_row(&app, 0);
    open_pane(&app);
    let f = form(&app.ui);
    assert!(f.get_has_directions());
    let dirs: Vec<String> = f.get_sub_names().iter().map(|s| s.to_string()).collect();
    assert_eq!(dirs.len(), 4);
    assert_eq!(
        dirs[0],
        i18n_anim::subtype_name(language(&app), "from-bottom").unwrap()
    );
    // The first is marked (the default); the others can be chosen.
    assert_eq!(f.get_sub_mark().row_data(0), Some(true));
    assert_eq!(f.get_sub_on().row_data(0), Some(false));
    assert_eq!(f.get_sub_on().row_data(1), Some(true));
    let before = depth(&app);
    item(&app, DIRECTION_0 + 1);
    assert_eq!(effects(&app)[0].subtype, 8, "from the left");
    assert_eq!(depth(&app), before + 1);
    assert_eq!(f.get_sub_mark().row_data(1), Some(true));
    assert!(f.get_mark_sub_1() && !f.get_mark_sub_0());
    // Change it into a wipe: same shape, same place, its own directions.
    item(&app, CHANGE_WIPE);
    assert_eq!(names(&app)[0], preset(&app, "wipe"));
    assert_eq!(names(&app)[1], preset(&app, "fade"));
    assert_eq!(effects(&app)[0].preset, 22);
    undo(&app);
    assert_eq!(effects(&app)[0].preset, 2);
    assert_eq!(effects(&app)[0].subtype, 8);
    undo(&app);
    assert_eq!(effects(&app)[0].subtype, 4);
    // An effect without directions shows none.
    click_row(&app, 1);
    assert!(!f.get_has_directions());
    item(&app, DIRECTION_0 + 1);
    assert_eq!(effects(&app)[1].subtype, 0);
    // Changing into what it already is does nothing.
    let before = depth(&app);
    item(&app, CHANGE_FADE);
    assert_eq!(depth(&app), before);
}

#[test]
fn effects_with_options_have_no_directions_and_cannot_be_changed_into() {
    let app = slides_app();
    rectangle(&app);
    item(&app, ADD_GROW_SHRINK);
    open_pane(&app);
    let f = form(&app.ui);
    assert!(!f.get_has_directions());
    let before = depth(&app);
    item(&app, DIRECTION_0 + 1);
    // Nothing can be changed into an effect with options.
    item(&app, CHANGE_GROW_SHRINK);
    item(&app, CHANGE_FILL_COLOR);
    assert_eq!(depth(&app), before);
    assert_eq!(effects(&app)[0].preset, 6);
    // It can be changed into one without options.
    item(&app, CHANGE_FADE);
    assert_ne!(effects(&app)[0].preset, 6);
    assert!(f.get_can_start() && f.get_can_duration());
}

#[test]
fn undo_and_redo_bring_the_pane_back_with_them() {
    let app = slides_app();
    rectangle(&app);
    open_pane(&app);
    item(&app, ADD_FADE);
    item(&app, ADD_FLY_IN);
    assert_eq!(rows(&app).len(), 2);
    undo(&app);
    assert_eq!(rows(&app).len(), 1);
    assert_eq!(
        selected_rows(&app),
        [0],
        "the shape's row is the selected one"
    );
    undo(&app);
    assert!(rows(&app).is_empty());
    assert!(!form(&app.ui).get_one_row());
    redo(&app);
    redo(&app);
    assert_eq!(rows(&app).len(), 2);
}

#[test]
fn the_model_is_rebuilt_only_when_the_rows_changed() {
    let app = slides_app();
    rectangle(&app);
    item(&app, ADD_FADE);
    open_pane(&app);
    let built = app.shell.borrow().anim.rebuilds;
    assert!(built > 0);
    for _ in 0..3 {
        refresh(&app);
    }
    assert_eq!(app.shell.borrow().anim.rebuilds, built, "nothing changed");
    item(&app, ADD_FLY_IN);
    assert_eq!(app.shell.borrow().anim.rebuilds, built + 1);
    // Moving the selection changes the marks of the rows: rebuilt once.
    click_row(&app, 0);
    assert_eq!(app.shell.borrow().anim.rebuilds, built + 2);
}

#[test]
fn another_slide_has_its_own_rows() {
    let app = slides_app();
    rectangle(&app);
    item(&app, ADD_FADE);
    open_pane(&app);
    assert_eq!(rows(&app).len(), 1);
    app.ui.invoke_slide_command(0);
    assert!(rows(&app).is_empty());
    assert!(selected_rows(&app).is_empty());
    with_slides(&app, |tab| tab.view.go_to(0));
    refresh(&app);
    assert_eq!(rows(&app).len(), 1);
}

// --- Locked slides and effects the catalogue does not know ---

#[test]
fn a_locked_slide_says_why_and_only_remove_all_and_preview_work() {
    let app = slides_app();
    rectangle(&app);
    item(&app, ADD_FADE);
    open_pane(&app);
    with_slides(&app, |tab| {
        tab.view.edit_deck_with(|slides, _| {
            slides[0].animation_lock = Some(AnimationLock::Structure);
            true
        });
    });
    refresh(&app);
    let f = form(&app.ui);
    let t = i18n_anim::text(language(&app));
    assert_eq!(f.get_lock_text().as_str(), t.lock_structure);
    assert!(!f.get_can_add() && !f.get_can_remove() && !f.get_can_remove_rows());
    assert!(!f.get_can_up() && !f.get_can_down() && !f.get_can_change());
    assert!(!f.get_can_start() && !f.get_can_duration() && !f.get_can_delay());
    assert!(f.get_can_remove_all() && f.get_can_preview());
    // Every command is refused and leaves the document as it was.
    let before = depth(&app);
    for code in [
        ADD_FADE,
        ADD_PATH_DOWN,
        CHANGE_WIPE,
        DIRECTION_0,
        REMOVE_OF_SELECTION,
        REMOVE_ROWS,
        EARLIER,
        LATER,
    ] {
        item(&app, code);
    }
    f.invoke_set_start(1);
    f.invoke_commit(0, "2".into());
    f.invoke_commit(1, "2".into());
    assert_eq!(depth(&app), before);
    assert_eq!(effects(&app).len(), 1);
    // Other reasons have their own words.
    for (lock, text) in [
        (AnimationLock::Effect, t.lock_effect),
        (AnimationLock::Unreadable, t.lock_unreadable),
    ] {
        with_slides(&app, |tab| {
            tab.view.edit_deck_with(|slides, _| {
                slides[0].animation_lock = Some(lock);
                true
            });
        });
        refresh(&app);
        assert_eq!(f.get_lock_text().as_str(), text);
    }
    // Remove All still works.
    item(&app, 305);
    assert!(effects(&app).is_empty());
}

/// An effect of a kind the catalogue does not have (a spin), on the shape of
/// the effect already there.
fn add_custom(app: &App) {
    with_slides(app, |tab| {
        tab.view.edit_deck_with(|slides, _| {
            let slide = &mut slides[0];
            let shape = slide.effects().next().map_or(0, |e| e.shape);
            slide.push_effect(Effect {
                shape,
                class: EffectClass::Emphasis,
                preset: 8,
                start: Start::OnClick,
                duration_ms: 2000,
                ..Effect::default()
            });
            slide.restep();
            slide.retime();
            true
        });
    });
    refresh(app);
}

#[test]
fn an_effect_the_catalogue_does_not_know_is_named_by_its_class() {
    let app = slides_app();
    rectangle(&app);
    item(&app, ADD_FADE);
    add_custom(&app);
    open_pane(&app);
    refresh(&app);
    let t = i18n_anim::text(language(&app));
    let list = rows(&app);
    assert_eq!(list.len(), 2);
    assert_eq!(
        list[1].name.as_str(),
        aster_shell::i18n::fill(t.custom_effect, "class", t.class_emphasis)
    );
    assert_eq!(list[1].class, 1);
    assert!(!list[1].name.is_empty() && !list[1].shape.is_empty());
    // It can be selected, moved, retimed (where its XML allows) and removed.
    click_row(&app, 1);
    assert!(form(&app.ui).get_can_up());
    assert!(form(&app.ui).get_can_change());
    assert!(!form(&app.ui).get_has_directions());
    // (This effect was made without XML, so its timing is not editable.)
    item(&app, EARLIER);
    assert_eq!(rows(&app)[0].class, 1);
    item(&app, REMOVE_ROWS);
    assert_eq!(effects(&app).len(), 1);
    // The class of any kind has a word.
    for class in [
        EffectClass::Entrance,
        EffectClass::Exit,
        EffectClass::Path,
        EffectClass::Other,
    ] {
        with_slides(&app, |tab| {
            tab.view.edit_deck_with(|slides, _| {
                let shape = slides[0].effects().next().map_or(0, |e| e.shape);
                slides[0].push_effect(Effect {
                    shape,
                    class,
                    preset: 999,
                    ..Effect::default()
                });
                true
            });
        });
        refresh(&app);
        assert!(!rows(&app).last().unwrap().name.is_empty());
    }
}

#[test]
fn an_effect_of_a_shape_that_is_gone_is_dimmed_and_named() {
    let app = slides_app();
    rectangle(&app);
    item(&app, ADD_FADE);
    open_pane(&app);
    app.ui.invoke_slide_command(4);
    assert_eq!(rows(&app).len(), 1);
    let row = &rows(&app)[0];
    assert!(row.dim);
    assert_eq!(
        row.shape.as_str(),
        i18n_anim::text(language(&app)).shape_gone
    );
    // It can still be removed from the list.
    click_row(&app, 0);
    item(&app, REMOVE_ROWS);
    assert!(effects(&app).is_empty());
}

// --- The preview ---

fn set_clock(app: &App, ms: u64) {
    app.shell.borrow_mut().slide_show.fake_now = Some(ms);
}

fn tick(app: &App) {
    let mut shell = app.shell.borrow_mut();
    slides_show::tick(&app.ui, &mut shell);
}

fn timer(app: &App) -> Option<std::time::Duration> {
    app.shell.borrow().slide_show.interval()
}

#[test]
fn the_preview_plays_ticks_with_the_clock_and_ends_by_itself() {
    let app = slides_app();
    rectangle(&app);
    item(&app, ADD_FADE);
    item(&app, ADD_FLY_IN);
    open_pane(&app);
    set_clock(&app, 0);
    let before = depth(&app);
    assert!(form(&app.ui).get_can_preview());
    item(&app, PREVIEW);
    assert!(app.ui.get_presenting());
    assert!(with_slides(&app, |tab| tab.view.is_previewing_effects()));
    assert!(timer(&app).is_some(), "the timer ticks while it plays");
    // It plays on its own, with the time the clock gives.
    let mut over_at = None;
    for ms in (50..4000).step_by(50) {
        set_clock(&app, ms);
        tick(&app);
        if !app.ui.get_presenting() {
            over_at = Some(ms);
            break;
        }
    }
    let over_at = over_at.expect("the preview ends by itself");
    assert!(over_at >= 500, "not before the effects played: {over_at}");
    assert!(!with_slides(&app, |tab| tab.view.is_previewing_effects()));
    assert_eq!(timer(&app), None, "no timer is left running");
    assert!(!app.shell.borrow().slide_show.previewing);
    // It changed nothing.
    assert_eq!(depth(&app), before);
    assert_eq!(effects(&app).len(), 2);
}

#[test]
fn a_key_or_a_click_ends_the_preview_at_once() {
    let app = slides_app();
    rectangle(&app);
    item(&app, ADD_FADE);
    set_clock(&app, 0);
    item(&app, PREVIEW);
    assert!(app.ui.get_presenting());
    app.ui
        .invoke_show_key(char::from(Key::Escape).to_string().into(), false);
    assert!(!app.ui.get_presenting());
    assert_eq!(timer(&app), None);
    item(&app, PREVIEW);
    assert!(app.ui.get_presenting());
    app.ui.invoke_show_click(10.0, 10.0);
    assert!(!app.ui.get_presenting());
    assert_eq!(timer(&app), None);
}

#[test]
fn the_preview_plays_the_selected_rows_or_all_when_none_is_selected() {
    let app = slides_app();
    rectangle(&app);
    item(&app, ADD_FADE);
    item(&app, ADD_FLY_IN);
    open_pane(&app);
    set_clock(&app, 0);
    click_row(&app, 0);
    item(&app, PREVIEW);
    assert!(app.ui.get_presenting());
    app.ui
        .invoke_show_key(char::from(Key::Escape).to_string().into(), false);
    // Nothing selected on the slide: all rows.
    with_slides(&app, |tab| tab.view.escape());
    refresh(&app);
    assert!(selected_rows(&app).is_empty());
    assert!(form(&app.ui).get_can_preview());
    item(&app, PREVIEW);
    assert!(app.ui.get_presenting());
    app.ui
        .invoke_show_key(char::from(Key::Escape).to_string().into(), false);
    // A slide without effects has nothing to preview.
    app.ui.invoke_slide_command(0);
    assert!(!form(&app.ui).get_can_preview());
    item(&app, PREVIEW);
    assert!(!app.ui.get_presenting());
}

#[test]
fn a_preview_and_a_show_never_run_together() {
    let app = slides_app();
    rectangle(&app);
    item(&app, ADD_FADE);
    set_clock(&app, 0);
    // A show running: a preview is refused.
    app.ui.invoke_slide_command(9);
    assert!(app.ui.get_presenting());
    assert!(!with_slides(&app, |tab| tab.view.is_previewing_effects()));
    item(&app, PREVIEW);
    assert!(!with_slides(&app, |tab| tab.view.is_previewing_effects()));
    assert!(with_slides(&app, |tab| tab.view.is_presenting()));
    app.ui
        .invoke_show_key(char::from(Key::Escape).to_string().into(), false);
    assert!(!app.ui.get_presenting());
    // A preview running: starting the show ends it and starts the show.
    item(&app, PREVIEW);
    assert!(with_slides(&app, |tab| tab.view.is_previewing_effects()));
    app.ui.invoke_slide_command(9);
    assert!(app.ui.get_presenting());
    assert!(!with_slides(&app, |tab| tab.view.is_previewing_effects()));
    assert!(!app.shell.borrow().slide_show.previewing);
    app.ui
        .invoke_show_key(char::from(Key::Escape).to_string().into(), false);
    assert!(!app.ui.get_presenting());
    assert_eq!(timer(&app), None);
}

#[test]
fn nothing_of_the_pane_changes_the_slide_while_a_preview_or_a_show_runs() {
    let app = slides_app();
    rectangle(&app);
    item(&app, ADD_FADE);
    open_pane(&app);
    set_clock(&app, 0);
    item(&app, PREVIEW);
    let before = depth(&app);
    for code in 450..500 {
        if code != PREVIEW {
            app.ui.invoke_slide_command(code);
        }
    }
    form(&app.ui).invoke_set_start(1);
    form(&app.ui).invoke_commit(0, "2".into());
    assert_eq!(depth(&app), before);
    assert_eq!(effects(&app).len(), 1);
    let f = form(&app.ui);
    assert!(!f.get_can_add() && !f.get_can_preview() && !f.get_can_pane());
    app.ui
        .invoke_show_key(char::from(Key::Escape).to_string().into(), false);
    assert!(f.get_can_add() && f.get_can_pane());
}

// --- Composing, Word tabs, the saved file ---

#[test]
fn no_animation_item_runs_while_an_input_method_composes() {
    let app = slides_app();
    rectangle(&app);
    item(&app, ADD_FADE);
    open_pane(&app);
    with_slides(&app, |tab| {
        tab.view.select_shape(0);
        tab.view.enter(false);
        tab.view.type_text("ab");
    });
    {
        let mut shell = app.shell.borrow_mut();
        slides_ui::ime(
            &app.ui,
            &mut shell,
            ImeEvent::Preedit {
                text: "ni".into(),
                cursor: Some((2, 2)),
            },
        );
    }
    assert!(with_slides(&app, |tab| tab.view.is_composing()));
    let before = depth(&app);
    let deck = with_slides(&app, |tab| tab.view.presentation().clone());
    for code in 450..500 {
        app.ui.invoke_slide_command(code);
    }
    form(&app.ui).invoke_row_clicked(0, false, false);
    form(&app.ui).invoke_key("a".into(), false, true);
    form(&app.ui).invoke_set_start(1);
    form(&app.ui).invoke_commit(0, "3".into());
    assert!(with_slides(&app, |tab| tab.view.is_composing()));
    assert_eq!(depth(&app), before);
    assert!(std::sync::Arc::ptr_eq(
        &deck,
        &with_slides(&app, |tab| tab.view.presentation().clone())
    ));
    assert!(!app.ui.get_presenting());
    assert!(!form(&app.ui).get_can_add() && !form(&app.ui).get_can_pane());
}

#[test]
fn in_a_word_tab_the_items_are_off_and_the_pane_is_hidden() {
    let app = slides_app();
    rectangle(&app);
    item(&app, ADD_FADE);
    open_pane(&app);
    {
        let mut shell = app.shell.borrow_mut();
        shell.open_untitled(DocKind::Writer);
        after_tab_change(&app.ui, &mut shell);
    }
    // The menu's items are enabled only where the viewer is a presentation.
    assert_eq!(app.ui.get_viewer(), 4);
    let words = app.shell.borrow_mut().active_doc().is_some();
    assert!(words);
    for code in 450..500 {
        app.ui.invoke_slide_command(code);
    }
    // Nothing of a presentation was touched and the pane did not open for
    // the document.
    assert!(app.shell.borrow_mut().active_slides().is_none());
    assert_eq!(app.ui.get_viewer(), 4);
}

#[test]
fn the_saved_file_has_the_effects_and_a_reopened_pane_lists_them() {
    let app = slides_app();
    rectangle(&app);
    item(&app, ADD_FADE);
    item(&app, ADD_FLY_IN);
    item(&app, ADD_GROW_SHRINK);
    form(&app.ui).invoke_set_start(2);
    form(&app.ui).invoke_commit(0, "1.5".into());
    let bytes = with_slides(&app, |tab| (tab.snapshot())()).expect("the deck is saved");
    let reread = aster_ooxml::pptx::read(bytes).expect("it reads back");
    let slide = &reread.slides[0];
    let list: Vec<(EffectClass, u32, Start, u32)> = slide
        .effects()
        .map(|e| (e.class, e.preset, e.start, e.duration_ms))
        .collect();
    assert_eq!(
        list,
        [
            (EffectClass::Entrance, 10, Start::OnClick, 500),
            (EffectClass::Entrance, 2, Start::OnClick, 500),
            (EffectClass::Emphasis, 6, Start::AfterPrevious, 1500),
        ]
    );
}

// --- The pane's layout ---

/// The first element with this id (`Component::name`), its place and size
/// in the window: (x, y, width, height).
fn placed(ui: &AppWindow, id: &str, nth: usize) -> (f32, f32, f32, f32) {
    let e = ElementHandle::find_by_element_id(ui, id)
        .nth(nth)
        .unwrap_or_else(|| panic!("no element {id} number {nth}"));
    let at = e.absolute_position();
    let size = e.size();
    (at.x, at.y, size.width, size.height)
}

#[test]
fn the_panes_fields_sit_under_their_labels_and_no_chip_leaves_the_pane() {
    let app = slides_app();
    let ui = &app.ui;
    rectangle(&app);
    // Fly In has four directions: the pane shows every row of chips.
    item(&app, ADD_FADE);
    item(&app, ADD_FLY_IN);
    open_pane(&app);
    for language in aster_shell::i18n::Language::ALL {
        ui.invoke_set_language(language.index() as i32);
        // The pane slides open over 140 ms.
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(500));
        let f = form(ui);
        assert!(f.get_one_row() && f.get_has_directions());
        let name = format!("language {}", language.index());
        let (px, _, pw, _) = placed(ui, "AppWindow::anim-pane", 0);
        let right = px + pw;
        // Every chip, of the directions and of the starts, lies inside.
        let chips: Vec<String> = (0..f.get_sub_names().row_count())
            .filter_map(|i| f.get_sub_names().row_data(i))
            .chain((0..f.get_t_starts().row_count()).filter_map(|i| f.get_t_starts().row_data(i)))
            .map(|s| s.to_string())
            .collect();
        assert!(chips.len() >= 7, "{name}");
        for chip in &chips {
            let found = ElementHandle::find_by_accessible_label(ui, chip)
                .next()
                .unwrap_or_else(|| panic!("{name}: no chip {chip:?}"));
            let at = found.absolute_position();
            let size = found.size();
            assert!(at.x >= px, "{name}: {chip:?} starts left of the pane");
            assert!(
                at.x + size.width <= right + 0.5,
                "{name}: {chip:?} ends at {} past the pane's edge {right}",
                at.x + size.width
            );
        }
        // Each label is right over its own box.
        for k in 0..2 {
            let (cx, cy, _, ch) = placed(ui, "AnimField::caption", k);
            let (ix, iy, _, _) = placed(ui, "AnimField::input", k);
            assert!(
                (iy - (cy + ch)).abs() <= 6.0,
                "{name}: box {k} is {} px under its label",
                iy - (cy + ch)
            );
            assert!(
                (ix - cx).abs() <= 12.0,
                "{name}: box {k} starts at {ix}, its label at {cx}"
            );
        }
        // The two boxes are side by side, the delay's to the right.
        let first = placed(ui, "AnimField::input", 0);
        let second = placed(ui, "AnimField::input", 1);
        assert!((first.1 - second.1).abs() < 1.0, "{name}");
        assert!(second.0 > first.0 + first.2 - 1.0, "{name}");
        // The spare height is the list's: it is tall, and the boxes sit
        // right under the start chips instead of at the pane's bottom.
        let (_, _, _, lh) = placed(ui, "AnimPane::list-box", 0);
        let (_, py, _, ph) = placed(ui, "AppWindow::anim-pane", 0);
        assert!(lh > 150.0, "{name}: the list is {lh} px high");
        let last_chip =
            ElementHandle::find_by_accessible_label(ui, &f.get_t_starts().row_data(2).unwrap())
                .next()
                .unwrap();
        let chip_bottom = last_chip.absolute_position().y + last_chip.size().height;
        assert!(
            first.1 - chip_bottom < 40.0,
            "{name}: the boxes are {} px under the start chips",
            first.1 - chip_bottom
        );
        assert!(
            (py + ph) - (first.1 + first.3) < 120.0,
            "{name}: the boxes are far from the pane's bottom"
        );
    }
}

#[test]
fn undo_and_redo_keys_in_a_number_box_act_on_the_document_not_the_box() {
    let app = slides_app();
    let ui = &app.ui;
    rectangle(&app);
    item(&app, ADD_FADE);
    open_pane(&app);
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(500));
    let f = form(ui);
    assert_eq!(f.get_dur_text(), "0.5");
    // Click the duration box, type 2, Return.
    let (x, y, w, h) = placed(ui, "AnimField::input", 0);
    click_at(ui, (x + w / 2.0, y + h / 2.0));
    assert!(f.get_field_focus());
    command(ui, "a");
    type_text(ui, "2");
    type_text(ui, &char::from(Key::Return).to_string());
    assert_eq!(effects(&app)[0].duration_ms, 2000);
    assert_eq!(f.get_dur_text(), "2");
    // Cmd+Z with the caret still in the box: the document goes back and the
    // box shows the effect's value, never an empty box.
    command(ui, "z");
    assert_eq!(effects(&app)[0].duration_ms, 500);
    assert_eq!(f.get_dur_text(), "0.5");
    // Shift+Cmd+Z redoes it.
    let shift = slint::SharedString::from(Key::Shift);
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: shift.clone(),
    });
    command(ui, "Z");
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text: shift });
    assert_eq!(effects(&app)[0].duration_ms, 2000);
    assert_eq!(f.get_dur_text(), "2");
    // Typed text that was never taken is replaced by the value too.
    type_text(ui, "7");
    command(ui, "z");
    assert_eq!(effects(&app)[0].duration_ms, 500);
    assert_eq!(f.get_dur_text(), "0.5");
}
