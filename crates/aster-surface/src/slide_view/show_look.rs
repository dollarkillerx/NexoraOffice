//! How the effects of the steps played so far have left every shape of a
//! slide: hidden, shown, or in the middle of an effect.
//!
//! An effect with behaviours the player understands is played from them
//! ([`super::show_behave`]); any other is drawn from its preset id, as the
//! show always did ([`super::show::part_of`]).

use aster_slides::{Effect, EffectClass, Slide, Step};

use super::show::{Part, ShapeLook, ShowLook, Vis, part_of};
use super::show_behave::{self, ShapePose, Statics};

/// The size of the slide when it is not given (16:9, in EMU).
#[cfg(test)]
const DEFAULT_SIZE: (i64, i64) = (9_144_000, 5_143_500);

/// As [`look_of_in`] for tests: only the current step (the last played)
/// may be in the middle of its time, `elapsed` milliseconds into it
/// (`None`: all done).
#[cfg(test)]
pub(super) fn look_of(
    slide: &Slide,
    steps: &[Step],
    played: usize,
    elapsed: Option<u64>,
) -> ShowLook {
    let ages: Vec<f64> = (0..played)
        .map(|i| match elapsed {
            Some(t) if i + 1 == played => t as f64,
            _ => f64::INFINITY,
        })
        .collect();
    look_of_in(slide, DEFAULT_SIZE, steps, played, &ages)
}

type Key = (usize, Option<(u32, u32)>);

/// One shape (or range of its paragraphs) an effect is for, with what its
/// behaviours need to know of it.
struct Target {
    key: Key,
    statics: Statics,
    /// The centre of the group, when the effect is on a group.
    pivot: Option<(f64, f64)>,
}

struct KeyState {
    key: Key,
    vis: Vis,
    /// What the effects played so far have done to its place and look.
    pose: ShapePose,
}

/// The shares of the slide a shape's frame is, and its colours.
fn statics_of(slide: &Slide, size: (i64, i64), shapes: &[usize]) -> Statics {
    let (w, h) = (size.0.max(1) as f64, size.1.max(1) as f64);
    let mut bounds: Option<(f64, f64, f64, f64)> = None;
    for &i in shapes {
        let Some(shape) = slide.shapes.get(i) else {
            continue;
        };
        let f = shape.frame;
        let (x0, y0) = (f.x as f64, f.y as f64);
        let (x1, y1) = (x0 + f.width as f64, y0 + f.height as f64);
        bounds = Some(match bounds {
            None => (x0, y0, x1, y1),
            Some((a, b, c, d)) => (a.min(x0), b.min(y0), c.max(x1), d.max(y1)),
        });
    }
    let (x0, y0, x1, y1) = bounds.unwrap_or_default();
    let single = (shapes.len() == 1)
        .then(|| slide.shapes.get(shapes[0]))
        .flatten();
    let rgb = |c: [u8; 4]| [c[0], c[1], c[2]];
    Statics {
        x: (x0 + x1) / 2.0 / w,
        y: (y0 + y1) / 2.0 / h,
        w: (x1 - x0) / w,
        h: (y1 - y0) / h,
        fill: single
            .and_then(|s| s.fill.as_ref())
            .and_then(|f| f.main_color())
            .map(rgb),
        line: single.and_then(|s| s.line).map(|l| rgb(l.color)),
    }
}

/// The shapes an effect is for: the one it names, or every shape of the
/// group it names (they move and show together).
fn targets_of(slide: &Slide, size: (i64, i64), effect: &Effect) -> Vec<Target> {
    if let Some(shape) = slide.shape_with_id(effect.shape) {
        return vec![Target {
            key: (shape, effect.paragraphs),
            statics: statics_of(slide, size, &[shape]),
            pivot: None,
        }];
    }
    let members = slide.shapes_with_id(effect.shape);
    let whole = statics_of(slide, size, &members);
    members
        .into_iter()
        .map(|shape| Target {
            key: (shape, effect.paragraphs),
            statics: whole,
            pivot: Some((whole.x, whole.y)),
        })
        .collect()
}

/// The look of every shape that has an effect, after `played` steps.
/// `ages[i]` is how long ago step `i` started, in milliseconds (infinite:
/// long ago); only the last step played, and effects that repeat until
/// the slide ends, are in the middle of anything.
pub(super) fn look_of_in(
    slide: &Slide,
    size: (i64, i64),
    steps: &[Step],
    played: usize,
    ages: &[f64],
) -> ShowLook {
    let mut states: Vec<KeyState> = Vec::new();
    // Before anything: hidden when the first thing that happens to a shape
    // is that it comes in.
    for effect in steps.iter().flat_map(|s| &s.effects) {
        for target in targets_of(slide, size, effect) {
            if states.iter().any(|s| s.key == target.key) {
                continue;
            }
            let vis = match effect.class {
                EffectClass::Entrance => Vis::Hidden,
                EffectClass::Exit => Vis::Visible,
                // Emphasis and motion paths only count when played from
                // their behaviours.
                _ if effect.is_playable() => Vis::Visible,
                _ => continue,
            };
            states.push(KeyState {
                key: target.key,
                vis,
                pose: ShapePose::default(),
            });
        }
    }
    for (i, step) in steps.iter().enumerate().take(played) {
        let current = i + 1 == played;
        let age = ages.get(i).copied().unwrap_or(f64::INFINITY);
        for effect in &step.effects {
            let delay = f64::from(effect.delay_ms);
            // Steps that are over are over, except for what repeats.
            let t = if current || effect.is_endless() {
                age - delay
            } else {
                f64::INFINITY
            };
            // Not begun yet.
            if t < 0.0 {
                continue;
            }
            for target in targets_of(slide, size, effect) {
                let Some(state) = states.iter_mut().find(|s| s.key == target.key) else {
                    continue;
                };
                if effect.is_playable() {
                    let result = show_behave::play(effect, &target.statics, t);
                    let over = show_behave::is_over(effect, t);
                    let before = !matches!(state.vis, Vis::Hidden);
                    let visible = show_behave::visible_during(effect, &result, over, before);
                    state.vis = if visible { Vis::Visible } else { Vis::Hidden };
                    let mut pose = result.pose;
                    pose.pivot = target.pivot;
                    state.pose = pose.after(&state.pose);
                    continue;
                }
                let done = if current && t.is_finite() {
                    if effect.duration_ms <= 1 {
                        1.0
                    } else {
                        (t / f64::from(effect.duration_ms)).min(1.0) as f32
                    }
                } else {
                    1.0
                };
                let paragraph = target.key.1.is_some();
                match effect.class {
                    EffectClass::Entrance => {
                        state.vis = if done >= 1.0 {
                            Vis::Visible
                        } else {
                            Vis::Playing(part_of(effect, done, paragraph))
                        };
                    }
                    EffectClass::Exit => {
                        state.vis = if done >= 1.0 {
                            Vis::Hidden
                        } else {
                            Vis::Playing(part_of(effect, 1.0 - done, paragraph))
                        };
                    }
                    _ => {}
                }
            }
        }
    }
    let mut look = ShowLook::new();
    for state in states {
        let part = match state.vis {
            Vis::Hidden => Part::HIDDEN,
            Vis::Playing(part) => part,
            Vis::Visible if state.pose.is_identity() => continue,
            Vis::Visible => Part {
                alpha: 1.0,
                fly: None,
                wipe: None,
                zoom: None,
                pose: None,
            },
        };
        // Behaviours have placed it: the pose goes with the part.
        let part = if !state.pose.is_identity() && part.alpha > 0.0 {
            let mut pose = state.pose;
            pose.alpha *= part.alpha;
            Part {
                alpha: pose.alpha,
                pose: Some(pose),
                ..part
            }
        } else {
            part
        };
        let entry: &mut ShapeLook = look.entry(state.key.0).or_default();
        match state.key.1 {
            None => entry.whole = Some(part),
            Some(range) => entry.paragraphs.push((range, part)),
        }
    }
    look
}
