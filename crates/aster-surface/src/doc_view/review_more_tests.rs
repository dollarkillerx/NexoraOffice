//! Through the view: recorded formatting, table rows and pictures, replies
//! and resolved threads of comments, and comments in notes.

use std::sync::Arc;

use aster_writer::{
    Annotation, Block, Cell, Document, Inline, Margins, Note, Paragraph, Path, Pos, Row, Run,
    RunLook, Section, Story, StoryId, Table,
};

use super::*;

fn look() -> RunLook {
    RunLook {
        size: 10.0,
        ..RunLook::default()
    }
}

fn paragraph(s: &str) -> Paragraph {
    Paragraph {
        runs: vec![Run::text(s, look())],
        base: look(),
        mark: look(),
        ..Paragraph::default()
    }
}

fn para(s: &str) -> Block {
    Block::paragraph(paragraph(s))
}

fn pos(block: usize, offset: usize) -> Pos {
    Pos::new(Path::body(block), offset)
}

fn section() -> Arc<Section> {
    Arc::new(Section {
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
    })
}

fn view_of(document: Document) -> DocView {
    let mut view = DocView::new(document);
    view.resize(600, 500, 1.0);
    view.set_zoom(Zoom::Percent(100.0));
    view.set_reviewer("Rae Reviewer", "RR");
    view.set_review_date(Some("2024-07-01T12:00:00Z"));
    view
}

fn simple() -> DocView {
    view_of(Document {
        body: Story {
            blocks: vec![para("one two three"), para("second")],
            part: None,
        },
        last_section: section(),
        ..Document::default()
    })
}

fn tracking() -> DocView {
    let mut view = simple();
    assert!(view.set_tracking(true));
    view
}

fn plain(view: &DocView) -> Vec<String> {
    view.document()
        .paragraphs()
        .iter()
        .map(|(_, p)| p.text())
        .collect()
}

// --- formatting ---------------------------------------------------------------

#[test]
fn formatting_while_tracking_is_recorded_and_accept_and_reject_work() {
    let mut view = tracking();
    let original = view.document().clone();
    view.set_selection(pos(0, 0), pos(0, 3));
    assert!(view.command(DocCommand::Bold));
    view.set_selection(pos(1, 0), pos(1, 0));
    assert!(view.command(DocCommand::Align(aster_writer::Align::Center)));
    let changes = view.changes();
    assert_eq!(changes.len(), 2, "{changes:?}");
    assert!(
        changes
            .iter()
            .all(|c| c.author.as_deref() == Some("Rae Reviewer"))
    );
    assert!(view.has_tracked_changes());
    // Rejecting everything gives the original formatting back, one undo
    // brings the changes back, accepting keeps the new look.
    assert!(view.reject_all_changes());
    assert!(aster_writer::edit::same_content(view.document(), &original));
    assert!(view.undo());
    assert_eq!(view.changes().len(), 2);
    assert!(view.accept_all_changes());
    assert!(!view.has_tracked_changes());
    let run = &view.document().paragraph(&Path::body(0)).unwrap().runs[0];
    assert!(run.look.bold);
}

#[test]
fn the_font_and_paragraph_dialogs_are_recorded_while_tracking() {
    use crate::doc_view::dialog_format::{CharacterPatch, ParagraphDialog};
    let mut view = tracking();
    let original = view.document().clone();
    view.set_selection(pos(0, 0), pos(0, 3));
    let patch = CharacterPatch {
        double_strike: Some(true),
        small_caps: Some(true),
        spacing: Some(1.0),
        ..CharacterPatch::default()
    };
    assert_eq!(view.set_character_format(patch), Ok(true));
    view.set_selection(pos(1, 0), pos(1, 0));
    let dialog = ParagraphDialog {
        left_indent: Some(18.0),
        space_after: Some(6.0),
        ..ParagraphDialog::default()
    };
    assert_eq!(view.set_paragraph_format(dialog), Ok(true));
    assert_eq!(view.changes().len(), 2, "{:?}", view.changes());
    assert!(view.reject_all_changes());
    assert!(aster_writer::edit::same_content(view.document(), &original));
    assert!(view.undo());
    assert!(view.accept_all_changes());
    let p = view.document().paragraph(&Path::body(1)).unwrap();
    assert!(p.props.indent_left > 0);
}

#[test]
fn formatting_text_the_reviewer_typed_is_not_recorded() {
    let mut view = tracking();
    view.set_selection(pos(0, 3), pos(0, 3));
    assert!(view.type_text("XYZ"));
    let before = view.changes().len();
    view.set_selection(pos(0, 3), pos(0, 6));
    assert!(view.command(DocCommand::Bold));
    assert_eq!(view.changes().len(), before);
}

#[test]
fn formatting_without_tracking_records_nothing() {
    let mut view = simple();
    view.set_selection(pos(0, 0), pos(0, 3));
    assert!(view.command(DocCommand::Bold));
    assert!(!view.has_tracked_changes());
}

// --- rows and pictures ----------------------------------------------------------

fn table_view() -> DocView {
    let cell = |text: &str| Cell {
        blocks: vec![para(text)],
        ..Cell::default()
    };
    let mut document = Document {
        body: Story {
            blocks: vec![
                para("before"),
                Block::table(Table {
                    columns: vec![1500, 1500],
                    rows: (0..2)
                        .map(|r| Row {
                            cells: vec![cell(&format!("a{r}")), cell(&format!("b{r}"))],
                            ..Row::default()
                        })
                        .collect(),
                    ..Table::default()
                }),
                para("after"),
            ],
            part: None,
        },
        last_section: section(),
        ..Document::default()
    };
    document.settings.track_changes = true;
    view_of(document)
}

fn cell_pos(row: usize, cell: usize) -> Pos {
    Pos::new(Path::body(1).cell_block(row, cell, 0), 0)
}

fn rows(view: &DocView) -> Vec<(bool, bool)> {
    view.document().body.blocks[1]
        .as_table()
        .unwrap()
        .rows
        .iter()
        .map(|r| (r.inserted.is_some(), r.deleted.is_some()))
        .collect()
}

#[test]
fn rows_inserted_and_deleted_while_tracking_are_recorded() {
    let mut view = table_view();
    let original = view.document().clone();
    view.set_selection(cell_pos(0, 0), cell_pos(0, 0));
    assert!(view.insert_rows(false));
    assert_eq!(rows(&view), [(false, false), (true, false), (false, false)]);
    view.set_selection(cell_pos(2, 0), cell_pos(2, 0));
    assert!(view.delete_rows());
    assert_eq!(rows(&view), [(false, false), (true, false), (false, true)]);
    assert!(view.has_tracked_changes());
    assert!(view.reject_all_changes());
    assert!(aster_writer::edit::same_content(view.document(), &original));
    assert!(view.undo());
    assert!(view.accept_all_changes());
    assert_eq!(rows(&view), [(false, false), (false, false)]);
}

#[test]
fn a_picture_inserted_while_tracking_is_a_tracked_insertion() {
    let mut view = tracking();
    view.set_selection(pos(0, 3), pos(0, 3));
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend([0u8; 20]);
    assert_eq!(
        view.insert_picture(Arc::from(png), (20, 10), None),
        Ok(true)
    );
    let run = view
        .document()
        .paragraph(&Path::body(0))
        .unwrap()
        .runs
        .iter()
        .find(|r| matches!(r.kind, Inline::Drawing(_)))
        .cloned()
        .unwrap();
    assert!(matches!(run.annotation, Some(Annotation::Inserted(_))));
    assert!(view.reject_all_changes());
    assert_eq!(plain(&view)[0], "one two three");
}

#[test]
fn a_text_box_inserted_while_tracking_is_a_tracked_insertion() {
    let mut view = tracking();
    view.set_selection(pos(0, 3), pos(0, 3));
    assert!(view.can_insert_text_box());
    assert!(view.insert_text_box());
    assert!(view.has_tracked_changes());
    assert!(view.in_text_box().is_some());
    assert!(view.undo());
    assert!(view.document().text_box_sites().is_empty());
    assert!(!view.has_tracked_changes());
    assert!(view.insert_text_box());
    assert!(view.reject_all_changes());
    assert!(view.document().text_box_sites().is_empty());
}

// --- replies and resolved threads -------------------------------------------------

#[test]
fn replies_follow_their_comment_and_resolving_works_on_the_thread() {
    let mut view = simple();
    view.set_selection(pos(0, 4), pos(0, 7));
    let first = view.add_comment("first").unwrap();
    view.set_selection(pos(1, 0), pos(1, 6));
    let other = view.add_comment("other").unwrap();
    assert!(view.can_reply_comment(first));
    let reply = view.reply_comment(first, "reply").unwrap();
    let again = view.reply_comment(reply, "second reply").unwrap();
    let list = view.comments();
    let ids: Vec<i64> = list.iter().map(|c| c.id).collect();
    assert_eq!(ids, [first, reply, again, other]);
    assert_eq!(list[1].parent, Some(first));
    assert_eq!(list[2].parent, Some(first));
    assert_eq!(list[0].parent, None);
    assert_eq!(list[1].range, list[0].range);
    assert!(list.iter().all(|c| !c.resolved));
    assert_eq!(list[1].author, "Rae Reviewer");
    // Resolve through a reply: the whole thread, not the other comment.
    assert!(view.set_comment_resolved(reply, true));
    let list = view.comments();
    assert_eq!(
        list.iter().map(|c| c.resolved).collect::<Vec<_>>(),
        [true, true, true, false]
    );
    assert!(!view.set_comment_resolved(first, true));
    assert!(view.undo());
    assert!(view.comments().iter().all(|c| !c.resolved));
    // Deleting a reply leaves the others; deleting the first takes the rest.
    assert!(view.delete_comment(reply));
    assert_eq!(view.comments().len(), 3);
    assert!(view.delete_comment(first));
    let left: Vec<i64> = view.comments().iter().map(|c| c.id).collect();
    assert_eq!(left, [other]);
    assert!(view.undo());
    assert_eq!(view.comments().len(), 3);
    assert!(!view.can_reply_comment(99));
    assert_eq!(view.reply_comment(99, "x"), None);
}

// --- edits made for the assistant -----------------------------------------------------

#[test]
fn edits_for_the_assistant_are_recorded_for_the_reviewer_it_names() {
    use aster_writer::Reviewer;
    let who = Reviewer::new("Assistant", Some("2024-08-01T00:00:00Z"));
    let delete =
        |doc: &mut Document, selection: &aster_writer::edit::Selection, who: Option<&Reviewer>| {
            aster_writer::edit::record::delete(doc, who, &pos(0, 0), &pos(0, 4));
            Some(selection.clone())
        };
    // Tracking on: a tracked deletion by the assistant (not the view's
    // reviewer), one step of undo.
    let mut view = tracking();
    assert!(view.edit_document_as(&who, delete));
    let changes = view.changes();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].author.as_deref(), Some("Assistant"));
    assert_eq!(plain(&view)[0], "two three");
    assert!(view.undo());
    assert!(!view.has_tracked_changes());
    // With the view's own reviewer.
    assert!(view.edit_document_recorded(delete));
    assert_eq!(view.changes()[0].author.as_deref(), Some("Rae Reviewer"));
    // Tracking off: the plain edit.
    let mut view = simple();
    assert!(view.edit_document_as(&who, delete));
    assert!(!view.has_tracked_changes());
    assert_eq!(plain(&view)[0], "two three");
}

// --- comments in notes ------------------------------------------------------------

fn note_view() -> DocView {
    let mut first = paragraph("body text");
    first.runs.push(Run::object(Inline::Footnote(1), look()));
    let mut document = Document {
        body: Story {
            blocks: vec![Block::paragraph(first)],
            part: None,
        },
        footnotes: aster_writer::Notes {
            notes: vec![Note {
                id: 1,
                blocks: vec![para("note words here")],
            }],
            part: None,
        },
        last_section: section(),
        ..Document::default()
    };
    document.settings.track_changes = false;
    view_of(document)
}

#[test]
fn a_comment_can_be_made_in_a_note_and_answered() {
    let mut view = note_view();
    let note = |o| Pos::new(Path::in_story(StoryId::Footnote(1), 0), o);
    view.set_selection(note(0), note(4));
    assert!(view.can_add_comment());
    let id = view.add_comment("in the note").unwrap();
    let reply = view.reply_comment(id, "yes").unwrap();
    assert!(view.edit_comment(reply, "yes indeed"));
    let list = view.comments();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].range, Some((note(0), note(4))));
    assert_eq!(list[1].parent, Some(id));
    assert!(view.delete_comment(id));
    assert!(view.comments().is_empty());
}

#[test]
fn columns_shading_and_boxes_while_tracking_are_recorded_and_undone_by_reject() {
    use aster_writer::track::ChangeKind;
    let mut view = table_view();
    let original = view.document().clone();
    view.set_selection(cell_pos(0, 0), cell_pos(0, 0));
    assert!(view.insert_columns(false));
    view.set_selection(cell_pos(1, 0), cell_pos(1, 0));
    assert!(view.set_cell_shading(Some([255, 0, 0, 255])));
    let kinds = |view: &DocView| {
        view.document()
            .changes()
            .iter()
            .map(|c| c.kind)
            .collect::<Vec<_>>()
    };
    let listed = kinds(&view);
    assert!(listed.contains(&ChangeKind::CellInserted), "{listed:?}");
    assert!(listed.contains(&ChangeKind::CellFormatting), "{listed:?}");
    assert!(view.reject_all_changes());
    assert!(kinds(&view).is_empty());
    assert!(aster_writer::edit::same_content(view.document(), &original));
}

#[test]
fn a_text_box_deleted_while_tracking_is_recorded_and_undo_brings_it_back() {
    // A box that was there before tracking began: the deletion is recorded
    // (the box stays in the deleted text, laid out and not editable), and it
    // is one step of undo; rejecting brings the box back.
    let mut view = simple();
    view.set_selection(pos(0, 3), pos(0, 3));
    assert!(view.insert_text_box());
    assert!(view.select_text_box());
    assert!(view.set_tracking(true));
    let before = view.document().clone();
    assert_eq!(view.document().text_box_sites().len(), 1);
    assert!(view.delete_forward(Unit::Cluster));
    assert!(view.document().text_box_sites().is_empty());
    assert!(view.has_tracked_changes());
    assert_eq!(plain(&view)[0], "one two three");
    assert!(view.undo());
    assert_eq!(view.document().text_box_sites().len(), 1);
    assert!(view.redo());
    assert!(view.reject_all_changes());
    assert_eq!(view.document().text_box_sites().len(), 1);
    assert!(aster_writer::edit::same_content(view.document(), &before));
}

#[test]
fn a_text_box_the_reviewer_inserted_and_deletes_again_leaves_no_trace() {
    let mut view = tracking();
    view.set_selection(pos(0, 3), pos(0, 3));
    assert!(view.insert_text_box());
    assert!(view.has_tracked_changes());
    assert!(view.select_text_box());
    assert!(view.backspace(Unit::Cluster));
    assert!(view.document().text_box_sites().is_empty());
    assert!(!view.has_tracked_changes());
    assert_eq!(plain(&view)[0], "one two three");
    assert!(view.undo());
    assert_eq!(view.document().text_box_sites().len(), 1);
    assert!(view.has_tracked_changes());
    // Rejecting what is left takes the box away as before.
    assert!(view.reject_all_changes());
    assert!(view.document().text_box_sites().is_empty());
}

/// A table as wide as the text area (5200 twips): a column put in makes it
/// too wide, and the view scales it to fit.
fn full_width_view() -> DocView {
    let mut view = table_view();
    let mut document = view.document().clone();
    if let Some(Block::Table(table)) = document.body.blocks.get_mut(1) {
        Arc::make_mut(table).columns = vec![2600, 2600];
    }
    view = view_of(document);
    view
}

fn grid(view: &DocView) -> Vec<i32> {
    view.document().body.blocks[1]
        .as_table()
        .unwrap()
        .columns
        .to_vec()
}

#[test]
fn a_tracked_column_with_the_width_fit_rejects_to_the_start_and_accepts_like_the_untracked_one() {
    let at = cell_pos(0, 0);
    // The same edit with tracking off.
    let mut plain_view = full_width_view();
    plain_view.set_tracking(false);
    plain_view.set_selection(at.clone(), at.clone());
    assert!(plain_view.insert_columns(false));
    let fitted = grid(&plain_view);
    assert_eq!(fitted.len(), 3);
    assert_ne!(fitted, [2600, 2600, 2600], "the table was scaled to fit");
    assert_eq!(fitted.iter().sum::<i32>(), 5200);

    let mut view = full_width_view();
    assert!(view.is_tracking());
    let original = view.document().clone();
    view.set_selection(at.clone(), at.clone());
    assert!(view.insert_columns(false));
    assert_eq!(grid(&view), fitted);
    // Reject all: the starting table, widths included.
    assert!(view.reject_all_changes());
    assert_eq!(grid(&view), [2600, 2600]);
    assert!(aster_writer::edit::same_content(view.document(), &original));
    // Undo, then accept all: what the untracked edit gives.
    assert!(view.undo());
    assert!(view.accept_all_changes());
    assert_eq!(grid(&view), fitted);
    let table = |v: &DocView| v.document().body.blocks[1].as_table().cloned().unwrap();
    let (tracked, direct) = (table(&view), table(&plain_view));
    assert_eq!(tracked.columns, direct.columns);
    assert_eq!(tracked.rows.len(), direct.rows.len());
    for (a, b) in tracked.rows.iter().zip(&direct.rows) {
        assert_eq!(a.cells.len(), b.cells.len());
        assert!(a.cells.iter().all(|c| c.track.inserted.is_none()));
    }
}
