//! Page setup, section breaks and endnotes.

use std::sync::Arc;

use super::page::{MAX_PAPER, MIN_COLUMN_WIDTH, MIN_TEXT, margin_limit, validate};
use super::*;
use crate::{
    Columns, Marginals, Margins, OBJECT, Paragraph, Run, RunLook, SectionStart, Story, Twips,
};

fn look() -> RunLook {
    RunLook::default()
}

fn text_para(text: &str) -> Paragraph {
    Paragraph {
        runs: vec![Run::text(text, look())],
        ..Paragraph::default()
    }
}

fn doc_of(texts: &[&str]) -> Document {
    Document {
        body: Story {
            blocks: texts
                .iter()
                .map(|t| Block::paragraph(text_para(t)))
                .collect(),
            part: None,
        },
        ..Document::default()
    }
}

fn body(block: usize, offset: usize) -> Pos {
    Pos::new(Path::body(block), offset)
}

fn setup_a4() -> PageSetup {
    page_setup(&doc_of(&["x"]), 0).unwrap()
}

#[test]
fn the_setup_of_a_section_is_what_the_dialog_shows() {
    let setup = setup_a4();
    assert_eq!((setup.width, setup.height), (11_906, 16_838));
    assert_eq!(setup.orientation(), Orientation::Portrait);
    assert_eq!(setup.margins.left, 1_440);
    assert_eq!(setup.columns.count, 1);
    assert!(setup.columns.equal);
    assert!(page_setup(&doc_of(&["x"]), 1).is_none());
}

#[test]
fn turning_the_page_swaps_the_sides_and_rotates_the_margins() {
    let mut setup = setup_a4();
    setup.margins = Margins {
        top: 100,
        right: 200,
        bottom: 300,
        left: 400,
        header: 50,
        footer: 60,
        gutter: 70,
    };
    let landscape = setup.with_orientation(Orientation::Landscape);
    assert_eq!((landscape.width, landscape.height), (16_838, 11_906));
    assert_eq!(landscape.orientation(), Orientation::Landscape);
    let m = landscape.margins;
    assert_eq!((m.top, m.right, m.bottom, m.left), (400, 100, 200, 300));
    assert_eq!((m.header, m.footer, m.gutter), (50, 60, 70));
    // And back again.
    assert_eq!(landscape.with_orientation(Orientation::Portrait), setup);
    // Already there: unchanged.
    assert_eq!(setup.with_orientation(Orientation::Portrait), setup);
    // Paper keeps the orientation.
    let letter = landscape.with_paper(12_240, 15_840);
    assert_eq!((letter.width, letter.height), (15_840, 12_240));
    let letter = setup.with_paper(15_840, 12_240);
    assert_eq!((letter.width, letter.height), (12_240, 15_840));
}

#[test]
fn limits_are_refused_with_the_reason() {
    let ok = setup_a4();
    assert_eq!(validate(&ok), Ok(()));
    let bad = |f: &dyn Fn(&mut PageSetup)| {
        let mut s = ok;
        f(&mut s);
        validate(&s)
    };
    assert_eq!(
        bad(&|s| s.width = 100),
        Err(PageSetupError::Paper { width: true })
    );
    assert_eq!(
        bad(&|s| s.height = 40_000),
        Err(PageSetupError::Paper { width: false })
    );
    assert_eq!(
        bad(&|s| s.margins.left = -1),
        Err(PageSetupError::Margin(MarginSide::Left))
    );
    assert_eq!(
        bad(&|s| s.margins.gutter = 40_000),
        Err(PageSetupError::Margin(MarginSide::Gutter))
    );
    // A header or footer distance that is not inside the page, or that
    // together with the other leaves no body: refused by name.
    let height = ok.height;
    assert_eq!(
        bad(&|s| s.margins.header = 22_680),
        Err(PageSetupError::Margin(MarginSide::Header))
    );
    assert_eq!(
        bad(&|s| s.margins.header = height),
        Err(PageSetupError::Margin(MarginSide::Header))
    );
    assert_eq!(
        bad(&|s| s.margins.footer = height),
        Err(PageSetupError::Margin(MarginSide::Footer))
    );
    assert_eq!(
        bad(&|s| s.margins.header = height - MIN_TEXT + 1),
        Err(PageSetupError::Margin(MarginSide::Header))
    );
    assert_eq!(
        bad(&|s| {
            s.margins.header = height - MIN_TEXT;
            s.margins.footer = 0;
        }),
        Ok(())
    );
    assert_eq!(
        bad(&|s| {
            s.margins.header = height / 2;
            s.margins.footer = height / 2;
        }),
        Err(PageSetupError::Margin(MarginSide::Footer))
    );
    let mut wide = ok;
    wide.margins.footer = 1_000;
    assert_eq!(
        margin_limit(&wide, MarginSide::Header),
        height - MIN_TEXT - 1_000
    );
    wide.margins.footer = height;
    assert_eq!(margin_limit(&wide, MarginSide::Header), 0);
    // The gutter counts against the text width together with left and right.
    assert_eq!(
        bad(&|s| {
            s.margins.left = 5_000;
            s.margins.right = 5_000;
            s.margins.gutter = s.width - 10_000 - MIN_TEXT + 1;
        }),
        Err(PageSetupError::TextArea { width: true })
    );
    // Margins that leave no room for text.
    assert_eq!(
        bad(&|s| {
            s.margins.left = 6_000;
            s.margins.right = 6_000;
        }),
        Err(PageSetupError::TextArea { width: true })
    );
    assert_eq!(
        bad(&|s| {
            s.margins.top = 9_000;
            s.margins.bottom = 9_000;
        }),
        Err(PageSetupError::TextArea { width: false })
    );
    assert_eq!(
        bad(&|s| s.columns.count = 0),
        Err(PageSetupError::ColumnCount)
    );
    assert_eq!(
        bad(&|s| s.columns.count = 5),
        Err(PageSetupError::ColumnCount)
    );
    assert_eq!(
        bad(&|s| s.columns.space = -5),
        Err(PageSetupError::ColumnSpace)
    );
    assert_eq!(
        bad(&|s| {
            s.columns.count = 4;
            s.columns.space = 3_000;
        }),
        Err(PageSetupError::ColumnTooNarrow)
    );
}

#[test]
fn a_setup_is_set_for_one_section_or_all() {
    let mut doc = doc_of(&["one", "two", "three"]);
    insert_section_break(&mut doc, &body(1, 3), SectionStart::NextPage).unwrap();
    assert_eq!(doc.sections().len(), 2);
    let mut setup = page_setup(&doc, 0).unwrap();
    setup = setup.with_orientation(Orientation::Landscape);
    setup.columns.count = 2;
    setup.columns.separator = true;
    assert_eq!(
        set_page_setup(&mut doc, PageScope::Section(0), &setup),
        Ok(true)
    );
    assert_eq!(page_setup(&doc, 0), Some(setup));
    assert_ne!(page_setup(&doc, 1), Some(setup));
    assert_eq!(doc.last_section.columns.count, 1);
    // Again: nothing changes.
    assert_eq!(
        set_page_setup(&mut doc, PageScope::Section(0), &setup),
        Ok(false)
    );
    // The whole document.
    assert_eq!(
        set_page_setup(&mut doc, PageScope::Document, &setup),
        Ok(true)
    );
    assert_eq!(page_setup(&doc, 1), Some(setup));
    // A refused setup changes nothing; a section that is not there is told.
    let before = doc.clone();
    let mut bad = setup;
    bad.width = 10;
    assert_eq!(
        set_page_setup(&mut doc, PageScope::Document, &bad),
        Err(PageSetupError::Paper { width: true })
    );
    assert_eq!(
        set_page_setup(&mut doc, PageScope::Section(9), &setup),
        Err(PageSetupError::NoSuchSection)
    );
    assert_eq!(doc, before);
}

#[test]
fn columns_of_unequal_widths_stay_unless_the_setup_changes_them() {
    let mut doc = doc_of(&["one"]);
    Arc::make_mut(&mut doc.last_section).columns = Columns {
        count: 2,
        space: 300,
        widths: vec![(2_000, 300), (6_000, 0)],
        separator: false,
    };
    let mut setup = page_setup(&doc, 0).unwrap();
    assert!(!setup.columns.equal);
    setup.margins.top = 500;
    set_page_setup(&mut doc, PageScope::Section(0), &setup).unwrap();
    assert_eq!(doc.last_section.margins.top, 500);
    assert_eq!(doc.last_section.columns.widths.len(), 2);
    setup.columns.equal = true;
    set_page_setup(&mut doc, PageScope::Section(0), &setup).unwrap();
    assert!(doc.last_section.columns.widths.is_empty());
    assert_eq!(doc.last_section.columns.count, 2);
}

#[test]
fn the_section_of_a_place_is_found() {
    let mut doc = doc_of(&["one", "two", "three"]);
    assert_eq!(section_at(&doc, &Path::body(2)), Some(0));
    insert_section_break(&mut doc, &body(1, 1), SectionStart::NextPage).unwrap();
    // Blocks: one, "t", "wo", three; the break ends block 1.
    assert_eq!(section_at(&doc, &Path::body(0)), Some(0));
    assert_eq!(section_at(&doc, &Path::body(1)), Some(0));
    assert_eq!(section_at(&doc, &Path::body(2)), Some(1));
    assert_eq!(section_at(&doc, &Path::body(3)), Some(1));
    assert_eq!(section_at(&doc, &Path::body(9)), None);
    let header = Path::in_story(StoryId::Marginal(0), 0);
    assert_eq!(section_at(&doc, &header), None);
}

#[test]
fn a_section_break_cuts_the_paragraph_and_the_first_half_ends_a_section() {
    let mut doc = doc_of(&["alpha", "beta"]);
    {
        let last = Arc::make_mut(&mut doc.last_section);
        last.page = (12_240, 15_840);
        last.title_page = true;
        last.page_number_start = Some(5);
        last.headers = Marginals {
            default: Some(0),
            first: None,
            even: None,
        };
        last.start = SectionStart::OddPage;
    }
    doc.marginals.push(Arc::new(Story {
        blocks: vec![Block::paragraph(text_para("head"))],
        part: None,
    }));
    let old = doc.last_section.clone();
    let caret = insert_section_break(&mut doc, &body(0, 2), SectionStart::Continuous).unwrap();
    assert_eq!(caret.focus, body(1, 0));
    assert_eq!(doc.body.blocks.len(), 3);
    assert_eq!(doc.paragraph(&Path::body(0)).unwrap().text(), "al");
    assert_eq!(doc.paragraph(&Path::body(1)).unwrap().text(), "pha");
    let sections = doc.sections();
    assert_eq!(sections.len(), 2);
    // The new section: the old one's setup, headers and start.
    let first = sections[0].1;
    assert_eq!(first.page, old.page);
    assert_eq!(first.headers, old.headers);
    assert_eq!(first.start, SectionStart::OddPage);
    assert_eq!(first.page_number_start, Some(5));
    assert!(first.title_page);
    assert_eq!(first.source, old.source);
    // The old one goes on after the break, continuous, not restarting.
    let second = sections[1].1;
    assert_eq!(second.start, SectionStart::Continuous);
    assert_eq!(second.page_number_start, None);
    assert_eq!(second.page, old.page);
    assert_eq!(second.headers, old.headers);
    assert!(has_section_break(&doc, &Path::body(0)));
    assert!(!has_section_break(&doc, &Path::body(1)));
}

#[test]
fn the_break_before_the_caret_paragraph_is_found_when_it_has_none() {
    let mut doc = doc_of(&["one", "two", "three"]);
    insert_section_break(&mut doc, &body(1, 1), SectionStart::NextPage).unwrap();
    // "t" carries the break, "wo" starts the new section.
    assert_eq!(section_break_for(&doc, &Path::body(1)), Some(Path::body(1)));
    assert_eq!(section_break_for(&doc, &Path::body(2)), Some(Path::body(1)));
    assert_eq!(section_break_for(&doc, &Path::body(0)), None);
    assert_eq!(section_break_for(&doc, &Path::body(3)), None);
    assert_eq!(section_break_for(&doc, &Path::body(9)), None);
    // Not in a header, and not through a table cell's steps.
    assert_eq!(
        section_break_for(&doc, &Path::in_story(StoryId::Marginal(0), 2)),
        None
    );
    // Removing from the first paragraph of the section takes out the break
    // before it; the paragraph that carries none is left as it is.
    let mut gone = doc.clone();
    assert!(remove_section_break(&mut gone, &Path::body(2)));
    assert_eq!(gone.sections().len(), 1);
    assert_eq!(gone.paragraph(&Path::body(2)).unwrap().text(), "wo");
    assert!(!remove_section_break(&mut gone, &Path::body(2)));
    // A paragraph that carries one removes its own, not the one before.
    insert_section_break(&mut doc, &body(2, 1), SectionStart::NextPage).unwrap();
    assert_eq!(doc.sections().len(), 3);
    assert!(remove_section_break(&mut doc, &Path::body(2)));
    assert!(!has_section_break(&doc, &Path::body(2)));
    assert!(has_section_break(&doc, &Path::body(1)));
}

#[test]
fn a_break_in_a_paragraph_that_carries_one_leaves_that_one_at_the_end() {
    let mut doc = doc_of(&["one", "two", "three"]);
    insert_section_break(&mut doc, &body(1, 3), SectionStart::NextPage).unwrap();
    // Block 1 "two" carries the first break; cut it again in the middle.
    insert_section_break(&mut doc, &body(1, 1), SectionStart::Continuous).unwrap();
    let sections = doc.sections();
    assert_eq!(sections.len(), 3);
    assert_eq!(doc.paragraph(&Path::body(1)).unwrap().text(), "t");
    assert_eq!(doc.paragraph(&Path::body(2)).unwrap().text(), "wo");
    // The paragraph that carried the old break (now "wo") still does.
    assert!(has_section_break(&doc, &Path::body(2)));
    assert!(has_section_break(&doc, &Path::body(1)));
    assert_eq!(sections[1].1.start, SectionStart::Continuous);
}

#[test]
fn a_break_is_refused_outside_the_body_and_in_tables() {
    let mut doc = doc_of(&["one"]);
    doc.marginals.push(Arc::new(Story {
        blocks: vec![Block::paragraph(text_para("head"))],
        part: None,
    }));
    let before = doc.clone();
    let in_header = Pos::new(Path::in_story(StoryId::Marginal(0), 0), 1);
    assert!(insert_section_break(&mut doc, &in_header, SectionStart::NextPage).is_none());
    assert!(insert_section_break(&mut doc, &body(5, 0), SectionStart::NextPage).is_none());
    let in_cell = Pos::new(Path::body(0).cell_block(0, 0, 0), 0);
    assert!(insert_section_break(&mut doc, &in_cell, SectionStart::NextPage).is_none());
    assert_eq!(doc, before);
}

#[test]
fn deleting_across_the_mark_removes_the_break_and_the_text_takes_the_next_setup() {
    let mut doc = doc_of(&["one", "two"]);
    Arc::make_mut(&mut doc.last_section).page = (12_240, 15_840);
    insert_section_break(&mut doc, &body(0, 1), SectionStart::NextPage).unwrap();
    // Make the first section different, to see which one the text gets.
    let narrower = page_setup(&doc, 0).unwrap().with_paper(8_000, 10_000);
    set_page_setup(&mut doc, PageScope::Section(0), &narrower).unwrap();
    assert_eq!(doc.sections().len(), 2);
    // Delete at the end of the carrier joins the next paragraph.
    let mut forward = doc.clone();
    delete_forward(&mut forward, &body(0, 1));
    assert_eq!(forward.sections().len(), 1);
    assert_eq!(forward.paragraph(&Path::body(0)).unwrap().text(), "one");
    assert_eq!(forward.last_section.page, (12_240, 15_840));
    // Backspace at the start of the next paragraph does the same.
    let mut backward = doc.clone();
    delete_backward(&mut backward, &body(1, 0));
    assert_eq!(backward.sections().len(), 1);
    assert_eq!(backward.body.blocks.len(), 2);
    // The explicit command.
    let mut gone = doc.clone();
    assert!(remove_section_break(&mut gone, &Path::body(0)));
    assert_eq!(gone.sections().len(), 1);
    assert_eq!(gone.body.blocks.len(), 3);
    assert!(!remove_section_break(&mut gone, &Path::body(0)));
    assert!(!remove_section_break(&mut gone, &Path::body(1)));
}

#[test]
fn an_endnote_is_a_reference_and_a_note_in_the_endnotes() {
    let mut doc = doc_of(&["alpha"]);
    let selection = insert_endnote(&mut doc, &body(0, 5)).unwrap();
    let p = doc.paragraph(&Path::body(0)).unwrap();
    assert_eq!(p.text(), format!("alpha{OBJECT}"));
    assert!(matches!(p.runs.last().unwrap().kind, Inline::Endnote(1)));
    assert_eq!(doc.endnotes.notes.len(), 1);
    assert!(doc.footnotes.notes.is_empty());
    assert_eq!(doc.endnotes.notes[0].id, 1);
    // The caret is in the note, after the mark and the space.
    assert_eq!(selection.focus.path.story, StoryId::Endnote(1));
    assert_eq!(selection.focus.offset, OBJECT.len() + 1);
    let mark = &doc.endnotes.notes[0].blocks[0].as_paragraph().unwrap().runs[0];
    assert!(matches!(mark.kind, Inline::Endnote(1)));
    // The next one is numbered on.
    insert_endnote(&mut doc, &body(0, 0)).unwrap();
    assert_eq!(
        doc.endnotes.notes.iter().map(|n| n.id).collect::<Vec<_>>(),
        vec![1, 2]
    );
    // Not in a note or a header.
    let in_note = Pos::new(Path::in_story(StoryId::Endnote(1), 0), 0);
    assert!(insert_endnote(&mut doc, &in_note).is_none());
    // Deleting the reference takes the note.
    let end = Pos::new(Path::body(0), doc.paragraph(&Path::body(0)).unwrap().len());
    delete(&mut doc, &body(0, 0), &end);
    assert!(doc.endnotes.notes.is_empty());
}

#[test]
fn endnotes_take_their_own_styles_where_the_document_has_them() {
    use crate::{ParaProps, Style, StyleKind, StyleSheet};
    let mut doc = doc_of(&["alpha"]);
    let base = Style {
        id: Arc::from("EndnoteText"),
        name: "endnote text".to_owned(),
        kind: StyleKind::Paragraph,
        based_on: None,
        next: None,
        para: ParaProps::default(),
        run: look(),
        hidden: false,
        quick: false,
        priority: 0,
        own_para: Default::default(),
        own_run: Default::default(),
    };
    let reference = Style {
        id: Arc::from("EndnoteReference"),
        kind: StyleKind::Character,
        run: RunLook {
            position: crate::VertAlign::Superscript,
            ..look()
        },
        ..base.clone()
    };
    let styles = StyleSheet {
        styles: vec![base, reference],
        ..StyleSheet::default()
    };
    doc.styles = Arc::new(styles);
    insert_endnote(&mut doc, &body(0, 5)).unwrap();
    let p = doc.paragraph(&Path::body(0)).unwrap();
    let run = p.runs.last().unwrap();
    assert_eq!(run.style.as_deref(), Some("EndnoteReference"));
    assert_eq!(run.look.position, crate::VertAlign::Superscript);
    let note = doc.endnotes.notes[0].blocks[0].as_paragraph().unwrap();
    assert_eq!(note.props.style.as_deref(), Some("EndnoteText"));
}

#[test]
fn twips_are_twips() {
    // A guard for the constants the dialog relies on.
    let sixth: Twips = MIN_COLUMN_WIDTH;
    assert!(sixth > 0 && MIN_TEXT >= sixth && MAX_PAPER == 22 * 1_440);
}
