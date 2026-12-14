//! A slide entered backwards is drawn with every step finished.

use std::sync::Arc;

use aster_slides::behave::{Behaviour, BehaviourKind, PathCmd, Timing};
use aster_slides::{
    Effect, EffectClass, Fill, Frame, Geometry, ParaSource, Role, Shape, ShapeSource, Start, Step,
    TextBody,
};

use super::*;
use crate::slide_view::ShowNext;

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn click(class: EffectClass, paragraph: Option<u32>) -> Effect {
    Effect {
        shape: 10,
        paragraphs: paragraph.map(|p| (p, p)),
        class,
        preset: 22,
        start: Start::OnClick,
        duration_ms: 500,
        ..Default::default()
    }
}

fn path() -> Effect {
    Effect {
        shape: 10,
        class: EffectClass::Path,
        start: Start::OnClick,
        duration_ms: 1000,
        behaviours: vec![Behaviour {
            timing: Timing {
                duration_ms: 1000,
                ..Default::default()
            },
            kind: BehaviourKind::Motion {
                path: vec![PathCmd::Move((0.0, 0.0)), PathCmd::Line((0.25, 0.0))],
            },
        }],
        ..Default::default()
    }
}

/// Two slides; the first has a shape (id 10; with three paragraphs when
/// `text`) and one step for each effect.
fn deck(effects: Vec<Effect>, text: bool) -> SlideView {
    let bytes = aster_ooxml::pptx_save::blank::presentation(&NAMES);
    let presentation = aster_ooxml::pptx::read(bytes).unwrap();
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(800, 500, 1.0);
    view.add_slide(4);
    view.go_to(0);
    let slides = &mut Arc::make_mut(&mut view.presentation).slides;
    let mut shape = Shape::new(
        Frame::new(1_000_000, 1_000_000, 4_000_000, 2_000_000),
        Geometry::Rect,
        Role::Shape,
    );
    shape.fill = Some(Fill::Solid([255, 0, 0, 255]));
    let mut source = ShapeSource {
        id: 10,
        ..Default::default()
    };
    if text {
        let mut body = TextBody::default();
        body.ensure_paragraph();
        let end = body.end();
        body.insert(end, "ONE\nTWO\nTHREE");
        source.paragraphs = body
            .paragraphs
            .iter()
            .map(|p| {
                Arc::new(ParaSource {
                    xml: String::new(),
                    props: String::new(),
                    end: String::new(),
                    original: p.clone(),
                    runs: Vec::new(),
                    own_align: false,
                    own_list: false,
                    own_margin: false,
                    own_indent: false,
                    own_line: false,
                    own_before: false,
                    own_after: false,
                })
            })
            .collect();
        shape.text = Some(body);
    }
    shape.source = Some(source);
    slides[0].shapes.push(shape);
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

fn picture(view: &mut SlideView) -> Vec<u8> {
    view.render().data_as_u8_slice().to_vec()
}

/// The picture after every step, and after going on to the next slide and
/// back; Left then takes the last step back.
fn check(effects: Vec<Effect>, text: bool) {
    let steps = effects.len();
    let mut view = deck(effects, text);
    view.start_show();
    view.show_tick(1000);
    for _ in 0..steps {
        view.show_next();
    }
    view.show_tick(100_000);
    let forward = picture(&mut view);
    assert_eq!(view.show_next(), ShowMove::Slide(1));
    view.show_tick(100_100);
    assert_eq!(view.show_back(), ShowMove::Slide(0));
    assert_eq!(view.show_status().step, steps);
    assert!(picture(&mut view) == forward, "right after coming back");
    view.show_tick(100_200);
    assert!(picture(&mut view) == forward, "a moment later");
    assert_eq!(view.show_back(), ShowMove::Stepped);
    assert_eq!(view.show_status().step, steps - 1);
    let before_last = picture(&mut view);
    assert!(before_last != forward, "the last step was taken back");
    // Forward again: the same picture as the first time.
    view.show_next();
    view.show_tick(200_000);
    assert!(picture(&mut view) == forward);
    // A step taken back is drawn finished at once.
    view.show_back();
    view.show_tick(200_100);
    assert!(
        picture(&mut view) == before_last,
        "a step taken back is over"
    );
}

#[test]
fn paragraph_entrances_are_all_there_after_coming_back() {
    check(
        vec![
            click(EffectClass::Entrance, Some(0)),
            click(EffectClass::Entrance, Some(1)),
            click(EffectClass::Entrance, Some(2)),
        ],
        true,
    );
}

#[test]
fn an_entrance_on_a_shape_is_there_after_coming_back() {
    check(vec![click(EffectClass::Entrance, None)], false);
}

#[test]
fn an_exit_as_last_step_stays_gone_after_coming_back() {
    check(
        vec![
            click(EffectClass::Entrance, None),
            click(EffectClass::Exit, None),
        ],
        false,
    );
}

#[test]
fn a_motion_path_as_last_step_stays_at_its_end_after_coming_back() {
    check(vec![path()], false);
    check(vec![click(EffectClass::Entrance, None), path()], false);
}

#[test]
fn the_next_picture_after_coming_back_is_the_next_slide() {
    let mut view = deck(vec![click(EffectClass::Entrance, Some(2))], true);
    view.start_show();
    view.show_tick(1000);
    view.show_next();
    view.show_next();
    view.show_back();
    assert_eq!(view.show_next_up(), Some(ShowNext::Slide(1)));
    assert!(view.render_show_next(200, 120).is_some());
    view.show_back();
    assert_eq!(view.show_next_up(), Some(ShowNext::Step));
}
