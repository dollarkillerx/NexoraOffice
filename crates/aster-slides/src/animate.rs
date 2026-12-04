//! Making animations: the catalogue of effects a person can add, and the
//! edits of a slide's list of effects that need no XML (order, removal,
//! steps and timing).
//!
//! A slide's effects are `Slide::animation`, a list of steps; the flat list
//! of all their effects in order is what a person sees (the animation
//! pane) and what the commands here count by: "effect 3" is the third
//! effect of the slide whatever step it is in. A step is a click and what
//! plays with it, as PowerPoint groups them: it begins with an effect that
//! starts [`Start::OnClick`] and goes on with the effects that start with or
//! after the one before. Every edit here ends in [`Slide::restep`], which
//! cuts the flat list into steps again by those words, and
//! [`Slide::retime`], which works out when each effect starts. The first
//! effect of a slide may start with or after nothing: then the first step
//! plays by itself when the slide appears (`Step::auto`).
//!
//! The XML of an effect is made, patched and read by `aster_ooxml::animate`
//! (the effect carries it, see [`Effect::xml`]); this module has the
//! catalogue, which both sides read.
//!
//! The catalogue offers what was confirmed against effects PowerPoint wrote
//! in real files (the `evidence` of each preset says whether the preset
//! itself or only another direction of it was seen).

use std::sync::Arc;

use crate::Slide;
use crate::show::{AnimationLock, Effect, EffectClass, Start, Step};

/// How sure the XML of a preset is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Evidence {
    /// The whole preset, with this subtype, was seen in a real file.
    Seen,
    /// Another subtype of the same preset was seen, and this one differs
    /// only by the word or the sign the direction gives.
    Sibling,
}

/// A direction or variant of a preset (`p:cTn presetSubtype`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Subtype {
    /// The `presetSubtype` value.
    pub value: u32,
    /// A word the window translates (`from-bottom`, `horizontal`).
    pub key: &'static str,
    pub evidence: Evidence,
}

/// What else a preset asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptionKind {
    None,
    /// A colour ([`Options::color`]).
    Color,
    /// A size in percent of the object's ([`Options::scale`]).
    Scale,
    /// A path ([`Options::path`]).
    Path,
}

/// One effect of the catalogue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preset {
    /// A word the window translates (`fade`, `fly-in`); unique.
    pub key: &'static str,
    pub class: EffectClass,
    /// `presetID`.
    pub preset: u32,
    /// The directions it has, the first the default; one entry with value 0
    /// for a preset without.
    pub subtypes: &'static [Subtype],
    /// How long it plays when added, in milliseconds. 0 for an effect that
    /// happens at once (appear, disappear).
    pub duration_ms: u32,
    /// It can be added for each paragraph of a text.
    pub paragraphs: bool,
    pub option: OptionKind,
}

impl Preset {
    pub fn default_subtype(&self) -> u32 {
        self.subtypes.first().map_or(0, |s| s.value)
    }

    pub fn subtype(&self, value: u32) -> Option<&Subtype> {
        self.subtypes.iter().find(|s| s.value == value)
    }

    /// Whether it plays for no time (so there is no duration to set).
    pub fn instant(&self) -> bool {
        self.duration_ms == 0
    }
}

const fn sub(value: u32, key: &'static str, evidence: Evidence) -> Subtype {
    Subtype {
        value,
        key,
        evidence,
    }
}

use Evidence::{Seen, Sibling};

const NONE: &[Subtype] = &[sub(0, "", Seen)];
const SIDES: &[Subtype] = &[
    sub(4, "from-bottom", Seen),
    sub(8, "from-left", Seen),
    sub(1, "from-top", Seen),
    sub(2, "from-right", Seen),
];
const SIDES_WIPE: &[Subtype] = &[
    sub(4, "from-bottom", Seen),
    sub(8, "from-left", Seen),
    sub(1, "from-top", Sibling),
    sub(2, "from-right", Sibling),
];
const SIDES_PEEK: &[Subtype] = &[
    sub(1, "from-top", Seen),
    sub(8, "from-left", Seen),
    sub(4, "from-bottom", Sibling),
    sub(2, "from-right", Sibling),
];
const BLINDS: &[Subtype] = &[sub(10, "horizontal", Seen), sub(5, "vertical", Sibling)];

macro_rules! preset {
    ($key:literal, $class:ident, $id:literal, $subs:expr, $ms:literal, $paras:literal, $opt:ident) => {
        Preset {
            key: $key,
            class: EffectClass::$class,
            preset: $id,
            subtypes: $subs,
            duration_ms: $ms,
            paragraphs: $paras,
            option: OptionKind::$opt,
        }
    };
}

/// Every effect a person can add.
pub const CATALOGUE: &[Preset] = &[
    preset!("appear", Entrance, 1, NONE, 0, true, None),
    preset!("fade", Entrance, 10, NONE, 500, true, None),
    preset!("fly-in", Entrance, 2, SIDES, 500, true, None),
    preset!("wipe", Entrance, 22, SIDES_WIPE, 500, true, None),
    preset!("blinds", Entrance, 3, BLINDS, 500, true, None),
    preset!("peek-in", Entrance, 12, SIDES_PEEK, 500, true, None),
    preset!(
        "stretch",
        Entrance,
        17,
        &[sub(10, "across", Seen)],
        500,
        true,
        None
    ),
    preset!(
        "zoom",
        Entrance,
        53,
        &[sub(16, "object-center", Seen)],
        500,
        true,
        None
    ),
    preset!("grow-turn", Entrance, 49, NONE, 500, true, None),
    preset!("float-up", Entrance, 42, NONE, 1000, true, None),
    preset!("float-down", Entrance, 47, NONE, 1000, true, None),
    preset!("disappear", Exit, 1, NONE, 0, true, None),
    preset!("fade-out", Exit, 10, NONE, 500, true, None),
    preset!(
        "split-out",
        Exit,
        16,
        &[sub(21, "vertical-in", Seen)],
        500,
        true,
        None
    ),
    preset!("grow-shrink", Emphasis, 6, NONE, 2000, false, Scale),
    preset!(
        "fill-color",
        Emphasis,
        1,
        &[sub(2, "", Seen)],
        2000,
        false,
        Color
    ),
    preset!("path", Path, 0, NONE, 2000, false, Path),
];

/// The preset of a class with this `presetID`, if the catalogue has it.
pub fn find(class: EffectClass, preset: u32) -> Option<&'static Preset> {
    // A path with id 0 is the custom one; the lines of PowerPoint's own
    // list have ids of their own that are not in the catalogue.
    CATALOGUE
        .iter()
        .find(|p| p.class == class && p.preset == preset)
}

pub fn by_key(key: &str) -> Option<&'static Preset> {
    CATALOGUE.iter().find(|p| p.key == key)
}

/// The catalogue entry an effect is, if it is one.
pub fn preset_of(effect: &Effect) -> Option<&'static Preset> {
    find(effect.class, effect.preset)
}

/// The sizes the window offers for "grow/shrink", in percent.
pub const SCALE_CHOICES: [u32; 5] = [25, 50, 150, 200, 400];
/// The size an effect that grows or shrinks gets when none is asked for.
pub const DEFAULT_SCALE: u32 = 150;
/// How far the lines of the path presets go, in shares of the slide.
pub const LINE_LENGTH: f64 = 0.25;

/// The longest and shortest time of an effect, in milliseconds.
pub const MIN_EFFECT_MS: u32 = 10;
pub const MAX_EFFECT_MS: u32 = crate::show::MAX_DURATION_MS;
/// The longest delay.
pub const MAX_DELAY_MS: u32 = 3_600_000;

/// The extras of an effect that asks for some.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// Fill colour effects: red, green, blue.
    pub color: [u8; 3],
    /// Grow/shrink: the size in percent (100 is no change).
    pub scale: u32,
    /// Motion paths: the points, in shares of the slide's width and height
    /// from where the object is (the first is always 0, 0): `animMotion
    /// path="M 0 0 L x y E"`.
    pub path: Vec<(f64, f64)>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            color: [0xFF, 0xC0, 0x00],
            scale: DEFAULT_SCALE,
            path: vec![(0.0, 0.0), (LINE_LENGTH, 0.0)],
        }
    }
}

impl Options {
    /// A path of one straight line from the object to the point `(x, y)`
    /// (shares of the slide).
    pub fn line_to(x: f64, y: f64) -> Self {
        Self {
            path: vec![(0.0, 0.0), (clamp_share(x), clamp_share(y))],
            ..Self::default()
        }
    }

    /// The path of one of the four lines of PowerPoint's list, as long as
    /// [`LINE_LENGTH`].
    pub fn line(direction: LineDirection) -> Self {
        let (x, y) = match direction {
            LineDirection::Up => (0.0, -LINE_LENGTH),
            LineDirection::Down => (0.0, LINE_LENGTH),
            LineDirection::Left => (-LINE_LENGTH, 0.0),
            LineDirection::Right => (LINE_LENGTH, 0.0),
        };
        Self::line_to(x, y)
    }
}

/// The four directions of the line paths.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineDirection {
    Up,
    Down,
    Left,
    Right,
}

/// A path point is kept within a few slides of where it starts.
pub fn clamp_share(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(-10.0, 10.0)
    } else {
        0.0
    }
}

/// What a new effect is.
#[derive(Clone, Debug, PartialEq)]
pub struct NewEffect {
    pub preset: &'static Preset,
    /// `presetSubtype`; one the preset has, else its default is used.
    pub subtype: u32,
    pub options: Options,
    pub start: Start,
    /// The effect's own delay, milliseconds.
    pub delay_ms: u32,
    /// `None`: the preset's.
    pub duration_ms: Option<u32>,
    /// What effects call the shape ([`Slide::effect_id_of`]).
    pub shape: u32,
    /// The paragraphs it is for.
    pub paragraphs: Option<(u32, u32)>,
}

impl NewEffect {
    pub fn new(preset: &'static Preset, shape: u32) -> Self {
        Self {
            preset,
            subtype: preset.default_subtype(),
            options: Options::default(),
            start: Start::OnClick,
            delay_ms: 0,
            duration_ms: None,
            shape,
            paragraphs: None,
        }
    }

    /// The subtype the effect gets: the one asked for if the preset has it.
    pub fn subtype_used(&self) -> u32 {
        if self.preset.subtype(self.subtype).is_some() {
            self.subtype
        } else {
            self.preset.default_subtype()
        }
    }

    /// The duration the effect gets, clamped.
    pub fn duration_used(&self) -> u32 {
        if self.preset.instant() {
            return 1;
        }
        self.duration_ms
            .unwrap_or(self.preset.duration_ms)
            .clamp(MIN_EFFECT_MS, MAX_EFFECT_MS)
    }
}

/// Which way an effect moves in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Earlier,
    Later,
}

/// An effect as the animation pane lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectInfo {
    /// Its place in the slide's flat list of effects.
    pub index: usize,
    /// The number PowerPoint shows for its step: 0 for effects that start
    /// by themselves at the slide's beginning, else the click (1, 2, ...).
    pub click: u32,
    /// Which step of [`Slide::animation`] it is in.
    pub step: usize,
    pub class: EffectClass,
    /// The catalogue entry, `None` for an effect the catalogue does not
    /// have (its `preset` and `subtype` say which).
    pub preset_key: Option<&'static str>,
    pub preset: u32,
    pub subtype: u32,
    /// The key of the subtype (the direction), when the catalogue has it.
    pub subtype_key: Option<&'static str>,
    pub start: Start,
    pub duration_ms: u32,
    pub delay_ms: u32,
    pub shape: u32,
    /// The shape's place in `Slide::shapes`, when it is a shape of the
    /// slide (not a group or one that is gone).
    pub shape_index: Option<usize>,
    pub paragraphs: Option<(u32, u32)>,
    /// The effect's shape or text is still there, so it plays.
    pub plays: bool,
    /// The duration can be set (not an instant effect).
    pub duration_editable: bool,
    /// Whether the catalogue can change its direction or replace it.
    pub in_catalogue: bool,
}

/// The groups of a step as PowerPoint nests them: an effect that starts
/// after the one before begins a group; the others join the group they
/// follow. Each is its first place and end place in `step.effects`, with
/// when the group begins after the step does (the end of the group before it:
/// the latest end of its effects, an effect that plays for no time ending
/// where it begins).
pub fn step_groups(step: &Step) -> Vec<(u32, std::ops::Range<usize>)> {
    let mut out: Vec<(u32, std::ops::Range<usize>)> = Vec::new();
    let mut base = 0u32;
    let mut group_start = 0usize;
    let mut group_end = 0u32;
    for (i, effect) in step.effects.iter().enumerate() {
        if i > 0 && effect.start == Start::AfterPrevious {
            out.push((base, group_start..i));
            base = group_end;
            group_start = i;
            group_end = 0;
        }
        let length = if effect.duration_ms > 1 {
            effect.duration_ms
        } else {
            0
        };
        let end = base
            .saturating_add(effect.own_delay_ms)
            .saturating_add(length);
        group_end = group_end.max(end);
    }
    if !step.effects.is_empty() {
        out.push((base, group_start..step.effects.len()));
    }
    out
}

impl Slide {
    // --- The flat list ---

    /// How many effects the slide has.
    pub fn effect_count(&self) -> usize {
        self.animation.iter().map(|s| s.effects.len()).sum()
    }

    /// The effect at `index` of the flat list.
    pub fn effect(&self, index: usize) -> Option<&Effect> {
        let (step, at) = self.effect_position(index)?;
        self.animation.get(step)?.effects.get(at)
    }

    pub fn effect_mut(&mut self, index: usize) -> Option<&mut Effect> {
        let (step, at) = self.effect_position(index)?;
        self.animation.get_mut(step)?.effects.get_mut(at)
    }

    /// The step and the place in it of the effect at `index`.
    pub fn effect_position(&self, index: usize) -> Option<(usize, usize)> {
        let mut left = index;
        for (step, s) in self.animation.iter().enumerate() {
            if left < s.effects.len() {
                return Some((step, left));
            }
            left -= s.effects.len();
        }
        None
    }

    /// Every effect, in order.
    pub fn effects(&self) -> impl Iterator<Item = &Effect> {
        self.animation.iter().flat_map(|s| s.effects.iter())
    }

    /// Whether the effects can be edited: they can unless the timing of the
    /// slide as read is built in a way saving would not keep.
    pub fn animation_editable(&self) -> Result<(), AnimationLock> {
        match self.animation_lock {
            None => Ok(()),
            Some(lock) => Err(lock),
        }
    }

    // --- Steps and times ---

    /// Cut the flat list of effects into steps again: a new step at each
    /// effect that starts on a click; the first effect of the slide, when it
    /// does not, starts a step that plays by itself. Steps left empty go.
    pub fn restep(&mut self) {
        let all: Vec<Effect> = std::mem::take(&mut self.animation)
            .into_iter()
            .flat_map(|s| s.effects)
            .collect();
        let mut steps: Vec<Step> = Vec::new();
        for effect in all {
            if effect.start == Start::OnClick || steps.is_empty() {
                steps.push(Step {
                    auto: effect.start != Start::OnClick,
                    effects: vec![effect],
                });
            } else if let Some(step) = steps.last_mut() {
                step.effects.push(effect);
            }
        }
        self.animation = steps;
    }

    /// Work out `delay_ms` of every effect: when it starts after its step
    /// does. An effect that starts with the one before begins when the
    /// group it is in does; one that starts after the one before begins
    /// when everything of the group before it has finished (an effect that
    /// plays for no time ends where it begins). Its own delay is added.
    pub fn retime(&mut self) {
        for step in &mut self.animation {
            for (base, range) in step_groups(step) {
                for effect in &mut step.effects[range] {
                    effect.delay_ms = base.saturating_add(effect.own_delay_ms);
                }
            }
        }
    }

    // --- Edits ---

    /// The effects as one list, the steps taken apart.
    fn take_flat(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.animation)
            .into_iter()
            .flat_map(|s| s.effects)
            .collect()
    }

    /// Put a flat list back: cut into steps, timed.
    fn set_flat(&mut self, flat: Vec<Effect>) {
        self.animation = vec![Step {
            effects: flat,
            auto: false,
        }];
        self.restep();
        self.retime();
    }

    /// Put `effect` at the end of the slide's effects.
    pub fn push_effect(&mut self, effect: Effect) {
        self.insert_effect(self.effect_count(), effect);
    }

    /// Put `effect` at `index` of the flat list (the end when too big).
    /// Returns the place it has.
    pub fn insert_effect(&mut self, index: usize, effect: Effect) -> usize {
        let index = index.min(self.effect_count());
        let mut flat = self.take_flat();
        flat.insert(index, effect);
        self.set_flat(flat);
        index
    }

    /// Take the effect at `index` out. The effects after it that started
    /// with or after it now follow the effect before it, or, when there is
    /// none, start by themselves; one that says "on click" begins a step
    /// as before.
    pub fn remove_effect(&mut self, index: usize) -> bool {
        if index >= self.effect_count() {
            return false;
        }
        let mut flat = self.take_flat();
        flat.remove(index);
        self.set_flat(flat);
        true
    }

    /// Take out every effect that is for the shape the effects call `id`.
    pub fn remove_effects_with_id(&mut self, id: u32) -> bool {
        let flat = self.take_flat();
        let before = flat.len();
        let flat: Vec<Effect> = flat.into_iter().filter(|e| e.shape != id).collect();
        let changed = flat.len() != before;
        self.set_flat(flat);
        changed
    }

    /// Move the effect at `index` one place earlier or later in the flat
    /// list. Returns where it is now, `None` when it cannot move (it is at
    /// the end it moves towards).
    pub fn move_effect(&mut self, index: usize, to: Move) -> Option<usize> {
        let target = match to {
            Move::Earlier => index.checked_sub(1)?,
            Move::Later => index + 1,
        };
        self.move_effect_to(index, target)
    }

    /// Move the effect at `index` to `position` of the flat list (where it
    /// ends up). The effect keeps its start word, so it joins the step that
    /// is before it in the new place; one that starts on a click begins a
    /// step of its own there, and the effects that followed it in its old
    /// step now follow the effect that was before it. An effect that starts
    /// with or after something and is moved to the front starts by itself
    /// (an automatic first step). Returns the new place; `None` when
    /// nothing moved.
    pub fn move_effect_to(&mut self, index: usize, position: usize) -> Option<usize> {
        let count = self.effect_count();
        if index >= count || position >= count || index == position {
            return None;
        }
        let mut flat = self.take_flat();
        let effect = flat.remove(index);
        flat.insert(position, effect);
        self.set_flat(flat);
        Some(position)
    }

    // --- What the animation pane shows ---

    /// The flat list of effects for the animation pane.
    pub fn effect_infos(&self) -> Vec<EffectInfo> {
        let mut out = Vec::new();
        let mut click = 0u32;
        let mut index = 0usize;
        for (step_index, step) in self.animation.iter().enumerate() {
            if !step.auto {
                click += 1;
            }
            let number = if step.auto { 0 } else { click };
            for effect in &step.effects {
                let preset = preset_of(effect);
                out.push(EffectInfo {
                    index,
                    click: number,
                    step: step_index,
                    class: effect.class,
                    preset_key: preset.map(|p| p.key),
                    preset: effect.preset,
                    subtype: effect.subtype,
                    subtype_key: preset
                        .and_then(|p| p.subtype(effect.subtype))
                        .map(|s| s.key),
                    start: effect.start,
                    duration_ms: effect.duration_ms,
                    delay_ms: effect.own_delay_ms,
                    shape: effect.shape,
                    shape_index: self.shape_with_id(effect.shape),
                    paragraphs: effect.paragraphs,
                    plays: self.effect_applies(effect),
                    duration_editable: !preset.is_some_and(Preset::instant)
                        && !(preset.is_none() && effect.duration_ms <= 1),
                    in_catalogue: preset.is_some(),
                });
                index += 1;
            }
        }
        out
    }

    /// The indices (in the flat list) of the effects of shape `index`.
    pub fn effects_of_shape(&self, index: usize) -> Vec<usize> {
        let Some(id) = self.effect_id_of(index) else {
            return Vec::new();
        };
        self.effects_with_id(id)
    }

    /// The indices of the effects that name `id`.
    pub fn effects_with_id(&self, id: u32) -> Vec<usize> {
        self.effects()
            .enumerate()
            .filter(|(_, e)| e.shape == id)
            .map(|(i, _)| i)
            .collect()
    }

    /// The numbers PowerPoint shows next to shape `index`: the click of
    /// each of its effects, in order, without repeats.
    pub fn shape_badges(&self, index: usize) -> Vec<u32> {
        let mut out: Vec<u32> = Vec::new();
        let ids = self.effects_of_shape(index);
        for info in self.effect_infos() {
            if ids.contains(&info.index) && !out.contains(&info.click) {
                out.push(info.click);
            }
        }
        out
    }

    /// Give every shape that has effects named by an id of its own (a copy,
    /// or a new shape) its [`crate::Shape::anim_id`]; returns it. `None`
    /// for a shape that cannot have one (inherited from the layout).
    pub fn ensure_effect_id(&mut self, index: usize) -> Option<u32> {
        if let Some(id) = self.effect_id_of(index) {
            return Some(id);
        }
        let shape = self.shapes.get(index)?;
        // A shape of the file is named by the id it has there; one that has
        // none cannot be (nothing could carry the effect to the file).
        if shape.inherited || shape.source.as_ref().is_some_and(|s| !s.copy) {
            return None;
        }
        let id = self.free_effect_id();
        self.shapes.get_mut(index)?.anim_id = id;
        Some(id)
    }

    /// An id no shape of the slide has in the file or among its effect ids,
    /// and no effect names: counted down from the top of the range.
    pub fn free_effect_id(&self) -> u32 {
        let taken = |id: u32| {
            self.shapes
                .iter()
                .any(|s| s.anim_id == id || s.source.as_ref().is_some_and(|source| source.id == id))
                || self.effects().any(|e| e.shape == id)
                || self
                    .groups
                    .iter()
                    .any(|g| g.source.as_ref().is_some_and(|s| s.id == id))
        };
        let mut id = u32::MAX;
        while id > 1 && taken(id) {
            id -= 1;
        }
        id
    }

    /// Make shape `copy` (a copy of `original` in `self.shapes`) have
    /// effects like the ones of `original`'s, each right after the original's
    /// own and starting with the original's (so they play together): the
    /// copies of effects that start on a click start with the previous
    /// instead. Returns how many were made. The copy's `xml` is the
    /// original's with the shape named by the copy's id, written by
    /// `aster_ooxml::animate::retarget`, which the caller passes.
    pub fn copy_effects(
        &mut self,
        original: usize,
        copy: usize,
        mut retarget: impl FnMut(&Effect, u32) -> Option<Effect>,
    ) -> usize {
        let Some(from) = self.effect_id_of(original) else {
            return 0;
        };
        if self.animation_editable().is_err() {
            return 0;
        }
        let ids = self.effects_with_id(from);
        if ids.is_empty() {
            return 0;
        }
        let Some(to) = self.ensure_effect_id(copy) else {
            return 0;
        };
        let mut made = 0;
        // From the last so that earlier places stay right.
        for &i in ids.iter().rev() {
            let Some(effect) = self.effect(i).cloned() else {
                continue;
            };
            let Some(mut twin) = retarget(&effect, to) else {
                continue;
            };
            twin.start = Start::WithPrevious;
            if let Some(xml) = &twin.xml {
                twin.xml = Some(Arc::from(xml.as_ref()));
            }
            let mut flat = self.take_flat();
            flat.insert((i + 1).min(flat.len()), twin);
            self.animation = vec![Step {
                effects: flat,
                auto: false,
            }];
            made += 1;
        }
        self.restep();
        self.retime();
        made
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Frame, Geometry, Role, Shape};

    fn fx(shape: u32, start: Start, delay: u32, duration: u32) -> Effect {
        Effect {
            shape,
            start,
            own_delay_ms: delay,
            duration_ms: duration,
            delay_ms: delay,
            ..Default::default()
        }
    }

    fn slide(list: Vec<Effect>) -> Slide {
        let mut slide = Slide {
            animation: vec![Step {
                effects: list,
                auto: false,
            }],
            ..Default::default()
        };
        slide.restep();
        slide.retime();
        slide
    }

    fn starts(slide: &Slide) -> Vec<Vec<(u32, Start)>> {
        slide
            .animation
            .iter()
            .map(|s| s.effects.iter().map(|e| (e.shape, e.start)).collect())
            .collect()
    }

    #[test]
    fn the_catalogue_is_consistent() {
        let mut keys = std::collections::HashSet::new();
        for p in CATALOGUE {
            assert!(keys.insert(p.key), "{}", p.key);
            assert!(!p.subtypes.is_empty());
            assert_eq!(by_key(p.key).unwrap().preset, p.preset);
            if p.class != EffectClass::Path {
                assert_eq!(find(p.class, p.preset).unwrap().key, p.key);
            }
            for s in p.subtypes {
                assert!(p.subtype(s.value).is_some());
            }
        }
    }

    #[test]
    fn steps_follow_the_start_words() {
        use Start::*;
        let s = slide(vec![
            fx(1, OnClick, 0, 500),
            fx(2, WithPrevious, 100, 500),
            fx(3, AfterPrevious, 0, 500),
            fx(4, OnClick, 0, 1),
            fx(5, AfterPrevious, 200, 500),
        ]);
        assert_eq!(
            starts(&s),
            vec![
                vec![(1, OnClick), (2, WithPrevious), (3, AfterPrevious)],
                vec![(4, OnClick), (5, AfterPrevious)]
            ]
        );
        // The after effect begins when the group before it ends: effect 2
        // ends at 100 + 500.
        assert_eq!(s.animation[0].effects[2].delay_ms, 600);
        // Effect 4 takes no time: effect 5 starts at its own delay.
        assert_eq!(s.animation[1].effects[1].delay_ms, 200);
        assert!(!s.animation[0].auto);
    }

    #[test]
    fn a_first_effect_that_starts_by_itself_makes_an_automatic_step() {
        use Start::*;
        let s = slide(vec![fx(1, AfterPrevious, 0, 500), fx(2, OnClick, 0, 500)]);
        assert_eq!(s.animation.len(), 2);
        assert!(s.animation[0].auto);
        assert!(!s.animation[1].auto);
        let infos = s.effect_infos();
        assert_eq!(infos[0].click, 0);
        assert_eq!(infos[1].click, 1);
    }

    #[test]
    fn moving_a_click_effect_hands_its_followers_to_the_step_before() {
        use Start::*;
        let mut s = slide(vec![
            fx(1, OnClick, 0, 500),
            fx(2, OnClick, 0, 500),
            fx(3, WithPrevious, 0, 500),
            fx(4, OnClick, 0, 500),
        ]);
        // Effect 2 (a click) goes to the end: effect 3 now follows effect 1.
        assert_eq!(s.move_effect_to(1, 3), Some(3));
        assert_eq!(
            starts(&s),
            vec![
                vec![(1, OnClick), (3, WithPrevious)],
                vec![(4, OnClick)],
                vec![(2, OnClick)]
            ]
        );
        // A follower moved first becomes an automatic step.
        assert_eq!(s.move_effect_to(1, 0), Some(0));
        assert_eq!(s.animation[0].effects[0].shape, 3);
        assert!(s.animation[0].auto);
        // Nothing moves past the ends.
        assert_eq!(s.move_effect(0, Move::Earlier), None);
        let last = s.effect_count() - 1;
        assert_eq!(s.move_effect(last, Move::Later), None);
        assert_eq!(s.move_effect(0, Move::Later), Some(1));
    }

    #[test]
    fn removing_an_effect_regroups() {
        use Start::*;
        let mut s = slide(vec![
            fx(1, OnClick, 0, 500),
            fx(2, WithPrevious, 0, 500),
            fx(3, OnClick, 0, 500),
        ]);
        assert!(s.remove_effect(0));
        // The follower is first now: it starts by itself.
        assert_eq!(
            starts(&s),
            vec![vec![(2, WithPrevious)], vec![(3, OnClick)]]
        );
        assert!(s.animation[0].auto);
        assert!(!s.remove_effect(9));
        assert!(s.remove_effects_with_id(3));
        assert!(!s.remove_effects_with_id(3));
        assert_eq!(s.effect_count(), 1);
    }

    #[test]
    fn badges_and_infos() {
        use Start::*;
        let mut s = slide(vec![
            fx(10, OnClick, 0, 500),
            fx(11, OnClick, 0, 500),
            fx(10, OnClick, 0, 500),
        ]);
        let mut shape = Shape::new(Frame::default(), Geometry::Rect, Role::Shape);
        shape.anim_id = 10;
        s.shapes.push(shape);
        assert_eq!(s.shape_badges(0), vec![1, 3]);
        assert_eq!(s.effects_of_shape(0), vec![0, 2]);
        let infos = s.effect_infos();
        assert_eq!(infos.len(), 3);
        assert_eq!(infos[2].click, 3);
        assert_eq!(infos[0].shape_index, Some(0));
        assert_eq!(infos[1].shape_index, None);
        assert!(!infos[1].plays);
    }

    #[test]
    fn free_ids_avoid_the_files_and_effects() {
        let mut s = slide(vec![fx(u32::MAX, Start::OnClick, 0, 500)]);
        let mut shape = Shape::new(Frame::default(), Geometry::Rect, Role::Shape);
        shape.anim_id = u32::MAX - 1;
        s.shapes.push(shape);
        assert_eq!(s.free_effect_id(), u32::MAX - 2);
        s.shapes
            .push(Shape::new(Frame::default(), Geometry::Rect, Role::Shape));
        assert_eq!(s.ensure_effect_id(1), Some(u32::MAX - 2));
        assert_eq!(s.ensure_effect_id(1), Some(u32::MAX - 2));
    }
}
