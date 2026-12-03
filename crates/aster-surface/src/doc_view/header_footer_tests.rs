//! The header and footer options, page numbering and page-number fields in
//! the view.

use std::sync::Arc;

use aster_writer::edit::{self, PageNumbering};
use aster_writer::{
    Block, Document, Inline, MarginalKind, MarginalSlot, Margins, NumberFormat, Paragraph, Path,
    Pos, Run, RunLook, Section, Story, StoryId,
};

use super::*;
use crate::text_surface::ImeEvent;

const H: MarginalKind = MarginalKind::Header;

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
    let mut section = Section {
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
    section.headers.default = Some(0);
    section.footers.default = Some(1);
    section
}

fn story(text: &str) -> Arc<Story> {
    Arc::new(Story {
        blocks: vec![pb(text)],
        part: None,
    })
}

/// Forty lines on several pages in two sections (the break after line 19),
/// both showing the header "Head text" and the footer "Foot text".
fn two_sections() -> Document {
    let mut blocks: Vec<Block> = (0..40).map(|i| pb(&format!("line number {i}"))).collect();
    let mut end = paragraph("line number 19");
    end.section = Some(Arc::new(small()));
    blocks[19] = Block::paragraph(end);
    Document {
        body: Story { blocks, part: None },
        last_section: Arc::new(small()),
        marginals: vec![story("Head text"), story("Foot text")],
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

fn texts(view: &DocView, story: StoryId) -> Vec<String> {
    view.document()
        .story_blocks(story)
        .unwrap()
        .iter()
        .filter_map(|b| b.as_paragraph())
        .map(|p| p.text())
        .collect()
}

fn shown(view: &DocView, page: usize, kind: MarginalKind) -> Option<usize> {
    let info = view.layout().page_info(page).unwrap();
    match kind {
        MarginalKind::Header => info.header,
        MarginalKind::Footer => info.footer,
    }
}

#[test]
fn the_options_are_those_of_the_section_of_the_caret() {
    let mut view = view_of(two_sections());
    view.go_to(&body(30, 0));
    let options = view.header_footer_options().unwrap();
    assert_eq!(options.section, 1);
    assert_eq!(options.section_count, 2);
    assert!(!options.title_page && !options.odd_even);
    assert_eq!(options.editing, None);
    assert!(view.enter_header());
    let options = view.header_footer_options().unwrap();
    assert_eq!(options.section, 1);
    let place = options.editing.unwrap();
    assert_eq!(place.kind, H);
    assert_eq!(place.slot, MarginalSlot::Default);
    assert!(place.linked && place.can_link && place.exists);
    // The first section has nobody before it.
    view.go_to(&body(0, 0));
    assert!(view.enter_header());
    let place = view.header_footer_options().unwrap().editing.unwrap();
    assert!(!place.linked && !place.can_link);
    assert_eq!(view.header_footer_options().unwrap().section, 0);
}

#[test]
fn the_title_page_gives_the_first_page_no_header_until_one_is_typed() {
    let mut view = view_of(two_sections());
    view.go_to(&body(0, 0));
    assert!(view.can_set_title_page());
    assert!(view.set_title_page(true));
    assert!(!view.set_title_page(true));
    assert!(
        view.document().last_section.title_page
            || edit::title_page(view.document(), 0) == Some(true)
    );
    assert_eq!(shown(&view, 0, H), None);
    assert!(shown(&view, 1, H).is_some());
    assert!(view.header_footer_options().unwrap().title_page);
    // Entering the first page's header makes nothing; typing makes the
    // first-page header, and only that.
    assert!(view.enter_header());
    let place = view.header_footer_options().unwrap().editing.unwrap();
    assert_eq!(place.slot, MarginalSlot::First);
    assert!(!place.exists);
    let before = view.document().marginals.len();
    assert_eq!(before, 2);
    assert!(view.type_text("F"));
    let sections = view.document().sections();
    assert!(sections[0].1.headers.first.is_some());
    assert_eq!(sections[0].1.headers.default, Some(0));
    assert_eq!(view.document().marginals.len(), 3);
    assert_eq!(texts(&view, view.active_story()), ["F"]);
    // Undo is one step each.
    assert!(view.undo());
    assert_eq!(view.document().marginals.len(), 2);
    assert!(view.undo());
    assert!(!edit::title_page(view.document(), 0).unwrap());
    assert!(shown(&view, 0, H).is_some());
}

#[test]
fn turning_the_title_page_on_while_in_the_strip_keeps_the_caret_there() {
    let mut view = view_of(two_sections());
    view.go_to(&body(0, 0));
    assert!(view.enter_header());
    assert_eq!(view.active_story(), StoryId::Marginal(0));
    assert!(view.set_title_page(true));
    // The page shows no header now: the caret is in the strip that is not
    // made yet, and says it is the first page's.
    assert!(view.in_marginal());
    let place = view.header_footer_options().unwrap().editing.unwrap();
    assert_eq!(place.slot, MarginalSlot::First);
    assert!(!place.exists);
    assert!(view.set_title_page(false));
    assert!(view.in_marginal());
    assert_eq!(view.active_story(), StoryId::Marginal(0));
    assert_eq!(texts(&view, view.active_story()), ["Head text"]);
}

#[test]
fn odd_and_even_pages_are_a_setting_of_the_document() {
    let mut view = view_of(two_sections());
    view.go_to(&body(0, 0));
    assert!(view.can_set_different_odd_even());
    assert!(view.set_different_odd_even(true));
    assert!(!view.set_different_odd_even(true));
    assert!(view.header_footer_options().unwrap().odd_even);
    // Page 2 is even and has no even header.
    assert!(shown(&view, 0, H).is_some());
    assert_eq!(shown(&view, 1, H), None);
    assert!(view.undo());
    assert!(!view.document().settings.even_and_odd_headers);
    assert!(shown(&view, 1, H).is_some());
    assert!(view.redo());
    assert!(view.document().settings.even_and_odd_headers);
}

#[test]
fn unlinking_and_linking_keep_the_caret_in_the_strip() {
    let mut view = view_of(two_sections());
    view.go_to(&body(30, 0));
    assert!(!view.can_unlink());
    assert!(view.enter_header());
    assert!(view.can_unlink());
    assert!(!view.can_link_to_previous());
    assert!(view.unlink());
    // A copy of its own, with the same text; the caret is in it.
    assert_eq!(view.document().marginals.len(), 3);
    assert_eq!(view.active_story(), StoryId::Marginal(2));
    assert_eq!(texts(&view, StoryId::Marginal(2)), ["Head text"]);
    let place = view.header_footer_options().unwrap().editing.unwrap();
    assert!(!place.linked && place.can_link);
    assert!(view.type_text("!"));
    assert_eq!(texts(&view, StoryId::Marginal(0)), ["Head text"]);
    assert_eq!(texts(&view, StoryId::Marginal(2)), ["!Head text"]);
    // Link again: the copy goes.
    assert!(view.can_link_to_previous());
    assert!(view.link_to_previous());
    assert_eq!(view.document().marginals.len(), 2);
    assert_eq!(view.active_story(), StoryId::Marginal(0));
    assert!(!view.link_to_previous());
    // Undo brings the copy and the selection back.
    assert!(view.undo());
    assert_eq!(view.document().marginals.len(), 3);
    assert_eq!(texts(&view, StoryId::Marginal(2)), ["!Head text"]);
}

#[test]
fn removing_a_header_leaves_the_caret_in_the_empty_strip() {
    let mut view = view_of(two_sections());
    view.go_to(&body(30, 0));
    assert!(view.can_remove_marginal(H));
    // From the body: the page under the caret.
    assert!(view.remove_header());
    assert_eq!(texts(&view, StoryId::Marginal(2)), [""]);
    assert!(!view.can_remove_marginal(H));
    assert!(!view.remove_header());
    // The first section's header stays.
    view.go_to(&body(0, 0));
    assert!(view.can_remove_marginal(H));
    assert!(view.remove_footer());
    assert!(view.undo());
    assert!(view.undo());
    assert_eq!(view.document().marginals.len(), 2);
    assert!(view.document().sections()[1].1.headers.default == Some(0));
    // From the strip of the first section: nothing is shown afterwards and
    // the caret is in a strip that is not made.
    view.go_to(&body(0, 0));
    assert!(view.enter_header());
    assert!(view.remove_header());
    assert!(view.in_marginal());
    assert!(
        !view
            .header_footer_options()
            .unwrap()
            .editing
            .unwrap()
            .exists
    );
    assert!(
        view.document()
            .sections()
            .iter()
            .all(|(_, s)| s.headers.default.is_none())
    );
}

#[test]
fn the_numbering_of_the_section_is_set_in_one_step() {
    let mut view = view_of(two_sections());
    view.go_to(&body(30, 0));
    assert_eq!(view.page_numbering().unwrap().start, None);
    let numbering = PageNumbering {
        format: NumberFormat::UpperRoman,
        start: Some(3),
    };
    assert_eq!(view.set_page_numbering(numbering.clone()), Ok(true));
    assert_eq!(view.page_numbering(), Some(numbering.clone()));
    assert_eq!(view.set_page_numbering(numbering.clone()), Ok(false));
    assert_eq!(
        edit::page_numbering(view.document(), 0).unwrap().start,
        None
    );
    let bad = PageNumbering {
        start: Some(edit::MAX_PAGE_START + 1),
        ..numbering
    };
    assert_eq!(
        view.set_page_numbering(bad),
        Err(edit::PageNumberingError::Start)
    );
    assert!(view.undo());
    assert_eq!(view.page_numbering().unwrap().start, None);
}

#[test]
fn all_three_page_fields_go_into_the_body_and_the_strips() {
    let mut view = view_of(two_sections());
    view.go_to(&body(0, 0));
    for field in [
        aster_writer::PageField::Page,
        aster_writer::PageField::PageCount,
        aster_writer::PageField::SectionPages,
    ] {
        assert!(view.insert_page_field(field));
        let found = view
            .document()
            .paragraph(&Path::body(0))
            .unwrap()
            .runs
            .iter()
            .any(|r| r.kind == Inline::PageNumber(field));
        assert!(found, "{field:?}");
    }
    assert!(view.enter_footer());
    assert!(view.insert_page_field(aster_writer::PageField::PageCount));
    let footer = view
        .document()
        .paragraph(&Path::in_story(StoryId::Marginal(1), 0))
        .unwrap();
    assert!(
        footer
            .runs
            .iter()
            .any(|r| r.kind == Inline::PageNumber(aster_writer::PageField::PageCount))
    );
    // The old command is the page field.
    assert!(view.insert_page_number());
}

#[test]
fn a_strip_that_is_not_made_yet_gets_a_field() {
    let mut doc = two_sections();
    doc.marginals.truncate(1);
    doc.last_section = Arc::new({
        let mut s = small();
        s.footers.default = None;
        s
    });
    let mut view = view_of(doc);
    view.go_to(&body(30, 0));
    assert!(view.enter_footer());
    assert!(
        !view
            .header_footer_options()
            .unwrap()
            .editing
            .unwrap()
            .exists
    );
    assert!(view.insert_page_field(aster_writer::PageField::SectionPages));
    assert!(
        view.header_footer_options()
            .unwrap()
            .editing
            .unwrap()
            .exists
    );
}

#[test]
fn the_commands_refuse_outside_the_body_and_strips_and_while_composing() {
    let mut view = view_of(two_sections());
    view.go_to(&body(30, 0));
    view.set_selection(body(30, 2), body(30, 2));
    view.ime(ImeEvent::Preedit {
        text: "ni".to_owned(),
        cursor: Some((2, 2)),
    });
    assert!(view.is_composing());
    assert!(view.header_footer_options().is_none());
    assert!(!view.can_set_title_page());
    assert!(!view.set_title_page(true));
    assert!(!view.set_different_odd_even(true));
    assert!(!view.remove_header());
    assert!(!view.unlink());
    assert!(!view.can_insert_page_field());
    assert!(!view.insert_page_field(aster_writer::PageField::Page));
    assert_eq!(
        view.set_page_numbering(PageNumbering {
            format: NumberFormat::LowerRoman,
            start: None
        }),
        Ok(false)
    );
    assert!(!view.document().settings.even_and_odd_headers);
}

#[test]
fn what_lives_in_the_section_is_recorded_while_tracking_and_the_strips_are_not() {
    use aster_writer::track::ChangeKind;
    let mut view = view_of(two_sections());
    view.set_reviewer("Rae Reviewer", "RR");
    assert!(view.set_tracking(true));
    view.go_to(&body(30, 0));
    let numbering = PageNumbering {
        format: NumberFormat::UpperRoman,
        start: Some(3),
    };
    assert!(view.set_title_page(true));
    assert_eq!(view.set_page_numbering(numbering.clone()), Ok(true));
    // One record of the section for both.
    let kinds: Vec<ChangeKind> = view.document().changes().iter().map(|c| c.kind).collect();
    assert_eq!(kinds, [ChangeKind::SectionFormatting], "{kinds:?}");
    // The strips and the setting of the document are not recorded.
    assert!(view.set_different_odd_even(true));
    assert!(view.enter_header());
    assert!(view.unlink());
    assert!(view.remove_header());
    assert_eq!(view.document().changes().len(), 1);
    let sound = |view: &DocView| {
        let document = view.document();
        let count = document.marginals.len();
        document.sections().iter().all(|(_, s)| {
            [s.headers.default, s.headers.first, s.headers.even]
                .into_iter()
                .chain([s.footers.default, s.footers.first, s.footers.even])
                .flatten()
                .all(|i| i < count)
        })
    };
    assert!(sound(&view));
    // Rejecting gives the old section values back, never a half state: the
    // header changes stay (they were not tracked) and name stories that
    // exist.
    assert!(view.reject_all_changes());
    assert!(view.document().changes().is_empty());
    assert_eq!(edit::title_page(view.document(), 1), Some(false));
    assert_eq!(
        edit::page_numbering(view.document(), 1).unwrap().start,
        None
    );
    assert!(edit::different_odd_even(view.document()));
    assert!(sound(&view));
    // Undo the rejection; accepting keeps the new values.
    assert!(view.undo());
    assert!(view.accept_all_changes());
    assert!(view.document().changes().is_empty());
    assert!(edit::title_page(view.document(), 1).unwrap());
    assert_eq!(edit::page_numbering(view.document(), 1), Some(numbering));
    assert!(sound(&view));
}
