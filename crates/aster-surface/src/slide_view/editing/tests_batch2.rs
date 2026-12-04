//! Tests of selecting several shapes, align and distribute, the clipboard,
//! the layout and hidden slides.

use std::sync::Arc;

use aster_slides::clip::slide_key;
use aster_slides::{Fill, Frame, Geometry, Picture, Role, Shape};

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

/// A blank slide with three boxes, the first at index `first`.
fn with_boxes() -> (SlideView, usize) {
    let mut view = view();
    // The Blank layout: nothing of its own on the slide.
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
    view.forget(None);
    view.render();
    (view, first)
}

fn frames(view: &SlideView) -> Vec<Frame> {
    view.presentation().slides[view.current()]
        .shapes
        .iter()
        .map(|s| s.frame)
        .collect()
}

fn center(view: &SlideView, index: usize) -> (f64, f64) {
    let f = view.presentation().slides[view.current()].shapes[index].frame;
    at(view, f.x + f.width / 2, f.y + f.height / 2)
}

#[test]
fn shift_and_cmd_click_add_and_remove_shapes() {
    let (mut view, first) = with_boxes();
    let (x, y) = center(&view, first);
    view.press(x, y, false, 1);
    view.release();
    assert_eq!(view.selection(), &Selection::Shape(first));
    let (x, y) = center(&view, first + 1);
    view.press(x, y, true, 1);
    view.release();
    assert_eq!(view.selection(), &Selection::Shapes(vec![first, first + 1]));
    assert_eq!(view.selection().shape(), None);
    assert_eq!(view.selection().shapes(), vec![first, first + 1]);
    // Cmd adds the third, and takes the first out again.
    let (x, y) = center(&view, first + 2);
    view.press_with(x, y, false, true, 1);
    view.release();
    assert_eq!(
        view.selection(),
        &Selection::Shapes(vec![first, first + 1, first + 2])
    );
    let (x, y) = center(&view, first);
    view.press_with(x, y, false, true, 1);
    view.release();
    assert_eq!(
        view.selection(),
        &Selection::Shapes(vec![first + 1, first + 2])
    );
    // Down to one: a plain selection of it.
    let (x, y) = center(&view, first + 1);
    view.press(x, y, true, 1);
    view.release();
    assert_eq!(view.selection(), &Selection::Shape(first + 2));
    // Nothing of the layout or master can be added: a click on the empty
    // slide with Shift keeps the selection.
    let (x, y) = at(&view, 100_000, 100_000);
    view.press(x, y, true, 1);
    view.release();
    assert_eq!(view.selection(), &Selection::Shape(first + 2));
}

#[test]
fn a_rubber_band_selects_what_it_touches() {
    let (mut view, first) = with_boxes();
    let depth = view.depth();
    // From an empty place over the first two boxes.
    let (x0, y0) = at(&view, 500_000, 500_000);
    let (x1, y1) = at(&view, 3_200_000, 2_100_000);
    view.press(x0, y0, false, 1);
    assert!(view.drag(x1, y1, false));
    assert_eq!(view.selection(), &Selection::Shapes(vec![first, first + 1]));
    view.release();
    assert_eq!(view.selection(), &Selection::Shapes(vec![first, first + 1]));
    assert_eq!(view.depth(), depth, "selecting is no edit");
    // A click on the empty slide clears it again.
    let (x, y) = at(&view, 100_000, 6_000_000);
    view.press(x, y, false, 1);
    view.release();
    assert_eq!(view.selection(), &Selection::None);
    // Shift keeps what was selected and adds.
    view.select_shapes(&[first]);
    let (x0, y0) = at(&view, 6_500_000, 3_500_000);
    let (x1, y1) = at(&view, 8_000_000, 5_000_000);
    view.press(x0, y0, true, 1);
    view.drag(x1, y1, true);
    view.release();
    assert_eq!(view.selection(), &Selection::Shapes(vec![first, first + 2]));
}

#[test]
fn select_all_takes_every_own_shape_but_not_what_is_inherited() {
    let (mut view, first) = with_boxes();
    assert!(view.select_all());
    let own: Vec<usize> = (first..first + 3).collect();
    assert_eq!(view.selection(), &Selection::Shapes(own));
    // Again: nothing changes.
    assert!(!view.select_all());
    // With a caret in text, it is the text that is selected.
    view.select_shape(first);
    view.type_text("A");
    assert!(view.is_editing_text());
    assert!(view.select_all());
    assert!(view.is_editing_text());
}

#[test]
fn dragging_one_of_several_moves_them_all_in_one_step() {
    let (mut view, first) = with_boxes();
    view.select_shapes(&[first, first + 1]);
    let before = frames(&view);
    let depth = view.depth();
    let (x0, y0) = center(&view, first);
    let (x1, y1) = at(&view, 1_500_000 + 400_000, 1_250_000 + 300_000);
    view.press(x0, y0, false, 1);
    assert!(view.drag(x1, y1, false));
    view.release();
    let after = frames(&view);
    assert_eq!(after[first].x - before[first].x, 400_000);
    assert_eq!(after[first + 1].x - before[first + 1].x, 400_000);
    assert_eq!(after[first + 1].y - before[first + 1].y, 300_000);
    assert_eq!(after[first + 2], before[first + 2]);
    assert_eq!(view.depth(), depth + 1);
    assert_eq!(view.selection(), &Selection::Shapes(vec![first, first + 1]));
    assert!(view.undo());
    assert_eq!(frames(&view), before);
    assert_eq!(view.selection(), &Selection::Shapes(vec![first, first + 1]));
    assert!(view.redo());
    assert_eq!(frames(&view), after);
}

#[test]
fn a_click_on_one_of_several_selects_it_alone() {
    let (mut view, first) = with_boxes();
    view.select_shapes(&[first, first + 1]);
    let (x, y) = center(&view, first + 1);
    view.press(x, y, false, 1);
    assert_eq!(view.selection(), &Selection::Shapes(vec![first, first + 1]));
    view.release();
    assert_eq!(view.selection(), &Selection::Shape(first + 1));
}

#[test]
fn nudge_delete_duplicate_and_order_act_on_all_selected() {
    let (mut view, first) = with_boxes();
    view.select_shapes(&[first, first + 2]);
    let before = frames(&view);
    assert!(view.nudge(10_000, -20_000));
    let moved = frames(&view);
    assert_eq!(moved[first].x, before[first].x + 10_000);
    assert_eq!(moved[first + 2].y, before[first + 2].y - 20_000);
    assert_eq!(moved[first + 1], before[first + 1]);

    // Duplicates follow the originals and are selected.
    assert!(view.duplicate_shape());
    assert_eq!(
        view.selection(),
        &Selection::Shapes(vec![first + 3, first + 4])
    );
    let shapes = &view.presentation().slides[view.current()].shapes;
    assert_eq!(shapes[first + 3].frame.x, moved[first].x + 228_600);
    assert_eq!(shapes[first + 4].frame.x, moved[first + 2].x + 228_600);

    // To the back: relative order kept, behind the others.
    assert!(view.order_shape(false));
    let shapes = &view.presentation().slides[view.current()].shapes;
    assert_eq!(shapes[first].frame.x, moved[first].x + 228_600);
    assert_eq!(shapes[first + 1].frame.x, moved[first + 2].x + 228_600);
    assert_eq!(view.selection(), &Selection::Shapes(vec![first, first + 1]));
    // To the front again.
    assert!(view.order_shape(true));
    let count = view.presentation().slides[view.current()].shapes.len();
    assert_eq!(
        view.selection(),
        &Selection::Shapes(vec![count - 2, count - 1])
    );
    assert!(!view.order_shape(true), "already in front");

    assert!(view.delete_shape());
    assert_eq!(view.selection(), &Selection::None);
    assert_eq!(
        view.presentation().slides[view.current()].shapes.len(),
        count - 2
    );
    assert!(view.undo());
    assert_eq!(
        view.presentation().slides[view.current()].shapes.len(),
        count
    );
    assert_eq!(
        view.selection(),
        &Selection::Shapes(vec![count - 2, count - 1])
    );
}

#[test]
fn aligning_one_shape_goes_to_the_slide_and_several_to_their_box() {
    let (mut view, first) = with_boxes();
    let (w, h) = view.presentation().size;
    view.select_shapes(&[first + 1]);
    assert!(view.can_align());
    assert!(view.align(AlignEdge::Center));
    let f = frames(&view)[first + 1];
    assert_eq!(f.x * 2 + f.width, w);
    assert!(view.align(AlignEdge::Bottom));
    let f = frames(&view)[first + 1];
    assert_eq!(f.y + f.height, h);
    assert!(!view.align(AlignEdge::Bottom), "nothing moves");

    view.select_shapes(&[first, first + 1, first + 2]);
    let before = frames(&view);
    assert!(view.align(AlignEdge::Left));
    let after = frames(&view);
    let left = before[first..].iter().map(|f| f.x).min().unwrap();
    assert!(after[first..].iter().all(|f| f.x == left));
    assert_eq!(after[first].y, before[first].y);
    assert!(view.undo());
    assert_eq!(frames(&view), before);
    // Middle and right.
    assert!(view.align(AlignEdge::Middle));
    let m = frames(&view);
    let centres: Vec<i64> = m[first..].iter().map(|f| f.y * 2 + f.height).collect();
    assert!(centres.windows(2).all(|c| c[0] == c[1]));
    assert!(view.align(AlignEdge::Right));
    let r = frames(&view);
    let right = r[first..].iter().map(|f| f.x + f.width).max().unwrap();
    assert!(r[first..].iter().all(|f| f.x + f.width == right));
}

#[test]
fn a_turned_shape_aligns_by_the_box_it_is_drawn_in() {
    let (mut view, first) = with_boxes();
    let index = view.current();
    // A wide bar turned a quarter: drawn as a tall one.
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
        slide.shapes[first].frame = Frame::new(3_000_000, 3_000_000, 2_000_000, 400_000);
        slide.shapes[first].rotation = 90.0;
    }
    view.select_shapes(&[first, first + 2]);
    assert!(view.align(AlignEdge::Top));
    let shapes = &view.presentation().slides[view.current()].shapes;
    // The turned bar's drawn top is 3_200_000 - 1_000_000.
    let (_, top, _, _) = multi::drawn_bounds(&shapes[first]);
    let (_, top2, _, _) = multi::drawn_bounds(&shapes[first + 2]);
    assert!((top - top2).abs() <= 1.0);
}

#[test]
fn distribute_spaces_three_evenly_and_refuses_fewer() {
    let (mut view, first) = with_boxes();
    view.select_shapes(&[first, first + 1, first + 2]);
    assert!(view.can_distribute());
    assert!(view.distribute(true));
    let f = frames(&view);
    let gap1 = f[first + 1].x - (f[first].x + f[first].width);
    let gap2 = f[first + 2].x - (f[first + 1].x + f[first + 1].width);
    assert!((gap1 - gap2).abs() <= 1, "{gap1} {gap2}");
    // The outer two stay.
    assert_eq!(f[first].x, 1_000_000);
    assert_eq!(f[first + 2].x, 7_000_000);
    assert!(!view.distribute(true), "already even");
    assert!(view.distribute(false));
    let f = frames(&view);
    let gap1 = f[first + 1].y - (f[first].y + f[first].height);
    let gap2 = f[first + 2].y - (f[first + 1].y + f[first + 1].height);
    assert!((gap1 - gap2).abs() <= 1);

    // Fewer than three: refused, for both axes.
    view.select_shapes(&[first, first + 1]);
    assert!(!view.can_distribute());
    assert!(!view.distribute(true));
    assert!(!view.distribute(false));
    view.select_shapes(&[first]);
    assert!(!view.can_distribute());
}

fn picture() -> Shape {
    let mut shape = Shape::new(
        Frame::new(500_000, 500_000, 800_000, 600_000),
        Geometry::Rect,
        Role::Picture,
    );
    shape.picture = Some(Picture {
        image: Arc::from(vec![0x89, b'P', b'N', b'G', 1, 2, 3]),
        crop: [0.0; 4],
        ..Default::default()
    });
    shape
}

#[test]
fn copied_shapes_paste_shifted_on_their_slide_and_in_place_on_another() {
    let (mut view, first) = with_boxes();
    view.select_shapes(&[first, first + 1]);
    assert!(view.can_copy_shapes());
    let clip = view.copy_shapes(false).unwrap();
    assert_eq!(clip.shapes.len(), 2);
    let original = frames(&view);
    assert!(view.can_paste_shapes(&clip));
    let out = view.paste_shapes(&clip);
    assert_eq!((out.pasted, out.left_out), (2, 0));
    let f = frames(&view);
    assert_eq!(f[first + 3].x, original[first].x + 228_600);
    assert_eq!(f[first + 4].y, original[first + 1].y + 228_600);
    assert_eq!(
        view.selection(),
        &Selection::Shapes(vec![first + 3, first + 4])
    );
    // A further paste shifts more.
    view.paste_shapes(&clip);
    let f = frames(&view);
    assert_eq!(f[first + 5].x, original[first].x + 2 * 228_600);
    // One undo takes one paste away.
    assert!(view.undo());
    assert_eq!(
        view.presentation().slides[view.current()].shapes.len(),
        first + 5
    );
    // Another slide: the same place.
    assert!(view.add_slide(4));
    let out = view.paste_shapes(&clip);
    assert_eq!(out.pasted, 2);
    let f = frames(&view);
    assert_eq!(f[first], original[first]);
    assert_eq!(f[first + 1], original[first + 1]);
}

#[test]
fn a_paste_on_another_slide_steps_aside_from_a_shape_at_its_corner() {
    use aster_slides::place::STEP;
    let (mut view, first) = with_boxes();
    view.select_shapes(&[first, first + 1]);
    let clip = view.copy_shapes(false).unwrap();
    let original = frames(&view);
    assert!(view.add_slide(4));
    // A free slide: the same place; the second paste finds its corners taken
    // and both copies step together, their places to each other kept.
    view.paste_shapes(&clip);
    view.paste_shapes(&clip);
    let f = frames(&view);
    assert_eq!(f[first], original[first]);
    assert_eq!(f[first + 1], original[first + 1]);
    assert_eq!(f[first + 2].x, original[first].x + STEP);
    assert_eq!(f[first + 2].y, original[first].y + STEP);
    assert_eq!(
        f[first + 3].x - f[first + 2].x,
        original[first + 1].x - original[first].x
    );
    assert_eq!(
        f[first + 3].y - f[first + 2].y,
        original[first + 1].y - original[first].y
    );
    // One undo takes both away.
    assert!(view.undo());
    assert_eq!(frames(&view).len(), first + 2);
}

#[test]
fn a_grouped_paste_on_another_slide_steps_aside_too() {
    use aster_slides::place::STEP;
    let (mut view, first) = with_boxes();
    view.select_shapes(&[first, first + 1]);
    assert!(view.group());
    let clip = view.copy_shapes(false).unwrap();
    assert!(!clip.groups.is_empty());
    assert!(view.add_slide(4));
    view.paste_shapes(&clip);
    let before = frames(&view);
    view.paste_shapes(&clip);
    let after = frames(&view);
    assert_eq!(after.len(), before.len() * 2 - first);
    assert_eq!(after[before.len()].x, before[first].x + STEP);
    assert_eq!(after[before.len()].y, before[first].y + STEP);
}

#[test]
fn a_cut_leaves_the_slide_and_pastes_back_in_place() {
    let (mut view, first) = with_boxes();
    view.select_shapes(&[first + 1]);
    let before = frames(&view);
    let clip = view.copy_shapes(true).unwrap();
    assert_eq!(frames(&view).len(), before.len() - 1);
    view.paste_shapes(&clip);
    let after = frames(&view);
    assert_eq!(after.last(), Some(&before[first + 1]));
    // One step each.
    assert!(view.undo());
    assert!(view.undo());
    assert_eq!(frames(&view), before);
}

#[test]
fn pasting_somewhere_else_leaves_out_what_cannot_be_written_and_counts_it() {
    let (mut view, first) = with_boxes();
    let index = view.current();
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
        slide.shapes.push(picture());
        slide.shapes.push(Shape::new(
            Frame::new(0, 0, 1000, 1000),
            Geometry::Rect,
            Role::Chart,
        ));
    }
    view.select_shapes(&[first, first + 3, first + 4]);
    let clip = view.copy_shapes(false).unwrap();
    assert_eq!(clip.shapes.len(), 3);
    assert!(view.add_slide(4));
    let out = view.paste_shapes(&clip);
    assert_eq!((out.pasted, out.left_out), (2, 1));
    let slide = &view.presentation().slides[view.current()];
    assert_eq!(slide.shapes.len(), 2);
    assert!(slide.shapes.iter().all(|s| s.source.is_none()));
    assert!(slide.shapes.iter().any(|s| s.role == Role::Picture));
    // Nothing writable: nothing changes and nothing is added to the history.
    view.select_shapes(&[]);
    let chart_only = aster_slides::clip::ShapeClip::new(
        vec![Shape::new(
            Frame::new(0, 0, 10, 10),
            Geometry::Rect,
            Role::Chart,
        )],
        view.clip_id(),
        "x".into(),
        view.presentation().size,
    );
    let depth = view.depth();
    let out = view.paste_shapes(&chart_only);
    assert_eq!((out.pasted, out.left_out), (0, 1));
    assert_eq!(view.depth(), depth);
}

#[test]
fn a_clip_of_another_presentation_pastes_as_new_shapes() {
    let (mut one, first) = with_boxes();
    one.select_shapes(&[first]);
    let clip = one.copy_shapes(false).unwrap();
    let mut other = view();
    let out = other.paste_shapes(&clip);
    assert_eq!(out.pasted, 1);
    let slide = &other.presentation().slides[other.current()];
    assert!(slide.shapes.last().unwrap().source.is_none());
    assert_eq!(slide.shapes.last().unwrap().frame, clip.shapes[0].frame);
}

#[test]
fn text_copy_stays_for_a_range_and_shapes_copy_for_a_caret_only() {
    let (mut view, first) = with_boxes();
    view.select_shape(first);
    view.type_text("HELLO");
    assert!(view.is_editing_text());
    // A caret, no range: the shape can be copied.
    assert!(view.can_copy_shapes());
    view.select_all();
    assert!(!view.can_copy_shapes(), "a range of text is copied as text");
    assert!(view.copy_shapes(false).is_none());
    assert_eq!(view.copy(false).as_deref(), Some("HELLO"));
}

#[test]
fn slides_are_copied_and_pasted_within_the_presentation() {
    let mut view = view();
    assert!(view.can_copy_slide());
    let clip = view.copy_slide(false).unwrap();
    assert!(view.can_paste_slide(&clip));
    assert!(view.paste_slide(&clip));
    assert_eq!(view.count(), 2);
    assert_eq!(view.current(), 1);
    assert!(view.presentation().slides[1].source.as_ref().unwrap().copy);
    assert!(view.undo());
    assert_eq!(view.count(), 1);
    // Cut and paste.
    let clip = view.copy_slide(true).unwrap();
    assert_eq!(view.count(), 0);
    assert!(view.paste_slide(&clip));
    assert_eq!(view.count(), 1);
    // Into another presentation too, as a new slide on a layout there
    // (see `tests_deck`).
    let mut other = self::view();
    assert!(other.can_paste_slide(&clip));
    assert!(other.paste_slide(&clip));
    assert_eq!(other.count(), 2);
}

#[test]
fn changing_the_layout_moves_matching_placeholders_and_adds_the_missing() {
    let mut view = view();
    // The title slide has a centred title and a subtitle.
    let kinds = |view: &SlideView| -> Vec<(String, Option<u32>)> {
        view.presentation().slides[view.current()]
            .shapes
            .iter()
            .filter_map(|s| s.placeholder.clone())
            .map(|p| (p.kind, p.idx))
            .collect()
    };
    let old = kinds(&view);
    assert!(old.iter().any(|p| p.0 == "ctrTitle"));
    let title_before = view.presentation().slides[0]
        .shapes
        .iter()
        .find(|s| s.placeholder.as_ref().is_some_and(|p| p.kind == "ctrTitle"))
        .unwrap()
        .frame;
    assert_eq!(view.current_layout(), Some(0));
    assert!(!view.can_set_layout(0));
    assert!(view.can_set_layout(1));
    assert!(!view.can_set_layout(99));
    assert!(!view.set_layout(99));
    let depth = view.depth();
    // Type into the title first: a moved text is kept as typed.
    view.select_shape(0);
    view.type_text("A TITLE");
    assert!(view.set_layout(1));
    assert_eq!(view.depth(), depth + 2);
    assert_eq!(view.current_layout(), Some(1));
    assert_eq!(view.selection(), &Selection::None);
    let slide = &view.presentation().slides[0];
    let title = slide
        .shapes
        .iter()
        .find(|s| s.placeholder.as_ref().is_some_and(|p| p.kind == "title"))
        .expect("the centred title became a title");
    assert_eq!(title.text.as_ref().unwrap().plain_text(), "A TITLE");
    let layout_title = view.presentation().layouts[1]
        .slide
        .shapes
        .iter()
        .find(|s| s.placeholder.as_ref().is_some_and(|p| p.kind == "title"))
        .unwrap()
        .frame;
    assert_eq!(
        title.frame, layout_title,
        "an unmoved placeholder takes the new frame"
    );
    assert_ne!(title.frame, title_before);
    // The subtitle became the content placeholder (index 1).
    assert!(
        slide
            .shapes
            .iter()
            .any(|s| s.placeholder.as_ref().is_some_and(|p| p.idx == Some(1)))
    );
    // Undo puts everything back.
    assert!(view.undo());
    assert_eq!(view.current_layout(), Some(0));
    assert_eq!(kinds(&view), old);
    assert!(view.redo());
    assert_eq!(view.current_layout(), Some(1));
    // To a layout with fewer placeholders: the one with text stays, the
    // empty content placeholder goes.
    assert!(view.set_layout(4));
    let slide = &view.presentation().slides[0];
    let left: Vec<_> = slide
        .shapes
        .iter()
        .filter(|s| s.placeholder.is_some())
        .collect();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].text.as_ref().unwrap().plain_text(), "A TITLE");
}

#[test]
fn empty_placeholders_the_new_layout_lacks_are_removed_in_one_step() {
    let mut view = view();
    let before = view.presentation().slides[0].shapes.len();
    assert!(before >= 2);
    let depth = view.depth();
    assert!(view.set_layout(4));
    assert_eq!(view.depth(), depth + 1);
    assert!(
        view.presentation().slides[0]
            .shapes
            .iter()
            .all(|s| s.inherited || s.placeholder.is_none())
    );
    assert!(view.undo());
    assert_eq!(view.presentation().slides[0].shapes.len(), before);
    assert_eq!(view.current_layout(), Some(0));
    assert!(view.redo());
    assert!(
        view.presentation().slides[0]
            .shapes
            .iter()
            .all(|s| s.inherited || s.placeholder.is_none())
    );
}

#[test]
fn a_moved_placeholder_keeps_its_place_when_the_layout_changes() {
    let mut view = view();
    view.select_shape(0);
    assert!(view.nudge(100_000, 50_000));
    let moved = view.presentation().slides[0].shapes[0].frame;
    assert!(view.set_layout(1));
    let slide = &view.presentation().slides[0];
    let title = slide
        .shapes
        .iter()
        .find(|s| s.placeholder.as_ref().is_some_and(|p| p.kind == "title"))
        .unwrap();
    assert_eq!(title.frame, moved);
}

#[test]
fn a_slide_is_hidden_and_shown_with_undo() {
    let mut view = view();
    assert!(view.can_hide());
    assert!(!view.is_hidden());
    assert!(view.set_hidden(true));
    assert!(view.is_hidden());
    assert!(!view.set_hidden(true));
    assert!(view.toggle_hidden());
    assert!(!view.is_hidden());
    assert!(view.undo());
    assert!(view.is_hidden());
    assert!(view.undo());
    assert!(!view.is_hidden());
}

#[test]
fn slide_commands_undo_in_several_steps() {
    let mut view = view();
    assert!(view.add_slide(1));
    assert!(view.add_slide(3));
    assert!(view.duplicate_slide());
    assert_eq!(view.count(), 4);
    assert!(view.move_slide(3, 0));
    assert!(view.set_hidden(true));
    assert!(view.delete_slide());
    let names: Vec<_> = view
        .presentation()
        .slides
        .iter()
        .map(|s| s.layout)
        .collect();
    assert_eq!(names.len(), 3);
    // Undo everything, step by step; the counts go back.
    for expected in [4, 4, 4, 3, 2, 1] {
        assert!(view.undo());
        assert_eq!(view.count(), expected);
    }
    assert!(!view.undo());
    assert_eq!(view.current(), 0);
    for _ in 0..6 {
        assert!(view.redo());
    }
    assert_eq!(view.count(), 3);
    let _ = slide_key;
}

#[test]
fn composing_text_is_committed_before_a_command_acts() {
    let (mut view, first) = with_boxes();
    view.select_shape(first);
    view.type_text("A");
    view.ime(crate::text_surface::ImeEvent::Preedit {
        text: "B".to_owned(),
        cursor: None,
    });
    assert!(view.is_composing());
    assert!(view.toggle_hidden());
    assert!(!view.is_composing());
}
