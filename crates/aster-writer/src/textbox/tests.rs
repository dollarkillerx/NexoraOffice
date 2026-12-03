//! Text boxes as stories: addressing, listing and editing.

use std::sync::Arc;

use super::*;
use crate::edit::{self, History, ListKind, Selection};
use crate::{
    Cell, Drawing, Float, FloatAt, FloatAxis, FloatFrom, Inline, Paragraph, Pos, Row, Run, RunLook,
    RunPatch, Story, Table, Wrap,
};

fn look() -> RunLook {
    RunLook::default()
}

fn paragraph(text: &str) -> Paragraph {
    Paragraph {
        runs: vec![Run::text(text, look())],
        ..Paragraph::default()
    }
}

fn pb(text: &str) -> Block {
    Block::paragraph(paragraph(text))
}

fn drawing_of(text_box: TextBox) -> Run {
    let float = Float {
        wrap_text: crate::WrapText::BothSides,
        x: FloatAxis {
            from: FloatFrom::Margin,
            at: FloatAt::Start,
        },
        y: FloatAxis {
            from: FloatFrom::Paragraph,
            at: FloatAt::Start,
        },
        wrap: Wrap::Square,
        behind: false,
        distance: [0; 4],
        polygon: None,
    };
    Run::object(
        Inline::Drawing(Arc::new(Drawing {
            size: (1_000_000, 500_000),
            content: DrawingContent::TextBox(text_box),
            float: Some(float),
            alt: None,
            vml: false,
        })),
        look(),
    )
}

fn boxed(blocks: Vec<Block>) -> TextBox {
    TextBox {
        blocks,
        fill: None,
        line: None,
        insets: [0; 4],
        autofit: false,
        shape: None,
        direction: Default::default(),
    }
}

/// A paragraph with `text` and then a text box holding `blocks`.
fn anchor(text: &str, blocks: Vec<Block>) -> Block {
    let mut p = paragraph(text);
    p.runs.push(drawing_of(boxed(blocks)));
    Block::paragraph(p)
}

fn id(host: TextBoxHost, nth: u32) -> StoryId {
    StoryId::TextBox(TextBoxId { host, nth })
}

fn at(story: StoryId, block: usize, offset: usize) -> Pos {
    Pos::new(Path::in_story(story, block), offset)
}

/// Body: a paragraph with box 0, a table whose cell has box 1, a paragraph
/// with box 2 that holds a box of its own. A header with box 0.
fn sample() -> Document {
    let inner = anchor("inner ", vec![pb("nested")]);
    let cell = Cell {
        blocks: vec![anchor("cell ", vec![pb("in the cell")])],
        span: 1,
        ..Cell::default()
    };
    let table = Block::table(Table {
        columns: vec![3_000],
        rows: vec![Row {
            cells: vec![cell],
            ..Row::default()
        }],
        ..Table::default()
    });
    Document {
        body: Story {
            blocks: vec![
                anchor("one ", vec![pb("first"), pb("second")]),
                table,
                anchor("three ", vec![pb("outer"), inner]),
            ],
            part: None,
        },
        marginals: vec![Arc::new(Story {
            blocks: vec![anchor("head ", vec![pb("header box")])],
            part: None,
        })],
        ..Document::default()
    }
}

#[test]
fn boxes_are_numbered_per_story_in_reading_order() {
    let doc = sample();
    let sites = doc.text_box_sites();
    assert_eq!(
        sites.iter().map(|s| s.id).collect::<Vec<_>>(),
        vec![
            id(TextBoxHost::Body, 0),
            id(TextBoxHost::Body, 1),
            id(TextBoxHost::Body, 2),
            id(TextBoxHost::Body, 3),
            id(TextBoxHost::Marginal(0), 0)
        ]
    );
    // The one in the cell is anchored in the paragraph of the cell.
    assert_eq!(sites[1].host.steps, vec![1, 0, 0, 0]);
    assert_eq!(sites[0].host.steps, vec![0]);
    // Its drawing is the second run, after the text "one ".
    assert_eq!((sites[0].run, sites[0].offset), (1, 4));
    assert_eq!(doc.all_stories().len(), 1 + 1 + 5);
    // A box inside a box has the next number and is anchored in the box.
    let nested = doc.text_box_sites_in(id(TextBoxHost::Body, 2));
    assert_eq!(nested.len(), 1);
    assert_eq!(nested[0].id, id(TextBoxHost::Body, 3));
    assert_eq!(nested[0].host.story, id(TextBoxHost::Body, 2));
    assert_eq!(nested[0].host.steps, vec![1]);
    assert_eq!((sites[2].run, sites[2].offset), (1, 6));
    assert_eq!(doc.text_box_texts(id(TextBoxHost::Body, 3)).len(), 0);
    assert_eq!(doc.story_blocks(id(TextBoxHost::Body, 2)).unwrap().len(), 2);
    assert_eq!(doc.story_blocks(id(TextBoxHost::Body, 3)).unwrap().len(), 1);
    assert!(doc.story_blocks(id(TextBoxHost::Body, 4)).is_none());
    assert!(doc.story_blocks(id(TextBoxHost::Footnote(9), 0)).is_none());
}

#[test]
fn the_text_of_every_box_is_listed_in_reading_order() {
    let doc = sample();
    let texts = doc.text_box_texts(StoryId::Body);
    let shown: Vec<(Option<StoryId>, u8, &str)> = texts
        .iter()
        .map(|t| (t.id, t.depth, t.text.as_str()))
        .collect();
    assert_eq!(
        shown,
        vec![
            (Some(id(TextBoxHost::Body, 0)), 0, "first\nsecond"),
            (Some(id(TextBoxHost::Body, 1)), 0, "in the cell"),
            (Some(id(TextBoxHost::Body, 2)), 0, "outer\ninner \u{fffc}"),
            (Some(id(TextBoxHost::Body, 3)), 1, "nested"),
        ]
    );
    let header = doc.text_box_texts(StoryId::Marginal(0));
    assert_eq!(header.len(), 1);
    assert_eq!(header[0].text, "header box");
    // Asking for the boxes in a box lists the boxes in it.
    let nested = doc.text_box_texts(id(TextBoxHost::Body, 2));
    assert_eq!(nested.len(), 1);
    assert_eq!(nested[0].id, Some(id(TextBoxHost::Body, 3)));
    assert_eq!(nested[0].depth, 0);
}

#[test]
fn text_is_typed_deleted_split_and_formatted_in_a_box() {
    let mut doc = sample();
    let story = id(TextBoxHost::Body, 0);
    let end = edit::insert_text(&mut doc, &at(story, 0, 5), " typed", None);
    assert_eq!(end, at(story, 0, 11));
    assert_eq!(doc.paragraph(&end.path).unwrap().text(), "first typed");
    let second = edit::split_paragraph(&mut doc, &at(story, 0, 5));
    assert_eq!(second, at(story, 1, 0));
    assert_eq!(doc.story_blocks(story).unwrap().len(), 3);
    let caret = edit::delete(&mut doc, &at(story, 1, 0), &at(story, 1, 3));
    assert_eq!(caret, at(story, 1, 0));
    edit::apply_run_patch(
        &mut doc,
        &at(story, 0, 0),
        &at(story, 0, 3),
        &RunPatch {
            bold: Some(true),
            ..RunPatch::default()
        },
    );
    assert!(
        doc.paragraph(&at(story, 0, 0).path).unwrap().runs[0]
            .look
            .bold
    );
    assert_eq!(
        doc.text_box_texts(StoryId::Body)[0].text,
        "first\nped\nsecond"
    );
    // The body and the other boxes were not touched.
    assert_eq!(doc.text_box_texts(StoryId::Body)[1].text, "in the cell");
    assert_eq!(
        doc.paragraph(&Path::body(0)).unwrap().text(),
        "one \u{fffc}"
    );
    // A range does not go from the box to the body.
    let before = doc.clone();
    edit::delete(&mut doc, &at(story, 0, 0), &Pos::new(Path::body(0), 2));
    assert!(edit::same_content(&doc, &before));
}

#[test]
fn lists_follow_in_a_box_and_do_not_continue_the_body() {
    let mut doc = sample();
    let story = id(TextBoxHost::Body, 0);
    edit::set_list(
        &mut doc,
        &at(story, 0, 0),
        &at(story, 1, 0),
        Some(ListKind::Numbered),
    );
    let labels: Vec<String> = doc
        .paragraphs_in(story)
        .iter()
        .map(|(_, p)| p.label.as_ref().map(|l| l.text.clone()).unwrap_or_default())
        .collect();
    assert_eq!(labels, vec!["1.", "2."]);
}

#[test]
fn undo_and_redo_restore_a_box_and_the_selection_in_it() {
    let before = sample();
    let story = id(TextBoxHost::Body, 1);
    let mut doc = before.clone();
    let caret = at(story, 0, 2);
    let mut history = History::new(10);
    let end = edit::insert_text(&mut doc, &caret, "XY", None);
    history.record(
        &before,
        &Selection::caret(caret.clone()),
        &Selection::caret(end.clone()),
        None,
    );
    let (undone, selection) = history.undo(&doc).unwrap();
    assert_eq!(selection.focus, caret);
    assert!(edit::same_content(&undone, &before));
    assert_eq!(undone.text_box_texts(StoryId::Body)[1].text, "in the cell");
    let (redone, selection) = history.redo(&undone).unwrap();
    assert_eq!(selection.focus, end);
    assert_eq!(
        redone.text_box_texts(StoryId::Body)[1].text,
        "inXY the cell"
    );
}

#[test]
fn only_the_path_to_the_edited_box_is_copied() {
    let before = sample();
    let mut doc = before.clone();
    edit::insert_text(&mut doc, &at(id(TextBoxHost::Body, 0), 1, 0), "z", None);
    // The other body blocks are the same allocations; the one holding the
    // edited box is a new one.
    assert!(doc.body.blocks[1].is(&before.body.blocks[1]));
    assert!(doc.body.blocks[2].is(&before.body.blocks[2]));
    assert!(!doc.body.blocks[0].is(&before.body.blocks[0]));
    assert!(Arc::ptr_eq(&doc.marginals[0], &before.marginals[0]));
    // A path that leads nowhere copies nothing.
    let mut same = before.clone();
    assert!(
        same.paragraph_mut(&Path::in_story(id(TextBoxHost::Body, 7), 0))
            .is_none()
    );
    assert!(same.body.blocks[0].is(&before.body.blocks[0]));
}

#[test]
fn a_text_box_is_not_pasted_into_a_text_box() {
    let mut doc = sample();
    let story = id(TextBoxHost::Body, 0);
    let paste = vec![anchor("pasted ", vec![pb("inner")])];
    let end = edit::insert_fragment(&mut doc, &at(story, 0, 0), &paste);
    assert_eq!(end.path.story, story);
    assert!(doc.text_box_sites_in(story).is_empty());
    assert_eq!(
        doc.paragraph(&at(story, 0, 0).path).unwrap().text(),
        "pasted first"
    );
}

#[test]
fn a_box_in_a_box_is_a_story_to_a_depth_of_three() {
    // Four boxes, each in the one before.
    let four = anchor("d ", vec![pb("level four")]);
    let three = anchor("c ", vec![pb("level three"), four]);
    let two = anchor("b ", vec![pb("level two"), three]);
    let mut doc = Document {
        body: Story {
            blocks: vec![anchor("a ", vec![pb("level one"), two])],
            part: None,
        },
        ..Document::default()
    };
    let ids: Vec<StoryId> = doc.text_box_sites().iter().map(|s| s.id).collect();
    assert_eq!(
        ids,
        vec![
            id(TextBoxHost::Body, 0),
            id(TextBoxHost::Body, 1),
            id(TextBoxHost::Body, 2)
        ]
    );
    // The fourth is read, not addressed.
    let texts = doc.text_box_texts(StoryId::Body);
    assert_eq!(texts.len(), 4);
    assert_eq!(texts[3].id, None);
    assert_eq!(texts[3].text, "level four");
    // Typing, undo-able snapshots and lookups work in the third.
    let story = id(TextBoxHost::Body, 2);
    let end = edit::insert_text(&mut doc, &at(story, 0, 11), "!", None);
    assert_eq!(end, at(story, 0, 12));
    assert_eq!(doc.paragraph(&end.path).unwrap().text(), "level three!");
    assert_eq!(
        doc.text_box_texts(StoryId::Body)[2].text,
        "level three!\nd \u{fffc}"
    );
    // The site of the third box is a paragraph of the second.
    let site = doc.text_box_site(story).unwrap();
    assert_eq!(site.host.story, id(TextBoxHost::Body, 1));
    assert!(doc.text_box(story).is_some());
}
