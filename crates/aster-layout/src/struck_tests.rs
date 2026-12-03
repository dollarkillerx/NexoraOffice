//! A text box or picture deleted while tracking: laid out, tinted and struck
//! through, and not editable.

use std::sync::Arc;

use aster_writer::*;

use crate::{Item, Layout, Layouter};

fn look() -> RunLook {
    RunLook {
        size: 10.0,
        ..RunLook::default()
    }
}

fn paragraph(runs: Vec<Run>) -> Paragraph {
    Paragraph {
        runs,
        base: look(),
        mark: look(),
        ..Paragraph::default()
    }
}

fn float() -> Float {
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
        wrap: Wrap::None,
        behind: false,
        distance: [0; 4],
        polygon: None,
    }
}

fn text_box(float: Option<Float>) -> Run {
    let drawing = Drawing {
        size: (120 * 12_700, 50 * 12_700),
        content: DrawingContent::TextBox(TextBox {
            blocks: vec![Block::paragraph(paragraph(vec![Run::text(
                "inside",
                look(),
            )]))],
            fill: None,
            line: None,
            insets: [0; 4],
            autofit: false,
            shape: None,
            direction: aster_writer::TextDir::Horizontal,
        }),
        float,
        alt: None,
        vml: false,
    };
    Run::object(Inline::Drawing(Arc::new(drawing)), look())
}

fn deletion(runs: Vec<Run>) -> Run {
    let mut run = Run::object(Inline::Marker, look());
    run.annotation = Some(Annotation::Deleted(Arc::new(Deleted {
        change: Change {
            id: 1,
            author: Arc::from("Ann"),
            date: None,
            moved: false,
        },
        runs,
        base: look(),
        inside: None,
    })));
    run
}

fn doc(runs: Vec<Run>) -> Document {
    Document {
        body: Story {
            blocks: vec![Block::paragraph(paragraph(runs))],
            part: None,
        },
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

fn lay(document: &Document, markup: bool) -> Layout {
    let mut layouter = Layouter::new();
    layouter.set_markup(markup);
    layouter.layout(document)
}

/// The tints (opacity `TINT`) and the diagonal lines on the first page.
fn marks(layout: &Layout) -> (usize, usize) {
    let mut tints = 0;
    let mut diagonals = 0;
    for item in &layout.pages[0].items {
        match item {
            Item::Fill { color, .. } if color[3] == crate::struck::TINT => tints += 1,
            Item::Rule { from, to, .. } if from.0 != to.0 && from.1 != to.1 => diagonals += 1,
            _ => {}
        }
    }
    (tints, diagonals)
}

#[test]
fn a_deleted_floating_box_is_tinted_and_struck_through_and_has_no_story() {
    let document = doc(vec![
        Run::text("before", look()),
        deletion(vec![text_box(Some(float()))]),
    ]);
    let layout = lay(&document, true);
    assert_eq!(marks(&layout), (1, 1));
    assert!(layout.text_boxes(0).is_empty());
    // Markup off: as if the deletion was accepted.
    assert_eq!(marks(&lay(&document, false)), (0, 0));
}

#[test]
fn a_deleted_inline_drawing_is_marked_too() {
    let document = doc(vec![
        Run::text("before", look()),
        deletion(vec![text_box(None)]),
    ]);
    assert_eq!(marks(&lay(&document, true)), (1, 1));
}

#[test]
fn a_live_box_next_to_a_deleted_one_keeps_its_story() {
    let document = doc(vec![
        Run::text("a", look()),
        deletion(vec![text_box(Some(float()))]),
        text_box(Some(float())),
    ]);
    let layout = lay(&document, true);
    assert_eq!(layout.text_boxes(0).len(), 1);
    assert_eq!(marks(&layout), (1, 1));
}

/// The index of the last item of the first page that `pick` takes.
fn last(layout: &Layout, pick: impl Fn(&Item) -> bool) -> Option<usize> {
    layout.pages[0].items.iter().rposition(pick)
}

fn is_diagonal(item: &Item) -> bool {
    matches!(item, Item::Rule { from, to, .. } if from.0 != to.0 && from.1 != to.1)
}

#[test]
fn the_tint_and_the_line_are_drawn_over_the_drawing_in_front_of_the_text() {
    let document = doc(vec![
        Run::text("before", look()),
        deletion(vec![text_box(Some(float()))]),
    ]);
    let layout = lay(&document, true);
    let line = last(&layout, is_diagonal).expect("the diagonal");
    let tint = last(
        &layout,
        |i| matches!(i, Item::Fill { color, .. } if color[3] == crate::struck::TINT),
    )
    .expect("the tint");
    let frame = last(&layout, |i| matches!(i, Item::Frame(_))).expect("the box");
    let text = last(&layout, |i| matches!(i, Item::Text(_))).expect("the text");
    assert!(frame < tint && tint < line, "{frame} {tint} {line}");
    assert!(text < tint, "the text of the box is under the tint");
}
