//! UI tests of the third batch of the shape side of a presentation in the
//! window: Group and Ungroup, the order items, the status bar's names for
//! groups, the cursors, Tab, Shift and Cmd clicks on groups, copy and paste of
//! a group, the gradient, transparency and adjust dialogs, the arrowhead
//! sizes, the shape gallery, and that a Word tab's menus are untouched. Every
//! command is driven through the window's callbacks and the presentation and
//! the menu state are checked.

use super::*;
use aster_shell::i18n_shapes::GALLERY;
use aster_slides::{ArrowSize, Fill, Group, Shape};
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

fn shapes(app: &App) -> Vec<Shape> {
    with_slides(app, |tab| {
        tab.view.presentation().slides[tab.view.current()]
            .shapes
            .clone()
    })
}

fn groups(app: &App) -> Vec<Group> {
    with_slides(app, |tab| {
        tab.view.presentation().slides[tab.view.current()]
            .groups
            .clone()
    })
}

fn selected_shape(app: &App) -> Shape {
    let index = with_slides(app, |tab| tab.view.selection().shapes()[0]);
    shapes(app)[index].clone()
}

fn status(ui: &AppWindow) -> String {
    ui.get_status_note().to_string()
}

fn undo(ui: &AppWindow) {
    ui.invoke_edit_undo();
}

fn redo(ui: &AppWindow) {
    ui.invoke_edit_redo();
}

fn refresh(app: &App) {
    let mut shell = app.shell.borrow_mut();
    slides_ui::after_change(&app.ui, &mut shell);
}

/// A presentation with three rectangles far apart on the slide (none
/// selected); their indexes in the slide are the last three.
fn three_shapes(app: &App) -> [usize; 3] {
    let ui = &app.ui;
    let offsets = [(-3_000_000, -1_500_000), (0, 0), (3_000_000, 1_500_000)];
    for (dx, dy) in offsets {
        choose(ui, 145);
        with_slides(app, |tab| tab.view.nudge(dx, dy));
    }
    with_slides(app, |tab| tab.view.escape());
    refresh(app);
    let n = shapes(app).len();
    [n - 3, n - 2, n - 1]
}

fn select(app: &App, indexes: &[usize]) {
    with_slides(app, |tab| tab.view.select_shapes(indexes));
    refresh(app);
}

/// Where the middle of shape `index` is in the window.
fn middle_of(app: &App, index: usize) -> (f32, f32) {
    let frame = shapes(app)[index].frame;
    on_slide(app, frame.x + frame.width / 2, frame.y + frame.height / 2)
}

/// A click with the key `held` down around it, as the pointer callbacks see it.
fn click_holding(app: &App, held: Key, at: (f32, f32)) {
    let ui = &app.ui;
    let text = slint::SharedString::from(held);
    ui.window()
        .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    click_at(ui, at);
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text });
}

// --- Groups and order ---

#[test]
fn two_shapes_are_grouped_and_ungrouped_with_the_menu_state_before_and_after() {
    let app = slides_app();
    let ui = &app.ui;
    let strings = strings(&app);
    let [a, b, _] = three_shapes(&app);
    // Nothing selected, one shape selected: no Group.
    assert!(!ui.get_slide_can_group() && !ui.get_slide_can_ungroup());
    select(&app, &[a]);
    assert!(!ui.get_slide_can_group());
    select(&app, &[a, b]);
    assert!(ui.get_slide_can_group() && !ui.get_slide_can_ungroup());
    assert!(ui.get_slide_can_order());
    slide_item(ui, 100);
    assert_eq!(groups(&app).len(), 1);
    assert_eq!(shapes(&app)[a].group, shapes(&app)[b].group);
    assert!(shapes(&app)[a].group.is_some());
    // A group is selected; it names itself and can be ungrouped, not grouped.
    assert!(!ui.get_slide_can_group() && ui.get_slide_can_ungroup());
    assert_eq!(status(ui), strings.shape_group);
    // One step of undo each way.
    undo(ui);
    assert!(groups(&app).is_empty() && shapes(&app)[a].group.is_none());
    assert!(ui.get_slide_can_group());
    redo(ui);
    assert_eq!(groups(&app).len(), 1);
    slide_item(ui, 101);
    assert!(groups(&app).is_empty() && shapes(&app)[a].group.is_none());
    assert!(!ui.get_slide_can_ungroup());
    // The members stay selected: two shapes.
    assert_eq!(
        status(ui),
        aster_shell::i18n::fill(strings.slide_shapes_selected, "count", "2")
    );
    undo(ui);
    assert_eq!(groups(&app).len(), 1);
}

#[test]
fn a_group_and_a_shape_together_are_called_objects() {
    let app = slides_app();
    let ui = &app.ui;
    let strings = strings(&app);
    let [a, b, c] = three_shapes(&app);
    select(&app, &[a, b]);
    slide_item(ui, 100);
    // The group and the third shape.
    let objects = with_slides(&app, |tab| {
        let group = tab.view.presentation().slides[tab.view.current()].shapes[a]
            .group
            .expect("grouped");
        vec![
            aster_slides::Object::Group(group),
            aster_slides::Object::Shape(c),
        ]
    });
    with_slides(&app, |tab| tab.view.select_objects(&objects));
    refresh(&app);
    assert_eq!(
        status(ui),
        aster_shell::i18n::fill(strings.slide_objects_selected, "count", "2")
    );
    // Several shapes with no group keep the shapes wording.
    // (b is in the group and c is not: the status bar goes on to say why
    // they cannot be grouped.)
    select(&app, &[b, c]);
    assert!(
        status(ui).starts_with(&aster_shell::i18n::fill(
            strings.slide_shapes_selected,
            "count",
            "2"
        )),
        "{}",
        status(ui)
    );
}

#[test]
fn bring_forward_and_send_backward_move_one_place_and_the_ends_move_a_group_as_one() {
    let app = slides_app();
    let ui = &app.ui;
    let [a, b, c] = three_shapes(&app);
    let all = shapes(&app);
    let (xa, xb, xc) = (all[a].frame.x, all[b].frame.x, all[c].frame.x);
    // The three shapes' places in the drawing order, back to front.
    let order = |app: &App| -> Vec<i64> {
        shapes(app)
            .iter()
            .map(|s| s.frame.x)
            .filter(|x| [xa, xb, xc].contains(x))
            .collect()
    };
    assert_eq!(order(&app), [xa, xb, xc]);
    // Nothing selected: the items are off.
    assert!(!ui.get_slide_can_order());
    // The back one, one place forward: it is now between the others.
    select(&app, &[a]);
    assert!(ui.get_slide_can_order());
    slide_item(ui, 102);
    assert_eq!(order(&app), [xb, xa, xc]);
    // One place backward puts it back.
    slide_item(ui, 103);
    assert_eq!(order(&app), [xa, xb, xc]);
    // The front one cannot go further forward: nothing changes (no step).
    select(&app, &[c]);
    let before = shapes(&app);
    slide_item(ui, 102);
    assert_eq!(shapes(&app), before);
    // Group the first two; the group to the front takes both past the third.
    select(&app, &[a, b]);
    slide_item(ui, 100);
    slide_item(ui, 5);
    assert_eq!(order(&app), [xc, xa, xb]);
    let members: Vec<Option<u32>> = shapes(&app).iter().rev().take(3).map(|s| s.group).collect();
    assert!(members[0].is_some() && members[0] == members[1] && members[2].is_none());
    // And to the back again, as one; each is one step of undo.
    slide_item(ui, 6);
    assert_eq!(order(&app), [xa, xb, xc]);
    undo(ui);
    assert_eq!(order(&app), [xc, xa, xb]);
}

#[test]
fn the_new_commands_are_refused_while_an_input_method_composes() {
    use aster_surface::text_surface::ImeEvent;
    let app = slides_app();
    let ui = &app.ui;
    let [a, _, _] = three_shapes(&app);
    select(&app, &[a]);
    assert!(ui.get_slide_can_order() && ui.get_slide_can_gradient());
    with_slides(&app, |tab| {
        tab.view.enter(false);
        tab.view.ime(ImeEvent::Preedit {
            text: "に".into(),
            cursor: None,
        });
    });
    assert!(with_slides(&app, |tab| tab.view.is_composing()));
    refresh(&app);
    // Every item is off, and the commands do nothing if they come anyway.
    assert!(
        !ui.get_slide_can_group()
            && !ui.get_slide_can_ungroup()
            && !ui.get_slide_can_order()
            && !ui.get_slide_can_gradient()
            && !ui.get_slide_can_falpha()
            && !ui.get_slide_can_adjust()
    );
    let before = shapes(&app);
    for item in [
        100, 101, 102, 103, 110, 111, 113, 117, 118, 124, 130, 135, 140,
    ] {
        slide_item(ui, item);
    }
    ui.invoke_slide_gallery(0, 0);
    assert_eq!(shapes(&app), before);
    assert!(!ui.get_grad_open() && !ui.get_alp_open() && !ui.get_adj_open());
}

#[test]
fn a_click_selects_a_group_whole_and_shift_and_command_clicks_add_and_take_out_objects() {
    let app = slides_app();
    let ui = &app.ui;
    let [a, b, c] = three_shapes(&app);
    select(&app, &[a, b]);
    slide_item(ui, 100);
    with_slides(&app, |tab| tab.view.escape());
    refresh(&app);
    // A click on a member selects the group.
    click_at(ui, middle_of(&app, a));
    assert_eq!(with_slides(&app, |tab| tab.view.selected_groups().len()), 1);
    assert_eq!(status(ui), strings(&app).shape_group);
    // Shift adds the third shape: a group and a shape.
    click_holding(&app, Key::Shift, middle_of(&app, c));
    assert_eq!(
        with_slides(&app, |tab| tab.view.selected_objects().len()),
        2
    );
    assert!(status(ui).contains('2'));
    // Cmd on it takes it out again.
    click_holding(&app, Key::Control, middle_of(&app, c));
    assert_eq!(
        with_slides(&app, |tab| tab.view.selected_objects().len()),
        1
    );
    assert_eq!(status(ui), strings(&app).shape_group);
    // Escape steps out of the selection.
    key(ui, Key::Escape);
    assert_eq!(selection(&app), Selection::None);
}

fn selection(app: &App) -> Selection {
    with_slides(app, |tab| tab.view.selection().clone())
}

#[test]
fn tab_goes_from_object_to_object_with_a_group_as_one() {
    let app = slides_app();
    let ui = &app.ui;
    let [a, b, c] = three_shapes(&app);
    select(&app, &[a, b]);
    slide_item(ui, 100);
    // The group is selected: Tab goes to the next object, then round to the
    // objects before.
    let mut seen = Vec::new();
    for _ in 0..6 {
        let objects = with_slides(&app, |tab| tab.view.selected_objects());
        assert_eq!(objects.len(), 1, "{objects:?}");
        seen.push(objects[0]);
        key(ui, Key::Tab);
    }
    // A cycle that visits the group and the third shape (and whatever else
    // the slide has) and comes back to where it was.
    assert!(
        seen.iter()
            .any(|o| matches!(o, aster_slides::Object::Group(_)))
    );
    assert!(seen.contains(&aster_slides::Object::Shape(c)));
    let group_visits = seen
        .iter()
        .filter(|o| matches!(o, aster_slides::Object::Group(_)))
        .count();
    assert!(group_visits >= 1);
    // Shift+Tab goes back.
    let here = with_slides(&app, |tab| tab.view.selected_objects());
    let shift = slint::SharedString::from(Key::Shift);
    ui.window().dispatch_event(WindowEvent::KeyPressed {
        text: shift.clone(),
    });
    key(ui, Key::Backtab);
    ui.window()
        .dispatch_event(WindowEvent::KeyReleased { text: shift });
    assert_ne!(with_slides(&app, |tab| tab.view.selected_objects()), here);
}

#[test]
fn copy_and_paste_of_a_group_keep_it_a_group_and_the_clipboard_names_it() {
    let app = slides_app();
    let ui = &app.ui;
    let strings = strings(&app);
    let [a, b, _] = three_shapes(&app);
    select(&app, &[a, b]);
    slide_item(ui, 100);
    let n = shapes(&app).len();
    ui.invoke_edit_copy();
    // Shapes without text: the stand-in names what was copied.
    assert_eq!(ui.invoke_clipboard_text().as_str(), strings.shape_group);
    ui.invoke_edit_paste();
    assert_eq!(shapes(&app).len(), n + 2);
    assert_eq!(groups(&app).len(), 2);
    let now = shapes(&app);
    let (x, y) = (&now[n], &now[n + 1]);
    assert!(x.group.is_some() && x.group == y.group);
    assert_ne!(x.group, now[a].group, "a new group, not the old one");
    // The pasted group is selected as a group.
    assert_eq!(status(ui), strings.shape_group);
    undo(ui);
    assert_eq!(groups(&app).len(), 1);
    // Cut takes the group away; the paste brings it back.
    select(&app, &[a, b]);
    ui.invoke_edit_cut();
    assert!(groups(&app).is_empty());
    ui.invoke_edit_paste();
    assert_eq!(groups(&app).len(), 1);
    // Duplicate (Cmd+D) of a group makes a group.
    slide_item(ui, 3);
    assert_eq!(groups(&app).len(), 2);
}

#[test]
fn every_cursor_the_view_can_give_reaches_the_window() {
    let app = slides_app();
    let ui = &app.ui;
    choose(ui, 145);
    present(ui, &mut app.shell.borrow_mut());
    let frame = selected_shape(&app).frame;
    let at = |app: &App, x: i64, y: i64| with_slides(app, |tab| tab.view.screen_point(x, y));
    let (right, bottom) = (frame.x + frame.width, frame.y + frame.height);
    let (cx, cy) = (frame.x + frame.width / 2, frame.y + frame.height / 2);
    let cursor_over = |(x, y): (f64, f64)| {
        let mut shell = app.shell.borrow_mut();
        slides_ui::hover(ui, &mut shell, x, y);
        ui.get_slide_cursor()
    };
    // The inside moves; the sides and corners resize.
    assert_eq!(cursor_over(at(&app, cx, cy)), 2);
    assert_eq!(cursor_over(at(&app, right, cy)), 3);
    assert_eq!(cursor_over(at(&app, cx, frame.y)), 4);
    assert_eq!(cursor_over(at(&app, frame.x, frame.y)), 5);
    assert_eq!(cursor_over(at(&app, right, frame.y)), 6);
    assert_eq!(cursor_over(at(&app, frame.x, bottom)), 6);
    assert_eq!(cursor_over(at(&app, right, bottom)), 5);
    // Away from everything: the arrow.
    assert_eq!(cursor_over((2.0, 2.0)), 0);
}

// --- Fills ---

#[test]
fn a_gradient_is_made_in_the_dialog_checked_set_and_undone() {
    let app = slides_app();
    let ui = &app.ui;
    let strings = strings(&app);
    // No shape: the item is off and the command opens nothing.
    assert!(!ui.get_slide_can_gradient());
    slide_item(ui, 110);
    assert!(!ui.get_grad_open());
    choose(ui, 145);
    choose(ui, 155);
    assert!(ui.get_slide_can_gradient());
    let solid = selected_shape(&app).fill;
    slide_item(ui, 110);
    assert!(ui.get_grad_open());
    // Two stops: the shape's colour, then a lighter one, top to bottom.
    assert_eq!(ui.get_grad_rows().row_count(), 2);
    assert_eq!(
        ui.get_grad_rows().row_data(0).unwrap().hex.as_str(),
        "D9D9D9"
    );
    assert_eq!(
        ui.get_grad_rows().row_data(0).unwrap().position.as_str(),
        "0"
    );
    assert_eq!(
        ui.get_grad_rows().row_data(1).unwrap().position.as_str(),
        "100"
    );
    assert_eq!(ui.get_grad_angle().as_str(), "90");
    assert_eq!(ui.get_grad_swatches().row_count(), 16);
    assert_eq!(ui.get_grad_preview_colors().row_count(), 5);
    // A wrong position, colour and angle each say so and keep the dialog.
    ui.invoke_grad_edited(1, 0, "150".into());
    ui.invoke_grad_accept();
    assert!(ui.get_grad_open());
    assert_eq!(
        ui.get_grad_problem().as_str(),
        format!(
            "{}: {}",
            aster_shell::i18n::fill(strings.gradient_stop, "n", "2"),
            strings.gradient_err_position
        )
    );
    ui.invoke_grad_edited(1, 0, "100".into());
    assert_eq!(ui.get_grad_problem().as_str(), "");
    ui.invoke_grad_edited(0, 1, "12".into());
    ui.invoke_grad_accept();
    assert!(ui.get_grad_open());
    assert!(
        ui.get_grad_problem()
            .as_str()
            .ends_with(strings.colour_err_hex)
    );
    ui.invoke_grad_edited(0, 1, "FF0000".into());
    ui.set_grad_angle("up".into());
    ui.invoke_grad_angle_edited();
    ui.invoke_grad_accept();
    assert!(ui.get_grad_open());
    assert_eq!(ui.get_grad_problem().as_str(), strings.gradient_err_angle);
    // The shape has not changed meanwhile.
    assert_eq!(selected_shape(&app).fill, solid);
    // A direction preset (down-right) and the second colour from the palette.
    ui.invoke_grad_direction(1);
    assert_eq!(ui.get_grad_angle().as_str(), "45");
    ui.invoke_grad_focus(1);
    ui.invoke_grad_pick(13);
    assert_eq!(
        ui.get_grad_rows().row_data(1).unwrap().hex.as_str(),
        "00B050"
    );
    // A third stop in the middle; then it goes again.
    ui.invoke_grad_add();
    assert_eq!(ui.get_grad_rows().row_count(), 3);
    assert_eq!(
        ui.get_grad_rows().row_data(1).unwrap().position.as_str(),
        "50"
    );
    assert!(ui.get_grad_rows().row_data(1).unwrap().can_remove);
    ui.invoke_grad_remove(1);
    assert_eq!(ui.get_grad_rows().row_count(), 2);
    assert!(!ui.get_grad_rows().row_data(0).unwrap().can_remove);
    ui.invoke_grad_accept();
    assert!(!ui.get_grad_open());
    let Some(Fill::Gradient(g)) = selected_shape(&app).fill else {
        panic!("a gradient fill");
    };
    assert_eq!(g.angle, 45.0);
    assert_eq!(g.stops.len(), 2);
    assert_eq!(g.stops[0], (0.0, [0xFF, 0, 0, 0xFF]));
    assert_eq!(g.stops[1].0, 1.0);
    // One step of undo; the dialog opens next time with this gradient.
    slide_item(ui, 110);
    assert_eq!(
        ui.get_grad_rows().row_data(0).unwrap().hex.as_str(),
        "FF0000"
    );
    assert_eq!(ui.get_grad_angle().as_str(), "45");
    // Cancel and Escape change nothing.
    ui.invoke_grad_cancel();
    assert!(!ui.get_grad_open());
    slide_item(ui, 110);
    key(ui, Key::Escape);
    assert!(!ui.get_grad_open());
    undo(ui);
    assert_eq!(selected_shape(&app).fill, solid);
    redo(ui);
    assert!(matches!(selected_shape(&app).fill, Some(Fill::Gradient(_))));
}

#[test]
fn the_gradient_dialog_works_on_several_shapes_and_keeps_stop_transparency() {
    let app = slides_app();
    let ui = &app.ui;
    let [a, b, _] = three_shapes(&app);
    select(&app, &[a]);
    assert!(with_slides(&app, |tab| tab.view.set_gradient(
        &[(0.0, [255, 0, 0, 128]), (1.0, [0, 0, 255, 128])],
        0.0
    )));
    select(&app, &[a, b]);
    slide_item(ui, 110);
    // The first shape's gradient, with the stops' own transparency.
    assert_eq!(
        ui.get_grad_rows().row_data(0).unwrap().hex.as_str(),
        "FF0000"
    );
    ui.invoke_grad_accept();
    for index in [a, b] {
        let Some(Fill::Gradient(g)) = shapes(&app)[index].fill.clone() else {
            panic!("a gradient on both");
        };
        assert_eq!(g.stops[0].1[3], 128);
    }
    undo(ui);
    assert!(matches!(shapes(&app)[a].fill, Some(Fill::Gradient(_))));
    assert!(!matches!(shapes(&app)[b].fill, Some(Fill::Gradient(_))));
}

#[test]
fn transparency_of_the_fill_and_the_outline_is_set_from_the_menu_and_the_dialog() {
    let app = slides_app();
    let ui = &app.ui;
    let strings = strings(&app);
    assert!(!ui.get_slide_can_falpha() && !ui.get_slide_can_lalpha());
    choose(ui, 145);
    choose(ui, 155);
    choose(ui, 188);
    assert!(ui.get_slide_can_falpha() && ui.get_slide_can_lalpha());
    // Opaque: the 0 percent item is checked.
    assert!(ui.get_mark_falpha_0() && ui.get_mark_lalpha_0());
    // 25 percent transparent is 75 percent opaque, within the alpha byte.
    slide_item(ui, 113);
    let Some(Fill::Solid(color)) = selected_shape(&app).fill else {
        panic!("a solid fill");
    };
    assert_eq!(color[3], 191);
    assert_eq!(ui.get_slide_falpha(), 2);
    assert!(ui.get_mark_falpha_2() && !ui.get_mark_falpha_0());
    // The outline's 90 percent.
    slide_item(ui, 123);
    assert_eq!(selected_shape(&app).line.unwrap().color[3], 26);
    assert!(ui.get_mark_lalpha_5() && ui.get_mark_falpha_2());
    // More…: opens with the number in effect.
    slide_item(ui, 117);
    assert!(ui.get_alp_open());
    assert_eq!(ui.get_alp_value().as_str(), "25");
    assert_eq!(ui.get_alp_title().as_str(), strings.transparency_fill_title);
    // A value that is no whole number from 0 to 100 keeps the dialog open.
    for bad in ["", "abc", "101", "-4", "12.5"] {
        ui.set_alp_value(bad.into());
        ui.invoke_alp_accept();
        assert!(ui.get_alp_open(), "{bad}");
        assert_eq!(ui.get_alp_problem().as_str(), strings.transparency_err);
    }
    ui.set_alp_value("40".into());
    ui.invoke_alp_accept();
    assert!(!ui.get_alp_open());
    let Some(Fill::Solid(color)) = selected_shape(&app).fill else {
        panic!("a solid fill");
    };
    assert_eq!(color[3], 153);
    // 40 is not in the menu: no mark.
    assert_eq!(ui.get_slide_falpha(), -1);
    assert!(!ui.get_mark_falpha_2() && !ui.get_mark_falpha_3());
    // The dialog for the outline says so, and Escape changes nothing.
    slide_item(ui, 124);
    assert_eq!(ui.get_alp_title().as_str(), strings.transparency_line_title);
    assert_eq!(ui.get_alp_value().as_str(), "90");
    ui.set_alp_value("0".into());
    key(ui, Key::Escape);
    assert!(!ui.get_alp_open());
    assert_eq!(selected_shape(&app).line.unwrap().color[3], 26);
    // OK sets it; the colour is the one it was.
    slide_item(ui, 124);
    ui.set_alp_value("0".into());
    ui.invoke_alp_accept();
    assert_eq!(selected_shape(&app).line.unwrap().color[3], 255);
    // Each is one step.
    undo(ui);
    assert_eq!(selected_shape(&app).line.unwrap().color[3], 26);
    undo(ui);
    undo(ui);
    let Some(Fill::Solid(color)) = selected_shape(&app).fill else {
        panic!("a solid fill");
    };
    assert_eq!(color[3], 191);
}

#[test]
fn transparency_items_are_off_for_a_shape_with_no_fill_or_no_outline() {
    let app = slides_app();
    let ui = &app.ui;
    choose(ui, 145);
    choose(ui, 152);
    choose(ui, 169);
    assert!(!ui.get_slide_can_falpha() && !ui.get_slide_can_lalpha());
    let before = shapes(&app);
    slide_item(ui, 113);
    slide_item(ui, 120);
    slide_item(ui, 117);
    slide_item(ui, 124);
    assert_eq!(shapes(&app), before);
    assert!(!ui.get_alp_open());
}

#[test]
fn arrowhead_sizes_are_set_for_each_end_and_checked() {
    let app = slides_app();
    let ui = &app.ui;
    // A rectangle has no arrowheads.
    choose(ui, 145);
    assert!(!ui.get_slide_can_asize());
    let before = shapes(&app);
    slide_item(ui, 130);
    assert_eq!(shapes(&app), before);
    // The arrow: a head at its end only.
    choose(ui, 151);
    assert!(ui.get_slide_can_asize());
    assert_eq!(ui.get_slide_ssize(), -1);
    assert_eq!(ui.get_slide_esize(), 1);
    assert!(ui.get_mark_esize_1() && !ui.get_mark_ssize_0());
    // The end large: width and length.
    slide_item(ui, 135);
    let tail = selected_shape(&app).line.unwrap().tail.unwrap();
    assert_eq!(
        (tail.width, tail.length),
        (ArrowSize::Large, ArrowSize::Large)
    );
    assert!(ui.get_mark_esize_2() && !ui.get_mark_esize_1());
    // The start has no arrowhead: its sizes change nothing.
    slide_item(ui, 130);
    assert!(selected_shape(&app).line.unwrap().head.is_none());
    // Give it a start and make that one small.
    choose(ui, 312);
    slide_item(ui, 130);
    let head = selected_shape(&app).line.unwrap().head.unwrap();
    assert_eq!(
        (head.width, head.length),
        (ArrowSize::Small, ArrowSize::Small)
    );
    assert!(ui.get_mark_ssize_0() && ui.get_mark_esize_2());
    // One step each.
    undo(ui);
    assert_eq!(ui.get_slide_ssize(), 1);
    undo(ui);
    undo(ui);
    assert_eq!(ui.get_slide_esize(), 1);
}

// --- The gallery and the adjust values ---

#[test]
fn every_shape_of_the_gallery_is_inserted_selected_and_undone() {
    let app = slides_app();
    let ui = &app.ui;
    let strings = strings(&app);
    assert!(ui.get_doc_can_shape());
    // The families list every shape the outlines know, once.
    let listed: usize = GALLERY.iter().map(|family| family.len()).sum();
    assert_eq!(listed, aster_shapes::preset_names().len());
    let models = [
        ui.get_gallery_basic(),
        ui.get_gallery_arrows(),
        ui.get_gallery_stars(),
        ui.get_gallery_callouts(),
        ui.get_gallery_flowchart(),
        ui.get_gallery_brackets(),
        ui.get_gallery_equation(),
        ui.get_gallery_lines(),
    ];
    for (family, names) in GALLERY.iter().enumerate() {
        assert_eq!(models[family].row_count(), names.len(), "{family}");
        for (index, preset) in names.iter().enumerate() {
            let before = shapes(&app).len();
            ui.invoke_slide_gallery(family as i32, index as i32);
            let now = shapes(&app);
            assert_eq!(now.len(), before + 1, "{preset}");
            let shape = selected_shape(&app);
            // The straight connector is the same line as the line.
            let wanted = if *preset == "straightConnector1" {
                "line"
            } else {
                preset
            };
            assert_eq!(shape.geometry.preset_name(), Some(wanted), "{preset}");
            // Lines and connectors take no fill and no text; the rest both.
            assert_eq!(shape.geometry.is_line(), shape.text.is_none(), "{preset}");
            assert_eq!(shape.geometry.is_line(), shape.fill.is_none(), "{preset}");
            // The menu item is the shape's name in the language.
            let shown = models[family].row_data(index).unwrap();
            assert_eq!(
                shown.as_str(),
                aster_shell::i18n_shapes::name(app.shell.borrow().language, preset).unwrap()
            );
        }
    }
    // The status bar names the last one.
    let last = shapes(&app)
        .last()
        .unwrap()
        .geometry
        .preset_name()
        .unwrap()
        .to_owned();
    let named = if last.starts_with("bentConnector") || last.starts_with("curvedConnector") {
        strings.shape_connector
    } else {
        strings.shape_line
    };
    assert_eq!(status(ui), named);
    // Each was one step of undo.
    let all = shapes(&app).len();
    undo(ui);
    assert_eq!(shapes(&app).len(), all - 1);
    // A family or an index the gallery does not have changes nothing.
    ui.invoke_slide_gallery(8, 0);
    ui.invoke_slide_gallery(0, 999);
    ui.invoke_slide_gallery(-1, -1);
    assert_eq!(shapes(&app).len(), all - 1);
}

#[test]
fn the_gallery_names_follow_the_language() {
    let app = slides_app();
    let ui = &app.ui;
    // The test window starts in Simplified Chinese.
    assert_eq!(ui.get_gallery_basic().row_data(0).unwrap().as_str(), "矩形");
    app.shell.borrow_mut().language = aster_shell::i18n::Language::En;
    apply_language(ui, aster_shell::i18n::Language::En);
    let english = ui.get_gallery_basic().row_data(0).unwrap().to_string();
    assert_eq!(english, "Rectangle");
    {
        let mut shell = app.shell.borrow_mut();
        shell.language = aster_shell::i18n::Language::Ja;
    }
    apply_language(ui, aster_shell::i18n::Language::Ja);
    assert_eq!(
        ui.get_gallery_basic().row_data(0).unwrap().as_str(),
        "正方形/長方形"
    );
    assert_eq!(ui.get_gallery_flowchart().row_count(), 31);
}

#[test]
fn an_adjust_value_is_set_in_the_dialog_in_one_step_and_a_wrong_one_is_said() {
    let app = slides_app();
    let ui = &app.ui;
    let strings = strings(&app);
    // A rectangle has none: the item is off.
    choose(ui, 145);
    assert!(!ui.get_slide_can_adjust());
    slide_item(ui, 140);
    assert!(!ui.get_adj_open());
    // A rounded rectangle has one.
    choose(ui, 146);
    assert!(ui.get_slide_can_adjust());
    slide_item(ui, 140);
    assert!(ui.get_adj_open());
    assert_eq!(ui.get_adj_rows().row_count(), 1);
    let row = ui.get_adj_rows().row_data(0).unwrap();
    assert_eq!(
        row.label.as_str(),
        aster_shell::i18n::fill(strings.adjust_label, "n", "1")
    );
    // The default corner is 16.7 percent of the short side, 0 to 50.
    assert_eq!(row.value.as_str(), "16.7");
    assert_eq!(row.range.as_str(), "0 – 50");
    // Out of the range, and no number: said, and the dialog stays.
    ui.invoke_adj_edited(0, "80".into());
    ui.invoke_adj_accept();
    assert!(ui.get_adj_open());
    let said = aster_shell::i18n::fill(strings.adjust_err, "n", "1");
    let said = aster_shell::i18n::fill(&said, "min", "0");
    let said = aster_shell::i18n::fill(&said, "max", "50");
    assert_eq!(ui.get_adj_problem().as_str(), said);
    ui.invoke_adj_edited(0, "x".into());
    ui.invoke_adj_accept();
    assert!(ui.get_adj_open());
    // A good value, with a comma for the decimals.
    ui.invoke_adj_edited(0, "25,5".into());
    assert_eq!(ui.get_adj_problem().as_str(), "");
    ui.invoke_adj_accept();
    assert!(!ui.get_adj_open());
    assert_eq!(
        selected_shape(&app).adjust,
        vec![("adj".to_owned(), 25_500.0)]
    );
    // Opens again with it; Reset puts the default back in the field only.
    slide_item(ui, 140);
    assert_eq!(
        ui.get_adj_rows().row_data(0).unwrap().value.as_str(),
        "25.5"
    );
    ui.invoke_adj_reset(0);
    assert_eq!(
        ui.get_adj_rows().row_data(0).unwrap().value.as_str(),
        "16.7"
    );
    assert_eq!(selected_shape(&app).adjust.len(), 1);
    // Cancel changes nothing; OK after a reset takes the default out.
    ui.invoke_adj_cancel();
    assert_eq!(selected_shape(&app).adjust.len(), 1);
    slide_item(ui, 140);
    ui.invoke_adj_reset(0);
    ui.invoke_adj_accept();
    assert!(selected_shape(&app).adjust.is_empty());
    // One step each.
    undo(ui);
    assert_eq!(selected_shape(&app).adjust.len(), 1);
    undo(ui);
    assert!(selected_shape(&app).adjust.is_empty());
}

#[test]
fn several_adjust_values_of_a_callout_are_one_step() {
    let app = slides_app();
    let ui = &app.ui;
    // The rounded rectangular callout is in the callouts family (index 1).
    let index = GALLERY[3]
        .iter()
        .position(|name| *name == "wedgeRoundRectCallout")
        .unwrap();
    ui.invoke_slide_gallery(3, index as i32);
    assert!(ui.get_slide_can_adjust());
    slide_item(ui, 140);
    let rows = ui.get_adj_rows().row_count();
    assert!(rows >= 2, "{rows}");
    ui.invoke_adj_edited(0, "10".into());
    ui.invoke_adj_edited(1, "20".into());
    ui.invoke_adj_accept();
    let now = selected_shape(&app).adjust;
    assert_eq!(now.len(), 2, "{now:?}");
    undo(ui);
    assert!(selected_shape(&app).adjust.is_empty());
}

// --- A Word tab ---

#[test]
fn a_word_tab_has_none_of_the_new_items_and_its_shape_menu_is_unchanged() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    type_text(ui, "ab");
    for on in [
        ui.get_slide_can_group(),
        ui.get_slide_can_ungroup(),
        ui.get_slide_can_order(),
        ui.get_slide_can_gradient(),
        ui.get_slide_can_falpha(),
        ui.get_slide_can_lalpha(),
        ui.get_slide_can_asize(),
        ui.get_slide_can_adjust(),
        ui.get_mark_falpha_0(),
        ui.get_mark_lalpha_0(),
        ui.get_mark_ssize_0(),
        ui.get_mark_esize_0(),
    ] {
        assert!(!on);
    }
    // The commands do nothing there.
    let revision = with_doc(&app, |tab| tab.view.revision());
    for item in [100, 101, 102, 103, 110, 113, 117, 118, 124, 130, 135, 140] {
        slide_item(ui, item);
    }
    ui.invoke_slide_gallery(0, 0);
    ui.invoke_slide_gallery(7, 3);
    assert_eq!(with_doc(&app, |tab| tab.view.revision()), revision);
    assert!(!ui.get_grad_open() && !ui.get_alp_open() && !ui.get_adj_open());
    // The Shape menu there is still the seven of codes 145 to 151, in Word's
    // own shapes.
    assert!(ui.get_doc_can_shape());
    choose(ui, 145);
    assert!(with_doc(&app, |tab| tab.view.selected_graphic()).is_some());
    assert_ne!(with_doc(&app, |tab| tab.view.revision()), revision);
    // The gallery's model is the same in either tab (it holds names only).
    assert_eq!(ui.get_gallery_basic().row_count(), GALLERY[0].len());
}
