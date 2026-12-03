//! Bookmarks and tables of contents through the view.

use std::sync::Arc;

use aster_writer::edit::same_content;
use aster_writer::{
    Annotation, Block, Document, Inline, Margins, NumberFormat, Paragraph, Path, Pos, Run, RunLook,
    Section, Story,
};

use super::*;
use crate::text_surface::ImeEvent;

fn look() -> RunLook {
    RunLook {
        size: 10.0,
        ..RunLook::default()
    }
}

fn para(s: &str) -> Block {
    Block::paragraph(Paragraph {
        runs: vec![Run::text(s, look())],
        base: look(),
        mark: look(),
        ..Paragraph::default()
    })
}

fn heading(s: &str, level: u8) -> Block {
    let mut p = Paragraph {
        runs: vec![Run::text(s, look())],
        base: look(),
        mark: look(),
        ..Paragraph::default()
    };
    p.props.outline_level = Some(level - 1);
    p.props.page_break_before = true;
    Block::paragraph(p)
}

fn pos(block: usize, offset: usize) -> Pos {
    Pos::new(Path::body(block), offset)
}

/// A small page, a few headings each on a page of its own (they break the
/// page) and text between them.
fn headed(section: Section) -> Document {
    let blocks = vec![
        para("Title"),
        heading("Alpha", 1),
        para("alpha text"),
        heading("Beta", 2),
        para("beta text"),
        heading("Gamma", 1),
        para("gamma text"),
        heading("Delta", 4),
    ];
    Document {
        body: Story { blocks, part: None },
        last_section: Arc::new(section),
        ..Document::default()
    }
}

fn section() -> Section {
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

fn view_of(document: Document) -> DocView {
    let mut view = DocView::new(document);
    view.resize(600, 500, 1.0);
    view.set_zoom(Zoom::Percent(100.0));
    view
}

fn texts(view: &DocView) -> Vec<String> {
    view.document()
        .paragraphs()
        .iter()
        .map(|(_, p)| p.text())
        .collect()
}

/// The label of the page a paragraph with this text is on.
fn page_of(view: &DocView, text: &str) -> String {
    let (path, _) = view
        .document()
        .paragraphs()
        .into_iter()
        .rev()
        .find(|(_, p)| p.text() == text)
        .expect("a paragraph with that text");
    let page = view.layout().page_of(&Pos::new(path, 0)).unwrap();
    view.layout().pages[page].label.clone()
}

/// Every entry of the table shows the page its heading is on.
fn assert_numbers_are_right(view: &DocView) {
    let tocs = view.document().tocs();
    assert!(!tocs.is_empty());
    for toc in tocs {
        let (a, b) = (
            toc.first.steps[toc.first.steps.len() - 1] as usize,
            toc.last.steps[toc.last.steps.len() - 1] as usize,
        );
        for index in a..b {
            let p = view
                .document()
                .paragraph(&Path::body(index))
                .unwrap()
                .text();
            let (name, shown) = p.rsplit_once('\t').expect("an entry with a page");
            assert_eq!(shown, page_of(view, name), "{name}");
        }
    }
}

#[test]
fn a_toc_is_inserted_with_the_pages_the_headings_are_on() {
    let mut view = view_of(headed(section()));
    assert!(view.can_insert_toc());
    assert!(!view.toc_at_caret());
    assert!(!view.has_toc());
    let before = view.document().clone();
    assert_eq!(view.insert_toc(1..=3), Ok(true));
    assert!(view.has_toc());
    let all = texts(&view);
    assert_eq!(all[0].split('\t').next(), Some("Alpha"));
    assert!(all.iter().any(|t| t.starts_with("Gamma\t")));
    // "Delta" is level 4: not in it.
    assert!(!all.iter().any(|t| t.starts_with("Delta\t")));
    assert_numbers_are_right(&view);
    // The caret is at the start of the table.
    assert!(view.toc_at_caret());
    assert_eq!(view.selection_value().unwrap().focus, pos(0, 0));
    // One step of undo and redo.
    assert!(view.undo());
    assert!(same_content(view.document(), &before));
    assert!(!view.has_toc());
    assert!(view.redo());
    assert!(view.has_toc());
    assert_numbers_are_right(&view);
    assert!(view.undo());
    assert!(same_content(view.document(), &before));
}

#[test]
fn the_pages_are_the_labels_the_section_shows() {
    let mut s = section();
    s.page_number_start = Some(5);
    s.page_number_format = NumberFormat::LowerRoman;
    let mut view = view_of(headed(s));
    assert_eq!(view.insert_toc(1..=3), Ok(true));
    assert_numbers_are_right(&view);
    let all = texts(&view);
    let alpha = all.iter().find(|t| t.starts_with("Alpha\t")).unwrap();
    assert!(
        alpha.ends_with(['i', 'v', 'x']),
        "a Roman number is expected: {alpha}"
    );
}

#[test]
fn without_headings_nothing_is_inserted() {
    let mut view = view_of(Document {
        body: Story {
            blocks: vec![para("just text")],
            part: None,
        },
        ..Document::default()
    });
    assert_eq!(view.insert_toc(1..=3), Err(TocError::NoHeadings));
    assert!(!view.can_undo());
    assert!(!view.is_modified());
    // Levels that match none.
    let mut view = view_of(headed(section()));
    assert_eq!(view.insert_toc(5..=6), Err(TocError::NoHeadings));
    assert!(!view.can_undo());
}

#[test]
fn a_table_is_not_inserted_into_a_table_and_not_while_composing() {
    let mut view = view_of(headed(section()));
    assert_eq!(view.insert_toc(1..=3), Ok(true));
    assert!(!view.can_insert_toc());
    assert_eq!(view.insert_toc(1..=3), Ok(false));
    view.set_selection(pos(8, 2), pos(8, 2));
    assert!(view.can_insert_toc());
    assert!(view.ime(ImeEvent::Preedit {
        text: "ab".into(),
        cursor: None
    }));
    assert!(!view.can_insert_toc());
    assert_eq!(view.insert_toc(1..=3), Ok(false));
    assert_eq!(view.update_toc(), Ok(false));
    assert_eq!(view.update_all_tocs(), Ok(0));
    assert!(!view.can_add_bookmark());
    assert_eq!(view.add_bookmark("x"), Ok(false));
    assert!(view.ime(ImeEvent::Commit("cd".into())));
}

#[test]
fn updating_follows_renamed_headings_and_moved_pages() {
    let mut view = view_of(headed(section()));
    assert_eq!(view.insert_toc(1..=3), Ok(true));
    // Rename "Beta" and add a heading.
    let beta = view
        .document()
        .paragraphs()
        .into_iter()
        .find(|(_, p)| p.text() == "Beta")
        .map(|(path, _)| path)
        .unwrap();
    view.set_selection(Pos::new(beta.clone(), 0), Pos::new(beta.clone(), 4));
    assert!(view.type_text("Renamed"));
    view.set_selection(pos(1, 0), pos(1, 0));
    assert!(view.toc_at_caret());
    assert_eq!(view.update_toc(), Ok(true));
    let all = texts(&view);
    assert!(all.iter().any(|t| t.starts_with("Renamed\t")), "{all:?}");
    assert!(!all.iter().any(|t| t.starts_with("Beta\t")));
    assert_numbers_are_right(&view);
    // Undo goes back to before the update.
    assert!(view.undo());
    assert!(texts(&view).iter().any(|t| t.starts_with("Beta\t")));
}

#[test]
fn update_all_rebuilds_every_table_it_can() {
    let mut view = view_of(headed(section()));
    assert_eq!(view.update_all_tocs(), Err(TocError::NoToc));
    assert_eq!(view.update_toc(), Err(TocError::NoToc));
    assert_eq!(view.insert_toc(1..=2), Ok(true));
    // A second table, at the end, with a switch that is not supported.
    let end = view.document().end().unwrap();
    view.set_selection(end.clone(), end);
    assert_eq!(view.insert_toc(1..=1), Ok(true));
    assert_eq!(view.document().tocs().len(), 2);
    assert_eq!(view.update_all_tocs(), Ok(2));
    assert_numbers_are_right(&view);
}

#[test]
fn a_table_with_a_switch_that_is_not_supported_is_left_alone() {
    let mut document = headed(section());
    let mark = |annotation| {
        let mut run = Run::object(Inline::Marker, look());
        run.annotation = Some(annotation);
        run
    };
    let first = Paragraph {
        runs: vec![
            mark(Annotation::FieldBegin),
            mark(Annotation::FieldCode(" TOC \\t \"Style,1\" ".into())),
            mark(Annotation::FieldSeparate),
            Run::text("old entry", look()),
        ],
        base: look(),
        mark: look(),
        ..Paragraph::default()
    };
    let end = Paragraph {
        runs: vec![mark(Annotation::FieldEnd)],
        base: look(),
        mark: look(),
        ..Paragraph::default()
    };
    document.body.blocks.insert(0, Block::paragraph(end));
    document.body.blocks.insert(0, Block::paragraph(first));
    let mut view = view_of(document);
    let before = view.document().clone();
    assert_eq!(view.update_toc(), Err(TocError::NotSupported('t')));
    assert_eq!(view.update_all_tocs(), Err(TocError::NotSupported('t')));
    assert!(same_content(view.document(), &before));
    assert!(!view.can_undo());
}

#[test]
fn bookmarks_are_added_listed_followed_and_removed() {
    let mut view = view_of(headed(section()));
    view.set_selection(pos(2, 0), pos(2, 5));
    assert!(view.can_add_bookmark());
    assert_eq!(view.add_bookmark("First"), Ok(true));
    // A caret gives an empty one.
    view.set_selection(pos(6, 3), pos(6, 3));
    assert_eq!(view.add_bookmark("Spot"), Ok(true));
    assert_eq!(view.add_bookmark("_Hidden"), Ok(true));
    // Names that are not allowed.
    assert_eq!(
        view.add_bookmark("two words"),
        Err(BookmarkError::BadCharacter)
    );
    assert_eq!(view.add_bookmark("1st"), Err(BookmarkError::BadStart));
    assert_eq!(view.add_bookmark(""), Err(BookmarkError::Empty));
    let shown = view.bookmarks(false);
    assert_eq!(
        shown.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(),
        ["First", "Spot"]
    );
    assert!(!shown[0].empty && shown[1].empty);
    assert_eq!(shown[0].range, (pos(2, 0), pos(2, 5)));
    assert!(shown[0].page.is_some());
    assert_eq!(view.bookmarks(true).len(), 3);
    // Going to one selects its text.
    view.set_selection(pos(0, 0), pos(0, 0));
    assert!(view.go_to_bookmark("first"));
    assert_eq!(view.selection(), Some((&pos(2, 0), &pos(2, 5))));
    assert!(view.go_to_bookmark("SPOT"));
    assert!(!view.has_selection());
    assert!(!view.go_to_bookmark("nothing"));
    // Links.
    assert!(view.follow_internal_link("#First"));
    assert_eq!(view.selection(), Some((&pos(2, 0), &pos(2, 5))));
    assert!(!view.follow_internal_link("#nothing"));
    assert!(!view.follow_internal_link("https://example.org/#First"));
    assert!(!view.follow_internal_link("#"));
    // Each addition was one step; removing is one too.
    assert!(view.remove_bookmark("spot"));
    assert!(!view.remove_bookmark("spot"));
    assert_eq!(view.bookmarks(true).len(), 2);
    assert!(view.undo());
    assert_eq!(view.bookmarks(true).len(), 3);
    assert!(view.undo());
    assert_eq!(view.bookmarks(true).len(), 2);
}

#[test]
fn adding_a_bookmark_over_text_keeps_the_text() {
    let mut view = view_of(headed(section()));
    let before = texts(&view);
    view.set_selection(pos(2, 1), pos(4, 2));
    assert_eq!(view.add_bookmark("Span"), Ok(true));
    assert_eq!(texts(&view), before);
    let span = view.bookmarks(false);
    assert_eq!(span[0].range, (pos(2, 1), pos(4, 2)));
}
