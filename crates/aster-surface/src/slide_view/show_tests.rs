//! Tests of the slide show: steps, transitions, timings, keys.

use std::sync::Arc;

use aster_slides::{
    Direction, Effect, EffectClass, Fill, Frame, Geometry, Role, Scope, Shape, ShapeSource, Start,
    Step, Transition, TransitionKind,
};

use super::*;
use crate::slide_view::AnimationScope;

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
    view.resize(800, 500, 1.0);
    view
}

/// A red box with the id the file would give it.
fn red_box(id: u32, x: i64) -> Shape {
    let mut shape = Shape::new(
        Frame::new(x, 1_000_000, 2_000_000, 2_000_000),
        Geometry::Rect,
        Role::Shape,
    );
    shape.fill = Some(Fill::Solid([255, 0, 0, 255]));
    shape.source = Some(ShapeSource {
        id,
        ..Default::default()
    });
    shape
}

fn effect(shape: u32, class: EffectClass, start: Start, delay: u32, duration: u32) -> Effect {
    Effect {
        shape,
        paragraphs: None,
        class,
        preset: 10,
        subtype: 0,
        start,
        delay_ms: delay,
        duration_ms: duration,
        ..Default::default()
    }
}

fn step(effects: Vec<Effect>) -> Step {
    Step {
        effects,
        auto: false,
    }
}

/// Three blank slides. The first has a box A (id 10, left) and a box B (id
/// 11, right): A comes in on the first click, B comes in and A goes on the
/// second.
fn deck() -> SlideView {
    let mut view = view();
    view.add_slide(4);
    view.add_slide(4);
    view.go_to(0);
    let slides = &mut Arc::make_mut(&mut view.presentation).slides;
    slides[0].shapes.push(red_box(10, 500_000));
    slides[0].shapes.push(red_box(11, 6_000_000));
    slides[0].animation = vec![
        step(vec![effect(
            10,
            EffectClass::Entrance,
            Start::OnClick,
            0,
            500,
        )]),
        step(vec![
            effect(11, EffectClass::Entrance, Start::OnClick, 0, 500),
            effect(10, EffectClass::Exit, Start::WithPrevious, 100, 200),
        ]),
    ];
    view.forget(None);
    view
}

fn rgb(view: &mut SlideView, x: i64, y: i64) -> [u8; 3] {
    let page = view.page_rect();
    let per = page.width() / view.presentation.size.0 as f64;
    let (px, py) = (
        (page.x0 + x as f64 * per) as usize,
        (page.y0 + y as f64 * per) as usize,
    );
    let width = usize::from(view.width);
    let data = view.render().data_as_u8_slice();
    let at = (py * width + px) * 4;
    [data[at], data[at + 1], data[at + 2]]
}

const RED: [u8; 3] = [255, 0, 0];
const WHITE: [u8; 3] = [255, 255, 255];
const A: (i64, i64) = (1_500_000, 2_000_000);
const B: (i64, i64) = (7_000_000, 2_000_000);

#[test]
fn shapes_come_and_go_at_their_steps() {
    let mut view = deck();
    view.start_show();
    assert_eq!(rgb(&mut view, A.0, A.1), WHITE, "A has not come in");
    assert_eq!(rgb(&mut view, B.0, B.1), WHITE);
    let status = view.show_status();
    assert_eq!((status.step, status.steps), (0, 2));
    assert_eq!(view.show_next(), ShowMove::Stepped);
    assert_eq!(rgb(&mut view, A.0, A.1), RED);
    assert_eq!(rgb(&mut view, B.0, B.1), WHITE);
    assert_eq!(view.show_next(), ShowMove::Stepped);
    // Unclocked: the step is as it ends: B in, A out.
    assert_eq!(rgb(&mut view, A.0, A.1), WHITE);
    assert_eq!(rgb(&mut view, B.0, B.1), RED);
    // Back one step: before the second.
    assert_eq!(view.show_back(), ShowMove::Stepped);
    assert_eq!(rgb(&mut view, A.0, A.1), RED);
    assert_eq!(rgb(&mut view, B.0, B.1), WHITE);
    assert_eq!(view.show_status().step, 1);
    // Out of the show, the editor draws the slide as it is.
    view.end_show();
    assert_eq!(rgb(&mut view, A.0, A.1), RED);
    assert_eq!(rgb(&mut view, B.0, B.1), RED);
}

#[test]
fn a_click_plays_the_next_step_then_goes_to_the_next_slide_and_back_ends_all_played() {
    let mut view = deck();
    let (modified, undo, redo) = (view.is_modified(), view.can_undo(), view.can_redo());
    view.start_show();
    assert_eq!(view.show_next(), ShowMove::Stepped);
    assert_eq!(view.show_next(), ShowMove::Stepped);
    assert_eq!(view.show_next(), ShowMove::Slide(1));
    assert_eq!(view.current(), 1);
    // Back from the start of slide 2: slide 1 as it ended.
    assert_eq!(view.show_back(), ShowMove::Slide(0));
    let status = view.show_status();
    assert_eq!((status.step, status.steps), (2, 2));
    assert_eq!(rgb(&mut view, B.0, B.1), RED);
    assert_eq!(rgb(&mut view, A.0, A.1), WHITE);
    // The show never changes the document.
    assert_eq!(view.is_modified(), modified);
    assert_eq!(view.can_undo(), undo);
    assert_eq!(view.can_redo(), redo);
}

#[test]
fn effects_in_the_middle_of_their_time_are_drawn_part_way() {
    let mut view = deck();
    view.start_show();
    view.show_tick(1_000);
    view.show_next();
    // Half a fade in: a colour between white and red.
    view.show_tick(1_250);
    let [r, g, _] = rgb(&mut view, A.0, A.1);
    assert_eq!(r, 255);
    assert!(g > 60 && g < 200, "half way: {g}");
    assert!(view.show_animating());
    view.show_tick(1_600);
    assert_eq!(rgb(&mut view, A.0, A.1), RED);
    assert!(!view.show_animating());
}

#[test]
fn a_transition_plays_between_two_pictures_and_a_click_finishes_it() {
    let mut view = deck();
    Arc::make_mut(&mut view.presentation).slides[1].transition = Some(Transition {
        duration_ms: 1000,
        ..Transition::new(TransitionKind::Fade)
    });
    view.go_to(0);
    view.start_show();
    view.show_tick(0);
    view.show_next();
    view.show_next();
    assert_eq!(view.show_next(), ShowMove::Slide(1));
    assert!(view.show_animating());
    view.show_tick(100);
    let first = view.render().data_as_u8_slice().to_vec();
    view.show_tick(600);
    let middle = view.render().data_as_u8_slice().to_vec();
    assert_ne!(first, middle);
    // A key during the transition finishes it and does nothing else.
    assert_eq!(view.show_next(), ShowMove::Stepped);
    assert!(!view.show_animating());
    assert_eq!(view.current(), 1);
    // Going back plays nothing.
    assert_eq!(view.show_back(), ShowMove::Slide(0));
    assert!(!view.show_animating());
}

#[test]
fn a_shape_transition_stays_inside_the_slide_and_the_bars_stay_black() {
    // 800 x 500 for a 16:9 slide: bars above and below it.
    for kind in [
        TransitionKind::Push,
        TransitionKind::Cover,
        TransitionKind::Pull,
        TransitionKind::Wipe,
        TransitionKind::Split,
    ] {
        let mut view = deck();
        Arc::make_mut(&mut view.presentation).slides[1].transition = Some(Transition {
            duration_ms: 1000,
            ..Transition::new(kind.clone())
        });
        view.go_to(0);
        view.start_show();
        view.show_tick(0);
        view.show_next();
        view.show_next();
        assert_eq!(view.show_next(), ShowMove::Slide(1));
        view.show_tick(500);
        let page = view.page_rect();
        assert!(page.y0 > 4.0, "{kind:?}: the screen has bars");
        let (top, bottom) = (page.y0.floor() as usize, page.y1.ceil() as usize);
        let width = usize::from(view.width);
        let height = usize::from(view.height);
        let data = view.render().data_as_u8_slice().to_vec();
        for y in (0..top.saturating_sub(1)).chain(bottom + 1..height) {
            for x in [0, width / 3, width / 2, width - 1] {
                let at = (y * width + x) * 4;
                assert_eq!(data[at..at + 3], [0, 0, 0], "{kind:?}: bar row {y}");
            }
        }
        // The slide itself is drawn.
        let middle = ((height / 2) * width + width / 2) * 4;
        assert_ne!(data[middle..middle + 3], [0, 0, 0], "{kind:?}");
    }
}

#[test]
fn a_transition_without_a_clock_is_not_played() {
    let mut view = deck();
    Arc::make_mut(&mut view.presentation).slides[1].transition =
        Some(Transition::new(TransitionKind::Push));
    view.start_show();
    for _ in 0..3 {
        view.show_next();
    }
    assert_eq!(view.current(), 1);
    assert!(!view.show_animating());
}

#[test]
fn a_slide_with_a_time_moves_on_by_itself_unless_timings_are_off() {
    let mut view = deck();
    {
        let slides = &mut Arc::make_mut(&mut view.presentation).slides;
        slides[0].animation.clear();
        slides[0].transition = Some(Transition {
            after_ms: Some(2000),
            on_click: false,
            ..Transition::new(TransitionKind::Cut)
        });
    }
    view.start_show();
    view.show_tick(10_000);
    assert!(!view.show_tick(11_000) || view.current() == 0);
    assert_eq!(view.current(), 0);
    view.show_tick(12_100);
    assert_eq!(view.current(), 1, "the time is up");
    // The same with timings off.
    let mut view = deck();
    {
        let slides = &mut Arc::make_mut(&mut view.presentation).slides;
        slides[0].animation.clear();
        slides[0].transition = Some(Transition {
            after_ms: Some(2000),
            ..Transition::new(TransitionKind::Cut)
        });
    }
    view.set_use_timings(false);
    view.start_show();
    view.show_tick(0);
    view.show_tick(60_000);
    assert_eq!(view.current(), 0);
}

#[test]
fn a_click_on_a_slide_that_does_not_advance_on_a_click_is_ignored_after_its_steps() {
    let mut view = deck();
    Arc::make_mut(&mut view.presentation).slides[0].transition = Some(Transition {
        on_click: false,
        ..Transition::new(TransitionKind::Cut)
    });
    view.start_show();
    assert_eq!(
        view.show_click(10.0, 10.0),
        ShowClick::Moved(ShowMove::Stepped)
    );
    assert_eq!(
        view.show_click(10.0, 10.0),
        ShowClick::Moved(ShowMove::Stepped)
    );
    assert_eq!(view.show_click(10.0, 10.0), ShowClick::Ignored);
    // A key still goes on.
    assert_eq!(view.show_next(), ShowMove::Slide(1));
}

#[test]
fn keys_black_and_white_digits_home_end_and_escape() {
    use slint::platform::Key;
    let key = |k: Key| char::from(k).to_string();
    let mut view = deck();
    view.add_slide(4);
    view.start_show();
    assert_eq!(view.show_key("b", false), ShowMove::Stepped);
    assert_eq!(view.show_blank(), Some(Blank::Black));
    assert_eq!(view.render().data_as_u8_slice()[..4], [0, 0, 0, 255]);
    // Any key brings the slide back, and does nothing else.
    assert_eq!(view.show_key(" ", false), ShowMove::Stepped);
    assert_eq!(view.show_blank(), None);
    assert_eq!(view.show_status().step, 0);
    assert_eq!(view.show_key(",", false), ShowMove::Stepped);
    assert_eq!(view.show_blank(), Some(Blank::White));
    assert_eq!(view.render().data_as_u8_slice()[..4], [255, 255, 255, 255]);
    view.show_key("x", false);
    // Digits then Return jump to a slide, counted from 1.
    view.show_key("3", false);
    assert_eq!(view.show_status().digits, "3");
    assert_eq!(view.show_key(&key(Key::Return), false), ShowMove::Slide(2));
    assert_eq!(view.current(), 2);
    assert_eq!(view.show_key(&key(Key::Home), false), ShowMove::Slide(0));
    assert_eq!(view.show_key(&key(Key::End), false), ShowMove::Slide(3));
    assert_eq!(
        view.show_key(&key(Key::LeftArrow), false),
        ShowMove::Slide(2)
    );
    assert_eq!(view.show_key("z", false), ShowMove::Nothing);
    assert_eq!(view.show_key(&key(Key::Escape), false), ShowMove::Ended);
    assert!(!view.is_presenting());
}

#[test]
fn hidden_slides_are_skipped_but_can_be_jumped_to_and_the_end_screen_comes_first() {
    let mut view = deck();
    Arc::make_mut(&mut view.presentation).slides[1].hidden = true;
    view.set_show_end_screen(true);
    view.start_show_from_first();
    for _ in 0..2 {
        view.show_next();
    }
    assert_eq!(view.show_next(), ShowMove::Slide(2));
    assert_eq!(view.show_jump(1), ShowMove::Slide(1));
    assert_eq!(view.show_next(), ShowMove::Slide(2));
    assert_eq!(view.show_next(), ShowMove::EndScreen);
    assert!(view.show_ended());
    assert_eq!(view.render().data_as_u8_slice()[..4], [0, 0, 0, 255]);
    assert_eq!(view.show_back(), ShowMove::Stepped);
    assert!(!view.show_ended());
    assert_eq!(view.show_next(), ShowMove::EndScreen);
    assert_eq!(view.show_next(), ShowMove::Ended);
    assert!(!view.is_presenting());
}

#[test]
fn a_step_that_starts_by_itself_follows_the_slide_and_the_step_before() {
    let mut view = deck();
    {
        let slides = &mut Arc::make_mut(&mut view.presentation).slides;
        slides[0].animation[0].auto = true;
        slides[0].animation[1].auto = true;
    }
    view.start_show();
    view.show_tick(1000);
    assert_eq!(
        view.show_status().step,
        1,
        "the first starts with the slide"
    );
    view.show_tick(1400);
    assert_eq!(view.show_status().step, 1);
    view.show_tick(1600);
    assert_eq!(
        view.show_status().step,
        2,
        "the second after the first ends"
    );
}

#[test]
fn paragraph_effects_fade_only_their_paragraphs() {
    use aster_slides::{ParaSource, TextBody};
    let mut view = deck();
    let slides = &mut Arc::make_mut(&mut view.presentation).slides;
    let mut text = TextBody::default();
    text.ensure_paragraph();
    let end = text.end();
    text.insert(end, "one\ntwo");
    assert_eq!(text.paragraphs.len(), 2);
    let sources: Vec<Arc<ParaSource>> = text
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
    let boxed = slides[0].shape_with_id(10).unwrap();
    slides[0].shapes[boxed].text = Some(text);
    slides[0].shapes[boxed].source.as_mut().unwrap().paragraphs = vec![];
    slides[0].animation = vec![step(vec![Effect {
        paragraphs: Some((1, 1)),
        ..effect(10, EffectClass::Entrance, Start::OnClick, 0, 500)
    }])];
    // The paragraph count differs from the one read: the effect no longer
    // applies, nothing is hidden.
    assert!(!slides[0].has_animations());
    slides[0].shapes[boxed].source.as_mut().unwrap().paragraphs = sources;
    assert!(slides[0].has_animations());
    let steps = slides[0].playable_steps();
    let look = look_of(&slides[0], &steps, 0, None);
    let hidden = &look[&boxed];
    assert!(hidden.whole.is_none());
    assert_eq!(hidden.paragraphs.len(), 1);
    assert_eq!(hidden.paragraphs[0].0, (1, 1));
    let look = look_of(&slides[0], &steps, 1, None);
    assert!(look.is_empty());
}

#[test]
fn render_slide_image_draws_the_end_state_at_any_size() {
    let mut view = deck();
    let image = view.render_slide_image(0, 160, 90).unwrap();
    assert_eq!(image.len(), 160 * 90 * 4);
    assert!(view.render_slide_image(9, 160, 90).is_none());
    assert!(view.render_slide_image(0, 0, 90).is_none());
    // Both boxes are red in the end state.
    let at = |x: usize, y: usize| &image[(y * 160 + x) * 4..(y * 160 + x) * 4 + 3];
    assert_eq!(at(20, 30), RED);
    assert_eq!(at(90, 30), RED);
    assert_eq!(view.show_notes(), None);
    let _ = Direction::Left;
}

#[test]
fn a_transition_is_given_to_slides_with_one_undo_step_and_saved() {
    let source = aster_ooxml::pptx_save::blank::presentation(&NAMES);
    let presentation = aster_ooxml::pptx::read(source.clone()).unwrap();
    let mut view = SlideView::new(Arc::new(presentation));
    view.add_slide(4);
    view.add_slide(4);
    view.go_to(1);
    let fade = Transition::new(TransitionKind::Fade);
    assert!(view.can_set_transition(&Some(fade.clone()), Scope::All));
    assert!(view.set_transition(Some(fade.clone()), Scope::Current));
    assert_eq!(view.transition(), Some(&fade));
    assert!(view.presentation.slides[0].transition.is_none());
    // The same again changes nothing.
    assert!(!view.set_transition(Some(fade.clone()), Scope::Current));
    let push = Transition {
        direction: Some(Direction::Up),
        ..Transition::new(TransitionKind::Push)
    };
    assert!(view.set_transition(Some(push.clone()), Scope::All));
    assert!(
        view.presentation
            .slides
            .iter()
            .all(|s| s.transition.as_ref() == Some(&push))
    );
    assert!(view.undo());
    assert_eq!(view.transition(), Some(&fade));
    assert!(view.presentation.slides[0].transition.is_none());
    assert!(view.redo());
    assert!(view.presentation.slides[2].transition.is_some());
    // What cannot be written is refused.
    let morph = Transition::new(TransitionKind::Morph);
    assert!(!view.can_set_transition(&Some(morph.clone()), Scope::All));
    assert!(!view.set_transition(Some(morph), Scope::All));
    assert!(!view.set_transition(
        Some(Transition::new(TransitionKind::Other("zz".into()))),
        Scope::All
    ));
    // Saved: each slide's part has its transition.
    let saved = aster_ooxml::pptx_save::save(source, &view.presentation).unwrap();
    let back = aster_ooxml::pptx::read(saved).unwrap();
    assert_eq!(back.slides.len(), 3);
    assert!(
        back.slides
            .iter()
            .all(|s| s.transition.as_ref() == Some(&push))
    );
    // None takes it away.
    assert!(view.set_transition(None, Scope::All));
    assert!(
        view.presentation
            .slides
            .iter()
            .all(|s| s.transition.is_none())
    );
}

#[test]
fn animations_are_taken_away_for_the_slide_or_the_selected_shapes() {
    let mut view = deck();
    assert!(view.has_animations(AnimationScope::Slide));
    assert!(!view.has_animations(AnimationScope::SelectedShapes));
    assert_eq!(view.animation_count().steps, 2);
    let a = view.presentation.slides[0].shape_with_id(10).unwrap();
    assert!(view.shape_has_animation(a));
    view.select_shapes(&[a]);
    assert!(view.has_animations(AnimationScope::SelectedShapes));
    assert!(view.remove_animations(AnimationScope::SelectedShapes));
    // A's effects went; B's step stays.
    assert_eq!(view.animation_count().steps, 1);
    assert!(!view.shape_has_animation(a));
    assert!(view.undo());
    assert_eq!(view.animation_count().steps, 2);
    assert!(view.remove_animations(AnimationScope::Slide));
    assert!(!view.has_animations(AnimationScope::Slide));
    assert!(!view.remove_animations(AnimationScope::Slide));
    assert!(view.undo());
    assert!(view.has_animations(AnimationScope::Slide));
}
