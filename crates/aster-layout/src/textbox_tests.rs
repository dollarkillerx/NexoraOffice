//! Pointing at text in text boxes.

use std::sync::Arc;

use aster_writer::*;

use crate::{Item, Layout, Layouter};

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

fn small() -> Section {
    Section {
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
    }
}

fn doc(blocks: Vec<Block>) -> Document {
    Document {
        body: Story { blocks, part: None },
        last_section: Arc::new(small()),
        ..Document::default()
    }
}

fn lay(document: &Document) -> Layout {
    Layouter::new().layout(document)
}

fn float() -> Float {
    Float {
        wrap_text: aster_writer::WrapText::BothSides,
        x: FloatAxis {
            from: FloatFrom::Margin,
            at: FloatAt::Offset(20 * 12_700),
        },
        y: FloatAxis {
            from: FloatFrom::Paragraph,
            at: FloatAt::Offset(10 * 12_700),
        },
        wrap: Wrap::None,
        behind: false,
        distance: [0; 4],
        polygon: None,
    }
}

/// A floating box 120 by 50 points holding `blocks`, in a paragraph.
fn anchor(text: &str, blocks: Vec<Block>) -> Block {
    let drawing = Drawing {
        size: (120 * 12_700, 50 * 12_700),
        content: DrawingContent::TextBox(TextBox {
            blocks,
            fill: None,
            line: None,
            insets: [0; 4],
            autofit: false,
            shape: None,
            direction: Default::default(),
        }),
        float: Some(float()),
        alt: None,
        vml: false,
    };
    let mut p = paragraph(text);
    p.runs
        .push(Run::object(Inline::Drawing(Arc::new(drawing)), look()));
    Block::paragraph(p)
}

fn box_id(host: TextBoxHost, nth: u32) -> StoryId {
    StoryId::TextBox(TextBoxId { host, nth })
}

fn pos_in(id: StoryId, block: usize, offset: usize) -> Pos {
    Pos::new(Path::in_story(id, block), offset)
}

#[test]
fn the_text_of_a_box_in_the_body_can_be_pointed_at() {
    let document = doc(vec![
        pb("before"),
        anchor("anchor", vec![pb("first line"), pb("second line")]),
    ]);
    let layout = lay(&document);
    let id = box_id(TextBoxHost::Body, 0);
    let boxes = layout.text_boxes(0);
    assert_eq!(boxes.len(), 1);
    assert_eq!(boxes[0].0, id);
    let frame = boxes[0].1;
    assert!((frame.width() - 120.0).abs() < 0.01 && (frame.height() - 50.0).abs() < 0.01);

    let caret = layout.caret(&pos_in(id, 0, 3)).unwrap();
    assert!(frame.contains(caret.x, caret.top + 1.0), "{caret:?}");
    let second = layout.caret(&pos_in(id, 1, 0)).unwrap();
    assert!(second.top > caret.top);
    // A click finds the place again; the body is not answered for it.
    let hit = layout
        .hit_in(0, id, caret.x + 0.2, caret.top + caret.height / 2.0)
        .unwrap();
    assert_eq!(hit, pos_in(id, 0, 3));
    let body = layout.hit(0, caret.x, caret.top + 2.0).unwrap();
    assert_eq!(body.path.story, StoryId::Body);
    // Selection rectangles, line ends, up and down stay in the box.
    let rects = layout.selection(&pos_in(id, 0, 0), &pos_in(id, 1, 4));
    assert!(rects.len() >= 2);
    assert!(rects.iter().all(|(_, r)| frame.contains(r.x0, r.y0)));
    assert_eq!(
        layout.line_end(&pos_in(id, 0, 2)).unwrap(),
        pos_in(id, 0, 10)
    );
    assert_eq!(
        layout.line_start(&pos_in(id, 1, 5)).unwrap(),
        pos_in(id, 1, 0)
    );
    let down = layout.below(&pos_in(id, 0, 3), caret.x).unwrap();
    assert_eq!(down.path, Path::in_story(id, 1));
    assert!(layout.below(&pos_in(id, 1, 3), caret.x).is_none());
    let up = layout.above(&pos_in(id, 1, 3), caret.x).unwrap();
    assert_eq!(up.path, Path::in_story(id, 0));
    assert!(layout.above(&pos_in(id, 0, 3), caret.x).is_none());
    // A selection does not go from the box to the body.
    assert!(
        layout
            .selection(&pos_in(id, 0, 0), &Pos::new(Path::body(0), 3))
            .is_empty()
    );
}

#[test]
fn text_beyond_the_frame_keeps_a_caret_on_its_edge() {
    let lines: Vec<Block> = (0..12).map(|i| pb(&format!("row {i}"))).collect();
    let document = doc(vec![anchor("anchor", lines)]);
    let layout = lay(&document);
    let id = box_id(TextBoxHost::Body, 0);
    let frame = layout.text_boxes(0)[0].1;
    let caret = layout.caret(&pos_in(id, 11, 2)).unwrap();
    assert!(caret.top >= frame.y0 && caret.top + caret.height <= frame.y1 + 0.01);
    assert!(caret.height >= 1.0);
    // The lines that show are the ones a click lands on.
    let low = layout
        .hit_in(0, id, frame.x0 + 5.0, frame.y1 - 1.0)
        .unwrap();
    assert!(low.path.top() < 6, "{low:?}");
    // What is cut off has no selection rectangle.
    let rects = layout.selection(&pos_in(id, 10, 0), &pos_in(id, 11, 3));
    assert!(rects.is_empty(), "{rects:?}");
}

#[test]
fn a_box_in_a_header_is_on_every_page() {
    let mut document = doc((0..40).map(|i| pb(&format!("line {i}"))).collect());
    document.marginals = vec![Arc::new(Story {
        blocks: vec![anchor("head", vec![pb("in the header")])],
        part: None,
    })];
    let mut section = small();
    section.headers.default = Some(0);
    document.last_section = Arc::new(section);
    let layout = lay(&document);
    assert!(layout.pages.len() >= 2);
    let id = box_id(TextBoxHost::Marginal(0), 0);
    for page in 0..layout.pages.len() {
        let caret = layout.caret_on(Some(page), &pos_in(id, 0, 2)).unwrap();
        assert_eq!(caret.page, page);
        assert!(layout.text_boxes(page).iter().any(|(s, _)| *s == id));
        let hit = layout
            .hit_in(page, id, caret.x + 0.2, caret.top + 2.0)
            .unwrap();
        assert_eq!(hit, pos_in(id, 0, 2));
    }
    assert_eq!(layout.pages_of(&pos_in(id, 0, 0)).len(), layout.pages.len());
}

#[test]
fn a_box_in_a_table_cell_and_a_picture_in_a_box_are_found() {
    let picture = Drawing {
        size: (20 * 12_700, 10 * 12_700),
        content: DrawingContent::Picture(Picture {
            image: Arc::from(vec![1u8, 2, 3]),
            crop: [0.0; 4],
        }),
        float: None,
        alt: None,
        vml: false,
    };
    let mut with_picture = paragraph("pic ");
    with_picture
        .runs
        .push(Run::object(Inline::Drawing(Arc::new(picture)), look()));
    let inner = Block::paragraph(with_picture);
    let cell = Cell {
        blocks: vec![anchor("cell", vec![inner, pb("more")])],
        span: 1,
        ..Cell::default()
    };
    let table = Block::table(Table {
        columns: vec![4_000],
        rows: vec![Row {
            cells: vec![cell],
            ..Row::default()
        }],
        ..Table::default()
    });
    let document = doc(vec![pb("top"), table]);
    let layout = lay(&document);
    let sites = document.text_box_sites();
    assert_eq!(sites.len(), 1);
    let id = sites[0].id;
    assert_eq!(id, box_id(TextBoxHost::Body, 0));
    assert!(layout.caret(&pos_in(id, 1, 1)).is_some());
    // The picture knows where its drawing is: the paragraph in the box and
    // the offset of its object character.
    let found: Vec<_> = layout.pages[0]
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Picture(p) => p.source.clone(),
            _ => None,
        })
        .collect();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].path, Path::in_story(id, 0));
    assert_eq!(found[0].offset, 4);
}
