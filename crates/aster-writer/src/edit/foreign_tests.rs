use super::*;
use crate::edit::table_tests::{doc_of, pos};
use crate::graphic::{Child, Frame, Geometry, Graphic, Group, Node, Xform};
use crate::{Drawing, DrawingContent, OBJECT, PageField, Ruby, RunFields, RunSource, TextDir};

fn png() -> Arc<[u8]> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend([0; 20]);
    Arc::from(bytes)
}

fn source() -> Option<Arc<RunSource>> {
    Some(Arc::new(RunSource {
        range: 10..20,
        parent: None,
        text: String::new(),
        look: RunLook::default(),
        style: None,
        link: None,
        annotation: None,
        direct: RunFields::default(),
    }))
}

fn object(kind: Inline, text: &str) -> Run {
    Run {
        kind,
        source: source(),
        ..Run::text(text, RunLook::default())
    }
}

fn drawing_run(drawing: Drawing) -> Run {
    object(Inline::Drawing(Arc::new(drawing)), OBJECT)
}

fn inserted_shape(kind: ShapeKind) -> Drawing {
    let mut doc = doc_of(&["abcd"]);
    insert_shape(&mut doc, &pos(0, 0), kind).unwrap();
    drawing_at(&doc, &pos(0, 0)).unwrap().clone()
}

fn inserted_box() -> Drawing {
    let mut doc = doc_of(&["abcd"]);
    insert_text_box(&mut doc, &pos(0, 0)).unwrap();
    drawing_at(&doc, &pos(0, 0)).unwrap().clone()
}

fn plain(content: DrawingContent) -> Drawing {
    Drawing {
        size: (100, 50),
        content,
        float: None,
        alt: None,
        vml: true,
    }
}

fn group() -> Drawing {
    let mut drawing = inserted_shape(ShapeKind::Rectangle);
    drawing.content = DrawingContent::Graphic(Graphic::Group {
        group: Arc::new(Group {
            child_off: (0, 0),
            child_ext: (10, 10),
            children: vec![Child {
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
            }],
        }),
        xform: Xform::default(),
    });
    drawing
}

fn chart() -> Drawing {
    let mut drawing = inserted_shape(ShapeKind::Rectangle);
    drawing.content = DrawingContent::Graphic(Graphic::Chart(Arc::new(Default::default())));
    drawing
}

fn fragment_of(runs: Vec<Run>) -> Vec<Block> {
    vec![Block::paragraph(Paragraph {
        runs,
        ..Paragraph::default()
    })]
}

fn runs_of(blocks: &[Block]) -> Vec<&Run> {
    blocks
        .iter()
        .filter_map(Block::as_paragraph)
        .flat_map(|p| p.runs.iter())
        .collect()
}

#[test]
fn what_the_saver_can_write_stays_and_the_rest_goes() {
    let picture = plain(DrawingContent::Picture(crate::Picture {
        image: png(),
        crop: [0.0; 4],
    }));
    let ruby = object(
        Inline::Ruby(Arc::new(Ruby {
            text: "kan".into(),
            size: 6.0,
        })),
        "base",
    );
    let fragment = fragment_of(vec![
        object(Inline::Text, "ab"),
        drawing_run(picture),
        drawing_run(inserted_box()),
        drawing_run(inserted_shape(ShapeKind::Ellipse)),
        drawing_run(group()),
        drawing_run(chart()),
        drawing_run(plain(DrawingContent::Other("diagram".into()))),
        ruby,
        object(Inline::PageNumber(PageField::PageCount), "7"),
        object(Inline::Footnote(3), OBJECT),
    ]);
    let made = for_other_document(&fragment);
    // The group, the chart, the other drawing and the note reference.
    assert_eq!(made.removed, 4);
    let runs = runs_of(&made.blocks);
    let kinds: Vec<String> = runs
        .iter()
        .map(|r| match &r.kind {
            Inline::Text => format!("text {}", r.text),
            Inline::Drawing(d) => match &d.content {
                DrawingContent::Picture(_) => "picture".into(),
                DrawingContent::TextBox(_) => "box".into(),
                _ => "shape".into(),
            },
            Inline::PageNumber(_) => "page".into(),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(
        kinds,
        ["text ab", "picture", "box", "shape", "text base", "page"]
    );
    assert!(runs.iter().all(|r| r.source.is_none()));
    // The drawings are written as DrawingML now.
    assert!(runs.iter().all(|r| match &r.kind {
        Inline::Drawing(d) => !d.vml,
        _ => true,
    }));
}

#[test]
fn a_shape_the_saver_would_change_goes() {
    let mut custom = inserted_shape(ShapeKind::Rectangle);
    if let DrawingContent::Graphic(Graphic::Shape(shape)) = &mut custom.content {
        let mut s = (**shape).clone();
        s.look.geometry = Geometry::Custom(Vec::new());
        *shape = Arc::new(s);
    }
    let mut gradient = inserted_shape(ShapeKind::Rectangle);
    if let DrawingContent::Graphic(Graphic::Shape(shape)) = &mut gradient.content {
        let mut s = (**shape).clone();
        s.fill_other = true;
        *shape = Arc::new(s);
    }
    let mut vertical = inserted_box();
    if let DrawingContent::TextBox(b) = &mut vertical.content {
        b.direction = TextDir::Down;
    }
    let mut odd_picture = plain(DrawingContent::Picture(crate::Picture {
        image: Arc::from(&b"not an image"[..]),
        crop: [0.0; 4],
    }));
    odd_picture.vml = false;
    let made = for_other_document(&fragment_of(vec![
        drawing_run(custom),
        drawing_run(gradient),
        drawing_run(vertical),
        drawing_run(odd_picture),
    ]));
    assert_eq!(made.removed, 4);
    assert!(made.blocks.is_empty());
}

#[test]
fn text_with_a_removed_object_is_kept_and_counted() {
    let made = for_other_document(&fragment_of(vec![
        object(Inline::Text, "ab"),
        drawing_run(chart()),
    ]));
    assert_eq!(made.removed, 1);
    assert_eq!(runs_of(&made.blocks).len(), 1);
    // Nothing removed: nothing counted, an empty paragraph stays.
    let made = for_other_document(&fragment_of(Vec::new()));
    assert_eq!((made.removed, made.blocks.len()), (0, 1));
}

#[test]
fn the_content_of_a_text_box_is_prepared_too() {
    let mut boxed = inserted_box();
    if let DrawingContent::TextBox(b) = &mut boxed.content {
        let inner = Paragraph {
            runs: vec![object(Inline::Text, "in"), drawing_run(chart())],
            ..Paragraph::default()
        };
        b.blocks = vec![Block::paragraph(inner)];
    }
    let made = for_other_document(&fragment_of(vec![drawing_run(boxed)]));
    assert_eq!(made.removed, 1);
    let runs = runs_of(&made.blocks);
    let Inline::Drawing(d) = &runs[0].kind else {
        panic!("the box stays");
    };
    let DrawingContent::TextBox(b) = &d.content else {
        panic!("a box");
    };
    let inner = runs_of(&b.blocks);
    assert_eq!(inner.len(), 1);
    assert!(inner[0].source.is_none());
}
