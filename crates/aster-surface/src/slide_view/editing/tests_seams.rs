//! Tests of the seams between groups and the commands of the other parts of
//! Slides batch 3: a selected group counts as its shapes for looks, formats,
//! links, animations and the clipboard.

use std::sync::Arc;

use aster_slides::edit::TextPos;
use aster_slides::{
    Arrow, ArrowKind, ArrowSize, Dash, Fill, Frame, Geometry, LinkKind, Object, Outline, Role,
    Shape, TextBody,
};

use super::*;
use crate::slide_view::{ArrowEnd, FillState, LineStyle, SlideView};

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn text_box(x: i64, y: i64, w: i64, h: i64, text: &str) -> Shape {
    let mut shape = Shape::new(Frame::new(x, y, w, h), Geometry::Rect, Role::Shape);
    shape.fill = Some(Fill::Solid([200, 0, 0, 255]));
    let mut body = TextBody::default();
    body.ensure_paragraph();
    body.insert(TextPos::default(), text);
    shape.text = Some(body);
    shape
}

/// A blank slide with boxes a, b (made into a group, selected), c and d.
/// Returns the view, the index of a and the id of the group.
pub(super) fn with_group() -> (SlideView, usize, u32) {
    let bytes = aster_ooxml::pptx_save::blank::presentation(&NAMES);
    let presentation = aster_ooxml::pptx::read(bytes).unwrap();
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(1600, 1000, 1.0);
    view.render();
    assert!(view.add_slide(4));
    let index = view.current();
    let first = view.presentation().slides[index].shapes.len();
    let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
    slide
        .shapes
        .push(text_box(1_000_000, 1_000_000, 1_000_000, 500_000, "aa"));
    slide
        .shapes
        .push(text_box(3_000_000, 2_000_000, 1_500_000, 800_000, "bb"));
    slide
        .shapes
        .push(text_box(7_000_000, 4_000_000, 500_000, 500_000, "cc"));
    slide
        .shapes
        .push(text_box(5_000_000, 1_000_000, 1_000_000, 1_000_000, "dd"));
    view.forget(None);
    view.render();
    view.select_shapes(&[first, first + 1]);
    assert!(view.group());
    let id = view.presentation().slides[index].groups[0].id;
    assert_eq!(view.selected_groups(), vec![id]);
    (view, first, id)
}

pub(super) fn shapes(view: &SlideView) -> &[Shape] {
    &view.presentation().slides[view.current()].shapes
}

#[test]
fn fill_outline_gradient_and_transparency_reach_the_shapes_of_a_group() {
    let (mut view, a, _) = with_group();
    assert!(view.can_set_fill());
    assert_eq!(
        view.shape_fill(),
        Some(FillState::Solid([200, 0, 0, 255])),
        "the group counts as its shapes"
    );
    assert!(view.set_shape_fill(Some([0, 0, 255, 255])));
    for i in [a, a + 1] {
        assert_eq!(shapes(&view)[i].fill, Some(Fill::Solid([0, 0, 255, 255])));
    }
    assert_eq!(
        shapes(&view)[a + 2].fill,
        Some(Fill::Solid([200, 0, 0, 255]))
    );
    let line = LineStyle {
        color: [1, 2, 3, 255],
        width: 3.0,
        dash: Dash::Dash,
    };
    assert!(view.can_set_line() && view.set_shape_line(Some(line)));
    assert_eq!(view.shape_line(), Some(Some(line)));
    assert!(view.can_set_gradient());
    assert!(view.set_gradient(&[(0.0, [255, 0, 0, 255]), (1.0, [0, 0, 255, 255])], 90.0));
    for i in [a, a + 1] {
        assert!(matches!(shapes(&view)[i].fill, Some(Fill::Gradient(_))));
    }
    assert!(view.can_set_fill_alpha() && view.set_fill_alpha(50.0));
    assert!(view.can_set_line_alpha() && view.set_line_alpha(40.0));
    assert!(view.set_shape_fill(None));
    assert_eq!(shapes(&view)[a + 1].fill, None);
    assert!(view.undo());
}

#[test]
fn arrow_ends_and_sizes_reach_the_lines_of_a_group() {
    let (mut view, a, id) = with_group();
    let index = view.current();
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
        slide.shapes[a + 1].geometry = Geometry::Line;
        slide.shapes[a + 1].fill = None;
        slide.shapes[a + 1].text = None;
        slide.shapes[a + 1].line = Some(Outline::default());
    }
    view.select_objects(&[Object::Group(id)]);
    assert!(view.can_set_line_ends());
    let arrow = Arrow {
        kind: ArrowKind::Triangle,
        width: ArrowSize::Medium,
        length: ArrowSize::Medium,
    };
    assert!(view.set_line_ends(None, Some(arrow)));
    assert!(view.can_set_arrow_size());
    assert!(view.set_arrow_size(ArrowEnd::Both, ArrowSize::Large, ArrowSize::Large));
    let end = shapes(&view)[a + 1].line.unwrap().tail.unwrap();
    assert_eq!(end.width, ArrowSize::Large);
}

#[test]
fn text_formats_reach_the_text_of_a_group() {
    let (mut view, a, _) = with_group();
    assert!(view.can_format_text());
    assert_eq!(view.look().map(|l| l.bold), Some(false));
    assert!(view.format(TextFormat::Bold));
    assert_eq!(view.look().map(|l| l.bold), Some(true));
    for i in [a, a + 1] {
        let body = shapes(&view)[i].text.as_ref().unwrap();
        assert!(body.paragraphs[0].runs.iter().all(|r| r.bold));
    }
    let body = shapes(&view)[a + 2].text.as_ref().unwrap();
    assert!(!body.paragraphs[0].runs[0].bold);
    assert!(view.format(TextFormat::Size(30.0)));
    assert!(view.format(TextFormat::Bullets));
    assert!(view.clear_formatting());
}

#[test]
fn a_look_is_copied_from_a_group_and_pasted_onto_one() {
    let (mut view, a, id) = with_group();
    assert!(view.set_gradient(&[(0.0, [255, 0, 0, 255]), (1.0, [0, 0, 255, 255])], 45.0));
    assert!(view.can_copy_look());
    let look = view.copy_look().expect("a group has a look");
    view.select_shapes(&[a + 2]);
    assert!(view.paste_look(&look));
    assert!(matches!(shapes(&view)[a + 2].fill, Some(Fill::Gradient(_))));
    view.select_shapes(&[a + 3]);
    assert!(view.set_shape_fill(Some([9, 9, 9, 255])));
    let plain = view.copy_look().unwrap();
    view.select_objects(&[Object::Group(id)]);
    assert!(view.can_paste_look());
    assert!(view.paste_look(&plain));
    for i in [a, a + 1] {
        assert_eq!(shapes(&view)[i].fill, Some(Fill::Solid([9, 9, 9, 255])));
    }
}

#[test]
fn links_are_set_on_the_shapes_of_a_group() {
    let (mut view, a, _) = with_group();
    assert!(view.can_set_link());
    assert!(view.set_link(Some(LinkKind::Next), None));
    for i in [a, a + 1] {
        assert!(shapes(&view)[i].link.is_some());
    }
    assert!(view.can_remove_link());
    assert!(view.set_link(None, None));
    assert!(shapes(&view)[a].link.is_none());
}

#[test]
fn adjust_stays_refused_for_a_group() {
    let (view, _, _) = with_group();
    assert!(!view.can_adjust());
}

#[test]
fn arranging_and_copying_a_group_work() {
    let (mut view, a, _) = with_group();
    assert!(view.can_align() && view.nudge(1000, 0));
    assert!(view.can_copy_shapes());
    let clip = view.copy_shapes(false).unwrap();
    assert!(view.paste_shapes(&clip).pasted > 0);
    assert!(view.duplicate_shape());
    assert!(view.delete_shape());
    assert!(shapes(&view).len() > a);
}
