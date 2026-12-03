//! UI tests of the paragraph Borders and Shading dialog (Format menu code
//! 144): its state from the paragraphs, mixed states, the presets, each
//! error text, undo, tracking, and the input method rule.

use super::*;
use aster_shell::para_border_form::error_message;
use aster_surface::doc_view::{
    ParaBorderError, ParaLineStyle, ParaShadingState, ParaSide, ParaSideState,
};

fn revision(app: &App) -> u64 {
    with_doc(app, |tab| tab.view.revision())
}

fn select_all(app: &App) {
    with_doc(app, |tab| tab.view.select_all());
    writer_ui::after_move(&app.ui, &mut app.shell.borrow_mut());
}

/// Two paragraphs "a" and "b", everything selected.
fn two_paragraphs(app: &App) {
    new_writer(app);
    type_text(&app.ui, "a");
    key(&app.ui, Key::Return);
    type_text(&app.ui, "b");
    select_all(app);
}

fn side(app: &App, side: ParaSide) -> ParaSideState {
    with_doc(app, |tab| tab.view.paragraph_borders().side(side))
}

#[test]
fn the_dialog_opens_on_what_the_paragraph_has_and_sets_a_box_in_one_undo_step() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    type_text(ui, "ab");
    assert!(ui.get_doc_can_para_borders());
    ui.invoke_format(144);
    assert!(ui.get_pb_open());
    // No lines: every box is off, the preset is "none", a new line's
    // attributes are offered.
    assert_eq!(
        [
            ui.get_pb_left(),
            ui.get_pb_top(),
            ui.get_pb_right(),
            ui.get_pb_bottom(),
            ui.get_pb_between()
        ],
        [0; 5]
    );
    assert_eq!(ui.get_pb_preset(), 0);
    assert_eq!(ui.get_pb_width().as_str(), "0.5");
    assert_eq!(ui.get_pb_distance().as_str(), "1");
    assert_eq!(ui.get_pb_shading(), 0);
    // The box preset turns the four outer sides on and says so.
    ui.invoke_pb_preset_chosen(1);
    assert_eq!(ui.get_pb_preset(), 1);
    assert_eq!(
        [
            ui.get_pb_left(),
            ui.get_pb_top(),
            ui.get_pb_right(),
            ui.get_pb_bottom()
        ],
        [1; 4]
    );
    assert_eq!(ui.get_pb_between(), 0);
    ui.set_pb_style(1);
    ui.set_pb_width("2".into());
    ui.set_pb_distance("4".into());
    ui.set_pb_color("1F4E79".into());
    ui.set_pb_shading(1);
    ui.set_pb_shading_color("FFF2CC".into());
    let before = revision(&app);
    ui.invoke_pb_accept();
    assert!(!ui.get_pb_open());
    assert_ne!(revision(&app), before);
    for s in [
        ParaSide::Left,
        ParaSide::Top,
        ParaSide::Right,
        ParaSide::Bottom,
    ] {
        let ParaSideState::Line(line) = side(&app, s) else {
            panic!("{s:?} has no line");
        };
        assert_eq!(line.style, ParaLineStyle::Double);
        assert_eq!((line.width, line.distance), (2.0, 4.0));
        assert_eq!(line.color, Some([0x1F, 0x4E, 0x79, 0xFF]));
    }
    assert_eq!(side(&app, ParaSide::Between), ParaSideState::None);
    assert_eq!(
        with_doc(&app, |tab| tab.view.paragraph_borders().shading),
        ParaShadingState::Color([0xFF, 0xF2, 0xCC, 0xFF])
    );
    // The dialog opened again shows them.
    ui.invoke_format(144);
    assert_eq!(ui.get_pb_preset(), 1);
    assert_eq!(ui.get_pb_style(), 1);
    assert_eq!(ui.get_pb_width().as_str(), "2");
    assert_eq!(ui.get_pb_color().as_str(), "1F4E79");
    assert_eq!(ui.get_pb_shading_color().as_str(), "FFF2CC");
    ui.invoke_pb_cancel();
    assert!(!ui.get_pb_open());
    // One undo step takes borders and shading away together.
    ui.invoke_edit_undo();
    assert_eq!(side(&app, ParaSide::Left), ParaSideState::None);
    assert_eq!(
        with_doc(&app, |tab| tab.view.paragraph_borders().shading),
        ParaShadingState::None
    );
}

#[test]
fn what_the_paragraphs_do_not_share_is_mixed_and_is_not_sent_unless_changed() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    type_text(ui, "a");
    key(ui, Key::Return);
    type_text(ui, "b");
    // The first paragraph gets a box and a shading, the second nothing.
    with_doc(&app, |tab| {
        let start = tab.view.document().start().unwrap();
        tab.view.set_selection(start.clone(), start);
    });
    writer_ui::after_move(ui, &mut app.shell.borrow_mut());
    ui.invoke_format(144);
    ui.invoke_pb_preset_chosen(1);
    ui.set_pb_shading(1);
    ui.set_pb_shading_color("D9D9D9".into());
    ui.invoke_pb_accept();
    select_all(&app);
    ui.invoke_format(144);
    // The four outer sides and the shading are mixed, "between" is off.
    assert_eq!(
        [
            ui.get_pb_left(),
            ui.get_pb_top(),
            ui.get_pb_right(),
            ui.get_pb_bottom()
        ],
        [2; 4]
    );
    assert_eq!(ui.get_pb_between(), 0);
    assert_eq!(ui.get_pb_preset(), -1);
    assert_eq!(ui.get_pb_shading(), -1);
    // OK without a change changes nothing.
    let before = revision(&app);
    ui.invoke_pb_accept();
    assert!(!ui.get_pb_open());
    assert_eq!(revision(&app), before);
    // One box clicked on gives the second paragraph that side only.
    ui.invoke_format(144);
    ui.set_pb_top(1);
    ui.invoke_pb_side_edited();
    ui.invoke_pb_accept();
    let top = with_doc(&app, |tab| tab.view.paragraph_borders().side(ParaSide::Top));
    assert!(matches!(top, ParaSideState::Line(_)), "{top:?}");
    assert_eq!(side(&app, ParaSide::Left), ParaSideState::Mixed);
    // Choosing "none" takes everything off, shading stays mixed.
    ui.invoke_format(144);
    ui.invoke_pb_preset_chosen(0);
    ui.invoke_pb_accept();
    assert_eq!(side(&app, ParaSide::Top), ParaSideState::None);
    assert_eq!(
        with_doc(&app, |tab| tab.view.paragraph_borders().shading),
        ParaShadingState::Mixed
    );
}

#[test]
fn each_refusal_names_the_side_and_the_range_and_keeps_the_dialog_open() {
    let app = app();
    let ui = &app.ui;
    two_paragraphs(&app);
    let strings = app.shell.borrow().language.strings();
    ui.invoke_format(144);
    ui.invoke_pb_preset_chosen(1);
    let before = revision(&app);
    // A width out of range names the first line it is for.
    ui.set_pb_width("9".into());
    ui.invoke_pb_accept();
    assert!(ui.get_pb_open());
    assert_eq!(
        ui.get_pb_problem().as_str(),
        error_message(strings, ParaBorderError::Width(ParaSide::Left))
    );
    // Not a number: the same.
    ui.set_pb_width("abc".into());
    ui.invoke_pb_accept();
    assert_eq!(
        ui.get_pb_problem().as_str(),
        error_message(strings, ParaBorderError::Width(ParaSide::Left))
    );
    ui.set_pb_width("1".into());
    ui.set_pb_distance("40".into());
    ui.invoke_pb_accept();
    assert_eq!(
        ui.get_pb_problem().as_str(),
        error_message(strings, ParaBorderError::Distance(ParaSide::Left))
    );
    // A colour that is not six hexadecimal digits.
    ui.set_pb_distance("2".into());
    ui.set_pb_color("12".into());
    ui.invoke_pb_accept();
    assert_eq!(
        ui.get_pb_problem().as_str(),
        aster_shell::dialog_forms::message(
            strings,
            aster_shell::dialog_forms::Problem::Color(aster_shell::dialog_forms::Label::LineColor)
        )
    );
    ui.set_pb_color(Default::default());
    ui.set_pb_shading(1);
    ui.set_pb_shading_color("xyz".into());
    ui.invoke_pb_accept();
    assert!(ui.get_pb_open());
    assert!(!ui.get_pb_problem().is_empty());
    // Nothing was changed by any of them; the message line is always there
    // (the dialog's buttons do not move: see the stability tests).
    assert_eq!(revision(&app), before);
    // Cancel closes it without a change.
    ui.invoke_pb_cancel();
    assert!(!ui.get_pb_open());
    assert_eq!(revision(&app), before);
}

#[test]
fn a_swatch_fills_the_colour_and_the_shading_follows() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    type_text(ui, "x");
    ui.invoke_format(144);
    // The ninth swatch of the palette is red C00000, the fifth FFF2CC.
    ui.invoke_pb_swatch(0, 8);
    assert_eq!(ui.get_pb_color().as_str(), "C00000");
    ui.invoke_pb_swatch(1, 4);
    assert_eq!(ui.get_pb_shading_color().as_str(), "FFF2CC");
    assert_eq!(ui.get_pb_shading(), 1);
    ui.invoke_pb_cancel();
}

#[test]
fn the_dialog_is_not_offered_while_an_input_method_composes_and_records_when_tracking() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    type_text(ui, "x");
    with_doc(&app, |tab| {
        tab.view
            .ime(aster_surface::text_surface::ImeEvent::Preedit {
                text: "ni".into(),
                cursor: None,
            })
    });
    writer_ui::after_move(ui, &mut app.shell.borrow_mut());
    assert!(!ui.get_doc_can_para_borders());
    ui.invoke_format(144);
    assert!(!ui.get_pb_open());
    with_doc(&app, |tab| {
        tab.view
            .ime(aster_surface::text_surface::ImeEvent::Commit(String::new()))
    });
    writer_ui::after_move(ui, &mut app.shell.borrow_mut());
    // With Track Changes on the borders are a tracked formatting change.
    with_doc(&app, |tab| tab.view.set_tracking(true));
    writer_ui::after_move(ui, &mut app.shell.borrow_mut());
    assert!(ui.get_doc_can_para_borders());
    ui.invoke_format(144);
    assert!(ui.get_pb_open());
    ui.invoke_pb_preset_chosen(1);
    ui.invoke_pb_accept();
    assert!(with_doc(&app, |tab| tab.view.has_tracked_changes()));
}
