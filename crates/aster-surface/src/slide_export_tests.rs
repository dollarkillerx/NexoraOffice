use std::sync::Arc;

use aster_slides::{
    Fill, Frame, Geometry, Link, LinkKind, Outline, Paragraph, Presentation, Role, Run, Shape,
    Slide, TextBody,
};

use super::*;

fn text_shape(frame: Frame, text: &str, size: f32) -> Shape {
    let mut shape = Shape::new(frame, Geometry::Rect, Role::Shape);
    shape.text = Some(TextBody {
        paragraphs: vec![Paragraph {
            runs: vec![Run::new(text, size)],
            ..Paragraph::default()
        }],
        ..TextBody::default()
    });
    shape
}

fn deck() -> Arc<Presentation> {
    let mut first = Slide {
        shapes: vec![text_shape(
            Frame::new(500_000, 300_000, 8_000_000, 1_200_000),
            "Quick brown fox",
            40.0,
        )],
        notes: Some("Remember the zebra".to_owned()),
        ..Slide::default()
    };
    let mut linked = Shape::new(
        Frame::new(500_000, 2_000_000, 3_000_000, 1_000_000),
        Geometry::Ellipse,
        Role::Shape,
    );
    linked.fill = Some(Fill::Solid([0x20, 0x80, 0xc0, 0xff]));
    linked.line = Some(Outline::new([0x10, 0x10, 0x10, 0xff], 12_700));
    linked.link = Some(Link::new(LinkKind::Address("https://example.org/".into())));
    first.shapes.push(linked);
    let hidden = Slide {
        shapes: vec![text_shape(
            Frame::new(500_000, 300_000, 8_000_000, 1_200_000),
            "Secret",
            40.0,
        )],
        hidden: true,
        ..Slide::default()
    };
    let mut third = Slide {
        shapes: vec![text_shape(
            Frame::new(500_000, 300_000, 8_000_000, 1_200_000),
            "日本語のテキスト",
            40.0,
        )],
        ..Slide::default()
    };
    let mut jump = Shape::new(
        Frame::new(500_000, 2_000_000, 1_000_000, 1_000_000),
        Geometry::Rect,
        Role::Shape,
    );
    jump.link = Some(Link::new(LinkKind::First));
    third.shapes.push(jump);
    Arc::new(Presentation {
        size: (9_144_000, 6_858_000),
        slides: vec![first, hidden, third],
        ..Presentation::default()
    })
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn count(haystack: &[u8], needle: &[u8]) -> usize {
    haystack
        .windows(needle.len())
        .filter(|w| *w == needle)
        .count()
}

fn pages(pdf: &[u8]) -> usize {
    count(pdf, b"/Type/Page") - count(pdf, b"/Type/Pages")
}

fn mapped(pdf: &[u8], c: char) -> bool {
    let mut units = [0u16; 2];
    let hex: String = c
        .encode_utf16(&mut units)
        .iter()
        .map(|unit| format!("{unit:04X}"))
        .collect();
    contains(pdf, hex.as_bytes()) || contains(pdf, hex.to_lowercase().as_bytes())
}

fn pdf(options: &SlidesPdfOptions) -> Result<Vec<u8>, SlideExportError> {
    export(&deck(), options, &mut |_, _| true, false)
}

#[test]
fn one_page_per_slide_in_the_slides_size_and_hidden_ones_are_left_out() {
    let bytes = pdf(&SlidesPdfOptions::default()).unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    assert_eq!(pages(&bytes), 2);
    // 9 144 000 by 6 858 000 EMU is 720 by 540 points.
    assert!(contains(&bytes, b"/MediaBox[0 0 720 540]"));
    let all = pdf(&SlidesPdfOptions {
        include_hidden: true,
        ..SlidesPdfOptions::default()
    })
    .unwrap();
    assert_eq!(pages(&all), 3);
}

#[test]
fn text_is_text_and_the_title_is_set() {
    let bytes = pdf(&SlidesPdfOptions {
        title: Some("Deck".into()),
        ..SlidesPdfOptions::default()
    })
    .unwrap();
    assert!(contains(&bytes, b"/ToUnicode"));
    assert!(contains(&bytes, b"/FontFile"));
    for c in ['Q', '日', '語', 'テ'] {
        assert!(mapped(&bytes, c), "{c} is not in a ToUnicode map");
    }
    assert!(contains(&bytes, b"/Title(Deck)"));
    assert!(!contains(&bytes, b"/Author"));
}

#[test]
fn links_become_annotations() {
    let bytes = pdf(&SlidesPdfOptions::default()).unwrap();
    assert_eq!(count(&bytes, b"/Subtype/Link"), 2);
    assert!(contains(&bytes, b"https://example.org/"));
}

#[test]
fn a_link_in_a_table_cell_becomes_an_annotation() {
    use aster_slides::{Table, TableCell, TableRow};
    let mut run = Run::new("cell link", 20.0);
    run.link = Some(Link::new(LinkKind::Address("https://cell.example/".into())));
    let linked = TableCell {
        text: Some(TextBody {
            paragraphs: vec![Paragraph {
                runs: vec![run],
                ..Paragraph::default()
            }],
            ..TextBody::default()
        }),
        ..TableCell::default()
    };
    let plain = TableCell {
        text: Some(TextBody {
            paragraphs: vec![Paragraph {
                runs: vec![Run::new("no link", 20.0)],
                ..Paragraph::default()
            }],
            ..TextBody::default()
        }),
        ..TableCell::default()
    };
    let mut table = Shape::new(
        Frame::new(500_000, 500_000, 6_000_000, 1_000_000),
        Geometry::Rect,
        Role::Table,
    );
    table.table = Some(Table {
        columns: vec![3_000_000, 3_000_000],
        rows: vec![TableRow {
            height: 1_000_000,
            cells: vec![plain, linked],
            ..Default::default()
        }],
        ..Default::default()
    });
    let slide = Slide {
        shapes: vec![table],
        ..Slide::default()
    };
    let deck = Arc::new(Presentation {
        size: (9_144_000, 6_858_000),
        slides: vec![slide],
        ..Presentation::default()
    });
    let bytes = export_slides_pdf(&deck, &SlidesPdfOptions::default(), &mut |_, _| true).unwrap();
    assert_eq!(count(&bytes, b"/Subtype/Link"), 1);
    assert!(contains(&bytes, b"https://cell.example/"));
}

#[test]
fn notes_follow_their_slide_on_pages_of_their_own() {
    let bytes = pdf(&SlidesPdfOptions {
        notes: true,
        ..SlidesPdfOptions::default()
    })
    .unwrap();
    assert_eq!(pages(&bytes), 3);
    assert!(mapped(&bytes, 'z'));
}

#[test]
fn nothing_to_export_and_cancelling_are_told() {
    let mut empty = (*deck()).clone();
    empty.slides.clear();
    assert_eq!(
        export(
            &Arc::new(empty),
            &SlidesPdfOptions::default(),
            &mut |_, _| true,
            false
        ),
        Err(SlideExportError::NothingToExport)
    );
    assert_eq!(
        export(
            &deck(),
            &SlidesPdfOptions::default(),
            &mut |_, _| false,
            false
        ),
        Err(SlideExportError::Cancelled)
    );
}

#[test]
fn a_gradient_a_shadow_and_a_rotated_shape_export_without_trouble() {
    let mut shape = Shape::new(
        Frame::new(500_000, 500_000, 3_000_000, 2_000_000),
        Geometry::Rect,
        Role::Shape,
    );
    shape.fill = Some(Fill::linear(
        vec![(0.0, [255, 0, 0, 255]), (1.0, [0, 0, 255, 255])],
        45.0,
    ));
    shape.rotation = 20.0;
    shape.shadow = Some(aster_slides::Shadow {
        color: [0, 0, 0, 128],
        blur: 76_200,
        distance: 38_100,
        direction: 45.0,
        rotate_with_shape: false,
    });
    let presentation = Arc::new(Presentation {
        size: (9_144_000, 6_858_000),
        slides: vec![Slide {
            shapes: vec![shape],
            ..Slide::default()
        }],
        ..Presentation::default()
    });
    let bytes = export(
        &presentation,
        &SlidesPdfOptions::default(),
        &mut |_, _| true,
        true,
    )
    .unwrap();
    assert_eq!(pages(&bytes), 1);
}

#[test]
fn the_picture_has_the_size_asked_for() {
    let presentation = deck();
    assert_eq!(picture_size(&presentation, 1920), (1920, 1440));
    let png = render_slide_png(&presentation, 0, 640).unwrap();
    let decoded = aster_image::decode(&png, 4096).unwrap();
    assert_eq!((decoded.width, decoded.height), (640, 480));
    assert_eq!(
        render_slide_png(&presentation, 9, 640),
        Err(SlideExportError::NothingToExport)
    );
    // Absurd widths are kept in range.
    assert_eq!(picture_size(&presentation, 1_000_000).0, 8_192);
}
