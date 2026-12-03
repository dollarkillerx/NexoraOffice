//! Where bookmarks between blocks, table styles, tracked table changes and
//! text direction meet, through the view (items 10 and 11 of the seams).

use super::*;
use aster_writer::table_style::{
    CellSpot, Styled, TableLook, TableOwn, TableStyleSet, TableStyles,
};
use aster_writer::track::ChangeKind;
use aster_writer::{
    Annotation, ParaProps, Style, StyleKind, StyleSheet, TableProps, TextDir, Twips,
};

/// A stand-in for what a reader knows of table styles: "Fancy" shades the
/// first row.
#[derive(Debug)]
struct Fancy;

impl TableStyles for Fancy {
    fn default_style(&self) -> Option<Arc<str>> {
        Some(Arc::from("Plain"))
    }

    fn table_margins(&self, _: Option<&str>, _: &TableOwn) -> [Twips; 4] {
        TableProps::default().cell_margins
    }

    fn cell(
        &self,
        style: Option<&str>,
        look: TableLook,
        spot: &CellSpot,
        _: &TableOwn,
        margins: [Twips; 4],
    ) -> Styled {
        let header = style == Some("Fancy") && look.first_row && spot.row == 0;
        Styled {
            borders: [None; 4],
            shading: header.then_some([200, 0, 0, 255]),
            margins,
            layer: None,
        }
    }
}

fn table_style(id: &str) -> Style {
    Style {
        id: id.into(),
        name: id.to_owned(),
        kind: StyleKind::Table,
        based_on: None,
        next: None,
        para: ParaProps::default(),
        run: RunLook::default(),
        hidden: false,
        quick: false,
        priority: 1,
        own_para: Default::default(),
        own_run: Default::default(),
    }
}

fn start(id: i64, name: &str) -> Annotation {
    Annotation::BookmarkStart {
        id,
        name: name.into(),
    }
}

/// `alpha`, a table of three rows by two with the style "Plain" (and a
/// bookmark "Between" that starts before the second row and ends before the
/// third), `omega`. Cells that run `direction`.
fn styled(direction: TextDir) -> Document {
    let mut table = match table(&[&["a", "b"], &["c", "d"], &["e", "f"]]) {
        Block::Table(table) => (*table).clone(),
        _ => unreachable!(),
    };
    for row in &mut table.rows {
        for cell in &mut row.cells {
            cell.direction = direction;
        }
    }
    table.props.style = Some(Arc::from("Plain"));
    fn first(table: &mut Table, row: usize) -> &mut Paragraph {
        match &mut table.rows[row].cells[0].blocks[0] {
            Block::Paragraph(p) => Arc::make_mut(p),
            _ => unreachable!(),
        }
    }
    first(&mut table, 1).lead = vec![start(7, "Between")];
    first(&mut table, 2).lead = vec![Annotation::BookmarkEnd(7)];
    let mut sheet = StyleSheet::default();
    sheet.styles.push(table_style("Plain"));
    sheet.styles.push(table_style("Fancy"));
    let mut document = doc(vec![
        pb("alpha"),
        Block::Table(Arc::new(table)),
        pb("omega"),
    ]);
    document.styles = Arc::new(sheet);
    document.table_styles = TableStyleSet(Some(Arc::new(Fancy) as Arc<dyn TableStyles>));
    document
}

fn names(view: &DocView) -> Vec<String> {
    view.bookmarks(true).into_iter().map(|b| b.name).collect()
}

fn tracked(document: Document) -> DocView {
    let mut view = view_of(document);
    view.set_reviewer("Rae Reviewer", "RR");
    view.set_review_date(Some("2024-07-01T12:00:00Z"));
    assert!(view.set_tracking(true));
    view
}

fn first_cell(table: usize, row: usize, cell: usize) -> Pos {
    cell_pos(table, row, cell, 0)
}

fn the_table(view: &DocView) -> &Table {
    view.document().body.blocks[1].as_table().expect("a table")
}

fn directions(view: &DocView) -> Vec<TextDir> {
    the_table(view)
        .rows
        .iter()
        .flat_map(|r| r.cells.iter().map(|c| c.direction))
        .collect()
}

fn shadings(view: &DocView) -> Vec<Option<[u8; 4]>> {
    the_table(view)
        .rows
        .iter()
        .flat_map(|r| r.cells.iter().map(|c| c.shading))
        .collect()
}

#[test]
fn a_bookmark_between_rows_survives_tracked_merges_and_inserted_tables_and_their_rejection() {
    // Merge two cells of the row before it, tracked, then reject.
    let mut view = tracked(styled(TextDir::default()));
    assert_eq!(names(&view), ["Between"]);
    view.set_selection(first_cell(1, 0, 0), first_cell(1, 0, 1));
    assert!(view.merge_cells());
    assert_eq!(names(&view), ["Between"]);
    assert!(view.reject_all_changes());
    assert_eq!(names(&view), ["Between"]);
    // Merge cells of the row that carries its start.
    let mut view = tracked(styled(TextDir::default()));
    view.set_selection(first_cell(1, 1, 0), first_cell(1, 1, 1));
    assert!(view.merge_cells());
    assert_eq!(names(&view), ["Between"]);
    assert!(view.undo());
    assert_eq!(names(&view), ["Between"]);
    assert!(view.redo());
    assert!(view.reject_all_changes());
    assert_eq!(names(&view), ["Between"]);
    // The same merge accepted.
    let mut view = tracked(styled(TextDir::default()));
    view.set_selection(first_cell(1, 1, 0), first_cell(1, 1, 1));
    assert!(view.merge_cells());
    assert!(view.accept_all_changes());
    assert_eq!(names(&view), ["Between"]);
    // A table inserted before it and rejected.
    let mut view = tracked(styled(TextDir::default()));
    view.set_selection(pos(0, 0), pos(0, 0));
    assert!(view.insert_table(2, 2));
    assert!(
        view.document()
            .body
            .blocks
            .iter()
            .filter(|b| b.as_table().is_some())
            .count()
            == 2
    );
    assert!(view.reject_all_changes());
    assert_eq!(names(&view), ["Between"]);
    assert_eq!(
        view.document()
            .body
            .blocks
            .iter()
            .filter(|b| b.as_table().is_some())
            .count(),
        1
    );
    // The row after it deleted, untracked and tracked.
    let mut view = view_of(styled(TextDir::default()));
    view.set_selection(first_cell(1, 2, 0), first_cell(1, 2, 0));
    assert!(view.delete_rows());
    let listed = names(&view);
    assert!(listed.len() <= 1, "{listed:?}");
    let mut view = tracked(styled(TextDir::default()));
    view.set_selection(first_cell(1, 2, 0), first_cell(1, 2, 0));
    assert!(view.delete_rows());
    assert_eq!(names(&view), ["Between"]);
    assert!(view.reject_all_changes());
    assert_eq!(names(&view), ["Between"]);
    // A table style (it does not touch the paragraphs).
    let mut view = view_of(styled(TextDir::default()));
    view.set_selection(first_cell(1, 0, 0), first_cell(1, 0, 0));
    assert_eq!(view.set_table_style(Some("Fancy")), Ok(true));
    assert_eq!(names(&view), ["Between"]);
    assert!(view.undo());
    assert_eq!(names(&view), ["Between"]);
}

#[test]
fn the_row_that_carries_a_bookmark_is_deleted_without_losing_half_of_it() {
    // Untracked: the markers go with the row's first paragraph. The
    // bookmark must not be left with an end and no start, or the reverse.
    let mut view = view_of(styled(TextDir::default()));
    view.set_selection(first_cell(1, 1, 0), first_cell(1, 1, 0));
    assert!(view.delete_rows());
    let listed = view.bookmarks(true);
    assert!(listed.len() <= 1);
    for b in &listed {
        assert!(b.range.0 <= b.range.1, "{b:?}");
    }
    // Undo gives it back whole.
    assert!(view.undo());
    assert_eq!(names(&view), ["Between"]);
}

#[test]
fn a_table_style_with_tracking_is_not_recorded_and_rejecting_leaves_it_and_the_directions() {
    let mut view = tracked(styled(TextDir::Down));
    let before = directions(&view);
    assert!(before.iter().all(|d| *d == TextDir::Down));
    view.set_selection(first_cell(1, 0, 0), first_cell(1, 0, 0));
    assert_eq!(view.set_table_style(Some("Fancy")), Ok(true));
    assert_eq!(shadings(&view)[0], Some([200, 0, 0, 255]));
    assert_eq!(directions(&view), before);
    let listed: Vec<ChangeKind> = view.changes().into_iter().map(|c| c.kind).collect();
    // Decided: a style change is made without a record (Word records a
    // table property change; this program does not for the style).
    assert!(
        listed
            .iter()
            .all(|k| !matches!(k, ChangeKind::Inserted | ChangeKind::Deleted)),
        "{listed:?}"
    );
    // Rejecting everything leaves the style and its look.
    view.reject_all_changes();
    assert_eq!(
        the_table(&view).props.style.as_deref(),
        Some("Fancy"),
        "kept"
    );
    assert_eq!(shadings(&view)[0], Some([200, 0, 0, 255]));
    assert_eq!(directions(&view), before);
    // And it undoes as one step.
    assert!(view.undo());
    assert_eq!(the_table(&view).props.style.as_deref(), Some("Plain"));
    assert_eq!(shadings(&view)[0], None);
}

#[test]
fn merged_cells_of_a_styled_table_get_their_looks_and_directions_back_on_reject() {
    for direction in [TextDir::default(), TextDir::Down, TextDir::Up] {
        let mut view = tracked(styled(direction));
        view.set_selection(first_cell(1, 0, 0), first_cell(1, 0, 0));
        assert_eq!(view.set_table_style(Some("Fancy")), Ok(true));
        let shaded = shadings(&view);
        let before = the_table(&view).clone();
        // Merge the first row's two cells, tracked.
        view.set_selection(first_cell(1, 0, 0), first_cell(1, 0, 1));
        assert!(view.merge_cells(), "{direction:?}");
        assert!(directions(&view).iter().all(|d| *d == direction));
        assert!(view.reject_all_changes());
        // The cells are back with the conditional formatting of the first
        // row, their spans and the direction.
        assert_eq!(shadings(&view), shaded, "{direction:?}");
        assert_eq!(directions(&view), vec![direction; 6]);
        let after = the_table(&view);
        for (a, b) in after.rows.iter().zip(&before.rows) {
            assert_eq!(a.cells.len(), b.cells.len());
            for (x, y) in a.cells.iter().zip(&b.cells) {
                assert_eq!(
                    (x.span, x.shading, x.direction),
                    (y.span, y.shading, y.direction)
                );
            }
        }
        // Splitting and rejecting the same.
        let mut view = tracked(styled(direction));
        view.set_selection(first_cell(1, 0, 0), first_cell(1, 0, 0));
        assert_eq!(view.set_table_style(Some("Fancy")), Ok(true));
        let shaded = shadings(&view);
        if view.split_cell(2, 1) {
            assert!(view.reject_all_changes());
            assert_eq!(shadings(&view), shaded, "split {direction:?}");
            assert_eq!(directions(&view), vec![direction; 6]);
        }
    }
}

#[test]
fn a_turned_cell_keeps_its_direction_through_a_style_look_change() {
    let mut view = view_of(styled(TextDir::DownUpright));
    view.set_selection(first_cell(1, 0, 0), first_cell(1, 0, 0));
    assert_eq!(view.set_table_style(Some("Fancy")), Ok(true));
    let patch = aster_writer::edit::LookPatch {
        first_row: Some(false),
        ..Default::default()
    };
    assert_eq!(view.set_table_look(&patch), Ok(true));
    assert_eq!(shadings(&view)[0], None);
    assert!(directions(&view).iter().all(|d| *d == TextDir::DownUpright));
    assert!(view.undo() && view.undo());
    assert!(directions(&view).iter().all(|d| *d == TextDir::DownUpright));
}
