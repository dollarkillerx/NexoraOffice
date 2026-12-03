//! Sections whose lines run down or up the page (`w:textDirection` of the
//! section).

use std::sync::Arc;

use aster_writer::*;

use crate::{Item, Layout, Layouter, Turn};

fn look() -> RunLook {
    RunLook {
        size: 10.0,
        ..RunLook::default()
    }
}

fn pb(text: &str) -> Block {
    Block::paragraph(Paragraph {
        runs: vec![Run::text(text, look())],
        base: look(),
        mark: look(),
        ..Paragraph::default()
    })
}

/// 300 by 200 points, 20-point margins (a 160-point body height, 260 wide).
fn section(direction: TextDir) -> Section {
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
        vertical_text: direction.is_vertical(),
        direction,
        ..Section::default()
    }
}

fn doc(direction: TextDir, blocks: Vec<Block>) -> Document {
    Document {
        body: Story { blocks, part: None },
        last_section: Arc::new(section(direction)),
        ..Document::default()
    }
}

fn lay(document: &Document) -> Layout {
    Layouter::new().layout(document)
}

fn at(block: usize, offset: usize) -> Pos {
    Pos::new(Path::body(block), offset)
}

#[test]
fn lines_run_down_the_page_and_stack_from_the_right() {
    let layout = lay(&doc(
        TextDir::Down,
        vec![pb("first paragraph"), pb("second")],
    ));
    // The page keeps its size.
    assert_eq!(layout.pages.len(), 1);
    assert_eq!(
        (layout.pages[0].width, layout.pages[0].height),
        (300.0, 200.0)
    );
    let a = layout.caret(&at(0, 0)).unwrap();
    let b = layout.caret(&at(0, 5)).unwrap();
    let c = layout.caret(&at(1, 0)).unwrap();
    assert!(a.is_flat() && b.is_flat());
    // The first line starts at the top of the text area, against its right
    // edge, and goes down.
    assert!((a.top - 20.0).abs() < 0.01, "{a:?}");
    assert!((a.x + a.width - 280.0).abs() < 0.01, "{a:?}");
    assert!(b.top > a.top + 10.0, "{a:?} {b:?}");
    // The next paragraph is a line to the left of it.
    assert!(
        (c.top - 20.0).abs() < 0.01 && c.x + c.width <= a.x + 0.01,
        "{c:?}"
    );
    // All of it is turned text.
    let turned = layout.pages[0]
        .items
        .iter()
        .filter(|i| matches!(i, Item::Text(t) if t.turn == Turn::Cw))
        .count();
    assert_eq!(turned, 2);
}

#[test]
fn lines_that_run_up_stack_from_the_left() {
    let layout = lay(&doc(TextDir::Up, vec![pb("first paragraph"), pb("second")]));
    let a = layout.caret(&at(0, 0)).unwrap();
    let b = layout.caret(&at(0, 5)).unwrap();
    let c = layout.caret(&at(1, 0)).unwrap();
    // From the bottom edge of the text area up, from its left edge to the
    // right.
    assert!((a.top - 180.0).abs() < 0.01, "{a:?}");
    assert!((a.x - 20.0).abs() < 0.01, "{a:?}");
    assert!(b.top < a.top - 10.0, "{a:?} {b:?}");
    assert!(c.x >= a.x + a.width - 0.01, "{c:?}");
}

#[test]
fn a_page_that_is_full_goes_on_on_the_next_page_at_the_right_edge() {
    let long = "word ".repeat(300);
    let layout = lay(&doc(TextDir::DownUpright, vec![pb(&long), pb("end")]));
    assert!(layout.pages.len() >= 2, "{}", layout.pages.len());
    let last = layout.caret(&at(1, 0)).unwrap();
    assert_eq!(last.page, layout.pages.len() - 1);
    let first_on_second = (0..long.len())
        .map(|o| layout.caret(&at(0, o)).unwrap())
        .find(|c| c.page == 1)
        .expect("text on the second page");
    assert!(
        (first_on_second.x + first_on_second.width - 280.0).abs() < 0.01
            && (first_on_second.top - 20.0).abs() < 0.01,
        "{first_on_second:?}"
    );
    // Every place is on its page.
    for o in (0..long.len()).step_by(7) {
        let c = layout.caret(&at(0, o)).unwrap();
        assert!(
            c.x >= 0.0 && c.x + c.width <= 300.01 && c.top >= 0.0 && c.top <= 200.0,
            "{o}: {c:?}"
        );
    }
}

#[test]
fn clicks_find_places_in_a_vertical_section() {
    let layout = lay(&doc(TextDir::Down, vec![pb("hello world"), pb("second")]));
    for (block, len) in [(0, 11), (1, 6)] {
        for offset in [0, 3, len] {
            let caret = layout.caret(&at(block, offset)).unwrap();
            let hit = layout
                .hit(caret.page, caret.x + caret.width / 2.0, caret.top + 0.5)
                .unwrap();
            assert_eq!(hit, at(block, offset), "{block} {offset}");
        }
    }
}

#[test]
fn headers_and_footers_stay_horizontal_on_a_vertical_page() {
    let mut document = doc(TextDir::Down, vec![pb("body text of the page")]);
    document.marginals = vec![
        Arc::new(Story {
            blocks: vec![pb("Head")],
            part: None,
        }),
        Arc::new(Story {
            blocks: vec![pb("Foot")],
            part: None,
        }),
    ];
    let mut s = section(TextDir::Down);
    s.headers.default = Some(0);
    s.footers.default = Some(1);
    document.last_section = Arc::new(s);
    let layout = lay(&document);
    let header = layout
        .caret_on(
            Some(0),
            &Pos::new(Path::in_story(StoryId::Marginal(0), 0), 2),
        )
        .unwrap();
    let footer = layout
        .caret_on(
            Some(0),
            &Pos::new(Path::in_story(StoryId::Marginal(1), 0), 2),
        )
        .unwrap();
    // Upright carets, at the top and at the bottom of the page.
    assert!(
        !header.is_flat() && !footer.is_flat(),
        "{header:?} {footer:?}"
    );
    assert!(header.top < 30.0, "{header:?}");
    assert!(footer.top > 160.0, "{footer:?}");
    let info = layout.page_info(0).unwrap();
    assert_eq!((info.margin.x0, info.margin.y0), (20.0, 20.0));
    // The text of the body is turned; the header's is not.
    let (turned, plain) = layout.pages[0]
        .items
        .iter()
        .fold((0, 0), |(t, p), i| match i {
            Item::Text(text) if text.turn.is_turned() => (t + 1, p),
            Item::Text(_) => (t, p + 1),
            _ => (t, p),
        });
    assert_eq!((turned, plain), (1, 2));
}

#[test]
fn a_table_in_a_vertical_section_is_turned_with_the_text() {
    let cell = |text: &str| Cell {
        blocks: vec![pb(text)],
        ..Cell::default()
    };
    let table = Table {
        columns: vec![1_000, 1_000],
        rows: vec![Row {
            cells: vec![cell("one"), cell("two")],
            ..Row::default()
        }],
        ..Table::default()
    };
    let layout = lay(&doc(TextDir::Down, vec![Block::table(table), pb("after")]));
    let a = layout
        .caret(&Pos::new(Path::body(0).cell_block(0, 0, 0), 0))
        .unwrap();
    let b = layout
        .caret(&Pos::new(Path::body(0).cell_block(0, 1, 0), 0))
        .unwrap();
    // The cells follow one another down the page.
    assert!(b.top > a.top + 40.0, "{a:?} {b:?}");
    assert!(a.is_flat());
}

#[test]
fn a_section_that_is_not_vertical_is_laid_out_as_before() {
    let layout = lay(&doc(TextDir::Horizontal, vec![pb("plain text")]));
    let caret = layout.caret(&at(0, 3)).unwrap();
    assert!(!caret.is_flat());
    assert!(
        layout.pages[0]
            .items
            .iter()
            .all(|i| !matches!(i, Item::Text(t) if t.turn.is_turned()))
    );
}

fn picture(w: f64, h: f64, float: Float) -> Run {
    Run::object(
        Inline::Drawing(Arc::new(Drawing {
            size: ((w * 12_700.0) as i64, (h * 12_700.0) as i64),
            content: DrawingContent::Picture(Picture {
                image: Arc::from(vec![0u8; 4]),
                crop: [0.0; 4],
            }),
            float: Some(float),
            alt: None,
            vml: false,
        })),
        look(),
    )
}

#[test]
fn a_floating_picture_keeps_its_place_on_the_real_page_and_text_ignores_it() {
    let float = Float {
        x: FloatAxis {
            from: FloatFrom::Page,
            at: FloatAt::Offset(40 * 12_700),
        },
        y: FloatAxis {
            from: FloatFrom::Page,
            at: FloatAt::Offset(60 * 12_700),
        },
        wrap: Wrap::Square,
        wrap_text: WrapText::BothSides,
        behind: false,
        distance: [0; 4],
        polygon: None,
    };
    let paragraph = Paragraph {
        runs: vec![
            picture(30.0, 20.0, float),
            Run::text("some text that goes past the picture ", look()),
        ],
        base: look(),
        mark: look(),
        ..Paragraph::default()
    };
    let with = lay(&doc(TextDir::Down, vec![Block::paragraph(paragraph)]));
    let rect = with.pages[0]
        .items
        .iter()
        .find_map(|i| match i {
            Item::Picture(p) => Some(p.rect),
            _ => None,
        })
        .expect("the picture");
    // 40 from the left, 60 from the top of the real page, upright.
    assert!(
        (rect.x0 - 40.0).abs() < 0.01 && (rect.y0 - 60.0).abs() < 0.01,
        "{rect:?}"
    );
    assert!((rect.width() - 30.0).abs() < 0.01 && (rect.height() - 20.0).abs() < 0.01);
    // The text is where it would be without the picture.
    let without = lay(&doc(
        TextDir::Down,
        vec![pb("some text that goes past the picture ")],
    ));
    let object = aster_writer::OBJECT.len();
    let end_with = with.caret(&at(0, 30 + object)).unwrap();
    let end_without = without.caret(&at(0, 30)).unwrap();
    assert_eq!((end_with.x, end_with.top), (end_without.x, end_without.top));
}
