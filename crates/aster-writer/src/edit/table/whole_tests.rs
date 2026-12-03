//! Tests of the table as a whole: alignment, whole-table looks, distributing
//! and exact sizes.

use super::*;
use crate::Rgba;
use crate::edit::table_tests::{assert_valid, cpos, labelled, table_at, with_table};

const RED: Rgba = [255, 0, 0, 255];

fn doc3x3() -> Document {
    with_table(labelled(3, 3))
}

fn t(doc: &Document) -> &Table {
    table_at(doc, 1)
}

fn look() -> BorderLook {
    BorderLook {
        width: 1.5,
        color: Some(RED),
    }
}

#[test]
fn the_table_is_aligned_from_any_of_its_cells() {
    let mut doc = doc3x3();
    assert_eq!(table_align(&doc, &cpos(1, 2, 1, 0)), Some(Align::Left));
    assert!(set_table_align(&mut doc, &cpos(1, 2, 1, 0), Align::Center));
    assert_eq!(t(&doc).props.align, Align::Center);
    assert!(!set_table_align(&mut doc, &cpos(1, 0, 0, 0), Align::Center));
    assert!(set_table_align(&mut doc, &cpos(1, 0, 0, 0), Align::Right));
    // Not a table's alignment, and not in a table.
    assert!(!set_table_align(
        &mut doc,
        &cpos(1, 0, 0, 0),
        Align::Justify
    ));
    assert!(!set_table_align(
        &mut doc,
        &Pos::new(Path::body(0), 0),
        Align::Left
    ));
    assert_eq!(table_align(&doc, &Pos::new(Path::body(0), 0)), None);
    assert_eq!(t(&doc).props.align, Align::Right);
}

#[test]
fn the_whole_table_takes_a_border_preset_and_shading_from_a_caret() {
    let mut doc = doc3x3();
    let caret = cpos(1, 1, 1, 0);
    assert!(set_cell_borders(
        &mut doc,
        &caret,
        &caret,
        BorderScope::Table,
        BorderPreset::Outside,
        &look()
    ));
    let table = t(&doc);
    // Outside lines only: the middle cell has none, the corner has two.
    assert!(table.rows[1].cells[1].borders.iter().all(Option::is_none));
    assert!(table.rows[0].cells[0].borders[0].is_some());
    assert!(table.rows[0].cells[0].borders[1].is_some());
    assert!(table.rows[0].cells[0].borders[2].is_none());
    let state = border_state(&doc, &caret, &caret, BorderScope::Table).unwrap();
    assert!(state.outside && !state.all && !state.none && !state.inside);
    assert!(set_cell_borders(
        &mut doc,
        &caret,
        &caret,
        BorderScope::Table,
        BorderPreset::Inside,
        &look()
    ));
    let state = border_state(&doc, &caret, &caret, BorderScope::Table).unwrap();
    assert!(state.all && state.outside && state.inside);
    // The width and colour are those asked for.
    let line = t(&doc).rows[0].cells[0].borders[0].unwrap();
    assert_eq!((line.width, line.color), (1.5, Some(RED)));
    // Shading, any colour.
    assert!(set_shading(
        &mut doc,
        &caret,
        &caret,
        BorderScope::Table,
        Some([12, 34, 56, 255])
    ));
    assert!(
        t(&doc)
            .rows
            .iter()
            .flat_map(|r| &r.cells)
            .all(|c| c.shading == Some([12, 34, 56, 255]))
    );
    assert!(!set_shading(
        &mut doc,
        &caret,
        &caret,
        BorderScope::Table,
        Some([12, 34, 56, 255])
    ));
    assert!(set_shading(
        &mut doc,
        &caret,
        &caret,
        BorderScope::Table,
        None
    ));
    assert!(
        t(&doc)
            .rows
            .iter()
            .flat_map(|r| &r.cells)
            .all(|c| c.shading.is_none())
    );
    assert_valid(&doc);
}

#[test]
fn the_look_of_cells_marks_presets_only_where_all_cells_match() {
    let mut doc = doc3x3();
    let (a, b) = (cpos(1, 0, 0, 0), cpos(1, 1, 1, 0));
    // The block of four cells has its outside lines.
    set_cell_borders(
        &mut doc,
        &a,
        &b,
        BorderScope::Cells,
        BorderPreset::Outside,
        &look(),
    );
    let one = cell_look(&doc, &a, &b).unwrap();
    assert!(one.borders.outside && !one.borders.all && !one.borders.none);
    // A selection wider than that is mixed: no preset matches.
    let wide = cell_look(&doc, &a, &cpos(1, 2, 2, 0)).unwrap();
    assert_eq!(wide.borders, BorderState::default());
    // Shading: the same in a block, mixed beyond it.
    set_cell_shading(&mut doc, &a, &b, Some(RED));
    assert_eq!(cell_look(&doc, &a, &b).unwrap().shading, Some(Some(RED)));
    assert_eq!(
        cell_look(&doc, &a, &cpos(1, 2, 2, 0)).unwrap().shading,
        None
    );
    // The whole table from a caret, by scope.
    let whole = cell_look_in(&doc, &a, &a, BorderScope::Table).unwrap();
    assert_eq!(whole.shading, None);
    assert_eq!(
        cell_look(&doc, &cpos(1, 2, 2, 0), &cpos(1, 2, 2, 0))
            .unwrap()
            .shading,
        Some(None)
    );
    assert!(
        cell_look(
            &doc,
            &Pos::new(Path::body(0), 0),
            &Pos::new(Path::body(0), 0)
        )
        .is_none()
    );
}

#[test]
fn columns_are_distributed_over_the_selection_or_the_table() {
    let mut doc = with_table(labelled(2, 4));
    if let Some(table) = table_mut(&mut doc, &Path::body(1)) {
        table.columns = vec![1000, 3000, 500, 1500];
    }
    let (a, b) = (cpos(1, 0, 1, 0), cpos(1, 0, 2, 0));
    // Two columns: 3000 + 500 shared.
    assert!(distribute_columns(&mut doc, &a, &b, BorderScope::Cells));
    assert_eq!(t(&doc).columns, vec![1000, 1750, 1750, 1500]);
    // One column (a caret) is nothing to distribute.
    assert!(!distribute_columns(&mut doc, &a, &a, BorderScope::Cells));
    // The whole table: 6000 over four columns, odd twips to the first ones.
    assert!(distribute_columns(&mut doc, &a, &a, BorderScope::Table));
    assert_eq!(t(&doc).columns, vec![1500; 4]);
    assert!(!distribute_columns(&mut doc, &a, &a, BorderScope::Table));
    if let Some(table) = table_mut(&mut doc, &Path::body(1)) {
        table.columns = vec![1000, 1000, 1001];
        for row in &mut table.rows {
            row.cells.pop();
        }
    }
    assert!(distribute_columns(&mut doc, &a, &a, BorderScope::Table));
    assert_eq!(t(&doc).columns, vec![1001, 1000, 1000]);
    assert_eq!(
        column_widths(&doc, &a, &a, BorderScope::Table),
        Some(vec![1001, 1000, 1000])
    );
}

#[test]
fn rows_get_the_same_height() {
    let mut doc = with_table(labelled(4, 2));
    let (a, b) = (cpos(1, 1, 0, 0), cpos(1, 2, 1, 0));
    assert!(distribute_rows(&mut doc, &a, &b, BorderScope::Cells, 1001));
    let table = t(&doc);
    assert_eq!(table.rows[0].height, RowHeight::Auto);
    assert_eq!(table.rows[1].height, RowHeight::AtLeast(500));
    assert_eq!(table.rows[2].height, RowHeight::AtLeast(500));
    assert_eq!(table.rows[3].height, RowHeight::Auto);
    assert!(!distribute_rows(&mut doc, &a, &b, BorderScope::Cells, 1001));
    // A caret is one row: nothing to distribute.
    assert!(!distribute_rows(&mut doc, &a, &a, BorderScope::Cells, 1000));
    assert!(distribute_rows(&mut doc, &a, &a, BorderScope::Table, 2000));
    assert!(
        t(&doc)
            .rows
            .iter()
            .all(|r| r.height == RowHeight::AtLeast(500))
    );
    assert_eq!(
        row_heights(&doc, &a, &b, BorderScope::Cells),
        Some(vec![RowHeight::AtLeast(500); 2])
    );
    assert_eq!(
        block_rows(&doc, &a, &a, BorderScope::Table),
        Some((Path::body(1), 0, 3))
    );
}

#[test]
fn columns_get_an_exact_width() {
    let mut doc = doc3x3();
    let (a, b) = (cpos(1, 0, 0, 0), cpos(1, 0, 1, 0));
    assert!(set_columns_width(
        &mut doc,
        &a,
        &b,
        BorderScope::Cells,
        1800
    ));
    assert_eq!(t(&doc).columns, vec![1800, 1800, 1000]);
    assert!(!set_columns_width(
        &mut doc,
        &a,
        &b,
        BorderScope::Cells,
        1800
    ));
    // Held to the narrowest a column can be.
    assert!(set_columns_width(&mut doc, &a, &a, BorderScope::Table, 10));
    assert_eq!(t(&doc).columns, vec![MIN_COLUMN; 3]);
    assert!(set_columns_width(
        &mut doc,
        &a,
        &a,
        BorderScope::Table,
        100_000
    ));
    assert!(t(&doc).columns.iter().sum::<Twips>() <= MAX_TABLE_WIDTH);
    assert_valid(&doc);
}
