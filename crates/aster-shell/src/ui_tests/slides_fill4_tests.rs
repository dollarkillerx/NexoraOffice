//! UI tests of the fourth batch of fills, shadows, arrowheads and guides of a
//! presentation in the window: the gradient dialog of every kind, picture
//! fills, the Shadow menu and its dialog, the width and length of arrowheads,
//! Smart Guides and drawing guides (menu, Alt while dragging, the status bar
//! while a guide is dragged), and the small leftovers of that batch that show
//! in the window (a held format in the toolbar, Distribute with two shapes,
//! an empty new text box). Every command is driven through the window's
//! callbacks and the presentation and the menu state are checked.

use super::*;
use crate::{slides_fill, slides_ui};
use aster_slides::{Fill, FocusPlace, Gradient, GradientKind, PictureMode, ShadowPreset, Shape};
use slint::Model;

fn slide_item(ui: &AppWindow, item: i32) {
    ui.invoke_slide_command(item);
    ui.invoke_menu_marks();
}

fn choose(ui: &AppWindow, code: i32) {
    ui.invoke_format(code);
    ui.invoke_menu_marks();
}

fn more(ui: &AppWindow) -> FillText<'_> {
    ui.global::<FillText>()
}

fn fill_strings(app: &App) -> &'static aster_shell::i18n_fill::FillStrings {
    app.shell.borrow().language.fill_strings()
}

fn shapes(app: &App) -> Vec<Shape> {
    with_slides(app, |tab| {
        tab.view.presentation().slides[tab.view.current()]
            .shapes
            .clone()
    })
}

fn selected_shape(app: &App) -> Shape {
    let index = with_slides(app, |tab| tab.view.selection().shapes()[0]);
    shapes(app)[index].clone()
}

fn undo(ui: &AppWindow) {
    ui.invoke_edit_undo();
}

fn refresh(app: &App) {
    let mut shell = app.shell.borrow_mut();
    slides_ui::after_change(&app.ui, &mut shell);
}

fn tab_id(app: &App) -> aster_shell::tabs::TabId {
    app.shell.borrow().tabs.active_id().expect("a tab")
}

/// Three rectangles far apart on the slide (none selected); their indexes.
fn three_shapes(app: &App) -> [usize; 3] {
    for (dx, dy) in [(-3_000_000, -1_500_000), (0, 0), (3_000_000, 1_500_000)] {
        choose(&app.ui, 145);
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

fn gradient_of(shape: &Shape) -> Gradient {
    match &shape.fill {
        Some(Fill::Gradient(g)) => g.clone(),
        other => panic!("a gradient fill, not {other:?}"),
    }
}

// --- Gradients of every kind ---

#[test]
fn the_gradient_dialog_makes_a_radial_gradient_of_ten_stops_in_one_undo_step() {
    let app = slides_app();
    let ui = &app.ui;
    choose(ui, 145);
    let solid = selected_shape(&app).fill;
    slide_item(ui, 110);
    assert!(ui.get_grad_open());
    // A plain fill: a linear gradient from its colour, nothing said about
    // differing shapes.
    assert_eq!(more(ui).get_grad_kind(), 0);
    assert_eq!(more(ui).get_grad_note().as_str(), "");
    assert_eq!(more(ui).get_grad_rotate(), 1);
    // Radial, the focus at the bottom left, not turning with the shape.
    more(ui).invoke_grad_kind_chosen(1);
    assert_eq!(more(ui).get_grad_kind(), 1);
    more(ui).invoke_grad_focus_chosen(3);
    assert_eq!(more(ui).get_grad_focus(), 3);
    more(ui).set_grad_rotate(0);
    more(ui).invoke_grad_toggled();
    // Up to ten stops.
    for _ in 0..8 {
        ui.invoke_grad_add();
    }
    assert_eq!(ui.get_grad_rows().row_count(), 10);
    assert!(!ui.get_grad_can_add());
    // The first stop half clear.
    ui.invoke_grad_edited(0, 2, "50".into());
    ui.invoke_grad_accept();
    assert!(!ui.get_grad_open());
    let g = gradient_of(&selected_shape(&app));
    assert_eq!(g.kind(), GradientKind::Radial);
    assert_eq!(FocusPlace::of(g.focus), Some(FocusPlace::BottomLeft));
    assert!(!g.rotate_with_shape);
    assert_eq!(g.stops.len(), 10);
    assert_eq!(g.stops[0].1[3], 128);
    assert_eq!(g.stops[9].1[3], 255);
    // The menu's mark follows.
    assert!(more(ui).get_m_grad() && !more(ui).get_m_pic());
    // One step of undo.
    undo(ui);
    assert_eq!(selected_shape(&app).fill, solid);
    assert!(!more(ui).get_m_grad());
    // Reopened on the shape it has now: its kind, focus and ten stops.
    ui.invoke_edit_redo();
    slide_item(ui, 110);
    assert_eq!(ui.get_grad_rows().row_count(), 10);
    assert_eq!(more(ui).get_grad_kind(), 1);
    assert_eq!(more(ui).get_grad_focus(), 3);
    assert_eq!(more(ui).get_grad_rotate(), 0);
    ui.invoke_grad_cancel();
    assert!(!ui.get_grad_open());
}

#[test]
fn a_wrong_transparency_of_a_stop_is_said_and_the_dialog_stays() {
    let app = slides_app();
    let ui = &app.ui;
    choose(ui, 145);
    slide_item(ui, 110);
    ui.invoke_grad_edited(1, 2, "101".into());
    ui.invoke_grad_accept();
    assert!(ui.get_grad_open());
    let said = ui.get_grad_problem().to_string();
    assert!(
        said.contains(fill_strings(&app).grad_err_transparency),
        "{said}"
    );
    ui.invoke_grad_edited(1, 2, "20".into());
    assert_eq!(ui.get_grad_problem().as_str(), "");
    ui.invoke_grad_accept();
    assert!(!ui.get_grad_open());
    assert_eq!(gradient_of(&selected_shape(&app)).stops[1].1[3], 204);
}

#[test]
fn changing_only_the_angle_leaves_every_stop_exactly_as_it_was() {
    let app = slides_app();
    let ui = &app.ui;
    choose(ui, 145);
    // A third, an alpha of 77 and an angle that is not whole: texts that
    // round must not move the values (the saver keeps a stop's scheme colour
    // only while its colour is the one it had).
    let wanted = Gradient::linear(
        vec![
            (0.0, [1, 2, 3, 255]),
            (1.0 / 3.0, [4, 5, 6, 77]),
            (1.0, [7, 8, 9, 255]),
        ],
        12.34,
    );
    assert!(with_slides(&app, |tab| tab.view.set_fill_gradient(&wanted)));
    refresh(&app);
    let before = gradient_of(&selected_shape(&app));
    slide_item(ui, 110);
    ui.set_grad_angle("20".into());
    ui.invoke_grad_angle_edited();
    ui.invoke_grad_accept();
    let after = gradient_of(&selected_shape(&app));
    assert_eq!(after.angle, 20.0);
    assert_eq!(after.stops, before.stops);
    assert_eq!(after.focus, before.focus);
    // Without any change the dialog's OK changes nothing at all.
    slide_item(ui, 110);
    ui.invoke_grad_accept();
    assert_eq!(gradient_of(&selected_shape(&app)), after);
}

#[test]
fn shapes_with_different_gradients_open_the_dialog_with_the_first_ones_and_say_so() {
    let app = slides_app();
    let ui = &app.ui;
    let [a, b, _] = three_shapes(&app);
    select(&app, &[a]);
    let one = Gradient::linear(vec![(0.0, [9, 0, 0, 255]), (1.0, [0, 9, 0, 255])], 10.0);
    assert!(with_slides(&app, |tab| tab.view.set_fill_gradient(&one)));
    select(&app, &[b]);
    let two = Gradient::linear(vec![(0.0, [0, 0, 9, 255]), (1.0, [9, 9, 9, 255])], 80.0);
    assert!(with_slides(&app, |tab| tab.view.set_fill_gradient(&two)));
    select(&app, &[a, b]);
    slide_item(ui, 110);
    assert!(ui.get_grad_open());
    assert_eq!(
        more(ui).get_grad_note().as_str(),
        app.shell.borrow().language.fill_strings().grad_differs
    );
    assert_eq!(ui.get_grad_angle().as_str(), "10");
    assert_eq!(
        ui.get_grad_rows().row_data(0).unwrap().hex.as_str(),
        "090000"
    );
    // OK gives both the first one's gradient.
    ui.invoke_grad_accept();
    assert_eq!(gradient_of(&shapes(&app)[b]), gradient_of(&shapes(&app)[a]));
    // Agreeing shapes: no note.
    slide_item(ui, 110);
    assert_eq!(more(ui).get_grad_note().as_str(), "");
    ui.invoke_grad_cancel();
}

#[test]
fn the_gradient_of_table_cells_and_of_the_background_is_set_through_the_same_dialog() {
    let app = slides_app();
    let ui = &app.ui;
    // The background dialog: its gradient part offers the full dialog.
    slide_item(ui, 300);
    let form = ui.global::<DeckForm>();
    assert_eq!(form.get_open(), 1);
    form.set_bg_mode(2);
    more(ui).invoke_background_gradient();
    assert!(ui.get_grad_open());
    more(ui).invoke_grad_kind_chosen(2);
    ui.invoke_grad_add();
    ui.invoke_grad_accept();
    assert!(!ui.get_grad_open());
    // The background dialog is still there and keeps the choice for Apply.
    assert_eq!(form.get_open(), 1);
    form.invoke_accept(0);
    assert_eq!(form.get_open(), 0);
    let background = with_slides(&app, |tab| {
        tab.view.presentation().slides[tab.view.current()]
            .background
            .clone()
    });
    let Some(Fill::Gradient(g)) = background else {
        panic!("a gradient background, got {background:?}");
    };
    assert_eq!(g.kind(), GradientKind::Rectangular);
    assert_eq!(g.stops.len(), 3);
    // Cancel in the full dialog changes nothing in the background dialog.
    slide_item(ui, 300);
    form.set_bg_mode(2);
    more(ui).invoke_background_gradient();
    assert!(ui.get_grad_open());
    ui.invoke_grad_cancel();
    assert!(!ui.get_grad_open());
    assert_eq!(form.get_open(), 1);
    form.invoke_cancel();
}

#[test]
fn the_background_dialog_takes_the_keyboard_back_when_a_dialog_over_it_closes() {
    let app = slides_app();
    let ui = &app.ui;
    let form = ui.global::<DeckForm>();
    let settle = || {
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(100));
        slint::platform::update_timers_and_animations();
    };
    // The gradient dialog over it, cancelled with its button or with Escape.
    for by_key in [false, true] {
        slide_item(ui, 300);
        form.set_bg_mode(2);
        settle();
        more(ui).invoke_background_gradient();
        assert!(ui.get_grad_open());
        settle();
        if by_key {
            key(ui, Key::Escape);
        } else {
            ui.invoke_grad_cancel();
        }
        assert!(!ui.get_grad_open());
        settle();
        // Escape now closes the background dialog without a click.
        assert_eq!(form.get_open(), 1);
        key(ui, Key::Escape);
        assert_eq!(form.get_open(), 0, "Escape (by key: {by_key})");
    }
    // The colour dialog over it, cancelled: the same.
    slide_item(ui, 300);
    form.set_bg_mode(1);
    settle();
    form.invoke_action(1);
    assert!(ui.get_colour_open());
    settle();
    ui.invoke_colour_cancel();
    settle();
    assert_eq!(form.get_open(), 1);
    key(ui, Key::Escape);
    assert_eq!(form.get_open(), 0);
}

// --- Picture fills ---

#[test]
fn a_picture_fill_is_chosen_tiled_made_clear_and_refused_when_it_cannot_be_read() {
    let app = slides_app();
    let ui = &app.ui;
    choose(ui, 145);
    assert!(more(ui).get_can_picture());
    assert!(!more(ui).get_can_pic_opts());
    let id = tab_id(&app);
    let before = selected_shape(&app).fill;
    // Unreadable: said in the status bar, nothing changes.
    for bytes in [Some(b"not a picture".to_vec()), None] {
        let mut shell = app.shell.borrow_mut();
        slides_fill::fill_picture_chosen(ui, &mut shell, id, bytes);
        drop(shell);
        assert_eq!(
            ui.get_status_note().as_str(),
            fill_strings(&app).pic_fill_unreadable
        );
        assert_eq!(selected_shape(&app).fill, before);
    }
    // Too large.
    {
        let mut shell = app.shell.borrow_mut();
        slides_fill::fill_picture_chosen(ui, &mut shell, id, Some(vec![0; 33 * 1024 * 1024]));
    }
    assert_eq!(
        ui.get_status_note().as_str(),
        fill_strings(&app).pic_fill_large
    );
    // A PNG fills the shape.
    {
        let mut shell = app.shell.borrow_mut();
        let png = super::slides_deck_tests::png(8, 6, [10, 120, 200]);
        slides_fill::fill_picture_chosen(ui, &mut shell, id, Some(png));
    }
    ui.invoke_menu_marks();
    let Some(Fill::Picture(picture)) = selected_shape(&app).fill else {
        panic!("a picture fill");
    };
    assert!(matches!(picture.mode, PictureMode::Stretch { .. }));
    assert!(more(ui).get_m_pic() && more(ui).get_m_stretch() && !more(ui).get_m_tile());
    assert!(!more(ui).get_m_grad());
    assert!(more(ui).get_can_pic_opts());
    // Tile, then stretch again; one undo step each.
    slide_item(ui, 502);
    let Some(Fill::Picture(picture)) = selected_shape(&app).fill else {
        panic!("a picture fill");
    };
    assert!(matches!(picture.mode, PictureMode::Tile(_)));
    assert!(more(ui).get_m_tile() && !more(ui).get_m_stretch());
    slide_item(ui, 501);
    assert!(more(ui).get_m_stretch());
    undo(ui);
    ui.invoke_menu_marks();
    assert!(more(ui).get_m_tile());
    // The transparency items work on a picture fill and their mark follows.
    slide_item(ui, 114);
    assert_eq!(ui.get_slide_falpha(), 3);
    assert!(ui.get_mark_falpha_3());
    let Some(Fill::Picture(picture)) = selected_shape(&app).fill else {
        panic!("a picture fill");
    };
    assert!((picture.alpha - 0.5).abs() < 0.01, "{}", picture.alpha);
}

#[test]
fn a_line_takes_no_picture_fill() {
    let app = slides_app();
    let ui = &app.ui;
    // The line of the shape menu.
    choose(ui, 150);
    assert!(!more(ui).get_can_picture());
    let before = shapes(&app);
    let id = tab_id(&app);
    {
        let mut shell = app.shell.borrow_mut();
        let png = super::slides_deck_tests::png(4, 4, [1, 2, 3]);
        slides_fill::fill_picture_chosen(ui, &mut shell, id, Some(png));
    }
    assert_eq!(shapes(&app), before);
    slide_item(ui, 500);
    assert_eq!(shapes(&app), before);
}

// --- Shadows ---

#[test]
fn the_shadow_menu_sets_the_nine_presets_and_none_with_a_mark_each() {
    let app = slides_app();
    let ui = &app.ui;
    assert!(!more(ui).get_can_shadow());
    choose(ui, 145);
    assert!(more(ui).get_can_shadow());
    assert!(more(ui).get_m_sh_none());
    for (i, preset) in ShadowPreset::ALL.into_iter().enumerate() {
        slide_item(ui, 506 + i as i32);
        assert_eq!(selected_shape(&app).shadow, Some(preset.shadow()), "{i}");
        let marks = [
            more(ui).get_m_sh_0(),
            more(ui).get_m_sh_1(),
            more(ui).get_m_sh_2(),
            more(ui).get_m_sh_3(),
            more(ui).get_m_sh_4(),
            more(ui).get_m_sh_5(),
            more(ui).get_m_sh_6(),
            more(ui).get_m_sh_7(),
            more(ui).get_m_sh_8(),
        ];
        assert_eq!(marks.iter().filter(|m| **m).count(), 1, "{i}: {marks:?}");
        assert!(marks[i]);
        assert!(!more(ui).get_m_sh_none());
    }
    slide_item(ui, 505);
    assert_eq!(selected_shape(&app).shadow, None);
    assert!(more(ui).get_m_sh_none() && !more(ui).get_m_sh_0());
    // One step each.
    undo(ui);
    assert!(selected_shape(&app).shadow.is_some());
    assert!(more(ui).get_m_sh_8());
}

#[test]
fn the_shadow_dialog_opens_with_the_shadow_checks_its_values_and_is_one_step() {
    let app = slides_app();
    let ui = &app.ui;
    choose(ui, 145);
    // No shadow: the bottom-right preset's values.
    slide_item(ui, 515);
    assert!(more(ui).get_shadow_open());
    assert_eq!(more(ui).get_sh_colour().as_str(), "000000");
    assert_eq!(more(ui).get_sh_transp().as_str(), "60");
    assert_eq!(more(ui).get_sh_blur().as_str(), "4");
    assert_eq!(more(ui).get_sh_dist().as_str(), "3");
    assert_eq!(more(ui).get_sh_angle().as_str(), "45");
    assert_eq!(more(ui).get_sh_note().as_str(), "");
    // A wrong blur is said and the dialog stays.
    more(ui).set_sh_blur("500".into());
    more(ui).invoke_shadow_edited();
    more(ui).invoke_shadow_accept();
    assert!(more(ui).get_shadow_open());
    assert_eq!(
        more(ui).get_sh_problem().as_str(),
        fill_strings(&app).shadow_err_blur
    );
    assert_eq!(selected_shape(&app).shadow, None);
    // The values: colour, blur 6.5 pt, distance 10 pt, angle 90, turning.
    more(ui).set_sh_colour("FF0000".into());
    more(ui).set_sh_transp("25".into());
    more(ui).set_sh_blur("6.5".into());
    more(ui).set_sh_dist("10".into());
    more(ui).set_sh_angle("90".into());
    more(ui).set_sh_rotate(1);
    more(ui).invoke_shadow_edited();
    assert_eq!(more(ui).get_sh_problem().as_str(), "");
    more(ui).invoke_shadow_accept();
    assert!(!more(ui).get_shadow_open());
    let shadow = selected_shape(&app).shadow.expect("a shadow");
    assert_eq!(shadow.color, [255, 0, 0, 191]);
    assert_eq!(shadow.blur, 82_550);
    assert_eq!(shadow.distance, 127_000);
    assert_eq!(shadow.direction, 90.0);
    assert!(shadow.rotate_with_shape);
    // The shadow is no preset: no mark.
    assert!(!more(ui).get_m_sh_none() && !more(ui).get_m_sh_1());
    // One undo step, and the dialog opens with the shadow the shape has.
    slide_item(ui, 515);
    assert_eq!(more(ui).get_sh_colour().as_str(), "FF0000");
    assert_eq!(more(ui).get_sh_blur().as_str(), "6.5");
    ui.invoke_menu_marks();
    more(ui).invoke_shadow_cancel();
    assert!(!more(ui).get_shadow_open());
    assert_eq!(selected_shape(&app).shadow, Some(shadow));
    undo(ui);
    assert_eq!(selected_shape(&app).shadow, None);
}

#[test]
fn shapes_with_different_shadows_open_the_dialog_with_the_first_ones_and_say_so() {
    let app = slides_app();
    let ui = &app.ui;
    let [a, b, _] = three_shapes(&app);
    select(&app, &[a]);
    slide_item(ui, 507);
    select(&app, &[b]);
    slide_item(ui, 511);
    select(&app, &[a, b]);
    // None of the marks while they differ.
    assert!(!more(ui).get_m_sh_none() && !more(ui).get_m_sh_1() && !more(ui).get_m_sh_5());
    slide_item(ui, 515);
    assert!(more(ui).get_shadow_open());
    assert_eq!(
        more(ui).get_sh_note().as_str(),
        fill_strings(&app).shadow_differs
    );
    // The first one's: offset bottom, straight down.
    assert_eq!(more(ui).get_sh_angle().as_str(), "90");
    more(ui).invoke_shadow_accept();
    assert_eq!(shapes(&app)[a].shadow, shapes(&app)[b].shadow);
}

#[test]
fn a_shadow_dialog_is_closed_by_a_menu_command_behind_it() {
    let app = slides_app();
    let ui = &app.ui;
    choose(ui, 145);
    slide_item(ui, 515);
    assert!(more(ui).get_shadow_open());
    assert!(slides_dialogs::any_open(ui, &app.shell.borrow()));
    slide_item(ui, 506);
    assert!(!more(ui).get_shadow_open());
    assert!(!slides_dialogs::any_open(ui, &app.shell.borrow()));
}

#[test]
fn the_new_items_do_nothing_in_a_word_tab() {
    let app = app_opening(DocKind::Writer);
    let ui = &app.ui;
    assert_ne!(ui.get_viewer(), 2);
    ui.invoke_menu_marks();
    let f = more(ui);
    assert!(!f.get_can_shadow() && !f.get_can_picture() && !f.get_can_view());
    assert!(!f.get_can_guide_add() && !f.get_can_awidth());
    for item in [
        500, 501, 502, 505, 506, 515, 520, 531, 540, 541, 542, 543, 544,
    ] {
        ui.invoke_slide_command(item);
    }
    assert!(!f.get_shadow_open() && !ui.get_grad_open());
    assert!(!f.get_m_smart() && !f.get_m_guides() && !f.get_m_grad() && !f.get_m_sh_0());
}

// --- Arrowheads ---

#[test]
fn the_width_and_the_length_of_each_arrowhead_are_set_apart_with_marks() {
    let app = slides_app();
    let ui = &app.ui;
    choose(ui, 145);
    assert!(!more(ui).get_can_awidth());
    // The arrow: a head at its end only, medium.
    choose(ui, 151);
    assert!(more(ui).get_can_awidth());
    assert!(more(ui).get_m_awe_1() && more(ui).get_m_ale_1());
    assert!(!more(ui).get_m_aws_0() && !more(ui).get_m_aws_1() && !more(ui).get_m_aws_2());
    // The end's width large (526 + 2), its length small (529).
    slide_item(ui, 528);
    slide_item(ui, 529);
    let tail = selected_shape(&app).line.unwrap().tail.unwrap();
    assert_eq!(
        (tail.width, tail.length),
        (
            aster_slides::ArrowSize::Large,
            aster_slides::ArrowSize::Small
        )
    );
    assert!(more(ui).get_m_awe_2() && more(ui).get_m_ale_0());
    // Width and length differ: batch 3's size items show no mark; they still
    // set both.
    assert_eq!(ui.get_slide_esize(), -1);
    slide_item(ui, 134);
    let tail = selected_shape(&app).line.unwrap().tail.unwrap();
    assert_eq!(
        (tail.width, tail.length),
        (
            aster_slides::ArrowSize::Medium,
            aster_slides::ArrowSize::Medium
        )
    );
    assert!(ui.get_mark_esize_1() && more(ui).get_m_awe_1() && more(ui).get_m_ale_1());
    // A start that has no arrowhead changes nothing; with one, its length.
    let before = shapes(&app);
    slide_item(ui, 520);
    slide_item(ui, 523);
    assert_eq!(shapes(&app), before);
    choose(ui, 312);
    slide_item(ui, 525);
    let head = selected_shape(&app).line.unwrap().head.unwrap();
    assert_eq!(head.length, aster_slides::ArrowSize::Large);
    assert_eq!(head.width, aster_slides::ArrowSize::Medium);
    assert!(more(ui).get_m_als_2() && more(ui).get_m_aws_1());
    // One undo step for each change.
    undo(ui);
    assert!(more(ui).get_m_als_1());
}

// --- Guides and snapping ---

#[test]
fn the_view_menu_adds_shows_hides_and_clears_guides_and_remembers_smart_guides() {
    let app = slides_app();
    let ui = &app.ui;
    let guides = |app: &App| with_slides(app, |tab| tab.view.presentation().guides.len());
    assert!(more(ui).get_can_view() && more(ui).get_can_guide_add());
    assert!(!more(ui).get_can_guide_clear());
    assert!(more(ui).get_m_smart() && !more(ui).get_m_guides());
    slide_item(ui, 542);
    assert_eq!(guides(&app), 1);
    // Adding one shows the guides.
    assert!(more(ui).get_m_guides() && more(ui).get_can_guide_clear());
    slide_item(ui, 543);
    assert_eq!(guides(&app), 2);
    // Hide and show: no change to the file.
    slide_item(ui, 541);
    assert!(!more(ui).get_m_guides());
    assert!(!with_slides(&app, |tab| tab.view.guides_shown()));
    assert_eq!(guides(&app), 2);
    slide_item(ui, 541);
    assert!(more(ui).get_m_guides());
    // Clear, one undo step.
    slide_item(ui, 544);
    assert_eq!(guides(&app), 0);
    assert!(!more(ui).get_can_guide_clear());
    undo(ui);
    assert_eq!(guides(&app), 2);
    // Smart guides: off, kept in the settings, given to a new presentation.
    slide_item(ui, 540);
    assert!(!more(ui).get_m_smart());
    assert!(!with_slides(&app, |tab| tab.view.smart_guides()));
    assert_eq!(app.shell.borrow().settings.smart_guides, Some(false));
    app.shell.borrow_mut().open_untitled(DocKind::Slides);
    assert!(!with_slides(&app, |tab| tab.view.smart_guides()));
    slide_item(ui, 540);
    assert!(with_slides(&app, |tab| tab.view.smart_guides()));
    assert_eq!(app.shell.borrow().settings.smart_guides, Some(true));
}

#[test]
fn guide_items_are_refused_while_the_input_method_composes() {
    let app = slides_app();
    let ui = &app.ui;
    // A caret in the title, a composition open.
    let title = on_slide(&app, 6_096_000, 2_316_000);
    click_at(ui, title);
    {
        let mut shell = app.shell.borrow_mut();
        slides_ui::ime(
            ui,
            &mut shell,
            aster_surface::ImeEvent::Preedit {
                text: "ni".into(),
                cursor: Some((2, 2)),
            },
        );
    }
    assert!(with_slides(&app, |tab| tab.view.is_composing()));
    let before = with_slides(&app, |tab| tab.view.presentation().guides.len());
    for item in [506, 515, 520, 540, 541, 542, 543, 544, 500] {
        ui.invoke_slide_command(item);
    }
    assert_eq!(
        with_slides(&app, |tab| tab.view.presentation().guides.len()),
        before
    );
    assert!(!more(ui).get_shadow_open());
    assert!(with_slides(&app, |tab| tab.view.smart_guides()));
}

/// Drag with the left button through `to` (window coordinates) from `from`;
/// `alt` holds Alt from after the press until the release (as a person does:
/// before it the key state of the first move would not be in place).
fn drag_holding(app: &App, from: (f32, f32), to: &[(f32, f32)], alt: bool) {
    let window = app.ui.window();
    let at = |(x, y): (f32, f32)| LogicalPosition::new(x, y);
    window.dispatch_event(WindowEvent::PointerMoved { position: at(from) });
    window.dispatch_event(WindowEvent::PointerPressed {
        position: at(from),
        button: PointerEventButton::Left,
    });
    if alt {
        window.dispatch_event(WindowEvent::KeyPressed {
            text: slint::SharedString::from(Key::Alt),
        });
    }
    for &point in to {
        window.dispatch_event(WindowEvent::PointerMoved {
            position: at(point),
        });
    }
    window.dispatch_event(WindowEvent::PointerReleased {
        position: at(*to.last().unwrap()),
        button: PointerEventButton::Left,
    });
    if alt {
        window.dispatch_event(WindowEvent::KeyReleased {
            text: slint::SharedString::from(Key::Alt),
        });
    }
}

/// Drag shape `a` so that its right edge ends a little right of the left edge
/// of shape `b` (20 000 EMU, a pixel or two); the frame it ends with.
fn drag_next_to(app: &App, a: usize, b: usize, alt: bool) -> aster_slides::Frame {
    let fa = shapes(app)[a].frame;
    let fb = shapes(app)[b].frame;
    let dx = fb.x - (fa.x + fa.width) + 20_000;
    let from = on_slide(app, fa.x + fa.width / 2, fa.y + fa.height / 2);
    let to = on_slide(app, fa.x + fa.width / 2 + dx, fa.y + fa.height / 2);
    let steps: Vec<(f32, f32)> = (1..=4)
        .map(|i| {
            (
                from.0 + (to.0 - from.0) * i as f32 / 4.0,
                from.1 + (to.1 - from.1) * i as f32 / 4.0,
            )
        })
        .collect();
    drag_holding(app, from, &steps, alt);
    shapes(app)[a].frame
}

#[test]
fn a_drag_snaps_to_another_shape() {
    let app = slides_app();
    let [a, b, _] = three_shapes(&app);
    let fb = shapes(&app)[b].frame;
    let frame = drag_next_to(&app, a, b, false);
    // The right edge is exactly on the left edge of the other shape.
    assert_eq!(frame.x + frame.width, fb.x);
}

#[test]
fn an_alt_drag_does_not_snap() {
    let app = slides_app();
    let [a, b, _] = three_shapes(&app);
    let fb = shapes(&app)[b].frame;
    let frame = drag_next_to(&app, a, b, true);
    // Alt held: the edge is where the pointer put it, a pixel or two off.
    let off = (frame.x + frame.width - fb.x).abs();
    assert!(off > 0 && off < 80_000, "{off}");
}

#[test]
fn a_drag_with_smart_guides_off_does_not_snap() {
    let app = slides_app();
    let [a, b, _] = three_shapes(&app);
    slide_item(&app.ui, 540);
    let fb = shapes(&app)[b].frame;
    let frame = drag_next_to(&app, a, b, false);
    assert_ne!(frame.x + frame.width, fb.x);
}

#[test]
fn a_guide_is_dragged_with_its_place_in_the_status_bar_and_deleted_off_the_slide() {
    let app = slides_app();
    let ui = &app.ui;
    let guides = |app: &App| with_slides(app, |tab| tab.view.presentation().guides.clone());
    slide_item(ui, 542);
    assert_eq!(guides(&app).len(), 1);
    let (w, h) = with_slides(&app, |tab| tab.view.presentation().size);
    // On the guide, near the bottom of the slide: no shape there.
    let on = on_slide(&app, w / 2, h - 400_000);
    let window = ui.window();
    let at = |(x, y): (f32, f32)| LogicalPosition::new(x, y);
    window.dispatch_event(WindowEvent::PointerMoved { position: at(on) });
    // The cursor over it is the one for a guide.
    assert_eq!(ui.get_slide_cursor(), 3);
    window.dispatch_event(WindowEvent::PointerPressed {
        position: at(on),
        button: PointerEventButton::Left,
    });
    // One centimetre to the right: the status bar says where it is.
    let to = on_slide(&app, w / 2 + 360_000, h - 400_000);
    window.dispatch_event(WindowEvent::PointerMoved { position: at(to) });
    window.dispatch_event(WindowEvent::PointerMoved { position: at(to) });
    let drag = with_slides(&app, |tab| tab.view.guide_drag()).expect("a guide is dragged");
    assert!(!drag.deleting);
    let note = ui.get_status_note().to_string();
    let cm = format!("{:.2}", drag.position as f64 / 360_000.0);
    assert!(note.contains(cm.trim_end_matches('0')), "{note} / {cm}");
    assert!(note.contains(&fill_strings(&app).guide_status_v.replace("{p}", "")[..3]));
    // Off the slide: it says that letting go deletes it.
    let off = (-400.0, to.1);
    window.dispatch_event(WindowEvent::PointerMoved { position: at(off) });
    window.dispatch_event(WindowEvent::PointerMoved { position: at(off) });
    assert_eq!(
        ui.get_status_note().as_str(),
        fill_strings(&app).guide_status_delete
    );
    window.dispatch_event(WindowEvent::PointerReleased {
        position: at(off),
        button: PointerEventButton::Left,
    });
    assert_eq!(guides(&app).len(), 0);
    assert_eq!(ui.get_status_note().as_str(), "");
    // Undo brings it back.
    undo(ui);
    assert_eq!(guides(&app).len(), 1);
}

// --- The leftovers that show in the window ---

#[test]
fn a_held_format_shows_in_the_toolbar_and_the_next_typed_text_takes_it() {
    let app = slides_app();
    let ui = &app.ui;
    let title = on_slide(&app, 6_096_000, 2_316_000);
    click_at(ui, title);
    type_text(ui, "ab ");
    // The caret is after the space: Cmd+B holds bold for what comes.
    command(ui, "b");
    let look = with_slides(&app, |tab| tab.view.look().unwrap());
    assert!(look.bold, "{look:?}");
    let items = ui.get_toolbar_items();
    let bold = (0..items.row_count())
        .filter_map(|i| items.row_data(i))
        .find(|item| item.command == Command::Bold.id())
        .unwrap();
    assert!(bold.active, "the Bold button looks pressed");
    type_text(ui, "x");
    let runs = with_slides(&app, |tab| {
        let slide = &tab.view.presentation().slides[tab.view.current()];
        slide.shapes[0].text.as_ref().unwrap().paragraphs[0]
            .runs
            .iter()
            .map(|r| (r.text.clone(), r.bold))
            .collect::<Vec<_>>()
    });
    let text: String = runs.iter().map(|(t, _)| t.as_str()).collect();
    assert_eq!(text, "ab x");
    assert!(runs.iter().any(|(t, bold)| *bold && t.contains('x')));
    assert!(runs.iter().all(|(t, bold)| !*bold || !t.contains('a')));
}

#[test]
fn distribute_needs_three_shapes() {
    let app = slides_app();
    let ui = &app.ui;
    let [a, b, c] = three_shapes(&app);
    select(&app, &[a, b]);
    assert!(!ui.get_slide_can_distribute());
    select(&app, &[a, b, c]);
    assert!(ui.get_slide_can_distribute());
}

#[test]
fn an_empty_new_text_box_goes_on_a_click_elsewhere_and_leaves_nothing_to_undo() {
    let app = slides_app();
    let ui = &app.ui;
    let before = shapes(&app).len();
    let could_undo = ui.get_can_undo();
    {
        let mut shell = app.shell.borrow_mut();
        assert!(shell.run(Command::InsertTextBox));
    }
    refresh(&app);
    assert_eq!(shapes(&app).len(), before + 1);
    // A click on an empty place of the slide.
    let corner = on_slide(&app, 300_000, 6_400_000);
    click_at(ui, corner);
    assert_eq!(shapes(&app).len(), before);
    assert_eq!(ui.get_can_undo(), could_undo);
    // Nothing to redo either: the next undo is not the box's.
    assert!(!with_slides(&app, |tab| tab.view.can_redo()));
}
