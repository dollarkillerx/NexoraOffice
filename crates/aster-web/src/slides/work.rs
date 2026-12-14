//! The presentation a room holds, and what a change did to it.
//!
//! The slides are kept one by one behind `Arc`s, so that a change that
//! touches two slides copies two slides, and a change that fails is thrown
//! away by dropping its copy. What a change did is found by comparing the
//! presentation before and after ([`Delta`]); the patch, the undo step and
//! the check that an undo is still possible all come from that.

use std::collections::HashMap;
use std::sync::Arc;

use aster_slides::group::Group;
use aster_slides::{Presentation, Shape, Slide};

use super::wire::{ShapeId, SlideId};

#[derive(Clone)]
pub struct Work {
    /// The presentation without its slides: size, layouts and the rest.
    pub head: Arc<Presentation>,
    pub slides: Vec<Arc<Slide>>,
}

impl Work {
    pub fn new(mut presentation: Presentation) -> Self {
        let slides = std::mem::take(&mut presentation.slides)
            .into_iter()
            .map(Arc::new)
            .collect();
        Self {
            head: Arc::new(presentation),
            slides,
        }
    }

    /// The whole presentation, for saving.
    pub fn presentation(&self) -> Presentation {
        let mut presentation = (*self.head).clone();
        presentation.slides = self.slides.iter().map(|s| (**s).clone()).collect();
        presentation
    }

    pub fn order(&self) -> Vec<SlideId> {
        self.slides.iter().map(|s| s.id as SlideId).collect()
    }

    pub fn position(&self, id: SlideId) -> Option<usize> {
        self.slides.iter().position(|s| s.id == u64::from(id))
    }

    pub fn has_slide(&self, id: SlideId) -> bool {
        self.position(id).is_some()
    }

    /// The ids of every slide and every own shape, as a version stores them.
    pub fn ids(&self) -> Vec<Vec<u32>> {
        self.slides.iter().map(|s| super::file::slide_ids(s)).collect()
    }
}

pub fn own_ids(slide: &Slide) -> Vec<ShapeId> {
    slide
        .shapes
        .iter()
        .filter(|s| !s.inherited)
        .map(|s| s.uid)
        .collect()
}

/// The slide without its own shapes and groups: what is left is what the
/// slide itself is (settings, notes, background, what it inherits).
fn base_of(slide: &Slide) -> Slide {
    let mut base = slide.clone();
    base.shapes.retain(|s| s.inherited);
    base.groups.clear();
    base
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShapeDelta {
    pub id: ShapeId,
    pub before: Option<Shape>,
    pub after: Option<Shape>,
}

/// A slide before and after a change that added or removed it.
pub type Whole = (Option<Arc<Slide>>, Option<Arc<Slide>>);

#[derive(Clone, Debug)]
pub struct SlideDelta {
    pub id: SlideId,
    /// Present for a slide that was added (`before` is `None`) or removed
    /// (`after` is `None`): the whole slide on the other side.
    pub whole: Option<Whole>,
    /// What the slide itself is, before and after, when that changed.
    pub base: Option<(Box<Slide>, Box<Slide>)>,
    pub groups: Option<(Vec<Group>, Vec<Group>)>,
    pub shapes: Vec<ShapeDelta>,
    /// The ids of the own shapes in drawing order, before and after, when
    /// they changed.
    pub shape_order: Option<(Vec<ShapeId>, Vec<ShapeId>)>,
}

#[derive(Clone, Debug, Default)]
pub struct Delta {
    pub order: Option<(Vec<SlideId>, Vec<SlideId>)>,
    pub slides: Vec<SlideDelta>,
}

impl Delta {
    pub fn is_empty(&self) -> bool {
        self.order.is_none() && self.slides.is_empty()
    }

    /// The change that undoes this one.
    pub fn reversed(&self) -> Delta {
        Delta {
            order: self.order.clone().map(|(a, b)| (b, a)),
            slides: self
                .slides
                .iter()
                .map(|s| SlideDelta {
                    id: s.id,
                    whole: s.whole.clone().map(|(a, b)| (b, a)),
                    base: s.base.clone().map(|(a, b)| (b, a)),
                    groups: s.groups.clone().map(|(a, b)| (b, a)),
                    shapes: s
                        .shapes
                        .iter()
                        .map(|d| ShapeDelta {
                            id: d.id,
                            before: d.after.clone(),
                            after: d.before.clone(),
                        })
                        .collect(),
                    shape_order: s.shape_order.clone().map(|(a, b)| (b, a)),
                })
                .collect(),
        }
    }

    /// Go on with `newer`, made right after this one: the result does both.
    pub fn join(&mut self, newer: Delta) {
        if let Some((_, after)) = newer.order {
            match &mut self.order {
                Some((_, mine)) => *mine = after,
                None => self.order = Some((after.clone(), after)),
            }
        }
        for slide in newer.slides {
            match self.slides.iter_mut().find(|s| s.id == slide.id) {
                None => self.slides.push(slide),
                Some(mine) => {
                    mine.whole = match (mine.whole.take(), slide.whole) {
                        (Some((before, _)), Some((_, after))) => Some((before, after)),
                        (None, other) | (other, None) => other,
                    };
                    if let Some((_, after)) = slide.base {
                        match &mut mine.base {
                            Some((_, mine_after)) => *mine_after = after,
                            None => mine.base = Some((after.clone(), after)),
                        }
                    }
                    if let Some((_, after)) = slide.groups {
                        match &mut mine.groups {
                            Some((_, mine_after)) => *mine_after = after,
                            None => mine.groups = Some((after.clone(), after)),
                        }
                    }
                    if let Some((_, after)) = slide.shape_order {
                        match &mut mine.shape_order {
                            Some((_, mine_after)) => *mine_after = after,
                            None => mine.shape_order = Some((after.clone(), after)),
                        }
                    }
                    for shape in slide.shapes {
                        match mine.shapes.iter_mut().find(|d| d.id == shape.id) {
                            Some(d) => d.after = shape.after,
                            None => mine.shapes.push(shape),
                        }
                    }
                }
            }
        }
    }
}

/// What changed between two presentations.
pub fn diff(old: &Work, new: &Work) -> Delta {
    let mut delta = Delta::default();
    let (old_order, new_order) = (old.order(), new.order());
    if old_order != new_order {
        delta.order = Some((old_order, new_order));
    }
    let old_by_id: HashMap<u64, &Arc<Slide>> = old.slides.iter().map(|s| (s.id, s)).collect();
    let new_by_id: HashMap<u64, &Arc<Slide>> = new.slides.iter().map(|s| (s.id, s)).collect();
    for slide in &old.slides {
        if !new_by_id.contains_key(&slide.id) {
            delta.slides.push(SlideDelta {
                id: slide.id as SlideId,
                whole: Some((Some(slide.clone()), None)),
                base: None,
                groups: None,
                shapes: Vec::new(),
                shape_order: None,
            });
        }
    }
    for slide in &new.slides {
        match old_by_id.get(&slide.id) {
            None => delta.slides.push(SlideDelta {
                id: slide.id as SlideId,
                whole: Some((None, Some(slide.clone()))),
                base: None,
                groups: None,
                shapes: Vec::new(),
                shape_order: None,
            }),
            Some(before) => {
                if Arc::ptr_eq(before, slide) {
                    continue;
                }
                if let Some(d) = diff_slide(before, slide) {
                    delta.slides.push(d);
                }
            }
        }
    }
    delta
}

fn diff_slide(before: &Slide, after: &Slide) -> Option<SlideDelta> {
    let (base_before, base_after) = (base_of(before), base_of(after));
    let base = (base_before != base_after)
        .then(|| (Box::new(base_before), Box::new(base_after)));
    let groups = (before.groups != after.groups)
        .then(|| (before.groups.clone(), after.groups.clone()));
    let old: HashMap<ShapeId, &Shape> = before
        .shapes
        .iter()
        .filter(|s| !s.inherited)
        .map(|s| (s.uid, s))
        .collect();
    let new: HashMap<ShapeId, &Shape> = after
        .shapes
        .iter()
        .filter(|s| !s.inherited)
        .map(|s| (s.uid, s))
        .collect();
    let mut shapes = Vec::new();
    for shape in before.shapes.iter().filter(|s| !s.inherited) {
        match new.get(&shape.uid) {
            None => shapes.push(ShapeDelta {
                id: shape.uid,
                before: Some(shape.clone()),
                after: None,
            }),
            Some(now) if **now != *shape => shapes.push(ShapeDelta {
                id: shape.uid,
                before: Some(shape.clone()),
                after: Some((*now).clone()),
            }),
            Some(_) => {}
        }
    }
    for shape in after.shapes.iter().filter(|s| !s.inherited) {
        if !old.contains_key(&shape.uid) {
            shapes.push(ShapeDelta {
                id: shape.uid,
                before: None,
                after: Some(shape.clone()),
            });
        }
    }
    let (old_order, new_order) = (own_ids(before), own_ids(after));
    let shape_order = (old_order != new_order).then_some((old_order, new_order));
    if base.is_none() && groups.is_none() && shapes.is_empty() && shape_order.is_none() {
        return None;
    }
    Some(SlideDelta {
        id: after.id as SlideId,
        whole: None,
        base,
        groups,
        shapes,
        shape_order,
    })
}

/// Is the presentation as `delta` left it, in everything it names? When it
/// is, the reverse of `delta` can be applied to it.
pub fn stands(work: &Work, delta: &Delta) -> bool {
    if let Some((_, after)) = &delta.order
        && work.order() != *after
    {
        return false;
    }
    for slide in &delta.slides {
        let current = work.position(slide.id).map(|i| &work.slides[i]);
        match &slide.whole {
            Some((_, Some(after))) => {
                if !current.is_some_and(|c| Arc::ptr_eq(c, after) || **c == **after) {
                    return false;
                }
                continue;
            }
            Some((_, None)) => {
                if current.is_some() {
                    return false;
                }
                continue;
            }
            None => {}
        }
        let Some(current) = current else {
            return false;
        };
        if let Some((_, after)) = &slide.base
            && base_of(current) != **after
        {
            return false;
        }
        if let Some((_, after)) = &slide.groups
            && current.groups != *after
        {
            return false;
        }
        if let Some((_, after)) = &slide.shape_order
            && own_ids(current) != *after
        {
            return false;
        }
        for shape in &slide.shapes {
            let now = current
                .shapes
                .iter()
                .find(|s| !s.inherited && s.uid == shape.id);
            if now != shape.after.as_ref() {
                return false;
            }
        }
    }
    true
}

/// Make the presentation what it was before `delta`, which it is as `delta`
/// left it (see [`stands`]). `None` when the pieces do not fit.
pub fn revert(work: &Work, delta: &Delta) -> Option<Work> {
    let mut new = work.clone();
    for slide in &delta.slides {
        if slide.whole.is_some() {
            continue;
        }
        let at = new.position(slide.id)?;
        let target = Arc::make_mut(&mut new.slides[at]);
        if let Some((before, _)) = &slide.base {
            let mut own: Vec<Shape> = std::mem::take(&mut target.shapes)
                .into_iter()
                .filter(|s| !s.inherited)
                .collect();
            let groups = std::mem::take(&mut target.groups);
            *target = (**before).clone();
            target.groups = groups;
            let inherited = std::mem::take(&mut target.shapes);
            target.shapes = inherited;
            target.shapes.append(&mut own);
        }
        if let Some((before, _)) = &slide.groups {
            target.groups = before.clone();
        }
        for shape in &slide.shapes {
            let index = target
                .shapes
                .iter()
                .position(|s| !s.inherited && s.uid == shape.id);
            match (&shape.before, index) {
                (Some(before), Some(i)) => target.shapes[i] = before.clone(),
                (Some(before), None) => target.shapes.push(before.clone()),
                (None, Some(i)) => {
                    target.shapes.remove(i);
                }
                (None, None) => {}
            }
        }
        if let Some((before, _)) = &slide.shape_order {
            let rank: HashMap<ShapeId, usize> =
                before.iter().enumerate().map(|(i, id)| (*id, i)).collect();
            let inherited = target.shapes.iter().take_while(|s| s.inherited).count();
            let mut own: Vec<Shape> = target.shapes.split_off(inherited);
            if own.iter().any(|s| s.inherited) {
                return None;
            }
            own.sort_by_key(|s| rank.get(&s.uid).copied().unwrap_or(usize::MAX));
            target.shapes.extend(own);
        }
    }
    // The slides: added ones go, removed ones come back, the order is the
    // old one.
    if let Some((before, _)) = &delta.order {
        let mut by_id: HashMap<u64, Arc<Slide>> = new
            .slides
            .drain(..)
            .map(|s| (s.id, s))
            .collect();
        for slide in &delta.slides {
            if let Some((Some(was), None)) = &slide.whole {
                by_id.insert(u64::from(slide.id), was.clone());
            }
        }
        new.slides = before
            .iter()
            .map(|id| by_id.remove(&u64::from(*id)))
            .collect::<Option<Vec<_>>>()?;
    }
    Some(new)
}
