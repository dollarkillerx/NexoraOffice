//! Tests of what the format dialogs and the word count lean on: character
//! patches, the text of everything, the end of a note's reference.

use std::sync::Arc;

use super::*;
use crate::{Note, OBJECT, Story, VertAlign};

fn text_para(text: &str) -> Paragraph {
    Paragraph {
        runs: vec![Run::text(text, RunLook::default())],
        ..Paragraph::default()
    }
}

fn blocks(texts: &[&str]) -> Vec<Block> {
    texts
        .iter()
        .map(|t| Block::paragraph(text_para(t)))
        .collect()
}

/// A body of two paragraphs (a footnote 1 referred to after "Body one"), a
/// header and the footnote.
fn sample() -> Document {
    let mut body = text_para("Body one");
    body.runs
        .push(Run::object(Inline::Footnote(1), RunLook::default()));
    Document {
        body: Story {
            blocks: vec![Block::paragraph(body), Block::paragraph(text_para("two"))],
            part: None,
        },
        marginals: vec![Arc::new(Story {
            blocks: blocks(&["head", "second"]),
            part: None,
        })],
        footnotes: crate::Notes {
            notes: vec![Note {
                id: 1,
                blocks: blocks(&["note", "more"]),
            }],
            part: None,
        },
        ..Document::default()
    }
}

#[test]
fn everything_a_word_count_takes_in_leaves_out_headers_and_footers() {
    let doc = sample();
    assert_eq!(doc.plain_text().replace(OBJECT, ""), "Body one\ntwo");
    let all = doc.plain_text_all().replace(OBJECT, "");
    assert_eq!(all, "Body one\ntwo\nnote\nmore");
}

#[test]
fn the_end_of_a_notes_reference_is_found_in_the_body() {
    let doc = sample();
    let end = doc.note_reference_end(StoryId::Footnote(1)).unwrap();
    assert_eq!(
        end,
        Pos::new(Path::body(0), "Body one".len() + OBJECT.len())
    );
    assert_eq!(doc.note_reference_end(StoryId::Footnote(2)), None);
    assert_eq!(doc.note_reference_end(StoryId::Endnote(1)), None);
    assert_eq!(doc.note_reference_end(StoryId::Body), None);
}

#[test]
fn a_patch_sets_scripts_without_touching_the_other_and_strikes_exclusively() {
    let mut look = RunLook::default();
    RunPatch {
        superscript: Some(true),
        ..RunPatch::default()
    }
    .apply(&mut look);
    assert_eq!(look.position, VertAlign::Superscript);
    // Clearing subscript leaves superscript alone; clearing superscript
    // clears it.
    RunPatch {
        subscript: Some(false),
        ..RunPatch::default()
    }
    .apply(&mut look);
    assert_eq!(look.position, VertAlign::Superscript);
    RunPatch {
        superscript: Some(false),
        ..RunPatch::default()
    }
    .apply(&mut look);
    assert_eq!(look.position, VertAlign::Baseline);
    // Double strikethrough replaces single, and either off clears both.
    look.strike = true;
    RunPatch {
        double_strike: Some(true),
        ..RunPatch::default()
    }
    .apply(&mut look);
    assert!(look.double_strike && !look.strike);
    RunPatch {
        strike: Some(false),
        ..RunPatch::default()
    }
    .apply(&mut look);
    assert!(!look.double_strike && !look.strike);
    RunPatch {
        caps: Some(true),
        small_caps: Some(true),
        hidden: Some(true),
        spacing: Some(-30),
        raise: Some(3.5),
        ..RunPatch::default()
    }
    .apply(&mut look);
    assert!(look.caps && look.small_caps && look.hidden);
    assert_eq!((look.spacing, look.raise), (-30, 3.5));
}

#[test]
fn header_footer_distance_and_gutter_are_set_and_refused_by_name() {
    let mut doc = sample();
    let mut setup = page_setup(&doc, 0).unwrap();
    setup.margins.header = 300;
    setup.margins.footer = 500;
    setup.margins.gutter = 360;
    assert_eq!(
        set_page_setup(&mut doc, PageScope::Section(0), &setup),
        Ok(true)
    );
    let now = page_setup(&doc, 0).unwrap();
    assert_eq!(
        (now.margins.header, now.margins.footer, now.margins.gutter),
        (300, 500, 360)
    );
    // The other margins are as they were.
    assert_eq!(now.margins.top, setup.margins.top);
    for (side, change) in [
        (MarginSide::Header, 0),
        (MarginSide::Footer, 1),
        (MarginSide::Gutter, 2),
    ] {
        let mut bad = now;
        match change {
            0 => bad.margins.header = -1,
            1 => bad.margins.footer = MAX_PAPER + 1,
            _ => bad.margins.gutter = -20,
        }
        assert_eq!(
            set_page_setup(&mut doc, PageScope::Section(0), &bad),
            Err(PageSetupError::Margin(side))
        );
    }
    assert_eq!(page_setup(&doc, 0), Some(now));
}
