//! Through the view: the cells of one tracked column operation are one
//! change to accept, reject, step through and name in the status bar.

use std::sync::Arc;

use aster_writer::track::ChangeKind;
use aster_writer::{
    Block, Cell, Change, Document, Margins, Paragraph, Path, Pos, Row, Run, RunLook, Section,
    Story, Table, VMerge,
};

use super::*;

fn look() -> RunLook {
    RunLook {
        size: 10.0,
        ..RunLook::default()
    }
}

pub(super) fn para(s: &str) -> Block {
    Block::paragraph(Paragraph {
        runs: vec![Run::text(s, look())],
        base: look(),
        mark: look(),
        ..Paragraph::default()
    })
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

fn cell(text: &str) -> Cell {
    Cell {
        blocks: vec![para(text)],
        ..Cell::default()
    }
}

/// A table of `rows` rows and two columns as wide as the text area, after a
/// paragraph, with tracking on.
pub(super) fn document(rows: usize) -> Document {
    let mut document = Document {
        body: Story {
            blocks: vec![
                para("before"),
                Block::table(Table {
                    columns: vec![2600, 2600],
                    rows: (0..rows)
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
    document
}

pub(super) fn view_of(document: Document) -> DocView {
    let mut view = DocView::new(document);
    view.resize(600, 500, 1.0);
    view.set_zoom(Zoom::Percent(100.0));
    view.set_reviewer("Rae Reviewer", "RR");
    view.set_review_date(Some("2024-07-01T12:00:00Z"));
    view
}

pub(super) fn cell_pos(row: usize, cell: usize) -> Pos {
    Pos::new(Path::body(1).cell_block(row, cell, 0), 0)
}

pub(super) fn table(view: &DocView) -> Table {
    view.document().body.blocks[1].as_table().cloned().unwrap()
}

pub(super) fn widths(view: &DocView) -> Vec<usize> {
    table(view).rows.iter().map(|r| r.cells.len()).collect()
}

pub(super) fn count(view: &DocView, kind: ChangeKind) -> usize {
    view.changes().iter().filter(|c| c.kind == kind).count()
}

pub(super) fn caret(view: &mut DocView, row: usize, cell: usize) {
    let at = cell_pos(row, cell);
    view.set_selection(at.clone(), at);
}

pub(super) fn focus(view: &DocView) -> Pos {
    view.selection_value().unwrap().focus
}

#[test]
fn rejecting_one_cell_of_an_inserted_column_takes_the_whole_column() {
    let mut view = view_of(document(3));
    let original = view.document().clone();
    caret(&mut view, 0, 1);
    assert!(view.insert_columns(false));
    assert_eq!(widths(&view), [3, 3, 3]);
    let marked = view.document().clone();
    // One entry for the column, not one for each cell.
    assert_eq!(count(&view, ChangeKind::CellInserted), 1);
    caret(&mut view, 1, 2);
    assert_eq!(
        view.change_at_caret().map(|c| c.kind),
        Some(ChangeKind::CellInserted)
    );
    assert!(view.reject_changes());
    assert_eq!(widths(&view), [2, 2, 2]);
    assert_eq!(table(&view).columns, [2600, 2600]);
    assert!(aster_writer::edit::same_content(view.document(), &original));
    // One step of undo brings the marked column back.
    assert!(view.undo());
    assert!(aster_writer::edit::same_content(view.document(), &marked));
    assert_eq!(count(&view, ChangeKind::CellInserted), 1);
}

#[test]
fn accepting_one_cell_of_an_inserted_column_keeps_the_whole_column() {
    let mut view = view_of(document(3));
    caret(&mut view, 0, 1);
    assert!(view.insert_columns(false));
    caret(&mut view, 2, 2);
    assert!(view.accept_changes());
    assert_eq!(widths(&view), [3, 3, 3]);
    assert!(
        table(&view)
            .rows
            .iter()
            .all(|r| r.cells.iter().all(|c| c.track.inserted.is_none()))
    );
    assert_eq!(count(&view, ChangeKind::CellInserted), 0);
}

#[test]
fn accepting_one_cell_of_a_deleted_column_takes_the_whole_column() {
    let mut view = view_of(document(3));
    caret(&mut view, 1, 0);
    assert!(view.delete_columns());
    assert_eq!(widths(&view), [2, 2, 2]);
    assert_eq!(count(&view, ChangeKind::CellDeleted), 1);
    // The caret is in a cell of the deleted column: the status bar names
    // the cell, not the text deleted in it.
    caret(&mut view, 2, 0);
    assert_eq!(
        view.change_at_caret().map(|c| c.kind),
        Some(ChangeKind::CellDeleted)
    );
    let marked = view.document().clone();
    assert!(view.accept_changes());
    assert_eq!(widths(&view), [1, 1, 1]);
    let t = table(&view);
    assert_eq!(t.columns.len(), 1);
    assert!(
        t.rows
            .iter()
            .all(|r| r.grid_before == 0 && r.grid_after == 0)
    );
    assert!(view.undo());
    assert!(aster_writer::edit::same_content(view.document(), &marked));
    // Rejecting instead keeps the column and drops the marks.
    caret(&mut view, 1, 0);
    assert!(view.reject_changes());
    assert_eq!(widths(&view), [2, 2, 2]);
    assert_eq!(count(&view, ChangeKind::CellDeleted), 0);
}

#[test]
fn a_selection_over_part_of_the_column_takes_the_whole_column() {
    let mut view = view_of(document(3));
    caret(&mut view, 0, 1);
    assert!(view.insert_columns(false));
    view.set_selection(cell_pos(1, 2), cell_pos(2, 2));
    assert!(view.reject_changes());
    assert_eq!(widths(&view), [2, 2, 2]);
}

#[test]
fn stepping_stops_once_for_each_column() {
    let mut view = view_of(document(3));
    caret(&mut view, 0, 1);
    assert!(view.insert_columns(false));
    caret(&mut view, 0, 0);
    assert!(view.delete_columns());
    assert_eq!(count(&view, ChangeKind::CellInserted), 1);
    assert_eq!(count(&view, ChangeKind::CellDeleted), 1);
    let deleted = cell_pos(0, 0);
    let inserted = cell_pos(0, 2);
    let before = Pos::new(Path::body(0), 0);
    view.set_selection(before.clone(), before);
    assert!(view.next_change());
    assert_eq!(focus(&view), deleted);
    assert!(view.next_change());
    assert_eq!(focus(&view), inserted);
    // After the last, the first again: no stop at the other rows.
    assert!(view.next_change());
    assert_eq!(focus(&view), deleted);
    assert!(view.previous_change());
    assert_eq!(focus(&view), inserted);
    assert!(view.previous_change());
    assert_eq!(focus(&view), deleted);
}

#[test]
fn two_columns_put_in_one_after_the_other_stay_two_changes() {
    let mut view = view_of(document(3));
    caret(&mut view, 0, 1);
    assert!(view.insert_columns(false));
    caret(&mut view, 0, 2);
    assert!(view.insert_columns(false));
    assert_eq!(widths(&view), [4, 4, 4]);
    assert_eq!(count(&view, ChangeKind::CellInserted), 2);
    // Rejecting the first takes only its column.
    caret(&mut view, 1, 2);
    assert!(view.reject_changes());
    assert_eq!(widths(&view), [3, 3, 3]);
    assert_eq!(count(&view, ChangeKind::CellInserted), 1);
}

#[test]
fn a_merged_cell_in_the_column_goes_with_it() {
    let change = Arc::new(Change {
        id: 9,
        author: Arc::from("Rae Reviewer"),
        date: Some(Arc::from("2024-07-01T12:00:00Z")),
        moved: false,
    });
    let mut document = document(3);
    if let Some(Block::Table(t)) = document.body.blocks.get_mut(1) {
        let t = Arc::make_mut(t);
        t.columns = vec![1700, 1700, 1800];
        for (r, row) in t.rows.iter_mut().enumerate() {
            let mut added = cell("");
            added.merge = match r {
                0 => VMerge::Start,
                1 => VMerge::Continue,
                _ => VMerge::None,
            };
            added.track.inserted = Some(change.clone());
            row.cells.push(added);
        }
    }
    let mut view = view_of(document);
    assert_eq!(count(&view, ChangeKind::CellInserted), 1);
    caret(&mut view, 1, 2);
    assert!(view.reject_changes());
    assert_eq!(widths(&view), [2, 2, 2]);
    let t = table(&view);
    assert_eq!(t.columns.len(), 2);
    assert!(
        t.rows
            .iter()
            .all(|r| r.cells.iter().all(|c| c.merge == VMerge::None))
    );
}
