//! Tests of shading, borders and vertical alignment of cells.

use super::*;
use crate::edit::table_tests::{assert_valid, cpos, labelled, table_at, with_table};

const RED: Rgba = [255, 0, 0, 255];
const BLUE: Rgba = [0, 0, 255, 255];

fn doc3x3() -> Document {
    with_table(labelled(3, 3))
}

fn t(doc: &Document) -> &Table {
    table_at(doc, 1)
}

fn thick() -> BorderLook {
    BorderLook {
        width: 2.0,
        color: Some(BLUE),
    }
}

fn sides(table: &Table, r: usize, c: usize) -> [bool; 4] {
    let b = table.rows[r].cells[c].borders;
    [
        b[0].is_some(),
        b[1].is_some(),
        b[2].is_some(),
        b[3].is_some(),
    ]
}

#[test]
fn shading_goes_on_the_selected_cells_and_comes_off() {
    let mut doc = doc3x3();
    // A caret: one cell.
    assert!(set_cell_shading(
        &mut doc,
        &cpos(1, 0, 0, 0),
        &cpos(1, 0, 0, 0),
        Some(RED)
    ));
    assert_eq!(t(&doc).rows[0].cells[0].shading, Some(RED));
    assert_eq!(t(&doc).rows[0].cells[1].shading, None);
    // Nothing to change the second time.
    assert!(!set_cell_shading(
        &mut doc,
        &cpos(1, 0, 0, 0),
        &cpos(1, 0, 0, 0),
        Some(RED)
    ));
    // A block of cells.
    assert!(set_cell_shading(
        &mut doc,
        &cpos(1, 1, 0, 0),
        &cpos(1, 2, 1, 0),
        Some(BLUE)
    ));
    let table = t(&doc);
    for (r, c, expect) in [
        (0, 0, Some(RED)),
        (0, 1, None),
        (1, 0, Some(BLUE)),
        (1, 1, Some(BLUE)),
        (1, 2, None),
        (2, 0, Some(BLUE)),
        (2, 1, Some(BLUE)),
    ] {
        assert_eq!(table.rows[r].cells[c].shading, expect, "{r},{c}");
    }
    assert!(set_cell_shading(
        &mut doc,
        &cpos(1, 0, 0, 0),
        &cpos(1, 2, 2, 0),
        None
    ));
    assert!(
        t(&doc)
            .rows
            .iter()
            .flat_map(|r| &r.cells)
            .all(|c| c.shading.is_none())
    );
    // Outside a table: nothing.
    let outside = Pos::new(Path::body(0), 0);
    assert!(!set_cell_shading(&mut doc, &outside, &outside, Some(RED)));
}

#[test]
fn a_merged_cell_is_shaded_whole() {
    let mut doc = doc3x3();
    merge_cells(&mut doc, &cpos(1, 0, 0, 0), &cpos(1, 1, 0, 0));
    set_cell_shading(&mut doc, &cpos(1, 0, 0, 0), &cpos(1, 0, 0, 0), Some(RED));
    let table = t(&doc);
    assert_eq!(table.rows[0].cells[0].shading, Some(RED));
    assert_eq!(table.rows[1].cells[0].shading, Some(RED));
    assert_eq!(table.rows[2].cells[0].shading, None);
}

#[test]
fn the_content_sits_at_the_top_the_middle_or_the_bottom() {
    let mut doc = doc3x3();
    assert!(set_cell_align(
        &mut doc,
        &cpos(1, 1, 1, 0),
        &cpos(1, 1, 2, 0),
        CellAlign::Center
    ));
    let table = t(&doc);
    assert_eq!(table.rows[1].cells[0].align, CellAlign::Top);
    assert_eq!(table.rows[1].cells[1].align, CellAlign::Center);
    assert_eq!(table.rows[1].cells[2].align, CellAlign::Center);
    assert!(!set_cell_align(
        &mut doc,
        &cpos(1, 1, 1, 0),
        &cpos(1, 1, 1, 0),
        CellAlign::Center
    ));
    assert!(set_cell_align(
        &mut doc,
        &cpos(1, 1, 1, 0),
        &cpos(1, 1, 1, 0),
        CellAlign::Bottom
    ));
    assert_eq!(t(&doc).rows[1].cells[1].align, CellAlign::Bottom);
}

#[test]
fn all_borders_are_set_on_every_side_of_the_block_and_its_neighbours_agree() {
    let mut doc = doc3x3();
    // The middle cell only.
    assert!(set_cell_borders(
        &mut doc,
        &cpos(1, 1, 1, 0),
        &cpos(1, 1, 1, 0),
        BorderScope::Cells,
        BorderPreset::All,
        &thick()
    ));
    let table = t(&doc);
    assert_eq!(sides(table, 1, 1), [true; 4]);
    let line = table.rows[1].cells[1].borders[0].unwrap();
    assert_eq!(line.width, 2.0);
    assert_eq!(line.color, Some(BLUE));
    // The neighbours' touching sides are the same lines.
    assert_eq!(sides(table, 1, 0), [false, false, true, false]);
    assert_eq!(sides(table, 1, 2), [true, false, false, false]);
    assert_eq!(sides(table, 0, 1), [false, false, false, true]);
    assert_eq!(sides(table, 2, 1), [false, true, false, false]);
    // The corners are not touched.
    assert_eq!(sides(table, 0, 0), [false; 4]);
}

#[test]
fn outside_sets_the_box_and_leaves_what_is_inside() {
    let mut doc = doc3x3();
    set_cell_borders(
        &mut doc,
        &cpos(1, 0, 0, 0),
        &cpos(1, 1, 1, 0),
        BorderScope::Cells,
        BorderPreset::Outside,
        &thick(),
    );
    let table = t(&doc);
    assert_eq!(sides(table, 0, 0), [true, true, false, false]);
    assert_eq!(sides(table, 0, 1), [false, true, true, false]);
    assert_eq!(sides(table, 1, 0), [true, false, false, true]);
    assert_eq!(sides(table, 1, 1), [false, false, true, true]);
    // Neighbours beside the box.
    assert_eq!(sides(table, 0, 2), [true, false, false, false]);
    assert_eq!(sides(table, 2, 0), [false, true, false, false]);
}

#[test]
fn inside_sets_the_lines_between_the_cells_only() {
    let mut doc = doc3x3();
    set_cell_borders(
        &mut doc,
        &cpos(1, 0, 0, 0),
        &cpos(1, 0, 0, 0),
        BorderScope::Table,
        BorderPreset::Inside,
        &BorderLook::default(),
    );
    let table = t(&doc);
    assert_eq!(sides(table, 0, 0), [false, false, true, true]);
    assert_eq!(sides(table, 1, 1), [true, true, true, true]);
    assert_eq!(sides(table, 2, 2), [true, true, false, false]);
}

#[test]
fn none_takes_the_lines_away_and_the_table_scope_is_every_cell() {
    let mut doc = doc3x3();
    let at = cpos(1, 1, 1, 0);
    assert!(set_cell_borders(
        &mut doc,
        &at,
        &at,
        BorderScope::Table,
        BorderPreset::All,
        &BorderLook::default()
    ));
    assert!(
        t(&doc)
            .rows
            .iter()
            .flat_map(|r| &r.cells)
            .all(|c| c.borders.iter().all(Option::is_some))
    );
    assert!(set_cell_borders(
        &mut doc,
        &at,
        &at,
        BorderScope::Cells,
        BorderPreset::None,
        &BorderLook::default()
    ));
    let table = t(&doc);
    assert_eq!(sides(table, 1, 1), [false; 4]);
    // The sides of the neighbours that touch it went too.
    assert_eq!(sides(table, 1, 0), [true, true, false, true]);
    assert_eq!(sides(table, 0, 1), [true, true, true, false]);
    assert!(set_cell_borders(
        &mut doc,
        &at,
        &at,
        BorderScope::Table,
        BorderPreset::None,
        &BorderLook::default()
    ));
    assert!(
        t(&doc)
            .rows
            .iter()
            .flat_map(|r| &r.cells)
            .all(|c| c.borders.iter().all(Option::is_none))
    );
    // Again: nothing to do.
    assert!(!set_cell_borders(
        &mut doc,
        &at,
        &at,
        BorderScope::Table,
        BorderPreset::None,
        &BorderLook::default()
    ));
}

#[test]
fn the_width_is_held_to_what_a_file_can_hold() {
    let mut doc = doc3x3();
    let at = cpos(1, 0, 0, 0);
    let wide = BorderLook {
        width: 100.0,
        color: None,
    };
    set_cell_borders(
        &mut doc,
        &at,
        &at,
        BorderScope::Cells,
        BorderPreset::All,
        &wide,
    );
    assert_eq!(
        t(&doc).rows[0].cells[0].borders[0].unwrap().width,
        MAX_BORDER
    );
    let thin = BorderLook {
        width: 0.0,
        color: None,
    };
    set_cell_borders(
        &mut doc,
        &at,
        &at,
        BorderScope::Cells,
        BorderPreset::All,
        &thin,
    );
    assert_eq!(
        t(&doc).rows[0].cells[0].borders[0].unwrap().width,
        MIN_BORDER
    );
}

#[test]
fn the_look_of_the_selected_cells_is_asked_for_the_menu() {
    let mut doc = doc3x3();
    let (a, b) = (cpos(1, 0, 0, 0), cpos(1, 0, 1, 0));
    let look = cell_look(&doc, &a, &b).unwrap();
    assert_eq!(look.shading, Some(None));
    assert_eq!(look.align, Some(CellAlign::Top));
    assert!(look.borders.none && !look.borders.all);
    set_cell_shading(&mut doc, &a, &a, Some(RED));
    // Mixed over two cells.
    assert_eq!(cell_look(&doc, &a, &b).unwrap().shading, None);
    assert_eq!(cell_look(&doc, &a, &a).unwrap().shading, Some(Some(RED)));
    set_cell_align(&mut doc, &a, &b, CellAlign::Bottom);
    assert_eq!(
        cell_look(&doc, &a, &b).unwrap().align,
        Some(CellAlign::Bottom)
    );
    set_cell_borders(
        &mut doc,
        &a,
        &b,
        BorderScope::Cells,
        BorderPreset::Outside,
        &thick(),
    );
    let state = cell_look(&doc, &a, &b).unwrap().borders;
    assert!(state.outside && !state.all && !state.none && !state.inside);
    set_cell_borders(
        &mut doc,
        &a,
        &b,
        BorderScope::Cells,
        BorderPreset::All,
        &thick(),
    );
    let state = cell_look(&doc, &a, &b).unwrap().borders;
    assert!(state.all && state.outside && state.inside);
    assert_eq!(
        border_state(&doc, &a, &a, BorderScope::Table),
        Some(BorderState {
            all: false,
            none: false,
            outside: false,
            inside: false
        })
    );
    let outside = Pos::new(Path::body(0), 0);
    assert!(cell_look(&doc, &outside, &outside).is_none());
    assert_valid(&doc);
}

/// The 3 by 3 table with every line set.
fn lined() -> Document {
    let mut doc = doc3x3();
    let at = cpos(1, 0, 0, 0);
    assert!(set_cell_borders(
        &mut doc,
        &at,
        &at,
        BorderScope::Table,
        BorderPreset::All,
        &BorderLook::default(),
    ));
    doc
}

#[test]
fn a_neighbour_merged_downwards_is_given_the_edge_in_its_first_cell_too() {
    use crate::edit::table::shape::merge_cells;
    // The cell beside (row 1, column 0) is r0c1 + r1c1 merged: the layout
    // draws its left edge from its first cell.
    let mut doc = lined();
    merge_cells(&mut doc, &cpos(1, 0, 1, 0), &cpos(1, 1, 1, 0));
    assert!(set_cell_borders(
        &mut doc,
        &cpos(1, 1, 0, 0),
        &cpos(1, 1, 0, 0),
        BorderScope::Cells,
        BorderPreset::None,
        &BorderLook::default(),
    ));
    let table = t(&doc);
    assert_eq!(table.rows[1].cells[0].borders, [None; 4]);
    assert_eq!(table.rows[1].cells[1].borders[0], None, "continuing cell");
    assert_eq!(table.rows[0].cells[1].borders[0], None, "first cell");
    // The cell above (row 0, column 0) is not the block's: its right line
    // stays.
    assert!(table.rows[0].cells[0].borders[2].is_some());
    // The cell above row 2 is a continuing cell: both its own bottom and the
    // first cell's say nil.
    let mut doc = lined();
    merge_cells(&mut doc, &cpos(1, 0, 1, 0), &cpos(1, 1, 1, 0));
    assert!(set_cell_borders(
        &mut doc,
        &cpos(1, 2, 1, 0),
        &cpos(1, 2, 1, 0),
        BorderScope::Cells,
        BorderPreset::None,
        &BorderLook::default(),
    ));
    let table = t(&doc);
    assert_eq!(table.rows[1].cells[1].borders[3], None);
    assert_eq!(table.rows[0].cells[1].borders[3], None);
    assert_eq!(table.rows[2].cells[1].borders[1], None);
}
