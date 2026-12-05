//! The preview of effects plays them one after another.

use std::sync::Arc;

use aster_slides::{
    Effect, EffectClass, Fill, Frame, Geometry, Role, Shape, ShapeSource, Start, Step,
};

use super::*;

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

/// Left, right and a third red box (ids 10, 11, 12), by their middles.
const BOXES: [(i64, i64); 3] = [
    (1_000_000, 2_000_000),
    (4_000_000, 2_000_000),
    (7_000_000, 2_000_000),
];

fn entrance(id: u32, start: Start, delay: u32) -> Effect {
    Effect {
        shape: id,
        class: EffectClass::Entrance,
        preset: 10,
        start,
        delay_ms: delay,
        own_delay_ms: delay,
        duration_ms: 500,
        ..Default::default()
    }
}

/// A slide with three red boxes and the effects given as one step each.
fn deck(effects: Vec<Effect>) -> SlideView {
    let bytes = aster_ooxml::pptx_save::blank::presentation(&NAMES);
    let presentation = aster_ooxml::pptx::read(bytes).unwrap();
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(800, 500, 1.0);
    view.go_to(0);
    let slides = &mut Arc::make_mut(&mut view.presentation).slides;
    slides[0].shapes.clear();
    for (i, (x, _)) in BOXES.iter().enumerate() {
        let mut shape = Shape::new(
            Frame::new(x - 500_000, 1_500_000, 1_000_000, 1_000_000),
            Geometry::Rect,
            Role::Shape,
        );
        shape.fill = Some(Fill::Solid([255, 0, 0, 255]));
        shape.source = Some(ShapeSource {
            id: 10 + i as u32,
            ..Default::default()
        });
        slides[0].shapes.push(shape);
    }
    slides[0].animation = effects
        .into_iter()
        .map(|e| Step {
            effects: vec![e],
            auto: false,
        })
        .collect();
    view.forget(None);
    view
}

/// How red the middle of box `n` is: 0 not there, 255 all there.
fn amount(view: &mut SlideView, n: usize) -> i32 {
    let page = view.page_rect();
    let per = page.width() / view.presentation.size.0 as f64;
    let (px, py) = (
        (page.x0 + BOXES[n].0 as f64 * per) as usize,
        (page.y0 + BOXES[n].1 as f64 * per) as usize,
    );
    let width = usize::from(view.width);
    let data = view.render().data_as_u8_slice();
    let at = (py * width + px) * 4;
    255 - i32::from(data[at + 1])
}

fn near(a: i32, b: i32) -> bool {
    (a - b).abs() <= 30
}

#[test]
fn on_click_effects_play_one_after_another() {
    let mut view = deck(vec![
        entrance(10, Start::OnClick, 0),
        entrance(11, Start::OnClick, 0),
    ]);
    assert!(view.preview_effects(&[0, 1]));
    view.show_tick(1000);
    assert_eq!(amount(&mut view, 0), 0, "waiting");
    assert_eq!(amount(&mut view, 1), 0);
    view.show_tick(1250);
    assert!(near(amount(&mut view, 0), 128), "first half way");
    assert_eq!(amount(&mut view, 1), 0, "second not started");
    view.show_tick(1750);
    assert_eq!(amount(&mut view, 0), 255, "first done");
    assert!(near(amount(&mut view, 1), 128), "second half way");
    view.show_tick(2100);
    assert!(view.is_previewing_effects(), "it holds a moment");
    view.show_tick(2600);
    assert!(!view.is_presenting(), "over after the last effect");
}

#[test]
fn after_previous_and_a_delay_count_from_the_end_of_what_came_before() {
    let mut view = deck(vec![
        entrance(10, Start::OnClick, 0),
        entrance(11, Start::AfterPrevious, 250),
    ]);
    assert!(view.preview_effects(&[0, 1]));
    view.show_tick(1000);
    view.show_tick(1600);
    assert_eq!(amount(&mut view, 0), 255);
    assert_eq!(amount(&mut view, 1), 0, "its delay is still running");
    view.show_tick(2000);
    assert!(near(amount(&mut view, 1), 128), "250 after the first ends");
}

#[test]
fn with_previous_starts_together_with_the_one_before() {
    let mut view = deck(vec![
        entrance(10, Start::OnClick, 0),
        entrance(11, Start::WithPrevious, 0),
        entrance(12, Start::OnClick, 0),
    ]);
    assert!(view.preview_effects(&[0, 1, 2]));
    view.show_tick(1000);
    view.show_tick(1250);
    assert!(near(amount(&mut view, 0), 128));
    assert!(near(amount(&mut view, 1), 128), "together");
    assert_eq!(amount(&mut view, 2), 0, "the next click waits");
    view.show_tick(1750);
    assert_eq!(amount(&mut view, 1), 255);
    assert!(near(amount(&mut view, 2), 128));
}

#[test]
fn one_selected_row_plays_alone_and_the_others_stay_as_in_the_editor() {
    let mut view = deck(vec![
        entrance(10, Start::OnClick, 0),
        entrance(11, Start::OnClick, 0),
    ]);
    assert!(view.preview_effects(&[1]));
    view.show_tick(1000);
    view.show_tick(1250);
    assert_eq!(amount(&mut view, 0), 255, "not previewed: as in the editor");
    assert!(near(amount(&mut view, 1), 128), "plays at once");
    view.show_tick(1600);
    assert_eq!(amount(&mut view, 1), 255);
    view.show_tick(2200);
    assert!(!view.is_presenting());
}

#[test]
fn a_shape_that_exits_later_is_there_until_its_turn() {
    let exit = Effect {
        class: EffectClass::Exit,
        ..entrance(10, Start::OnClick, 0)
    };
    let mut view = deck(vec![entrance(11, Start::OnClick, 0), exit]);
    assert!(view.preview_effects(&[0, 1]));
    view.show_tick(1000);
    assert_eq!(amount(&mut view, 0), 255, "visible until its turn");
    view.show_tick(1750);
    assert!(near(amount(&mut view, 0), 128), "going out");
    view.show_tick(2100);
    assert_eq!(amount(&mut view, 0), 0);
}
