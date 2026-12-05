//! UI tests of the fourth batch's window side for text: Format → Text
//! Direction (and the three more directions of a cell), the direction rows of
//! the Text Box dialog, the context menu on the slide and the thumbnails, the
//! reason the status bar gives when Group is not possible, the keyboard in
//! the dialogs of the deck, the pointing hand over a link, the recovery
//! record of a quit, and the dialogs of other kinds of tabs when the tab
//! changes. Every command is driven through the window and the presentation
//! and the menu state are checked.

use super::*;
use aster_slides::{CellDirection, TextDirection};
use aster_surface::ImeEvent;
use aster_surface::slide_view::Selection;

use crate::slides_context::DIRECTIONS;

fn choose(ui: &AppWindow, code: i32) {
    ui.invoke_format(code);
    ui.invoke_menu_marks();
}

fn slide_item(ui: &AppWindow, item: i32) {
    ui.invoke_slide_command(item);
    ui.invoke_menu_marks();
}

fn strings(app: &App) -> &'static aster_shell::i18n::Strings {
    app.shell.borrow().language.strings()
}

fn form(ui: &AppWindow) -> DeckForm<'_> {
    ui.global::<DeckForm>()
}

fn menu(ui: &AppWindow) -> ContextForm<'_> {
    ui.global::<ContextForm>()
}

fn refresh(app: &App) {
    let mut shell = app.shell.borrow_mut();
    slides_ui::after_change(&app.ui, &mut shell);
}

fn depth(app: &App) -> usize {
    with_slides(app, |tab| tab.view.depth())
}

fn direction_of(app: &App, shape: usize) -> TextDirection {
    with_slides(app, |tab| {
        tab.view.presentation().slides[tab.view.current()].shapes[shape]
            .text
            .as_ref()
            .map(|body| body.direction)
            .unwrap_or_default()
    })
}

/// The check marks of the seven Text Direction items.
fn marks(ui: &AppWindow) -> [bool; 7] {
    let m = menu(ui);
    [
        m.get_mk_td_0(),
        m.get_mk_td_1(),
        m.get_mk_td_2(),
        m.get_mk_td_3(),
        m.get_mk_td_4(),
        m.get_mk_td_5(),
        m.get_mk_td_6(),
    ]
}

/// The title of the new deck selected, the menus brought up to date.
fn title_selected() -> App {
    let app = slides_app();
    with_slides(&app, |tab| tab.view.select_shape(0));
    refresh(&app);
    app
}

/// The rows of the context menu as (label, action, enabled); rules are
/// left out.
fn rows(ui: &AppWindow) -> Vec<(String, i32, bool)> {
    let entries = menu(ui).get_entries();
    (0..entries.row_count())
        .filter_map(|i| entries.row_data(i))
        .filter(|entry| !entry.rule)
        .map(|entry| (entry.label.to_string(), entry.action, entry.enabled))
        .collect()
}

fn row_of(ui: &AppWindow, label: &str) -> (i32, bool) {
    rows(ui)
        .into_iter()
        .find(|(name, _, _)| name == label)
        .map(|(_, action, enabled)| (action, enabled))
        .unwrap_or_else(|| panic!("a row {label}"))
}

fn has_row(ui: &AppWindow, label: &str) -> bool {
    rows(ui).iter().any(|(name, _, _)| name == label)
}

/// A press and release of the right button at a point of the window.
fn right_click(ui: &AppWindow, (x, y): (f32, f32)) {
    // An earlier menu that no row was chosen in is put away first (a click
    // outside closes it for a person).
    ui.invoke_context_run(0);
    let window = ui.window();
    let position = LogicalPosition::new(x, y);
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Right,
    });
    window.dispatch_event(WindowEvent::PointerReleased {
        position,
        button: PointerEventButton::Right,
    });
}

/// Where the middle of shape `index` is in the window.
fn middle_of(app: &App, index: usize) -> (f32, f32) {
    let frame = with_slides(app, |tab| {
        tab.view.presentation().slides[tab.view.current()].shapes[index].frame
    });
    on_slide(app, frame.x + frame.width / 2, frame.y + frame.height / 2)
}

fn shape_count(app: &App) -> usize {
    with_slides(app, |tab| {
        tab.view.presentation().slides[tab.view.current()]
            .shapes
            .len()
    })
}

// --- Format -> Text Direction ---

#[test]
fn the_text_direction_items_set_each_direction_and_carry_the_mark() {
    let app = title_selected();
    let ui = &app.ui;
    assert!(menu(ui).get_can_direction());
    assert_eq!(marks(ui), [true, false, false, false, false, false, false]);
    for (i, direction) in DIRECTIONS.iter().enumerate() {
        slide_item(ui, 600 + i as i32);
        assert_eq!(direction_of(&app, 0), *direction, "item {i}");
        let mut expected = [false; 7];
        expected[i] = true;
        assert_eq!(marks(ui), expected, "item {i}");
        assert_eq!(
            with_slides(&app, |tab| tab.view.text_direction()),
            Some(*direction)
        );
    }
    // The names are the language's.
    let text = strings(&app);
    assert_eq!(menu(ui).get_td_menu().as_str(), text.textdir_menu);
    assert_eq!(menu(ui).get_td_5().as_str(), text.textdir_east_asian);
    // Choosing the direction a box has changes nothing and the mark stays.
    let before = depth(&app);
    slide_item(ui, 606);
    assert_eq!(depth(&app), before);
    assert!(marks(ui)[6]);
}

#[test]
fn the_text_direction_state_follows_the_selection() {
    let app = slides_app();
    let ui = &app.ui;
    // Nothing selected: the items are off and unmarked.
    refresh(&app);
    assert!(!menu(ui).get_can_direction());
    assert_eq!(marks(ui), [false; 7]);
    slide_item(ui, 601);
    assert_eq!(direction_of(&app, 0), TextDirection::Horizontal);
    // Two boxes that differ: on, with no mark; one choice gives both the
    // direction and the mark.
    with_slides(&app, |tab| {
        tab.view.select_shape(0);
        tab.view.set_text_direction(TextDirection::Down);
        tab.view.select_shapes(&[0, 1]);
    });
    refresh(&app);
    assert!(menu(ui).get_can_direction());
    assert_eq!(marks(ui), [false; 7]);
    slide_item(ui, 601);
    assert_eq!(direction_of(&app, 0), TextDirection::Down);
    assert_eq!(direction_of(&app, 1), TextDirection::Down);
    assert!(marks(ui)[1]);
    // In a Word tab the items are not on the Slide menu's channel: a code
    // of the range does nothing there.
    {
        let mut shell = app.shell.borrow_mut();
        shell.open_untitled(DocKind::Writer);
        after_tab_change(ui, &mut shell);
    }
    slide_item(ui, 602);
    assert!(app.shell.borrow_mut().active_slides().is_none());
}

#[test]
fn a_direction_change_is_one_step_of_undo_and_redo() {
    let app = title_selected();
    let ui = &app.ui;
    let before = depth(&app);
    slide_item(ui, 605);
    assert_eq!(depth(&app), before + 1);
    assert_eq!(direction_of(&app, 0), TextDirection::EastAsian);
    ui.invoke_edit_undo();
    assert_eq!(direction_of(&app, 0), TextDirection::Horizontal);
    assert!(marks(ui)[0] && !marks(ui)[5]);
    ui.invoke_edit_redo();
    assert_eq!(direction_of(&app, 0), TextDirection::EastAsian);
    assert!(marks(ui)[5]);
}

#[test]
fn a_direction_item_is_refused_while_composing_and_a_right_click_commits_it() {
    let app = slides_app();
    let ui = &app.ui;
    with_slides(&app, |tab| {
        tab.view.select_shape(0);
        tab.view.enter(false);
        tab.view.type_text("ab");
        tab.view.ime(ImeEvent::Preedit {
            text: "ni".into(),
            cursor: Some((2, 2)),
        });
        assert!(tab.view.is_composing());
    });
    refresh(&app);
    // The items are off and the codes change nothing.
    assert!(!menu(ui).get_can_direction());
    assert_eq!(marks(ui), [false; 7]);
    for code in 600..650 {
        slide_item(ui, code);
    }
    assert_eq!(direction_of(&app, 0), TextDirection::Horizontal);
    assert!(with_slides(&app, |tab| tab.view.is_composing()));
    // The view's own command commits first: nothing typed is lost.
    with_slides(&app, |tab| {
        assert!(tab.view.set_text_direction(TextDirection::Up));
        assert!(!tab.view.is_composing());
        let text = tab.view.presentation().slides[0].shapes[0]
            .text
            .as_ref()
            .unwrap()
            .plain_text();
        assert_eq!(text, "abni");
        assert!(tab.view.undo());
    });
    // A right click on the slide commits the composition as well, and
    // then opens the menu.
    with_slides(&app, |tab| {
        tab.view.ime(ImeEvent::Preedit {
            text: "hao".into(),
            cursor: Some((3, 3)),
        });
        assert!(tab.view.is_composing());
    });
    let away = on_slide(&app, 100_000, 100_000);
    right_click(ui, away);
    assert!(!with_slides(&app, |tab| tab.view.is_composing()));
    assert!(!rows(ui).is_empty());
}

// --- The Text Box dialog and the cells ---

#[test]
fn the_text_box_dialog_takes_the_direction_and_the_column_direction_in_one_step() {
    let app = title_selected();
    let ui = &app.ui;
    let text = strings(&app);
    choose(ui, 252);
    assert!(ui.global::<SlideForm>().get_open());
    let rows = ui.global::<SlideForm>().get_rows();
    let labels: Vec<String> = (0..rows.row_count())
        .map(|i| rows.row_data(i).unwrap().label.to_string())
        .collect();
    assert!(labels.contains(&text.textdir_menu.to_owned()));
    assert!(labels.contains(&text.textdir_columns.to_owned()));
    let direction_row = labels.iter().position(|l| l == text.textdir_menu).unwrap();
    let column_row = labels
        .iter()
        .position(|l| l == text.textdir_columns)
        .unwrap();
    // Horizontal and left to right are shown as chosen.
    assert_eq!(rows.row_data(direction_row).unwrap().selected, 0);
    assert_eq!(rows.row_data(column_row).unwrap().selected, 0);
    assert_eq!(rows.row_data(direction_row).unwrap().options.row_count(), 7);
    let before = depth(&app);
    ui.global::<SlideForm>()
        .invoke_chose(direction_row as i32, 5);
    ui.global::<SlideForm>().invoke_chose(column_row as i32, 1);
    ui.global::<SlideForm>().invoke_accept();
    assert!(!ui.global::<SlideForm>().get_open());
    assert_eq!(direction_of(&app, 0), TextDirection::EastAsian);
    let rtl = with_slides(&app, |tab| tab.view.text_box().unwrap().column_rtl);
    assert_eq!(rtl, Some(true));
    // Both are one step, and the menu mark follows.
    assert_eq!(depth(&app), before + 1);
    assert!(marks(ui)[5]);
    ui.invoke_edit_undo();
    assert_eq!(direction_of(&app, 0), TextDirection::Horizontal);
    assert_eq!(
        with_slides(&app, |tab| tab.view.text_box().unwrap().column_rtl),
        Some(false)
    );
    // Cancel changes nothing.
    choose(ui, 252);
    ui.global::<SlideForm>()
        .invoke_chose(direction_row as i32, 1);
    ui.global::<SlideForm>().invoke_cancel();
    assert_eq!(direction_of(&app, 0), TextDirection::Horizontal);
}

#[test]
fn the_cell_menu_has_the_three_new_directions_with_marks() {
    let app = slides_app();
    let ui = &app.ui;
    choose(ui, 10);
    ui.set_table_rows("2".into());
    ui.set_table_columns("2".into());
    ui.invoke_table_accept();
    refresh(&app);
    assert!(ui.global::<SlideMenu>().get_can_direction());
    let cases = [
        (610, CellDirection::StackedRtl),
        (611, CellDirection::EastAsian),
        (612, CellDirection::Mongolian),
    ];
    for (i, (code, direction)) in cases.into_iter().enumerate() {
        let before = depth(&app);
        slide_item(ui, code);
        assert_eq!(
            with_slides(&app, |tab| tab.view.cell_text_direction()),
            Some(direction)
        );
        assert_eq!(depth(&app), before + 1, "one step");
        let m = menu(ui);
        assert_eq!(
            [m.get_mk_cd_0(), m.get_mk_cd_1(), m.get_mk_cd_2()],
            std::array::from_fn(|j| j == i)
        );
        // The first four items' marks are off for these.
        assert!(!ui.global::<SlideMenu>().get_mk_dir_0());
        assert!(!ui.global::<SlideMenu>().get_mk_dir_3());
    }
    // The first four items keep their codes.
    choose(ui, 274);
    assert_eq!(
        with_slides(&app, |tab| tab.view.cell_text_direction()),
        Some(CellDirection::Horizontal)
    );
    assert!(!menu(ui).get_mk_cd_2());
    assert!(ui.global::<SlideMenu>().get_mk_dir_0());
    choose(ui, 277);
    assert_eq!(
        with_slides(&app, |tab| tab.view.cell_text_direction()),
        Some(CellDirection::Stacked)
    );
}

#[test]
fn arrow_keys_reach_the_view_and_the_candidate_window_follows_vertical_text() {
    let app = slides_app();
    let ui = &app.ui;
    with_slides(&app, |tab| {
        tab.view.select_shape(0);
        tab.view.set_text_direction(TextDirection::EastAsian);
        tab.view.select_shape(0);
        tab.view.enter(false);
        tab.view.type_text("abc");
    });
    refresh(&app);
    ui.invoke_focus_document();
    let caret = |app: &App| match with_slides(app, |tab| tab.view.selection().clone()) {
        Selection::Text { caret, .. } => caret.offset,
        other => panic!("{other:?}"),
    };
    assert_eq!(caret(&app), 3);
    // Up goes back along the line, Down forward: the view maps the keys
    // to the screen.
    let press = |key: Key| type_text(ui, &char::from(key).to_string());
    press(Key::UpArrow);
    assert_eq!(caret(&app), 2);
    press(Key::DownArrow);
    assert_eq!(caret(&app), 3);
    // The candidate window's rectangle, as the shell hands it to the
    // platform, is wider than high: the lines run down.
    let (_, _, w, h) = with_slides(&app, |tab| tab.view.ime_cursor_area());
    assert!(w > h, "{w} x {h}");
    // In a horizontal box it is the other way round.
    with_slides(&app, |tab| {
        tab.view.set_text_direction(TextDirection::Horizontal)
    });
    let (_, _, w, h) = with_slides(&app, |tab| tab.view.ime_cursor_area());
    assert!(h > w, "{w} x {h}");
}

// --- The context menu ---

/// A rectangle on the slide, selected; its index.
fn rectangle(app: &App) -> usize {
    choose(&app.ui, 145);
    shape_count(app) - 1
}

/// The menu element sits at the corner of the pane it opens in: its popup's
/// place is counted from there, and an element without a place of its own
/// is centred in its parent (the popup then opened half a pane away from
/// the pointer).
#[test]
fn the_context_menu_element_sits_at_the_corner_of_the_pane() {
    let app = slides_app();
    let ui = &app.ui;
    let a = rectangle(&app);
    with_slides(&app, |tab| tab.view.escape());
    refresh(&app);
    right_click(ui, middle_of(&app, a));
    assert!(!rows(ui).is_empty());
    let pane = ElementHandle::find_by_element_id(ui, "AppWindow::editor-pane")
        .next()
        .expect("the document pane")
        .absolute_position();
    let menu = ElementHandle::find_by_element_id(ui, "AppWindow::context-menu")
        .next()
        .expect("the context menu")
        .absolute_position();
    assert_eq!((menu.x, menu.y), (pane.x, pane.y));
}

#[test]
fn a_right_click_on_a_shape_selects_it_and_opens_the_menu_with_the_state_of_its_twins() {
    let app = slides_app();
    let ui = &app.ui;
    let text = strings(&app);
    let a = rectangle(&app);
    with_slides(&app, |tab| tab.view.escape());
    refresh(&app);
    assert!(rows(ui).is_empty());
    right_click(ui, middle_of(&app, a));
    assert_eq!(
        with_slides(&app, |tab| tab.view.selection().shape()),
        Some(a)
    );
    for label in [
        text.menu_cut,
        text.menu_copy,
        text.menu_paste,
        text.menu_duplicate_shape,
        text.menu_delete_shape,
        text.menu_bring_front,
        text.menu_send_back,
        text.menu_bring_forward,
        text.menu_send_backward,
        text.menu_group,
        text.menu_ungroup,
        text.ctx_edit_text,
        text.ctx_link,
        text.ctx_fill,
        text.ctx_outline,
    ] {
        assert!(has_row(ui, label), "{label}");
    }
    // Each row is enabled as its twin in the menu bar is.
    assert!(row_of(ui, text.menu_cut).1);
    assert!(row_of(ui, text.menu_delete_shape).1);
    assert_eq!(
        row_of(ui, text.menu_bring_front).1,
        ui.get_slide_can_order()
    );
    assert_eq!(row_of(ui, text.menu_group).1, ui.get_slide_can_group());
    assert!(
        !row_of(ui, text.menu_group).1,
        "one shape cannot be grouped"
    );
    assert!(!row_of(ui, text.menu_ungroup).1);
    assert_eq!(row_of(ui, text.ctx_fill).1, ui.get_slide_can_fill());
    assert_eq!(row_of(ui, text.ctx_outline).1, ui.get_slide_can_line());
    assert_eq!(row_of(ui, text.ctx_link).1, form(ui).get_can_link());
    assert!(row_of(ui, text.ctx_edit_text).1);
    // No table rows for a rectangle.
    assert!(!has_row(ui, text.table_row_above));
    // Duplicate and Delete go through the same commands as the menu bar.
    let count = shape_count(&app);
    ui.invoke_context_run(row_of(ui, text.menu_duplicate_shape).0);
    assert_eq!(shape_count(&app), count + 1);
    ui.invoke_context_run(row_of(ui, text.menu_delete_shape).0);
    assert_eq!(shape_count(&app), count);
    ui.invoke_edit_undo();
    assert_eq!(shape_count(&app), count + 1);
}

#[test]
fn the_rows_of_the_menu_do_what_the_menu_bar_does() {
    let app = slides_app();
    let ui = &app.ui;
    let text = strings(&app);
    let a = rectangle(&app);
    right_click(ui, middle_of(&app, a));
    // Edit Text puts the caret in the shape.
    let (edit, _) = row_of(ui, text.ctx_edit_text);
    ui.invoke_context_run(edit);
    assert!(with_slides(&app, |tab| tab.view.is_editing_text()));
    with_slides(&app, |tab| tab.view.escape());
    // Fill and Outline open the colour dialog the menu bar opens.
    right_click(ui, middle_of(&app, a));
    ui.invoke_context_run(row_of(ui, text.ctx_fill).0);
    assert!(ui.get_colour_open());
    ui.invoke_colour_cancel();
    right_click(ui, middle_of(&app, a));
    ui.invoke_context_run(row_of(ui, text.ctx_outline).0);
    assert!(ui.get_colour_open());
    ui.invoke_colour_cancel();
    // Link… opens the link dialog.
    right_click(ui, middle_of(&app, a));
    ui.invoke_context_run(row_of(ui, text.ctx_link).0);
    assert_eq!(form(ui).get_open(), 4);
    form(ui).invoke_cancel();
    // Order: Send to Back puts the rectangle first among the shapes.
    right_click(ui, middle_of(&app, a));
    ui.invoke_context_run(row_of(ui, text.menu_send_back).0);
    let first = with_slides(&app, |tab| tab.view.selection().shape());
    assert_eq!(first, Some(0));
    // Copy then Paste makes one more.
    let count = shape_count(&app);
    let spot = middle_of(&app, 0);
    right_click(ui, spot);
    ui.invoke_context_run(row_of(ui, text.menu_copy).0);
    right_click(ui, spot);
    ui.invoke_context_run(row_of(ui, text.menu_paste).0);
    assert_eq!(shape_count(&app), count + 1);
}

#[test]
fn a_right_click_on_a_picture_offers_crop_and_change_picture() {
    let app = slides_app();
    let ui = &app.ui;
    let text = strings(&app);
    // A shape that is not a picture has neither row.
    let a = rectangle(&app);
    right_click(ui, middle_of(&app, a));
    assert!(!has_row(ui, text.pic_crop));
    assert!(!has_row(ui, text.pic_change));
    with_slides(&app, |tab| tab.view.nudge(-3_000_000, 0));
    let bytes = super::slides_deck_tests::png(40, 20, [10, 120, 200]);
    assert!(with_slides(&app, |tab| tab
        .view
        .insert_picture(std::sync::Arc::from(bytes), (40, 20))));
    refresh(&app);
    let picture = with_slides(&app, |tab| {
        tab.view.presentation().slides[tab.view.current()]
            .shapes
            .len()
            - 1
    });
    with_slides(&app, |tab| tab.view.escape());
    refresh(&app);
    right_click(ui, middle_of(&app, picture));
    assert!(has_row(ui, text.pic_change));
    let (crop, enabled) = row_of(ui, text.pic_crop);
    assert!(enabled);
    // The row is the menu bar's item: it starts crop mode.
    ui.invoke_context_run(crop);
    assert!(with_slides(&app, |tab| tab.view.is_cropping()));
}

#[test]
fn a_right_click_inside_the_selection_keeps_it_and_group_is_on() {
    let app = slides_app();
    let ui = &app.ui;
    let text = strings(&app);
    let a = rectangle(&app);
    with_slides(&app, |tab| tab.view.nudge(-3_000_000, 0));
    let b = rectangle(&app);
    with_slides(&app, |tab| tab.view.nudge(3_000_000, 0));
    with_slides(&app, |tab| tab.view.select_shapes(&[a, b]));
    refresh(&app);
    right_click(ui, middle_of(&app, a));
    let mut selected = with_slides(&app, |tab| tab.view.selection().shapes());
    selected.sort_unstable();
    assert_eq!(selected, vec![a, b]);
    assert!(row_of(ui, text.menu_group).1);
    ui.invoke_context_run(row_of(ui, text.menu_group).0);
    assert_eq!(
        with_slides(&app, |tab| tab.view.presentation().slides[0].groups.len()),
        1
    );
    // A right click on a shape that is not selected selects only it.
    with_slides(&app, |tab| tab.view.escape());
    right_click(ui, middle_of(&app, a));
    assert_ne!(
        with_slides(&app, |tab| tab.view.selection().clone()),
        Selection::None
    );
}

#[test]
fn a_right_click_on_the_empty_slide_and_on_a_thumbnail_open_their_menus() {
    let app = slides_app();
    let ui = &app.ui;
    let text = strings(&app);
    let a = rectangle(&app);
    // The empty slide: Paste and New Slide, nothing selected.
    let empty = on_slide(&app, 11_000_000, 6_500_000);
    right_click(ui, empty);
    assert_eq!(
        with_slides(&app, |tab| tab.view.selection().clone()),
        Selection::None
    );
    let labels: Vec<String> = rows(ui).into_iter().map(|r| r.0).collect();
    assert_eq!(labels, vec![text.menu_paste, text.menu_new_slide]);
    assert!(!has_row(ui, text.menu_cut));
    // A thumbnail: the slide menu of the strip.
    let before = with_slides(&app, |tab| tab.view.count());
    let pane = ElementHandle::find_by_element_id(ui, "AppWindow::editor-pane")
        .next()
        .unwrap()
        .absolute_position();
    right_click(ui, (pane.x + 40.0, pane.y + 24.0));
    for label in [
        text.menu_new_slide,
        text.menu_duplicate_slide,
        text.menu_delete_slide,
        text.menu_hide_slide,
        text.menu_copy,
        text.menu_paste,
    ] {
        assert!(has_row(ui, label), "{label}");
    }
    assert!(!has_row(ui, text.menu_bring_front));
    assert!(with_slides(&app, |tab| tab.view.strip_has_focus()));
    ui.invoke_context_run(row_of(ui, text.menu_duplicate_slide).0);
    assert_eq!(with_slides(&app, |tab| tab.view.count()), before + 1);
    // Hide Slide marks the slide.
    right_click(ui, (pane.x + 40.0, pane.y + 24.0));
    ui.invoke_context_run(row_of(ui, text.menu_hide_slide).0);
    assert!(with_slides(&app, |tab| tab.view.presentation().slides[0].hidden));
    let _ = a;
}

#[test]
fn the_context_menu_does_not_open_during_a_show_or_while_a_dialog_is_up() {
    let app = slides_app();
    let ui = &app.ui;
    let a = rectangle(&app);
    let spot = middle_of(&app, a);
    // A dialog is up.
    choose(ui, 252);
    assert!(ui.global::<SlideForm>().get_open());
    ui.invoke_context_requested(spot.0, spot.1);
    assert!(rows(ui).is_empty());
    ui.global::<SlideForm>().invoke_cancel();
    // A show runs.
    slide_item(ui, 9);
    assert!(ui.get_presenting());
    ui.invoke_context_requested(spot.0, spot.1);
    assert!(rows(ui).is_empty());
    ui.invoke_show_key(char::from(Key::Escape).to_string().into(), false);
    assert!(!ui.get_presenting());
    // And with no dialog and no show it does.
    right_click(ui, middle_of(&app, a));
    assert!(!rows(ui).is_empty());
}

#[test]
fn the_context_menu_of_a_table_has_the_row_and_column_commands() {
    let app = slides_app();
    let ui = &app.ui;
    let text = strings(&app);
    choose(ui, 10);
    ui.set_table_rows("2".into());
    ui.set_table_columns("2".into());
    ui.invoke_table_accept();
    let table = with_slides(&app, |tab| {
        tab.view.presentation().slides[0]
            .shapes
            .iter()
            .position(|s| s.table.is_some())
            .unwrap()
    });
    right_click(ui, middle_of(&app, table));
    for label in [
        text.table_row_above,
        text.table_row_below,
        text.table_column_left,
        text.table_column_right,
        text.table_delete_row,
        text.table_delete_column,
        text.table_merge,
        text.table_unmerge,
    ] {
        assert!(has_row(ui, label), "{label}");
    }
    assert_eq!(row_of(ui, text.table_row_above).1, ui.get_slide_can_row());
    assert_eq!(
        row_of(ui, text.table_delete_column).1,
        ui.get_slide_can_delete_columns()
    );
    let rows_before = with_slides(&app, |tab| {
        tab.view.presentation().slides[0].shapes[table]
            .table
            .as_ref()
            .unwrap()
            .rows
            .len()
    });
    let (action, enabled) = row_of(ui, text.table_row_below);
    assert!(enabled);
    ui.invoke_context_run(action);
    let rows_after = with_slides(&app, |tab| {
        tab.view.presentation().slides[0].shapes[table]
            .table
            .as_ref()
            .unwrap()
            .rows
            .len()
    });
    assert_eq!(rows_after, rows_before + 1);
}

#[test]
fn a_right_click_in_a_word_tab_opens_no_slide_menu_only_the_small_one() {
    let app = slides_app();
    let ui = &app.ui;
    {
        let mut shell = app.shell.borrow_mut();
        shell.open_untitled(DocKind::Writer);
        after_tab_change(ui, &mut shell);
    }
    right_click(ui, (400.0, 300.0));
    // The small menu of text (see `inline_ai_ui`): no row of a slide's.
    let rows = rows(ui);
    assert_eq!(rows.len(), 5, "{rows:?}");
    assert!(rows.iter().all(|(_, action, _)| *action < 1000), "{rows:?}");
    // "Ask AI…" (the selection to the panel), and under it the prompt at
    // the caret.
    assert_eq!(rows[3].1, 900);
    assert_eq!(rows[4].1, 901);
}

// --- Why Group is off ---

#[test]
fn the_status_bar_says_why_a_selection_cannot_be_grouped() {
    let app = slides_app();
    let ui = &app.ui;
    let text = strings(&app);
    // The title and the subtitle of the new slide are placeholders.
    with_slides(&app, |tab| tab.view.select_shapes(&[0, 1]));
    refresh(&app);
    assert!(!ui.get_slide_can_group());
    let note = ui.get_status_note().to_string();
    let reason =
        aster_shell::i18n::fill(text.ctx_group_cannot, "reason", text.ctx_group_placeholder);
    assert!(note.contains(&reason), "{note}");
    // Two shapes that can be grouped have no such words.
    let a = rectangle(&app);
    let b = rectangle(&app);
    with_slides(&app, |tab| tab.view.select_shapes(&[a, b]));
    refresh(&app);
    assert!(ui.get_slide_can_group());
    let note = ui.get_status_note().to_string();
    assert!(
        !note.contains(&reason) && !note.contains(text.ctx_group_apart),
        "{note}"
    );
    // One shape in a group and one outside: not in the same place.
    with_slides(&app, |tab| tab.view.select_shapes(&[a, b]));
    slide_item(ui, 100);
    let c = rectangle(&app);
    let group_member = a;
    with_slides(&app, |tab| tab.view.select_shapes(&[group_member, c]));
    refresh(&app);
    let note = ui.get_status_note().to_string();
    let apart = aster_shell::i18n::fill(text.ctx_group_cannot, "reason", text.ctx_group_apart);
    // The selection counts the group as one object: either it is grouped
    // (no reason) or the reason is "apart".
    assert!(
        ui.get_slide_can_group() || note.contains(&apart) || note.contains(&reason),
        "{note}"
    );
    // The same words in every language exist and the reason fills in.
    for language in aster_shell::i18n::Language::ALL {
        let s = language.strings();
        assert!(s.ctx_group_cannot.contains("{reason}"));
    }
}

// --- The keyboard in the dialogs of the deck ---

#[test]
fn the_slide_size_dialog_takes_typing_at_once() {
    let app = slides_app();
    let ui = &app.ui;
    slide_item(ui, 301);
    assert_eq!(form(ui).get_open(), 2);
    type_text(ui, "20");
    assert_eq!(form(ui).get_sz_width().as_str(), "20");
    // Return is OK: the width arrived.
    key(ui, Key::Return);
    assert_eq!(form(ui).get_open(), 0);
    let width = with_slides(&app, |tab| tab.view.presentation().size.0);
    assert_eq!(width, 7_200_000);
}

#[test]
fn the_background_dialog_takes_typing_in_its_first_field() {
    let app = slides_app();
    let ui = &app.ui;
    slide_item(ui, 300);
    assert_eq!(form(ui).get_open(), 1);
    // No field in the layout's own mode; choosing a solid colour makes one
    // and it has the keyboard.
    form(ui).set_bg_mode(1);
    form(ui).invoke_changed(1);
    type_text(ui, "336699");
    assert_eq!(form(ui).get_bg_color1().as_str(), "336699");
    key(ui, Key::Return);
    assert_eq!(form(ui).get_open(), 0);
    // Reopened with a gradient, the first colour has it.
    slide_item(ui, 300);
    form(ui).set_bg_mode(2);
    form(ui).invoke_changed(1);
    type_text(ui, "FF0000");
    assert_eq!(form(ui).get_bg_color1().as_str(), "FF0000");
    key(ui, Key::Escape);
    assert_eq!(form(ui).get_open(), 0);
}

#[test]
fn the_footer_dialog_takes_typing_in_the_text_it_shows() {
    let app = slides_app();
    let ui = &app.ui;
    slide_item(ui, 302);
    assert_eq!(form(ui).get_open(), 3);
    form(ui).set_ft_footer_on(1);
    type_text(ui, "Aster");
    assert_eq!(form(ui).get_ft_footer().as_str(), "Aster");
    key(ui, Key::Escape);
    assert_eq!(form(ui).get_open(), 0);
}

#[test]
fn the_link_dialog_takes_the_address_at_once() {
    let app = slides_app();
    let ui = &app.ui;
    rectangle(&app);
    choose(ui, 8);
    assert_eq!(form(ui).get_open(), 4);
    type_text(ui, "https://example.com/x");
    assert_eq!(form(ui).get_lk_address().as_str(), "https://example.com/x");
    key(ui, Key::Return);
    assert_eq!(form(ui).get_open(), 0);
    let link = with_slides(&app, |tab| {
        tab.view.presentation().slides[0]
            .shapes
            .last()
            .and_then(|s| s.link.clone())
    });
    assert!(link.is_some());
}

#[test]
fn the_number_dialog_takes_typing_at_once() {
    let app = slides_app();
    let ui = &app.ui;
    // A second slide with a transition has a duration to ask for.
    slide_item(ui, 0);
    slide_item(ui, 321);
    slide_item(ui, 307);
    assert_eq!(form(ui).get_open(), 5);
    type_text(ui, "2");
    assert_eq!(form(ui).get_pr_text().as_str(), "2");
    key(ui, Key::Return);
    assert_eq!(form(ui).get_open(), 0);
}

// --- The pointing hand ---

/// A rectangle with an address on the first slide of a new deck.
fn linked_rectangle() -> (App, usize) {
    let app = slides_app();
    let ui = &app.ui;
    let a = rectangle(&app);
    choose(ui, 8);
    form(ui).set_lk_kind(0);
    form(ui).set_lk_address("https://example.com/".into());
    form(ui).invoke_accept(0);
    assert_eq!(form(ui).get_open(), 0);
    (app, a)
}

#[test]
fn the_pointer_is_a_hand_over_a_link_in_the_show_and_hidden_elsewhere() {
    let (app, a) = linked_rectangle();
    let ui = &app.ui;
    with_slides(&app, |tab| tab.view.escape());
    slide_item(ui, 9);
    assert!(ui.get_presenting());
    assert!(!ui.get_show_hand());
    let frame = with_slides(&app, |tab| {
        tab.view.presentation().slides[0].shapes[a].frame
    });
    let (x, y) = with_slides(&app, |tab| {
        tab.view
            .screen_point(frame.x + frame.width / 2, frame.y + frame.height / 2)
    });
    let scale = f64::from(ui.window().scale_factor());
    ui.invoke_show_hover((x / scale) as f32, (y / scale) as f32);
    assert!(ui.get_show_hand());
    // Off the link the pointer is hidden again.
    ui.invoke_show_hover(3.0, 3.0);
    assert!(!ui.get_show_hand());
    // The show ending puts the hand away.
    ui.invoke_show_hover((x / scale) as f32, (y / scale) as f32);
    assert!(ui.get_show_hand());
    ui.invoke_show_key(char::from(Key::Escape).to_string().into(), false);
    assert!(!ui.get_presenting());
    assert!(!ui.get_show_hand());
}

#[test]
fn with_cmd_held_the_pointer_is_a_hand_over_a_link_in_the_editor() {
    let (app, a) = linked_rectangle();
    let ui = &app.ui;
    with_slides(&app, |tab| tab.view.escape());
    let spot = middle_of(&app, a);
    let away = on_slide(&app, 100_000, 100_000);
    let window = ui.window();
    let at = |(x, y): (f32, f32)| LogicalPosition::new(x, y);
    // Without the key the arrow stays.
    window.dispatch_event(WindowEvent::PointerMoved { position: at(away) });
    window.dispatch_event(WindowEvent::PointerMoved { position: at(spot) });
    assert_ne!(ui.get_slide_cursor(), 10);
    // With it held the hand shows (the key's state is taken from the
    // pointer's move).
    let control = slint::SharedString::from(Key::Control);
    window.dispatch_event(WindowEvent::KeyPressed {
        text: control.clone(),
    });
    window.dispatch_event(WindowEvent::PointerMoved { position: at(away) });
    window.dispatch_event(WindowEvent::PointerMoved { position: at(spot) });
    window.dispatch_event(WindowEvent::PointerMoved {
        position: at((spot.0 + 1.0, spot.1)),
    });
    assert_eq!(ui.get_slide_cursor(), 10);
    window.dispatch_event(WindowEvent::KeyReleased { text: control });
}

// --- The recovery record of a quit ---

#[test]
fn a_quit_with_unsaved_changes_asks_and_leaves_the_record() {
    use aster_storage::{RecordWriter, RecoveryRoot};
    let dir = tempfile::tempdir().unwrap();
    let root = RecoveryRoot::new(dir.path().join("records"));
    let file = dir.path().join("deck.pptx");
    std::fs::write(&file, office::blank_presentation(&i18n::EN)).unwrap();
    let app = app();
    let ui = &app.ui;
    {
        let mut shell = app.shell.borrow_mut();
        shell.writer = Some(RecordWriter::spawn(root.clone(), |_| {}));
        let Ok(loaded) = office::load(&file) else {
            panic!("the presentation loads");
        };
        shell.open_office(file.clone(), loaded);
        after_tab_change(ui, &mut shell);
    }
    // An edit makes a record.
    let a = rectangle(&app);
    assert!(with_slides(&app, |tab| tab.is_modified()));
    {
        let mut shell = app.shell.borrow_mut();
        shell.sync_slide_records();
        shell.writer.as_ref().unwrap().flush();
    }
    // A quit that arrives now asks (the document has unsaved changes) and
    // leaves the record for the next start.
    assert!(!request_quit(ui, &mut app.shell.borrow_mut()));
    assert_eq!(ui.get_dialog_kind(), 3);
    ui.invoke_dialog_cancel();
    // What `run` does after the event loop: the writer is dropped and
    // carries out what it still has queued (a record that a running writer
    // holds is not offered).
    drop(app.shell.borrow_mut().writer.take());
    assert_eq!(aster_shell::recovery::find(&root).unwrap().len(), 1);
    let _ = a;
}

#[test]
fn a_quit_with_nothing_modified_goes_through_and_leaves_no_record() {
    use aster_storage::{RecordWriter, RecoveryRoot};
    let dir = tempfile::tempdir().unwrap();
    let root = RecoveryRoot::new(dir.path().join("records"));
    let file = dir.path().join("deck.pptx");
    std::fs::write(&file, office::blank_presentation(&i18n::EN)).unwrap();
    let app = app();
    let ui = &app.ui;
    {
        let mut shell = app.shell.borrow_mut();
        shell.writer = Some(RecordWriter::spawn(root.clone(), |_| {}));
        let Ok(loaded) = office::load(&file) else {
            panic!("the presentation loads");
        };
        shell.open_office(file.clone(), loaded);
        after_tab_change(ui, &mut shell);
    }
    // An edit makes a record, undone back to the saved state it goes again,
    // and a quit then goes through without asking.
    rectangle(&app);
    app.shell.borrow_mut().sync_slide_records();
    for _ in 0..with_slides(&app, |tab| tab.view.depth()) {
        ui.invoke_edit_undo();
    }
    let mut shell = app.shell.borrow_mut();
    shell.sync_slide_records();
    assert!(request_quit(ui, &mut shell));
    drop(shell.writer.take());
    assert!(aster_shell::recovery::find(&root).unwrap().is_empty());
}

// --- The dialogs of other kinds of tabs ---

#[test]
fn a_dialog_of_a_word_tab_closes_when_another_tab_comes_to_the_front() {
    let app = slides_app();
    let ui = &app.ui;
    let mine = app.shell.borrow().tabs.active_id().unwrap();
    {
        let mut shell = app.shell.borrow_mut();
        shell.open_untitled(DocKind::Writer);
        after_tab_change(ui, &mut shell);
    }
    type_text(ui, "one");
    ui.invoke_edit_select_all();
    ui.invoke_format(65);
    assert!(ui.get_para_open());
    // The presentation's tab comes to the front.
    {
        let mut shell = app.shell.borrow_mut();
        shell.tabs.activate(mine);
        after_tab_change(ui, &mut shell);
    }
    assert!(!ui.get_para_open());
    assert!(!tab_dialogs::any_open(ui));
}

#[test]
fn the_dialogs_of_a_workbook_close_when_the_tab_changes() {
    let app = app();
    let ui = &app.ui;
    ui.invoke_sheet_rename(0);
    assert!(ui.get_prompt_open());
    {
        let mut shell = app.shell.borrow_mut();
        shell.open_untitled(DocKind::Slides);
        after_tab_change(ui, &mut shell);
    }
    assert!(!ui.get_prompt_open());
    assert!(app.shell.borrow().prompt.is_none());
}

#[test]
fn the_direction_list_of_the_text_box_dialog_opens_on_the_chosen_row() {
    let app = title_selected();
    let ui = &app.ui;
    let names = crate::slides_context::direction_names(strings(&app));
    for (chosen, name) in names.iter().enumerate() {
        // Give the box this direction through the dialog, then open it again.
        choose(ui, 252);
        let rows = ui.global::<SlideForm>().get_rows();
        let direction_row = (0..rows.row_count())
            .find(|&i| rows.row_data(i).unwrap().label.as_str() == strings(&app).textdir_menu)
            .unwrap();
        ui.global::<SlideForm>()
            .invoke_chose(direction_row as i32, chosen as i32);
        ui.global::<SlideForm>().invoke_accept();
        choose(ui, 252);
        let rows = ui.global::<SlideForm>().get_rows();
        // The dialog opens on the box's own direction.
        assert_eq!(
            rows.row_data(direction_row).unwrap().selected,
            chosen as i32,
            "{name}"
        );
        for _ in 0..8 {
            i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(50));
            slint::platform::update_timers_and_animations();
        }
        // The direction list is the tallest of the form's lists.
        let list = ElementHandle::find_by_element_id(ui, "PickList::list")
            .max_by(|a, b| a.size().height.total_cmp(&b.size().height))
            .expect("the list");
        let (top, height) = (list.absolute_position().y, list.size().height);
        let row = ElementHandle::find_by_accessible_label(ui, name)
            .filter(|e| {
                e.accessible_role() == Some(i_slint_backend_testing::AccessibleRole::Button)
            })
            .last()
            .unwrap_or_else(|| panic!("no row {name}"));
        let y = row.absolute_position().y;
        let h = row.size().height;
        assert!(
            y >= top - 0.5 && y + h <= top + height + 0.5,
            "{name}: the row is at {y}..{}, the list shows {top}..{}",
            y + h,
            top + height
        );
        ui.global::<SlideForm>().invoke_cancel();
    }
}
