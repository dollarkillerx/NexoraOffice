//! Tests of links in the slide show: a plain click follows a link on text or
//! on a shape through the show's own state machine, a click elsewhere is the
//! next step.

use std::sync::Arc;

use aster_slides::edit::TextPos;
use aster_slides::{
    Effect, EffectClass, Fill, Frame, Geometry, Link, LinkKind, Role, Shape, ShapeSource, Start,
    Step,
};

use super::*;
use crate::slide_view::SlideView;
use crate::slide_view::show::{Blank, ShowClick, ShowMove};

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

/// A box at `x` (EMU) that carries `link`.
fn linked_box(id: u32, x: i64, link: Option<LinkKind>) -> Shape {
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

/// The pixel of a point of the slide (EMU), in the view's page.
fn at(view: &SlideView, x: i64, y: i64) -> (f64, f64) {
    let page = view.page_rect();
    let per = page.width() / view.presentation.size.0 as f64;
    (page.x0 + x as f64 * per, page.y0 + y as f64 * per)
}

fn blank_view() -> SlideView {
    let mut view = SlideView::new(Arc::new(
        aster_ooxml::pptx::read(aster_ooxml::pptx_save::blank::presentation(&NAMES)).unwrap(),
    ));
    view.resize(1600, 1000, 1.0);
    view.render();
    view
}

/// Five slides; slide 2 is hidden. Slide 0 has boxes: 0 address, 1 slide 3
/// (the hidden one, index 2), 2 next, 3 previous, 4 first, 5 last, 6 end
/// show, 7 a file, 8 no link.
fn deck() -> SlideView {
    let mut view = blank_view();
    for _ in 0..4 {
        view.add_slide(4);
    }
    view.go_to(2);
    assert!(view.set_hidden(true));
    view.go_to(0);
    let ids: Vec<u64> = view.presentation.slides.iter().map(|s| s.id).collect();
    let kinds = [
        Some(LinkKind::address("https://example.com/a").unwrap()),
        Some(LinkKind::Slide(ids[2])),
        Some(LinkKind::Next),
        Some(LinkKind::Previous),
        Some(LinkKind::First),
        Some(LinkKind::Last),
        Some(LinkKind::EndShow),
        Some(LinkKind::Other("file:///x".into())),
        None,
    ];
    let slides = &mut Arc::make_mut(&mut view.presentation).slides;
    for (i, kind) in kinds.into_iter().enumerate() {
        for slide in slides.iter_mut() {
            slide.shapes.push(linked_box(
                100 + i as u32,
                500_000 + 1_000_000 * i as i64,
                kind.clone(),
            ));
        }
    }
    view.forget(None);
    view
}

fn click_box(view: &mut SlideView, n: i64) -> ShowClick {
    let (x, y) = at(view, 500_000 + 1_000_000 * n + 450_000, 1_450_000);
    view.show_click(x, y)
}

fn show_at(view: &mut SlideView, index: usize) {
    if view.is_presenting() {
        view.end_show();
    }
    view.go_to(index);
    view.start_show();
    view.show_tick(0);
}

#[test]
fn a_click_on_a_linked_shape_follows_it() {
    let mut view = deck();
    show_at(&mut view, 0);
    assert_eq!(
        click_box(&mut view, 0),
        ShowClick::Open("https://example.com/a".into())
    );
    assert_eq!(view.current(), 0);
    // A link to a hidden slide goes there.
    assert_eq!(
        click_box(&mut view, 1),
        ShowClick::Moved(ShowMove::Slide(2))
    );
    assert_eq!(view.current(), 2);
    assert!(view.is_presenting());
}

#[test]
fn next_previous_first_last_and_end_go_through_the_show() {
    let mut view = deck();
    show_at(&mut view, 1);
    // Next from slide 1 skips the hidden slide 2.
    assert_eq!(
        click_box(&mut view, 2),
        ShowClick::Moved(ShowMove::Slide(3))
    );
    // Previous from slide 3 skips it too.
    assert_eq!(
        click_box(&mut view, 3),
        ShowClick::Moved(ShowMove::Slide(1))
    );
    assert_eq!(
        click_box(&mut view, 5),
        ShowClick::Moved(ShowMove::Slide(4))
    );
    assert_eq!(
        click_box(&mut view, 4),
        ShowClick::Moved(ShowMove::Slide(0))
    );
    // Previous on the first slide stays where it is.
    assert_eq!(click_box(&mut view, 3), ShowClick::Moved(ShowMove::Nothing));
    assert_eq!(view.current(), 0);
    assert_eq!(click_box(&mut view, 6), ShowClick::Moved(ShowMove::Ended));
    assert!(!view.is_presenting());
}

#[test]
fn next_on_the_last_slide_ends_or_shows_the_end_screen() {
    let mut view = deck();
    show_at(&mut view, 4);
    view.set_show_end_screen(true);
    assert_eq!(
        click_box(&mut view, 2),
        ShowClick::Moved(ShowMove::EndScreen)
    );
    assert!(view.show_ended());
    assert!(view.is_presenting());
    // A click on the end screen is the next step: it ends the show.
    let (x, y) = at(&view, 100, 100);
    assert_eq!(view.show_click(x, y), ShowClick::Moved(ShowMove::Ended));

    view.set_show_end_screen(false);
    show_at(&mut view, 4);
    assert_eq!(click_box(&mut view, 2), ShowClick::Moved(ShowMove::Ended));
    assert!(!view.is_presenting());
}

#[test]
fn a_click_elsewhere_is_the_next_step_and_a_file_link_does_nothing() {
    let mut view = deck();
    show_at(&mut view, 0);
    // A file link is not followed and does not advance.
    assert_eq!(click_box(&mut view, 7), ShowClick::Ignored);
    assert_eq!(view.current(), 0);
    // A shape without a link and empty ground are the next step.
    assert_eq!(
        click_box(&mut view, 8),
        ShowClick::Moved(ShowMove::Slide(1))
    );
    show_at(&mut view, 0);
    let (x, y) = at(&view, 100_000, 5_000_000);
    assert_eq!(view.show_click(x, y), ShowClick::Moved(ShowMove::Slide(1)));
}

#[test]
fn a_link_on_a_shape_that_has_not_come_in_is_not_there() {
    let mut view = deck();
    // Box 0 (id 100) comes in on the first click.
    Arc::make_mut(&mut view.presentation).slides[0].animation = vec![Step {
        effects: vec![Effect {
            shape: 100,
            paragraphs: None,
            class: EffectClass::Entrance,
            preset: 10,
            subtype: 0,
            start: Start::OnClick,
            delay_ms: 0,
            duration_ms: 0,
            ..Default::default()
        }],
        auto: false,
    }];
    view.forget(None);
    show_at(&mut view, 0);
    // Not shown yet: the click is the step that brings it in, not the link.
    assert_eq!(click_box(&mut view, 0), ShowClick::Moved(ShowMove::Stepped));
    assert_eq!(
        click_box(&mut view, 0),
        ShowClick::Open("https://example.com/a".into())
    );
}

#[test]
fn a_blank_screen_comes_back_before_a_link_is_followed() {
    let mut view = deck();
    show_at(&mut view, 0);
    view.show_set_blank(Some(Blank::Black));
    assert_eq!(click_box(&mut view, 2), ShowClick::Moved(ShowMove::Stepped));
    assert_eq!(view.current(), 0);
    assert_eq!(
        click_box(&mut view, 2),
        ShowClick::Moved(ShowMove::Slide(1))
    );
}

#[test]
fn a_click_on_linked_text_follows_it() {
    let mut view = blank_view();
    view.add_slide(4);
    view.add_slide(4);
    view.go_to(0);
    assert!(view.insert_shape(NewShape::TextBox));
    assert!(view.type_text("see the site now"));
    let shape = view.selection().shape().expect("a shape");
    view.selection = Selection::Text {
        shape,
        cell: None,
        anchor: TextPos::new(0, 8),
        caret: TextPos::new(0, 12),
    };
    let target = view.presentation.slides[2].id;
    assert!(view.set_link(Some(LinkKind::Slide(target)), None));
    let point = |view: &mut SlideView, offset: usize| {
        let laid = view.text_layout(shape, None).unwrap();
        let presentation = view.presentation.clone();
        let found = &presentation.slides[0].shapes[shape];
        let (rect, _) = view.placed(found);
        let (x, top, height) = SlideView::caret_box(&laid.paras[0], offset);
        let (next, _, _) = SlideView::caret_box(&laid.paras[0], offset + 1);
        (rect.x0 + (x + next) / 2.0, rect.y0 + top + height / 2.0)
    };
    show_at(&mut view, 0);
    // The page is laid out differently in the show: ask there.
    let on_link = point(&mut view, 9);
    let off_link = point(&mut view, 1);
    assert_eq!(
        view.show_click(off_link.0, off_link.1),
        ShowClick::Moved(ShowMove::Slide(1))
    );
    show_at(&mut view, 0);
    assert_eq!(
        view.show_click(on_link.0, on_link.1),
        ShowClick::Moved(ShowMove::Slide(2))
    );
    // The show changed nothing: one undo is still the link.
    view.end_show();
    assert!(view.undo());
}
