//! A shape resized, moved or turned and then grouped is drawn as it was
//! left: the group does not bring back a frame from before the edit.

use std::sync::Arc;

use aster_slides::{Frame, Object, Slide};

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
    let mut view = SlideView::new(Arc::new(aster_ooxml::pptx::read(bytes).unwrap()));
    view.resize(1600, 1000, 1.0);
    view.render();
    view.go_to(0);
    view
}

fn slide(view: &SlideView) -> &Slide {
    &view.presentation().slides[view.current()]
}

fn at(view: &SlideView, x: i64, y: i64) -> (f64, f64) {
    let (page, per) = view.page();
    (page.x0 + x as f64 * per, page.y0 + y as f64 * per)
}

/// Two shapes made from the menu and moved to known places; their indexes.
/// With `from_file` the deck is saved and read again first, as a document
/// is that was opened from a file: its shapes then have a source.
fn two_shapes(from_file: bool) -> (SlideView, Vec<u8>, usize, usize) {
    let mut view = view();
    assert!(view.insert_shape(NewShape::Preset("roundRect")));
    let a = view.selection().shape().unwrap();
    assert!(view.insert_shape(NewShape::Rect));
    let b = view.selection().shape().unwrap();
    let index = view.current();
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
        slide.shapes[a].frame = Frame::new(1_000_000, 1_000_000, 1_500_000, 800_000);
        slide.shapes[b].frame = Frame::new(5_000_000, 3_000_000, 1_000_000, 1_000_000);
    }
    view.forget(None);
    view.render();
    let mut bytes = aster_ooxml::pptx_save::blank::presentation(&NAMES);
    if from_file {
        bytes = aster_ooxml::pptx_save::save(bytes, view.presentation()).unwrap();
        let mut reread = SlideView::new(Arc::new(aster_ooxml::pptx::read(bytes.clone()).unwrap()));
        reread.resize(1600, 1000, 1.0);
        reread.render();
        reread.go_to(0);
        assert!(reread.presentation().slides[0].shapes[a].source.is_some());
        view = reread;
    }
    (view, bytes, a, b)
}

/// The frames the saved file gives `shapes` when read again.
fn saved_frames(view: &SlideView, bytes: Vec<u8>, shapes: &[usize]) -> Vec<Frame> {
    let saved = aster_ooxml::pptx_save::save(bytes, view.presentation()).unwrap();
    let read = aster_ooxml::pptx::read(saved).unwrap();
    shapes
        .iter()
        .map(|&i| read.slides[0].shapes[i].frame)
        .collect()
}

fn frames(view: &SlideView, shapes: &[usize]) -> Vec<Frame> {
    shapes
        .iter()
        .map(|&i| slide(view).shapes[i].frame)
        .collect()
}

/// Drag the handle at (`x`, `y`) EMU by (`dx`, `dy`) EMU.
fn drag_handle(view: &mut SlideView, x: i64, y: i64, dx: i64, dy: i64) {
    let (hx, hy) = at(view, x, y);
    assert!(view.press(hx, hy, false, 1));
    let (_, per) = view.page();
    assert!(view.drag(hx + dx as f64 * per, hy + dy as f64 * per, false));
    assert!(view.release());
}

/// The steps of the two reports, for a deck made here and one read from a
/// file.
fn each(test: impl Fn(bool)) {
    test(false);
    test(true);
}

#[test]
fn a_shape_resized_by_its_handle_keeps_its_size_when_grouped() {
    each(|from_file| {
        let (mut view, bytes, a, b) = two_shapes(from_file);
        view.select_shape(a);
        drag_handle(&mut view, 2_500_000, 1_800_000, 1_000_000, 700_000);
        let after = frames(&view, &[a, b]);
        assert!(after[0].width > 1_500_000 && after[0].height > 800_000);
        view.select_shapes(&[a, b]);
        assert!(view.group());
        assert_eq!(frames(&view, &[a, b]), after, "file {from_file}");
        // What the saver writes reads back as the same frames.
        assert_eq!(saved_frames(&view, bytes.clone(), &[a, b]), after);
        // Taking it apart and undoing keep the frames too.
        assert!(view.ungroup());
        assert_eq!(frames(&view, &[a, b]), after);
        assert_eq!(saved_frames(&view, bytes.clone(), &[a, b]), after);
        assert!(view.undo());
        assert_eq!(frames(&view, &[a, b]), after);
        assert!(view.undo());
        assert_eq!(frames(&view, &[a, b]), after);
    });
}

#[test]
fn two_shapes_resized_together_keep_their_sizes_when_grouped_and_moved() {
    each(|from_file| {
        let (mut view, bytes, a, b) = two_shapes(from_file);
        view.select_shapes(&[a, b]);
        // The common frame is (1M, 1M)..(6M, 4M): its bottom right handle.
        drag_handle(&mut view, 6_000_000, 4_000_000, 1_000_000, 500_000);
        let after = frames(&view, &[a, b]);
        assert!(after[1].width > 1_000_000);
        view.select_shapes(&[a, b]);
        assert!(view.group());
        assert_eq!(frames(&view, &[a, b]), after, "file {from_file}");
        assert_eq!(saved_frames(&view, bytes.clone(), &[a, b]), after);
        // Moving the group moves both without changing a size.
        let id = view.selected_groups()[0];
        view.select_objects(&[Object::Group(id)]);
        assert!(view.nudge(180_000, 0));
        let moved = frames(&view, &[a, b]);
        assert_eq!(moved[0].width, after[0].width);
        assert_eq!(moved[1].height, after[1].height);
        assert_eq!(moved[0].x, after[0].x + 180_000);
        assert_eq!(saved_frames(&view, bytes.clone(), &[a, b]), moved);
        assert!(view.ungroup());
        assert_eq!(frames(&view, &[a, b]), moved);
        assert_eq!(saved_frames(&view, bytes, &[a, b]), moved);
    });
}

#[test]
fn moved_and_turned_shapes_keep_their_places_when_grouped() {
    each(|from_file| {
        let (mut view, bytes, a, b) = two_shapes(from_file);
        // Move a by dragging it, turn b by its command.
        view.select_shape(a);
        let (x, y) = at(&view, 1_750_000, 1_400_000);
        assert!(view.press(x, y, false, 1));
        let (_, per) = view.page();
        assert!(view.drag(x + 600_000.0 * per, y + 300_000.0 * per, false));
        assert!(view.release());
        view.select_shape(b);
        assert!(view.rotate_by(30.0));
        let after = frames(&view, &[a, b]);
        let turn = slide(&view).shapes[b].rotation;
        view.select_shapes(&[a, b]);
        assert!(view.group());
        assert_eq!(frames(&view, &[a, b]), after, "file {from_file}");
        assert_eq!(slide(&view).shapes[b].rotation, turn);
        assert_eq!(saved_frames(&view, bytes, &[a, b]), after);
    });
}

#[test]
fn a_resized_group_ungrouped_and_a_resized_shape_copied_keep_their_sizes() {
    each(|from_file| {
        let (mut view, bytes, a, b) = two_shapes(from_file);
        view.select_shapes(&[a, b]);
        assert!(view.group());
        let id = view.selected_groups()[0];
        view.select_objects(&[Object::Group(id)]);
        drag_handle(&mut view, 6_000_000, 4_000_000, 1_000_000, 500_000);
        let after = frames(&view, &[a, b]);
        assert!(after[1].width > 1_000_000);
        assert_eq!(saved_frames(&view, bytes.clone(), &[a, b]), after);
        assert!(view.ungroup());
        assert_eq!(frames(&view, &[a, b]), after, "file {from_file}");
        assert_eq!(saved_frames(&view, bytes.clone(), &[a, b]), after);
        // Resize one shape and duplicate it: the copy has the new size.
        view.select_shape(a);
        drag_handle(
            &mut view,
            after[0].x + after[0].width,
            after[0].y + after[0].height,
            400_000,
            400_000,
        );
        let big = frames(&view, &[a])[0];
        assert!(view.duplicate_shape());
        let last = slide(&view).shapes.len() - 1;
        assert_eq!(slide(&view).shapes[last].frame.width, big.width);
        assert_eq!(slide(&view).shapes[last].frame.height, big.height);
    });
}

/// A deck read from a file that has a group of two shapes, nothing selected;
/// the file's bytes and the shapes' indexes.
fn grouped_file() -> (SlideView, Vec<u8>, usize, usize) {
    let (mut view, bytes, a, b) = two_shapes(false);
    view.select_shapes(&[a, b]);
    assert!(view.group());
    let bytes = aster_ooxml::pptx_save::save(bytes, view.presentation()).unwrap();
    let mut reread = SlideView::new(Arc::new(aster_ooxml::pptx::read(bytes.clone()).unwrap()));
    reread.resize(1600, 1000, 1.0);
    reread.render();
    reread.go_to(0);
    assert_eq!(slide(&reread).groups.len(), 1);
    (reread, bytes, a, b)
}

fn ungroup_all(view: &mut SlideView) {
    let id = slide(view).groups[0].id;
    view.select_objects(&[Object::Group(id)]);
    assert!(view.ungroup());
}

/// The model frames and the frames of a saved and read file agree with
/// `want`.
#[track_caller]
fn assert_frames(view: &SlideView, bytes: &[u8], shapes: &[usize], want: &[Frame]) {
    assert_eq!(frames(view, shapes), want);
    assert_eq!(saved_frames(view, bytes.to_vec(), shapes), want);
}

#[test]
fn ungroup_resize_group_again_keeps_the_new_size() {
    let (mut view, bytes, a, b) = grouped_file();
    let start = frames(&view, &[a, b]);
    // Ungroup and group again without a change: every pose stays.
    ungroup_all(&mut view);
    assert_frames(&view, &bytes, &[a, b], &start);
    view.select_shapes(&[a, b]);
    assert!(view.group());
    assert_frames(&view, &bytes, &[a, b], &start);
    assert!(view.undo());
    assert!(view.undo());
    // The ids of groups taken apart are not used again.
    ungroup_all(&mut view);
    let gone = view.presentation().slides[0].shapes[a]
        .source
        .as_ref()
        .and_then(|s| s.child_in);
    view.select_shape(a);
    drag_handle(&mut view, 2_500_000, 1_800_000, 1_000_000, 700_000);
    let after = frames(&view, &[a, b]);
    assert!(after[0].height > start[0].height);
    view.select_shapes(&[a, b]);
    assert!(view.group());
    let id = view.selected_groups()[0];
    assert_ne!(Some(id), gone);
    assert_frames(&view, &bytes, &[a, b], &after);
    assert!(view.undo());
    assert_frames(&view, &bytes, &[a, b], &after);
    // Moved and turned in place of resized.
    assert!(view.undo());
    assert!(view.undo());
    view.select_shape(a);
    assert!(view.nudge(360_000, 180_000));
    view.select_shape(b);
    assert!(view.rotate_by(30.0));
    let moved = frames(&view, &[a, b]);
    let turn = slide(&view).shapes[b].rotation;
    view.select_shapes(&[a, b]);
    assert!(view.group());
    assert_frames(&view, &bytes, &[a, b], &moved);
    assert_eq!(slide(&view).shapes[b].rotation, turn);
    let saved = aster_ooxml::pptx_save::save(bytes.clone(), view.presentation()).unwrap();
    let read = aster_ooxml::pptx::read(saved).unwrap();
    assert_eq!(read.slides[0].shapes[b].rotation, turn);
}

#[test]
fn the_same_inside_an_outer_group() {
    let (mut view, bytes, a, b) = grouped_file();
    // A third shape; the outer group holds the first group and it.
    assert!(view.insert_shape(NewShape::Ellipse));
    let c = view.selection().shape().unwrap();
    let inner = slide(&view).groups[0].id;
    view.select_objects(&[Object::Group(inner), Object::Shape(c)]);
    assert!(view.group());
    let outer = view.selected_groups()[0];
    let all = frames(&view, &[a, b, c]);
    // Ungroup the inner group inside the outer one.
    view.select_objects(&[Object::Group(inner)]);
    assert!(view.ungroup());
    assert_frames(&view, &bytes, &[a, b, c], &all);
    view.select_shape(a);
    drag_handle(&mut view, 2_500_000, 1_800_000, 1_000_000, 700_000);
    let after = frames(&view, &[a, b, c]);
    assert!(after[0].width > all[0].width);
    // Group the two again, inside the outer group.
    view.select_shapes(&[a, b]);
    assert!(view.group());
    assert!(slide(&view).group_at(outer).is_some());
    assert_frames(&view, &bytes, &[a, b, c], &after);
    // Undo the group, then group again.
    assert!(view.undo());
    assert_frames(&view, &bytes, &[a, b, c], &after);
    view.select_shapes(&[a, b]);
    assert!(view.group());
    assert_frames(&view, &bytes, &[a, b, c], &after);
}
