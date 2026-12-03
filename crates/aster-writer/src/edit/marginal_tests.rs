//! Header and footer options, page numbering and mirror margins.

use std::sync::Arc;

use super::*;
use crate::{Block, Document, MarginalKind, MarginalSlot, Paragraph, Run, RunLook, Section, Story};

const H: MarginalKind = MarginalKind::Header;
const F: MarginalKind = MarginalKind::Footer;
const DEF: MarginalSlot = MarginalSlot::Default;

fn para(text: &str) -> Paragraph {
    Paragraph {
        runs: vec![Run::text(text, RunLook::default())],
        ..Paragraph::default()
    }
}

fn story(text: &str) -> Arc<Story> {
    Arc::new(Story {
        blocks: vec![Block::paragraph(para(text))],
        part: None,
    })
}

/// Three sections of one paragraph each. The first names the header `one`
/// (index 0) and the footer `foot` (index 1); the other two follow it.
fn three() -> Document {
    let mut section = Section::default();
    section.headers.default = Some(0);
    section.footers.default = Some(1);
    let mut first = para("a");
    first.section = Some(Arc::new(section.clone()));
    let mut second = para("b");
    second.section = Some(Arc::new(section.clone()));
    Document {
        body: Story {
            blocks: vec![
                Block::paragraph(first),
                Block::paragraph(second),
                Block::paragraph(para("c")),
            ],
            part: None,
        },
        last_section: Arc::new(section),
        marginals: vec![story("one"), story("foot")],
        ..Document::default()
    }
}

fn shows(doc: &Document, section: usize, kind: MarginalKind, slot: MarginalSlot) -> Option<String> {
    let id = existing_marginal(doc, section, kind, slot)?;
    let blocks = doc.story_blocks(id)?;
    Some(
        blocks
            .iter()
            .filter_map(|b| b.as_paragraph())
            .map(|p| p.text())
            .collect::<Vec<_>>()
            .join("|"),
    )
}

fn append(doc: &mut Document, section: usize, kind: MarginalKind, text: &str) {
    let id = existing_marginal(doc, section, kind, DEF).unwrap();
    let p = doc.paragraph_mut(&Path::in_story(id, 0)).unwrap();
    p.runs.push(Run::text(text, RunLook::default()));
}

#[test]
fn the_title_page_is_set_and_read_back() {
    let mut doc = three();
    assert_eq!(title_page(&doc, 1), Some(false));
    assert!(set_title_page(&mut doc, 1, true));
    assert_eq!(title_page(&doc, 1), Some(true));
    assert_eq!(title_page(&doc, 0), Some(false));
    assert!(!set_title_page(&mut doc, 1, true));
    assert!(!set_title_page(&mut doc, 7, true));
    assert_eq!(title_page(&doc, 7), None);
    assert!(set_title_page(&mut doc, 1, false));
}

#[test]
fn odd_and_even_is_a_setting_of_the_document() {
    let mut doc = three();
    assert!(!different_odd_even(&doc));
    assert!(set_different_odd_even(&mut doc, true));
    assert!(!set_different_odd_even(&mut doc, true));
    assert!(different_odd_even(&doc));
}

#[test]
fn later_sections_are_linked_and_the_first_never() {
    let doc = three();
    assert!(!is_linked(&doc, 0, H, DEF));
    assert!(is_linked(&doc, 1, H, DEF));
    assert!(is_linked(&doc, 2, F, DEF));
    // Nothing in the slot: no reference of its own either.
    assert!(is_linked(&doc, 1, H, MarginalSlot::First));
    assert!(!is_linked(&doc, 9, H, DEF));
    assert!(!can_link(&doc, 0));
    assert!(can_link(&doc, 2));
    assert!(!can_link(&doc, 3));
}

#[test]
fn unlinking_copies_the_story_and_the_sections_after_it_follow() {
    let mut doc = three();
    assert!(!unlink(&mut doc, 0, H, DEF));
    assert!(unlink(&mut doc, 1, H, DEF));
    assert!(!is_linked(&doc, 1, H, DEF));
    assert!(is_linked(&doc, 2, H, DEF));
    assert_eq!(doc.marginals.len(), 3);
    assert_eq!(shows(&doc, 1, H, DEF).as_deref(), Some("one"));
    assert_eq!(shows(&doc, 2, H, DEF).as_deref(), Some("one"));
    // Not shared: typing into the copy leaves the first section's alone.
    append(&mut doc, 1, H, "!");
    assert_eq!(shows(&doc, 0, H, DEF).as_deref(), Some("one"));
    assert_eq!(shows(&doc, 1, H, DEF).as_deref(), Some("one!"));
    assert_eq!(shows(&doc, 2, H, DEF).as_deref(), Some("one!"));
    // Already its own.
    assert!(!unlink(&mut doc, 1, H, DEF));
    // The footer was not touched.
    assert!(is_linked(&doc, 1, F, DEF));
}

#[test]
fn unlinking_where_nothing_is_shown_makes_an_empty_story() {
    let mut doc = three();
    assert!(unlink(&mut doc, 2, H, MarginalSlot::First));
    assert_eq!(shows(&doc, 2, H, MarginalSlot::First).as_deref(), Some(""));
    assert_eq!(shows(&doc, 1, H, MarginalSlot::First), None);
}

#[test]
fn linking_drops_the_story_nothing_shows_any_more() {
    let mut doc = three();
    assert!(unlink(&mut doc, 1, H, DEF));
    assert!(unlink(&mut doc, 2, H, DEF));
    assert_eq!(doc.marginals.len(), 4);
    append(&mut doc, 1, H, "x");
    // Section 1 goes back: its copy has no user, the story of section 2 moves
    // down by one in the list.
    assert!(link_to_previous(&mut doc, 1, H, DEF));
    assert_eq!(doc.marginals.len(), 3);
    assert_eq!(shows(&doc, 1, H, DEF).as_deref(), Some("one"));
    assert_eq!(shows(&doc, 2, H, DEF).as_deref(), Some("one"));
    assert_eq!(shows(&doc, 0, F, DEF).as_deref(), Some("foot"));
    assert!(!link_to_previous(&mut doc, 1, H, DEF));
    assert!(!link_to_previous(&mut doc, 0, H, DEF));
    assert!(link_to_previous(&mut doc, 2, H, DEF));
    assert_eq!(doc.marginals.len(), 2);
    for s in 0..3 {
        assert_eq!(shows(&doc, s, H, DEF).as_deref(), Some("one"));
        assert_eq!(shows(&doc, s, F, DEF).as_deref(), Some("foot"));
    }
}

#[test]
fn linking_the_middle_section_back_takes_the_ones_after_it_along() {
    let mut doc = three();
    assert!(unlink(&mut doc, 1, F, DEF));
    append(&mut doc, 1, F, "?");
    assert_eq!(shows(&doc, 2, F, DEF).as_deref(), Some("foot?"));
    assert!(link_to_previous(&mut doc, 1, F, DEF));
    assert_eq!(shows(&doc, 2, F, DEF).as_deref(), Some("foot"));
    assert_eq!(doc.marginals.len(), 2);
}

#[test]
fn removing_the_header_of_the_first_section_leaves_no_reference() {
    let mut doc = three();
    assert!(remove_marginal(&mut doc, 0, H, DEF));
    for s in 0..3 {
        assert!(!has_marginal(&doc, s, H, DEF));
    }
    // The story went with it; the footer is the one left, at index 0.
    assert_eq!(doc.marginals.len(), 1);
    assert_eq!(shows(&doc, 1, F, DEF).as_deref(), Some("foot"));
    assert!(!remove_marginal(&mut doc, 0, H, DEF));
}

#[test]
fn removing_the_header_of_a_later_section_gives_it_an_empty_story_of_its_own() {
    let mut doc = three();
    assert!(remove_marginal(&mut doc, 1, H, DEF));
    assert_eq!(shows(&doc, 0, H, DEF).as_deref(), Some("one"));
    assert_eq!(shows(&doc, 1, H, DEF).as_deref(), Some(""));
    assert_eq!(shows(&doc, 2, H, DEF).as_deref(), Some(""));
    assert!(!is_linked(&doc, 1, H, DEF));
    assert!(is_linked(&doc, 2, H, DEF));
    // Empty already: nothing to remove.
    assert!(!remove_marginal(&mut doc, 1, H, DEF));
    // A section after it that has text of its own.
    assert!(unlink(&mut doc, 2, H, DEF));
    append(&mut doc, 2, H, "z");
    assert!(remove_marginal(&mut doc, 2, H, DEF));
    assert_eq!(shows(&doc, 2, H, DEF).as_deref(), Some(""));
}

#[test]
fn removing_where_nothing_is_shown_changes_nothing() {
    let mut doc = three();
    assert!(!remove_marginal(&mut doc, 1, H, MarginalSlot::First));
    assert!(!remove_marginal(&mut doc, 9, H, DEF));
}

#[test]
fn page_numbering_is_read_and_set() {
    let mut doc = three();
    let now = page_numbering(&doc, 1).unwrap();
    assert_eq!(now.format, NumberFormat::Decimal);
    assert_eq!(now.start, None);
    let upper = PageNumbering {
        format: NumberFormat::UpperRoman,
        start: Some(3),
    };
    assert_eq!(set_page_numbering(&mut doc, 2, &upper), Ok(true));
    assert_eq!(page_numbering(&doc, 2), Some(upper.clone()));
    assert_eq!(page_numbering(&doc, 1).unwrap().start, None);
    assert_eq!(set_page_numbering(&mut doc, 2, &upper), Ok(false));
    let too_far = PageNumbering {
        start: Some(MAX_PAGE_START + 1),
        ..upper.clone()
    };
    assert_eq!(
        set_page_numbering(&mut doc, 2, &too_far),
        Err(PageNumberingError::Start)
    );
    let odd = PageNumbering {
        format: NumberFormat::Bullet,
        start: None,
    };
    assert_eq!(
        set_page_numbering(&mut doc, 2, &odd),
        Err(PageNumberingError::Format)
    );
    assert_eq!(
        set_page_numbering(&mut doc, 8, &upper),
        Err(PageNumberingError::NoSuchSection)
    );
    assert_eq!(page_numbering(&doc, 2), Some(upper));
    let zero = PageNumbering {
        format: NumberFormat::Decimal,
        start: Some(0),
    };
    assert_eq!(set_page_numbering(&mut doc, 2, &zero), Ok(true));
}

#[test]
fn a_format_a_file_has_is_kept_until_changed() {
    let mut doc = three();
    {
        let s = crate::edit::story::section_mut(&mut doc, 0).unwrap();
        s.page_number_format = NumberFormat::ChineseCounting;
    }
    let mut now = page_numbering(&doc, 0).unwrap();
    assert_eq!(now.format, NumberFormat::ChineseCounting);
    now.start = Some(5);
    assert_eq!(set_page_numbering(&mut doc, 0, &now), Ok(true));
    assert_eq!(
        page_numbering(&doc, 0).unwrap().format,
        NumberFormat::ChineseCounting
    );
}

#[test]
fn mirror_margins_and_the_gutter_position_belong_to_the_document() {
    let mut doc = three();
    let mut setup = page_setup(&doc, 1).unwrap();
    assert!(!setup.mirror && !setup.gutter_at_top);
    setup.mirror = true;
    assert_eq!(
        set_page_setup(&mut doc, PageScope::Section(1), &setup),
        Ok(true)
    );
    assert!(doc.settings.mirror_margins);
    assert!(page_setup(&doc, 0).unwrap().mirror);
    assert_eq!(
        set_page_setup(&mut doc, PageScope::Section(1), &setup),
        Ok(false)
    );
    setup.gutter_at_top = true;
    setup.margins.gutter = 500;
    assert_eq!(
        set_page_setup(&mut doc, PageScope::Section(0), &setup),
        Ok(true)
    );
    assert!(doc.settings.gutter_at_top);
    assert_eq!(page_setup(&doc, 0).unwrap().margins.gutter, 500);
    assert_eq!(page_setup(&doc, 1).unwrap().margins.gutter, 0);
}

#[test]
fn a_gutter_at_the_top_counts_against_the_height() {
    let doc = three();
    let mut setup = page_setup(&doc, 0).unwrap();
    setup.margins.top = 100;
    setup.margins.bottom = 100;
    setup.margins.gutter = setup.height - 200 - 100;
    setup.gutter_at_top = true;
    assert_eq!(
        validate_page_setup(&setup),
        Err(PageSetupError::TextArea { width: false })
    );
    setup.gutter_at_top = false;
    // At the side it eats the width instead.
    assert_eq!(
        validate_page_setup(&setup),
        Err(PageSetupError::TextArea { width: true })
    );
}

#[test]
fn a_header_with_a_graphic_a_copy_would_lose_is_not_unlinked() {
    use crate::{Drawing, DrawingContent, Inline, Picture};
    let draw = |content| Run {
        text: "\u{FFFC}".into(),
        kind: Inline::Drawing(Arc::new(Drawing {
            size: (100, 100),
            content,
            float: None,
            alt: None,
            vml: false,
        })),
        ..Run::default()
    };
    // A picture of a format the saver can write is copied; one it cannot
    // (an EMF, here bytes that are none of the known formats) is not, and
    // neither is a shape.
    let png: Arc<[u8]> = Arc::from(&b"\x89PNG\r\n\x1a\n...."[..]);
    let emf: Arc<[u8]> = Arc::from(&[1u8, 0, 0, 0, 0][..]);
    for (content, copied) in [
        (
            DrawingContent::Picture(Picture {
                image: png,
                crop: [0.0; 4],
            }),
            true,
        ),
        (
            DrawingContent::Picture(Picture {
                image: emf,
                crop: [0.0; 4],
            }),
            false,
        ),
        (DrawingContent::Other("shape".into()), false),
    ] {
        let mut doc = three();
        let mut story = (*doc.marginals[0]).clone();
        let Block::Paragraph(p) = &mut story.blocks[0] else {
            panic!("a paragraph");
        };
        Arc::make_mut(p).runs.push(draw(content));
        doc.marginals[0] = Arc::new(story);
        assert_eq!(can_unlink(&doc, 1, H, DEF), copied);
        assert_eq!(unlink(&mut doc, 1, H, DEF), copied);
        assert_eq!(is_linked(&doc, 1, H, DEF), !copied);
    }
}

#[test]
fn a_copied_header_takes_no_second_bookmark_or_comment_marker_but_keeps_its_fields() {
    use crate::track::Annotation;
    let mut doc = three();
    let mark = |a| {
        let mut run = Run::object(Inline::Marker, RunLook::default());
        run.annotation = Some(a);
        run
    };
    {
        let id = existing_marginal(&doc, 0, H, DEF).unwrap();
        let p = doc.paragraph_mut(&Path::in_story(id, 0)).unwrap();
        let tail = vec![
            mark(Annotation::BookmarkStart {
                id: 4,
                name: "Spot".into(),
            }),
            mark(Annotation::CommentStart(9)),
            mark(Annotation::FieldBegin),
            mark(Annotation::FieldCode(" PAGEREF Spot ".into())),
            mark(Annotation::FieldSeparate),
            Run::text("1", RunLook::default()),
            mark(Annotation::FieldEnd),
            mark(Annotation::CommentEnd(9)),
            mark(Annotation::CommentReference(9)),
            mark(Annotation::BookmarkEnd(4)),
        ];
        p.runs.extend(tail);
    }
    assert!(unlink(&mut doc, 2, H, DEF));
    let notes = |section| -> Vec<Annotation> {
        let id = existing_marginal(&doc, section, H, DEF).unwrap();
        doc.paragraphs_in(id)
            .iter()
            .flat_map(|(_, p)| p.runs.iter().filter_map(|r| r.annotation.clone()))
            .collect()
    };
    assert_eq!(doc.bookmarks().len(), 1);
    assert_eq!(
        notes(2),
        vec![
            Annotation::FieldBegin,
            Annotation::FieldCode(" PAGEREF Spot ".into()),
            Annotation::FieldSeparate,
            Annotation::FieldEnd,
        ]
    );
    assert_eq!(notes(0).len(), 9);
}
