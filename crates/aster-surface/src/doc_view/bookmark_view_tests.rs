//! Link hints, typing over a bookmark, and hidden text in the view.

use std::sync::Arc;

use aster_writer::{Block, Document, Margins, Paragraph, Path, Pos, Run, RunLook, Section, Story};

use super::*;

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

fn doc_of(texts: &[&str]) -> Document {
    Document {
        body: Story {
            blocks: texts.iter().map(|t| pb(t)).collect(),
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

fn view_of(document: Document) -> DocView {
    let mut view = DocView::new(document);
    view.resize(600, 500, 1.0);
    view.set_zoom(Zoom::Percent(100.0));
    view
}

fn body(block: usize, offset: usize) -> Pos {
    Pos::new(Path::body(block), offset)
}

#[test]
fn a_hint_is_the_address_the_name_or_the_place_of_a_hidden_bookmark() {
    let long = "word ".repeat(40);
    let mut view = view_of(doc_of(&["first", &long]));
    view.set_selection(body(0, 0), body(0, 5));
    assert_eq!(view.add_bookmark("Mine"), Ok(true));
    view.set_selection(body(1, 0), body(1, 4));
    assert_eq!(view.add_bookmark("_Toc123"), Ok(true));
    assert_eq!(
        view.link_hint("https://example.org/a"),
        LinkHint::Address("https://example.org/a".to_owned())
    );
    assert_eq!(
        view.link_hint("#mine"),
        LinkHint::Bookmark("Mine".to_owned())
    );
    assert_eq!(
        view.link_hint("#Nowhere"),
        LinkHint::Missing("Nowhere".to_owned())
    );
    let LinkHint::Place { text, page } = view.link_hint("#_Toc123") else {
        panic!("a hidden bookmark gives its place");
    };
    assert_eq!(text.chars().count(), MAX_HINT_TEXT);
    assert!(text.ends_with('\u{2026}') && text.starts_with("word word"));
    assert_eq!(page.as_deref(), Some("1"));
}

#[test]
fn typing_over_the_whole_text_of_a_bookmark_removes_it_in_one_undo_step() {
    let mut view = view_of(doc_of(&["a word here"]));
    view.set_selection(body(0, 2), body(0, 6));
    assert_eq!(view.add_bookmark("Word"), Ok(true));
    view.set_selection(body(0, 2), body(0, 6));
    assert!(view.type_text("X"));
    assert!(view.document().bookmark("Word").is_none());
    assert_eq!(view.document().plain_text(), "a X here");
    assert!(view.undo());
    assert!(view.document().bookmark("Word").is_some());
    assert_eq!(view.document().plain_text(), "a word here");
    // Part of the text: it stays.
    view.set_selection(body(0, 2), body(0, 4));
    assert!(view.type_text("X"));
    assert!(view.document().bookmark("Word").is_some());
}
