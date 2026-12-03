//! Borders of cells after the border commands: what is drawn matches what
//! the cells say, on shared edges too.

use std::sync::Arc;

use aster_writer::edit::{BorderLook, BorderPreset, BorderScope, set_cell_borders};
use aster_writer::*;

use crate::{Item, Layout, Layouter};

fn look() -> RunLook {
    RunLook {
        size: 10.0,
        ..RunLook::default()
    }
}

fn pb(text: &str) -> Block {
    Block::paragraph(Paragraph {
        runs: vec![Run::text(text, look())],
        base: look(),
        mark: look(),
        ..Paragraph::default()
    })
}

/// 300 by 200 points, 20-point margins.
fn small() -> Section {
    Section {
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
    }
}

fn line() -> Option<Border> {
    Some(Border {
        style: BorderStyle::Single,
        width: 0.5,
        color: None,
        space: 0.0,
    })
}

/// A table of `rows` by `columns` cells of 1000 twips (50 points), every
/// side of every cell a single line.
fn boxed(columns: usize, rows: usize) -> Document {
    let table = Table {
        columns: vec![1_000; columns],
        rows: (0..rows)
            .map(|r| Row {
                cells: (0..columns)
                    .map(|c| Cell {
                        blocks: vec![pb(&format!("{r}{c}"))],
                        borders: [line(); 4],
                        ..Cell::default()
                    })
                    .collect(),
                ..Row::default()
            })
            .collect(),
        ..Table::default()
    };
    Document {
        body: Story {
            blocks: vec![Block::table(table)],
            part: None,
        },
        last_section: Arc::new(small()),
        ..Document::default()
    }
}

fn at(row: usize, cell: usize) -> Pos {
    Pos::new(Path::body(0).cell_block(row, cell, 0), 0)
}

fn table(doc: &Document) -> &Table {
    doc.body.blocks[0].as_table().unwrap()
}

fn lay(doc: &Document) -> Layout {
    Layouter::new().layout(doc)
}

/// The lines drawn on the first page: vertical ones as (x, top, bottom),
/// horizontal ones as (y, left, right), in points.
type Segments = Vec<(f32, f32, f32)>;

fn rules(layout: &Layout) -> (Segments, Segments) {
    let (mut vertical, mut horizontal) = (Vec::new(), Vec::new());
    for item in &layout.pages[0].items {
        if let Item::Rule { from, to, .. } = item {
            if (from.0 - to.0).abs() < 0.01 {
                vertical.push((from.0, from.1.min(to.1), from.1.max(to.1)));
            } else if (from.1 - to.1).abs() < 0.01 {
                horizontal.push((from.1, from.0.min(to.0), from.0.max(to.0)));
            }
        }
    }
    (vertical, horizontal)
}

/// Whether a line covers the point `(x, y)` of the page.
fn drawn_at(layout: &Layout, x: f32, y: f32) -> bool {
    let (vertical, horizontal) = rules(layout);
    vertical
        .iter()
        .any(|(vx, t, b)| (vx - x).abs() < 0.5 && *t - 0.5 <= y && y <= *b + 0.5)
        || horizontal
            .iter()
            .any(|(hy, l, r)| (hy - y).abs() < 0.5 && *l - 0.5 <= x && x <= *r + 0.5)
}

/// The middle of the four edges of cell (row, cell) of a table of equal
/// 50-point columns, from the grid of the layout: left, top, right, bottom.
fn edge_points(layout: &Layout, row: usize, cell: usize) -> [(f32, f32); 4] {
    let g = layout.table_grids(0).next().expect("a table");
    let x0 = g.columns[cell];
    let x1 = g.columns[cell + 1];
    let y0 = g.rows[row].top;
    let y1 = g.rows[row].bottom;
    [
        (x0, (y0 + y1) / 2.0),
        ((x0 + x1) / 2.0, y0),
        (x1, (y0 + y1) / 2.0),
        ((x0 + x1) / 2.0, y1),
    ]
}

fn none(doc: &mut Document, from: Pos, to: Pos, preset: BorderPreset) -> bool {
    set_cell_borders(
        doc,
        &from,
        &to,
        BorderScope::Cells,
        preset,
        &BorderLook::default(),
    )
}

#[test]
fn no_borders_on_the_first_cell_leaves_none_of_its_edges_drawn() {
    let mut doc = boxed(3, 2);
    let before = lay(&doc);
    for p in edge_points(&before, 0, 0) {
        assert!(drawn_at(&before, p.0, p.1), "{p:?} is drawn to begin with");
    }
    assert!(none(&mut doc, at(0, 0), at(0, 0), BorderPreset::None));
    let layout = lay(&doc);
    for (side, p) in edge_points(&layout, 0, 0).into_iter().enumerate() {
        assert!(!drawn_at(&layout, p.0, p.1), "side {side} at {p:?}");
    }
    // What is not the cell's stays: the right edge of the next cell, the
    // bottom of the cell below.
    let next = edge_points(&layout, 0, 1);
    assert!(drawn_at(&layout, next[1].0, next[1].1));
    assert!(drawn_at(&layout, next[2].0, next[2].1));
    let below = edge_points(&layout, 1, 0);
    assert!(drawn_at(&layout, below[0].0, below[0].1));
    assert!(drawn_at(&layout, below[3].0, below[3].1));
}

#[test]
fn no_borders_on_a_middle_cell_draws_none_of_its_four_edges() {
    let mut doc = boxed(3, 3);
    assert!(none(&mut doc, at(1, 1), at(1, 1), BorderPreset::None));
    let layout = lay(&doc);
    for (side, p) in edge_points(&layout, 1, 1).into_iter().enumerate() {
        assert!(!drawn_at(&layout, p.0, p.1), "side {side} at {p:?}");
    }
    // Both sides of every shared edge say so in the model.
    let t = table(&doc);
    assert_eq!(t.rows[1].cells[0].borders[2], None);
    assert_eq!(t.rows[1].cells[2].borders[0], None);
    assert_eq!(t.rows[0].cells[1].borders[3], None);
    assert_eq!(t.rows[2].cells[1].borders[1], None);
}

#[test]
fn every_preset_leaves_both_sides_of_each_shared_edge_the_same() {
    for preset in [
        BorderPreset::All,
        BorderPreset::None,
        BorderPreset::Outside,
        BorderPreset::Inside,
    ] {
        for (from, to) in [((1, 1), (1, 1)), ((0, 0), (1, 1)), ((1, 0), (2, 2))] {
            let mut doc = boxed(3, 3);
            // Start from a mixed table so that `All` has something to do.
            {
                let t = Arc::make_mut(match &mut doc.body.blocks[0] {
                    Block::Table(t) => t,
                    _ => unreachable!(),
                });
                for row in &mut t.rows {
                    for cell in &mut row.cells {
                        cell.borders = [None; 4];
                    }
                }
                for row in &mut t.rows {
                    for cell in &mut row.cells {
                        cell.borders = [line(); 4];
                    }
                }
                t.rows[0].cells[0].borders = [None; 4];
                t.rows[0].cells[1].borders[0] = None;
                t.rows[1].cells[0].borders[1] = None;
            }
            set_cell_borders(
                &mut doc,
                &at(from.0, from.1),
                &at(to.0, to.1),
                BorderScope::Cells,
                preset,
                &BorderLook::default(),
            );
            let t = table(&doc);
            let side = |r: usize, c: usize, s: usize| t.rows[r].cells[c].borders[s];
            // Edges inside the block and the ones around it agree from both
            // sides, whatever the preset.
            for r in from.0.min(to.0)..=from.0.max(to.0) {
                for c in from.1.min(to.1)..=from.1.max(to.1) {
                    if c + 1 < 3 && (c < from.1.max(to.1) || preset != BorderPreset::Inside) {
                        assert_eq!(side(r, c, 2), side(r, c + 1, 0), "{preset:?} {r}{c} right");
                    }
                    if r + 1 < 3 && (r < from.0.max(to.0) || preset != BorderPreset::Inside) {
                        assert_eq!(side(r, c, 3), side(r + 1, c, 1), "{preset:?} {r}{c} bottom");
                    }
                    if c > 0 && (c > from.1.min(to.1) || preset != BorderPreset::Inside) {
                        assert_eq!(side(r, c, 0), side(r, c - 1, 2), "{preset:?} {r}{c} left");
                    }
                    if r > 0 && (r > from.0.min(to.0) || preset != BorderPreset::Inside) {
                        assert_eq!(side(r, c, 1), side(r - 1, c, 3), "{preset:?} {r}{c} top");
                    }
                }
            }
        }
    }
}

/// Join cell (row, column) with the one below it in a vertical merge.
fn merge_down(doc: &mut Document, row: usize, column: usize) {
    let Block::Table(t) = &mut doc.body.blocks[0] else {
        unreachable!()
    };
    let t = Arc::make_mut(t);
    t.rows[row].cells[column].merge = VMerge::Start;
    t.rows[row + 1].cells[column].merge = VMerge::Continue;
}

#[test]
fn no_borders_on_a_cell_merged_downwards_leaves_none_of_its_edges_drawn() {
    let mut doc = boxed(3, 3);
    merge_down(&mut doc, 0, 0);
    assert!(none(&mut doc, at(0, 0), at(0, 0), BorderPreset::None));
    let layout = lay(&doc);
    // The cell is two grid rows high: its left and right edges and its top
    // and bottom.
    for row in [0, 1] {
        let p = edge_points(&layout, row, 0);
        assert!(!drawn_at(&layout, p[0].0, p[0].1), "left of row {row}");
        assert!(!drawn_at(&layout, p[2].0, p[2].1), "right of row {row}");
    }
    let top = edge_points(&layout, 0, 0)[1];
    let bottom = edge_points(&layout, 1, 0)[3];
    assert!(!drawn_at(&layout, top.0, top.1), "top");
    assert!(!drawn_at(&layout, bottom.0, bottom.1), "bottom");
    // The cell below it and the cell beside it keep their other lines.
    let below = edge_points(&layout, 2, 0);
    assert!(drawn_at(&layout, below[3].0, below[3].1));
    let beside = edge_points(&layout, 0, 1);
    assert!(drawn_at(&layout, beside[1].0, beside[1].1));
}

#[test]
fn a_neighbour_merged_downwards_shares_the_edge_it_is_given() {
    // Beside: the cell to the right of (1, 0) is merged over rows 0 and 1.
    let mut doc = boxed(3, 3);
    merge_down(&mut doc, 0, 1);
    assert!(none(&mut doc, at(1, 0), at(1, 0), BorderPreset::None));
    let layout = lay(&doc);
    let right = edge_points(&layout, 1, 0)[2];
    assert!(!drawn_at(&layout, right.0, right.1), "right of (1, 0)");
    // Above: the cell above (2, 1) is the last row of a merge over rows 0 and 1.
    let mut doc = boxed(3, 3);
    merge_down(&mut doc, 0, 1);
    assert!(none(&mut doc, at(2, 1), at(2, 1), BorderPreset::None));
    let layout = lay(&doc);
    let top = edge_points(&layout, 2, 1)[1];
    assert!(!drawn_at(&layout, top.0, top.1), "top of (2, 1)");
    // And what the block does not own stays: the edge of (1, 0) and the
    // merged cell above row 1's left piece.
    let left = edge_points(&layout, 2, 1)[0];
    assert!(!drawn_at(&layout, left.0, left.1), "left of (2, 1)");
}
