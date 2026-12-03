//! Shapes, groups and charts on a page.

use std::sync::Arc;

use aster_shapes::{Arrow, ArrowKind, ArrowSize, Cmd, Dash};
use aster_writer::graphic::{
    BoxShape, Child, Frame, Geometry, Group, Node, Outline, ShapeLook, ShapeText, TextAnchor, Xform,
};
use aster_writer::{
    Block, Document, Drawing, DrawingContent, Graphic, Inline, Paragraph, Run, RunLook, Section,
    Story,
};

use crate::{Item, Layouter, Rect, ShapeItem};

const PT: i64 = 12_700;

fn preset(name: &str) -> Geometry {
    Geometry::Preset {
        name: name.to_owned(),
        adjust: Vec::new(),
    }
}

fn look(name: &str, fill: Option<[u8; 4]>, line: Option<Outline>) -> ShapeLook {
    ShapeLook {
        geometry: preset(name),
        fill,
        line,
    }
}

fn outline(width: f64) -> Outline {
    Outline {
        width,
        color: [1, 2, 3, 255],
        dash: Dash::Solid,
        head: None,
        tail: None,
    }
}

fn page_with(graphic: Graphic, size: (i64, i64)) -> Vec<Item> {
    let look = RunLook {
        size: 12.0,
        ..RunLook::default()
    };
    let run = Run::object(
        Inline::Drawing(Arc::new(Drawing {
            size,
            content: DrawingContent::Graphic(graphic),
            float: None,
            alt: None,
            vml: false,
        })),
        look.clone(),
    );
    let paragraph = Paragraph {
        runs: vec![run],
        base: look.clone(),
        mark: look,
        ..Paragraph::default()
    };
    let document = Document {
        body: Story {
            blocks: vec![Block::paragraph(paragraph)],
            part: None,
        },
        last_section: Arc::new(Section::default()),
        ..Document::default()
    };
    Layouter::new().layout(&document).pages[0].items.clone()
}

fn shapes(items: &[Item]) -> Vec<&ShapeItem> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Shape(s) => Some(s),
            _ => None,
        })
        .collect()
}

fn points(item: &ShapeItem) -> Vec<(f64, f64)> {
    item.cmds
        .iter()
        .filter_map(|c| c.end())
        .map(|(x, y)| (x + f64::from(item.at.0), y + f64::from(item.at.1)))
        .collect()
}

#[test]
fn a_shape_is_a_filled_and_stroked_path_in_its_frame() {
    let graphic = Graphic::Shape(Arc::new(BoxShape {
        look: look("rect", Some([9, 9, 9, 255]), Some(outline(2.0))),
        xform: Xform::default(),
        fill_other: false,
        text_color: None,
    }));
    let items = page_with(graphic, (100 * PT, 40 * PT));
    assert!(!items.iter().any(|i| matches!(i, Item::Placeholder { .. })));
    let all = shapes(&items);
    assert_eq!(all.len(), 1);
    let item = all[0];
    assert_eq!(item.fill, Some([9, 9, 9, 255]));
    assert_eq!(item.stroke.map(|s| s.width), Some(2.0));
    let p = points(item);
    let (w, h) = (p[1].0 - p[0].0, p[2].1 - p[1].1);
    assert!(
        (w - 100.0).abs() < 0.01 && (h - 40.0).abs() < 0.01,
        "{w} {h}"
    );
    // The outline's width is in the bounds.
    assert!(item.bounds.width() > 100.5);
}

#[test]
fn a_rotated_shape_turns_about_its_centre() {
    let graphic = Graphic::Shape(Arc::new(BoxShape {
        look: look("rect", Some([0, 0, 0, 255]), None),
        xform: Xform {
            rotation: 90.0,
            ..Xform::default()
        },
        fill_other: false,
        text_color: None,
    }));
    let items = page_with(graphic, (100 * PT, 40 * PT));
    let item = shapes(&items)[0].clone();
    let p = points(&item);
    // The top-left corner went to the top-right of the turned frame.
    let (w, h) = (
        (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1),
        (p[2].0 - p[1].0).hypot(p[2].1 - p[1].1),
    );
    assert!((w - 100.0).abs() < 0.01 && (h - 40.0).abs() < 0.01);
    assert!((item.bounds.width() - 40.0).abs() < 0.01);
    assert!((item.bounds.height() - 100.0).abs() < 0.01);
}

#[test]
fn an_arrow_line_gets_a_head() {
    let mut line = outline(2.0);
    line.tail = Some(Arrow {
        kind: ArrowKind::Triangle,
        width: ArrowSize::Medium,
        length: ArrowSize::Medium,
    });
    let graphic = Graphic::Shape(Arc::new(BoxShape {
        look: look("straightConnector1", Some([5, 5, 5, 255]), Some(line)),
        xform: Xform::default(),
        fill_other: false,
        text_color: None,
    }));
    let items = page_with(graphic, (80 * PT, 0));
    let all = shapes(&items);
    // The line (not filled: a line has no inside) and the head, which is.
    assert_eq!(all.len(), 2, "{all:?}");
    assert!(all[0].fill.is_none() && all[0].stroke.is_some());
    assert_eq!(all[1].fill, Some([1, 2, 3, 255]));
    assert!(matches!(all[1].cmds.last(), Some(Cmd::Close)));
}

fn child(frame: (i64, i64, i64, i64), node: Node) -> Child {
    Child {
        frame: Frame {
            x: frame.0,
            y: frame.1,
            w: frame.2,
            h: frame.3,
        },
        xform: Xform::default(),
        node,
    }
}

fn rect_node() -> Node {
    Node::Shape {
        look: look("rect", Some([200, 0, 0, 255]), None),
        text: None,
    }
}

#[test]
fn a_group_maps_its_child_space_into_its_frame() {
    // The child space is 1000 by 500 units from (1000, 1000); the group's
    // frame is 100 by 50 points: one unit is a tenth of a point.
    let group = Group {
        child_off: (1_000 * PT, 1_000 * PT),
        child_ext: (1_000 * PT, 500 * PT),
        children: vec![child(
            (1_500 * PT, 1_250 * PT, 200 * PT, 100 * PT),
            rect_node(),
        )],
    };
    let items = page_with(
        Graphic::Group {
            group: Arc::new(group),
            xform: Xform::default(),
        },
        (100 * PT, 50 * PT),
    );
    let all = shapes(&items);
    assert_eq!(all.len(), 1);
    let p = points(all[0]);
    let origin = (p[0].0, p[0].1);
    // The frame's own top-left: the paragraph's text origin.
    let frame_left = origin.0 - 50.0;
    assert!((p[1].0 - p[0].0 - 20.0).abs() < 0.01);
    assert!((p[2].1 - p[1].1 - 10.0).abs() < 0.01);
    assert!(frame_left > 0.0);
}

#[test]
fn nested_groups_are_cut_at_their_depth_and_count() {
    fn nest(depth: usize) -> Group {
        let inner = if depth == 0 {
            vec![child((0, 0, PT, PT), rect_node())]
        } else {
            vec![child(
                (0, 0, 10 * PT, 10 * PT),
                Node::Group(nest(depth - 1)),
            )]
        };
        Group {
            child_off: (0, 0),
            child_ext: (10 * PT, 10 * PT),
            children: inner,
        }
    }
    let draw = |depth: usize| {
        let items = page_with(
            Graphic::Group {
                group: Arc::new(nest(depth)),
                xform: Xform::default(),
            },
            (10 * PT, 10 * PT),
        );
        shapes(&items).len()
    };
    assert_eq!(draw(3), 1);
    // Far deeper than the limit: nothing is drawn, and nothing breaks.
    assert_eq!(draw(40), 0);
    // A flat group with too many children draws up to the limit.
    let flat = Group {
        child_off: (0, 0),
        child_ext: (10 * PT, 10 * PT),
        children: (0..2_100)
            .map(|_| child((0, 0, PT, PT), rect_node()))
            .collect(),
    };
    let items = page_with(
        Graphic::Group {
            group: Arc::new(flat),
            xform: Xform::default(),
        },
        (10 * PT, 10 * PT),
    );
    assert_eq!(shapes(&items).len(), aster_writer::graphic::MAX_CHILDREN);
}

#[test]
fn text_in_a_group_is_drawn_inside_its_shape_and_cut_to_it() {
    let look_run = RunLook {
        size: 10.0,
        ..RunLook::default()
    };
    let paragraph = Paragraph {
        runs: vec![Run::text("Hello", look_run.clone())],
        base: look_run.clone(),
        mark: look_run,
        ..Paragraph::default()
    };
    let group = Group {
        child_off: (0, 0),
        child_ext: (100 * PT, 50 * PT),
        children: vec![child(
            (0, 0, 100 * PT, 50 * PT),
            Node::Shape {
                look: look("rect", None, Some(outline(1.0))),
                text: Some(ShapeText {
                    blocks: vec![Block::paragraph(paragraph)],
                    insets: [0; 4],
                    anchor: TextAnchor::Middle,
                    frame: None,
                }),
            },
        )],
    };
    let items = page_with(
        Graphic::Group {
            group: Arc::new(group),
            xform: Xform::default(),
        },
        (100 * PT, 50 * PT),
    );
    let shape = shapes(&items)[0].bounds;
    let text = items
        .iter()
        .find_map(|i| match i {
            Item::Text(t) if t.paragraph.text() == "Hello" => Some(t),
            _ => None,
        })
        .expect("the text is drawn");
    // Centred vertically: the text starts below the top of the shape.
    assert!(
        text.y > shape.y0 + 5.0 && text.y < shape.y1 - 5.0,
        "{}",
        text.y
    );
    assert!(items.iter().any(|i| matches!(i, Item::PushClip(_))));
    let _ = Rect::default();
}

#[test]
fn text_in_a_shape_takes_the_font_colour_of_the_shape_unless_it_has_its_own() {
    use aster_writer::TextBox;
    let plain = RunLook {
        size: 12.0,
        ..RunLook::default()
    };
    let red = RunLook {
        color: Some([200, 0, 0, 255]),
        ..plain.clone()
    };
    let inner = Paragraph {
        runs: vec![Run::text("a", plain.clone()), Run::text("b", red)],
        base: plain.clone(),
        mark: plain.clone(),
        ..Paragraph::default()
    };
    let shape = |text_color| {
        Arc::new(BoxShape {
            look: look("rect", Some([20, 30, 90, 255]), None),
            xform: Xform::default(),
            fill_other: false,
            text_color,
        })
    };
    let colours = |text_color: Option<[u8; 4]>| {
        let text_box = TextBox {
            blocks: vec![Block::paragraph(inner.clone())],
            fill: Some([20, 30, 90, 255]),
            line: None,
            insets: [0; 4],
            autofit: false,
            shape: Some(shape(text_color)),
            direction: aster_writer::TextDir::Horizontal,
        };
        let items = page_with_content(DrawingContent::TextBox(text_box), (100 * PT, 50 * PT));
        let mut out = Vec::new();
        for item in &items {
            if let Item::Text(t) = item {
                out.extend(t.paragraph.draw_runs(0.0, 100.0).iter().map(|r| r.color));
            }
        }
        out
    };
    // The shape's colour wins over automatic, the run's own over both.
    let green = [10, 200, 10, 255];
    assert_eq!(colours(Some(green)), [green, [200, 0, 0, 255]]);
    let none = colours(None);
    assert_ne!(none[0], green);
    assert_eq!(none[1], [200, 0, 0, 255]);
}

fn page_with_content(content: DrawingContent, size: (i64, i64)) -> Vec<Item> {
    let look = RunLook {
        size: 12.0,
        ..RunLook::default()
    };
    let run = Run::object(
        Inline::Drawing(Arc::new(Drawing {
            size,
            content,
            float: None,
            alt: None,
            vml: false,
        })),
        look.clone(),
    );
    let paragraph = Paragraph {
        runs: vec![run],
        base: look.clone(),
        mark: look,
        ..Paragraph::default()
    };
    let document = Document {
        body: Story {
            blocks: vec![Block::paragraph(paragraph)],
            part: None,
        },
        last_section: Arc::new(Section::default()),
        ..Document::default()
    };
    Layouter::new().layout(&document).pages[0].items.clone()
}
