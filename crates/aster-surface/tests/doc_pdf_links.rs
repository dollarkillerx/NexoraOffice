//! Links in the PDF: a link to a bookmark becomes a jump to the page and
//! place of the bookmark, links in headers, notes and text boxes are written
//! like those of the body, and the bytes are the same every time.

use std::sync::Arc;

use aster_layout::Layouter;
use aster_surface::doc_pdf::{DocPdfInfo, export_doc_pdf};
use aster_surface::doc_view::DocView;
use aster_writer::edit::{
    add_bookmark, ensure_marginal, insert_footnote, insert_text, insert_text_box, set_link,
};
use aster_writer::{
    Block, Document, Link, MarginalKind, MarginalSlot, Margins, Paragraph, Pos, Run, RunLook,
    Section, Story, StoryId,
};

fn info() -> DocPdfInfo {
    DocPdfInfo {
        title: Some("Links".into()),
        language: Some("en-US".into()),
    }
}

fn count(pdf: &[u8], needle: &[u8]) -> usize {
    pdf.windows(needle.len()).filter(|w| *w == needle).count()
}

fn link(target: &str) -> Link {
    Link {
        target: target.into(),
        tooltip: None,
    }
}

/// Three headings, each on a page of its own, with text after each.
fn headed() -> Document {
    let look = RunLook {
        size: 10.0,
        ..RunLook::default()
    };
    let mut blocks = Vec::new();
    for (i, name) in ["One", "Two", "Three"].iter().enumerate() {
        let mut p = Paragraph {
            runs: vec![Run::text(*name, look.clone())],
            base: look.clone(),
            mark: look.clone(),
            ..Paragraph::default()
        };
        p.props.outline_level = Some(0);
        p.props.page_break_before = i > 0;
        blocks.push(Block::paragraph(p));
        blocks.push(Block::paragraph(Paragraph {
            runs: vec![Run::text("text", look.clone())],
            base: look.clone(),
            mark: look.clone(),
            ..Paragraph::default()
        }));
    }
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
        body: Story { blocks, part: None },
        last_section: Arc::new(section),
        ..Document::default()
    }
}

#[test]
fn a_link_to_a_bookmark_is_a_jump_to_its_page() {
    let mut document = headed();
    let heads: Vec<_> = document.paragraphs().into_iter().map(|(p, _)| p).collect();
    let last = heads[4].clone();
    add_bookmark(
        &mut document,
        "Spot",
        &Pos::new(last.clone(), 0),
        &Pos::new(last, 5),
    )
    .unwrap();
    let first = heads[0].clone();
    set_link(
        &mut document,
        &Pos::new(first.clone(), 0),
        &Pos::new(first, 3),
        Some(link("#Spot")),
    );
    let layout = Layouter::new().layout(&document);
    assert!(layout.pages.len() >= 3);
    assert_eq!(layout.links(&document).len(), 1);
    let pdf = export_doc_pdf(&layout, &document, &info()).unwrap();
    assert_eq!(count(&pdf, b"/Link"), 1);
    assert!(count(&pdf, b"/XYZ") >= 1, "a jump to a place");
    // A link to a bookmark that is not there is not written.
    let mut missing = document.clone();
    let first = heads[0].clone();
    set_link(
        &mut missing,
        &Pos::new(first.clone(), 0),
        &Pos::new(first, 3),
        Some(link("#Nowhere")),
    );
    let layout = Layouter::new().layout(&missing);
    let pdf = export_doc_pdf(&layout, &missing, &info()).unwrap();
    assert_eq!(count(&pdf, b"/Link"), 0);
    // Deterministic.
    let layout = Layouter::new().layout(&document);
    assert_eq!(
        export_doc_pdf(&layout, &document, &info()).unwrap(),
        export_doc_pdf(&layout, &document, &info()).unwrap()
    );
}

#[test]
fn links_in_headers_notes_and_boxes_are_written_like_those_of_the_body() {
    let mut document = headed();
    // The header.
    let header = ensure_marginal(
        &mut document,
        0,
        MarginalKind::Header,
        MarginalSlot::Default,
    )
    .expect("a header");
    let start = document.story_end(header).unwrap();
    let end = insert_text(&mut document, &start, "Head", None);
    set_link(
        &mut document,
        &start,
        &end,
        Some(link("https://example.org/h")),
    );
    // A note.
    let at = document.end().unwrap();
    let selection = insert_footnote(&mut document, &at).expect("a note");
    let from = selection.focus.clone();
    let to = insert_text(&mut document, &from, "Note", None);
    set_link(
        &mut document,
        &from,
        &to,
        Some(link("https://example.org/n")),
    );
    // A text box.
    let at = Pos::new(document.paragraphs()[0].0.clone(), 0);
    let story = insert_text_box(&mut document, &at).expect("a box");
    assert!(matches!(story, StoryId::TextBox(_)));
    let from = document.story_start(story).unwrap();
    let to = insert_text(&mut document, &from, "Box", None);
    set_link(
        &mut document,
        &from,
        &to,
        Some(link("https://example.org/b")),
    );

    let layout = Layouter::new().layout(&document);
    let wanted = layout.links(&document).len();
    let pdf = export_doc_pdf(&layout, &document, &info()).unwrap();
    // A header is on every page; each of the others once.
    assert!(wanted >= 3, "{wanted} link rectangles");
    assert_eq!(count(&pdf, b"/Link"), wanted);
}

#[test]
fn a_table_of_contents_links_to_its_headings() {
    let mut view = DocView::new(headed());
    view.resize(600, 500, 1.0);
    assert_eq!(view.insert_toc(1..=3), Ok(true));
    let layout = Layouter::new().layout(view.document());
    let pdf = export_doc_pdf(&layout, view.document(), &info()).unwrap();
    assert_eq!(count(&pdf, b"/Link"), 3);
    assert_eq!(count(&pdf, b"/XYZ"), 3);
    assert_eq!(
        pdf,
        export_doc_pdf(&layout, view.document(), &info()).unwrap()
    );
}
