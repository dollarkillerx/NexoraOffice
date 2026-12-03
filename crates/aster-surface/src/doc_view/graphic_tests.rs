//! Shapes, groups and charts as objects in the view: selecting, moving,
//! resizing, fill and line, new shapes, text in a shape, undo.

use std::sync::Arc;

use aster_writer::graphic::{
    BoxShape, Child, Dash, Frame, Geometry, Group, Node, Outline, ShapeLook, Xform,
};
use aster_writer::{
    Block, Document, Drawing, DrawingContent, Float, FloatAt, FloatAxis, FloatFrom, Graphic,
    Inline, Margins, Paragraph, Path, Run, RunLook, Section, Story, Wrap, WrapText,
};

use aster_writer::edit::{FillState, LineStyle, ShapeKind};

use super::objects::ObjectKind;
use super::*;

const PT: i64 = 12_700;

fn look() -> RunLook {
    RunLook {
        size: 10.0,
        ..RunLook::default()
    }
}

fn paragraph(text: &str) -> Paragraph {
    Paragraph {
        runs: vec![Run::text(text, look())],
        base: look(),
        mark: look(),
        ..Paragraph::default()
    }
}

fn pb(text: &str) -> Block {
    Block::paragraph(paragraph(text))
}

fn float() -> Float {
    Float {
        wrap_text: WrapText::BothSides,
        x: FloatAxis {
            from: FloatFrom::Margin,
            at: FloatAt::Offset(100 * PT),
        },
        y: FloatAxis {
            from: FloatFrom::Paragraph,
            at: FloatAt::Offset(5 * PT),
        },
        wrap: Wrap::None,
        behind: false,
        distance: [0; 4],
        polygon: None,
    }
}

fn shape(fill: Option<[u8; 4]>) -> Graphic {
    Graphic::Shape(Arc::new(BoxShape {
        look: ShapeLook {
            geometry: Geometry::Preset {
                name: "rect".into(),
                adjust: vec![],
            },
            fill,
            line: Some(Outline {
                width: 1.0,
                color: [0, 0, 0, 255],
                dash: Dash::Solid,
                head: None,
                tail: None,
            }),
        },
        xform: Xform::default(),
        fill_other: false,
        text_color: None,
    }))
}

fn group() -> Graphic {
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
                line: None,
            },
            text: None,
        },
    };
    Graphic::Group {
        group: Arc::new(Group {
            child_off: (0, 0),
            child_ext: (100, 100),
            children: vec![child],
        }),
        xform: Xform::default(),
    }
}

fn graphic_block(text: &str, graphic: Graphic) -> Block {
    let drawing = Drawing {
        size: (120 * PT, 60 * PT),
        content: DrawingContent::Graphic(graphic),
        float: Some(float()),
        alt: None,
        vml: false,
    };
    let mut p = paragraph(text);
    p.runs
        .push(Run::object(Inline::Drawing(Arc::new(drawing)), look()));
    Block::paragraph(p)
}

fn doc_of(mut blocks: Vec<Block>) -> Document {
    blocks.extend((0..4).map(|i| pb(&format!("tail {i}"))));
    Document {
        body: Story { blocks, part: None },
        last_section: Arc::new(Section {
            page: (6_000, 4_000),
            margins: Margins {
                top: 400,
                right: 400,
                bottom: 400,
                left: 400,
                header: 200,
                footer: 200,
                gutter: 0,
            },
            ..Section::default()
        }),
        ..Document::default()
    }
}

fn view_of(document: Document) -> DocView {
    let mut view = DocView::new(document);
    view.resize(600, 500, 1.0);
    view.set_zoom(Zoom::Percent(100.0));
    view
}

fn window_point(view: &DocView, page: usize, x: f32, y: f32) -> (f64, f64) {
    let rect = view.page_rect(page);
    let ppp = view.pixels_per_point();
    (rect.x0 + f64::from(x) * ppp, rect.y0 + f64::from(y) * ppp)
}

fn click(view: &mut DocView, (x, y): (f64, f64), clicks: u8) -> bool {
    let changed = view.press(x, y, clicks, false);
    view.release();
    changed
}

/// The middle of the frame of the object character in block 1.
fn middle(view: &DocView) -> (f64, f64) {
    let (page, rect, _) = view
        .graphic_frame(&Pos::new(Path::body(1), 6))
        .expect("a frame");
    window_point(
        view,
        page,
        (rect.x0 + rect.x1) / 2.0,
        (rect.y0 + rect.y1) / 2.0,
    )
}

fn view_with(graphic: Graphic) -> DocView {
    view_of(doc_of(vec![
        pb("first line"),
        graphic_block("anchor", graphic),
    ]))
}

fn drawing(view: &DocView) -> Drawing {
    aster_writer::edit::drawing_at(view.document(), &Pos::new(Path::body(1), 6))
        .expect("a drawing")
        .clone()
}

#[test]
fn a_press_on_a_filled_shape_selects_it_and_a_press_inside_an_empty_one_does_not() {
    let mut view = view_with(shape(Some([200, 0, 0, 255])));
    let at = middle(&view);
    click(&mut view, at, 1);
    let info = view.selected_object().expect("selected");
    assert_eq!(info.kind, ObjectKind::Graphic);
    assert_eq!(
        view.selected_graphic(),
        Some(aster_writer::edit::GraphicKind::Shape)
    );
    assert!(!info.inline);

    let mut view = view_with(shape(None));
    let at = middle(&view);
    click(&mut view, at, 1);
    assert!(view.selected_object().is_none(), "the text behind it");
    // Its outline selects it.
    let (page, rect, solid) = view.graphic_frame(&Pos::new(Path::body(1), 6)).unwrap();
    assert!(!solid);
    let edge = window_point(&view, page, rect.x0, (rect.y0 + rect.y1) / 2.0);
    click(&mut view, edge, 1);
    assert!(view.selected_object().is_some());
}

#[test]
fn moving_nudging_and_wrapping_a_shape_are_steps_of_undo() {
    let mut view = view_with(shape(Some([1, 1, 1, 255])));
    let at = middle(&view);
    click(&mut view, at, 1);
    let before = drawing(&view);
    assert!(view.nudge_object(2, 1));
    assert_ne!(drawing(&view).float, before.float);
    assert!(view.undo());
    assert_eq!(drawing(&view), before);
    assert!(view.set_picture_layout(aster_writer::edit::PictureLayout::BehindText));
    assert!(drawing(&view).float.unwrap().behind);
    assert!(view.undo());
    assert_eq!(drawing(&view), before);
    // Dragging moves it.
    let from = middle(&view);
    view.press(from.0, from.1, 1, false);
    view.drag(from.0 + 30.0, from.1 + 12.0);
    view.release();
    assert_ne!(drawing(&view).float, before.float);
    assert!(view.undo());
    assert_eq!(drawing(&view), before);
}

#[test]
fn a_corner_resizes_a_shape_freely_and_a_group_keeps_its_child_space() {
    for graphic in [shape(Some([1, 1, 1, 255])), group()] {
        let is_group = matches!(graphic, Graphic::Group { .. });
        let mut view = view_with(graphic);
        let at = middle(&view);
        click(&mut view, at, 1);
        let info = view.selected_object().unwrap();
        let before = drawing(&view);
        let corner = window_point(&view, info.page, info.rect.x1, info.rect.y1);
        view.press(corner.0, corner.1, 1, false);
        view.drag(corner.0 + 40.0, corner.1 + 5.0);
        view.release();
        let now = drawing(&view);
        assert_ne!(now.size, before.size);
        // Free: the proportions changed.
        assert_ne!(
            now.size.0 * before.size.1,
            now.size.1 * before.size.0,
            "{:?}",
            now.size
        );
        if is_group {
            let DrawingContent::Graphic(Graphic::Group { group, .. }) = &now.content else {
                panic!("a group");
            };
            assert_eq!(group.child_ext, (100, 100));
        }
        assert!(view.undo());
        assert_eq!(drawing(&view), before);
    }
}

#[test]
fn fill_and_line_change_for_the_selected_shape_and_undo() {
    let mut view = view_with(shape(Some([1, 1, 1, 255])));
    // Nothing selected: nothing to change.
    assert_eq!(view.shape_fill(), None);
    assert!(!view.set_shape_fill(None));
    let at = middle(&view);
    click(&mut view, at, 1);
    assert_eq!(view.shape_fill(), Some(FillState::Solid([1, 1, 1, 255])));
    let before = drawing(&view);
    assert!(view.set_shape_fill(Some([5, 6, 7, 255])));
    assert!(!view.set_shape_fill(Some([5, 6, 7, 255])));
    assert_eq!(view.shape_fill(), Some(FillState::Solid([5, 6, 7, 255])));
    let line = LineStyle {
        color: [9, 9, 9, 255],
        width: 3.0,
        dash: Dash::Dot,
    };
    assert!(view.set_shape_line(Some(line)));
    assert_eq!(view.shape_line(), Some(Some(line)));
    assert!(view.set_shape_line(None));
    assert_eq!(view.shape_line(), Some(None));
    assert!(view.undo());
    assert!(view.undo());
    assert!(view.undo());
    assert_eq!(drawing(&view), before);
    assert!(
        view.selected_object().is_some(),
        "undo restores the selection"
    );
    assert!(view.redo());
    assert_eq!(view.shape_fill(), Some(FillState::Solid([5, 6, 7, 255])));
}

#[test]
fn a_group_has_no_fill_commands() {
    let mut view = view_with(group());
    let at = middle(&view);
    click(&mut view, at, 1);
    assert_eq!(
        view.selected_graphic(),
        Some(aster_writer::edit::GraphicKind::Group)
    );
    assert_eq!(view.shape_fill(), None);
    assert!(!view.set_shape_fill(Some([0, 0, 0, 255])));
}

#[test]
fn a_new_shape_is_inserted_selected_and_undone_in_one_step() {
    let mut view = view_of(doc_of(vec![pb("first line"), pb("second")]));
    view.set_selection(Pos::new(Path::body(0), 3), Pos::new(Path::body(0), 3));
    assert!(view.can_insert_shape());
    let before = view.document().clone();
    assert!(view.insert_shape(ShapeKind::Ellipse));
    let info = view.selected_object().expect("the new shape is selected");
    assert_eq!(info.kind, ObjectKind::Graphic);
    assert!(view.undo());
    assert_eq!(view.document(), &before);
}

#[test]
fn a_shape_gets_text_by_command_and_by_double_click_and_lines_do_not() {
    let mut view = view_with(shape(Some([1, 1, 1, 255])));
    let at = middle(&view);
    click(&mut view, at, 1);
    assert!(view.can_add_shape_text());
    let before = view.document().clone();
    assert!(view.add_shape_text());
    assert!(view.in_text_box().is_some());
    assert!(view.undo());
    assert_eq!(view.document(), &before);

    // A double click does the same.
    let mut view = view_with(shape(Some([1, 1, 1, 255])));
    let at = middle(&view);
    click(&mut view, at, 1);
    view.press(at.0, at.1, 2, false);
    view.release();
    assert!(view.in_text_box().is_some());

    // A line takes none.
    let mut view = view_of(doc_of(vec![pb("first line"), pb("second")]));
    view.set_selection(Pos::new(Path::body(0), 3), Pos::new(Path::body(0), 3));
    assert!(view.insert_shape(ShapeKind::Line));
    assert!(!view.can_add_shape_text());
    assert!(!view.add_shape_text());
}

#[test]
fn nothing_works_while_an_input_method_composes() {
    let mut view = view_of(doc_of(vec![pb("first line"), pb("second")]));
    view.set_selection(Pos::new(Path::body(0), 3), Pos::new(Path::body(0), 3));
    view.ime(crate::text_surface::ImeEvent::Preedit {
        text: "a".into(),
        cursor: Some((1, 1)),
    });
    assert!(!view.insert_shape(ShapeKind::Rectangle));
    assert!(!view.set_shape_fill(None));
    assert!(!view.add_shape_text());
}
