//! Tests of crop mode: what it takes to enter, the pointer sequences that
//! crop, move and scale the picture, giving up and accepting, how it ends,
//! and that a turned or flipped picture keeps its pixels where they are.

use super::crop::CropHandleKind;
use super::tests_picture::{deck_view, shape, with_picture};
use super::{Cursor, Selection, SlideView, page_point};

/// Where the pixel of the picture at (`u`, `v`) (shares of the whole
/// picture) is on the slide, EMU.
fn pixel_on_slide(view: &SlideView, index: usize, u: f64, v: f64) -> (f64, f64) {
    let s = shape(view, index);
    let c = s.picture.as_ref().unwrap().crop;
    let at = (
        (u - c[0]) / (1.0 - c[0] - c[2]),
        (v - c[1]) / (1.0 - c[1] - c[3]),
    );
    page_point(s.frame, at, s.rotation, (s.flip_h, s.flip_v))
}

/// Where a crop handle is, physical pixels.
fn handle(view: &SlideView, kind: CropHandleKind) -> (f64, f64) {
    let found = view
        .crop_handles()
        .into_iter()
        .find(|h| h.kind == kind)
        .unwrap();
    (found.x, found.y)
}

fn drag(view: &mut SlideView, from: (f64, f64), to: (f64, f64), shift: bool) {
    view.press(from.0, from.1, false, 1);
    view.drag((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0, shift);
    view.drag(to.0, to.1, shift);
    view.release();
}

#[test]
fn crop_mode_needs_one_picture() {
    let mut view = deck_view();
    assert!(!view.can_begin_crop() && !view.begin_crop());
    // A text shape is not cropped.
    let title = view.presentation.slides[0]
        .shapes
        .iter()
        .position(|s| !s.inherited && s.takes_text())
        .unwrap();
    view.select_shape(title);
    assert!(!view.can_begin_crop() && !view.begin_crop());
    let (mut view, i) = with_picture(320, 160);
    assert!(view.can_begin_crop());
    assert!(view.begin_crop());
    assert!(view.is_cropping());
    assert!(!view.begin_crop());
    // Eight handles on the frame, four on the corners of the whole picture.
    let handles = view.crop_handles();
    assert_eq!(handles.len(), 12);
    assert!(handles.iter().all(|h| h.cursor != Cursor::Default));
    assert!(view.end_crop(true));
    assert!(!view.is_cropping() && !view.end_crop(true));
    assert!(view.crop_handles().is_empty());
    assert_eq!(view.selection, Selection::Shape(i));
}

#[test]
fn dragging_a_handle_crops_that_edge_and_the_session_is_one_step() {
    let (mut view, i) = with_picture(320, 160);
    let first = shape(&view, i).frame;
    let depth = view.depth();
    assert!(view.begin_crop());
    let left = handle(&view, CropHandleKind::Left);
    let (_, per) = view.page();
    // A quarter of the width inwards.
    let by = first.width as f64 / 4.0 * per;
    drag(&mut view, left, (left.0 + by, left.1), false);
    let crop = view.picture_crop().unwrap();
    assert!((crop[0] - 0.25).abs() < 0.002, "{crop:?}");
    let f = shape(&view, i).frame;
    assert!((f.x - (first.x + first.width / 4)).abs() < 3_000);
    assert!((f.width - first.width * 3 / 4).abs() < 3_000);
    assert_eq!(f.height, first.height);
    // Still in the mode, nothing in the history yet.
    assert!(view.is_cropping());
    assert_eq!(view.depth(), depth);
    // Another edge in the same session.
    let bottom = handle(&view, CropHandleKind::Bottom);
    drag(
        &mut view,
        bottom,
        (bottom.0, bottom.1 - first.height as f64 / 2.0 * per),
        false,
    );
    assert!((view.picture_crop().unwrap()[3] - 0.5).abs() < 0.002);
    assert!(view.end_crop(true));
    assert_eq!(view.depth(), depth + 1);
    // One undo takes both back; one redo puts both back.
    assert!(view.undo());
    assert_eq!(shape(&view, i).frame, first);
    assert_eq!(view.picture_crop(), Some([0.0; 4]));
    assert!(view.redo());
    assert!((view.picture_crop().unwrap()[3] - 0.5).abs() < 0.002);
}

#[test]
fn escape_gives_up_and_leaves_no_step() {
    let (mut view, i) = with_picture(320, 160);
    let first = shape(&view, i).clone();
    let depth = view.depth();
    assert!(view.begin_crop());
    let right = handle(&view, CropHandleKind::Right);
    drag(&mut view, right, (right.0 - 100.0, right.1), false);
    assert_ne!(shape(&view, i).frame, first.frame);
    assert!(view.escape());
    assert!(!view.is_cropping());
    assert_eq!(shape(&view, i), &first);
    assert_eq!(view.depth(), depth);
    // Return accepts.
    assert!(view.begin_crop());
    let right = handle(&view, CropHandleKind::Right);
    drag(&mut view, right, (right.0 - 100.0, right.1), false);
    assert!(view.enter(false));
    assert!(!view.is_cropping());
    assert_eq!(view.depth(), depth + 1);
    // A session that changed nothing is no step.
    assert!(view.begin_crop());
    assert!(view.end_crop(true));
    assert_eq!(view.depth(), depth + 1);
}

#[test]
fn dragging_inside_the_frame_moves_the_picture_under_the_crop() {
    let (mut view, i) = with_picture(320, 160);
    assert!(view.set_picture_crop([0.25, 0.25, 0.25, 0.25]));
    let frame = shape(&view, i).frame;
    assert!(view.begin_crop());
    let (rect, _) = view.placed(shape(&view, i));
    let centre = (rect.center().x, rect.center().y);
    assert_eq!(view.cursor_at(centre.0, centre.1), Cursor::Move);
    // Half a frame to the right: the picture moves right, the visible part
    // moves left over it.
    let by = rect.width() / 2.0;
    drag(&mut view, centre, (centre.0 + by, centre.1), false);
    let crop = view.picture_crop().unwrap();
    assert!(
        (crop[0] - 0.0).abs() < 0.002 && (crop[2] - 0.5).abs() < 0.002,
        "{crop:?}"
    );
    assert!((crop[1] - 0.25).abs() < 1e-9 && (crop[3] - 0.25).abs() < 1e-9);
    assert_eq!(shape(&view, i).frame, frame);
}

#[test]
fn dragging_a_corner_of_the_whole_picture_scales_it_under_the_crop() {
    let (mut view, i) = with_picture(320, 160);
    assert!(view.set_picture_crop([0.25, 0.25, 0.25, 0.25]));
    let frame = shape(&view, i).frame;
    assert!(view.begin_crop());
    let corner = handle(&view, CropHandleKind::PictureBottomRight);
    let frame_corner = handle(&view, CropHandleKind::BottomRight);
    assert!(corner.0 > frame_corner.0 && corner.1 > frame_corner.1);
    assert_eq!(view.cursor_at(corner.0, corner.1), Cursor::CropDown);
    // Pulled outwards along the diagonal: the picture grows about its
    // top-left corner, so the frame shows less of it.
    drag(&mut view, corner, (corner.0 + 60.0, corner.1 + 30.0), false);
    let crop = view.picture_crop().unwrap();
    assert_eq!(shape(&view, i).frame, frame);
    assert!(crop[0] < 0.25 && crop[1] < 0.25, "{crop:?}");
    assert!(crop[2] > 0.25 && crop[3] > 0.25, "{crop:?}");
    // In proportion: the visible part keeps the frame's ratio.
    let visible = (1.0 - crop[0] - crop[2]) / (1.0 - crop[1] - crop[3]);
    assert!((visible - 1.0).abs() < 0.02, "{visible}");
}

#[test]
fn shift_on_a_corner_keeps_the_ratio_of_the_frame() {
    let (mut view, i) = with_picture(320, 160);
    let first = shape(&view, i).frame;
    assert!(view.begin_crop());
    let corner = handle(&view, CropHandleKind::BottomRight);
    drag(&mut view, corner, (corner.0 - 90.0, corner.1 - 5.0), true);
    let f = shape(&view, i).frame;
    assert!(f.width < first.width);
    assert!(
        (f.width as f64 / f.height as f64 - 2.0).abs() < 0.01,
        "{f:?}"
    );
    // Without Shift the sides are free.
    assert!(view.end_crop(false));
    assert!(view.begin_crop());
    let corner = handle(&view, CropHandleKind::BottomRight);
    drag(&mut view, corner, (corner.0 - 90.0, corner.1 - 5.0), false);
    let f = shape(&view, i).frame;
    assert!(
        (f.width as f64 / f.height as f64 - 2.0).abs() > 0.05,
        "{f:?}"
    );
}

#[test]
fn the_pixels_stay_where_they_are_for_turned_and_flipped_pictures() {
    for (rotation, flips) in [
        (0.0, (false, false)),
        (30.0, (false, false)),
        (200.0, (true, false)),
        (90.0, (false, true)),
    ] {
        let (mut view, i) = with_picture(320, 160);
        {
            let slide = &mut Arc::make_mut(&mut view.presentation).slides[0];
            slide.shapes[i].rotation = rotation;
            slide.shapes[i].flip_h = flips.0;
            slide.shapes[i].flip_v = flips.1;
        }
        let probes = [(0.3, 0.4), (0.5, 0.5), (0.9, 0.2)];
        let before: Vec<_> = probes
            .iter()
            .map(|&(u, v)| pixel_on_slide(&view, i, u, v))
            .collect();
        assert!(view.begin_crop());
        for kind in [
            CropHandleKind::Left,
            CropHandleKind::BottomRight,
            CropHandleKind::Top,
        ] {
            let at = handle(&view, kind);
            drag(&mut view, at, (at.0 + 12.0, at.1 + 7.0), false);
        }
        assert!(view.end_crop(true));
        assert_ne!(view.picture_crop(), Some([0.0; 4]));
        for (&(u, v), was) in probes.iter().zip(&before) {
            let now = pixel_on_slide(&view, i, u, v);
            assert!(
                (now.0 - was.0).abs() < 6_000.0 && (now.1 - was.1).abs() < 6_000.0,
                "rotation {rotation} flips {flips:?}: {was:?} {now:?}"
            );
        }
    }
}

use std::sync::Arc;

#[test]
fn cursors_tell_crop_handles_from_resize_handles() {
    let (mut view, i) = with_picture(320, 160);
    let (rect, _) = view.placed(shape(&view, i));
    let corner = (rect.x1, rect.y1);
    assert_eq!(view.cursor_at(corner.0, corner.1), Cursor::ResizeDown);
    assert!(view.begin_crop());
    assert_eq!(view.cursor_at(corner.0, corner.1), Cursor::CropDown);
    let top = handle(&view, CropHandleKind::Top);
    assert_eq!(view.cursor_at(top.0, top.1), Cursor::CropY);
    let right = handle(&view, CropHandleKind::Right);
    assert_eq!(view.cursor_at(right.0, right.1), Cursor::CropX);
    let top_right = handle(&view, CropHandleKind::TopRight);
    assert_eq!(view.cursor_at(top_right.0, top_right.1), Cursor::CropUp);
    // Away from the picture.
    let (x, y) = view.screen_point(11_500_000, 6_500_000);
    assert_eq!(view.cursor_at(x, y), Cursor::Default);
}

#[test]
fn a_press_outside_ends_the_mode_and_selects_what_is_there() {
    let (mut view, i) = with_picture(320, 160);
    let other = {
        let image = super::tests_picture::png_of(16, 16, [0, 0, 0xFF, 0xFF], None);
        assert!(view.insert_picture(image, (16, 16)));
        view.selection.shape().unwrap()
    };
    // Both were inserted in the middle: move the second one away.
    {
        let slide = &mut std::sync::Arc::make_mut(&mut view.presentation).slides[0];
        slide.shapes[other].frame.x = 300_000;
        slide.shapes[other].frame.y = 300_000;
    }
    view.select_shape(i);
    let before = shape(&view, other).frame;
    assert!(view.begin_crop());
    let (x, y) = view.screen_point(before.x + before.width / 2, before.y + before.height / 2);
    view.press(x, y, false, 1);
    view.release();
    assert!(!view.is_cropping());
    assert_eq!(view.selection, Selection::Shape(other));
}

#[test]
fn other_commands_end_the_mode_accepting_and_undo_takes_the_crop_back() {
    let (mut view, i) = with_picture(320, 160);
    let first = shape(&view, i).frame;
    assert!(view.begin_crop());
    let right = handle(&view, CropHandleKind::Right);
    drag(&mut view, right, (right.0 - 80.0, right.1), false);
    let cropped = shape(&view, i).frame;
    assert!(view.set_picture_brightness(10.0));
    assert!(!view.is_cropping());
    // Two steps: the crop, then the colour.
    assert!(view.undo());
    assert_eq!(shape(&view, i).frame, cropped);
    assert!(view.undo());
    assert_eq!(shape(&view, i).frame, first);
    // Undo during the mode: the session is accepted, then undone.
    assert!(view.begin_crop());
    let right = handle(&view, CropHandleKind::Right);
    drag(&mut view, right, (right.0 - 80.0, right.1), false);
    assert!(view.undo());
    assert!(!view.is_cropping());
    assert_eq!(shape(&view, i).frame, first);
    // Another slide, a deck command: the same.
    assert!(view.begin_crop());
    let right = handle(&view, CropHandleKind::Right);
    drag(&mut view, right, (right.0 - 80.0, right.1), false);
    assert!(view.add_slide(0));
    assert!(!view.is_cropping());
    assert!(view.undo());
    assert_ne!(
        shape(&view, i).frame,
        first,
        "the crop is a step of its own"
    );
}

#[test]
fn a_picture_in_a_group_and_with_an_outline_shape_crops() {
    let (mut view, i) = with_picture(320, 160);
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[0];
        slide.shapes[i].geometry = aster_slides::Geometry::Ellipse;
    }
    assert!(view.set_picture_crop([0.2, 0.0, 0.2, 0.0]));
    assert!(view.begin_crop());
    // The mode draws without trouble.
    view.render();
    assert!(view.end_crop(false));
    assert_eq!(view.picture_crop(), Some([0.2, 0.0, 0.2, 0.0]));
}
