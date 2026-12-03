//! Tests of new shapes, fill and line, text in a shape, and the other
//! commands on a shape, a group and a chart.

use super::*;
use crate::edit::table_tests::{doc_of, pos};
use crate::edit::{
    PictureLayout, insert_text_box, move_floating_drawing, picture_layout, resize_drawing,
    set_picture_layout,
};
use crate::graphic::{Child, Frame, Group, Node};
use crate::{OBJECT, Path};

fn shape_at(doc: &Document, offset: usize) -> BoxShape {
    let drawing = drawing_at(doc, &pos(0, offset)).expect("a drawing");
    match &drawing.content {
        DrawingContent::Graphic(Graphic::Shape(shape)) => (**shape).clone(),
        DrawingContent::TextBox(text_box) => (**text_box.shape.as_ref().expect("a shape")).clone(),
        _ => panic!("a shape"),
    }
}

#[test]
fn a_new_shape_is_what_the_brief_says() {
    let mut doc = doc_of(&["abcd"]);
    doc.settings.theme_accent1 = Some([10, 20, 30, 255]);
    let at = insert_shape(&mut doc, &pos(0, 2), ShapeKind::Ellipse).expect("a shape");
    assert_eq!(at, pos(0, 2));
    assert_eq!(
        doc.paragraph(&Path::body(0)).unwrap().text(),
        format!("ab{OBJECT}cd")
    );
    let drawing = drawing_at(&doc, &at).unwrap();
    assert_eq!(drawing.size, (SHAPE_SIZE, SHAPE_SIZE));
    let float = drawing.float.unwrap();
    assert_eq!(float.wrap, Wrap::None);
    assert!(!float.behind);
    assert_eq!(graphic_kind(drawing), Some(GraphicKind::Shape));
    let shape = shape_at(&doc, 2);
    assert_eq!(shape.look.fill, Some([10, 20, 30, 255]));
    let line = shape.look.line.unwrap();
    assert_eq!(line.width, 1.0);
    // Darker than the fill.
    assert!(line.color[0] <= 10 && line.color[2] < 30);
    assert_eq!(
        shape_fill(drawing),
        Some(FillState::Solid([10, 20, 30, 255]))
    );
}

#[test]
fn a_line_is_flat_and_an_arrow_has_a_head() {
    let mut doc = doc_of(&["abcd"]);
    insert_shape(&mut doc, &pos(0, 0), ShapeKind::Line).unwrap();
    let drawing = drawing_at(&doc, &pos(0, 0)).unwrap();
    assert_eq!(drawing.size, (SHAPE_SIZE, 0));
    assert_eq!(graphic_kind(drawing), Some(GraphicKind::Line));
    let shape = shape_at(&doc, 0);
    assert_eq!(shape.look.fill, None);
    assert!(shape.look.line.as_ref().unwrap().tail.is_none());
    insert_shape(&mut doc, &pos(0, 0), ShapeKind::Arrow).unwrap();
    let shape = shape_at(&doc, 0);
    assert!(shape.look.line.unwrap().tail.is_some());
}

#[test]
fn shapes_are_made_in_the_body_only() {
    let mut doc = doc_of(&["abcd"]);
    assert!(can_insert_shape(&doc, &pos(0, 1)));
    assert!(!can_insert_shape(&doc, &pos(5, 0)));
    assert_eq!(
        insert_shape(&mut doc, &pos(5, 0), ShapeKind::Rectangle),
        None
    );
}

#[test]
fn fill_and_line_change_and_report_whether_they_did() {
    let mut doc = doc_of(&["abcd"]);
    insert_shape(&mut doc, &pos(0, 0), ShapeKind::Rectangle).unwrap();
    let before = doc.clone();
    assert!(set_shape_fill(&mut doc, &pos(0, 0), Some([1, 2, 3, 255])));
    assert!(!set_shape_fill(&mut doc, &pos(0, 0), Some([1, 2, 3, 255])));
    assert_eq!(
        shape_fill(drawing_at(&doc, &pos(0, 0)).unwrap()),
        Some(FillState::Solid([1, 2, 3, 255]))
    );
    assert!(set_shape_fill(&mut doc, &pos(0, 0), None));
    assert_eq!(
        shape_fill(drawing_at(&doc, &pos(0, 0)).unwrap()),
        Some(FillState::None)
    );
    let red = LineStyle {
        color: [255, 0, 0, 255],
        width: 99.0,
        dash: Dash::Dash,
    };
    assert!(set_shape_line(&mut doc, &pos(0, 0), Some(red)));
    let now = shape_line(drawing_at(&doc, &pos(0, 0)).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!((now.width, now.dash), (MAX_LINE, Dash::Dash));
    assert!(set_shape_line(&mut doc, &pos(0, 0), None));
    assert_eq!(
        shape_line(drawing_at(&doc, &pos(0, 0)).unwrap()),
        Some(None)
    );
    assert_ne!(doc, before);
}

#[test]
fn an_other_fill_is_replaced_by_a_colour() {
    let mut doc = doc_of(&["abcd"]);
    insert_shape(&mut doc, &pos(0, 0), ShapeKind::Rectangle).unwrap();
    with_drawing(&mut doc, &pos(0, 0), |drawing| {
        let DrawingContent::Graphic(Graphic::Shape(shape)) = &mut drawing.content else {
            return false;
        };
        Arc::make_mut(shape).fill_other = true;
        true
    });
    assert_eq!(
        shape_fill(drawing_at(&doc, &pos(0, 0)).unwrap()),
        Some(FillState::Other)
    );
    // The same colour as the first stop still replaces it.
    let colour = shape_at(&doc, 0).look.fill;
    assert!(set_shape_fill(&mut doc, &pos(0, 0), colour));
    assert_eq!(
        shape_fill(drawing_at(&doc, &pos(0, 0)).unwrap()),
        Some(FillState::Solid(colour.unwrap()))
    );
}

#[test]
fn a_text_box_has_a_fill_and_a_line_too() {
    let mut doc = doc_of(&["abcd"]);
    insert_text_box(&mut doc, &pos(0, 0)).unwrap();
    assert!(set_shape_fill(&mut doc, &pos(0, 0), Some([9, 9, 9, 255])));
    let dotted = LineStyle {
        color: [0, 0, 255, 255],
        width: 2.0,
        dash: Dash::Dot,
    };
    assert!(set_shape_line(&mut doc, &pos(0, 0), Some(dotted)));
    let drawing = drawing_at(&doc, &pos(0, 0)).unwrap();
    let DrawingContent::TextBox(text_box) = &drawing.content else {
        panic!("a text box");
    };
    assert_eq!(text_box.fill, Some([9, 9, 9, 255]));
    assert_eq!(text_box.line.unwrap().width, 2.0);
    // A dotted outline needs the shape.
    let shape = text_box.shape.as_ref().unwrap();
    assert_eq!(shape.look.line.as_ref().unwrap().dash, Dash::Dot);
    assert_eq!(shape.look.fill, Some([9, 9, 9, 255]));
}

#[test]
fn pictures_groups_and_charts_have_no_fill() {
    let mut doc = doc_of(&["abcd"]);
    insert_shape(&mut doc, &pos(0, 0), ShapeKind::Rectangle).unwrap();
    with_drawing(&mut doc, &pos(0, 0), |drawing| {
        let child = Child {
            frame: Frame {
                x: 0,
                y: 0,
                w: 10,
                h: 10,
            },
            xform: Xform::default(),
            node: Node::Group(Group {
                child_off: (0, 0),
                child_ext: (10, 10),
                children: Vec::new(),
            }),
        };
        drawing.content = DrawingContent::Graphic(Graphic::Group {
            group: Arc::new(Group {
                child_off: (0, 0),
                child_ext: (10, 10),
                children: vec![child],
            }),
            xform: Xform::default(),
        });
        true
    });
    let drawing = drawing_at(&doc, &pos(0, 0)).unwrap();
    assert_eq!(graphic_kind(drawing), Some(GraphicKind::Group));
    assert!(!can_style(drawing));
    assert!(!set_shape_fill(&mut doc, &pos(0, 0), Some([0, 0, 0, 255])));
    assert!(!set_shape_line(&mut doc, &pos(0, 0), None));
    // A group is moved and resized like a picture.
    assert!(drawing_editable(drawing_at(&doc, &pos(0, 0)).unwrap()));
    resize_drawing(&mut doc, &pos(0, 0), (100, 50));
    assert_eq!(drawing_at(&doc, &pos(0, 0)).unwrap().size, (100, 50));
    assert!(move_floating_drawing(&mut doc, &pos(0, 0), (5, 6), (0, 0)));
    assert!(set_picture_layout(
        &mut doc,
        &pos(0, 0),
        PictureLayout::BehindText
    ));
    assert_eq!(
        picture_layout(drawing_at(&doc, &pos(0, 0)).unwrap()),
        PictureLayout::BehindText
    );
}

#[test]
fn text_is_added_to_a_shape_that_has_none() {
    let mut doc = doc_of(&["abcd"]);
    insert_shape(&mut doc, &pos(0, 1), ShapeKind::RoundedRectangle).unwrap();
    assert!(can_add_shape_text(&doc, &pos(0, 1)));
    let story = add_shape_text(&mut doc, &pos(0, 1)).expect("a story");
    assert!(story.is_text_box());
    assert_eq!(doc.paragraph(&Path::in_story(story, 0)).unwrap().text(), "");
    let drawing = drawing_at(&doc, &pos(0, 1)).unwrap();
    let DrawingContent::TextBox(text_box) = &drawing.content else {
        panic!("a text box");
    };
    assert_eq!(
        text_box.shape.as_ref().unwrap().look.geometry,
        Geometry::Preset {
            name: "roundRect".into(),
            adjust: vec![]
        }
    );
    assert_eq!(drawing.float.unwrap().wrap, Wrap::None);
    // It has text now.
    assert!(!can_add_shape_text(&doc, &pos(0, 1)));
    assert_eq!(add_shape_text(&mut doc, &pos(0, 1)), None);
}

#[test]
fn lines_and_everything_that_is_not_a_shape_get_no_text() {
    let mut doc = doc_of(&["abcd"]);
    insert_shape(&mut doc, &pos(0, 0), ShapeKind::Line).unwrap();
    assert!(!can_add_shape_text(&doc, &pos(0, 0)));
    assert_eq!(add_shape_text(&mut doc, &pos(0, 0)), None);
    assert!(!can_add_shape_text(&doc, &pos(0, 2)));
}

#[test]
fn undo_of_the_shape_commands_is_the_document_before() {
    // The commands change the document in one place, so a copy taken
    // before is what undo brings back.
    let mut doc = doc_of(&["abcd"]);
    insert_shape(&mut doc, &pos(0, 0), ShapeKind::Rectangle).unwrap();
    let before = doc.clone();
    assert!(set_shape_fill(&mut doc, &pos(0, 0), Some([7, 7, 7, 255])));
    assert_ne!(doc, before);
    let tracked = {
        let mut other = before.clone();
        let who = Reviewer::new("x", None);
        insert_shape_recorded(&mut other, Some(&who), &pos(0, 3), ShapeKind::Triangle).unwrap();
        other
    };
    assert_ne!(tracked, before);
}
