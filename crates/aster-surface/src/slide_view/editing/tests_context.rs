//! Tests of the queries behind the window's context menu: what a right click
//! selects, why a selection cannot be grouped, entering a shape to type, and
//! whether a pointer in the show is over a link.

use std::sync::Arc;

use aster_slides::{Fill, Frame, Geometry, Link, LinkKind, Role, Shape, ShapeSource};

use super::*;
use crate::slide_view::SlideView;

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn boxed(id: u32, x: i64, link: Option<LinkKind>) -> Shape {
    let mut shape = Shape::new(
        Frame::new(x, 1_000_000, 900_000, 900_000),
        Geometry::Rect,
        Role::Shape,
    );
    shape.fill = Some(Fill::Solid([0, 0, 255, 255]));
    shape.link = link.map(Link::new);
    shape.source = Some(ShapeSource {
        id,
        ..Default::default()
    });
    shape
}

/// A blank slide with three boxes at 1, 3 and 5 million EMU; the first has
/// an address, the second a link the program does not follow.
fn view() -> SlideView {
    let mut view = SlideView::new(Arc::new(
        aster_ooxml::pptx::read(aster_ooxml::pptx_save::blank::presentation(&NAMES)).unwrap(),
    ));
    view.resize(1600, 1000, 1.0);
    assert!(view.add_slide(4));
    let index = view.current();
    let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
    slide.shapes.push(boxed(
        100,
        1_000_000,
        Some(LinkKind::address("https://example.com/a").unwrap()),
    ));
    slide.shapes.push(boxed(
        101,
        3_000_000,
        Some(LinkKind::Other("file:///x".into())),
    ));
    slide.shapes.push(boxed(102, 5_000_000, None));
    view.forget(None);
    view.render();
    view
}

fn at(view: &SlideView, x: i64, y: i64) -> (f64, f64) {
    let page = view.page_rect();
    let per = page.width() / view.presentation.size.0 as f64;
    (page.x0 + x as f64 * per, page.y0 + y as f64 * per)
}

/// The middle of box `n` (0, 1 or 2) and the index of its shape.
fn middle(view: &SlideView, n: i64) -> (f64, f64, usize) {
    let (x, y) = at(view, 1_000_000 + 2_000_000 * n + 450_000, 1_450_000);
    let slide = &view.presentation.slides[view.current()];
    (x, y, slide.shapes.len() - 3 + n as usize)
}

#[test]
fn a_right_click_on_a_shape_selects_it() {
    let mut view = view();
    let (x, y, shape) = middle(&view, 1);
    assert_eq!(view.context_press(x, y), Some(ContextHit::Shape(shape)));
    assert_eq!(view.selection().shape(), Some(shape));
    // On another one it moves the selection.
    let (x, y, other) = middle(&view, 2);
    assert_eq!(view.context_press(x, y), Some(ContextHit::Shape(other)));
    assert_eq!(view.selection().shape(), Some(other));
}

#[test]
fn a_right_click_inside_a_selection_keeps_it() {
    let mut view = view();
    let (x, y, a) = middle(&view, 0);
    let (_, _, b) = middle(&view, 2);
    view.select_shapes(&[a, b]);
    assert!(matches!(
        view.context_press(x, y),
        Some(ContextHit::Shape(_))
    ));
    let mut selected = view.selection().shapes();
    selected.sort_unstable();
    assert_eq!(selected, vec![a, b]);
}

#[test]
fn a_right_click_on_the_empty_slide_selects_nothing() {
    let mut view = view();
    let (_, _, shape) = middle(&view, 0);
    view.select_shape(shape);
    let (ex, ey) = at(&view, 8_000_000, 5_500_000);
    assert_eq!(view.context_press(ex, ey), Some(ContextHit::Slide));
    assert_eq!(*view.selection(), Selection::None);
}

#[test]
fn a_right_click_on_a_thumbnail_selects_the_slide_and_takes_the_strip() {
    let mut view = view();
    assert!(view.add_slide(4));
    view.go_to(1);
    let y = (0..1000)
        .map(f64::from)
        .find(|y| view.thumb_at(40.0, *y) == Some(0))
        .expect("a thumbnail of the first slide");
    assert_eq!(
        view.context_press(40.0, y),
        Some(ContextHit::Strip(Some(0)))
    );
    assert!(view.strip_has_focus());
    assert_eq!(view.current(), 0);
}

#[test]
fn nothing_is_selected_by_a_right_click_in_a_show() {
    let mut view = view();
    view.start_show();
    view.show_tick(0);
    let (x, y, _) = middle(&view, 0);
    assert_eq!(view.context_press(x, y), None);
}

#[test]
fn group_refusal_names_the_reason() {
    let mut view = view();
    let (_, _, a) = middle(&view, 0);
    let (_, _, b) = middle(&view, 1);
    // One object, or two that can be grouped: no reason.
    view.select_shape(a);
    assert_eq!(view.group_refusal(), None);
    view.select_shapes(&[a, b]);
    assert!(view.can_group());
    assert_eq!(view.group_refusal(), None);
    // A placeholder of the layout is among them.
    assert!(view.add_slide(0));
    let index = view.current();
    let title = view.presentation.slides[index]
        .shapes
        .iter()
        .position(|s| s.placeholder.is_some())
        .expect("a placeholder on a title slide");
    Arc::make_mut(&mut view.presentation).slides[index]
        .shapes
        .push(boxed(200, 1_000_000, None));
    view.forget(None);
    let last = view.presentation.slides[index].shapes.len() - 1;
    view.select_shapes(&[title, last]);
    assert!(!view.can_group());
    assert_eq!(view.group_refusal(), Some(GroupRefusal::Placeholder));
}

#[test]
fn a_selected_shape_can_be_entered_to_type() {
    let mut view = view();
    assert!(!view.can_begin_text());
    assert!(!view.begin_text());
    let (_, _, a) = middle(&view, 0);
    view.select_shape(a);
    assert!(view.can_begin_text());
    assert!(view.begin_text());
    assert!(view.is_editing_text());
    // While typing, a second Edit Text is not offered.
    assert!(!view.can_begin_text());
}

#[test]
fn the_show_pointer_is_over_a_link_only_where_a_click_follows_it() {
    let mut view = view();
    let (x, y, _) = middle(&view, 0);
    // Not in the editor.
    assert!(!view.show_link_hover(x, y));
    view.start_show();
    view.show_tick(0);
    // The show draws the slide in its own page.
    let (x, y, _) = middle(&view, 0);
    assert!(view.show_link_hover(x, y));
    // A link the program does not follow, a shape without one, the page.
    let (x1, y1, _) = middle(&view, 1);
    assert!(!view.show_link_hover(x1, y1));
    let (x2, y2, _) = middle(&view, 2);
    assert!(!view.show_link_hover(x2, y2));
    let (ex, ey) = at(&view, 8_000_000, 5_500_000);
    assert!(!view.show_link_hover(ex, ey));
}
