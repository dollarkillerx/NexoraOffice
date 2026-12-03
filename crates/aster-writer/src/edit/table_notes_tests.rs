//! Deleting rows, columns and tables that hold note references: the notes go
//! with them, and so do the comments made in those notes.

use super::table_tests::{cpos, labelled, look, pos, text_para, with_table};
use super::*;
use crate::{Annotation, Note, Notes};

/// "before", a 3 by 2 table, "after". The cell of row 1, column 0 refers to
/// footnote 1 and the cell of row 1, column 1 to endnote 1; "before" refers
/// to footnote 2, which nothing deletes. Footnote 1 holds a comment (id 7).
fn sample() -> Document {
    let mut doc = with_table(labelled(3, 2));
    let mut before = text_para("before");
    before.runs.push(Run::object(Inline::Footnote(2), look()));
    doc.body.blocks[0] = Block::paragraph(before);
    let reference = |inline| Run::object(inline, look());
    if let Some(Block::Table(t)) = doc.body.blocks.get_mut(1) {
        let t = Arc::make_mut(t);
        for (cell, inline) in [(0, Inline::Footnote(1)), (1, Inline::Endnote(1))] {
            if let Block::Paragraph(p) = &mut t.rows[1].cells[cell].blocks[0] {
                Arc::make_mut(p).runs.push(reference(inline));
            }
        }
    }
    let mut note_text = text_para("note");
    let mut marker = Run::object(Inline::Marker, look());
    marker.annotation = Some(Annotation::CommentReference(7));
    note_text.runs.push(marker);
    doc.footnotes = Notes {
        notes: vec![
            Note {
                id: 1,
                blocks: vec![Block::paragraph(note_text)],
            },
            Note {
                id: 2,
                blocks: vec![Block::paragraph(text_para("kept"))],
            },
        ],
        part: None,
    };
    doc.endnotes = Notes {
        notes: vec![Note {
            id: 1,
            blocks: vec![Block::paragraph(text_para("end"))],
        }],
        part: None,
    };
    doc.comments.push(Arc::new(crate::Comment {
        id: 7,
        author: "Ann".into(),
        initials: "A".into(),
        date: None,
        paragraphs: vec!["c".into()],
        rich: false,
    }));
    doc.renumber();
    doc
}

fn footnote_ids(doc: &Document) -> Vec<i32> {
    doc.footnotes.notes.iter().map(|n| n.id).collect()
}

fn endnote_ids(doc: &Document) -> Vec<i32> {
    doc.endnotes.notes.iter().map(|n| n.id).collect()
}

#[test]
fn deleting_a_row_takes_the_notes_of_its_cells_with_it() {
    let mut doc = sample();
    assert_eq!(
        (footnote_ids(&doc), endnote_ids(&doc)),
        (vec![1, 2], vec![1])
    );
    delete_rows(&mut doc, &cpos(1, 1, 0, 0), &cpos(1, 1, 0, 0));
    assert_eq!(
        footnote_ids(&doc),
        [2],
        "the one the body still refers to stays"
    );
    assert!(endnote_ids(&doc).is_empty());
    assert!(doc.comments.is_empty(), "the comment in the note goes too");
    // Another row leaves them alone.
    let mut doc = sample();
    delete_rows(&mut doc, &cpos(1, 0, 0, 0), &cpos(1, 0, 0, 0));
    assert_eq!(
        (footnote_ids(&doc), endnote_ids(&doc)),
        (vec![1, 2], vec![1])
    );
    assert_eq!(doc.comments.len(), 1);
}

#[test]
fn deleting_a_column_takes_the_notes_of_its_cells_with_it() {
    let mut doc = sample();
    delete_columns(&mut doc, &cpos(1, 0, 0, 0), &cpos(1, 0, 0, 0));
    assert_eq!(footnote_ids(&doc), [2]);
    assert_eq!(endnote_ids(&doc), [1], "the endnote is in the other column");
    assert!(doc.comments.is_empty());
    let mut doc = sample();
    delete_columns(&mut doc, &cpos(1, 0, 1, 0), &cpos(1, 0, 1, 0));
    assert_eq!(footnote_ids(&doc), [1, 2]);
    assert!(endnote_ids(&doc).is_empty());
}

#[test]
fn deleting_a_table_or_every_row_takes_all_its_notes_with_it() {
    let mut doc = sample();
    delete_table(&mut doc, &cpos(1, 0, 0, 0));
    assert_eq!(footnote_ids(&doc), [2]);
    assert!(endnote_ids(&doc).is_empty() && doc.comments.is_empty());
    let mut doc = sample();
    delete_rows(&mut doc, &cpos(1, 0, 0, 0), &cpos(1, 2, 0, 0));
    assert_eq!(footnote_ids(&doc), [2]);
    assert!(endnote_ids(&doc).is_empty());
    // Every column.
    let mut doc = sample();
    delete_columns(&mut doc, &cpos(1, 0, 0, 0), &cpos(1, 0, 1, 0));
    assert_eq!(footnote_ids(&doc), [2]);
    assert!(endnote_ids(&doc).is_empty());
    assert_eq!(doc.paragraphs().len(), 2, "before and after");
}

#[test]
fn deleting_a_note_reference_in_text_takes_the_comment_of_its_note_with_it() {
    let mut doc = sample();
    // The reference of footnote 2 is at the end of "before"; footnote 1 has
    // the comment.
    let mut body = text_para("x");
    body.runs.push(Run::object(Inline::Footnote(1), look()));
    doc.body.blocks.insert(0, Block::paragraph(body));
    doc.renumber();
    let len = doc.paragraph(&Path::body(0)).unwrap().len();
    // The row still refers to footnote 1, too: nothing goes.
    delete(&mut doc, &pos(0, 0), &pos(0, len));
    assert!(footnote_ids(&doc).contains(&1) && doc.comments.len() == 1);
    delete_rows(&mut doc, &cpos(2, 1, 0, 0), &cpos(2, 1, 0, 0));
    assert!(!footnote_ids(&doc).contains(&1));
    assert!(doc.comments.is_empty());
}
