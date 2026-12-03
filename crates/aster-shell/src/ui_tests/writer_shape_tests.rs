//! UI tests of the shape items of the Format menu (codes 145 to 201): the
//! Shape submenu, Shape Fill and Outline with their check marks, Add Text,
//! the picture commands on a shape and a group, and the status bar's names.

use super::*;
use aster_surface::doc_view::PictureLayout;
use aster_writer::edit::{FillState, GraphicKind};
use aster_writer::graphic::{Child, Dash, Frame, Geometry, Group, Node, Outline, ShapeLook, Xform};
use aster_writer::{DrawingContent, Graphic, Inline};
use std::sync::Arc;

fn revision(app: &App) -> u64 {
    with_doc(app, |tab| tab.view.revision())
}

fn choose(ui: &AppWindow, code: i32) {
    ui.invoke_format(code);
    ui.invoke_menu_marks();
}

/// A document with "ab" and a shape of kind `index` of the submenu in it,
/// selected.
fn with_shape(app: &App, index: i32) {
    new_writer(app);
    type_text(&app.ui, "ab");
    choose(&app.ui, 145 + index);
}

fn selected(app: &App) -> Option<GraphicKind> {
    with_doc(app, |tab| tab.view.selected_graphic())
}

#[test]
fn each_of_the_seven_shapes_is_inserted_selected_named_and_undone() {
    let app = app();
    let ui = &app.ui;
    let strings = app.shell.borrow().language.strings();
    for index in 0..7 {
        new_writer(&app);
        type_text(ui, "ab");
        assert!(ui.get_doc_can_shape(), "{index}");
        choose(ui, 145 + index);
        let kind = if index >= 5 {
            GraphicKind::Line
        } else {
            GraphicKind::Shape
        };
        assert_eq!(selected(&app), Some(kind), "{index}");
        // The status bar names it, and the shape can be styled.
        let name = if index >= 5 {
            strings.shape_line
        } else {
            strings.menu_shape
        };
        assert_eq!(status_note(ui), name, "{index}");
        assert!(ui.get_doc_shape_style(), "{index}");
        // The picture commands are open to it.
        assert!(ui.get_doc_wrap() >= 0, "{index}");
        // The anchor mark of a floating object is there for the view to draw.
        assert!(
            with_doc(&app, |tab| tab.view.anchor_mark()).is_some(),
            "{index}"
        );
        ui.invoke_edit_undo();
        assert_eq!(selected(&app), None, "{index}");
        assert_eq!(status_note(ui), "");
    }
}

#[test]
fn the_shape_menu_is_off_where_a_shape_cannot_be_put_and_while_composing() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    type_text(ui, "ab");
    ui.invoke_format(40);
    assert!(!ui.get_doc_can_shape());
    let before = revision(&app);
    ui.invoke_format(145);
    assert_eq!(revision(&app), before);
    ui.invoke_format(42);
    assert!(ui.get_doc_can_shape());
    with_doc(&app, |tab| {
        tab.view
            .ime(aster_surface::text_surface::ImeEvent::Preedit {
                text: "ni".into(),
                cursor: None,
            })
    });
    writer_ui::after_move(ui, &mut app.shell.borrow_mut());
    assert!(!ui.get_doc_can_shape());
    let before = revision(&app);
    for code in [145, 152, 153, 169, 186, 195, 201] {
        ui.invoke_format(code);
    }
    assert_eq!(revision(&app), before);
}

#[test]
fn fill_and_outline_follow_the_selected_shape_with_check_marks() {
    let app = app();
    let ui = &app.ui;
    with_shape(&app, 0);
    let fill = || with_doc(&app, |tab| tab.view.shape_fill());
    let line = || with_doc(&app, |tab| tab.view.shape_line());
    // The new shape's fill is the theme's accent: not in the palette, no mark.
    assert!(matches!(fill(), Some(FillState::Solid(_))));
    assert_eq!(ui.get_doc_fill(), -1);
    assert!(!ui.get_mark_fill_0() && !ui.get_mark_fill_10());
    // Red is the tenth entry of the palette: item 153 + 9.
    choose(ui, 153 + 9);
    assert_eq!(fill(), Some(FillState::Solid([0xFF, 0, 0, 0xFF])));
    assert_eq!(ui.get_doc_fill(), 10);
    assert!(ui.get_mark_fill_10());
    assert!(!ui.get_mark_fill_0());
    choose(ui, 152);
    assert_eq!(fill(), Some(FillState::None));
    assert!(ui.get_mark_fill_0() && !ui.get_mark_fill_10());
    // One undo step each.
    ui.invoke_edit_undo();
    assert_eq!(fill(), Some(FillState::Solid([0xFF, 0, 0, 0xFF])));
    ui.invoke_edit_undo();
    assert!(matches!(fill(), Some(FillState::Solid(c)) if c != [0xFF, 0, 0, 0xFF]));
    // The outline: width 2.25 (the sixth width), dash dash-dot (the fourth),
    // colour blue (the fifteenth of the palette).
    choose(ui, 186 + 5);
    choose(ui, 195 + 3);
    choose(ui, 170 + 14);
    let now = line().flatten().expect("an outline");
    assert_eq!(now.width, 2.25);
    assert_eq!(now.dash, Dash::DashDot);
    assert_eq!(now.color, [0x00, 0x70, 0xC0, 0xFF]);
    assert!(ui.get_mark_lwidth_5() && !ui.get_mark_lwidth_0());
    assert!(ui.get_mark_ldash_3() && !ui.get_mark_ldash_0());
    assert!(ui.get_mark_lcolor_15());
    // No outline: only the first mark, and a width chosen next switches it on
    // again.
    choose(ui, 169);
    assert_eq!(line(), Some(None));
    assert!(ui.get_mark_lcolor_0());
    assert!(!ui.get_mark_lwidth_5() && !ui.get_mark_ldash_3());
    choose(ui, 186);
    assert_eq!(line().flatten().map(|l| l.width), Some(0.25));
    assert!(!ui.get_mark_lcolor_0());
}

#[test]
fn the_fill_items_are_off_without_a_shape_and_work_for_a_text_box() {
    let app = app();
    let ui = &app.ui;
    new_writer(&app);
    type_text(ui, "ab");
    assert!(!ui.get_doc_shape_style());
    let before = revision(&app);
    choose(ui, 153);
    choose(ui, 170);
    assert_eq!(revision(&app), before);
    // The caret in a text box: it is styled.
    ui.invoke_format(17);
    assert!(with_doc(&app, |tab| tab.view.in_text_box()).is_some());
    assert!(ui.get_doc_shape_style());
    choose(ui, 153 + 11);
    assert_eq!(
        with_doc(&app, |tab| tab.view.shape_fill()),
        Some(FillState::Solid([0xFF, 0xFF, 0x00, 0xFF]))
    );
    assert!(ui.get_mark_fill_12());
}

#[test]
fn add_text_is_for_a_shape_without_text_and_puts_the_caret_in_it() {
    let app = app();
    let ui = &app.ui;
    // A line has none.
    with_shape(&app, 5);
    assert!(!ui.get_doc_can_shape_text());
    let before = revision(&app);
    ui.invoke_format(201);
    assert_eq!(revision(&app), before);
    // A rectangle has.
    with_shape(&app, 0);
    assert!(ui.get_doc_can_shape_text());
    ui.invoke_format(201);
    assert!(with_doc(&app, |tab| tab.view.in_text_box()).is_some());
    type_text(ui, "Hi");
    assert!(!ui.get_doc_can_shape_text());
}

/// Put a group in place of the selected shape.
fn make_group(app: &App) {
    let child = Child {
        frame: Frame {
            x: 0,
            y: 0,
            w: 100,
            h: 100,
        },
        xform: Xform::default(),
        node: Node::Shape {
            look: ShapeLook {
                geometry: Geometry::Preset {
                    name: "rect".into(),
                    adjust: vec![],
                },
                fill: Some([9, 9, 9, 255]),
                line: Some(Outline {
                    width: 1.0,
                    color: [0, 0, 0, 255],
                    dash: Dash::Solid,
                    head: None,
                    tail: None,
                }),
            },
            text: None,
        },
    };
    let group = Graphic::Group {
        group: Arc::new(Group {
            child_off: (0, 0),
            child_ext: (100, 100),
            children: vec![child],
        }),
        xform: Xform::default(),
    };
    let done = with_doc(app, |tab| {
        tab.view.edit_document(|doc, selection| {
            let (at, _) = selection.ordered();
            let p = doc.paragraph_mut(&at.path)?;
            for run in &mut p.runs {
                if let Inline::Drawing(d) = &mut run.kind {
                    let mut now = (**d).clone();
                    now.content = DrawingContent::Graphic(group.clone());
                    *d = Arc::new(now);
                }
            }
            Some(selection.clone())
        })
    });
    assert!(done);
    writer_ui::after_edit(&app.ui, &mut app.shell.borrow_mut());
}

#[test]
fn a_group_is_wrapped_nudged_named_and_has_no_fill_items() {
    let app = app();
    let ui = &app.ui;
    let strings = app.shell.borrow().language.strings();
    with_shape(&app, 0);
    make_group(&app);
    assert_eq!(selected(&app), Some(GraphicKind::Group));
    assert_eq!(status_note(ui), strings.graphic_group);
    // Fill and outline are not for a group; add text neither.
    assert!(!ui.get_doc_shape_style());
    assert!(!ui.get_doc_can_shape_text());
    // The wrap menu is open to it and works.
    assert!(ui.get_doc_wrap() >= 0);
    choose(ui, 54);
    assert_eq!(
        with_doc(&app, |tab| tab.view.picture_layout()),
        Some(PictureLayout::BehindText)
    );
    assert!(ui.get_mark_wrap_4());
    choose(ui, 50);
    assert_eq!(
        with_doc(&app, |tab| tab.view.picture_layout()),
        Some(PictureLayout::Inline)
    );
    choose(ui, 55);
    // An arrow key nudges it instead of moving the caret.
    let x = with_doc(&app, |tab| tab.view.selected_object().unwrap().rect.x0);
    key(ui, Key::RightArrow);
    let moved = with_doc(&app, |tab| tab.view.selected_object().unwrap().rect.x0);
    assert!(moved > x, "{x} {moved}");
    // Delete takes it away.
    key(ui, Key::Delete);
    assert_eq!(selected(&app), None);
    ui.invoke_edit_undo();
    assert_eq!(selected(&app), Some(GraphicKind::Group));
}

#[test]
fn a_shape_is_cut_copied_and_pasted_like_a_picture_and_inserted_tracked() {
    let app = app();
    let ui = &app.ui;
    with_shape(&app, 2);
    let has_drawing = |app: &App| {
        with_doc(app, |tab| {
            tab.view.document().plain_text().contains('\u{fffc}')
        })
    };
    assert!(has_drawing(&app));
    ui.invoke_edit_cut();
    assert_eq!(selected(&app), None);
    assert!(!has_drawing(&app));
    // What the cut kept is pasted back.
    let blocks = app
        .shell
        .borrow()
        .doc_clip
        .as_ref()
        .map(|(_, blocks, _)| blocks.clone())
        .expect("the cut kept the shape");
    assert!(with_doc(&app, |tab| tab.view.paste_fragment(&blocks)));
    assert!(has_drawing(&app));
    // With Track Changes on, an inserted shape is a tracked insertion.
    new_writer(&app);
    type_text(ui, "ab");
    with_doc(&app, |tab| tab.view.set_tracking(true));
    writer_ui::after_move(ui, &mut app.shell.borrow_mut());
    choose(ui, 146);
    assert!(with_doc(&app, |tab| tab.view.has_tracked_changes()));
}

#[test]
fn a_tracked_object_change_says_object_and_a_tracked_text_change_says_text() {
    review::fix_clock(Some("2031-02-03T04:05:06Z"));
    let app = app();
    let ui = &app.ui;
    let zh = app.shell.borrow().language.strings();
    // An inserted shape: the bar names an inserted object.
    new_writer(&app);
    type_text(ui, "ab");
    with_doc(&app, |tab| tab.view.set_tracking(true));
    writer_ui::after_move(ui, &mut app.shell.borrow_mut());
    choose(ui, 146);
    let note = status_note(ui);
    assert!(note.contains(zh.change_object_inserted), "{note}");
    assert!(!note.contains(zh.change_inserted), "{note}");
    // Text typed while tracking is still a text insertion.
    key(ui, Key::RightArrow);
    type_text(ui, "cd");
    let note = status_note(ui);
    assert!(note.contains(zh.change_inserted), "{note}");
    assert!(!note.contains(zh.change_object_inserted), "{note}");
    // A shape that was there before is a tracked deletion of an object.
    with_shape(&app, 2);
    with_doc(&app, |tab| tab.view.set_tracking(true));
    key(ui, Key::Delete);
    assert_eq!(selected(&app), None);
    ui.invoke_review(1);
    ui.invoke_review(2);
    let note = status_note(ui);
    assert!(note.contains(zh.change_object_deleted), "{note}");
    assert!(!note.contains(zh.change_deleted), "{note}");
    review::fix_clock(None);
}
