//! Text boxes that fit their text, and the crop of a picture in the layout.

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

fn float(wrap: Wrap) -> Float {
    Float {
        wrap_text: WrapText::BothSides,
        x: FloatAxis {
            from: FloatFrom::Margin,
            at: FloatAt::Offset(20 * 12_700),
        },
        y: FloatAxis {
            from: FloatFrom::Paragraph,
            at: FloatAt::Offset(10 * 12_700),
        },
        wrap,
        behind: false,
        distance: [0; 4],
        polygon: None,
    }
}

fn boxed(
    blocks: Vec<Block>,
    size: (i64, i64),
    insets: [i64; 4],
    autofit: bool,
    float: Option<Float>,
) -> Run {
    Run::object(
        Inline::Drawing(Arc::new(Drawing {
            size,
            content: DrawingContent::TextBox(TextBox {
                blocks,
                fill: None,
                line: None,
                insets,
                autofit,
                shape: None,
                direction: Default::default(),
            }),
            float,
            alt: None,
            vml: false,
        })),
        look(),
    )
}

/// A paragraph with `text` and a box after it.
fn anchor(text: &str, run: Run) -> Block {
    let mut p = paragraph(text);
    p.runs.push(run);
    Block::paragraph(p)
}

const PT: i64 = 12_700;

fn frame_height(layout: &Layout) -> f32 {
    layout
        .text_boxes(0)
        .first()
        .expect("a box on the page")
        .1
        .height()
}

fn box_id() -> StoryId {
    StoryId::TextBox(TextBoxId {
        host: TextBoxHost::Body,
        nth: 0,
    })
}

#[test]
fn a_box_that_fits_is_as_tall_as_its_text_and_one_that_does_not_keeps_its_height() {
    let run = |fit: bool| {
        anchor(
            "anchor",
            boxed(
                vec![pb("one line")],
                (120 * PT, 80 * PT),
                [0; 4],
                fit,
                Some(float(Wrap::None)),
            ),
        )
    };
    let fixed = lay(&doc(vec![run(false)]));
    assert!((frame_height(&fixed) - 80.0).abs() < 0.01);
    assert_eq!(fixed.fitted_height(box_id()), None);
    let fitted = lay(&doc(vec![run(true)]));
    let height = frame_height(&fitted);
    assert!(height > 5.0 && height < 20.0, "{height}");
    assert_eq!(fitted.fitted_height(box_id()), Some(height));
    // The width is as it was.
    let (_, frame) = fitted.text_boxes(0)[0];
    assert!((frame.width() - 120.0).abs() < 0.01);
}

#[test]
fn a_box_that_fits_grows_with_its_text_and_counts_its_insets() {
    let make = |blocks: Vec<Block>, insets: [i64; 4]| {
        lay(&doc(vec![anchor(
            "anchor",
            boxed(
                blocks,
                (120 * PT, 10 * PT),
                insets,
                true,
                Some(float(Wrap::None)),
            ),
        )]))
    };
    let one = frame_height(&make(vec![pb("one")], [0; 4]));
    let three = frame_height(&make(vec![pb("one"), pb("two"), pb("three")], [0; 4]));
    assert!(three > 2.5 * one && three < 3.5 * one, "{one} {three}");
    // The insets above and below are added.
    let padded = frame_height(&make(vec![pb("one")], [0, 6 * PT, 0, 4 * PT]));
    assert!((padded - one - 10.0).abs() < 0.05, "{one} {padded}");
    // A narrow box wraps its text and is taller for it.
    let long = "word ".repeat(30);
    let wide = lay(&doc(vec![anchor(
        "a",
        boxed(
            vec![pb(&long)],
            (300 * PT, PT),
            [0; 4],
            true,
            Some(float(Wrap::None)),
        ),
    )]));
    let narrow = lay(&doc(vec![anchor(
        "a",
        boxed(
            vec![pb(&long)],
            (60 * PT, PT),
            [0; 4],
            true,
            Some(float(Wrap::None)),
        ),
    )]));
    assert!(frame_height(&narrow) > 3.0 * frame_height(&wide));
    // And nothing of its text is cut off: every paragraph of the box has
    // its lines inside the frame.
    let (_, frame) = narrow.text_boxes(0)[0];
    let end = narrow
        .caret(&Pos::new(Path::in_story(box_id(), 0), long.len()))
        .unwrap();
    assert!(end.top + end.height <= frame.y1 + 0.01, "{end:?} {frame:?}");
}

#[test]
fn a_box_in_the_line_that_fits_makes_its_line_as_tall_as_it_is() {
    let tall = lay(&doc(vec![
        anchor(
            "x",
            boxed(
                vec![pb("a"), pb("b"), pb("c"), pb("d")],
                (60 * PT, 5 * PT),
                [0; 4],
                true,
                None,
            ),
        ),
        pb("after"),
    ]));
    let short = lay(&doc(vec![
        anchor(
            "x",
            boxed(
                vec![pb("a"), pb("b"), pb("c"), pb("d")],
                (60 * PT, 5 * PT),
                [0; 4],
                false,
                None,
            ),
        ),
        pb("after"),
    ]));
    let after = |layout: &Layout| layout.caret(&Pos::new(Path::body(1), 0)).unwrap().top;
    // Four lines of text are taller than the 5 points the file says.
    assert!(after(&tall) > after(&short) + 20.0);
    let frame = tall.text_boxes(0)[0].1;
    assert!(frame.height() > 30.0, "{frame:?}");
}

#[test]
fn text_beside_a_floating_box_that_fits_keeps_clear_of_its_fitted_height() {
    let long = "word ".repeat(80);
    let make = |fit: bool| {
        let mut p = paragraph(&long);
        p.runs.insert(
            0,
            boxed(
                vec![pb("a"), pb("b"), pb("c"), pb("d"), pb("e")],
                (100 * PT, 5 * PT),
                [0; 4],
                fit,
                Some(Float {
                    x: FloatAxis {
                        from: FloatFrom::Margin,
                        at: FloatAt::Start,
                    },
                    y: FloatAxis {
                        from: FloatFrom::Paragraph,
                        at: FloatAt::Offset(0),
                    },
                    ..float(Wrap::Square)
                }),
            ),
        );
        lay(&doc(vec![Block::paragraph(p)]))
    };
    // The text runs beside the box in a narrower column for as long as the
    // box is tall: with the taller (fitted) box it takes more lines, so the
    // end of the paragraph is lower.
    let end = |layout: &Layout| {
        let len = long.len() + OBJECT.len();
        layout.caret(&Pos::new(Path::body(0), len)).unwrap().top
    };
    assert!(end(&make(true)) > end(&make(false)) + 5.0);
}

#[test]
fn the_fitted_height_follows_the_text_when_the_document_is_laid_out_again() {
    let make = |lines: usize| {
        let blocks: Vec<Block> = (0..lines).map(|i| pb(&format!("line {i}"))).collect();
        doc(vec![anchor(
            "anchor",
            boxed(
                blocks,
                (120 * PT, PT),
                [0; 4],
                true,
                Some(float(Wrap::None)),
            ),
        )])
    };
    let mut layouter = Layouter::new();
    let first = layouter.layout(&make(1));
    let second = layouter.layout(&make(4));
    assert!(frame_height(&second) > 3.0 * frame_height(&first));
    let third = layouter.layout(&make(1));
    assert!((frame_height(&third) - frame_height(&first)).abs() < 0.01);
    assert_eq!(third.fitted_height(box_id()), Some(frame_height(&third)));
    // The same document again: nothing new is shaped.
    let document = make(2);
    layouter.layout(&document);
    let shaped = layouter.shaped_count();
    layouter.layout(&document);
    assert_eq!(layouter.shaped_count(), shaped);
}

#[test]
fn a_picture_item_has_the_crop_and_the_size_of_the_drawing() {
    let picture = Drawing {
        size: (60 * PT, 20 * PT),
        content: DrawingContent::Picture(Picture {
            image: Arc::from(vec![1u8, 2, 3]),
            crop: [0.25, 0.0, 0.25, 0.5],
        }),
        float: None,
        alt: None,
        vml: false,
    };
    let mut p = paragraph("pic ");
    p.runs
        .push(Run::object(Inline::Drawing(Arc::new(picture)), look()));
    let layout = lay(&doc(vec![Block::paragraph(p)]));
    let item = layout.pages[0]
        .items
        .iter()
        .find_map(|item| match item {
            Item::Picture(p) => Some(p.clone()),
            _ => None,
        })
        .expect("a picture");
    assert_eq!(item.crop, [0.25, 0.0, 0.25, 0.5]);
    // The rectangle is the size the drawing says (the part that is shown),
    // not that of the whole picture.
    assert!((item.rect.width() - 60.0).abs() < 0.01);
    assert!((item.rect.height() - 20.0).abs() < 0.01);
}
