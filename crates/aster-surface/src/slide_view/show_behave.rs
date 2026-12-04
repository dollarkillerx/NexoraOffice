//! Playing an effect from its behaviours: what a shape looks like a given
//! time after an effect on it started.
//!
//! The behaviours of an effect (`aster_slides::behave`) are evaluated one
//! after another; each one that is active at the time writes to a channel
//! (the shape's centre, size, turn, opacity, colours, visibility, the part
//! of it that shows), the last writer of a channel wins, and what
//! several write to the "added up" channels (a motion path, a scale, a turn
//! by an angle, a fade) is combined. The result is a [`Played`]: whether
//! the effect says the shape is visible, and a [`ShapePose`] the drawing
//! applies.
//!
//! Numbers PowerPoint animates are shares of the slide: `ppt_x` and
//! `ppt_y` the shape's centre, `ppt_w` and `ppt_h` its size.

use aster_slides::behave::{
    Attr, Behaviour, BehaviourKind, Calc, Colour, Expr, Filter, Key, SetValue, Vars, flatten_path,
    mix, point_along,
};
use aster_slides::{Effect, EffectClass};

use super::show_masks::Reveal;

/// The shape as designed, in shares of the slide, and the colours that
/// colour behaviours start from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Statics {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub fill: Option<[u8; 3]>,
    pub line: Option<[u8; 3]>,
}

/// A mask while it is playing: which filter, and how much of the shape
/// shows (0 to 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Mask {
    pub filter: Filter,
    pub reveal: f32,
}

/// How effects have moved, turned, scaled, faded and coloured a shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ShapePose {
    /// The shift of the centre, in shares of the page's width and height.
    pub dx: f64,
    pub dy: f64,
    /// Scale of the size (1 as designed).
    pub sx: f64,
    pub sy: f64,
    /// Turn, in degrees, clockwise.
    pub rot: f64,
    pub alpha: f32,
    pub mask: Option<Mask>,
    pub fill: Option<[u8; 3]>,
    pub line: Option<[u8; 3]>,
    pub text: Option<[u8; 3]>,
    /// What scale and turn are about: the centre of a group (in shares of
    /// the page) rather than the shape's own.
    pub pivot: Option<(f64, f64)>,
}

impl Default for ShapePose {
    fn default() -> Self {
        Self {
            dx: 0.0,
            dy: 0.0,
            sx: 1.0,
            sy: 1.0,
            rot: 0.0,
            alpha: 1.0,
            mask: None,
            fill: None,
            line: None,
            text: None,
            pivot: None,
        }
    }
}

impl ShapePose {
    /// Whether drawing with it is the same as drawing without.
    pub fn is_identity(&self) -> bool {
        const E: f64 = 1e-6;
        self.dx.abs() < E
            && self.dy.abs() < E
            && (self.sx - 1.0).abs() < E
            && (self.sy - 1.0).abs() < E
            && self.rot.abs() < E
            && self.alpha >= 1.0
            && self.mask.is_none()
            && self.fill.is_none()
            && self.line.is_none()
            && self.text.is_none()
    }

    /// What this pose makes of a shape that `before` has already changed:
    /// shifts and turns add, scales multiply, colours and the mask of the
    /// later one count.
    pub fn after(&self, before: &ShapePose) -> ShapePose {
        ShapePose {
            dx: self.dx + before.dx,
            dy: self.dy + before.dy,
            sx: self.sx * before.sx,
            sy: self.sy * before.sy,
            rot: self.rot + before.rot,
            alpha: self.alpha * before.alpha,
            mask: self.mask.or(before.mask),
            fill: self.fill.or(before.fill),
            line: self.line.or(before.line),
            text: self.text.or(before.text),
            pivot: self.pivot.or(before.pivot),
        }
    }
}

/// What one effect makes of a shape at a time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Played {
    /// What an active `set` of visibility says.
    pub visible: Option<bool>,
    pub pose: ShapePose,
}

/// Whether the effect has a behaviour that sets the visibility.
pub(super) fn sets_visibility(effect: &Effect) -> bool {
    effect.behaviours.iter().any(|b| {
        matches!(
            b.kind,
            BehaviourKind::Set {
                attr: Attr::Visibility,
                ..
            }
        )
    })
}

/// Whether the shape is visible `t_ms` after the effect started, given how
/// its behaviours played and whether it is over: the shape's visibility
/// before the effect says `before`.
pub(super) fn visible_during(effect: &Effect, played: &Played, over: bool, before: bool) -> bool {
    match effect.class {
        EffectClass::Entrance => {
            if over {
                true
            } else if sets_visibility(effect) {
                played.visible == Some(true)
            } else {
                true
            }
        }
        EffectClass::Exit => {
            if over {
                false
            } else {
                played.visible != Some(false)
            }
        }
        _ => played.visible.unwrap_or(before),
    }
}

/// How long the effect runs: where `Effect::duration_ms` ends.
pub(super) fn is_over(effect: &Effect, t_ms: f64) -> bool {
    !effect.is_endless() && t_ms >= f64::from(effect.duration_ms)
}

/// Play the effect `t_ms` after it started (`f64::INFINITY`: for ever
/// after).
pub(super) fn play(effect: &Effect, statics: &Statics, t_ms: f64) -> Played {
    let mut channels = Channels::default();
    for behaviour in &effect.behaviours {
        let Some(p) = behaviour.timing.progress_at(t_ms) else {
            continue;
        };
        channels.apply(behaviour, f64::from(p), statics);
    }
    channels.finish(statics)
}

#[derive(Default)]
struct Channels {
    x: Option<f64>,
    y: Option<f64>,
    w: Option<f64>,
    h: Option<f64>,
    rot_to: Option<f64>,
    rot_by: f64,
    opacity: Option<f64>,
    visible: Option<bool>,
    scale: Option<(f64, f64)>,
    motion: (f64, f64),
    /// The product of the fades, once there is one.
    fade: Option<f64>,
    mask: Option<Mask>,
    fill: Option<[u8; 3]>,
    line: Option<[u8; 3]>,
    text: Option<[u8; 3]>,
}

impl Channels {
    fn apply(&mut self, behaviour: &Behaviour, p: f64, st: &Statics) {
        let vars = Vars {
            x: st.x,
            y: st.y,
            w: st.w,
            h: st.h,
            progress: p,
        };
        match &behaviour.kind {
            BehaviourKind::Set { attr, value } => match (attr, value) {
                (Attr::Visibility, SetValue::Visible(v)) => self.visible = Some(*v),
                (Attr::FillColour, SetValue::Colour(Colour::Rgb(c))) => self.fill = Some(*c),
                (Attr::LineColour, SetValue::Colour(Colour::Rgb(c))) => self.line = Some(*c),
                (Attr::TextColour, SetValue::Colour(Colour::Rgb(c))) => self.text = Some(*c),
                (_, SetValue::Number(expr)) => {
                    if let Some(v) = expr.eval(&vars) {
                        self.number(attr, v);
                    }
                }
                _ => {}
            },
            BehaviourKind::Anim {
                attr,
                calc,
                keys,
                from,
                to,
                by,
                sum,
            } => {
                let base = self.current(attr, st);
                let value = if keys.is_empty() {
                    simple(from.as_ref(), to.as_ref(), by.as_ref(), base, p, &vars)
                } else {
                    keyed(keys, *calc, p, &vars)
                };
                if let Some(v) = value {
                    let add = *sum && keys.is_empty() && from.is_none() && to.is_none();
                    if add {
                        // `by` alone adds to what the attribute is.
                        let by = by.as_ref().and_then(|e| e.eval(&vars)).unwrap_or(0.0);
                        self.number(attr, base + by * p);
                    } else {
                        self.number(attr, v);
                    }
                }
            }
            BehaviourKind::Filter { filter, enter } => {
                let reveal = if *enter { p } else { 1.0 - p };
                match filter {
                    Filter::Fade | Filter::Other => self.alpha_by(reveal),
                    _ => {
                        if reveal < 1.0 {
                            self.mask = Some(Mask {
                                filter: *filter,
                                reveal: reveal as f32,
                            });
                        }
                    }
                }
            }
            BehaviourKind::Scale { from, to, by } => {
                let value = match (from, to, by) {
                    (Some(f), Some(t), _) => Some((lerp(f.0, t.0, p), lerp(f.1, t.1, p))),
                    (None, Some(t), _) => Some((lerp(1.0, t.0, p), lerp(1.0, t.1, p))),
                    (Some(f), None, Some(b)) => {
                        Some((lerp(f.0, f.0 * b.0, p), lerp(f.1, f.1 * b.1, p)))
                    }
                    (None, None, Some(b)) => Some((lerp(1.0, b.0, p), lerp(1.0, b.1, p))),
                    _ => None,
                };
                if let Some((sx, sy)) = value {
                    let (ax, ay) = self.scale.unwrap_or((1.0, 1.0));
                    self.scale = Some((ax * sx.max(0.0), ay * sy.max(0.0)));
                }
            }
            BehaviourKind::Rotate { from, to, by } => {
                let degrees = match (from, to, by) {
                    (Some(f), Some(t), _) => Some(lerp(*f, *t, p)),
                    (None, Some(t), _) => Some(*t * p),
                    (Some(f), None, Some(b)) => Some(*f + *b * p),
                    (None, None, Some(b)) => Some(*b * p),
                    _ => None,
                };
                if let Some(d) = degrees {
                    self.rot_by += d;
                }
            }
            BehaviourKind::Motion { path } => {
                let points = flatten_path(path);
                let (dx, dy) = point_along(&points, p);
                self.motion.0 += dx;
                self.motion.1 += dy;
            }
            BehaviourKind::Colour { attr, from, to, by } => {
                let rgb = |c: &Option<Colour>| match c {
                    Some(Colour::Rgb(c)) => Some(*c),
                    _ => None,
                };
                let base = match attr {
                    Attr::FillColour => st.fill,
                    Attr::LineColour => st.line,
                    _ => None,
                };
                let start = rgb(from).or(base);
                let value = match (start, rgb(to), by) {
                    (Some(a), Some(b), _) => Some(mix(a, b, p)),
                    (None, Some(b), _) => Some(b),
                    (Some(a), None, Some(by)) => {
                        let channel = |v: u8, d: f64| {
                            (f64::from(v) + d * 255.0 * p).round().clamp(0.0, 255.0) as u8
                        };
                        Some([
                            channel(a[0], by[0]),
                            channel(a[1], by[1]),
                            channel(a[2], by[2]),
                        ])
                    }
                    _ => None,
                };
                if let Some(c) = value {
                    match attr {
                        Attr::FillColour => self.fill = Some(c),
                        Attr::LineColour => self.line = Some(c),
                        Attr::TextColour => self.text = Some(c),
                        _ => {}
                    }
                }
            }
            BehaviourKind::Other => {}
        }
    }

    fn alpha_by(&mut self, share: f64) {
        self.fade = Some(self.fade.unwrap_or(1.0) * share);
    }

    /// What the channel says now, for a behaviour that goes on from it.
    fn current(&self, attr: &Attr, st: &Statics) -> f64 {
        match attr {
            Attr::X => self.x.unwrap_or(st.x),
            Attr::Y => self.y.unwrap_or(st.y),
            Attr::W => self.w.unwrap_or(st.w),
            Attr::H => self.h.unwrap_or(st.h),
            Attr::Rotation => self.rot_to.unwrap_or(0.0),
            Attr::Opacity => self.opacity.unwrap_or(1.0),
            _ => 0.0,
        }
    }

    fn number(&mut self, attr: &Attr, value: f64) {
        match attr {
            Attr::X => self.x = Some(value),
            Attr::Y => self.y = Some(value),
            Attr::W => self.w = Some(value),
            Attr::H => self.h = Some(value),
            Attr::Rotation => self.rot_to = Some(value),
            Attr::Opacity => self.opacity = Some(value.clamp(0.0, 1.0)),
            _ => {}
        }
    }

    fn finish(self, st: &Statics) -> Played {
        let mut pose = ShapePose {
            dx: self.x.map_or(0.0, |x| x - st.x) + self.motion.0,
            dy: self.y.map_or(0.0, |y| y - st.y) + self.motion.1,
            rot: self.rot_to.unwrap_or(0.0) + self.rot_by,
            mask: self.mask,
            fill: self.fill,
            line: self.line,
            text: self.text,
            ..ShapePose::default()
        };
        // A size that is asked for is a scale of the size it has.
        let mut sx = if st.w > 1e-9 {
            self.w.map_or(1.0, |w| w / st.w)
        } else {
            1.0
        };
        let mut sy = if st.h > 1e-9 {
            self.h.map_or(1.0, |h| h / st.h)
        } else {
            1.0
        };
        if let Some((ax, ay)) = self.scale {
            sx *= ax;
            sy *= ay;
        }
        pose.sx = sx.clamp(0.0, 1000.0);
        pose.sy = sy.clamp(0.0, 1000.0);
        // Fades and opacity: the fade of a filter and an opacity set
        // multiply.
        let fade = self.fade.unwrap_or(1.0);
        pose.alpha = (fade * self.opacity.unwrap_or(1.0)).clamp(0.0, 1.0) as f32;
        Played {
            visible: self.visible,
            pose,
        }
    }
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// A number animated from `from`, to `to`, by `by`: the value at `p`.
fn simple(
    from: Option<&Expr>,
    to: Option<&Expr>,
    by: Option<&Expr>,
    base: f64,
    p: f64,
    vars: &Vars,
) -> Option<f64> {
    let eval = |e: Option<&Expr>| e.and_then(|e| e.eval(vars));
    match (from, to, by) {
        (Some(_), Some(_), _) => Some(lerp(eval(from)?, eval(to)?, p)),
        (None, Some(_), _) => Some(lerp(base, eval(to)?, p)),
        (Some(_), None, Some(_)) => {
            let f = eval(from)?;
            Some(lerp(f, f + eval(by)?, p))
        }
        (None, None, Some(_)) => Some(lerp(base, base + eval(by)?, p)),
        (Some(_), None, None) => eval(from),
        (None, None, None) => None,
    }
}

/// A number through keyframes. The keys' values are interpolated (or
/// stepped); a key's formula turns that number, which it calls `$`, into
/// the value.
fn keyed(keys: &[Key], calc: Calc, p: f64, vars: &Vars) -> Option<f64> {
    let at = |key: &Key| f64::from(key.at);
    // The keys that have a value.
    let usable: Vec<(&Key, Option<f64>)> = keys
        .iter()
        .map(|k| {
            (
                k,
                k.value.as_ref().and_then(|v| {
                    v.eval(&Vars {
                        progress: p,
                        ..*vars
                    })
                }),
            )
        })
        .collect();
    // The last key at or before p, and the next.
    let index = usable.iter().rposition(|(k, _)| at(k) <= p).unwrap_or(0);
    let (key, value) = usable.get(index)?;
    let base = match (calc, usable.get(index + 1)) {
        (Calc::Discrete, _) | (_, None) => *value,
        (_, Some((next, next_value))) => {
            let span = at(next) - at(key);
            let t = if span > 1e-9 {
                (p - at(key)) / span
            } else {
                1.0
            };
            match (value, next_value) {
                (Some(a), Some(b)) => Some(lerp(*a, *b, t.clamp(0.0, 1.0))),
                (Some(a), None) => Some(*a),
                _ => None,
            }
        }
    };
    // A formula on a key goes on to the end of the keys, unless a later key
    // has its own.
    let formula = keys[..=index.min(keys.len() - 1)]
        .iter()
        .rev()
        .find_map(|k| k.formula.as_ref());
    match formula {
        Some(formula) => formula.eval(&Vars {
            progress: base.unwrap_or(p),
            ..*vars
        }),
        None if calc == Calc::Formula => None,
        None => base,
    }
}

/// What a mask makes of a shape's frame: for the drawing.
pub(super) fn mask_reveal(mask: &Mask, frame: vello_cpu::kurbo::Rect) -> Reveal {
    super::show_masks::reveal(mask.filter, frame, f64::from(mask.reveal))
}

#[cfg(test)]
#[path = "show_behave_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "show_catalogue_tests.rs"]
mod catalogue_tests;
