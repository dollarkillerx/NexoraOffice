use aster_slides::behave::{
    Attr, Behaviour, BehaviourKind, Calc, Colour, Expr, Filter, Key, PathCmd, Repeat, SetValue,
    Side, Timing,
};
use aster_slides::{Effect, EffectClass};

use super::*;

const ST: Statics = Statics {
    x: 0.5,
    y: 0.5,
    w: 0.2,
    h: 0.2,
    fill: Some([0, 0, 255]),
    line: None,
};

fn timing(delay: u32, dur: u32) -> Timing {
    Timing {
        delay_ms: delay,
        duration_ms: dur,
        ..Default::default()
    }
}

fn expr(text: &str) -> Option<Expr> {
    Some(Expr::parse(text).unwrap())
}

fn key(at: f32, value: &str) -> Key {
    Key {
        at,
        value: expr(value),
        formula: None,
    }
}

fn set_visible(delay: u32, v: bool) -> Behaviour {
    Behaviour {
        timing: timing(delay, 1),
        kind: BehaviourKind::Set {
            attr: Attr::Visibility,
            value: SetValue::Visible(v),
        },
    }
}

fn anim(attr: Attr, keys: Vec<Key>, dur: u32) -> Behaviour {
    Behaviour {
        timing: timing(0, dur),
        kind: BehaviourKind::Anim {
            attr,
            calc: Calc::Linear,
            keys,
            from: None,
            to: None,
            by: None,
            sum: false,
        },
    }
}

fn effect(class: EffectClass, behaviours: Vec<Behaviour>) -> Effect {
    let duration_ms = behaviours
        .iter()
        .map(|b| b.timing.end_ms() as u32)
        .max()
        .unwrap_or(0);
    Effect {
        shape: 1,
        class,
        duration_ms,
        behaviours,
        ..Default::default()
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn fly_in_from_below_moves_the_centre_up_to_its_place() {
    let e = effect(
        EffectClass::Entrance,
        vec![
            set_visible(0, true),
            anim(
                Attr::Y,
                vec![key(0.0, "1+#ppt_h/2"), key(1.0, "#ppt_y")],
                1000,
            ),
        ],
    );
    let start = play(&e, &ST, 0.0);
    assert!(close(start.pose.dy, 1.1 - 0.5));
    assert_eq!(start.visible, Some(true));
    let half = play(&e, &ST, 500.0);
    assert!(close(half.pose.dy, 0.3));
    let end = play(&e, &ST, f64::INFINITY);
    assert!(close(end.pose.dy, 0.0));
    assert!(end.pose.is_identity());
    assert!(visible_during(&e, &start, false, false));
    assert!(visible_during(&e, &end, true, false));
}

#[test]
fn an_entrance_with_no_set_is_visible_once_it_has_begun() {
    let e = effect(EffectClass::Entrance, vec![]);
    let played = play(&e, &ST, 0.0);
    assert!(visible_during(&e, &played, false, false));
}

#[test]
fn size_animations_scale_about_the_centre() {
    let e = effect(
        EffectClass::Entrance,
        vec![
            set_visible(0, true),
            anim(Attr::W, vec![key(0.0, "0"), key(1.0, "#ppt_w")], 500),
            anim(
                Attr::H,
                vec![key(0.0, "#ppt_h*0.5"), key(1.0, "#ppt_h")],
                500,
            ),
        ],
    );
    let half = play(&e, &ST, 250.0);
    assert!(close(half.pose.sx, 0.5));
    assert!(close(half.pose.sy, 0.75));
    assert!(play(&e, &ST, 1e9).pose.is_identity());
}

#[test]
fn emphasis_scale_holds_and_a_pulse_returns() {
    let grow = Behaviour {
        timing: timing(0, 1000),
        kind: BehaviourKind::Scale {
            from: None,
            to: None,
            by: Some((1.5, 1.5)),
        },
    };
    let e = effect(EffectClass::Emphasis, vec![grow.clone()]);
    assert!(close(play(&e, &ST, 500.0).pose.sx, 1.25));
    assert!(close(play(&e, &ST, 1000.0).pose.sx, 1.5));
    assert!(close(play(&e, &ST, f64::INFINITY).pose.sx, 1.5));
    let mut pulse = grow;
    pulse.timing.auto_rev = true;
    let e = effect(EffectClass::Emphasis, vec![pulse]);
    assert!(close(play(&e, &ST, 1000.0).pose.sx, 1.5));
    assert!(close(play(&e, &ST, 1500.0).pose.sx, 1.25));
    assert!(close(play(&e, &ST, f64::INFINITY).pose.sx, 1.0));
}

#[test]
fn a_spin_turns_by_its_angle_and_fill_remove_takes_it_back() {
    let mut spin = Behaviour {
        timing: timing(0, 1000),
        kind: BehaviourKind::Rotate {
            from: None,
            to: None,
            by: Some(360.0),
        },
    };
    let e = effect(EffectClass::Emphasis, vec![spin.clone()]);
    assert!(close(play(&e, &ST, 0.0).pose.rot, 0.0));
    assert!(close(play(&e, &ST, 500.0).pose.rot, 180.0));
    assert!(close(play(&e, &ST, 5000.0).pose.rot, 360.0));
    spin.timing.hold = false;
    let e = effect(EffectClass::Emphasis, vec![spin]);
    assert!(close(play(&e, &ST, 500.0).pose.rot, 180.0));
    assert!(close(play(&e, &ST, 5000.0).pose.rot, 0.0));
    // The rotation attribute animates from a start angle to none.
    let e = effect(
        EffectClass::Entrance,
        vec![anim(
            Attr::Rotation,
            vec![key(0.0, "-90"), key(1.0, "0")],
            500,
        )],
    );
    assert!(close(play(&e, &ST, 0.0).pose.rot, -90.0));
}

#[test]
fn a_motion_path_moves_the_shape_and_keeps_the_place() {
    let path = vec![PathCmd::Move((0.0, 0.0)), PathCmd::Line((0.2, 0.1))];
    let e = effect(
        EffectClass::Path,
        vec![Behaviour {
            timing: timing(0, 1000),
            kind: BehaviourKind::Motion { path },
        }],
    );
    let half = play(&e, &ST, 500.0);
    assert!(close(half.pose.dx, 0.1) && close(half.pose.dy, 0.05));
    let end = play(&e, &ST, f64::INFINITY);
    assert!(close(end.pose.dx, 0.2) && close(end.pose.dy, 0.1));
}

#[test]
fn filters_make_a_mask_or_a_fade() {
    let enter = effect(
        EffectClass::Entrance,
        vec![
            set_visible(0, true),
            Behaviour {
                timing: timing(0, 1000),
                kind: BehaviourKind::Filter {
                    filter: Filter::Wipe(Side::Left),
                    enter: true,
                },
            },
        ],
    );
    let half = play(&enter, &ST, 500.0);
    assert_eq!(
        half.pose.mask.map(|m| m.filter),
        Some(Filter::Wipe(Side::Left))
    );
    assert!(close(f64::from(half.pose.mask.unwrap().reveal), 0.5));
    assert!(play(&enter, &ST, f64::INFINITY).pose.mask.is_none());

    let fade_out = effect(
        EffectClass::Exit,
        vec![Behaviour {
            timing: timing(0, 1000),
            kind: BehaviourKind::Filter {
                filter: Filter::Fade,
                enter: false,
            },
        }],
    );
    assert!(close(
        f64::from(play(&fade_out, &ST, 250.0).pose.alpha),
        0.75
    ));
    let fade_in = effect(
        EffectClass::Entrance,
        vec![Behaviour {
            timing: timing(0, 1000),
            kind: BehaviourKind::Filter {
                filter: Filter::Fade,
                enter: true,
            },
        }],
    );
    assert!(close(
        f64::from(play(&fade_in, &ST, 250.0).pose.alpha),
        0.25
    ));
}

#[test]
fn an_exit_is_hidden_by_its_set_or_when_it_is_over() {
    let e = effect(
        EffectClass::Exit,
        vec![
            Behaviour {
                timing: timing(0, 500),
                kind: BehaviourKind::Filter {
                    filter: Filter::Fade,
                    enter: false,
                },
            },
            set_visible(499, false),
        ],
    );
    let mid = play(&e, &ST, 100.0);
    assert!(visible_during(&e, &mid, false, true));
    let late = play(&e, &ST, 499.0);
    assert!(!visible_during(&e, &late, false, true));
    assert!(!visible_during(
        &e,
        &play(&e, &ST, f64::INFINITY),
        true,
        true
    ));
}

#[test]
fn a_colour_changes_from_the_shapes_own() {
    let e = effect(
        EffectClass::Emphasis,
        vec![Behaviour {
            timing: timing(0, 1000),
            kind: BehaviourKind::Colour {
                attr: Attr::FillColour,
                from: None,
                to: Some(Colour::Rgb([255, 0, 0])),
                by: None,
            },
        }],
    );
    assert_eq!(play(&e, &ST, 0.0).pose.fill, Some([0, 0, 255]));
    assert_eq!(play(&e, &ST, 500.0).pose.fill, Some([128, 0, 128]));
    assert_eq!(play(&e, &ST, 1e9).pose.fill, Some([255, 0, 0]));
}

#[test]
fn opacity_and_a_formula_on_a_key() {
    let e = effect(
        EffectClass::Emphasis,
        vec![Behaviour {
            timing: timing(0, 100),
            kind: BehaviourKind::Set {
                attr: Attr::Opacity,
                value: SetValue::Number(Expr::parse("0.5").unwrap()),
            },
        }],
    );
    assert!(close(f64::from(play(&e, &ST, 10.0).pose.alpha), 0.5));
    // The wave: `$` runs 0 to 1 and the formula makes the width of it.
    let mut keys = vec![
        Key {
            at: 0.0,
            value: expr("0"),
            formula: Expr::parse("#ppt_w*sin(2.5*pi*$)"),
        },
        key(1.0, "1"),
    ];
    let wave = effect(
        EffectClass::Entrance,
        vec![anim(Attr::W, std::mem::take(&mut keys), 1000)],
    );
    let quarter = play(&wave, &ST, 200.0);
    // sin(2.5 pi * 0.2) = sin(pi/2) = 1: the width as designed.
    assert!(close(quarter.pose.sx, 1.0));
    assert!(close(
        play(&wave, &ST, 400.0).pose.sx,
        (2.5f64 * std::f64::consts::PI * 0.4).sin()
    ));
    // The end is the same formula at 1: sin(2.5 pi) = 1.
    assert!(close(play(&wave, &ST, f64::INFINITY).pose.sx, 1.0));
}

#[test]
fn repeats_and_endless_runs_and_behaviours_that_cannot_play() {
    let mut b = anim(Attr::X, vec![key(0.0, "0"), key(1.0, "0.2")], 1000);
    b.timing.repeat = Repeat::Times(3.0);
    let e = effect(EffectClass::Path, vec![b]);
    assert!(close(play(&e, &ST, 1500.0).pose.dx, 0.0 + 0.1 - 0.5));
    assert!(is_over(&e, 3000.0));
    let mut b = anim(Attr::X, vec![key(0.0, "0"), key(1.0, "1")], 1000);
    b.timing.repeat = Repeat::Indefinite;
    let e = effect(EffectClass::Path, vec![b]);
    assert!(e.is_endless());
    assert!(!is_over(&e, 1e12));

    let inert = effect(
        EffectClass::Entrance,
        vec![anim(Attr::Other("xshear".into()), vec![key(0.0, "0")], 100)],
    );
    assert!(!inert.is_playable());
    // A formula that cannot be evaluated changes nothing and does not panic.
    let bad = Behaviour {
        timing: timing(0, 100),
        kind: BehaviourKind::Anim {
            attr: Attr::X,
            calc: Calc::Linear,
            keys: vec![Key {
                at: 0.0,
                value: None,
                formula: None,
            }],
            from: None,
            to: None,
            by: None,
            sum: false,
        },
    };
    let e = effect(EffectClass::Path, vec![bad]);
    assert!(play(&e, &ST, 50.0).pose.is_identity());
}
