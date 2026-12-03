//! Text that runs down or up the page in the PDF export.

use std::sync::Arc;

use aster_layout::Layouter;
use aster_writer::{
    Block, Cell, Document, Margins, Paragraph, Row, RowHeight, Run, RunLook, Section, Story, Table,
    TextDir,
};

use super::{DocPdfInfo, export};

fn look() -> RunLook {
    RunLook {
        size: 10.0,
        ..RunLook::default()
    }
}

fn document(direction: TextDir, text: &str) -> Document {
    let paragraph = Paragraph {
        runs: vec![Run::text(text, look())],
        base: look(),
        mark: look(),
        ..Paragraph::default()
    };
    let cell = Cell {
        blocks: vec![Block::paragraph(paragraph)],
        direction,
        ..Cell::default()
    };
    let table = Table {
        columns: vec![1_000],
        rows: vec![Row {
            cells: vec![cell],
            height: RowHeight::Exactly(2_000),
            ..Row::default()
        }],
        ..Table::default()
    };
    let section = Section {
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
    };
    Document {
        body: Story {
            blocks: vec![Block::table(table)],
            part: None,
        },
        last_section: Arc::new(section),
        ..Document::default()
    }
}

fn content(document: &Document) -> String {
    let layout = Layouter::new().layout(document);
    let bytes = export(&layout, document, &DocPdfInfo::default(), false, None).unwrap();
    // The matrices set by `cm` in the content streams, one per line, each
    // as its six numbers between spaces.
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let mut out = Vec::new();
    for line in text.lines() {
        let mut rest = line;
        while let Some(at) = rest.find(" cm") {
            let words: Vec<&str> = rest[..at].split_whitespace().collect();
            if words.len() >= 6 {
                out.push(format!(" {} ", words[words.len() - 6..].join(" ")));
            }
            rest = &rest[at + 3..];
        }
    }
    out.join("\n")
}

/// Turned text is text in the content stream under a rotation matrix, not
/// a picture.
#[test]
fn turned_text_is_real_text_under_a_rotation_matrix() {
    let down = content(&document(TextDir::Down, "ABCDEF"));
    assert!(down.contains(" 0 -1 -1 0 "), "a clockwise matrix: {down}");
    let up = content(&document(TextDir::Up, "ABCDEF"));
    assert!(up.contains(" 0 1 1 0 "), "a counter-clockwise matrix: {up}");
    let flat = content(&document(TextDir::Horizontal, "ABCDEF"));
    assert!(!flat.contains(" 0 -1 -1 0 ") && !flat.contains(" 0 1 1 0 "));
}

#[test]
fn upright_east_asian_characters_are_turned_back_one_by_one() {
    let text = content(&document(TextDir::DownUpright, "日本ab"));
    // The block's matrix, and a matrix turning back (the page's own flip)
    // for each of the two upright characters.
    assert!(text.matches(" 0 -1 -1 0 ").count() >= 1, "{text}");
    assert!(text.matches(" 1 0 0 -1 ").count() >= 2, "{text}");
    // The Latin letters are not turned back.
    let lying = content(&document(TextDir::DownUpright, "abcd"));
    assert!(lying.matches(" 1 0 0 -1 ").count() == 0, "{lying}");
}

/// The text of a vertical section is real text under a rotation matrix too,
/// and the page keeps its size.
#[test]
fn a_vertical_section_is_turned_text_in_the_pdf() {
    let paragraph = Paragraph {
        runs: vec![Run::text("ABCDEF", look())],
        base: look(),
        mark: look(),
        ..Paragraph::default()
    };
    let section = Section {
        page: (6_000, 4_000),
        vertical_text: true,
        direction: TextDir::Down,
        ..Section::default()
    };
    let document = Document {
        body: Story {
            blocks: vec![Block::paragraph(paragraph)],
            part: None,
        },
        last_section: Arc::new(section),
        ..Document::default()
    };
    let text = content(&document);
    assert!(text.contains(" 0 -1 -1 0 "), "{text}");
    let layout = Layouter::new().layout(&document);
    assert_eq!(
        (layout.pages[0].width, layout.pages[0].height),
        (300.0, 200.0)
    );
}
