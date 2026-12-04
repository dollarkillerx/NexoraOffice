//! What a slide does in a slide show: the transition into it and its
//! animation steps.
//!
//! Both are read from the file (`p:transition`, `p:timing`) and are not
//! edited here except for the transition (`set_transition`) and for
//! taking animations away; saving keeps the file's own elements as they
//! were whenever nothing changed.
//!
//! Shapes are named in effects by the id the file gives them
//! ([`crate::ShapeSource::id`]), which is what `p:spTgt` uses.

use crate::behave::Behaviour;
use crate::{Presentation, Shape, Slide};

/// The look of the change from the slide before to this one.
#[derive(Clone, Debug, PartialEq)]
pub struct Transition {
    pub kind: TransitionKind,
    /// `None`: the kind's default.
    pub direction: Option<Direction>,
    /// Fade and reveal: through black rather than a cross-fade.
    pub through_black: bool,
    /// How long it plays, in milliseconds.
    pub duration_ms: u32,
    /// A click (or key) moves on.
    pub on_click: bool,
    /// The slide moves on by itself after this long (from the end of its
    /// last animation step).
    pub after_ms: Option<u32>,
}

impl Transition {
    pub fn new(kind: TransitionKind) -> Self {
        Self {
            kind,
            direction: None,
            through_black: false,
            duration_ms: DEFAULT_DURATION_MS,
            on_click: true,
            after_ms: None,
        }
    }

    /// The direction it plays in, the kind's default when the file says none.
    pub fn direction_or_default(&self) -> Option<Direction> {
        self.direction.or_else(|| self.kind.default_direction())
    }
}

impl Default for Transition {
    fn default() -> Self {
        Self::new(TransitionKind::Fade)
    }
}

/// The duration of a transition that says none: PowerPoint's "medium".
pub const DEFAULT_DURATION_MS: u32 = 750;
/// The longest transition or effect time taken from a file (a damaged one
/// could say weeks). The longest time an effect can be given by an edit
/// ([`crate::animate::MAX_EFFECT_MS`]) is the same number, so that what is
/// written is what is read back and what the show plays.
pub const MAX_DURATION_MS: u32 = 600_000;

/// The classic `spd` values in milliseconds: fast, medium, slow.
pub fn speed_ms(spd: &str) -> u32 {
    match spd {
        "fast" => 500,
        "slow" => 1000,
        _ => DEFAULT_DURATION_MS,
    }
}

/// The classic `spd` word nearest to a duration.
pub fn speed_word(ms: u32) -> &'static str {
    if ms <= 625 {
        "fast"
    } else if ms <= 875 {
        "med"
    } else {
        "slow"
    }
}

/// Which way a transition goes. The meaning depends on the kind: for
/// push, cover and pull the way things move; for wipe the way its edge
/// moves; for split, blinds and the like the orientation and, for split
/// and zoom, in or out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
    LeftUp,
    RightUp,
    LeftDown,
    RightDown,
    Horizontal,
    Vertical,
    In,
    Out,
    Center,
    /// Split: the two halves meet in the middle / part from it, across or
    /// down.
    HorizontalIn,
    HorizontalOut,
    VerticalIn,
    VerticalOut,
}

impl Direction {
    /// The word the file uses for the `dir` attribute; the two words of a
    /// split are in [`Direction::split_words`].
    pub fn word(self) -> &'static str {
        match self {
            Self::Left => "l",
            Self::Right => "r",
            Self::Up => "u",
            Self::Down => "d",
            Self::LeftUp => "lu",
            Self::RightUp => "ru",
            Self::LeftDown => "ld",
            Self::RightDown => "rd",
            Self::Horizontal | Self::HorizontalIn | Self::HorizontalOut => "horz",
            Self::Vertical | Self::VerticalIn | Self::VerticalOut => "vert",
            Self::In => "in",
            Self::Out => "out",
            Self::Center => "center",
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        Some(match word {
            "l" | "left" => Self::Left,
            "r" | "right" => Self::Right,
            "u" | "up" => Self::Up,
            "d" | "down" => Self::Down,
            "lu" => Self::LeftUp,
            "ru" => Self::RightUp,
            "ld" => Self::LeftDown,
            "rd" => Self::RightDown,
            "horz" => Self::Horizontal,
            "vert" => Self::Vertical,
            "in" => Self::In,
            "out" => Self::Out,
            "center" => Self::Center,
            _ => return None,
        })
    }

    /// A split's `orient` and `dir` words.
    pub fn split_words(self) -> Option<(&'static str, &'static str)> {
        Some(match self {
            Self::HorizontalIn => ("horz", "in"),
            Self::HorizontalOut => ("horz", "out"),
            Self::VerticalIn => ("vert", "in"),
            Self::VerticalOut => ("vert", "out"),
            _ => return None,
        })
    }

    pub fn from_split_words(orient: Option<&str>, dir: Option<&str>) -> Self {
        match (orient == Some("vert"), dir == Some("in")) {
            (false, false) => Self::HorizontalOut,
            (false, true) => Self::HorizontalIn,
            (true, false) => Self::VerticalOut,
            (true, true) => Self::VerticalIn,
        }
    }
}

macro_rules! kinds {
    ($($variant:ident => $name:literal),* $(,)?) => {
        /// The effect of a transition.
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub enum TransitionKind {
            $($variant,)*
            /// One this program does not know (the element's name): drawn
            /// as a cross-fade, kept in the file as it is.
            Other(String),
        }

        impl TransitionKind {
            /// The local name of the element that says the kind.
            pub fn name(&self) -> &str {
                match self {
                    $(Self::$variant => $name,)*
                    Self::Other(name) => name,
                }
            }

            pub fn from_name(name: &str) -> Self {
                match name {
                    $($name => Self::$variant,)*
                    other => Self::Other(other.to_owned()),
                }
            }

            /// Every kind this program knows.
            pub const KNOWN: &'static [TransitionKind] = &[$(Self::$variant,)*];
        }
    };
}

kinds! {
    Cut => "cut",
    Fade => "fade",
    Push => "push",
    Wipe => "wipe",
    Split => "split",
    Cover => "cover",
    Pull => "pull",
    Dissolve => "dissolve",
    RandomBar => "randomBar",
    Blinds => "blinds",
    Checker => "checker",
    Circle => "circle",
    Diamond => "diamond",
    Plus => "plus",
    Wedge => "wedge",
    Wheel => "wheel",
    Zoom => "zoom",
    Newsflash => "newsflash",
    Strips => "strips",
    Comb => "comb",
    Random => "random",
    Vortex => "vortex",
    Switch => "switch",
    Flip => "flip",
    Ripple => "ripple",
    Honeycomb => "honeycomb",
    Prism => "prism",
    Doors => "doors",
    Window => "window",
    Ferris => "ferris",
    Gallery => "gallery",
    Conveyor => "conveyor",
    Pan => "pan",
    Glitter => "glitter",
    Warp => "warp",
    Flythrough => "flythrough",
    Flash => "flash",
    Shred => "shred",
    Reveal => "reveal",
    WheelReverse => "wheelReverse",
    Morph => "morph",
}

impl TransitionKind {
    /// A kind PowerPoint 2010 added (`p14:`), written in an
    /// `mc:AlternateContent` with a fade for older programs.
    pub fn is_p14(&self) -> bool {
        matches!(
            self,
            Self::Vortex
                | Self::Switch
                | Self::Flip
                | Self::Ripple
                | Self::Honeycomb
                | Self::Prism
                | Self::Doors
                | Self::Window
                | Self::Ferris
                | Self::Gallery
                | Self::Conveyor
                | Self::Pan
                | Self::Glitter
                | Self::Warp
                | Self::Flythrough
                | Self::Flash
                | Self::Shred
                | Self::Reveal
                | Self::WheelReverse
        )
    }

    /// Whether this program can write the kind into a file correctly.
    /// Morph and unknown kinds are read, kept and drawn as a fade, but not
    /// offered.
    pub fn writable(&self) -> bool {
        !matches!(self, Self::Morph | Self::Other(_))
    }

    /// The directions the kind has, the first being its default; empty for
    /// a kind with none.
    pub fn directions(&self) -> &'static [Direction] {
        use Direction::*;
        match self {
            Self::Push | Self::Wipe => &[Left, Right, Up, Down],
            Self::Cover | Self::Pull => {
                &[Left, Right, Up, Down, LeftUp, RightUp, LeftDown, RightDown]
            }
            Self::Split => &[HorizontalOut, HorizontalIn, VerticalOut, VerticalIn],
            Self::Blinds | Self::Checker | Self::Comb | Self::RandomBar => &[Horizontal, Vertical],
            Self::Zoom => &[In, Out],
            Self::Strips => &[LeftDown, LeftUp, RightDown, RightUp],
            Self::Vortex | Self::Prism | Self::Pan | Self::Glitter => &[Left, Right, Up, Down],
            Self::Switch | Self::Flip | Self::Ferris | Self::Gallery | Self::Conveyor => {
                &[Left, Right]
            }
            Self::Reveal => &[Left, Right],
            Self::Ripple => &[Center, LeftUp, RightUp, LeftDown, RightDown],
            Self::Doors | Self::Window => &[Vertical, Horizontal],
            Self::Warp | Self::Flythrough | Self::Shred => &[In, Out],
            _ => &[],
        }
    }

    pub fn default_direction(&self) -> Option<Direction> {
        self.directions().first().copied()
    }

    /// Whether the kind has a "through black" choice.
    pub fn has_through_black(&self) -> bool {
        matches!(self, Self::Fade | Self::Reveal)
    }
}

/// What an effect does with its shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EffectClass {
    #[default]
    Entrance,
    Exit,
    Emphasis,
    Path,
    /// Media calls, verbs and anything else.
    Other,
}

/// When an effect of a step starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Start {
    #[default]
    OnClick,
    WithPrevious,
    AfterPrevious,
}

/// One effect of the main sequence.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Effect {
    /// The id of the shape in the file (`p:spTgt spid`).
    pub shape: u32,
    /// The paragraphs it is for, first and last (`p:txEl/p:pRg`), when it
    /// is not for the whole shape.
    pub paragraphs: Option<(u32, u32)>,
    pub class: EffectClass,
    /// `presetID`: 1 is appear (or disappear), 2 fly in, 10 fade, 22 wipe,
    /// 53 zoom ...
    pub preset: u32,
    /// `presetSubtype`: for fly in and wipe a direction bit set (1 top,
    /// 2 right, 4 bottom, 8 left).
    pub subtype: u32,
    pub start: Start,
    /// When it starts, in milliseconds after its step does: the effect's
    /// own delay added to when its group of the step begins (the end of the
    /// effects before it, for "after previous"). [`Slide::retime`] keeps
    /// it right when effects are edited.
    pub delay_ms: u32,
    /// How long it plays (one run of its longest behaviour, with that
    /// behaviour's delay).
    pub duration_ms: u32,
    /// The "Delay" of the effect itself, the number PowerPoint shows:
    /// `delay_ms` without the time its group waits.
    pub own_delay_ms: u32,
    /// The effect's node of the timing (`p:par` with its `p:cTn`), as the
    /// file has it or as the catalogue made it: saving writes these bytes
    /// again (see [`crate::animate`]). `None` for an effect made by code
    /// that has not got one; saving cannot write it then.
    pub xml: Option<std::sync::Arc<str>>,
    /// What it contains, as the file says it (see [`crate::behave`]). The
    /// show plays these when it can; an effect with none it can play is
    /// drawn from its preset.
    pub behaviours: Vec<Behaviour>,
}

impl Effect {
    /// Whether the show can play the effect from its behaviours.
    pub fn is_playable(&self) -> bool {
        self.behaviours.iter().any(Behaviour::is_playable)
    }

    /// Whether a behaviour of the effect repeats until the slide ends.
    pub fn is_endless(&self) -> bool {
        self.behaviours.iter().any(|b| b.timing.is_endless())
    }
}

/// What one click plays: its effects, in the file's order.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Step {
    pub effects: Vec<Effect>,
    /// It plays by itself when the slide appears or the step before it
    /// ends, not on a click.
    pub auto: bool,
}

impl Step {
    /// When the last effect of the step has finished, in milliseconds
    /// after it started.
    pub fn end_ms(&self) -> u32 {
        self.effects
            .iter()
            .map(|e| e.delay_ms.saturating_add(e.duration_ms))
            .max()
            .unwrap_or(0)
    }
}

/// How many steps, and how many effects of each class, a slide has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct AnimationCount {
    pub steps: usize,
    pub entrance: usize,
    pub exit: usize,
    pub emphasis: usize,
    pub path: usize,
    pub other: usize,
}

/// Which slides a transition or the removal of animations is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// The slide on screen.
    Current,
    /// The slides selected in the strip.
    Selected,
    /// Every slide.
    All,
}

/// Why the animations of a slide cannot be edited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimationLock {
    /// The timing is not built in the three levels PowerPoint writes (a
    /// click step holding groups holding effects), or has no root to put
    /// the main sequence in.
    Structure,
    /// An effect of the main sequence cannot be read as one effect of one
    /// shape: it names several shapes, or none, or is something else that
    /// saving would have to keep in its place.
    Effect,
    /// The timing is damaged, too deep or too big to be read whole.
    Unreadable,
}

impl Slide {
    /// The shape of the slide itself the file calls `id`, or the one made
    /// here that effects call `id` ([`crate::Shape::anim_id`]); copies made
    /// here have no id of the file's.
    pub fn shape_with_id(&self, id: u32) -> Option<usize> {
        if id == 0 {
            return None;
        }
        self.shapes.iter().position(|shape| {
            !shape.inherited
                && (shape.anim_id == id
                    || shape
                        .source
                        .as_ref()
                        .is_some_and(|source| !source.copy && source.id == id))
        })
    }

    /// What effects call shape `index`: the id of the file, or for a shape
    /// made here its [`crate::Shape::anim_id`]; `None` when it has neither
    /// yet.
    pub fn effect_id_of(&self, index: usize) -> Option<u32> {
        let shape = self.shapes.get(index)?;
        if shape.inherited {
            return None;
        }
        if shape.anim_id != 0 {
            return Some(shape.anim_id);
        }
        shape
            .source
            .as_ref()
            .filter(|s| !s.copy && s.id != 0)
            .map(|s| s.id)
    }

    /// The group (by [`crate::Group::id`]) of the slide the file calls `id`
    /// (`p:cNvPr id` of its `p:grpSp`) that is still there.
    pub fn group_with_file_id(&self, id: u32) -> Option<u32> {
        if id == 0 {
            return None;
        }
        self.groups
            .iter()
            .find(|g| g.source.as_ref().is_some_and(|s| s.id == id))
            .map(|g| g.id)
    }

    /// The shapes an effect on `id` (the file's id of a shape or of a
    /// group) is for: the shape, or all the shapes in the group.
    pub fn shapes_with_id(&self, id: u32) -> Vec<usize> {
        if let Some(shape) = self.shape_with_id(id) {
            return vec![shape];
        }
        self.group_with_file_id(id)
            .map(|group| self.members(group))
            .unwrap_or_default()
    }

    /// Whether an effect of the main sequence still has what it is for: its
    /// shape (or group, with a shape in it) is on the slide and, for
    /// paragraphs, the shape has the paragraphs it had.
    pub fn effect_applies(&self, effect: &Effect) -> bool {
        let Some(index) = self.shape_with_id(effect.shape) else {
            return effect.paragraphs.is_none()
                && self
                    .group_with_file_id(effect.shape)
                    .is_some_and(|g| !self.members(g).is_empty());
        };
        let shape = &self.shapes[index];
        match effect.paragraphs {
            None => true,
            // A shape made here: the paragraphs the effect names are there.
            Some((_, last)) if shape.source.is_none() => shape
                .text
                .as_ref()
                .is_some_and(|t| (last as usize) < t.paragraphs.len()),
            Some(_) => paragraphs_as_read(shape),
        }
    }

    /// The steps that can play: effects whose shape has gone (or whose
    /// paragraphs have changed in number) taken out, and steps left empty.
    /// The saver removes exactly these from the file.
    pub fn playable_steps(&self) -> Vec<Step> {
        self.animation
            .iter()
            .filter_map(|step| {
                let effects: Vec<Effect> = step
                    .effects
                    .iter()
                    .filter(|e| self.effect_applies(e))
                    .cloned()
                    .collect();
                if effects.is_empty() {
                    return None;
                }
                Some(Step {
                    effects,
                    auto: step.auto,
                })
            })
            .collect()
    }

    /// Whether the slide has animation steps that can play.
    pub fn has_animations(&self) -> bool {
        self.animation
            .iter()
            .any(|step| step.effects.iter().any(|e| self.effect_applies(e)))
    }

    /// How many steps and effects of each class can play.
    pub fn animation_count(&self) -> AnimationCount {
        let mut count = AnimationCount::default();
        for step in self.playable_steps() {
            count.steps += 1;
            for effect in &step.effects {
                match effect.class {
                    EffectClass::Entrance => count.entrance += 1,
                    EffectClass::Exit => count.exit += 1,
                    EffectClass::Emphasis => count.emphasis += 1,
                    EffectClass::Path => count.path += 1,
                    EffectClass::Other => count.other += 1,
                }
            }
        }
        count
    }

    /// Whether group `group` (by [`crate::Group::id`]) has an effect of its
    /// own.
    pub fn group_has_animation(&self, group: u32) -> bool {
        self.groups
            .iter()
            .find(|g| g.id == group)
            .and_then(|g| g.source.as_ref())
            .map(|s| s.id)
            .is_some_and(|id| {
                id != 0
                    && self
                        .animation
                        .iter()
                        .any(|step| step.effects.iter().any(|e| e.shape == id))
            })
    }

    /// Whether shape `index` has an effect.
    pub fn shape_has_animation(&self, index: usize) -> bool {
        let Some(id) = self.effect_id_of(index) else {
            return false;
        };
        id != 0
            && self
                .animation
                .iter()
                .any(|step| step.effects.iter().any(|e| e.shape == id))
    }

    /// Take away the animations of the shapes at `indices`; every
    /// animation when `indices` is `None`. Returns whether anything went.
    pub fn remove_animations(&mut self, indices: Option<&[usize]>) -> bool {
        self.remove_animations_of(indices, &[])
    }

    /// As [`Slide::remove_animations`], and also the effects of the groups
    /// `groups` (by [`crate::Group::id`]) and the groups in them.
    pub fn remove_animations_of(&mut self, indices: Option<&[usize]>, groups: &[u32]) -> bool {
        let Some(indices) = indices else {
            let had = !self.animation.is_empty();
            self.animation.clear();
            return had;
        };
        let mut ids: Vec<u32> = indices
            .iter()
            .filter_map(|&i| self.effect_id_of(i))
            .filter(|&id| id != 0)
            .collect();
        for &group in groups {
            let mut all = self.inner_groups(group);
            all.push(group);
            for g in all {
                let id = self
                    .groups
                    .iter()
                    .find(|x| x.id == g)
                    .and_then(|x| x.source.as_ref())
                    .map_or(0, |s| s.id);
                if id != 0 {
                    ids.push(id);
                }
            }
        }
        let before: usize = self.animation.iter().map(|s| s.effects.len()).sum();
        for step in &mut self.animation {
            step.effects.retain(|e| !ids.contains(&e.shape));
        }
        self.animation.retain(|step| !step.effects.is_empty());
        before
            != self
                .animation
                .iter()
                .map(|s| s.effects.len())
                .sum::<usize>()
    }
}

/// A shape's text has as many paragraphs as when it was read.
fn paragraphs_as_read(shape: &Shape) -> bool {
    let now = shape.text.as_ref().map_or(0, |t| t.paragraphs.len());
    shape
        .source
        .as_ref()
        .is_none_or(|source| source.paragraphs.len() == now)
}

impl Presentation {
    /// The slides a scope names, given the slide on screen and those
    /// selected in the strip.
    pub fn scope_slides(&self, scope: Scope, current: usize, selected: &[usize]) -> Vec<usize> {
        match scope {
            Scope::Current => vec![current],
            Scope::Selected => selected.to_vec(),
            Scope::All => (0..self.slides.len()).collect(),
        }
        .into_iter()
        .filter(|&i| i < self.slides.len())
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Frame, Geometry, Role, ShapeSource};

    fn shape(id: u32, copy: bool) -> Shape {
        let mut shape = Shape::new(Frame::default(), Geometry::Rect, Role::Shape);
        shape.source = Some(ShapeSource {
            id,
            copy,
            ..Default::default()
        });
        shape
    }

    fn effect(shape: u32) -> Effect {
        Effect {
            shape,
            paragraphs: None,
            class: EffectClass::Entrance,
            preset: 10,
            subtype: 0,
            start: Start::OnClick,
            delay_ms: 0,
            duration_ms: 500,
            ..Default::default()
        }
    }

    #[test]
    fn names_and_words_round_trip() {
        for kind in TransitionKind::KNOWN {
            assert_eq!(&TransitionKind::from_name(kind.name()), kind);
        }
        assert_eq!(
            TransitionKind::from_name("zzz"),
            TransitionKind::Other("zzz".into())
        );
        for kind in TransitionKind::KNOWN {
            for dir in kind.directions() {
                if *kind == TransitionKind::Split {
                    let (o, d) = dir.split_words().unwrap();
                    assert_eq!(Direction::from_split_words(Some(o), Some(d)), *dir);
                } else {
                    assert_eq!(Direction::from_word(dir.word()), Some(*dir), "{kind:?}");
                }
            }
        }
    }

    #[test]
    fn effects_of_shapes_that_are_gone_do_not_play() {
        let slide = Slide {
            shapes: vec![shape(2, false), shape(3, true)],
            animation: vec![
                Step {
                    effects: vec![effect(2), effect(5)],
                    auto: false,
                },
                Step {
                    effects: vec![effect(3)],
                    auto: false,
                },
            ],
            ..Default::default()
        };
        // 5 is not on the slide and 3 is a copy.
        let steps = slide.playable_steps();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].effects.len(), 1);
        assert!(slide.has_animations());
        assert!(slide.shape_has_animation(0));
        assert!(!slide.shape_has_animation(1));
        assert_eq!(slide.animation_count().entrance, 1);
    }

    #[test]
    fn removing_animations_by_shape_or_all() {
        let mut slide = Slide {
            shapes: vec![shape(2, false), shape(3, false)],
            animation: vec![
                Step {
                    effects: vec![effect(2)],
                    auto: false,
                },
                Step {
                    effects: vec![effect(3), effect(2)],
                    auto: false,
                },
            ],
            ..Default::default()
        };
        assert!(slide.remove_animations(Some(&[0])));
        assert_eq!(slide.animation.len(), 1);
        assert_eq!(slide.animation[0].effects[0].shape, 3);
        assert!(!slide.remove_animations(Some(&[0])));
        assert!(slide.remove_animations(None));
        assert!(!slide.has_animations());
    }
}
