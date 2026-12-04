//! Tests of groups in the view: making and taking apart, selecting by
//! click and Escape, moving, resizing and turning a group and several
//! shapes by their boxes, order, copies, and the handles and cursors of
//! turned and flipped shapes.

use std::sync::Arc;

use aster_slides::edit::TextPos;
use aster_slides::{Fill, Frame, Geometry, Object, Order, Role, Shape, TextBody};

use super::*;
use crate::slide_view::SlideView;

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn view() -> SlideView {
    let bytes = aster_ooxml::pptx_save::blank::presentation(&NAMES);
    let presentation = aster_ooxml::pptx::read(bytes).unwrap();
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(1600, 1000, 1.0);
    view.render();
    view
}

fn at(view: &SlideView, x: i64, y: i64) -> (f64, f64) {
    let (page, per) = view.page();
    (page.x0 + x as f64 * per, page.y0 + y as f64 * per)
}

fn boxed(x: i64, y: i64, w: i64, h: i64) -> Shape {
    let mut shape = Shape::new(Frame::new(x, y, w, h), Geometry::Rect, Role::Shape);
    shape.fill = Some(Fill::Solid([200, 0, 0, 255]));
    shape
}

/// A blank slide with four boxes a, b, c, d at `first`, `first + 1`, ...
fn with_boxes() -> (SlideView, usize) {
    let mut view = view();
    assert!(view.add_slide(4));
    let first = view.presentation().slides[view.current()].shapes.len();
    let index = view.current();
    let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
    slide
        .shapes
        .push(boxed(1_000_000, 1_000_000, 1_000_000, 500_000));
    slide
        .shapes
        .push(boxed(3_000_000, 2_000_000, 1_500_000, 800_000));
    slide
        .shapes
        .push(boxed(7_000_000, 4_000_000, 500_000, 500_000));
    slide
        .shapes
        .push(boxed(5_000_000, 1_000_000, 1_000_000, 1_000_000));
    view.forget(None);
    view.render();
    (view, first)
}

/// The same, with a and b made into a group, nothing selected.
fn grouped() -> (SlideView, usize, u32) {
    let (mut view, first) = with_boxes();
    view.select_shapes(&[first, first + 1]);
    assert!(view.group());
    let id = view.presentation().slides[view.current()].groups[0].id;
    assert!(view.escape());
    assert_eq!(view.selection(), &Selection::None);
    (view, first, id)
}

fn slide(view: &SlideView) -> &aster_slides::Slide {
    &view.presentation().slides[view.current()]
}

fn click(view: &mut SlideView, x: i64, y: i64) {
    let (px, py) = at(view, x, y);
    view.press(px, py, false, 1);
    view.release();
}

fn centre_of(view: &SlideView, shape: usize) -> (i64, i64) {
    let f = slide(view).shapes[shape].frame;
    (f.x + f.width / 2, f.y + f.height / 2)
}

fn click_shape(view: &mut SlideView, shape: usize) {
    let (x, y) = centre_of(view, shape);
    click(view, x, y);
}

#[test]
fn shapes_are_made_into_a_group_and_taken_apart_with_undo() {
    let (mut view, first) = with_boxes();
    assert!(!view.can_group() && !view.group());
    view.select_shapes(&[first, first + 1]);
    assert!(view.can_group() && !view.can_ungroup());
    assert!(view.group());
    let id = slide(&view).groups[0].id;
    assert_eq!(
        view.selection(),
        &Selection::Objects {
            shapes: vec![first, first + 1],
            groups: vec![id]
        }
    );
    assert!(view.can_ungroup() && !view.can_group());
    assert_eq!(
        slide(&view).groups[0].pose.frame,
        Frame::new(1_000_000, 1_000_000, 3_500_000, 1_800_000)
    );
    assert_eq!(view.selected_groups(), vec![id]);
    assert_eq!(view.selected_objects(), vec![Object::Group(id)]);
    // Undo and redo.
    assert!(view.undo());
    assert!(slide(&view).groups.is_empty());
    assert_eq!(view.selection(), &Selection::Shapes(vec![first, first + 1]));
    assert!(view.redo());
    assert_eq!(slide(&view).groups.len(), 1);
    // Taking it apart: the members stay selected.
    assert!(view.ungroup());
    assert!(slide(&view).groups.is_empty());
    assert_eq!(view.selection(), &Selection::Shapes(vec![first, first + 1]));
    assert!(slide(&view).shapes[first].group.is_none());
    assert!(!view.ungroup());
    assert!(view.undo());
    assert_eq!(slide(&view).groups.len(), 1);
}

#[test]
fn groups_nest_and_a_group_and_a_shape_make_a_group() {
    let (mut view, first, inner) = grouped();
    view.select_objects(&[Object::Group(inner), Object::Shape(first + 2)]);
    assert!(view.can_group());
    assert!(view.group());
    let outer = slide(&view)
        .groups
        .iter()
        .find(|g| g.id != inner)
        .unwrap()
        .id;
    assert_eq!(slide(&view).group_at(inner).unwrap().parent, Some(outer));
    assert_eq!(slide(&view).members(outer).len(), 3);
    // The shapes of a group are together in the drawing order.
    assert_eq!(slide(&view).shapes[first + 2].group, Some(outer));
    // One level at a time.
    assert!(view.ungroup());
    assert_eq!(slide(&view).groups.len(), 1);
    assert_eq!(
        view.selection(),
        &Selection::Objects {
            shapes: vec![first, first + 1, first + 2],
            groups: vec![inner]
        }
    );
}

#[test]
fn placeholders_and_shapes_in_different_places_are_not_grouped() {
    let mut view = view();
    // Title Only: a title placeholder of its own.
    assert!(view.add_slide(3));
    assert!(view.insert_shape(NewShape::Rect));
    let title = slide(&view)
        .shapes
        .iter()
        .position(|s| s.role == Role::Title && !s.inherited)
        .expect("a title");
    let rect = slide(&view).shapes.len() - 1;
    view.select_shapes(&[title, rect]);
    assert!(!view.can_group() && !view.group());

    // A shape and a shape in a group are in different places.
    let (mut view, first, _) = grouped();
    view.select_shapes(&[first, first + 2]);
    assert!(!view.can_group());
}

#[test]
fn a_click_goes_into_a_group_one_level_at_a_time_and_escape_comes_back() {
    let (mut view, first, inner) = grouped();
    view.select_objects(&[Object::Group(inner), Object::Shape(first + 2)]);
    assert!(view.group());
    let outer = slide(&view)
        .groups
        .iter()
        .find(|g| g.id != inner)
        .unwrap()
        .id;
    assert!(view.escape());
    assert_eq!(view.selection(), &Selection::None);

    click_shape(&mut view, first);
    assert_eq!(view.selected_groups(), vec![outer]);
    click_shape(&mut view, first);
    assert_eq!(view.selected_groups(), vec![inner]);
    click_shape(&mut view, first);
    assert_eq!(view.selection(), &Selection::Shape(first));
    // Escape the other way: shape, inner group, outer group, nothing.
    assert!(view.escape());
    assert_eq!(view.selected_groups(), vec![inner]);
    assert!(view.escape());
    assert_eq!(view.selected_groups(), vec![outer]);
    assert!(view.escape());
    assert_eq!(view.selection(), &Selection::None);
    // A click on a shape of another group, with a group selected, selects
    // that one's outermost group.
    click_shape(&mut view, first + 2);
    assert_eq!(view.selected_groups(), vec![outer]);
}

#[test]
fn a_double_click_in_a_selected_group_puts_the_caret_in_the_shape_text() {
    let (mut view, first, _) = grouped();
    let (x, y) = centre_of(&view, first);
    click(&mut view, x, y);
    assert!(!view.selected_groups().is_empty());
    let (px, py) = at(&view, x, y);
    view.press(px, py, false, 2);
    view.release();
    assert!(view.is_editing_text());
    assert_eq!(view.selection().shape(), Some(first));
    assert!(view.escape());
    // Escape went out of the text, the shape is selected in its group.
    assert_eq!(view.selection(), &Selection::Shape(first));
}

#[test]
fn dragging_a_group_moves_everything_in_it_and_undoes_in_one_step() {
    let (mut view, first, id) = grouped();
    let before: Vec<Frame> = slide(&view).shapes.iter().map(|s| s.frame).collect();
    let depth = view.depth();
    let (x, y) = centre_of(&view, first);
    let (px, py) = at(&view, x, y);
    view.press(px, py, false, 1);
    assert_eq!(view.selected_groups(), vec![id]);
    let (_, per) = view.page();
    // Half an inch to the right, a quarter down.
    let (dx, dy) = (457_200.0, 228_600.0);
    // Alt keeps the smart guides out of the exact distance.
    assert!(view.drag_with(px + dx * per, py + dy * per, false, true));
    assert!(view.release());
    assert_eq!(view.depth(), depth + 1);
    let after = slide(&view);
    for (i, frame) in before.iter().enumerate() {
        let moved = after.shapes[i].frame;
        if after.shapes[i].group.is_some() {
            assert!((moved.x - frame.x - 457_200).abs() <= 1, "{moved:?}");
            assert!((moved.y - frame.y - 228_600).abs() <= 1);
        } else {
            assert_eq!(moved, *frame);
        }
    }
    let group = after.group_at(id).unwrap();
    assert!((group.pose.frame.x - 1_000_000 - 457_200).abs() <= 1);
    assert!(view.undo());
    let frames: Vec<Frame> = slide(&view).shapes.iter().map(|s| s.frame).collect();
    assert_eq!(frames, before);
    assert_eq!(
        slide(&view).group_at(id).unwrap().pose.frame,
        Frame::new(1_000_000, 1_000_000, 3_500_000, 1_800_000)
    );
}

#[test]
fn a_group_scales_by_its_handles_and_text_keeps_its_size() {
    let (mut view, first, id) = grouped();
    let index = view.current();
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
        let mut body = TextBody::default();
        body.ensure_paragraph();
        body.insert(TextPos::default(), "kept");
        slide.shapes[first].text = Some(body);
    }
    let text = slide(&view).shapes[first].text.clone();
    view.select_objects(&[Object::Group(id)]);
    // The bottom right handle of the box (1M, 1M)..(4.5M, 2.8M).
    let (hx, hy) = at(&view, 4_500_000, 2_800_000);
    let depth = view.depth();
    assert_eq!(view.cursor_at(hx, hy), Cursor::ResizeDown);
    view.press(hx, hy, false, 1);
    let (_, per) = view.page();
    assert!(view.drag(hx + 1_750_000.0 * per, hy + 900_000.0 * per, false));
    assert!(view.release());
    assert_eq!(view.depth(), depth + 1);
    let s = slide(&view);
    // Twice as wide (7M), one and a half times as high (2.7M).
    assert_eq!(
        s.group_at(id).unwrap().pose.frame,
        Frame::new(1_000_000, 1_000_000, 5_250_000, 2_700_000)
    );
    let (a, b) = (&s.shapes[first], &s.shapes[first + 1]);
    assert_eq!(a.frame.x, 1_000_000);
    assert_eq!(a.frame.width, 1_500_000);
    assert_eq!(a.frame.height, 750_000);
    assert_eq!(b.frame.x, 1_000_000 + 2_000_000 * 3 / 2);
    assert_eq!(a.text, text);
    assert!(view.undo());
    assert_eq!(
        slide(&view).shapes[first].frame,
        Frame::new(1_000_000, 1_000_000, 1_000_000, 500_000)
    );
}

#[test]
fn shift_keeps_the_proportions_of_a_resized_group() {
    let (mut view, _, id) = grouped();
    view.select_objects(&[Object::Group(id)]);
    let (hx, hy) = at(&view, 4_500_000, 2_800_000);
    view.press(hx, hy, true, 1);
    // A press on a handle is not a selection press, even with Shift.
    assert_eq!(view.selected_groups(), vec![id]);
    let (_, per) = view.page();
    assert!(view.drag(hx + 700_000.0 * per, hy, true));
    assert!(view.release());
    let frame = slide(&view).group_at(id).unwrap().pose.frame;
    let ratio = frame.width as f64 / frame.height as f64;
    assert!(
        (ratio - 3_500_000.0 / 1_800_000.0).abs() < 0.01,
        "{frame:?}"
    );
}

#[test]
fn a_group_turns_by_its_rotation_handle_and_by_commands() {
    let (mut view, first, id) = grouped();
    view.select_objects(&[Object::Group(id)]);
    assert!(view.can_rotate());
    // The handle is above the top edge's middle.
    let s = view.s();
    let (cx, top) = at(&view, 2_750_000, 1_000_000);
    let (hx, hy) = (cx, top - 24.0 * s);
    assert_eq!(view.cursor_at(hx, hy), Cursor::Rotate);
    let depth = view.depth();
    view.press(hx, hy, false, 1);
    let (_, centre_y) = at(&view, 2_750_000, 1_900_000);
    // To the right of the centre: a quarter turn clockwise.
    assert!(view.drag(cx + 200.0, centre_y, false));
    assert!(view.release());
    assert_eq!(view.depth(), depth + 1);
    assert_eq!(view.rotation(), Some(90.0));
    assert!((slide(&view).shapes[first].rotation - 90.0).abs() < 0.001);
    assert!((slide(&view).shapes[first + 1].rotation - 90.0).abs() < 0.001);
    // Commands turn it too.
    assert!(view.rotate_by(-90.0));
    assert_eq!(view.rotation(), Some(0.0));
    assert!(view.flip(true));
    assert_eq!(view.flips(), Some((true, false)));
    assert!(slide(&view).shapes[first].flip_h);
    assert!(view.undo());
    assert_eq!(view.flips(), Some((false, false)));
}

#[test]
fn several_shapes_scale_together_about_the_opposite_handle() {
    let (mut view, first) = with_boxes();
    view.select_shapes(&[first, first + 1, first + 2]);
    let before: Vec<Frame> = slide(&view).shapes.iter().map(|s| s.frame).collect();
    // Their box is (1M, 1M)..(7.5M, 4.5M).
    let (hx, hy) = at(&view, 7_500_000, 4_500_000);
    assert_eq!(view.cursor_at(hx, hy), Cursor::ResizeDown);
    let depth = view.depth();
    view.press(hx, hy, false, 1);
    assert_eq!(view.selection().shapes().len(), 3);
    let (_, per) = view.page();
    assert!(view.drag(hx + 6_500_000.0 * per, hy + 1_750_000.0 * per, false));
    assert!(view.release());
    assert_eq!(view.depth(), depth + 1);
    let s = slide(&view);
    // Twice as wide, one and a half times as high, from the top left.
    for i in first..first + 3 {
        let (b, f) = (before[i], s.shapes[i].frame);
        assert!(
            (f.x - (1_000_000 + (b.x - 1_000_000) * 2)).abs() <= 1,
            "{i}"
        );
        assert!((f.y - (1_000_000 + (b.y - 1_000_000) * 3 / 2)).abs() <= 1);
        assert!((f.width - b.width * 2).abs() <= 1);
        assert!((f.height - b.height * 3 / 2).abs() <= 1);
    }
    // The selection is the same.
    assert_eq!(view.selection().shapes().len(), 3);
    assert!(view.undo());
    let frames: Vec<Frame> = slide(&view).shapes.iter().map(|s| s.frame).collect();
    assert_eq!(frames, before);
}

#[test]
fn several_shapes_keep_their_proportions_with_shift_and_turn_and_flip_each() {
    let (mut view, first) = with_boxes();
    view.select_shapes(&[first, first + 1]);
    // The box is (1M, 1M)..(4.5M, 2.8M): the bottom handle only.
    let (hx, hy) = at(&view, 4_500_000, 2_800_000);
    view.press(hx, hy, true, 1);
    let (_, per) = view.page();
    assert!(view.drag(hx + 3_500_000.0 * per, hy, true));
    assert!(view.release());
    let (a, b) = (
        slide(&view).shapes[first].frame,
        slide(&view).shapes[first + 1].frame,
    );
    // Twice as wide and twice as high.
    assert_eq!(a.width, 2_000_000);
    assert_eq!(a.height, 1_000_000);
    assert_eq!(b.x, 1_000_000 + 4_000_000);
    assert_eq!(b.y, 1_000_000 + 2_000_000);
    // Rotation and flips act on each shape, in one step.
    let depth = view.depth();
    assert!(view.rotate_by(90.0));
    assert_eq!(view.depth(), depth + 1);
    assert_eq!(slide(&view).shapes[first].rotation, 90.0);
    assert_eq!(slide(&view).shapes[first + 1].rotation, 90.0);
    assert_eq!(slide(&view).shapes[first].frame, a);
    assert!(view.flip(false));
    assert!(slide(&view).shapes[first].flip_v && slide(&view).shapes[first + 1].flip_v);
    assert!(view.undo());
    assert!(!slide(&view).shapes[first].flip_v);
}

#[test]
fn a_box_of_turned_shapes_scales_their_places() {
    let (mut view, first) = with_boxes();
    let index = view.current();
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
        slide.shapes[first].rotation = 90.0;
    }
    view.forget(None);
    view.render();
    view.select_shapes(&[first, first + 1]);
    let before = slide(&view).shapes[first].frame;
    let bounds = slide(&view)
        .bounds_of(&[Object::Shape(first), Object::Shape(first + 1)])
        .unwrap();
    let (hx, hy) = at(&view, bounds.2 as i64, bounds.3 as i64);
    view.press(hx, hy, false, 1);
    let (_, per) = view.page();
    assert!(view.drag(hx + 500_000.0 * per, hy + 300_000.0 * per, false));
    assert!(view.release());
    let after = slide(&view).shapes[first].clone();
    // Still turned; a quarter turn takes the other axis' scale for its size.
    assert_eq!(after.rotation, 90.0);
    assert_ne!(after.frame, before);
    assert!(after.frame.width > 0 && after.frame.height > 0);
}

#[test]
fn order_moves_a_group_among_the_slide_and_a_shape_among_its_group() {
    let (mut view, first, id) = grouped();
    // Shapes: a b (group) c d.
    view.select_objects(&[Object::Group(id)]);
    assert!(view.can_order());
    assert!(view.order(Order::Front));
    let s = slide(&view);
    assert_eq!(s.shapes[first + 2].group, Some(id));
    assert_eq!(s.shapes[first + 3].group, Some(id));
    assert_eq!(s.shapes[first].frame.x, 7_000_000);
    // The selection followed.
    assert_eq!(view.selected_groups(), vec![id]);
    assert!(view.order(Order::Backward));
    assert_eq!(slide(&view).shapes[first + 1].group, Some(id));
    assert!(view.order(Order::Back));
    assert_eq!(slide(&view).shapes[first].group, Some(id));
    assert!(!view.order(Order::Back));
    // `order_shape` is the same for a group.
    assert!(view.order_shape(true));
    assert_eq!(slide(&view).shapes[first + 3].group, Some(id));
    // A shape in a group is ordered among its group's shapes.
    view.select_shape(first + 2);
    assert!(view.order(Order::Front));
    let s = slide(&view);
    assert!(s.shapes[first + 3].frame.x == 1_000_000 || s.shapes[first + 3].frame.x == 3_000_000);
    assert_eq!(s.shapes[first + 2].group, Some(id));
    assert!(view.undo());
}

#[test]
fn a_group_is_nudged_duplicated_deleted_and_aligned_as_one() {
    let (mut view, first, id) = grouped();
    view.select_objects(&[Object::Group(id)]);
    assert!(view.nudge(12_700, -12_700));
    assert_eq!(slide(&view).shapes[first].frame.x, 1_012_700);
    assert_eq!(slide(&view).group_at(id).unwrap().pose.frame.x, 1_012_700);
    // Align to the slide's left: the group box goes there, as one.
    assert!(view.can_align());
    assert!(view.align(AlignEdge::Left));
    assert_eq!(slide(&view).group_at(id).unwrap().pose.frame.x, 0);
    assert_eq!(slide(&view).shapes[first].frame.x, 0);
    assert_eq!(slide(&view).shapes[first + 1].frame.x, 2_000_000);
    // Duplicate: a new group of two copies, selected.
    assert!(view.duplicate_shape());
    let s = slide(&view);
    assert_eq!(s.groups.len(), 2);
    assert_eq!(s.shapes.len(), first + 6);
    let copy = view.selected_groups()[0];
    assert_ne!(copy, id);
    assert_eq!(s.members(copy), vec![first + 4, first + 5]);
    // Delete it: the group is gone with its shapes.
    assert!(view.delete_shape());
    assert_eq!(slide(&view).groups.len(), 1);
    assert_eq!(slide(&view).shapes.len(), first + 4);
    // Delete the original.
    view.select_objects(&[Object::Group(id)]);
    assert!(view.delete(true));
    assert!(slide(&view).groups.is_empty());
    assert_eq!(slide(&view).shapes.len(), first + 2);
    assert!(view.undo());
    assert_eq!(slide(&view).groups.len(), 1);
}

#[test]
fn tab_goes_by_whole_groups() {
    let (mut view, first, id) = grouped();
    view.select_objects(&[Object::Group(id)]);
    assert!(view.cycle_selection(false));
    assert_eq!(view.selection(), &Selection::Shape(first + 2));
    assert!(view.cycle_selection(false));
    assert_eq!(view.selection(), &Selection::Shape(first + 3));
    // Round to the group.
    assert!(view.cycle_selection(false));
    assert_eq!(view.selected_groups(), vec![id]);
    assert!(view.cycle_selection(true));
    assert_eq!(view.selection(), &Selection::Shape(first + 3));
    // From a shape in the group: the next one after the group.
    view.select_shape(first);
    assert!(view.cycle_selection(false));
    assert_eq!(view.selection(), &Selection::Shape(first + 2));
}

#[test]
fn shift_and_cmd_click_toggle_whole_groups_and_a_band_takes_them() {
    let (mut view, first, id) = grouped();
    click_shape(&mut view, first + 2);
    let (x, y) = centre_of(&view, first);
    let (px, py) = at(&view, x, y);
    view.press(px, py, true, 1);
    view.release();
    assert_eq!(
        view.selection(),
        &Selection::Objects {
            shapes: vec![first, first + 1, first + 2],
            groups: vec![id]
        }
    );
    assert_eq!(
        view.selected_objects(),
        vec![Object::Group(id), Object::Shape(first + 2)]
    );
    // Cmd takes the group out again.
    view.press_with(px, py, false, true, 1);
    view.release();
    assert_eq!(view.selection(), &Selection::Shape(first + 2));
    // A band over a part of the group takes all of it.
    let (x0, y0) = at(&view, 500_000, 500_000);
    let (x1, y1) = at(&view, 1_500_000, 1_200_000);
    view.press(x0, y0, false, 1);
    assert!(view.drag(x1, y1, false));
    view.release();
    assert_eq!(view.selected_groups(), vec![id]);
    // Select all: every object.
    assert!(view.select_all());
    assert_eq!(view.selected_objects().len(), 3);
}

#[test]
fn groups_are_copied_and_pasted_within_and_across_presentations() {
    let (mut view, first, id) = grouped();
    view.select_objects(&[Object::Group(id)]);
    let clip = view.copy_shapes(false).expect("a clip");
    assert_eq!(clip.shapes.len(), 2);
    assert_eq!(clip.groups.len(), 1);
    let outcome = view.paste_shapes(&clip);
    assert_eq!(outcome.pasted, 2);
    assert_eq!(slide(&view).groups.len(), 2);
    let copy = view.selected_groups()[0];
    assert_ne!(copy, id);
    assert_eq!(slide(&view).members(copy).len(), 2);
    // Moved a little from the original.
    assert!(slide(&view).group_at(copy).unwrap().pose.frame.x > 1_000_000);
    assert!(view.undo());
    assert_eq!(slide(&view).groups.len(), 1);

    // Another presentation: new shapes, in a new group, in the same place.
    let mut other = SlideView::new(Arc::new(
        aster_ooxml::pptx::read(aster_ooxml::pptx_save::blank::presentation(&NAMES)).unwrap(),
    ));
    other.resize(1600, 1000, 1.0);
    other.render();
    let outcome = other.paste_shapes(&clip);
    assert_eq!(outcome.pasted, 2);
    assert_eq!(outcome.left_out, 0);
    let pasted = slide(&other);
    assert_eq!(pasted.groups.len(), 1);
    assert!(pasted.groups[0].source.is_none());
    assert_eq!(other.selected_groups(), vec![pasted.groups[0].id]);
    assert_eq!(
        pasted.group_at(pasted.groups[0].id).unwrap().pose.frame.x,
        1_000_000
    );
    assert!(
        pasted
            .shapes
            .iter()
            .filter(|s| s.group.is_some())
            .all(|s| s.source.is_none())
    );
    let _ = first;
}

#[test]
fn what_cannot_be_written_as_new_is_left_out_of_a_pasted_group() {
    let (mut view, first) = with_boxes();
    let index = view.current();
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
        slide.shapes.push(Shape::new(
            Frame::new(5_000_000, 3_000_000, 800_000, 800_000),
            Geometry::Rect,
            Role::Chart,
        ));
    }
    view.forget(None);
    view.select_shapes(&[first, first + 4]);
    assert!(view.group());
    let clip = view.copy_shapes(false).expect("a clip");
    assert_eq!(clip.shapes.len(), 2);
    let outcome = view.paste_shapes(&clip);
    assert_eq!(outcome.pasted, 1);
    assert_eq!(outcome.left_out, 1);
    // The group of the paste keeps the one shape that could be written.
    assert_eq!(slide(&view).groups.len(), 2);
    let copy = view.selected_groups()[0];
    assert_eq!(slide(&view).members(copy).len(), 1);
}

#[test]
fn a_cut_group_goes_and_comes_back() {
    let (mut view, first, id) = grouped();
    view.select_objects(&[Object::Group(id)]);
    let clip = view.copy_shapes(true).expect("a clip");
    assert!(slide(&view).groups.is_empty());
    assert_eq!(slide(&view).shapes.len(), first + 2);
    let outcome = view.paste_shapes(&clip);
    assert_eq!(outcome.pasted, 2);
    assert_eq!(slide(&view).groups.len(), 1);
    assert_eq!(slide(&view).shapes.len(), first + 4);
}

/// The place on the view of a handle of a shape, from the handles drawn.
fn handle_point(view: &SlideView, shape: usize, handle: Handle) -> (f64, f64) {
    let found = &slide(view).shapes[shape];
    let (_, at) = view
        .handles(found)
        .into_iter()
        .find(|(h, _)| *h == handle)
        .unwrap();
    (at.x, at.y)
}

fn set_look(view: &mut SlideView, shape: usize, rotation: f64, flips: (bool, bool)) {
    let index = view.current();
    let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
    slide.shapes[shape].rotation = rotation;
    slide.shapes[shape].flip_h = flips.0;
    slide.shapes[shape].flip_v = flips.1;
    view.forget(None);
    view.render();
}

#[test]
fn the_cursor_over_a_handle_points_the_way_the_handle_does_on_screen() {
    let (mut view, first) = with_boxes();
    view.select_shape(first + 1);
    let cases = [
        (0.0, (false, false), Handle::Top, Cursor::ResizeY),
        (0.0, (false, false), Handle::Right, Cursor::ResizeX),
        (0.0, (false, false), Handle::TopLeft, Cursor::ResizeDown),
        (0.0, (false, false), Handle::TopRight, Cursor::ResizeUp),
        (90.0, (false, false), Handle::Top, Cursor::ResizeX),
        (90.0, (false, false), Handle::Right, Cursor::ResizeY),
        (90.0, (false, false), Handle::TopLeft, Cursor::ResizeUp),
        (45.0, (false, false), Handle::Top, Cursor::ResizeUp),
        (45.0, (false, false), Handle::TopRight, Cursor::ResizeX),
        (30.0, (false, false), Handle::Top, Cursor::ResizeUp),
        (0.0, (true, false), Handle::TopLeft, Cursor::ResizeUp),
        (180.0, (false, false), Handle::TopLeft, Cursor::ResizeDown),
        (135.0, (false, false), Handle::Right, Cursor::ResizeUp),
    ];
    for (rotation, flips, handle, expected) in cases {
        set_look(&mut view, first + 1, rotation, flips);
        let (x, y) = handle_point(&view, first + 1, handle);
        assert_eq!(
            view.cursor_at(x, y),
            expected,
            "{handle:?} at {rotation} {flips:?}"
        );
    }
}

#[test]
fn a_turned_shape_is_resized_by_the_handles_where_they_are_drawn() {
    let (mut view, first) = with_boxes();
    view.select_shape(first + 1);
    set_look(&mut view, first + 1, 30.0, (false, false));
    let before = slide(&view).shapes[first + 1].frame;
    let opposite = {
        let found = &slide(&view).shapes[first + 1];
        let (_, at) = view
            .handles(found)
            .into_iter()
            .find(|(h, _)| *h == Handle::TopLeft)
            .unwrap();
        at
    };
    // With Shift held: still a press on the handle, not a selection press.
    let (x, y) = handle_point(&view, first + 1, Handle::BottomRight);
    // Pointing 75 degrees below the horizontal: nearest the vertical.
    assert_eq!(view.cursor_at(x, y), Cursor::ResizeY);
    view.press(x, y, true, 1);
    assert_eq!(view.selection(), &Selection::Shape(first + 1));
    // Out along the shape's own diagonal.
    let (_, per) = view.page();
    let along = (
        (30.0f64).to_radians().cos() * 400_000.0,
        (30.0f64).to_radians().sin() * 400_000.0,
    );
    assert!(view.drag(x + along.0 * per, y + along.1 * per, false));
    assert!(view.release());
    let found = &slide(&view).shapes[first + 1];
    assert_eq!(found.rotation, 30.0);
    assert!(found.frame.width > before.width);
    assert_eq!(found.frame.height, before.height);
    // The opposite corner is where it was.
    let (_, now) = view
        .handles(found)
        .into_iter()
        .find(|(h, _)| *h == Handle::TopLeft)
        .unwrap();
    assert!((now - opposite).hypot() < 1.5, "{now:?} {opposite:?}");
}

#[test]
fn the_rotation_handle_and_the_cursor_of_a_turned_shape_are_where_they_are_drawn() {
    let (mut view, first) = with_boxes();
    view.select_shape(first + 1);
    set_look(&mut view, first + 1, 90.0, (false, false));
    let found = slide(&view).shapes[first + 1].clone();
    let (_, handle) = view.rotation_handle(&found);
    assert_eq!(view.cursor_at(handle.x, handle.y), Cursor::Rotate);
    // A quarter turn clockwise puts it to the right of the shape.
    let (rect, _) = view.placed(&found);
    assert!(handle.x > rect.center().x);
}
