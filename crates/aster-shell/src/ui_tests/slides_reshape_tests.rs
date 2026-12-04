//! UI tests of the shape side of a presentation that the fourth batch added to
//! the window: Change Shape (the lists of the Shape menu, one step of undo),
//! the cursors over a yellow adjust handle and over the end of a connector,
//! the status bar while they are dragged, and the pointer path of the handles
//! and the connectors: an adjust handle dragged (and given up with Escape),
//! a connector end that snaps to a site and follows its shape, a group frame
//! that follows a member, a group that dissolves. Every command is driven
//! through the window's callbacks and the presentation, the menu state and
//! the status bar are checked.

use super::*;
use aster_shell::i18n_shapes::GALLERY;
use aster_slides::{Connection, Group, Shape};
use aster_surface::slide_view::{Cursor, NewShape};
use slint::Model;

fn slide_item(ui: &AppWindow, item: i32) {
    ui.invoke_slide_command(item);
    ui.invoke_menu_marks();
}

fn strings(app: &App) -> &'static i18n::Strings {
    app.shell.borrow().language.strings()
}

fn refresh(app: &App) {
    let mut shell = app.shell.borrow_mut();
    slides_ui::after_change(&app.ui, &mut shell);
}

fn notice(ui: &AppWindow) -> String {
    ui.get_status_notice().to_string()
}

fn status(ui: &AppWindow) -> String {
    ui.get_status_note().to_string()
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

fn depth(app: &App) -> usize {
    with_slides(app, |tab| tab.view.depth())
}

/// Insert a shape and select it; its index.
fn insert(app: &App, kind: NewShape) -> usize {
    assert!(with_slides(app, |tab| tab.view.insert_shape(kind)));
    refresh(app);
    shapes(app).len() - 1
}

fn select(app: &App, indexes: &[usize]) {
    with_slides(app, |tab| tab.view.select_shapes(indexes));
    refresh(app);
}

fn preset_of(app: &App, index: usize) -> String {
    shapes(app)[index]
        .geometry
        .preset_name()
        .unwrap_or("")
        .to_owned()
}

/// A window point from a point of the view in physical pixels.
fn at_px(app: &App, (x, y): (f64, f64)) -> (f32, f32) {
    let ui = &app.ui;
    present(ui, &mut app.shell.borrow_mut());
    let pane = ElementHandle::find_by_element_id(ui, "AppWindow::editor-pane")
        .next()
        .expect("the document pane");
    let origin = pane.absolute_position();
    let scale = ui.window().scale_factor();
    (origin.x + x as f32 / scale, origin.y + y as f32 / scale)
}

/// A window point from a point of the slide in EMU.
fn emu(app: &App, x: f64, y: f64) -> (f32, f32) {
    let px = with_slides(app, |tab| tab.view.screen_point(x as i64, y as i64));
    at_px(app, px)
}

fn press(ui: &AppWindow, (x, y): (f32, f32)) {
    let window = ui.window();
    window.dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(x, y),
    });
    window.dispatch_event(WindowEvent::PointerPressed {
        position: LogicalPosition::new(x, y),
        button: PointerEventButton::Left,
    });
}

fn moved(ui: &AppWindow, (x, y): (f32, f32)) {
    ui.window().dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(x, y),
    });
}

fn release(ui: &AppWindow, (x, y): (f32, f32)) {
    ui.window().dispatch_event(WindowEvent::PointerReleased {
        position: LogicalPosition::new(x, y),
        button: PointerEventButton::Left,
    });
}

/// A list of Change Shape, by family.
fn list(ui: &AppWindow, family: usize) -> Vec<(String, bool)> {
    let model = match family {
        0 => ui.get_reshape_basic(),
        1 => ui.get_reshape_arrows(),
        2 => ui.get_reshape_stars(),
        3 => ui.get_reshape_callouts(),
        4 => ui.get_reshape_flowchart(),
        5 => ui.get_reshape_brackets(),
        6 => ui.get_reshape_equation(),
        _ => ui.get_reshape_lines(),
    };
    model
        .iter()
        .map(|item| (item.name.to_string(), item.enabled))
        .collect()
}

fn index_of(family: usize, preset: &str) -> usize {
    GALLERY[family]
        .iter()
        .position(|p| *p == preset)
        .unwrap_or_else(|| panic!("{preset} is not in family {family}"))
}

// --- Change Shape ---

#[test]
fn the_change_shape_lists_follow_the_selection_and_use_the_galleries_names() {
    let app = slides_app();
    let ui = &app.ui;
    // The names are the gallery's own (one table).
    let gallery = ui.get_gallery_basic();
    for (i, (name, _)) in list(ui, 0).iter().enumerate() {
        assert_eq!(name.as_str(), gallery.row_data(i).unwrap().as_str());
    }
    for (family, presets) in GALLERY.iter().enumerate() {
        assert_eq!(list(ui, family).len(), presets.len());
    }
    // Nothing selected: every item is off.
    for family in 0..8 {
        assert!(list(ui, family).iter().all(|(_, on)| !on), "{family}");
    }
    // A rectangle: any other plain shape, not itself, no line.
    let rect = insert(&app, NewShape::Rect);
    assert!(!list(ui, 0)[index_of(0, "rect")].1);
    assert!(list(ui, 0)[index_of(0, "ellipse")].1);
    assert!(list(ui, 2).iter().all(|(_, on)| *on));
    assert!(list(ui, 7).iter().all(|(_, on)| !on));
    // The shape is changed in one step and the list follows.
    let steps = depth(&app);
    ui.invoke_slide_reshape(0, index_of(0, "ellipse") as i32);
    assert_eq!(preset_of(&app, rect), "ellipse");
    assert_eq!(depth(&app), steps + 1);
    assert!(list(ui, 0)[index_of(0, "rect")].1);
    assert!(!list(ui, 0)[index_of(0, "ellipse")].1);
    ui.invoke_edit_undo();
    assert_eq!(preset_of(&app, rect), "rect");
    ui.invoke_edit_redo();
    assert_eq!(preset_of(&app, rect), "ellipse");
    // A place that is not in the gallery changes nothing.
    ui.invoke_slide_reshape(9, 0);
    ui.invoke_slide_reshape(0, 500);
    ui.invoke_slide_reshape(-1, -1);
    assert_eq!(preset_of(&app, rect), "ellipse");
    assert_eq!(depth(&app), steps + 1);
    // Several shapes change together, as one step.
    let second = insert(&app, NewShape::Triangle);
    select(&app, &[rect, second]);
    ui.invoke_slide_reshape(2, index_of(2, "star5") as i32);
    assert_eq!(preset_of(&app, rect), "star5");
    assert_eq!(preset_of(&app, second), "star5");
    assert_eq!(depth(&app), steps + 3);
    ui.invoke_edit_undo();
    assert_eq!(preset_of(&app, second), "triangle");
    assert_eq!(preset_of(&app, rect), "ellipse");
}

#[test]
fn a_line_changes_into_lines_and_connectors_only_and_a_picture_into_a_shape() {
    let app = slides_app();
    let ui = &app.ui;
    let line = insert(&app, NewShape::Line);
    for family in 0..7 {
        assert!(list(ui, family).iter().all(|(_, on)| !on), "{family}");
    }
    let lines = list(ui, 7);
    assert!(lines.iter().any(|(_, on)| *on));
    let bent = GALLERY[7]
        .iter()
        .position(|p| p.starts_with("bentConnector3"))
        .expect("an elbow connector in the gallery");
    ui.invoke_slide_reshape(7, bent as i32);
    assert_eq!(preset_of(&app, line), "bentConnector3");
    // A picture changes its outline: the crop to shape.
    let bytes = [
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0x0D, b'I', b'H', b'D', b'R', 0,
        0, 0, 4, 0, 0, 0, 4, 8, 2, 0, 0, 0,
    ];
    assert!(with_slides(&app, |tab| tab
        .view
        .insert_picture(std::sync::Arc::from(bytes.to_vec()), (4, 4))));
    refresh(&app);
    let picture = shapes(&app).len() - 1;
    assert!(list(ui, 0)[index_of(0, "ellipse")].1);
    ui.invoke_slide_reshape(0, index_of(0, "ellipse") as i32);
    assert_eq!(preset_of(&app, picture), "ellipse");
    assert!(shapes(&app)[picture].picture.is_some());
}

#[test]
fn asking_every_item_of_the_menu_is_cheap() {
    let app = slides_app();
    insert(&app, NewShape::Rect);
    let start = std::time::Instant::now();
    let mut asked = 0;
    with_slides(&app, |tab| {
        for _ in 0..20 {
            for family in GALLERY {
                for preset in family {
                    let _ = tab.view.can_change_shape(preset);
                    asked += 1;
                }
            }
        }
    });
    // Twenty menus' worth of questions (about 3000) in well under a second,
    // even in a debug build on a busy machine.
    assert!(asked >= 20 * 100);
    assert!(start.elapsed().as_millis() < 2000, "{:?}", start.elapsed());
}

// --- Cursors and status while dragging ---

#[test]
fn the_cursor_over_a_yellow_handle_and_a_connector_end_has_numbers_of_its_own() {
    let app = slides_app();
    let ui = &app.ui;
    let cursor_over = |(x, y): (f64, f64)| {
        let mut shell = app.shell.borrow_mut();
        slides_ui::hover(ui, &mut shell, x, y);
        ui.get_slide_cursor()
    };
    let round = insert(&app, NewShape::RoundRect);
    present(ui, &mut app.shell.borrow_mut());
    let handle = with_slides(&app, |tab| tab.view.adjust_handle_points())[0];
    assert_eq!(cursor_over(handle), 9);
    let frame = shapes(&app)[round].frame;
    let middle = with_slides(&app, |tab| {
        tab.view
            .screen_point(frame.x + frame.width / 2, frame.y + frame.height / 2)
    });
    assert_eq!(cursor_over(middle), 2);
    // An end of a connector: the crosshair.
    let line = insert(&app, NewShape::Line);
    present(ui, &mut app.shell.borrow_mut());
    let end = shapes(&app)[line].line_ends()[1];
    let px = with_slides(&app, |tab| {
        tab.view.screen_point(end.0 as i64, end.1 as i64)
    });
    assert_eq!(cursor_over(px), 8);
    assert_eq!(
        with_slides(&app, |tab| tab.view.cursor_at(px.0, px.1)),
        Cursor::Connector
    );
}

#[test]
fn a_yellow_handle_is_dragged_with_its_value_in_the_status_bar_and_given_up_with_escape() {
    let app = slides_app();
    let ui = &app.ui;
    let words = strings(&app);
    let round = insert(&app, NewShape::RoundRect);
    ui.invoke_focus_document();
    present(ui, &mut app.shell.borrow_mut());
    let handle = with_slides(&app, |tab| tab.view.adjust_handle_points())[0];
    let from = at_px(&app, handle);
    assert!(shapes(&app)[round].adjust.is_empty());
    let steps = depth(&app);
    // A drag: the value is in the status bar while it goes on.
    press(ui, from);
    moved(ui, (from.0 + 20.0, from.1));
    moved(ui, (from.0 + 40.0, from.1));
    let prefix = words.reshape_adjust.split("{values}").next().unwrap();
    let said = notice(ui);
    assert!(said.starts_with(prefix) && said.contains('%'), "{said:?}");
    release(ui, (from.0 + 40.0, from.1));
    assert_eq!(notice(ui), "");
    let now = shapes(&app)[round].adjust.clone();
    assert_eq!(now.len(), 1);
    assert!(now[0].1 > 16_667.0, "{now:?}");
    assert_eq!(depth(&app), steps + 1);
    ui.invoke_edit_undo();
    assert!(shapes(&app)[round].adjust.is_empty());
    // Escape during a drag puts it back and makes no step.
    let from = at_px(
        &app,
        with_slides(&app, |tab| tab.view.adjust_handle_points())[0],
    );
    press(ui, from);
    moved(ui, (from.0 + 40.0, from.1));
    assert!(!shapes(&app)[round].adjust.is_empty());
    key(ui, Key::Escape);
    release(ui, (from.0 + 40.0, from.1));
    assert!(shapes(&app)[round].adjust.is_empty());
    assert_eq!(depth(&app), steps);
    assert_eq!(notice(ui), "");
}

#[test]
fn a_value_set_in_the_adjust_dialog_moves_the_handle_to_where_the_value_puts_it() {
    let app = slides_app();
    let ui = &app.ui;
    let round = insert(&app, NewShape::RoundRect);
    let before = with_slides(&app, |tab| tab.view.adjust_handle_points())[0];
    slide_item(ui, 140);
    assert!(ui.get_adj_open());
    ui.invoke_adj_edited(0, "40".into());
    ui.invoke_adj_accept();
    assert!(!ui.get_adj_open());
    let after = with_slides(&app, |tab| tab.view.adjust_handle_points())[0];
    assert!(after.0 > before.0 + 1.0, "{before:?} {after:?}");
    // 40 % of the shorter side from the left edge, on the top edge.
    let frame = shapes(&app)[round].frame;
    let side = frame.width.min(frame.height);
    let expected = with_slides(&app, |tab| {
        tab.view
            .screen_point(frame.x + (side as f64 * 0.4).round() as i64, frame.y)
    });
    assert!((after.0 - expected.0).abs() < 1.5, "{after:?} {expected:?}");
    assert!((after.1 - expected.1).abs() < 1.5, "{after:?} {expected:?}");
}

// --- Connectors ---

/// Two rectangles far apart and a line, none selected: the indexes of a, b
/// and the line.
fn two_boxes_and_a_line(app: &App) -> (usize, usize, usize) {
    let a = insert(app, NewShape::Rect);
    with_slides(app, |tab| tab.view.nudge(-3_000_000, 0));
    let b = insert(app, NewShape::Rect);
    with_slides(app, |tab| tab.view.nudge(3_000_000, 1_000_000));
    let line = insert(app, NewShape::Line);
    with_slides(app, |tab| tab.view.escape());
    refresh(app);
    (a, b, line)
}

fn site_point(app: &App, shape: usize, site: usize) -> (f32, f32) {
    let s = shapes(app)[shape].connection_sites()[site];
    emu(app, s.x, s.y)
}

fn end_point(app: &App, line: usize, end: usize) -> (f32, f32) {
    let p = shapes(app)[line].line_ends()[end];
    emu(app, p.0, p.1)
}

#[test]
fn a_connector_end_dragged_onto_a_site_is_glued_follows_its_shape_and_undoes() {
    let app = slides_app();
    let ui = &app.ui;
    let words = strings(&app);
    let (a, b, line) = two_boxes_and_a_line(&app);
    select(&app, &[line]);
    ui.invoke_focus_document();
    let steps = depth(&app);
    let b_uid = shapes(&app)[b].uid;
    // The end of the line, dragged near site 1 of b (its left side): snaps.
    let end = end_point(&app, line, 1);
    let target = site_point(&app, b, 1);
    press(ui, end);
    moved(ui, ((end.0 + target.0) / 2.0, (end.1 + target.1) / 2.0));
    moved(ui, (target.0 + 3.0, target.1 - 2.0));
    let sites = shapes(&app)[b].connection_sites().len();
    let said = i18n::fill(
        &i18n::fill(words.reshape_connect, "site", "2"),
        "count",
        &sites.to_string(),
    );
    assert_eq!(notice(ui), said);
    release(ui, (target.0 + 3.0, target.1 - 2.0));
    assert_eq!(notice(ui), "");
    assert_eq!(
        shapes(&app)[line].connections[1],
        Some(Connection {
            shape: b_uid,
            site: 1
        })
    );
    assert_eq!(depth(&app), steps + 1);
    // Moving b moves the end with it (a drag of b by its body).
    let before = shapes(&app)[line].line_ends()[1];
    let frame = shapes(&app)[b].frame;
    let grab = emu(
        &app,
        frame.x as f64 + frame.width as f64 * 0.15,
        frame.y as f64 + frame.height as f64 * 0.15,
    );
    press(ui, grab);
    moved(ui, (grab.0 - 20.0, grab.1 + 15.0));
    moved(ui, (grab.0 - 40.0, grab.1 + 30.0));
    release(ui, (grab.0 - 40.0, grab.1 + 30.0));
    let moved_frame = shapes(&app)[b].frame;
    assert_ne!(moved_frame, frame);
    let after = shapes(&app)[line].line_ends()[1];
    assert_ne!(after, before);
    let site = shapes(&app)[b].connection_sites()[1];
    assert!((after.0 - site.x).abs() < 8_000.0 && (after.1 - site.y).abs() < 8_000.0);
    assert!(shapes(&app)[line].connections[1].is_some());
    // Undo: the move, then the glue.
    ui.invoke_edit_undo();
    assert_eq!(shapes(&app)[b].frame, frame);
    assert_eq!(shapes(&app)[line].line_ends()[1], before);
    ui.invoke_edit_undo();
    assert_eq!(shapes(&app)[line].connections[1], None);
    assert_eq!(depth(&app), steps);
    let _ = a;
}

// --- Groups ---

#[test]
fn a_groups_frame_follows_a_moved_member_and_the_group_dissolves_with_one_member() {
    let app = slides_app();
    let ui = &app.ui;
    let words = strings(&app);
    let a = insert(&app, NewShape::Rect);
    with_slides(&app, |tab| tab.view.nudge(-2_000_000, 0));
    let b = insert(&app, NewShape::Rect);
    with_slides(&app, |tab| tab.view.nudge(2_000_000, 0));
    select(&app, &[a, b]);
    slide_item(ui, 100);
    assert_eq!(groups(&app).len(), 1);
    assert_eq!(status(ui), words.shape_group);
    let id = groups(&app)[0].id;
    let a_frame = shapes(&app)[a].frame;
    let b_frame = shapes(&app)[b].frame;
    // A member alone, moved with the arrow key: the frame grows to hold it.
    with_slides(&app, |tab| tab.view.select_shape(b));
    refresh(&app);
    ui.invoke_focus_document();
    key(ui, Key::RightArrow);
    key(ui, Key::RightArrow);
    let moved_b = shapes(&app)[b].frame;
    assert_eq!(moved_b.x, b_frame.x + 2 * 76_200);
    assert_eq!(shapes(&app)[a].frame, a_frame);
    let group = groups(&app).into_iter().find(|g| g.id == id).unwrap();
    assert_eq!(group.pose.frame.x, a_frame.x.min(moved_b.x));
    assert_eq!(
        group.pose.frame.x + group.pose.frame.width,
        (a_frame.x + a_frame.width).max(moved_b.x + moved_b.width)
    );
    // Delete one member of the two: the group goes, the other stays loose.
    let size = shapes(&app).len();
    key(ui, Key::Delete);
    assert_eq!(shapes(&app).len(), size - 1);
    assert!(groups(&app).is_empty());
    assert_ne!(status(ui), words.shape_group);
    with_slides(&app, |tab| tab.view.select_shape(a));
    refresh(&app);
    assert_eq!(status(ui), words.menu_shape);
    assert_eq!(shapes(&app)[a].group, None);
    ui.invoke_edit_undo();
    assert_eq!(groups(&app).len(), 1);
}
