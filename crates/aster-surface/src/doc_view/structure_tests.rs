//! Through the view: merged and split cells, new tables, section breaks,
//! deleted boxes and borders while tracking are one change each to step
//! through, name, accept and reject, and one step of undo; and where the
//! caret is after resolving.

use aster_writer::edit::{BorderPreset, BorderScope, same_content};
use aster_writer::track::ChangeKind;
use aster_writer::{Pos, SectionStart};

use super::column_group_tests::{caret, cell_pos, count, document, focus, table, view_of, widths};
use super::*;

fn kinds(view: &DocView) -> Vec<ChangeKind> {
    view.changes().iter().map(|c| c.kind).collect()
}

/// The caret is at a place the document has.
fn settled(view: &DocView) -> bool {
    let at = focus(view);
    view.document()
        .paragraph(&at.path)
        .is_some_and(|p| at.offset <= p.len())
}

#[test]
fn a_merge_through_the_view_is_one_change_named_at_any_of_its_cells() {
    let mut view = view_of(document(3));
    let original = view.document().clone();
    view.set_selection(cell_pos(0, 0), cell_pos(1, 1));
    assert!(view.merge_cells());
    assert_eq!(kinds(&view), [ChangeKind::CellsMerged]);
    // The cell is named from a place in either row it touched.
    for row in [0, 1] {
        caret(&mut view, row, 0);
        assert_eq!(
            view.change_at_caret().map(|c| c.kind),
            Some(ChangeKind::CellsMerged)
        );
    }
    let marked = view.document().clone();
    assert!(view.reject_changes());
    assert!(settled(&view));
    assert!(same_content(view.document(), &original));
    assert!(view.undo());
    assert!(same_content(view.document(), &marked));
    assert!(view.accept_changes());
    assert!(!view.document().has_changes());
    assert_eq!(widths(&view)[2], 2);
}

#[test]
fn a_split_through_the_view_is_one_change() {
    let mut view = view_of(document(2));
    let original = view.document().clone();
    caret(&mut view, 1, 1);
    assert!(view.split_cell(2, 1));
    assert_eq!(kinds(&view), [ChangeKind::CellsSplit]);
    assert_eq!(widths(&view), [2, 3]);
    assert!(view.reject_changes());
    assert!(settled(&view));
    assert!(same_content(view.document(), &original));
}

#[test]
fn stepping_stops_once_at_a_merge() {
    let mut view = view_of(document(3));
    view.set_selection(cell_pos(0, 0), cell_pos(2, 1));
    assert!(view.merge_cells());
    let before = Pos::new(Path::body(0), 0);
    view.set_selection(before.clone(), before);
    assert!(view.next_change());
    let first = focus(&view);
    // The one change again (the selection stays: nothing to move to), no
    // stop at the other rows.
    view.next_change();
    assert_eq!(focus(&view), first);
}

#[test]
fn a_table_made_through_the_view_is_one_change() {
    let mut view = view_of(document(1));
    let original = view.document().clone();
    let at = Pos::new(Path::body(2), 0);
    view.set_selection(at.clone(), at);
    assert!(view.insert_table(2, 3));
    assert_eq!(kinds(&view), [ChangeKind::TableInserted]);
    // The caret is in the first cell: the status bar names the table.
    assert_eq!(
        view.change_at_caret().map(|c| c.kind),
        Some(ChangeKind::TableInserted)
    );
    let before = Pos::new(Path::body(0), 0);
    view.set_selection(before.clone(), before);
    assert!(view.next_change());
    assert!(view.change_at_caret().is_some());
    let marked = view.document().clone();
    assert!(view.reject_changes());
    assert!(settled(&view));
    assert!(same_content(view.document(), &original));
    assert!(view.undo());
    assert!(same_content(view.document(), &marked));
    assert!(view.accept_changes());
    assert!(!view.document().has_changes());
}

#[test]
fn a_section_break_through_the_view_is_one_change() {
    let mut view = view_of(document(1));
    let original = view.document().clone();
    let at = Pos::new(Path::body(0), 2);
    view.set_selection(at.clone(), at.clone());
    assert!(view.insert_section_break(SectionStart::Continuous));
    assert_eq!(kinds(&view), [ChangeKind::MarkInserted]);
    // At the end of the first half, where the break is.
    view.set_selection(at.clone(), at);
    assert_eq!(
        view.change_at_caret().map(|c| c.kind),
        Some(ChangeKind::MarkInserted)
    );
    assert!(view.reject_changes());
    assert!(settled(&view));
    assert!(same_content(view.document(), &original));
}

#[test]
fn taking_out_a_section_break_through_the_view_is_a_deleted_mark() {
    let mut view = view_of(document(1));
    let at = Pos::new(Path::body(0), 2);
    view.set_selection(at.clone(), at);
    view.set_tracking(false);
    assert!(view.insert_section_break(SectionStart::NextPage));
    let mut plain = view.document().clone();
    plain.settings.track_changes = true;
    view.set_tracking(true);
    let at = Pos::new(Path::body(0), 6);
    view.set_selection(at.clone(), at);
    assert!(view.remove_section_break());
    assert_eq!(kinds(&view), [ChangeKind::MarkDeleted]);
    assert!(view.reject_changes());
    assert!(same_content(view.document(), &plain));
}

#[test]
fn a_deleted_picture_through_the_view_is_a_deletion() {
    use aster_writer::edit::insert_picture;
    let mut doc = document(1);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend([0; 20]);
    insert_picture(
        &mut doc,
        &Pos::new(Path::body(0), 2),
        std::sync::Arc::from(png),
        (1_000_000, 500_000),
        None,
    )
    .unwrap();
    let mut view = view_of(doc);
    let original = view.document().clone();
    view.set_selection(
        Pos::new(Path::body(0), 2),
        Pos::new(Path::body(0), 2 + aster_writer::OBJECT.len()),
    );
    assert!(view.backspace(Unit::Cluster));
    assert_eq!(kinds(&view), [ChangeKind::Deleted]);
    assert!(view.reject_changes());
    assert!(same_content(view.document(), &original));
}

#[test]
fn rejecting_one_inserted_column_then_the_other_restores_the_widths() {
    let mut view = view_of(document(2));
    let original = view.document().clone();
    caret(&mut view, 0, 1);
    assert!(view.insert_columns(false));
    // The table was made to fit again: the widths are not the old ones.
    assert_ne!(table(&view).columns, original_widths(&original));
    caret(&mut view, 0, 0);
    assert!(view.insert_columns(true));
    assert_eq!(count(&view, ChangeKind::CellInserted), 2);
    // The first one put in (now the third column) is rejected first.
    caret(&mut view, 1, 3);
    assert!(view.reject_changes());
    assert_eq!(count(&view, ChangeKind::CellInserted), 1);
    assert!(settled(&view));
    caret(&mut view, 1, 0);
    assert!(view.reject_changes());
    assert!(settled(&view));
    assert_eq!(table(&view).columns, original_widths(&original));
    assert!(same_content(view.document(), &original));
}

fn original_widths(document: &Document) -> Vec<aster_writer::Twips> {
    document.body.blocks[1].as_table().unwrap().columns.clone()
}

#[test]
fn rejecting_an_inserted_column_restores_the_widths_it_made_fit() {
    let mut view = view_of(document(2));
    let original = view.document().clone();
    caret(&mut view, 0, 0);
    assert!(view.insert_columns(false));
    assert_ne!(table(&view).columns, original_widths(&original));
    assert!(view.reject_changes());
    assert!(settled(&view));
    assert_eq!(table(&view).columns, original_widths(&original));
    assert!(same_content(view.document(), &original));
}

#[test]
fn the_caret_is_somewhere_the_document_has_after_every_kind_of_resolving() {
    // A rejected deleted column, an accepted deleted column, a rejected
    // inserted column and a rejected whole table, from any of the cells.
    for (accept, delete) in [(false, true), (true, true), (false, false)] {
        let mut view = view_of(document(3));
        caret(&mut view, 2, 1);
        if delete {
            assert!(view.delete_columns());
        } else {
            assert!(view.insert_columns(false));
        }
        caret(&mut view, 2, if delete { 1 } else { 2 });
        assert!(if accept {
            view.accept_changes()
        } else {
            view.reject_changes()
        });
        assert!(settled(&view), "{accept} {delete}");
    }
    let mut view = view_of(document(1));
    let at = Pos::new(Path::body(2), 0);
    view.set_selection(at.clone(), at);
    assert!(view.insert_table(2, 2));
    assert!(view.reject_all_changes());
    assert!(settled(&view));
}

/// One cell's borders, and a block of cells' borders, changed while
/// tracking: each cell whose lines changed has its change, rejecting gives
/// the old lines back and accepting is the untracked edit.
#[test]
fn borders_of_one_cell_and_of_a_block_of_cells_are_recorded_and_restored() {
    for (from, to) in [
        (cell_pos(1, 0), cell_pos(1, 0)),
        (cell_pos(0, 0), cell_pos(1, 1)),
    ] {
        let mut view = view_of(document(3));
        let original = view.document().clone();
        view.set_selection(from.clone(), to.clone());
        assert!(view.set_cell_borders(BorderScope::Cells, BorderPreset::All, 2.0, None));
        let marked = view.document().clone();
        assert!(marked.has_changes());
        assert!(
            view.changes()
                .iter()
                .all(|c| c.kind == ChangeKind::CellFormatting),
            "{:?}",
            view.changes()
        );
        // Untracked, the same edit.
        let mut plain = original.clone();
        plain.settings.track_changes = false;
        let mut plain_view = view_of(plain);
        plain_view.set_selection(from.clone(), to.clone());
        assert!(plain_view.set_cell_borders(BorderScope::Cells, BorderPreset::All, 2.0, None));
        assert!(
            !plain_view.document().has_changes() || plain_view.document().settings.track_changes
        );
        let mut accepted = marked.clone();
        aster_writer::edit::accept_all(&mut accepted);
        assert!(same_content(
            &accepted,
            &without_tracking(plain_view.document())
        ));
        let mut rejected = marked.clone();
        aster_writer::edit::reject_all(&mut rejected);
        assert!(same_content(&rejected, &original));
        assert_eq!(
            table_borders(&rejected),
            table_borders(&original),
            "the old lines are back"
        );
        assert!(view.undo());
        assert!(same_content(view.document(), &original));
    }
}

fn without_tracking(document: &Document) -> Document {
    let mut copy = document.clone();
    copy.settings.track_changes = true;
    aster_writer::edit::accept_all(&mut copy);
    copy
}

fn table_borders(document: &Document) -> Vec<Vec<[Option<aster_writer::Border>; 4]>> {
    document.body.blocks[1]
        .as_table()
        .unwrap()
        .rows
        .iter()
        .map(|r| r.cells.iter().map(|c| c.borders).collect())
        .collect()
}
