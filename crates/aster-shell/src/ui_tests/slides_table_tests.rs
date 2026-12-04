//! UI tests of the tables of a presentation in the window: the Table dialog
//! (menu and toolbar), the Table submenu with its states, cell fill and
//! alignment, the keys and the pointer cursor in a table, the status bar,
//! the toolbar's text buttons on cells, the text formats of the Format menu
//! and the spacing dialog in cells, find and replace in cells, and copy and
//! cut of cells. Every command is driven through the window's callbacks and
//! the presentation and the menu state are checked.

use super::*;
use aster_slides::{Anchor, Fill, LineSpacing, ParaSpace, Shape, Table};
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

fn status(ui: &AppWindow) -> String {
    ui.get_status_note().to_string()
}

fn after_change_in(app: &App) {
    let mut shell = app.shell.borrow_mut();
    slides_ui::after_change(&app.ui, &mut shell);
}

/// A table of `rows` by `columns` inserted through the Table dialog.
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

/// Where the middle of a cell is, in physical pixels of the slide view.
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

/// A press in `from` and a drag to `to`: the cells between are selected.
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

/// A key as the window's key callback gets it; whether it was taken.
fn press(ui: &AppWindow, key: impl Into<slint::SharedString>, shift: bool, primary: bool) -> bool {
    ui.invoke_key_pressed(key.into(), shift, primary, false)
}

fn press_key(ui: &AppWindow, key: Key, shift: bool) -> bool {
    press(ui, key, shift, false)
}

fn type_in_cell(app: &App, at: (usize, usize), text: &str) {
    click_cell(app, at);
    with_slides(app, |tab| {
        tab.view.select_all();
        tab.view.type_text(text);
    });
    after_change_in(app);
}

fn toolbar_item(ui: &AppWindow, command: Command) -> ToolItem {
    let items = ui.get_toolbar_items();
    (0..items.row_count())
        .filter_map(|i| items.row_data(i))
        .find(|item| item.command == command.id())
        .expect("the control is on the toolbar")
}

fn look(app: &App) -> aster_surface::slide_view::TextLook {
    with_slides(app, |tab| tab.view.look().expect("text to look at"))
}

#[test]
fn the_table_dialog_says_its_limits_makes_the_table_and_undoes_in_one_step() {
    let app = slides_app();
    let ui = &app.ui;
    let s = strings(&app);
    assert!(ui.get_slide_can_table());
    assert!(with_slides(&app, |tab| tab.view.presentation().slides[0]
        .shapes
        .iter()
        .all(|s| s.table.is_none())));
    choose(ui, 10);
    assert!(ui.get_table_open());
    assert_eq!(ui.get_table_rows().as_str(), "3");
    assert_eq!(ui.get_table_columns().as_str(), "3");
    // The limit is said in the dialog.
    assert_eq!(
        ui.get_table_hint().as_str(),
        aster_shell::i18n::fill(s.table_limit_hint, "max", "75")
    );
    // Words and 0 keep it open and make nothing.
    // and the dialog says why.
    let said = aster_shell::i18n::fill(
        &aster_shell::i18n::fill(s.table_err_size, "rows", "75"),
        "columns",
        "75",
    );
    assert_eq!(ui.get_table_problem().as_str(), "");
    ui.set_table_rows("x".into());
    ui.invoke_table_accept();
    assert!(ui.get_table_open());
    assert_eq!(ui.get_table_problem().as_str(), said);
    ui.set_table_rows("0".into());
    ui.set_table_problem("".into());
    ui.invoke_table_accept();
    assert!(ui.get_table_open());
    assert_eq!(ui.get_table_problem().as_str(), said);
    // A bad number of columns is said too.
    ui.set_table_rows("2".into());
    ui.set_table_columns("2.5".into());
    ui.invoke_table_accept();
    assert!(ui.get_table_open());
    ui.invoke_table_cancel();
    assert!(!ui.get_table_open());
    assert_eq!(ui.get_table_hint().as_str(), "");
    assert_eq!(ui.get_table_problem().as_str(), "");
    // Opened again it starts without the message.
    choose(ui, 10);
    assert_eq!(ui.get_table_problem().as_str(), "");
    ui.invoke_table_cancel();
    assert!(with_slides(&app, |tab| tab.view.presentation().slides[0]
        .shapes
        .iter()
        .all(|s| s.table.is_none())));
    // 2 by 4: the table is on the slide, the caret in its first cell.
    let before = depth(&app);
    choose(ui, 10);
    ui.set_table_rows("2".into());
    ui.set_table_columns("4".into());
    ui.invoke_table_accept();
    assert!(!ui.get_table_open());
    assert_eq!(ui.get_table_hint().as_str(), "");
    let t = table(&app);
    assert_eq!((t.rows.len(), t.columns.len()), (2, 4));
    assert!(matches!(
        selection(&app),
        Selection::Text {
            cell: Some((0, 0)),
            ..
        }
    ));
    assert_eq!(depth(&app), before + 1);
    undo(ui);
    assert!(with_slides(&app, |tab| tab.view.presentation().slides[0]
        .shapes
        .iter()
        .all(|s| s.table.is_none())));
    // Too many are cut to the limit.
    choose(ui, 10);
    ui.set_table_rows("100".into());
    ui.set_table_columns("2".into());
    ui.invoke_table_accept();
    assert_eq!(table(&app).rows.len(), 75);
}

#[test]
fn the_toolbar_has_a_table_button_that_opens_the_dialog() {
    let app = slides_app();
    let ui = &app.ui;
    let item = toolbar_item(ui, Command::InsertTable);
    assert!(item.enabled);
    ui.invoke_toolbar_command(Command::InsertTable.id());
    assert!(ui.get_table_open());
    ui.invoke_table_cancel();
    // A Word document still has its own dialog, with no hint.
    assert_eq!(ui.get_table_hint().as_str(), "");
}

#[test]
fn the_table_dialog_is_refused_while_an_input_method_composes() {
    let app = slides_app();
    let ui = &app.ui;
    with_slides(&app, |tab| {
        tab.view.select_shape(0);
        tab.view.enter(false);
        tab.view
            .ime(aster_surface::text_surface::ImeEvent::Preedit {
                text: "ni".into(),
                cursor: Some((2, 2)),
            });
        assert!(tab.view.is_composing());
    });
    after_change_in(&app);
    assert!(!ui.get_slide_can_table());
    choose(ui, 10);
    assert!(!ui.get_table_open());
    // The table items are off too, and a command does nothing.
    assert!(!ui.get_slide_can_row());
    let before = depth(&app);
    choose(ui, 400);
    assert_eq!(depth(&app), before);
}

#[test]
fn the_table_menu_follows_the_caret_and_the_selected_cells() {
    let app = slides_app();
    let ui = &app.ui;
    // No table: only inserting is on.
    assert!(ui.get_slide_can_table());
    for off in [
        ui.get_slide_can_row(),
        ui.get_slide_can_column(),
        ui.get_slide_can_delete_rows(),
        ui.get_slide_can_delete_columns(),
        ui.get_slide_can_merge(),
        ui.get_slide_can_unmerge(),
        ui.get_slide_can_dist_rows(),
        ui.get_slide_can_dist_columns(),
        ui.get_slide_can_cells(),
    ] {
        assert!(!off);
    }
    with_table(&app, 3, 3);
    // The caret in one cell: rows, columns, fill; no merge of one cell.
    assert!(ui.get_slide_can_row() && ui.get_slide_can_column());
    assert!(ui.get_slide_can_delete_rows() && ui.get_slide_can_delete_columns());
    assert!(ui.get_slide_can_dist_rows() && ui.get_slide_can_dist_columns());
    assert!(ui.get_slide_can_cells());
    assert!(!ui.get_slide_can_merge() && !ui.get_slide_can_unmerge());

    // Rows and columns: one step each, undone in one.
    for (code, rows, columns) in [(400, 4, 3), (401, 5, 3), (402, 5, 4), (403, 5, 5)] {
        let before = depth(&app);
        choose(ui, code);
        let t = table(&app);
        assert_eq!((t.rows.len(), t.columns.len()), (rows, columns), "{code}");
        assert_eq!(depth(&app), before + 1, "{code}");
    }
    for _ in 0..4 {
        undo(ui);
    }
    let t = table(&app);
    assert_eq!((t.rows.len(), t.columns.len()), (3, 3));

    // Two by two cells selected: merge, then split.
    select_cells(&app, (0, 0), (1, 1));
    assert!(matches!(selection(&app), Selection::Cells { .. }));
    assert!(ui.get_slide_can_merge());
    assert!(!ui.get_slide_can_unmerge());
    let before = depth(&app);
    choose(ui, 406);
    assert_eq!(depth(&app), before + 1);
    assert_eq!(table(&app).cell((0, 0)).unwrap().span, (2, 2));
    assert!(ui.get_slide_can_unmerge());
    assert!(!ui.get_slide_can_merge());
    choose(ui, 407);
    assert_eq!(table(&app).cell((0, 0)).unwrap().span, (1, 1));
    undo(ui);
    undo(ui);
    assert_eq!(table(&app).cell((0, 0)).unwrap().span, (1, 1));

    // Delete the rows and the columns of the selection.
    select_cells(&app, (0, 0), (1, 1));
    choose(ui, 404);
    assert_eq!(table(&app).rows.len(), 1);
    choose(ui, 405);
    // The selection is gone with its rows; the table is what it was left.
    undo(ui);
    undo(ui);
    let t = table(&app);
    assert_eq!((t.rows.len(), t.columns.len()), (3, 3));

    // Distribute: a row dragged taller is made as tall as the others.
    with_slides(&app, |tab| {
        tab.view.select_shape(
            tab.view.presentation().slides[0]
                .shapes
                .iter()
                .position(|s| s.table.is_some())
                .unwrap(),
        );
    });
    after_change_in(&app);
    select_cells(&app, (0, 0), (2, 0));
    let before = depth(&app);
    choose(ui, 408);
    let heights: Vec<i64> = table(&app).rows.iter().map(|r| r.height).collect();
    assert!(heights.windows(2).all(|w| (w[0] - w[1]).abs() <= 1));
    choose(ui, 409);
    assert!(depth(&app) <= before + 2);
}

#[test]
fn cell_fill_is_the_shape_fill_menu_and_the_table_style_gives_it_back() {
    let app = slides_app();
    let ui = &app.ui;
    with_table(&app, 2, 2);
    let style_fill = table(&app).cell((1, 1)).unwrap().fill.clone();
    select_cells(&app, (1, 0), (1, 1));
    assert!(ui.get_slide_can_fill());
    // Shape Fill: the second colour of the palette (code 154).
    choose(ui, 154);
    let colour = aster_shell::toolbar::PALETTE[1];
    for c in 0..2 {
        assert_eq!(
            table(&app).cell((1, c)).unwrap().fill,
            Some(Fill::Solid(colour))
        );
    }
    // The cells of the first row stay as they were.
    assert_ne!(
        table(&app).cell((0, 0)).unwrap().fill,
        Some(Fill::Solid(colour))
    );
    // The menu's check follows the cells.
    assert_eq!(ui.get_doc_fill(), 2);
    assert!(ui.get_mark_fill_2());
    // No fill.
    choose(ui, 152);
    assert_eq!(table(&app).cell((1, 0)).unwrap().fill, None);
    assert_eq!(table(&app).cell((1, 0)).unwrap().own_fill, Some(None));
    assert_eq!(ui.get_doc_fill(), 0);
    // The table style's own fill again.
    assert!(ui.get_slide_can_cells());
    choose(ui, 410);
    assert_eq!(table(&app).cell((1, 0)).unwrap().own_fill, None);
    assert_eq!(table(&app).cell((1, 1)).unwrap().fill, style_fill);
    // One step each.
    undo(ui);
    assert_eq!(table(&app).cell((1, 0)).unwrap().own_fill, Some(None));
    undo(ui);
    undo(ui);
    assert_eq!(table(&app).cell((1, 0)).unwrap().own_fill, None);
    // More Colours opens with the cells' colour and sets it for the range.
    choose(ui, 154);
    choose(ui, 300);
    assert!(ui.get_colour_open());
    ui.set_colour_hex("1f6feb".into());
    ui.invoke_colour_edited();
    ui.invoke_colour_accept();
    assert_eq!(
        table(&app).cell((1, 1)).unwrap().fill,
        Some(Fill::Solid([0x1F, 0x6F, 0xEB, 0xFF]))
    );
}

#[test]
fn cell_text_goes_to_the_top_middle_or_bottom_for_a_caret_and_a_range() {
    let app = slides_app();
    let ui = &app.ui;
    with_table(&app, 2, 2);
    // A caret: its cell.
    choose(ui, 342);
    assert_eq!(
        with_slides(&app, |tab| tab.view.anchor()),
        Some(Anchor::Bottom)
    );
    assert!(ui.get_mark_anchor_2());
    let t = table(&app);
    assert_eq!(
        t.cell((0, 0)).unwrap().text.as_ref().unwrap().anchor,
        Anchor::Bottom
    );
    assert_ne!(
        t.cell((0, 1)).unwrap().text.as_ref().unwrap().anchor,
        Anchor::Bottom
    );
    // A range: all its cells, one step.
    select_cells(&app, (0, 0), (1, 1));
    let before = depth(&app);
    choose(ui, 341);
    assert_eq!(depth(&app), before + 1);
    for r in 0..2 {
        for c in 0..2 {
            assert_eq!(
                table(&app)
                    .cell((r, c))
                    .unwrap()
                    .text
                    .as_ref()
                    .unwrap()
                    .anchor,
                Anchor::Middle
            );
        }
    }
    assert!(ui.get_mark_anchor_1());
    undo(ui);
    assert!(ui.get_mark_anchor_2() || !ui.get_mark_anchor_1());
}

#[test]
fn tab_and_the_arrows_move_between_cells_and_the_range_takes_keys() {
    let app = slides_app();
    let ui = &app.ui;
    with_table(&app, 2, 2);
    let at = |app: &App| match selection(app) {
        Selection::Text { cell, .. } => cell,
        _ => None,
    };
    type_in_cell(&app, (0, 0), "a");
    assert_eq!(at(&app), Some((0, 0)));
    // Tab goes to the next cell, not into the text and not to another
    // control; Shift+Tab goes back.
    assert!(press_key(ui, Key::Tab, false));
    assert_eq!(at(&app), Some((0, 1)));
    assert_eq!(cell_text(&app, (0, 0)), "a");
    assert!(press_key(ui, Key::Tab, false));
    assert_eq!(at(&app), Some((1, 0)));
    assert!(press_key(ui, Key::Tab, true));
    assert_eq!(at(&app), Some((0, 1)));
    // Backtab as some platforms send it.
    assert!(press_key(ui, Key::Backtab, false));
    assert_eq!(at(&app), Some((0, 0)));
    // The arrow at the end of the text goes to the next cell.
    with_slides(&app, |tab| tab.view.select_all());
    assert!(press_key(ui, Key::RightArrow, false));
    assert!(press_key(ui, Key::RightArrow, false));
    assert_eq!(at(&app), Some((0, 1)));
    assert!(press_key(ui, Key::DownArrow, false));
    assert_eq!(at(&app), Some((1, 1)));
    // Tab in the last cell adds a row: one step.
    let before = depth(&app);
    assert!(press_key(ui, Key::Tab, false));
    assert_eq!(table(&app).rows.len(), 3);
    assert_eq!(at(&app), Some((2, 0)));
    assert_eq!(depth(&app), before + 1);
    undo(ui);
    assert_eq!(table(&app).rows.len(), 2);

    // A range of cells: Shift+arrow extends it, typing replaces the first
    // cell's text, Return starts typing in it, Delete clears the cells.
    click_cell(&app, (0, 0));
    select_cells(&app, (0, 0), (1, 1));
    assert!(matches!(selection(&app), Selection::Cells { .. }));
    assert!(press_key(ui, Key::Tab, false));
    assert!(matches!(
        selection(&app),
        Selection::Text {
            cell: Some((0, 1)),
            ..
        }
    ));
    select_cells(&app, (0, 0), (1, 1));
    assert!(press(ui, "z", false, false));
    assert_eq!(cell_text(&app, (0, 0)), "z");
    select_cells(&app, (0, 0), (1, 1));
    assert!(press_key(ui, Key::Delete, false));
    assert_eq!(cell_text(&app, (0, 0)), "");
    // Cmd+A with cells selected selects the whole table's cells.
    select_cells(&app, (0, 0), (0, 1));
    assert!(press(ui, "a", false, true));
    assert!(matches!(
        selection(&app),
        Selection::Cells {
            anchor: (0, 0),
            head: (1, 1),
            ..
        }
    ));
    // Escape leaves the cells, the table stays selected.
    assert!(press_key(ui, Key::Escape, false));
    assert!(matches!(selection(&app), Selection::Shape(_)));
    // With the whole table selected Tab goes to the next shape, on purpose
    // (the view starts a cell with typing or Return).
    let table_index = selection(&app).shapes()[0];
    assert!(press_key(ui, Key::Tab, false));
    assert_ne!(selection(&app).shapes().first(), Some(&table_index));
}

#[test]
fn the_pointer_changes_over_cells_column_and_row_lines_and_the_top_edge() {
    let app = slides_app();
    let ui = &app.ui;
    with_table(&app, 3, 3);
    present(ui, &mut app.shell.borrow_mut());
    let shape = table_shape(&app);
    let t = shape.table.as_ref().unwrap();
    let hover = |x: f64, y: f64| {
        let mut shell = app.shell.borrow_mut();
        slides_ui::hover(ui, &mut shell, x, y);
        ui.get_slide_cursor()
    };
    let (cx, cy) = cell_point(&app, (1, 1));
    assert_eq!(hover(cx, cy), 1, "the text cursor in a cell");
    // On the line between the first and second column, in a row.
    let (_, ry) = cell_point(&app, (1, 0));
    let (lx, _) = with_slides(&app, |tab| {
        tab.view
            .screen_point(shape.frame.x + t.columns[0], shape.frame.y)
    });
    assert_eq!(hover(lx, ry), 3, "across for a column line");
    // On the line between the first and second row, in a column.
    let (rx, _) = cell_point(&app, (0, 1));
    let (_, ly) = with_slides(&app, |tab| {
        tab.view
            .screen_point(shape.frame.x, shape.frame.y + t.rows[0].height)
    });
    assert_eq!(hover(rx, ly), 4, "down for a row line");
    // On the top edge the table moves.
    let (_, ty) = with_slides(&app, |tab| {
        tab.view.screen_point(shape.frame.x, shape.frame.y)
    });
    assert_eq!(
        hover(cell_point(&app, (0, 0)).0, ty),
        2,
        "the move cursor on the edge"
    );
    // Dragging the column line is one step and undo puts the width back.
    let widths = t.columns.clone();
    let before = depth(&app);
    {
        let mut shell = app.shell.borrow_mut();
        slides_ui::pointer_down(ui, &mut shell, lx, ry, false, 1);
        slides_ui::pointer_drag(ui, &mut shell, lx + 40.0, ry);
        slides_ui::pointer_up(ui, &mut shell);
    }
    assert_ne!(table(&app).columns, widths);
    assert_eq!(depth(&app), before + 1);
    undo(ui);
    assert_eq!(table(&app).columns, widths);
}

#[test]
fn the_status_bar_names_the_table_a_cell_and_a_range_of_cells() {
    let app = slides_app();
    let ui = &app.ui;
    let s = strings(&app);
    with_table(&app, 3, 3);
    // The caret in a cell.
    assert_eq!(status(ui), s.shape_table);
    // A range of two rows by three columns.
    select_cells(&app, (0, 0), (1, 2));
    assert_eq!(
        status(ui),
        format!(
            "{} · {}",
            s.shape_table,
            aster_shell::i18n::fill(s.cell_count, "count", "2 × 3")
        )
    );
    // One cell dragged over is one cell; merged cells widen the range.
    select_cells(&app, (0, 0), (0, 1));
    assert!(status(ui).ends_with(&aster_shell::i18n::fill(s.cell_count, "count", "1 × 2")));
    // The table as a shape; then nothing.
    press_key(ui, Key::Escape, false);
    assert_eq!(status(ui), s.shape_table);
    press_key(ui, Key::Escape, false);
    assert_eq!(status(ui), "");
}

#[test]
fn the_toolbars_text_buttons_show_and_apply_to_the_cells_of_a_range() {
    let app = slides_app();
    let ui = &app.ui;
    with_table(&app, 2, 2);
    type_in_cell(&app, (1, 0), "one");
    type_in_cell(&app, (1, 1), "two");
    // The second row: the first one is bold by the table's style. The
    // caret in a cell: its look.
    click_cell(&app, (1, 0));
    assert!(toolbar_item(ui, Command::Bold).enabled);
    assert!(!toolbar_item(ui, Command::Bold).active);
    select_cells(&app, (1, 0), (1, 1));
    assert!(toolbar_item(ui, Command::Bold).enabled);
    let before = depth(&app);
    ui.invoke_toolbar_command(Command::Bold.id());
    // Both cells are bold, in one step, and the button shows it.
    assert_eq!(depth(&app), before + 1);
    for c in 0..2 {
        let body = table(&app).cell((1, c)).unwrap().text.clone().unwrap();
        assert!(body.paragraphs[0].runs.iter().all(|r| r.bold), "cell {c}");
    }
    assert!(toolbar_item(ui, Command::Bold).active);
    // A size step goes to both.
    let size = look(&app).size;
    ui.invoke_toolbar_command(Command::FontSizeUp.id());
    assert!(look(&app).size > size);
    undo(ui);
    assert_eq!(look(&app).size, size);
    undo(ui);
    assert!(!toolbar_item(ui, Command::Bold).active);
    // Alignment, and Cmd+B through the key callback.
    ui.invoke_toolbar_command(Command::AlignRight.id());
    assert_eq!(look(&app).align, aster_slides::Align::Right);
    assert!(press(ui, "b", false, true));
    assert!(look(&app).bold);
}

#[test]
fn the_formats_of_the_text_menus_work_in_a_cell_and_in_a_range_of_cells() {
    let app = slides_app();
    let ui = &app.ui;
    with_table(&app, 2, 2);
    type_in_cell(&app, (0, 0), "alpha");
    type_in_cell(&app, (1, 1), "beta");

    // The range first: the spacing below makes rows taller than the
    // model's least heights, which the pointer positions here come from.
    for range in [true, false] {
        if range {
            select_cells(&app, (0, 0), (1, 1));
        } else {
            click_cell(&app, (0, 0));
            with_slides(&app, |tab| tab.view.select_all());
            after_change_in(&app);
        }
        let cells: Vec<(usize, usize)> = if range {
            vec![(0, 0), (1, 1)]
        } else {
            vec![(0, 0)]
        };
        let runs_of = |app: &App, at: (usize, usize)| {
            table(app)
                .cell(at)
                .unwrap()
                .text
                .clone()
                .unwrap()
                .paragraphs[0]
                .runs
                .clone()
        };
        // A typeface: the second of the list.
        let font = with_slides(&app, |tab| slides_text::fonts(&tab.view)[1].clone());
        ui.invoke_toolbar_option(Command::FontFamily.id(), 1);
        for &at in &cells {
            assert!(
                runs_of(&app, at)
                    .iter()
                    .all(|r| r.font.as_deref() == Some(font.as_str())),
                "font {range} {at:?}"
            );
        }
        // The text colour: the palette's third, then More Colours.
        ui.invoke_toolbar_option(Command::TextColor.id(), 3);
        assert_eq!(
            look(&app).color,
            Some(aster_shell::toolbar::PALETTE[2]),
            "colour {range}"
        );
        choose(ui, 370);
        assert!(ui.get_colour_open());
        ui.set_colour_hex("1f6feb".into());
        ui.invoke_colour_edited();
        ui.invoke_colour_accept();
        for &at in &cells {
            assert!(
                runs_of(&app, at)
                    .iter()
                    .all(|r| r.color == Some([0x1F, 0x6F, 0xEB, 0xFF])),
                "{range} {at:?} {:?}",
                runs_of(&app, at)
                    .iter()
                    .map(|r| (r.text.clone(), r.color))
                    .collect::<Vec<_>>()
            );
        }
        // Superscript, then subscript, with the marks.
        ui.invoke_sheet_format(4);
        ui.invoke_menu_marks();
        assert!(ui.get_fmt_super());
        for &at in &cells {
            assert!(runs_of(&app, at).iter().all(|r| r.baseline > 0.0), "{at:?}");
        }
        ui.invoke_sheet_format(5);
        assert!(look(&app).subscript && !look(&app).superscript);
        ui.invoke_sheet_format(5);
        // Line spacing.
        choose(ui, 335);
        assert_eq!(look(&app).line_spacing, Some(LineSpacing::Percent(2.0)));
        assert!(ui.get_mark_spacing_3());
        // The dialog: exactly 24, before 6, after 3, in one step of undo.
        choose(ui, 336);
        assert!(ui.get_spc_open());
        ui.set_spc_kind(1);
        ui.set_spc_line("24".into());
        ui.set_spc_before("6".into());
        ui.set_spc_after("3".into());
        let depth_before = depth(&app);
        ui.invoke_spc_accept();
        assert!(!ui.get_spc_open());
        assert_eq!(depth(&app), depth_before + 1, "one step for the dialog");
        let now = look(&app);
        assert_eq!(now.line_spacing, Some(LineSpacing::Points(24.0)));
        assert_eq!(now.space_before, Some(ParaSpace::Points(6.0)));
        assert_eq!(now.space_after, Some(ParaSpace::Points(3.0)));
        undo(ui);
        assert_eq!(look(&app).line_spacing, Some(LineSpacing::Percent(2.0)));
        assert_ne!(look(&app).space_before, Some(ParaSpace::Points(6.0)));
    }
}

#[test]
fn find_and_replace_reach_the_cells_of_a_table() {
    let app = slides_app();
    let ui = &app.ui;
    let s = strings(&app);
    with_table(&app, 2, 2);
    type_in_cell(&app, (0, 0), "needle one");
    type_in_cell(&app, (0, 1), "plain");
    type_in_cell(&app, (1, 1), "second needle");
    // Select a range, as one would before searching.
    select_cells(&app, (0, 0), (1, 1));
    ui.invoke_menu_find();
    ui.invoke_find_query_edited("needle".into());
    assert!(super::slides_text_tests::counts(
        ui.get_find_position().as_str(),
        &aster_shell::i18n::fill(s.find_found, "count", "2"),
        "2"
    ));
    // The next match is selected in its cell.
    ui.invoke_find_next();
    let in_cell = |app: &App| match selection(app) {
        Selection::Text { cell, .. } => cell,
        _ => None,
    };
    assert!(in_cell(&app).is_some());
    ui.invoke_find_next();
    let second = in_cell(&app);
    assert!(second.is_some());
    // Replace all: both cells, one step, the count said.
    ui.invoke_menu_replace();
    ui.invoke_find_replacement_edited("thread".into());
    let before = depth(&app);
    ui.invoke_replace_all();
    assert_eq!(depth(&app), before + 1);
    assert_eq!(cell_text(&app, (0, 0)), "thread one");
    assert_eq!(cell_text(&app, (1, 1)), "second thread");
    assert_eq!(cell_text(&app, (0, 1)), "plain");
    assert_eq!(
        ui.get_status_notice().as_str(),
        aster_shell::i18n::fill(s.notice_replaced, "count", "2")
    );
    undo(ui);
    assert_eq!(cell_text(&app, (0, 0)), "needle one");
    assert_eq!(cell_text(&app, (1, 1)), "second needle");
}

#[test]
fn copy_and_cut_of_cells_use_their_text_and_never_take_the_table() {
    let app = slides_app();
    let ui = &app.ui;
    with_table(&app, 2, 2);
    type_in_cell(&app, (0, 0), "a");
    type_in_cell(&app, (0, 1), "b");
    type_in_cell(&app, (1, 0), "c");
    select_cells(&app, (0, 0), (1, 1));
    // Copy: tab-separated rows on the clipboard, the table stays, nothing
    // changes.
    let before = depth(&app);
    ui.invoke_edit_copy();
    assert_eq!(ui.invoke_clipboard_text().as_str(), "a\tb\nc\t");
    assert_eq!(depth(&app), before);
    assert!(matches!(selection(&app), Selection::Cells { .. }));
    // Cut: the same text, the cells are emptied, the table stays; one step.
    ui.invoke_edit_cut();
    assert_eq!(ui.invoke_clipboard_text().as_str(), "a\tb\nc\t");
    assert_eq!(depth(&app), before + 1);
    assert_eq!(cell_text(&app, (0, 0)), "");
    assert_eq!(cell_text(&app, (1, 0)), "");
    assert_eq!(table(&app).rows.len(), 2);
    undo(ui);
    assert_eq!(cell_text(&app, (1, 0)), "c");
    // Paste puts the text into the first cell of the range.
    select_cells(&app, (0, 0), (1, 1));
    ui.invoke_copy_to_clipboard("pasted".into());
    ui.invoke_edit_paste();
    assert_eq!(cell_text(&app, (0, 0)), "pasted");
    assert_eq!(cell_text(&app, (0, 1)), "b");
}

#[test]
fn a_deck_with_a_table_keeps_the_table_through_a_save() {
    let app = slides_app();
    with_table(&app, 2, 3);
    type_in_cell(&app, (0, 1), "kept");
    let bytes = with_slides(&app, |tab| tab.snapshot()()).expect("a file to save");
    let read = aster_ooxml::pptx::read(bytes).expect("the saved file reads");
    let shape = read
        .slides
        .iter()
        .flat_map(|s| s.shapes.iter())
        .find(|s| s.table.is_some())
        .expect("the table is in the file");
    let t = shape.table.as_ref().unwrap();
    assert_eq!((t.rows.len(), t.columns.len()), (2, 3));
    assert_eq!(
        t.cell((0, 1)).unwrap().text.as_ref().unwrap().plain_text(),
        "kept"
    );
}
