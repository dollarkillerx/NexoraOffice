//! UI tests of the shape side of a presentation in the window: the shapes
//! that can be inserted, Shape Fill and Outline with their check marks and the
//! More Colours dialog, the arrowheads, the Arrange items, several shapes
//! selected, copy and paste of shapes, the Layout submenu and Hide Slide, and
//! what the status bar says. Every command is driven through the window's
//! callbacks and the presentation and the menu state are checked.

use super::*;
use aster_slides::{ArrowKind, Dash, Fill, Geometry, Shape};
use aster_surface::slide_view::Selection;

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

/// The shapes of the current slide.
fn shapes(app: &App) -> Vec<Shape> {
    with_slides(app, |tab| {
        tab.view.presentation().slides[tab.view.current()]
            .shapes
            .clone()
    })
}

fn selection(app: &App) -> Selection {
    with_slides(app, |tab| tab.view.selection().clone())
}

/// The shape selected last (the one an insert or duplicate selects).
fn selected_shape(app: &App) -> Shape {
    let index = with_slides(app, |tab| tab.view.selection().shapes()[0]);
    shapes(app)[index].clone()
}

/// A presentation with a rectangle in it, selected.
fn with_rect(app: &App) {
    choose(&app.ui, 145);
}

fn status(ui: &AppWindow) -> String {
    ui.get_status_note().to_string()
}

fn undo(ui: &AppWindow) {
    ui.invoke_edit_undo();
}

/// A key with the command key held down around a click, as the pointer
/// callbacks see it.
fn click_with_command(app: &App, at: (f32, f32)) {
    let ui = &app.ui;
    let control = slint::SharedString::from(Key::Control);
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: control.clone(),
    });
    click_at(ui, at);
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text: control });
}

#[test]
fn each_of_the_seven_shapes_is_inserted_selected_named_and_undone() {
    let app = slides_app();
    let ui = &app.ui;
    let strings = strings(&app);
    assert!(ui.get_doc_can_shape());
    let before = shapes(&app).len();
    for index in 0..7 {
        choose(ui, 145 + index);
        let now = shapes(&app);
        assert_eq!(now.len(), before + 1, "{index}");
        let shape = selected_shape(&app);
        let geometry = match index {
            0 => Geometry::Rect,
            1 => Geometry::RoundRect,
            2 => Geometry::Ellipse,
            3 => Geometry::Other("triangle".to_owned()),
            4 => Geometry::Other("rightArrow".to_owned()),
            _ => Geometry::Line,
        };
        assert_eq!(shape.geometry, geometry, "{index}");
        // Only the arrow has an arrowhead.
        assert_eq!(
            shape.line.is_some_and(|l| l.tail.is_some()),
            index == 6,
            "{index}"
        );
        let name = if index >= 5 {
            strings.shape_line
        } else {
            strings.menu_shape
        };
        assert_eq!(status(ui), name, "{index}");
        assert!(ui.get_slide_shape());
        undo(ui);
        assert_eq!(shapes(&app).len(), before, "{index}");
    }
}

#[test]
fn the_toolbar_list_offers_seven_shapes_and_inserts_them() {
    let app = slides_app();
    let ui = &app.ui;
    let items = ui.get_toolbar_items();
    let shapes_item = (0..items.row_count())
        .filter_map(|i| items.row_data(i))
        .find(|item| item.command == Command::InsertShape.id())
        .expect("the Shapes list is on the toolbar");
    assert_eq!(shapes_item.options.row_count(), 7);
    let before = shapes(&app).len();
    for index in 0..7 {
        ui.invoke_toolbar_option(Command::InsertShape.id(), index);
    }
    let now = shapes(&app);
    assert_eq!(now.len(), before + 7);
    assert_eq!(now[before + 3].geometry, Geometry::Other("triangle".into()));
    assert_eq!(
        now[before + 4].geometry,
        Geometry::Other("rightArrow".into())
    );
    assert!(now[before + 6].line.unwrap().tail.is_some());
}

#[test]
fn shape_fill_sets_a_colour_or_none_checks_it_and_is_one_step_of_undo() {
    let app = slides_app();
    let ui = &app.ui;
    // No shape that takes a fill is selected: the menu is off.
    assert!(!ui.get_slide_can_fill());
    with_rect(&app);
    assert!(ui.get_slide_can_fill() && ui.get_slide_can_line());
    assert!(ui.get_doc_shape_style());
    // The accent colour of the new shape is not in the palette: no mark.
    assert_eq!(ui.get_doc_fill(), -1);
    // The third colour of the palette (item 155).
    choose(ui, 155);
    assert_eq!(
        selected_shape(&app).fill,
        Some(Fill::Solid(aster_shell::toolbar::PALETTE[2]))
    );
    assert_eq!(ui.get_doc_fill(), 3);
    assert!(ui.get_mark_fill_3());
    assert!(!ui.get_mark_fill_1());
    // No fill.
    choose(ui, 152);
    assert_eq!(selected_shape(&app).fill, None);
    assert_eq!(ui.get_doc_fill(), 0);
    assert!(ui.get_mark_fill_0());
    // One step each.
    undo(ui);
    assert_eq!(ui.get_doc_fill(), 3);
    undo(ui);
    assert_eq!(ui.get_doc_fill(), -1);
}

#[test]
fn shapes_with_different_fills_check_nothing_and_take_one_new_fill_together() {
    let app = slides_app();
    let ui = &app.ui;
    with_rect(&app);
    choose(ui, 153);
    choose(ui, 146);
    choose(ui, 160);
    // Both selected: one is white, one another colour.
    with_slides(&app, |tab| {
        let n = tab.view.presentation().slides[0].shapes.len();
        tab.view.select_shapes(&[n - 2, n - 1]);
    });
    after_change_in(&app);
    assert_eq!(ui.get_doc_fill(), -1);
    assert!((1..=16).all(|i| i == 0 || !mark_fill(ui, i)));
    choose(ui, 161);
    let now = shapes(&app);
    let n = now.len();
    assert_eq!(now[n - 1].fill, now[n - 2].fill);
    assert_eq!(ui.get_doc_fill(), 9);
    // One step undoes both.
    undo(ui);
    assert_eq!(ui.get_doc_fill(), -1);
}

fn mark_fill(ui: &AppWindow, i: i32) -> bool {
    match i {
        0 => ui.get_mark_fill_0(),
        1 => ui.get_mark_fill_1(),
        2 => ui.get_mark_fill_2(),
        3 => ui.get_mark_fill_3(),
        4 => ui.get_mark_fill_4(),
        5 => ui.get_mark_fill_5(),
        6 => ui.get_mark_fill_6(),
        7 => ui.get_mark_fill_7(),
        8 => ui.get_mark_fill_8(),
        9 => ui.get_mark_fill_9(),
        10 => ui.get_mark_fill_10(),
        11 => ui.get_mark_fill_11(),
        12 => ui.get_mark_fill_12(),
        13 => ui.get_mark_fill_13(),
        14 => ui.get_mark_fill_14(),
        15 => ui.get_mark_fill_15(),
        _ => ui.get_mark_fill_16(),
    }
}

/// What a click does to the chrome: the shell's refresh after a change.
fn after_change_in(app: &App) {
    let mut shell = app.shell.borrow_mut();
    slides_ui::after_change(&app.ui, &mut shell);
}

#[test]
fn shape_outline_sets_colour_width_and_dash_and_checks_them() {
    let app = slides_app();
    let ui = &app.ui;
    with_rect(&app);
    // A colour of the palette (item 170 + 9), a width (186 + 6: 3 pt), a dash
    // (195 + 2: dashed).
    choose(ui, 179);
    choose(ui, 192);
    choose(ui, 197);
    let line = selected_shape(&app).line.unwrap();
    assert_eq!(line.color, aster_shell::toolbar::PALETTE[9]);
    assert_eq!(line.width, 38_100);
    assert_eq!(line.dash, Dash::Dash);
    assert_eq!(
        (ui.get_doc_lcolor(), ui.get_doc_lwidth(), ui.get_doc_ldash()),
        (10, 6, 2)
    );
    assert!(ui.get_mark_lcolor_10() && ui.get_mark_lwidth_6() && ui.get_mark_ldash_2());
    // No outline: only "none" is checked, and a width then starts a new one.
    choose(ui, 169);
    assert_eq!(selected_shape(&app).line, None);
    assert!(ui.get_mark_lcolor_0());
    assert!(!ui.get_mark_lwidth_6());
    choose(ui, 188);
    let line = selected_shape(&app).line.unwrap();
    assert_eq!(line.width, 9_525);
    assert_eq!(line.color, [0, 0, 0, 0xFF]);
    assert!(ui.get_mark_lwidth_2());
}

#[test]
fn the_colour_dialog_takes_a_hex_value_and_says_what_is_wrong_without_closing() {
    let app = slides_app();
    let ui = &app.ui;
    let strings = strings(&app);
    with_rect(&app);
    choose(ui, 155);
    // Opened with the colour in effect.
    choose(ui, 300);
    assert!(ui.get_colour_open());
    assert_eq!(ui.get_colour_hex().as_str(), "D9D9D9");
    assert_eq!(ui.get_colour_swatches().row_count(), 16);
    // A value that is no colour: the reason, the dialog stays, nothing changes.
    ui.set_colour_hex("12345".into());
    ui.invoke_colour_edited();
    ui.invoke_colour_accept();
    assert!(ui.get_colour_open());
    assert_eq!(ui.get_colour_problem().as_str(), strings.colour_err_hex);
    assert_eq!(
        selected_shape(&app).fill,
        Some(Fill::Solid(aster_shell::toolbar::PALETTE[2]))
    );
    // Typing again takes the complaint away; the value is read with or
    // without a hash.
    ui.set_colour_hex("#1f6feb".into());
    ui.invoke_colour_edited();
    assert_eq!(ui.get_colour_problem().as_str(), "");
    ui.invoke_colour_accept();
    assert!(!ui.get_colour_open());
    assert_eq!(
        selected_shape(&app).fill,
        Some(Fill::Solid([0x1F, 0x6F, 0xEB, 0xFF]))
    );
    // Not in the palette: nothing checked.
    assert_eq!(ui.get_doc_fill(), -1);
    undo(ui);
    assert_eq!(ui.get_doc_fill(), 3);
    // A quick pick fills the field; Cancel closes without a change.
    choose(ui, 300);
    ui.invoke_colour_picked(9);
    assert_eq!(ui.get_colour_hex().as_str(), "FF0000");
    ui.invoke_colour_cancel();
    assert!(!ui.get_colour_open());
    assert_eq!(ui.get_doc_fill(), 3);
    // Escape cancels too.
    choose(ui, 300);
    assert!(ui.get_colour_open());
    key(ui, Key::Escape);
    assert!(!ui.get_colour_open());
    // The outline colour keeps width and dash.
    choose(ui, 192);
    choose(ui, 197);
    choose(ui, 301);
    assert!(ui.get_colour_open());
    ui.set_colour_hex("00FF00".into());
    ui.invoke_colour_accept();
    let line = selected_shape(&app).line.unwrap();
    assert_eq!(line.color, [0, 0xFF, 0, 0xFF]);
    assert_eq!(line.width, 38_100);
    assert_eq!(line.dash, Dash::Dash);
}

#[test]
fn arrowheads_of_a_line_are_set_and_checked_for_each_end() {
    let app = slides_app();
    let ui = &app.ui;
    // A rectangle has no ends.
    with_rect(&app);
    assert!(!ui.get_slide_can_ends());
    // A plain line: no heads, and the menu is open.
    choose(ui, 150);
    assert!(ui.get_slide_can_ends());
    assert!(ui.get_mark_head_0() && ui.get_mark_tail_0());
    // Triangle at the start, stealth at the end.
    choose(ui, 312);
    choose(ui, 323);
    let line = selected_shape(&app).line.unwrap();
    assert_eq!(line.head.unwrap().kind, ArrowKind::Triangle);
    assert_eq!(line.tail.unwrap().kind, ArrowKind::Stealth);
    assert!(ui.get_mark_head_2() && !ui.get_mark_head_0());
    assert!(ui.get_mark_tail_3() && !ui.get_mark_tail_0());
    // The other end stays when one is changed; none takes it off.
    choose(ui, 315);
    let line = selected_shape(&app).line.unwrap();
    assert_eq!(line.head.unwrap().kind, ArrowKind::Diamond);
    assert_eq!(line.tail.unwrap().kind, ArrowKind::Stealth);
    choose(ui, 320);
    assert_eq!(selected_shape(&app).line.unwrap().tail, None);
    assert!(ui.get_mark_tail_0() && ui.get_mark_head_5());
    undo(ui);
    assert!(ui.get_mark_tail_3());
}

#[test]
fn arrange_rotates_flips_aligns_and_distributes() {
    let app = slides_app();
    let ui = &app.ui;
    // Nothing selected: the items are off.
    assert!(!ui.get_slide_can_rotate());
    assert!(!ui.get_slide_can_align());
    assert!(!ui.get_slide_can_distribute());
    with_rect(&app);
    assert!(ui.get_slide_can_rotate() && ui.get_slide_can_align());
    slide_item(ui, 10);
    assert_eq!(selected_shape(&app).rotation, 90.0);
    slide_item(ui, 11);
    slide_item(ui, 11);
    assert_eq!(selected_shape(&app).rotation, 270.0);
    undo(ui);
    undo(ui);
    undo(ui);
    assert_eq!(shapes(&app).last().unwrap().rotation, 0.0);
    // Flips.
    let at = shapes(&app).len() - 1;
    with_slides(&app, |tab| tab.view.select_shape(at));
    slide_item(ui, 12);
    assert!(shapes(&app)[at].flip_h && !shapes(&app)[at].flip_v);
    slide_item(ui, 13);
    assert!(shapes(&app)[at].flip_v);
    // Align to the slide, one shape: left, then top.
    slide_item(ui, 14);
    assert_eq!(shapes(&app)[at].frame.x, 0);
    slide_item(ui, 17);
    assert_eq!(shapes(&app)[at].frame.y, 0);
    // Three shapes: distribute keeps the outer two.
    choose(ui, 146);
    choose(ui, 147);
    with_slides(&app, |tab| {
        let n = tab.view.presentation().slides[0].shapes.len();
        tab.view.select_shapes(&[n - 3, n - 2, n - 1]);
        tab.view.nudge(0, 0);
    });
    after_change_in(&app);
    assert!(ui.get_slide_can_distribute());
    slide_item(ui, 15);
    let now = shapes(&app);
    let n = now.len();
    let centre = |s: &Shape| s.frame.x * 2 + s.frame.width;
    assert_eq!(centre(&now[n - 1]), centre(&now[n - 2]));
    assert_eq!(centre(&now[n - 2]), centre(&now[n - 3]));
    // With the same width, equal gaps need distinct places first.
    with_slides(&app, |tab| {
        tab.view.nudge(-914_400, 0);
    });
    slide_item(ui, 20);
    slide_item(ui, 21);
    slide_item(ui, 16);
    slide_item(ui, 18);
    slide_item(ui, 19);
}

#[test]
fn a_command_while_an_input_method_composes_is_refused() {
    use aster_surface::text_surface::ImeEvent;
    let app = slides_app();
    let ui = &app.ui;
    with_rect(&app);
    // Into the shape's text, with an unfinished composition.
    with_slides(&app, |tab| {
        tab.view.enter(false);
        tab.view.ime(ImeEvent::Preedit {
            text: "に".into(),
            cursor: None,
        });
    });
    assert!(with_slides(&app, |tab| tab.view.is_composing()));
    after_change_in(&app);
    assert!(!ui.get_slide_can_fill() && !ui.get_slide_can_rotate());
    let before = shapes(&app);
    choose(ui, 153);
    slide_item(ui, 10);
    slide_item(ui, 14);
    choose(ui, 300);
    assert!(!ui.get_colour_open());
    assert_eq!(shapes(&app), before);
}

#[test]
fn the_pointer_over_the_rotation_handle_has_its_own_cursor() {
    let app = slides_app();
    let ui = &app.ui;
    with_rect(&app);
    present(ui, &mut app.shell.borrow_mut());
    let frame = selected_shape(&app).frame;
    // The handle is above the middle of the top edge.
    let (hx, hy) = with_slides(&app, |tab| {
        let (x, y) = tab.view.screen_point(frame.x + frame.width / 2, frame.y);
        (x, y - 24.0 * f64::from(tab.view.size().2))
    });
    {
        let mut shell = app.shell.borrow_mut();
        slides_ui::hover(ui, &mut shell, hx, hy);
    }
    assert_eq!(ui.get_slide_cursor(), 7);
    let (mx, my) = with_slides(&app, |tab| {
        tab.view
            .screen_point(frame.x + frame.width / 2, frame.y + frame.height / 2)
    });
    {
        let mut shell = app.shell.borrow_mut();
        slides_ui::hover(ui, &mut shell, mx, my);
    }
    assert_eq!(ui.get_slide_cursor(), 2);
}

/// Two rectangles on the slide, the first one at the top left (made by
/// moving it) and the second where a duplicate lands; none selected.
fn two_shapes(app: &App) -> (Shape, Shape) {
    with_rect(app);
    with_slides(app, |tab| {
        tab.view.nudge(-1_000_000, -800_000);
    });
    slide_item(&app.ui, 3);
    with_slides(app, |tab| tab.view.escape());
    let all = shapes(app);
    let n = all.len();
    (all[n - 2].clone(), all[n - 1].clone())
}

#[test]
fn cmd_click_adds_a_shape_to_the_selection_and_takes_it_out_again() {
    let app = slides_app();
    let ui = &app.ui;
    let (first, second) = two_shapes(&app);
    let n = shapes(&app).len();
    let at = |s: &Shape, dx: i64, dy: i64| on_slide(&app, s.frame.x + dx, s.frame.y + dy);
    click_at(ui, at(&first, 20_000, 20_000));
    assert_eq!(selection(&app), Selection::Shape(n - 2));
    click_with_command(
        &app,
        at(
            &second,
            second.frame.width - 20_000,
            second.frame.height - 20_000,
        ),
    );
    assert_eq!(selection(&app), Selection::Shapes(vec![n - 2, n - 1]));
    assert!(ui.get_slide_shape());
    assert_eq!(
        status(ui),
        aster_shell::i18n::fill(strings(&app).slide_shapes_selected, "count", "2")
    );
    // The same shape again takes it out.
    click_with_command(
        &app,
        at(
            &second,
            second.frame.width - 20_000,
            second.frame.height - 20_000,
        ),
    );
    assert_eq!(selection(&app), Selection::Shape(n - 2));
    assert_eq!(status(ui), strings(&app).menu_shape);
    // Several are moved, aligned and deleted together; Escape leaves them.
    click_with_command(
        &app,
        at(
            &second,
            second.frame.width - 20_000,
            second.frame.height - 20_000,
        ),
    );
    ui.invoke_focus_document();
    type_text(ui, &char::from(Key::RightArrow).to_string());
    let moved = shapes(&app);
    assert_eq!(moved[n - 2].frame.x, first.frame.x + 76_200);
    assert_eq!(moved[n - 1].frame.x, second.frame.x + 76_200);
    slide_item(ui, 17);
    assert_eq!(shapes(&app)[n - 2].frame.y, shapes(&app)[n - 1].frame.y);
    type_text(ui, &char::from(Key::Escape).to_string());
    assert_eq!(selection(&app), Selection::None);
    assert_eq!(status(ui), "");
}

#[test]
fn select_all_takes_every_shape_and_delete_takes_them_away() {
    let app = slides_app();
    let ui = &app.ui;
    with_rect(&app);
    with_slides(&app, |tab| tab.view.escape());
    let n = shapes(&app).len();
    ui.invoke_edit_select_all();
    assert_eq!(
        selection(&app),
        Selection::Shapes((0..n).collect::<Vec<_>>())
    );
    assert!(ui.get_slide_shape());
    // From the Slide menu too.
    with_slides(&app, |tab| tab.view.escape());
    slide_item(ui, 23);
    assert_eq!(selection(&app).shapes().len(), n);
    ui.invoke_focus_document();
    type_text(ui, &char::from(Key::Delete).to_string());
    assert_eq!(shapes(&app).len(), 0);
}

#[test]
fn tab_moves_the_selection_to_the_next_shape() {
    let app = slides_app();
    let ui = &app.ui;
    with_rect(&app);
    ui.invoke_focus_document();
    let last = shapes(&app).len() - 1;
    // Past the last one it goes round to the first.
    type_text(ui, &char::from(Key::Tab).to_string());
    assert_eq!(selection(&app), Selection::Shape(0));
    type_text(ui, &char::from(Key::Tab).to_string());
    assert_eq!(selection(&app), Selection::Shape(1));
    let back = format!("{}", char::from(Key::Backtab));
    type_text(ui, &back);
    assert_eq!(selection(&app), Selection::Shape(0));
    type_text(ui, &back);
    assert_eq!(selection(&app), Selection::Shape(last));
}

/// Put `text` on the window's clipboard as another program would.
fn external_copy(ui: &AppWindow, text: &str) {
    ui.invoke_copy_to_clipboard(text.into());
}

#[test]
fn copy_and_paste_of_shapes_within_a_slide_and_to_another_slide_and_cut() {
    let app = slides_app();
    let ui = &app.ui;
    with_rect(&app);
    let n = shapes(&app).len();
    // Copy puts the shape's text on the system clipboard.
    ui.invoke_edit_copy();
    assert_ne!(ui.invoke_clipboard_text().as_str(), "");
    ui.invoke_edit_paste();
    assert_eq!(shapes(&app).len(), n + 1);
    // The pasted shape is selected and has moved down and to the right.
    assert_eq!(selection(&app), Selection::Shape(n));
    assert!(shapes(&app)[n].frame.x > shapes(&app)[n - 1].frame.x);
    undo(ui);
    assert_eq!(shapes(&app).len(), n);
    // Cut takes it away and the paste puts it back on another slide.
    with_slides(&app, |tab| tab.view.select_shape(n - 1));
    ui.invoke_edit_cut();
    assert_eq!(shapes(&app).len(), n - 1);
    slide_item(ui, 0);
    let there = shapes(&app).len();
    ui.invoke_edit_paste();
    assert_eq!(shapes(&app).len(), there + 1);
    assert_eq!(shapes(&app)[there].geometry, Geometry::Rect);
}

#[test]
fn shapes_are_pasted_into_another_presentation_and_what_cannot_be_is_said() {
    let app = slides_app();
    let ui = &app.ui;
    choose(ui, 145);
    choose(ui, 148);
    with_slides(&app, |tab| {
        let n = tab.view.presentation().slides[0].shapes.len();
        // The triangle gets an outline the file writer cannot make as a new
        // shape (one the reader could not name), as a file might bring it.
        let mut changed = (**tab.view.presentation()).clone();
        changed.slides[0].shapes[n - 1].geometry = Geometry::Other("custom".to_owned());
        tab.view.replace_presentation(std::sync::Arc::new(changed));
        tab.view.select_shapes(&[n - 2, n - 1]);
    });
    ui.invoke_edit_copy();
    // Another presentation.
    app.shell.borrow_mut().open_untitled(DocKind::Slides);
    {
        let mut shell = app.shell.borrow_mut();
        after_tab_change(ui, &mut shell);
    }
    let before = shapes(&app).len();
    ui.invoke_edit_paste();
    // The rectangle comes, the shape with the unnamed outline is left out,
    // and the status bar says so.
    assert_eq!(shapes(&app).len(), before + 1);
    assert_eq!(
        ui.get_status_notice().as_str(),
        aster_shell::i18n::fill(strings(&app).paste_left_out, "count", "1")
    );
    // The notice goes at the next change.
    choose(ui, 145);
    assert_eq!(ui.get_status_notice().as_str(), "");
}

#[test]
fn text_from_another_program_makes_a_text_box_where_no_shape_is_selected() {
    let app = slides_app();
    let ui = &app.ui;
    let n = shapes(&app).len();
    external_copy(ui, "from elsewhere");
    ui.invoke_edit_paste();
    let now = shapes(&app);
    assert_eq!(now.len(), n + 1);
    assert_eq!(now[n].text.as_ref().unwrap().plain_text(), "from elsewhere");
    // With a caret in a shape's text it goes there.
    with_slides(&app, |tab| {
        tab.view.select_shape(0);
        tab.view.enter(false);
    });
    external_copy(ui, "more");
    ui.invoke_edit_paste();
    assert_eq!(shapes(&app).len(), n + 1);
    assert!(
        shapes(&app)[0]
            .text
            .as_ref()
            .unwrap()
            .plain_text()
            .contains("more")
    );
}

#[test]
fn a_slide_is_copied_and_pasted_when_the_thumbnails_have_the_focus() {
    let app = slides_app();
    let ui = &app.ui;
    // A press on the first thumbnail gives the strip the focus.
    present(ui, &mut app.shell.borrow_mut());
    let pane = ElementHandle::find_by_element_id(ui, "AppWindow::editor-pane")
        .next()
        .expect("the document pane");
    let origin = pane.absolute_position();
    let scale = ui.window().scale_factor();
    click_at(ui, (origin.x + 20.0 / scale, origin.y + 20.0 / scale));
    assert!(with_slides(&app, |tab| tab.view.strip_has_focus()));
    let count = with_slides(&app, |tab| tab.view.count());
    ui.invoke_edit_copy();
    assert_eq!(
        ui.invoke_clipboard_text().as_str(),
        strings(&app).clipboard_slide.to_owned().as_str()
    );
    ui.invoke_edit_paste();
    assert_eq!(with_slides(&app, |tab| tab.view.count()), count + 1);
    // Text from another program is not a slide.
    external_copy(ui, "x");
    ui.invoke_edit_paste();
    assert_eq!(with_slides(&app, |tab| tab.view.count()), count + 1);
    undo(ui);
    assert_eq!(with_slides(&app, |tab| tab.view.count()), count);
}

#[test]
fn the_layout_submenu_lists_the_layouts_and_checks_the_current_one() {
    let app = slides_app();
    let ui = &app.ui;
    let names: Vec<String> = with_slides(&app, |tab| {
        tab.view
            .presentation()
            .layouts
            .iter()
            .map(|l| l.name.clone())
            .collect()
    });
    let listed: Vec<String> = (0..ui.get_slide_layouts().row_count())
        .filter_map(|i| ui.get_slide_layouts().row_data(i))
        .map(|s| s.to_string())
        .collect();
    assert_eq!(listed, names);
    assert!(ui.get_slide_can_layout());
    let now = with_slides(&app, |tab| tab.view.current_layout()).unwrap() as i32;
    assert_eq!(ui.get_slide_layout(), now);
    // Another layout: its mark, one step of undo.
    let other = if now == 1 { 2 } else { 1 };
    slide_item(ui, 30 + other);
    assert_eq!(
        with_slides(&app, |tab| tab.view.current_layout()),
        Some(other as usize)
    );
    assert_eq!(ui.get_slide_layout(), other);
    assert!(ui.get_mark_layout_1() == (other == 1) && ui.get_mark_layout_2() == (other == 2));
    undo(ui);
    assert_eq!(ui.get_slide_layout(), now);
    // The same layout again changes nothing and keeps its mark.
    slide_item(ui, 30 + now);
    assert_eq!(ui.get_slide_layout(), now);
}

#[test]
fn hide_slide_is_checked_undone_and_said_in_the_status_bar() {
    let app = slides_app();
    let ui = &app.ui;
    let strings = strings(&app);
    assert!(ui.get_slide_can_hide());
    assert!(!ui.get_mark_slide_hidden());
    slide_item(ui, 22);
    assert!(with_slides(&app, |tab| tab.view.is_hidden()));
    assert!(ui.get_mark_slide_hidden());
    assert!(ui.get_status_words().contains(strings.slide_hidden));
    slide_item(ui, 22);
    assert!(!ui.get_mark_slide_hidden());
    undo(ui);
    assert!(ui.get_mark_slide_hidden());
}

#[test]
fn a_word_document_and_a_presentation_keep_their_own_shape_menus() {
    let app = slides_app();
    let ui = &app.ui;
    with_rect(&app);
    choose(ui, 155);
    assert_eq!(ui.get_doc_fill(), 3);
    new_writer(&app);
    type_text(ui, "ab");
    // The Word document has no shape selected: its menus say so.
    assert_eq!(ui.get_doc_fill(), -1);
    assert!(!ui.get_slide_can_fill() || ui.get_viewer() == 4);
    choose(ui, 145);
    assert!(with_doc(&app, |tab| tab.view.selected_graphic().is_some()));
    // Back to the presentation: its shape is still filled and checked.
    ui.invoke_tab_activate(1);
    assert_eq!(ui.get_viewer(), 2);
    assert_eq!(ui.get_doc_fill(), 3);
    assert!(ui.get_mark_fill_3());
    assert!(ui.get_slide_can_fill());
}
