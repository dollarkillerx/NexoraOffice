//! A table inside a group, edited with the pointer: the group moved and
//! scaled, then a click into a cell, typing and dragging a column line.

use aster_slides::Object;

use super::tests_seams::{shapes, with_group};
use super::*;
use crate::slide_view::SlideView;

/// The slide of `with_group` with its group taken apart and a table (2 x 3)
/// and box `d` made into a new group, moved and scaled.
fn table_group() -> (SlideView, usize, u32) {
    let (mut view, a, id) = with_group();
    assert!(view.ungroup());
    let _ = id;
    assert!(view.insert_table(2, 3));
    view.render();
    let table = view.selection().shape().unwrap();
    view.select_shapes(&[table, a + 3]);
    assert!(view.group());
    let group = view.selected_groups()[0];
    // Scaled by 1.5 about its top-left corner with the bottom right handle,
    // and moved a little with the arrow keys' nudge.
    let frame = view.presentation().slides[view.current()]
        .group_at(group)
        .unwrap()
        .pose
        .frame;
    let (page, per) = view.page();
    let (hx, hy) = (
        page.x0 + (frame.x + frame.width) as f64 * per,
        page.y0 + (frame.y + frame.height) as f64 * per,
    );
    view.press(hx, hy, false, 1);
    view.drag(
        hx + frame.width as f64 * per / 2.0,
        hy + frame.height as f64 * per / 2.0,
        false,
    );
    view.release();
    assert!(view.nudge(300_000, 200_000));
    view.forget(None);
    view.render();
    let _ = view.escape();
    (view, table, group)
}

fn press_release(view: &mut SlideView, x: f64, y: f64, clicks: u32) {
    view.press(x, y, false, clicks);
    view.release();
}

fn cell_centre(view: &mut SlideView, shape: usize, at: (usize, usize)) -> (f64, f64) {
    let rect = view.cell_rect(shape, at).unwrap();
    let frame = shapes(view)[shape].frame;
    let (page, per) = view.page();
    (
        page.x0 + frame.x as f64 * per + (rect.x0 + rect.x1) / 2.0,
        page.y0 + frame.y as f64 * per + (rect.y0 + rect.y1) / 2.0,
    )
}

#[test]
fn a_table_in_a_moved_and_scaled_group_takes_clicks_typing_and_column_drags() {
    let (mut view, table, group) = table_group();
    // The table was scaled with its group.
    let frame = shapes(&view)[table].frame;
    let grid_width: i64 = shapes(&view)[table]
        .table
        .as_ref()
        .unwrap()
        .columns
        .iter()
        .sum();
    assert!(
        (grid_width - frame.width).abs() <= 3,
        "{grid_width} {frame:?}"
    );

    // First click: the group. Second: the table. Third: a cell.
    let (x, y) = cell_centre(&mut view, table, (1, 1));
    press_release(&mut view, x, y, 1);
    assert_eq!(view.selected_groups(), vec![group]);
    press_release(&mut view, x, y, 1);
    assert_eq!(view.selection(), &Selection::Shape(table));
    press_release(&mut view, x, y, 1);
    assert!(
        matches!(
            view.selection(),
            Selection::Text {
                shape,
                cell: Some((1, 1)),
                ..
            } if *shape == table
        ),
        "{:?}",
        view.selection()
    );
    assert!(view.type_text("hi"));
    let cell_text = shapes(&view)[table]
        .table
        .as_ref()
        .unwrap()
        .cell((1, 1))
        .and_then(|c| c.text.as_ref())
        .map(|b| b.plain_text());
    assert_eq!(cell_text.as_deref(), Some("hi"));
    assert_eq!(shapes(&view)[table].group, Some(group));

    // Drag the line between the first two columns: the first grows by the
    // distance, in the table's own units (it is scaled by its group).
    let rect = view.cell_rect(table, (0, 0)).unwrap();
    let frame = shapes(&view)[table].frame;
    let (page, per) = view.page();
    let line_x = page.x0 + frame.x as f64 * per + rect.x1;
    let line_y = page.y0 + frame.y as f64 * per + (rect.y0 + rect.y1) / 2.0;
    let before = shapes(&view)[table].table.as_ref().unwrap().columns.clone();
    let depth = view.depth();
    view.press(line_x, line_y, false, 1);
    view.drag(line_x + 40.0, line_y, false);
    view.release();
    let after = shapes(&view)[table].table.as_ref().unwrap().columns.clone();
    assert_eq!(view.depth(), depth + 1);
    assert!(after[0] > before[0], "{before:?} {after:?}");
    assert!(after[1] < before[1]);
    assert_eq!(after.iter().sum::<i64>(), before.iter().sum::<i64>());
    assert_eq!(shapes(&view)[table].group, Some(group));
    assert!(view.undo());
    assert_eq!(shapes(&view)[table].table.as_ref().unwrap().columns, before);
    let _ = Object::Group(group);
}

#[test]
fn table_commands_act_on_the_one_table_of_a_selected_group() {
    use aster_slides::{Edges, Outline, TableOption};
    let (mut view, table, group) = table_group();
    view.select_objects(&[Object::Group(group)]);
    assert!(view.can_set_cell_borders());
    assert!(view.set_cell_borders(Edges::EVERY, Some(Outline::new([255, 0, 0, 255], 25_400))));
    let now = view.table_option(TableOption::BandedRows).unwrap();
    assert!(view.set_table_option(TableOption::BandedRows, !now));
    assert_eq!(view.table_option(TableOption::BandedRows), Some(!now));
    assert!(view.can_set_cell_margins());
    // Two tables in the selection: the commands on one table are refused.
    assert!(view.insert_table(1, 1));
    let second = view.selection().shape().unwrap();
    assert_ne!(second, table);
    view.select_objects(&[Object::Group(group), Object::Shape(second)]);
    assert!(!view.can_set_cell_borders());
}
