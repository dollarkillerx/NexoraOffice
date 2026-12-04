//! Seams between the show, the strip's selection and slides pasted into
//! another presentation.

use std::sync::Arc;

use aster_slides::{
    Effect, EffectClass, Fill, LinkKind, Scope, Start, Step, Transition, TransitionKind,
};

use aster_slides::deck::BackgroundFill;

use super::deck::SlideSelect;
use super::*;
use crate::slide_view::{AnimationScope, SlideView};

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn source() -> Vec<u8> {
    aster_ooxml::pptx_save::blank::presentation(&NAMES)
}

fn view_of(bytes: Vec<u8>) -> SlideView {
    let mut view = SlideView::new(Arc::new(aster_ooxml::pptx::read(bytes).unwrap()));
    view.resize(1600, 1000, 1.0);
    view.render();
    view
}

fn deck(n: usize) -> SlideView {
    let mut view = view_of(source());
    for _ in 1..n {
        assert!(view.add_slide(4));
    }
    view.go_to(0);
    view
}

fn entrance(shape: u32) -> Step {
    Step {
        effects: vec![Effect {
            shape,
            paragraphs: None,
            class: EffectClass::Entrance,
            preset: 10,
            subtype: 0,
            start: Start::OnClick,
            delay_ms: 0,
            duration_ms: 500,
            ..Default::default()
        }],
        auto: false,
    }
}

#[test]
fn selected_slides_are_the_scope_of_transitions_and_of_taking_animations_away() {
    let mut view = deck(3);
    // Every slide has a shape with an effect.
    for slide in Arc::make_mut(&mut view.presentation).slides.iter_mut() {
        let mut shape = aster_slides::Shape::new(
            aster_slides::Frame::new(0, 0, 100, 100),
            aster_slides::Geometry::Rect,
            aster_slides::Role::Shape,
        );
        shape.source = Some(aster_slides::ShapeSource {
            id: 50,
            ..Default::default()
        });
        slide.shapes.push(shape);
        slide.animation = vec![entrance(50)];
    }
    view.forget(None);
    view.select_slide(0, SlideSelect::Only);
    view.select_slide(2, SlideSelect::Toggle);
    assert_eq!(view.selected_slides(), vec![0, 2]);

    let fade = Some(Transition::new(TransitionKind::Fade));
    assert!(view.can_set_transition(&fade, Scope::Selected));
    assert!(view.set_transition(fade.clone(), Scope::Selected));
    let has = |view: &SlideView| -> Vec<bool> {
        view.presentation()
            .slides
            .iter()
            .map(|s| s.transition.is_some())
            .collect()
    };
    assert_eq!(has(&view), [true, false, true]);
    assert!(view.undo());
    assert_eq!(has(&view), [false, false, false]);
    assert!(view.redo());
    assert_eq!(has(&view), [true, false, true]);

    view.select_slide(0, SlideSelect::Only);
    view.select_slide(2, SlideSelect::Toggle);
    assert!(view.has_animations(AnimationScope::SelectedSlides));
    assert!(view.remove_animations(AnimationScope::SelectedSlides));
    let animated = |view: &SlideView| -> Vec<bool> {
        view.presentation()
            .slides
            .iter()
            .map(|s| s.has_animations())
            .collect()
    };
    assert_eq!(animated(&view), [false, true, false]);
    assert!(!view.remove_animations(AnimationScope::SelectedSlides));
    assert!(view.undo());
    assert_eq!(animated(&view), [true, true, true]);
    view.select_slide(0, SlideSelect::Only);
    view.select_slide(2, SlideSelect::Toggle);
    assert!(view.remove_animations(AnimationScope::AllSlides));
    assert_eq!(animated(&view), [false, false, false]);
}

/// A slide of one presentation with a gradient background, a transition, an
/// effect, a link to another slide and a link to an address.
fn rich_source() -> SlideView {
    let mut view = deck(3);
    view.go_to(1);
    assert!(view.set_background(BackgroundFill::Gradient {
        stops: vec![(0.0, [255, 0, 0, 255]), (1.0, [0, 0, 255, 255])],
        angle: 45.0,
    }));
    view.go_to(2);
    let png = crate::md_picture::png_bytes(4, 4, [10, 200, 30, 255]);
    assert!(view.set_background(BackgroundFill::Picture(Arc::from(png))));
    view.go_to(1);
    assert!(view.set_transition(Some(Transition::new(TransitionKind::Push)), Scope::Current));
    // A shape with an effect and a link to the third slide.
    let target = view.presentation().slides[2].id;
    assert!(view.insert_shape(NewShape::Rect));
    let shape = view.selection().shape().unwrap();
    assert!(view.set_link(Some(LinkKind::Slide(target)), None));
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[1];
        slide.shapes[shape].source = Some(aster_slides::ShapeSource {
            id: 77,
            ..Default::default()
        });
        slide.animation = vec![entrance(77)];
    }
    view
}

fn copy_slides_1_and_2(view: &mut SlideView) -> aster_slides::clip::SlideClip {
    view.select_slide(1, SlideSelect::Only);
    view.select_slide(2, SlideSelect::Toggle);
    view.copy_slides(false).unwrap()
}

#[test]
fn a_pasted_slide_keeps_its_transition_and_backgrounds_and_drops_links_and_animations() {
    let mut from = rich_source();
    let clip = copy_slides_1_and_2(&mut from);
    let mut other = view_of(source());
    let done = other.paste_slides(&clip);
    assert_eq!((done.pasted, done.left_out), (2, 0));
    let slides = &other.presentation().slides;
    let (a, b) = (&slides[1], &slides[2]);
    assert_eq!(
        a.transition,
        Some(Transition::new(TransitionKind::Push)),
        "the transition comes along"
    );
    assert!(b.transition.is_none());
    assert!(a.animation.is_empty(), "the animations are dropped");
    assert!(matches!(a.background, Some(Fill::Gradient(_))));
    assert!(matches!(b.background, Some(Fill::Picture(_))));
    assert_eq!(a.id, other.presentation().slides[1].id);
    assert_ne!(a.id, 0);
    assert_ne!(a.id, b.id);
    // The link to a slide of the other presentation is gone.
    assert!(
        a.shapes
            .iter()
            .all(|s| !matches!(s.link.as_ref().map(|l| &l.kind), Some(LinkKind::Slide(_))))
    );
    // Saved and read back: both backgrounds and the transition are there.
    let saved = aster_ooxml::pptx_save::save(source(), other.presentation()).unwrap();
    let back = aster_ooxml::pptx::read(saved).unwrap();
    assert_eq!(back.slides.len(), 3);
    assert!(matches!(back.slides[1].background, Some(Fill::Gradient(_))));
    assert!(matches!(back.slides[2].background, Some(Fill::Picture(_))));
    assert_eq!(
        back.slides[1].transition,
        Some(Transition::new(TransitionKind::Push))
    );
    assert!(back.slides[1].animation.is_empty());
    // The first slide, untouched, did not change.
    assert_eq!(back.slides[0].shapes.len(), slides[0].shapes.len());
}
