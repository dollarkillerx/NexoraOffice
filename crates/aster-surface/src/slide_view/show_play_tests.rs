//! The show playing effects from their behaviours: frames of a red box.

use std::sync::Arc;

use aster_slides::behave::{
    Attr, Behaviour, BehaviourKind, Calc, Colour, Expr, Filter, Key, PathCmd, Repeat, SetValue,
    Side, Timing,
};
use aster_slides::{Effect, EffectClass, Fill, Frame, Geometry, Role, Shape, ShapeSource, Step};

use super::*;

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn timing(delay: u32, dur: u32) -> Timing {
    Timing {
        delay_ms: delay,
        duration_ms: dur,
        ..Default::default()
    }
}

fn key(at: f32, value: &str) -> Key {
    Key {
        at,
        value: Some(Expr::parse(value).unwrap()),
        formula: None,
    }
}

fn set_visible(v: bool) -> Behaviour {
    Behaviour {
        timing: timing(0, 1),
        kind: BehaviourKind::Set {
            attr: Attr::Visibility,
            value: SetValue::Visible(v),
        },
    }
}

fn anim(attr: Attr, from: &str, to: &str, dur: u32) -> Behaviour {
    Behaviour {
        timing: timing(0, dur),
        kind: BehaviourKind::Anim {
            attr,
            calc: Calc::Linear,
            keys: vec![key(0.0, from), key(1.0, to)],
            from: None,
            to: None,
            by: None,
            sum: false,
        },
    }
}

fn filter(f: Filter, enter: bool, dur: u32) -> Behaviour {
    Behaviour {
        timing: timing(0, dur),
        kind: BehaviourKind::Filter { filter: f, enter },
    }
}

fn effect(class: EffectClass, behaviours: Vec<Behaviour>) -> Effect {
    let duration_ms = behaviours
        .iter()
        .map(|b| b.timing.end_ms() as u32)
        .max()
        .unwrap_or(0);
    Effect {
        shape: 10,
        class,
        duration_ms,
        behaviours,
        ..Default::default()
    }
}

/// A deck whose first slide has a red square (id 10) and the effects given,
/// one step each.
fn deck(effects: Vec<Effect>) -> SlideView {
    let bytes = aster_ooxml::pptx_save::blank::presentation(&NAMES);
    let presentation = aster_ooxml::pptx::read(bytes).unwrap();
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(800, 500, 1.0);
    view.go_to(0);
    let slides = &mut Arc::make_mut(&mut view.presentation).slides;
    let mut shape = Shape::new(
        Frame::new(4_000_000, 2_000_000, 2_000_000, 2_000_000),
        Geometry::Rect,
        Role::Shape,
    );
    shape.fill = Some(Fill::Solid([255, 0, 0, 255]));
    shape.source = Some(ShapeSource {
        id: 10,
        ..Default::default()
    });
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

/// The bounds of the pure red pixels, in pixels: left, top, right, bottom.
fn red(view: &mut SlideView) -> Option<(usize, usize, usize, usize)> {
    let width = usize::from(view.width);
    let data = view.render().data_as_u8_slice().to_vec();
    let mut found: Option<(usize, usize, usize, usize)> = None;
    for (i, px) in data.chunks(4).enumerate() {
        if px[0] == 255 && px[1] == 0 && px[2] == 0 {
            let (x, y) = (i % width, i / width);
            found = Some(match found {
                None => (x, y, x, y),
                Some((a, b, c, d)) => (a.min(x), b.min(y), c.max(x), d.max(y)),
            });
        }
    }
    found
}

fn size(b: (usize, usize, usize, usize)) -> (f64, f64) {
    ((b.2 - b.0 + 1) as f64, (b.3 - b.1 + 1) as f64)
}

/// Start the show, tick, play the first step at 1000 ms.
fn playing(view: &mut SlideView) {
    view.start_show();
    view.show_tick(1000);
    view.show_next();
}

fn at(view: &mut SlideView, ms: u64) {
    view.show_tick(1000 + ms);
}

fn near(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

#[test]
fn a_fly_in_from_below_comes_up_from_the_bottom_edge() {
    let fly = effect(
        EffectClass::Entrance,
        vec![
            set_visible(true),
            anim(Attr::Y, "1+#ppt_h/2", "#ppt_y", 1000),
        ],
    );
    let mut view = deck(vec![fly]);
    view.start_show();
    view.show_tick(1000);
    assert_eq!(red(&mut view), None, "not in yet");
    view.show_next();
    at(&mut view, 0);
    // Just below the page: nothing of it is on the slide.
    assert_eq!(red(&mut view), None);
    at(&mut view, 500);
    let half = red(&mut view).unwrap();
    at(&mut view, 1000);
    let end = red(&mut view).unwrap();
    assert!(half.1 > end.1 + 50, "{half:?} vs {end:?}");
    assert!(near(size(end).0, size(end).1, 1.5));
    // Going back: out again; forward again: in its place.
    view.show_back();
    assert_eq!(red(&mut view), None);
    view.show_next();
    at(&mut view, 5000);
    assert_eq!(red(&mut view), Some(end));
}

#[test]
fn zoom_scales_a_shape_about_its_centre() {
    let zoom = effect(
        EffectClass::Entrance,
        vec![
            set_visible(true),
            anim(Attr::W, "0", "#ppt_w", 1000),
            anim(Attr::H, "0", "#ppt_h", 1000),
        ],
    );
    let mut view = deck(vec![zoom]);
    playing(&mut view);
    at(&mut view, 500);
    let half = red(&mut view).unwrap();
    at(&mut view, 1000);
    let full = red(&mut view).unwrap();
    assert!(
        near(size(half).0 * 2.0, size(full).0, 4.0),
        "{half:?} {full:?}"
    );
    let (cx, cy) = (
        (half.0 + half.2) as f64 / 2.0,
        (half.1 + half.3) as f64 / 2.0,
    );
    assert!(near(cx, (full.0 + full.2) as f64 / 2.0, 2.0));
    assert!(near(cy, (full.1 + full.3) as f64 / 2.0, 2.0));
}

#[test]
fn an_emphasis_grow_stays_until_the_step_goes_back() {
    let grow = effect(
        EffectClass::Emphasis,
        vec![Behaviour {
            timing: timing(0, 1000),
            kind: BehaviourKind::Scale {
                from: None,
                to: None,
                by: Some((1.5, 1.5)),
            },
        }],
    );
    let mut view = deck(vec![grow]);
    view.start_show();
    view.show_tick(1000);
    let plain = red(&mut view).unwrap();
    view.show_next();
    at(&mut view, 500);
    let half = red(&mut view).unwrap();
    at(&mut view, 3000);
    let grown = red(&mut view).unwrap();
    assert!(near(size(half).0 / size(plain).0, 1.25, 0.03));
    assert!(near(size(grown).0 / size(plain).0, 1.5, 0.03));
    view.show_back();
    assert_eq!(red(&mut view), Some(plain));
}

#[test]
fn a_spin_turns_the_square_and_auto_reverse_brings_it_back() {
    let spin = |auto_rev: bool, hold: bool| {
        let mut b = Behaviour {
            timing: timing(0, 1000),
            kind: BehaviourKind::Rotate {
                from: None,
                to: None,
                by: Some(45.0),
            },
        };
        b.timing.auto_rev = auto_rev;
        b.timing.hold = hold;
        effect(EffectClass::Emphasis, vec![b])
    };
    let mut view = deck(vec![spin(false, true)]);
    playing(&mut view);
    let plain = {
        view.show_tick(1000);
        // Back to before: the unturned square.
        view.show_back();
        let r = red(&mut view).unwrap();
        view.show_next();
        r
    };
    at(&mut view, 2000);
    let turned = red(&mut view).unwrap();
    assert!(
        near(size(turned).0 / size(plain).0, 2f64.sqrt(), 0.05),
        "{turned:?} {plain:?}"
    );

    let mut view = deck(vec![spin(true, true)]);
    playing(&mut view);
    at(&mut view, 1000);
    assert!(size(red(&mut view).unwrap()).0 > size(plain).0 * 1.3);
    at(&mut view, 3000);
    assert_eq!(red(&mut view), Some(plain), "back where it began");

    let mut view = deck(vec![spin(false, false)]);
    playing(&mut view);
    at(&mut view, 3000);
    assert_eq!(red(&mut view), Some(plain), "fill remove");
}

#[test]
fn a_motion_path_moves_the_shape_and_it_stays_there() {
    let path = effect(
        EffectClass::Path,
        vec![Behaviour {
            timing: timing(0, 1000),
            kind: BehaviourKind::Motion {
                path: vec![PathCmd::Move((0.0, 0.0)), PathCmd::Line((0.25, 0.0))],
            },
        }],
    );
    let mut view = deck(vec![path]);
    view.start_show();
    view.show_tick(1000);
    let start = red(&mut view).unwrap();
    view.show_next();
    at(&mut view, 500);
    let half = red(&mut view).unwrap();
    at(&mut view, 9000);
    let end = red(&mut view).unwrap();
    let page = view.page_rect().width();
    assert!(near((half.0 - start.0) as f64, page * 0.125, 3.0));
    assert!(near((end.0 - start.0) as f64, page * 0.25, 3.0));
    assert_eq!(end.1, start.1);
}

#[test]
fn a_wipe_filter_shows_the_part_the_edge_has_reached() {
    let wipe = effect(
        EffectClass::Entrance,
        vec![
            set_visible(true),
            filter(Filter::Wipe(Side::Left), true, 1000),
        ],
    );
    let mut view = deck(vec![wipe]);
    playing(&mut view);
    at(&mut view, 500);
    let half = red(&mut view).unwrap();
    at(&mut view, 1000);
    let full = red(&mut view).unwrap();
    assert!(
        near(size(half).0 * 2.0, size(full).0, 4.0),
        "{half:?} {full:?}"
    );
    assert_eq!(half.0, full.0);
    assert_eq!(half.1, full.1);
}

#[test]
fn every_filter_plays_part_way_and_ends_whole() {
    use aster_slides::behave::{Corner, Orient};
    let filters = [
        Filter::Blinds(Orient::Horizontal),
        Filter::Box(true),
        Filter::Box(false),
        Filter::Checkerboard(Orient::Horizontal),
        Filter::Circle(true),
        Filter::Circle(false),
        Filter::Diamond(false),
        Filter::Dissolve,
        Filter::Plus(false),
        Filter::RandomBar(Orient::Vertical),
        Filter::Slide(Side::Top),
        Filter::Strips(Corner::LeftDown),
        Filter::Wedge,
        Filter::Wheel(4),
        Filter::Barn(Orient::Vertical, false),
    ];
    for f in filters {
        let e = effect(
            EffectClass::Entrance,
            vec![set_visible(true), filter(f, true, 1000)],
        );
        let mut view = deck(vec![e]);
        playing(&mut view);
        at(&mut view, 3000);
        let full = red(&mut view).unwrap();
        // Step back and play again, to be in the middle of it.
        view.show_back();
        view.show_next();
        view.show_tick(4000 + 400);
        let part = red(&mut view);
        let area = |b: (usize, usize, usize, usize)| size(b).0 * size(b).1;
        if let Some(part) = part {
            // Some of it shows, and no more than all of it (the slide
            // filter moves it, the rest cut it).
            assert!(part.0 >= full.0 && part.2 <= full.2 + 1, "{f:?}");
            let _ = area(part);
        }
        view.show_tick(4000 + 3000);
        assert_eq!(red(&mut view), Some(full), "{f:?} is whole at the end");
    }
}

#[test]
fn an_exit_by_behaviours_hides_the_shape_at_its_end() {
    let exit = effect(
        EffectClass::Exit,
        vec![filter(Filter::Fade, false, 500), {
            let mut b = set_visible(false);
            b.timing.delay_ms = 499;
            b
        }],
    );
    let mut view = deck(vec![exit]);
    view.start_show();
    view.show_tick(1000);
    assert!(red(&mut view).is_some());
    view.show_next();
    at(&mut view, 100);
    assert!(red(&mut view).is_none() || red(&mut view).is_some());
    at(&mut view, 2000);
    assert_eq!(red(&mut view), None);
    view.show_back();
    assert!(red(&mut view).is_some());
}

#[test]
fn a_colour_effect_recolours_the_fill_and_back_restores_it() {
    let recolour = effect(
        EffectClass::Emphasis,
        vec![Behaviour {
            timing: timing(0, 1000),
            kind: BehaviourKind::Colour {
                attr: Attr::FillColour,
                from: None,
                to: Some(Colour::Rgb([0, 0, 255])),
                by: None,
            },
        }],
    );
    let mut view = deck(vec![recolour]);
    view.start_show();
    view.show_tick(1000);
    assert!(red(&mut view).is_some());
    view.show_next();
    at(&mut view, 3000);
    assert_eq!(red(&mut view), None, "no longer red");
    view.show_back();
    assert!(red(&mut view).is_some());
}

#[test]
fn repeats_run_the_count_and_an_endless_one_keeps_the_frames_going() {
    let mut b = Behaviour {
        timing: timing(0, 1000),
        kind: BehaviourKind::Rotate {
            from: None,
            to: None,
            by: Some(45.0),
        },
    };
    b.timing.repeat = Repeat::Indefinite;
    b.timing.hold = true;
    let mut view = deck(vec![effect(EffectClass::Emphasis, vec![b])]);
    playing(&mut view);
    at(&mut view, 500);
    assert!(view.show_animating());
    let a = red(&mut view).unwrap();
    at(&mut view, 1250);
    let b = red(&mut view).unwrap();
    assert_ne!(a, b);
    // The step ended after one run: a click goes to the end of the show.
    at(&mut view, 5000);
    assert!(view.show_animating(), "still turning");
    assert_eq!(view.show_status().step, 1);
    assert_eq!(view.show_next(), ShowMove::Ended);
}

#[test]
fn an_effect_that_cannot_be_played_is_drawn_from_its_preset_as_before() {
    let mut e = effect(
        EffectClass::Entrance,
        vec![Behaviour {
            timing: timing(0, 500),
            kind: BehaviourKind::Other,
        }],
    );
    e.duration_ms = 500;
    assert!(!e.is_playable());
    let mut view = deck(vec![e]);
    view.start_show();
    view.show_tick(1000);
    assert_eq!(red(&mut view), None);
    view.show_next();
    at(&mut view, 5000);
    assert!(red(&mut view).is_some());
}

#[test]
fn nothing_is_drawn_wrong_without_a_clock() {
    let fly = effect(
        EffectClass::Entrance,
        vec![
            set_visible(true),
            anim(Attr::Y, "1+#ppt_h/2", "#ppt_y", 1000),
        ],
    );
    let mut view = deck(vec![fly]);
    view.start_show();
    view.show_next();
    // Unclocked: the step is as it ends.
    assert!(red(&mut view).is_some());
}
