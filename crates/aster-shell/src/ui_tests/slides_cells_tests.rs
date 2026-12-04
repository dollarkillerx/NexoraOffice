//! UI tests of the cells of a table in a presentation in the window (batch
//! 3): the Borders submenu and Border Style…, Cell Margins…, the direction of
//! the text, the table options and styles, and ranges of cells on the
//! clipboard (copy, cut, paste at another cell, tab-separated text, refusals
//! in the status bar). Every command is driven through the window's callbacks
//! and the presentation and the menu state are checked.

use super::*;
use aster_slides::{CellDirection, Dash, EdgeKind, EdgeState, Shape, Table, TableOption};
use aster_surface::slide_view::Selection;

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

fn depth(app: &App) -> usize {
    with_slides(app, |tab| tab.view.depth())
}

fn selection(app: &App) -> Selection {
    with_slides(app, |tab| tab.view.selection().clone())
}

fn after_change_in(app: &App) {
    let mut shell = app.shell.borrow_mut();
    slides_ui::after_change(&app.ui, &mut shell);
}

fn with_table(app: &App, rows: usize, columns: usize) {
    let ui = &app.ui;
    choose(ui, 10);
    assert!(ui.get_table_open());
    ui.set_table_rows(rows.to_string().into());
    ui.set_table_columns(columns.to_string().into());
    ui.invoke_table_accept();
    assert!(!ui.get_table_open());
}

fn table_shape(app: &App) -> Shape {
    with_slides(app, |tab| {
        tab.view.presentation().slides[tab.view.current()]
            .shapes
            .iter()
            .find(|shape| shape.table.is_some())
            .expect("a table on the slide")
            .clone()
    })
}

fn table(app: &App) -> Table {
    table_shape(app).table.unwrap()
}

fn cell_text(app: &App, at: (usize, usize)) -> String {
    table(app)
        .cell(at)
        .and_then(|c| c.text.as_ref())
        .map(|b| b.plain_text())
        .unwrap_or_default()
}

fn cell_point(app: &App, at: (usize, usize)) -> (f64, f64) {
    present(&app.ui, &mut app.shell.borrow_mut());
    let shape = table_shape(app);
    let table = shape.table.as_ref().unwrap();
    let x = shape.frame.x + table.columns[..at.1].iter().sum::<i64>() + table.columns[at.1] / 2;
    let y = shape.frame.y
        + table.rows[..at.0].iter().map(|r| r.height).sum::<i64>()
        + table.rows[at.0].height / 2;
    with_slides(app, |tab| tab.view.screen_point(x, y))
}

fn select_cells(app: &App, from: (usize, usize), to: (usize, usize)) {
    let ui = &app.ui;
    let (x0, y0) = cell_point(app, from);
    let (x1, y1) = cell_point(app, to);
    let mut shell = app.shell.borrow_mut();
    slides_ui::pointer_down(ui, &mut shell, x0, y0, false, 1);
    slides_ui::pointer_drag(ui, &mut shell, x1, y1);
    slides_ui::pointer_up(ui, &mut shell);
}

fn click_cell(app: &App, at: (usize, usize)) {
    let (x, y) = cell_point(app, at);
    let mut shell = app.shell.borrow_mut();
    slides_ui::pointer_down(&app.ui, &mut shell, x, y, false, 1);
    slides_ui::pointer_up(&app.ui, &mut shell);
}

fn type_in_cell(app: &App, at: (usize, usize), text: &str) {
    click_cell(app, at);
    with_slides(app, |tab| {
        tab.view.select_all();
        tab.view.type_text(text);
    });
    after_change_in(app);
}

fn type_in_form(ui: &AppWindow, row: usize, text: &str) {
    ui.global::<SlideForm>()
        .invoke_edited(row as i32, text.into());
}

fn edge(app: &App, kind: EdgeKind) -> Option<EdgeState> {
    with_slides(app, |tab| tab.view.cell_border_state(kind))
}

#[test]
fn the_borders_menu_applies_the_border_look_and_border_style_sets_it() {
    let app = slides_app();
    let ui = &app.ui;
    let menu = ui.global::<SlideMenu>();
    assert!(!menu.get_can_borders());
    with_table(&app, 3, 3);
    select_cells(&app, (0, 0), (1, 1));
    assert!(menu.get_can_borders());
    // The look starts as a black, solid, one point line.
    let steps = depth(&app);
    choose(ui, 261);
    assert_eq!(depth(&app), steps + 1);
    match edge(&app, EdgeKind::Top) {
        Some(EdgeState::Line(line)) => {
            assert_eq!(line.color, [0, 0, 0, 0xFF]);
            assert_eq!(line.width, 12_700);
            assert_eq!(line.dash, Dash::Solid);
        }
        other => panic!("{other:?}"),
    }
    // The line between the cells inside is not an outside edge.
    assert_ne!(
        edge(&app, EdgeKind::InsideH),
        edge(&app, EdgeKind::Top),
        "{:?}",
        edge(&app, EdgeKind::InsideH)
    );
    undo(&app.ui);
    assert_eq!(depth(&app), steps);
    // Border Style…: a red, two point, dashed line on the outside.
    choose(ui, 272);
    assert!(ui.global::<SlideForm>().get_open());
    type_in_form(ui, 0, "FF0000");
    type_in_form(ui, 1, "2");
    ui.global::<SlideForm>().invoke_chose(2, 2);
    ui.global::<SlideForm>().invoke_chose(3, 2);
    ui.global::<SlideForm>().invoke_accept();
    assert!(!ui.global::<SlideForm>().get_open());
    assert_eq!(depth(&app), steps + 1);
    match edge(&app, EdgeKind::Left) {
        Some(EdgeState::Line(line)) => {
            assert_eq!(line.color, [0xFF, 0, 0, 0xFF]);
            assert_eq!(line.width, 25_400);
            assert_eq!(line.dash, Dash::Dash);
        }
        other => panic!("{other:?}"),
    }
    // The look is kept: the menu's inside line is red and dashed too.
    choose(ui, 262);
    match edge(&app, EdgeKind::InsideV) {
        Some(EdgeState::Line(line)) => assert_eq!(line.dash, Dash::Dash),
        other => panic!("{other:?}"),
    }
    // No border takes every line away.
    choose(ui, 271);
    for kind in [EdgeKind::Top, EdgeKind::Left, EdgeKind::InsideV] {
        assert_eq!(edge(&app, kind), Some(EdgeState::NoLine), "{kind:?}");
    }
    // Only setting the look changes no cell.
    let steps = depth(&app);
    choose(ui, 272);
    type_in_form(ui, 1, "3");
    ui.global::<SlideForm>().invoke_chose(3, 0);
    ui.global::<SlideForm>().invoke_accept();
    assert_eq!(depth(&app), steps);
    assert_eq!(slides_cells::border_look().width, 38_100);
}

#[test]
fn a_wrong_value_in_border_style_is_said_and_the_dialog_stays() {
    let app = slides_app();
    let ui = &app.ui;
    let s = strings(&app);
    with_table(&app, 2, 2);
    select_cells(&app, (0, 0), (1, 1));
    choose(ui, 272);
    type_in_form(ui, 0, "red");
    ui.global::<SlideForm>().invoke_accept();
    assert!(ui.global::<SlideForm>().get_open());
    assert_eq!(
        ui.global::<SlideForm>().get_problem().as_str(),
        s.sx_err_colour
    );
    type_in_form(ui, 0, "00FF00");
    type_in_form(ui, 1, "99");
    ui.global::<SlideForm>().invoke_accept();
    assert!(ui.global::<SlideForm>().get_open());
    assert!(ui.global::<SlideForm>().get_problem().contains("20"));
    let steps = depth(&app);
    ui.global::<SlideForm>().invoke_cancel();
    assert!(!ui.global::<SlideForm>().get_open());
    assert_eq!(depth(&app), steps);
}

#[test]
fn cell_margins_are_set_in_centimetres_or_back_to_the_default() {
    let app = slides_app();
    let ui = &app.ui;
    with_table(&app, 2, 2);
    click_cell(&app, (0, 0));
    let steps = depth(&app);
    choose(ui, 273);
    assert!(ui.global::<SlideForm>().get_open());
    type_in_form(ui, 0, "0.5");
    type_in_form(ui, 2, "0.2");
    ui.global::<SlideForm>().invoke_accept();
    assert!(!ui.global::<SlideForm>().get_open());
    assert_eq!(depth(&app), steps + 1);
    let margins = with_slides(&app, |tab| tab.view.cell_margins().unwrap());
    assert_eq!(margins.left, Some(180_000));
    assert_eq!(margins.top, Some(72_000));
    // The sides that were not touched keep their value.
    assert_eq!(margins.right, Some(91_440));
    // Too much is said; the default check box puts the usual margins back.
    choose(ui, 273);
    type_in_form(ui, 0, "9");
    ui.global::<SlideForm>().invoke_accept();
    assert!(ui.global::<SlideForm>().get_open());
    ui.global::<SlideForm>().invoke_toggled(4);
    ui.global::<SlideForm>().invoke_accept();
    assert!(!ui.global::<SlideForm>().get_open());
    let margins = with_slides(&app, |tab| tab.view.cell_margins().unwrap());
    assert_eq!(margins.left, Some(91_440));
    assert_eq!(margins.top, Some(45_720));
    undo(ui);
    let margins = with_slides(&app, |tab| tab.view.cell_margins().unwrap());
    assert_eq!(margins.left, Some(180_000));
}

#[test]
fn the_text_direction_and_the_table_options_are_checked_and_one_step() {
    let app = slides_app();
    let ui = &app.ui;
    let menu = ui.global::<SlideMenu>();
    with_table(&app, 3, 3);
    click_cell(&app, (1, 1));
    assert!(menu.get_can_direction() && menu.get_can_options());
    assert!(menu.get_mk_dir_0());
    let steps = depth(&app);
    choose(ui, 275);
    assert_eq!(
        with_slides(&app, |tab| tab.view.cell_text_direction()),
        Some(CellDirection::Rotate90)
    );
    assert!(menu.get_mk_dir_1() && !menu.get_mk_dir_0());
    assert_eq!(depth(&app), steps + 1);
    undo(ui);
    assert!(menu.get_mk_dir_0());
    // An option switches and its mark follows.
    let header = with_slides(&app, |tab| tab.view.table_option(TableOption::HeaderRow)).unwrap();
    assert_eq!(menu.get_mk_opt_0(), header);
    choose(ui, 278);
    assert_eq!(
        with_slides(&app, |tab| tab.view.table_option(TableOption::HeaderRow)),
        Some(!header)
    );
    assert_eq!(menu.get_mk_opt_0(), !header);
    let banded = with_slides(&app, |tab| tab.view.table_option(TableOption::BandedRows)).unwrap();
    assert_eq!(menu.get_mk_opt_2(), banded);
    choose(ui, 280);
    assert_eq!(menu.get_mk_opt_2(), !banded);
    assert_eq!(
        with_slides(&app, |tab| tab.view.table_option(TableOption::BandedRows)),
        Some(!banded)
    );
    // A table made here has one style: the submenu is hidden.
    assert_eq!(menu.get_styles().row_count(), 0);
}

#[test]
fn the_table_items_are_off_without_a_table_and_while_composing() {
    use aster_surface::text_surface::ImeEvent;
    let app = slides_app();
    let ui = &app.ui;
    let menu = ui.global::<SlideMenu>();
    assert!(!menu.get_can_borders() && !menu.get_can_margins() && !menu.get_can_options());
    let before = with_slides(&app, |tab| tab.view.presentation().clone());
    for code in [260, 271, 272, 273, 275, 278, 290] {
        choose(ui, code);
    }
    assert!(!ui.global::<SlideForm>().get_open());
    assert_eq!(
        with_slides(&app, |tab| tab.view.presentation().clone()),
        before
    );
    with_table(&app, 2, 2);
    click_cell(&app, (0, 0));
    with_slides(&app, |tab| {
        tab.view.ime(ImeEvent::Preedit {
            text: "に".into(),
            cursor: None,
        });
    });
    after_change_in(&app);
    assert!(!menu.get_can_borders() && !menu.get_can_margins() && !menu.get_can_direction());
    let before = with_slides(&app, |tab| tab.view.presentation().clone());
    for code in [260, 272, 273, 275, 278] {
        choose(ui, code);
    }
    assert!(!ui.global::<SlideForm>().get_open());
    assert_eq!(
        with_slides(&app, |tab| tab.view.presentation().clone()),
        before
    );
}

#[test]
fn a_range_of_cells_is_copied_with_its_look_and_pasted_at_another_cell() {
    let app = slides_app();
    let ui = &app.ui;
    with_table(&app, 3, 3);
    type_in_cell(&app, (0, 0), "a");
    type_in_cell(&app, (0, 1), "b");
    type_in_cell(&app, (1, 0), "c");
    type_in_cell(&app, (1, 1), "d");
    select_cells(&app, (0, 0), (1, 1));
    ui.invoke_edit_copy();
    // The text is on the system clipboard, the cells are kept.
    assert_eq!(ui.invoke_clipboard_text().as_str(), "a\tb\nc\td");
    assert!(matches!(
        app.shell.borrow().slide_clip,
        Some(slides_clip::SlideClipboard::Cells { .. })
    ));
    // Paste at the cell (1, 1): the table grows to hold the range.
    click_cell(&app, (1, 1));
    let steps = depth(&app);
    ui.invoke_edit_paste();
    assert_eq!(depth(&app), steps + 1);
    assert_eq!(cell_text(&app, (1, 1)), "a");
    assert_eq!(cell_text(&app, (1, 2)), "b");
    assert_eq!(cell_text(&app, (2, 1)), "c");
    assert_eq!(cell_text(&app, (2, 2)), "d");
    assert_eq!((table(&app).rows.len(), table(&app).columns.len()), (3, 3));
    undo(ui);
    assert_eq!(cell_text(&app, (1, 1)), "d");
    assert_eq!(depth(&app), steps);
}

#[test]
fn cut_cells_are_emptied_and_come_back_with_paste() {
    let app = slides_app();
    let ui = &app.ui;
    with_table(&app, 2, 3);
    type_in_cell(&app, (0, 0), "x");
    type_in_cell(&app, (0, 1), "y");
    select_cells(&app, (0, 0), (0, 1));
    let steps = depth(&app);
    ui.invoke_edit_cut();
    assert_eq!(depth(&app), steps + 1);
    assert_eq!(cell_text(&app, (0, 0)), "");
    assert_eq!(table(&app).columns.len(), 3);
    click_cell(&app, (1, 1));
    ui.invoke_edit_paste();
    assert_eq!(cell_text(&app, (1, 1)), "x");
    assert_eq!(cell_text(&app, (1, 2)), "y");
}

#[test]
fn tab_separated_text_goes_one_field_to_a_cell() {
    let app = slides_app();
    let ui = &app.ui;
    with_table(&app, 2, 2);
    click_cell(&app, (0, 0));
    ui.invoke_copy_to_clipboard("1\t2\n3\t4".into());
    let steps = depth(&app);
    ui.invoke_edit_paste();
    assert_eq!(depth(&app), steps + 1);
    assert_eq!(cell_text(&app, (0, 0)), "1");
    assert_eq!(cell_text(&app, (0, 1)), "2");
    assert_eq!(cell_text(&app, (1, 0)), "3");
    assert_eq!(cell_text(&app, (1, 1)), "4");
    // Text without tabs into a caret is typed as ever.
    click_cell(&app, (1, 1));
    ui.invoke_copy_to_clipboard("plain".into());
    ui.invoke_edit_paste();
    assert!(cell_text(&app, (1, 1)).contains("plain"));
    // With cells selected, several lines make a field of a line each.
    select_cells(&app, (0, 0), (1, 1));
    ui.invoke_copy_to_clipboard("p\nq".into());
    ui.invoke_edit_paste();
    assert_eq!(cell_text(&app, (0, 0)), "p");
    assert_eq!(cell_text(&app, (1, 0)), "q");
    assert!(matches!(selection(&app), Selection::Cells { .. }));
}

#[test]
fn cells_that_would_cut_a_merged_cell_are_refused_in_the_status_bar() {
    let app = slides_app();
    let ui = &app.ui;
    let s = strings(&app);
    with_table(&app, 3, 3);
    type_in_cell(&app, (0, 0), "a");
    type_in_cell(&app, (0, 1), "b");
    // Merge the two cells at the bottom right; paste a range over half.
    select_cells(&app, (1, 1), (2, 2));
    choose(ui, 406);
    select_cells(&app, (0, 0), (0, 1));
    ui.invoke_edit_copy();
    click_cell(&app, (1, 0));
    let before = with_slides(&app, |tab| tab.view.presentation().clone());
    ui.invoke_edit_paste();
    // The range (1, 0)-(1, 1) cuts the merged cell: refused, nothing changes.
    assert_eq!(
        with_slides(&app, |tab| tab.view.presentation().clone()),
        before
    );
    assert_eq!(ui.get_status_notice().as_str(), s.sx_cells_cuts);
    // The next command takes the notice away.
    ui.invoke_edit_copy();
    after_change_in(&app);
    assert_eq!(ui.get_status_notice().as_str(), "");
}

#[test]
fn a_whole_table_is_resized_by_its_handles_through_the_window() {
    let app = slides_app();
    with_table(&app, 2, 2);
    // Select the table as a shape and drag the bottom right handle.
    let (index, frame) = with_slides(&app, |tab| {
        let slide = &tab.view.presentation().slides[tab.view.current()];
        let index = slide.shapes.iter().position(|s| s.table.is_some()).unwrap();
        (index, slide.shapes[index].frame)
    });
    with_slides(&app, |tab| tab.view.select_shape(index));
    after_change_in(&app);
    let corner = with_slides(&app, |tab| {
        tab.view
            .screen_point(frame.x + frame.width, frame.y + frame.height)
    });
    let target = (corner.0 + 80.0, corner.1 + 40.0);
    {
        let mut shell = app.shell.borrow_mut();
        slides_ui::pointer_down(&app.ui, &mut shell, corner.0, corner.1, false, 1);
        slides_ui::pointer_drag(&app.ui, &mut shell, target.0, target.1);
        slides_ui::pointer_up(&app.ui, &mut shell);
    }
    let after = table_shape(&app).frame;
    assert!(after.width > frame.width, "{frame:?} {after:?}");
}
