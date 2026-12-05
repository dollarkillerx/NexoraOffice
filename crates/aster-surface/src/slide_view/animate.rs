//! Commands of the editor for the animations of the current slide: adding,
//! taking away, moving and changing effects, the queries for the animation
//! pane and the marks on shapes, and the preview of effects.
//!
//! Every command is one step of the history, calls `commit_preedit` first
//! (as the other commands do) and has a `can_…` query; the commands return
//! `false`/`None`/`0` when nothing changed. Nothing is worded here: effects
//! are named by the keys of [`aster_slides::animate::CATALOGUE`] and the
//! window translates them.
//!
//! What is an effect's shape: a shape of the slide that the file or this
//! session gave an id that effects can name
//! ([`aster_slides::Slide::effect_id_of`]); a group of the file (named by
//! the id of its `p:grpSp`). A group made here has no id to write, so it
//! cannot be animated; neither can a shape inherited from the layout or
//! master. Effects of a slide whose timing cannot be taken apart
//! ([`SlideView::animation_lock`]) cannot be edited.
//!
//! While a show or a preview is on nothing here changes the slide.

use std::sync::Arc;

use aster_ooxml::animate as write;
use aster_slides::animate::{EffectInfo, Move, NewEffect, Options, Preset, by_key};
use aster_slides::{AnimationLock, EffectClass, Slide, Start, Step};

use super::SlideView;
use super::editing::Selection;

/// What to add to the selected shapes.
#[derive(Clone, Debug)]
pub struct AddEffect<'a> {
    /// A key of the catalogue (`fade`, `fly-in`).
    pub preset: &'a str,
    /// The direction; the preset's default when `None` or not one it has.
    pub subtype: Option<u32>,
    pub start: Start,
    /// The effect's own delay, milliseconds.
    pub delay_ms: u32,
    /// `None`: the preset's.
    pub duration_ms: Option<u32>,
    pub options: Options,
    /// One effect for each paragraph of a shape's text instead of one for
    /// the shape (PowerPoint's "By Paragraph").
    pub by_paragraph: bool,
}

impl<'a> AddEffect<'a> {
    pub fn new(preset: &'a str) -> Self {
        Self {
            preset,
            subtype: None,
            start: Start::OnClick,
            delay_ms: 0,
            duration_ms: None,
            options: Options::default(),
            by_paragraph: false,
        }
    }
}

/// What an effect is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Shape(usize),
    /// A group of the file, by the id effects call it.
    Group(u32),
}

/// The part of a preview that is over after this long, milliseconds, when
/// everything has played.
const PREVIEW_HOLD_MS: u64 = 500;

impl SlideView {
    fn animated_slide(&self) -> Option<&Slide> {
        self.presentation.slides.get(self.current)
    }

    /// Why the effects of the current slide cannot be edited, `None` when
    /// they can.
    pub fn animation_lock(&self) -> Option<AnimationLock> {
        self.animated_slide().and_then(|s| s.animation_lock)
    }

    fn animation_open(&self) -> bool {
        !self.presenting
            && self
                .animated_slide()
                .is_some_and(|s| s.animation_editable().is_ok())
    }

    /// What the selection can have effects: its shapes that are the slide's
    /// own, its groups that have an id in the file.
    fn effect_targets(selection: &Selection, slide: &Slide) -> Vec<Target> {
        let mut out = Vec::new();
        let (shapes, groups) = match selection {
            Selection::Objects { shapes, groups } => (
                shapes
                    .iter()
                    .copied()
                    .filter(|&i| slide.shapes.get(i).is_some_and(|s| s.group.is_none()))
                    .collect::<Vec<_>>(),
                groups.clone(),
            ),
            other => (other.shapes(), Vec::new()),
        };
        for i in shapes {
            if slide.shapes.get(i).is_some_and(|s| !s.inherited) {
                out.push(Target::Shape(i));
            }
        }
        for g in groups {
            if let Some(id) = slide
                .group_at(g)
                .and_then(|g| g.source.as_ref().map(|s| s.id))
                .filter(|&id| id != 0)
            {
                out.push(Target::Group(id));
            }
        }
        out
    }

    fn paragraph_count(slide: &Slide, target: Target) -> usize {
        match target {
            Target::Shape(i) => slide
                .shapes
                .get(i)
                .and_then(|s| s.text.as_ref())
                .map_or(0, |t| t.paragraphs.iter().filter(|p| !p.is_empty()).count()),
            Target::Group(_) => 0,
        }
    }

    fn usable_preset(key: &str) -> Option<&'static Preset> {
        by_key(key).filter(|p| p.class != EffectClass::Other)
    }

    // --- Adding ---

    /// Whether `add_effect` could add something for the selection: effects
    /// can be edited, the preset is one the catalogue writes, something is
    /// selected that can have effects, and for "by paragraph" the preset
    /// allows it and a selected shape has text.
    pub fn can_add_effect(&self, spec: &AddEffect<'_>) -> bool {
        let Some(slide) = self.animated_slide() else {
            return false;
        };
        let Some(preset) = Self::usable_preset(spec.preset) else {
            return false;
        };
        if !self.animation_open() {
            return false;
        }
        let targets = Self::effect_targets(&self.selection, slide);
        if targets.is_empty() {
            return false;
        }
        if spec.by_paragraph {
            return preset.paragraphs
                && targets.iter().any(|&t| Self::paragraph_count(slide, t) > 0);
        }
        true
    }

    /// Add effects for the selected shapes at the end of the slide's
    /// effects, in the order of the shapes; a shape with several paragraphs
    /// and `by_paragraph` gets one effect for each. Returns how many were
    /// added (0: nothing changed). One step of the history.
    pub fn add_effect(&mut self, spec: &AddEffect<'_>) -> usize {
        self.commit_preedit();
        if !self.can_add_effect(spec) {
            return 0;
        }
        let Some(preset) = Self::usable_preset(spec.preset) else {
            return 0;
        };
        let spec = spec.clone();
        let mut added = 0usize;
        let changed = self.edit(None, |slide, selection, _| {
            for target in Self::effect_targets(selection, slide) {
                let (id, count) = match target {
                    Target::Shape(i) => {
                        let Some(id) = slide.ensure_effect_id(i) else {
                            continue;
                        };
                        (id, Self::paragraph_count(slide, target))
                    }
                    Target::Group(id) => (id, 0),
                };
                let mut news: Vec<NewEffect> = Vec::new();
                let base = {
                    let mut n = NewEffect::new(preset, id);
                    if let Some(subtype) = spec.subtype {
                        n.subtype = subtype;
                    }
                    n.start = spec.start;
                    n.delay_ms = spec.delay_ms;
                    n.duration_ms = spec.duration_ms;
                    n.options = spec.options.clone();
                    n
                };
                if spec.by_paragraph {
                    if count == 0 {
                        continue;
                    }
                    // The paragraphs that have text (counted by their place
                    // among all the text's paragraphs).
                    let Target::Shape(i) = target else {
                        continue;
                    };
                    let places: Vec<u32> = slide.shapes[i]
                        .text
                        .as_ref()
                        .map(|t| {
                            t.paragraphs
                                .iter()
                                .enumerate()
                                .filter(|(_, p)| !p.is_empty())
                                .map(|(n, _)| n as u32)
                                .collect()
                        })
                        .unwrap_or_default();
                    for place in places {
                        let mut n = base.clone();
                        n.paragraphs = Some((place, place));
                        news.push(n);
                    }
                } else {
                    news.push(base);
                }
                for n in news {
                    if let Some(effect) = write::make_effect(&n) {
                        slide.push_effect(effect);
                        added += 1;
                    }
                }
            }
            added > 0
        });
        if changed { added } else { 0 }
    }

    // --- Taking away ---

    /// Whether the effect at `index` of the flat list can be taken away.
    pub fn can_remove_effect(&self, index: usize) -> bool {
        self.animation_open()
            && self
                .animated_slide()
                .is_some_and(|s| index < s.effect_count())
    }

    /// Take the effect at `index` away. One step of the history.
    pub fn remove_effect(&mut self, index: usize) -> bool {
        self.remove_effects(&[index])
    }

    /// Whether `remove_effects` would take away at least one of `indices`.
    pub fn can_remove_effects(&self, indices: &[usize]) -> bool {
        indices.iter().any(|&i| self.can_remove_effect(i))
    }

    /// Take the effects at `indices` away (those that exist), in one step.
    pub fn remove_effects(&mut self, indices: &[usize]) -> bool {
        self.commit_preedit();
        if !self.can_remove_effects(indices) {
            return false;
        }
        let mut wanted: Vec<usize> = indices.to_vec();
        wanted.sort_unstable();
        wanted.dedup();
        self.edit(None, move |slide, _, _| {
            let mut any = false;
            for &i in wanted.iter().rev() {
                any |= slide.remove_effect(i);
            }
            any
        })
    }

    /// Whether the selected shapes (or groups) have effects to take away.
    pub fn can_remove_effects_of_selection(&self) -> bool {
        let Some(slide) = self.animated_slide() else {
            return false;
        };
        self.animation_open() && !self.selected_effects().is_empty() && slide.effect_count() > 0
    }

    /// Take away all the effects of the selected shapes. One step.
    pub fn remove_effects_of_selection(&mut self) -> bool {
        self.commit_preedit();
        let indices = self.selected_effects();
        self.remove_effects(&indices)
    }

    // --- Moving and changing ---

    pub fn can_move_effect(&self, index: usize, to: Move) -> bool {
        let Some(slide) = self.animated_slide() else {
            return false;
        };
        self.animation_open()
            && index < slide.effect_count()
            && match to {
                Move::Earlier => index > 0,
                Move::Later => index + 1 < slide.effect_count(),
            }
    }

    /// Move the effect one place earlier or later in the flat list of the
    /// animation pane. Returns where it is now. One step of the history.
    pub fn move_effect(&mut self, index: usize, to: Move) -> Option<usize> {
        let target = match to {
            Move::Earlier => index.checked_sub(1)?,
            Move::Later => index + 1,
        };
        if !self.can_move_effect(index, to) {
            self.commit_preedit();
            return None;
        }
        self.move_effect_to(index, target)
    }

    pub fn can_move_effect_to(&self, index: usize, position: usize) -> bool {
        let Some(slide) = self.animated_slide() else {
            return false;
        };
        self.animation_open()
            && index != position
            && index < slide.effect_count()
            && position < slide.effect_count()
    }

    /// Move the effect to `position` of the flat list (see
    /// [`Slide::move_effect_to`] for what happens to the steps).
    pub fn move_effect_to(&mut self, index: usize, position: usize) -> Option<usize> {
        self.commit_preedit();
        if !self.can_move_effect_to(index, position) {
            return None;
        }
        let mut result = None;
        let changed = self.edit(None, |slide, _, _| {
            result = slide.move_effect_to(index, position);
            result.is_some()
        });
        if changed { result } else { None }
    }

    fn effect_at(&self, index: usize) -> Option<&aster_slides::Effect> {
        self.animated_slide().and_then(|s| s.effect(index))
    }

    pub fn can_set_effect_start(&self, index: usize, start: Start) -> bool {
        self.animation_open() && self.effect_at(index).is_some_and(|e| e.start != start)
    }

    /// Make the effect start on a click, with the one before or after it.
    /// The steps are cut again by the start words (the effect and those
    /// after it may join other steps). One step of the history.
    pub fn set_effect_start(&mut self, index: usize, start: Start) -> bool {
        self.commit_preedit();
        if !self.can_set_effect_start(index, start) {
            return false;
        }
        self.edit(None, |slide, _, _| {
            let Some(effect) = slide.effect_mut(index) else {
                return false;
            };
            if !write::set_start(effect, start) {
                return false;
            }
            slide.restep();
            slide.retime();
            true
        })
    }

    pub fn can_set_effect_duration(&self, index: usize) -> bool {
        self.animation_open()
            && self
                .animated_slide()
                .and_then(|s| s.effect_infos().into_iter().nth(index))
                .is_some_and(|i| i.duration_editable)
    }

    /// Set how long the effect plays, milliseconds, clamped to 10 through
    /// 600 000. `false` for an effect that plays for no time or one that is
    /// already that long.
    pub fn set_effect_duration(&mut self, index: usize, ms: u32) -> bool {
        self.commit_preedit();
        if !self.can_set_effect_duration(index) {
            return false;
        }
        self.edit(None, |slide, _, _| {
            let Some(effect) = slide.effect_mut(index) else {
                return false;
            };
            let before = effect.clone();
            if !write::set_duration(effect, ms) || *effect == before {
                *effect = before;
                return false;
            }
            slide.retime();
            true
        })
    }

    pub fn can_set_effect_delay(&self, index: usize) -> bool {
        self.animation_open() && self.effect_at(index).is_some()
    }

    /// Set the effect's own delay, milliseconds (to an hour at most).
    pub fn set_effect_delay(&mut self, index: usize, ms: u32) -> bool {
        self.commit_preedit();
        if !self.can_set_effect_delay(index) {
            return false;
        }
        self.edit(None, |slide, _, _| {
            let Some(effect) = slide.effect_mut(index) else {
                return false;
            };
            let before = effect.clone();
            if !write::set_own_delay(effect, ms) || *effect == before {
                *effect = before;
                return false;
            }
            slide.retime();
            true
        })
    }

    /// The preset an effect can be changed in: one the catalogue has, that
    /// takes no options (they would be lost).
    fn changeable_effect(&self, index: usize) -> Option<&'static Preset> {
        self.effect_at(index)
            .and_then(aster_slides::animate::preset_of)
            .filter(|p| p.option == aster_slides::animate::OptionKind::None)
    }

    pub fn can_set_effect_subtype(&self, index: usize, subtype: u32) -> bool {
        self.animation_open()
            && self.changeable_effect(index).is_some_and(|p| {
                p.subtype(subtype).is_some()
                    && self.effect_at(index).is_some_and(|e| e.subtype != subtype)
            })
    }

    /// Give the effect another direction its preset has. The effect is
    /// written new: its start, delay, duration, shape and paragraphs stay.
    pub fn set_effect_subtype(&mut self, index: usize, subtype: u32) -> bool {
        self.commit_preedit();
        if !self.can_set_effect_subtype(index, subtype) {
            return false;
        }
        let Some(preset) = self.changeable_effect(index) else {
            return false;
        };
        self.edit(None, |slide, _, _| {
            let Some(old) = slide.effect(index).cloned() else {
                return false;
            };
            let Some(new) = write::change_preset(&old, preset, Some(subtype)) else {
                return false;
            };
            if let Some(slot) = slide.effect_mut(index) {
                *slot = new;
            }
            slide.retime();
            true
        })
    }

    pub fn can_replace_effect(&self, index: usize, preset: &str) -> bool {
        let Some(new) = Self::usable_preset(preset) else {
            return false;
        };
        self.animation_open()
            && new.option == aster_slides::animate::OptionKind::None
            && self
                .effect_at(index)
                .is_some_and(|e| aster_slides::animate::preset_of(e) != Some(new))
    }

    /// Make the effect another one of the catalogue, keeping its shape,
    /// paragraphs, start, delay and (when both play for a time) duration;
    /// the direction is the new preset's default. One step.
    pub fn replace_effect(&mut self, index: usize, preset: &str) -> bool {
        self.commit_preedit();
        if !self.can_replace_effect(index, preset) {
            return false;
        }
        let Some(new) = Self::usable_preset(preset) else {
            return false;
        };
        self.edit(None, |slide, _, _| {
            let Some(old) = slide.effect(index).cloned() else {
                return false;
            };
            let Some(made) = write::change_preset(&old, new, None) else {
                return false;
            };
            if let Some(slot) = slide.effect_mut(index) {
                *slot = made;
            }
            slide.retime();
            true
        })
    }

    // --- Queries for the animation pane ---

    /// The effects of the current slide in the order of the pane.
    pub fn animation_pane(&self) -> Vec<EffectInfo> {
        self.animated_slide()
            .map(|s| s.effect_infos())
            .unwrap_or_default()
    }

    /// The indices (in the pane's list) of the effects of the selected
    /// shapes and groups.
    pub fn selected_effects(&self) -> Vec<usize> {
        let Some(slide) = self.animated_slide() else {
            return Vec::new();
        };
        let mut out: Vec<usize> = Vec::new();
        for target in Self::effect_targets(&self.selection, slide) {
            let found = match target {
                Target::Shape(i) => slide.effects_of_shape(i),
                Target::Group(id) => slide.effects_with_id(id),
            };
            out.extend(found);
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The numbers to draw next to shape `shape` (the click of each of its
    /// effects: 0 for one that starts by itself), empty for a shape without
    /// effects.
    pub fn effect_badges(&self, shape: usize) -> Vec<u32> {
        self.animated_slide()
            .map(|s| s.shape_badges(shape))
            .unwrap_or_default()
    }

    // --- Preview ---

    /// Whether `preview_effects` could play any of `indices`.
    pub fn can_preview_effects(&self, indices: &[usize]) -> bool {
        !self.presenting
            && self.animated_slide().is_some_and(|slide| {
                indices
                    .iter()
                    .any(|&i| slide.effect(i).is_some_and(|e| slide.effect_applies(e)))
            })
    }

    /// Play the effects at `indices` on the current slide, once, in a show
    /// of this slide only: the shapes of those effects wait as they do in a
    /// show, everything else is as it is after the effects; the effects
    /// start together at the beginning, each by its own delay. The preview
    /// ends by itself (a moment after the last effect) or on any end-show
    /// key. It changes nothing in the presentation. The window drives it
    /// with `show_tick` like a show. `false` when nothing plays.
    pub fn preview_effects(&mut self, indices: &[usize]) -> bool {
        self.commit_preedit();
        if !self.can_preview_effects(indices) {
            return false;
        }
        let Some(slide) = self.animated_slide() else {
            return false;
        };
        let mut wanted: Vec<usize> = indices.to_vec();
        wanted.sort_unstable();
        wanted.dedup();
        let mut effects: Vec<aster_slides::Effect> = wanted
            .iter()
            .filter_map(|&i| slide.effect(i))
            .filter(|e| slide.effect_applies(e))
            .cloned()
            .collect();
        if effects.is_empty() {
            return false;
        }
        // One after another, as the preview of PowerPoint plays them,
        // without waiting for clicks.
        sequence_preview(&mut effects);
        let step = Step {
            effects,
            auto: true,
        };
        self.start_show();
        self.show.preview = Some(Arc::new(vec![step]));
        self.show_load_slide(true);
        true
    }

    /// Whether the current show is a preview of effects.
    pub fn is_previewing_effects(&self) -> bool {
        self.presenting && self.show.preview.is_some()
    }

    /// Called by the show's tick: ends a preview when everything in it has
    /// played. Returns whether it did.
    pub(super) fn preview_over(&mut self) -> bool {
        if self.show.preview.is_none() || !self.show.preview_done(PREVIEW_HOLD_MS) {
            return false;
        }
        self.end_show();
        true
    }
}

/// Give `effects` the delays that play them in a row (see
/// [`SlideView::preview_effects`]): all in one automatic step, so each
/// one's `delay_ms` is the time from the start of the preview.
fn sequence_preview(effects: &mut [aster_slides::Effect]) {
    // When everything so far has finished, and where the last group began.
    let mut finished: u32 = 0;
    let mut group: u32 = 0;
    for (i, e) in effects.iter_mut().enumerate() {
        if i == 0 {
            group = 0;
        } else if e.start != Start::WithPrevious {
            group = finished;
        }
        e.delay_ms = group.saturating_add(e.own_delay_ms);
        e.start = Start::WithPrevious;
        finished = finished.max(e.delay_ms.saturating_add(e.duration_ms));
    }
}
