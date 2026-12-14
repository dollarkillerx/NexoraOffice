//! Checking a presentation change and making it.
//!
//! A change is applied to a copy of the presentation; if any step fails the
//! copy is dropped, so a `batch` is all or nothing.

use std::collections::HashSet;
use std::sync::Arc;

use aster_slides::clip::{as_new_shape, can_write_as_new};
use aster_slides::group::Object;
use aster_slides::layout::set_layout_as;
use aster_slides::link::{drop_links_to, links_of};
use aster_slides::{Fill, Frame, Geometry, Outline, Role, Shape, Slide, SlideSource, TextBody};

use super::file::{MAX_ID, MIN_CLIENT_ID, count_shapes, smallest_unused};
use super::text;
use super::view::{emu, parse_color};
use super::wire::*;
use super::work::Work;
use crate::error::{ApiError, ApiResult, Kind, reason};

pub const MAX_SLIDES: usize = 2_000;
pub const MAX_SHAPES: usize = 2_000;

pub fn out_of_range(why: &str) -> ApiError {
    ApiError::invalid_op(reason::OUT_OF_RANGE, why.to_owned())
}

fn too_large(why: &str) -> ApiError {
    ApiError::new(Kind::TooLarge, why.to_owned())
}

fn wrong_shape(why: &str) -> ApiError {
    ApiError::invalid_op(reason::WRONG_SHAPE, why.to_owned())
}

fn gone(what: &str) -> ApiError {
    ApiError::conflict(format!("{what} is gone"))
}

fn check_new_id(id: u32) -> ApiResult<()> {
    if (MIN_CLIENT_ID..=MAX_ID).contains(&id) {
        Ok(())
    } else {
        Err(ApiError::invalid_op(
            reason::BAD_ID,
            "an id is a whole number from 1,048,576 to 2,147,483,647",
        ))
    }
}

fn taken() -> ApiError {
    ApiError::invalid_op(reason::ID_TAKEN, "that id is in use")
}

fn count_ok(n: usize, most: usize, what: &str) -> ApiResult<()> {
    if n == 0 || n > most {
        Err(ApiError::params(format!("1 to {most} {what} are named")))
    } else {
        Ok(())
    }
}

/// The checks that need nothing of the presentation.
pub fn validate(op: &SlidesOp, nested: bool) -> ApiResult<()> {
    match op {
        SlidesOp::AddSlide { id, .. } => check_new_id(*id),
        SlidesOp::DuplicateSlide { id, .. } => check_new_id(*id),
        SlidesOp::DeleteSlides { slides } => count_ok(slides.len(), MAX_SLIDES, "slides"),
        SlidesOp::MoveSlides { slides, .. } => count_ok(slides.len(), MAX_SLIDES, "slides"),
        SlidesOp::SetSlide { notes, .. } => {
            if let Some(notes) = notes {
                text::check_str(notes)?;
                if notes.encode_utf16().count() > text::MAX_UNITS {
                    return Err(too_large("notes are at most 100,000 units"));
                }
            }
            Ok(())
        }
        SlidesOp::AddShape { id, shape, .. } => {
            check_new_id(*id)?;
            for v in [shape.x, shape.y, shape.w, shape.h] {
                if !v.is_finite() {
                    return Err(out_of_range("a number is not finite"));
                }
            }
            let line = shape.kind == NewKind::Line;
            let small = |v: f64| if line { v < 0.0 } else { v < 1.0 };
            if small(shape.w) || small(shape.h) {
                return Err(out_of_range("a shape is at least 1 pixel wide and high"));
            }
            if let Some(text) = &shape.text {
                text::check_str(text)?;
                if text.encode_utf16().count() > text::MAX_UNITS {
                    return Err(too_large("the text of a shape is at most 100,000 units"));
                }
            }
            Ok(())
        }
        SlidesOp::DuplicateShapes {
            shapes,
            ids,
            dx,
            dy,
            ..
        } => {
            count_ok(shapes.len(), 500, "shapes")?;
            if ids.len() != shapes.len() {
                return Err(ApiError::params("ids has one id for each shape"));
            }
            let mut seen = HashSet::new();
            for id in ids {
                check_new_id(*id)?;
                if !seen.insert(*id) {
                    return Err(taken());
                }
            }
            if !dx.is_finite() || !dy.is_finite() {
                return Err(out_of_range("a number is not finite"));
            }
            Ok(())
        }
        SlidesOp::SetShapes { shapes, .. } => {
            count_ok(shapes.len(), 500, "shapes")?;
            for set in shapes {
                for v in [set.x, set.y, set.w, set.h, set.rot].into_iter().flatten() {
                    if !v.is_finite() {
                        return Err(out_of_range("a number is not finite"));
                    }
                }
                if set.w.is_some_and(|w| w < 0.0) || set.h.is_some_and(|h| h < 0.0) {
                    return Err(out_of_range("a size is not negative"));
                }
                if let Some(Some(fill)) = &set.fill
                    && parse_color(&fill.color).is_none()
                {
                    return Err(ApiError::params("a color is #rrggbb or #rrggbbaa"));
                }
                if let Some(Some(line)) = &set.line
                    && (parse_color(&line.color).is_none()
                        || !line.width.is_finite()
                        || line.width < 0.0)
                {
                    return Err(ApiError::params("a line has a color and a width"));
                }
            }
            Ok(())
        }
        SlidesOp::DeleteShapes { shapes, .. } | SlidesOp::Order { shapes, .. } => {
            count_ok(shapes.len(), MAX_SHAPES, "shapes")
        }
        SlidesOp::SetText { paras, .. } => text::check(paras),
        SlidesOp::Batch { ops } => {
            if nested {
                return Err(ApiError::params("a batch has no batch inside"));
            }
            count_ok(ops.len(), 500, "changes")?;
            for op in ops {
                validate(op, true)?;
            }
            Ok(())
        }
    }
}

/// A body for text typed into a shape that has none: `cell` for a table
/// cell. Text boxes look like the desktop's new ones.
pub fn new_body(slide: &Slide, cell: bool) -> TextBody {
    let mut body = TextBody {
        levels: if cell {
            None
        } else {
            Some(slide.look.text.clone())
        },
        grow: !cell,
        ..TextBody::default()
    };
    body.ensure_paragraph();
    body
}

/// The body a new autoshape gets: the text centred in white on the accent.
fn shape_body(slide: &Slide) -> TextBody {
    let look = &slide.look;
    let mut levels = (*look.text).clone();
    for level in &mut levels {
        level.color = Some(look.on_accent);
        level.align = aster_slides::Align::Center;
        level.list = None;
        level.margin = 0;
        level.indent = 0;
    }
    let mut body = TextBody {
        anchor: aster_slides::Anchor::Middle,
        levels: Some(Arc::new(levels)),
        ..TextBody::default()
    };
    body.ensure_paragraph();
    body
}

fn paras_of(text: &str) -> Vec<ParaSet> {
    text.split('\n')
        .map(|line| ParaSet {
            spans: if line.is_empty() {
                Vec::new()
            } else {
                vec![SpanSet {
                    t: line.to_owned(),
                    ..SpanSet::default()
                }]
            },
            ..ParaSet::default()
        })
        .collect()
}

/// The slide with `id`, copied for writing.
fn slide_mut(work: &mut Work, id: SlideId) -> Option<&mut Slide> {
    let at = work.position(id)?;
    Some(Arc::make_mut(&mut work.slides[at]))
}

fn own_index(slide: &Slide, id: ShapeId) -> Option<usize> {
    if id == 0 {
        return None;
    }
    slide.shape_with_uid(id)
}

fn shapes_used(slide: &Slide) -> HashSet<u32> {
    slide
        .shapes
        .iter()
        .filter(|s| !s.inherited)
        .map(|s| s.uid)
        .collect()
}

fn own_count(slide: &Slide) -> usize {
    slide.shapes.iter().filter(|s| !s.inherited).count()
}

/// A slide from the layout numbered `layout` (from 0).
fn slide_from_layout(work: &Work, layout: Option<usize>, id: SlideId) -> Slide {
    let mut slide = match layout.and_then(|l| work.head.layouts.get(l)) {
        Some(layout) => layout.slide.clone(),
        None => Slide::default(),
    };
    slide.id = u64::from(id);
    slide.layout = layout.filter(|l| *l < work.head.layouts.len());
    slide.source = None;
    slide.hidden = false;
    slide.notes = None;
    for shape in slide.shapes.iter_mut().filter(|s| !s.inherited) {
        shape.uid = 0;
        shape.connections = [None, None];
    }
    count_shapes(&mut slide);
    slide
}

/// Where a slide named by `after` goes: its index, `None` meaning first.
fn after_index(work: &Work, after: Option<SlideId>) -> ApiResult<usize> {
    match after {
        None => Ok(0),
        Some(id) => work
            .position(id)
            .map(|i| i + 1)
            .ok_or_else(|| gone("the slide it goes after")),
    }
}

/// Apply `op` to `work`. On an error `work` may be half changed: the caller
/// applies to a copy.
pub fn apply(work: &mut Work, op: &SlidesOp) -> ApiResult<()> {
    match op {
        SlidesOp::AddSlide { id, after, layout } => {
            if work.has_slide(*id) {
                return Err(taken());
            }
            if work.slides.len() >= MAX_SLIDES {
                return Err(too_large("a presentation has at most 2,000 slides"));
            }
            let at = after_index(work, *after)?;
            let layout = match layout {
                Some(l) => {
                    let l = (*l as usize)
                        .checked_sub(1)
                        .filter(|l| *l < work.head.layouts.len())
                        .ok_or_else(|| out_of_range("there is no such layout"))?;
                    Some(l)
                }
                None => {
                    let before = at.checked_sub(1).and_then(|i| work.slides.get(i));
                    before
                        .and_then(|s| s.layout)
                        .or((!work.head.layouts.is_empty()).then_some(0))
                }
            };
            let slide = slide_from_layout(work, layout, *id);
            work.slides.insert(at, Arc::new(slide));
        }
        SlidesOp::DuplicateSlide { slide, id } => {
            let from = work.position(*slide).ok_or_else(|| gone("the slide"))?;
            if work.has_slide(*id) {
                return Err(taken());
            }
            if work.slides.len() >= MAX_SLIDES {
                return Err(too_large("a presentation has at most 2,000 slides"));
            }
            let mut copy = (*work.slides[from]).clone();
            copy.id = u64::from(*id);
            if let Some(source) = &copy.source {
                let mut source: SlideSource = (**source).clone();
                source.copy = true;
                copy.source = Some(Arc::new(source));
            }
            work.slides.insert(from + 1, Arc::new(copy));
        }
        SlidesOp::DeleteSlides { slides } => {
            let wanted: HashSet<u64> = slides.iter().map(|s| u64::from(*s)).collect();
            let gone: HashSet<u64> = work
                .slides
                .iter()
                .map(|s| s.id)
                .filter(|id| wanted.contains(id))
                .collect();
            work.slides.retain(|s| !gone.contains(&s.id));
            if !gone.is_empty() {
                drop_dead_links(work, &gone);
            }
        }
        SlidesOp::MoveSlides { slides, after } => {
            let wanted: HashSet<u64> = slides.iter().map(|s| u64::from(*s)).collect();
            if let Some(after) = after
                && wanted.contains(&u64::from(*after))
            {
                return Err(out_of_range("after is one of the slides moved"));
            }
            if let Some(after) = after
                && !work.has_slide(*after)
            {
                return Err(gone("the slide it goes after"));
            }
            let (moving, mut rest): (Vec<_>, Vec<_>) =
                work.slides.drain(..).partition(|s| wanted.contains(&s.id));
            let at = match after {
                None => 0,
                Some(after) => rest
                    .iter()
                    .position(|s| s.id == u64::from(*after))
                    .map_or(rest.len(), |i| i + 1),
            };
            rest.splice(at..at, moving);
            work.slides = rest;
        }
        SlidesOp::SetSlide {
            slide,
            hidden,
            notes,
            layout,
            background,
        } => set_slide(work, *slide, *hidden, notes, *layout, background)?,
        SlidesOp::AddShape { slide, id, shape } => add_shape(work, *slide, *id, shape)?,
        SlidesOp::DuplicateShapes {
            slide,
            shapes,
            ids,
            to,
            dx,
            dy,
        } => duplicate_shapes(work, *slide, shapes, ids, *to, *dx, *dy)?,
        SlidesOp::SetShapes { slide, shapes } => {
            if let Some(target) = slide_mut(work, *slide) {
                set_shapes(target, shapes)?;
            }
        }
        SlidesOp::DeleteShapes { slide, shapes } => {
            if let Some(target) = slide_mut(work, *slide) {
                let before = target.clone();
                let objects: Vec<Object> = shapes
                    .iter()
                    .filter_map(|id| own_index(target, *id))
                    .map(Object::Shape)
                    .collect();
                if target.delete_objects(&objects) {
                    target.forget_dangling_connections();
                    target.settle_after_edit(&before, None);
                }
            }
        }
        SlidesOp::Order { slide, shapes, to } => {
            if let Some(target) = slide_mut(work, *slide) {
                order(target, shapes, *to);
            }
        }
        SlidesOp::SetText {
            slide,
            shape,
            cell,
            paras,
        } => set_text(work, *slide, *shape, *cell, paras)?,
        SlidesOp::Batch { ops } => {
            for op in ops {
                apply(work, op)?;
            }
        }
    }
    Ok(())
}

/// Take the links to deleted slides out of the slides that stay.
fn drop_dead_links(work: &mut Work, gone: &HashSet<u64>) {
    for slide in &mut work.slides {
        let linked = links_of(slide).into_iter().any(|link| {
            matches!(&link.kind, aster_slides::link::LinkKind::Slide(id) if gone.contains(id))
        });
        if linked {
            let mut one = [(**slide).clone()];
            drop_links_to(&mut one, gone);
            let [changed] = one;
            *slide = Arc::new(changed);
        }
    }
}

fn set_slide(
    work: &mut Work,
    id: SlideId,
    hidden: Option<bool>,
    notes: &Option<String>,
    layout: Option<u32>,
    background: &Option<Option<SolidColor>>,
) -> ApiResult<()> {
    let at = work.position(id).ok_or_else(|| gone("the slide"))?;
    let new_layout = match layout {
        Some(l) => Some(
            (l as usize)
                .checked_sub(1)
                .filter(|l| *l < work.head.layouts.len())
                .ok_or_else(|| out_of_range("there is no such layout"))?,
        ),
        None => None,
    };
    let head = work.head.clone();
    let slide = Arc::make_mut(&mut work.slides[at]);
    if let Some(hidden) = hidden {
        slide.hidden = hidden;
    }
    if let Some(notes) = notes {
        slide.notes = (!notes.trim().is_empty()).then(|| notes.clone());
    }
    if let Some(new) = new_layout {
        let old = slide.layout.and_then(|l| head.layouts.get(l));
        if set_layout_as(slide, old, &head.layouts[new], new, true) {
            // Placeholders the layout made are shapes without an id yet.
            count_shapes(slide);
            let before = slide.clone();
            slide.settle_after_edit(&before, None);
        }
    }
    if let Some(background) = background {
        let layout = slide.layout.and_then(|l| head.layouts.get(l));
        let fill = match background {
            Some(solid) => aster_slides::deck::BackgroundFill::Solid(
                parse_color(&solid.color)
                    .ok_or_else(|| ApiError::params("a color is #rrggbb or #rrggbbaa"))?,
            ),
            None => aster_slides::deck::BackgroundFill::Layout,
        };
        aster_slides::deck::set_background(slide, layout, &fill);
    }
    Ok(())
}

fn frame_of(work: &Work, shape: &NewShape) -> ApiResult<Frame> {
    let (width, _) = work.head.size;
    let limit = 10.0 * super::view::px(width);
    for v in [shape.x, shape.y, shape.x + shape.w, shape.y + shape.h] {
        if v.abs() > limit + super::view::px(work.head.size.0) {
            return Err(out_of_range(
                "a shape lies within 10 slide widths of the slide",
            ));
        }
    }
    if shape.w > limit || shape.h > limit {
        return Err(out_of_range(
            "a shape lies within 10 slide widths of the slide",
        ));
    }
    Ok(Frame::new(
        emu(shape.x),
        emu(shape.y),
        emu(shape.w),
        emu(shape.h),
    ))
}

fn add_shape(work: &mut Work, slide: SlideId, id: ShapeId, new: &NewShape) -> ApiResult<()> {
    let at = work.position(slide).ok_or_else(|| gone("the slide"))?;
    let frame = frame_of(work, new)?;
    let target = Arc::make_mut(&mut work.slides[at]);
    if shapes_used(target).contains(&id) {
        return Err(taken());
    }
    if own_count(target) >= MAX_SHAPES {
        return Err(too_large("a slide has at most 2,000 shapes"));
    }
    let look = target.look.clone();
    let geometry = match new.kind {
        NewKind::Text | NewKind::Rect => Geometry::Rect,
        NewKind::RoundRect => Geometry::RoundRect,
        NewKind::Ellipse => Geometry::Ellipse,
        NewKind::Line => Geometry::Line,
        NewKind::Triangle => Geometry::Other("triangle".to_owned()),
        NewKind::RightArrow => Geometry::Other("rightArrow".to_owned()),
    };
    let mut shape = Shape::new(frame, geometry, Role::Shape);
    shape.uid = id;
    match new.kind {
        NewKind::Text => {
            shape.text = Some(new_body(target, false));
        }
        NewKind::Line => {
            shape.line = Some(Outline::new(look.accent, 12_700));
        }
        _ => {
            shape.fill = Some(Fill::Solid(look.accent));
            shape.line = Some(Outline::new(look.accent_line, 12_700));
            shape.text = Some(shape_body(target));
        }
    }
    if let (Some(text), Some(body)) = (&new.text, shape.text.as_mut())
        && !text.is_empty()
    {
        text::set_text(body, &paras_of(text))?;
    }
    let before = target.clone();
    target.shapes.push(shape);
    target.settle_after_edit(&before, None);
    Ok(())
}

fn duplicate_shapes(
    work: &mut Work,
    slide: SlideId,
    shapes: &[ShapeId],
    ids: &[ShapeId],
    to: Option<SlideId>,
    dx: f64,
    dy: f64,
) -> ApiResult<()> {
    let from = work.position(slide).ok_or_else(|| gone("the slide"))?;
    let target_at = match to {
        Some(to) => work
            .position(to)
            .ok_or_else(|| gone("the slide copies go to"))?,
        None => from,
    };
    let source = &work.slides[from];
    let mut named: Vec<usize> = Vec::new();
    for id in shapes {
        let i = own_index(source, *id).ok_or_else(|| gone("a shape"))?;
        if named.contains(&i) {
            return Err(ApiError::params("a shape is named once"));
        }
        named.push(i);
    }
    let used = shapes_used(&work.slides[target_at]);
    if ids.iter().any(|id| used.contains(id)) {
        return Err(taken());
    }
    if own_count(&work.slides[target_at]) + shapes.len() > MAX_SHAPES {
        return Err(too_large("a slide has at most 2,000 shapes"));
    }
    let (ddx, ddy) = (emu(dx), emu(dy));
    // Work on a copy of the source slide: the copies are made there, with
    // their groups, and then taken over.
    let mut scratch = (*work.slides[from]).clone();
    let before = scratch.clone();
    // Objects: a group whose shapes are all named is copied as a group.
    let mut objects: Vec<Object> = Vec::new();
    for &i in &named {
        let object = match scratch.shapes[i]
            .group
            .and_then(|_| scratch.outermost_group(i))
        {
            Some(g) if scratch.members(g).iter().all(|m| named.contains(m)) => Object::Group(g),
            _ => Object::Shape(i),
        };
        if !objects.contains(&object) {
            objects.push(object);
        }
    }
    let first = scratch.shapes.len();
    let leaves = scratch.leaves(&objects);
    let old_groups: HashSet<u32> = scratch.groups.iter().map(|g| g.id).collect();
    scratch.duplicate_objects(&objects, ddx, ddy);
    // The copies are the shapes from `first` on, in the order of `leaves`.
    let mut copies: Vec<Shape> = scratch.shapes.split_off(first);
    let new_groups: Vec<_> = scratch
        .groups
        .iter()
        .filter(|g| !old_groups.contains(&g.id))
        .cloned()
        .collect();
    scratch.groups.retain(|g| old_groups.contains(&g.id));
    // Which of the given ids each copy takes.
    let id_of = |original: usize| {
        let uid = before.shapes[original].uid;
        shapes
            .iter()
            .position(|s| *s == uid)
            .and_then(|k| ids.get(k).copied())
    };
    let mut renamed: Vec<(u32, u32)> = Vec::new();
    for (copy, &original) in copies.iter_mut().zip(&leaves) {
        let new = id_of(original).ok_or_else(|| ApiError::internal("a copy has no id"))?;
        renamed.push((copy.uid, new));
        copy.uid = new;
    }
    for copy in &mut copies {
        for slot in &mut copy.connections {
            *slot = slot.and_then(|mut c| {
                c.shape = renamed.iter().find(|(old, _)| *old == c.shape)?.1;
                Some(c)
            });
        }
    }
    // A copy on the slide it comes from is written as a copy of its
    // element. On another slide that element is not there to copy (and the
    // slide may inherit another look): the copy is a new shape with the look
    // it has, as a paste in another place is.
    if target_at != from {
        if copies.iter().any(|c| !can_write_as_new(c)) {
            return Err(wrong_shape(
                "a chart or a diagram cannot be copied to another slide",
            ));
        }
        for copy in &mut copies {
            *copy = as_new_shape(copy);
        }
    }
    let target = Arc::make_mut(&mut work.slides[target_at]);
    let before_target = target.clone();
    // Groups take ids that are free on the target.
    let mut next_group = target
        .groups
        .iter()
        .map(|g| g.id)
        .chain(new_groups.iter().map(|g| g.id))
        .max()
        .unwrap_or(0)
        + 1;
    let mut group_map: Vec<(u32, u32)> = Vec::new();
    let mut groups = new_groups;
    {
        for group in &mut groups {
            group_map.push((group.id, next_group));
            group.id = next_group;
            next_group += 1;
        }
        let map = |id: u32| group_map.iter().find(|(o, _)| *o == id).map(|(_, n)| *n);
        for group in &mut groups {
            group.parent = group.parent.and_then(map);
        }
        for copy in &mut copies {
            copy.group = copy.group.and_then(map);
        }
    }
    target.shapes.extend(copies);
    target.groups.extend(groups);
    target.settle_after_edit(&before_target, None);
    Ok(())
}

fn set_shapes(slide: &mut Slide, sets: &[ShapeSet]) -> ApiResult<()> {
    let before = slide.clone();
    for set in sets {
        let Some(i) = own_index(slide, set.id) else {
            continue;
        };
        let shape = &mut slide.shapes[i];
        let flat = matches!(shape.role, Role::Picture | Role::Table);
        if (set.fill.is_some() || set.line.is_some()) && flat {
            return Err(wrong_shape("a picture or a table takes no fill or line"));
        }
        if set.fill.is_some() && shape.geometry.is_line() {
            return Err(wrong_shape("a line takes no fill"));
        }
        // A table is a frame in the file: it has no turn or flip to write.
        if shape.role == Role::Table
            && (set.rot.is_some_and(|r| r % 360.0 != 0.0)
                || set.flip_h == Some(true)
                || set.flip_v == Some(true))
        {
            return Err(wrong_shape("a table cannot be turned or flipped"));
        }
        let frame = &mut shape.frame;
        if let Some(x) = set.x {
            frame.x = emu(x);
        }
        if let Some(y) = set.y {
            frame.y = emu(y);
        }
        if let Some(w) = set.w {
            frame.width = emu(w);
        }
        if let Some(h) = set.h {
            frame.height = emu(h);
        }
        if let Some(rot) = set.rot {
            shape.rotation = rot;
        }
        if let Some(flip) = set.flip_h {
            shape.flip_h = flip;
        }
        if let Some(flip) = set.flip_v {
            shape.flip_v = flip;
        }
        if let Some(fill) = &set.fill {
            shape.fill = match fill {
                Some(solid) => {
                    Some(Fill::Solid(parse_color(&solid.color).ok_or_else(|| {
                        ApiError::params("a color is #rrggbb or #rrggbbaa")
                    })?))
                }
                None => None,
            };
        }
        if let Some(line) = &set.line {
            shape.line = match line {
                Some(line) => {
                    let color = parse_color(&line.color)
                        .ok_or_else(|| ApiError::params("a color is #rrggbb or #rrggbbaa"))?;
                    let mut outline = shape.line.unwrap_or_else(|| Outline::new(color, 0));
                    outline.color = color;
                    outline.width = emu(line.width);
                    Some(outline)
                }
                None => None,
            };
        }
    }
    slide.settle_after_edit(&before, None);
    Ok(())
}

fn order(slide: &mut Slide, shapes: &[ShapeId], to: OrderTo) {
    let how = match to {
        OrderTo::Front => aster_slides::group::Order::Front,
        OrderTo::Back => aster_slides::group::Order::Back,
        OrderTo::Forward => aster_slides::group::Order::Forward,
        OrderTo::Backward => aster_slides::group::Order::Backward,
    };
    let mut objects: Vec<Object> = Vec::new();
    for id in shapes {
        let Some(i) = own_index(slide, *id) else {
            continue;
        };
        let object = match slide.shapes[i].group.and_then(|_| slide.outermost_group(i)) {
            Some(g) => Object::Group(g),
            None => Object::Shape(i),
        };
        if !objects.contains(&object) {
            objects.push(object);
        }
    }
    if !objects.is_empty() {
        slide.order_objects(&objects, how);
    }
}

fn set_text(
    work: &mut Work,
    slide: SlideId,
    shape: ShapeId,
    cell: Option<CellRef>,
    paras: &[ParaSet],
) -> ApiResult<()> {
    let at = work.position(slide).ok_or_else(|| gone("the slide"))?;
    let slide = Arc::make_mut(&mut work.slides[at]);
    let i = own_index(slide, shape).ok_or_else(|| gone("the shape"))?;
    let fresh = |s: &Slide, cell: bool| new_body(s, cell);
    match cell {
        None => {
            if !slide.shapes[i].takes_text() {
                return Err(wrong_shape("this shape takes no text"));
            }
            let mut body = match slide.shapes[i].text.take() {
                Some(body) => body,
                None => fresh(slide, false),
            };
            let result = text::set_text(&mut body, paras);
            slide.shapes[i].text = Some(body);
            result
        }
        Some(CellRef { row, col }) => {
            let default = fresh(slide, true);
            let Some(table) = slide.shapes[i].table.as_mut() else {
                return Err(wrong_shape("this shape is no table"));
            };
            let cell = table
                .rows
                .get_mut(row as usize)
                .and_then(|r| r.cells.get_mut(col as usize))
                .ok_or_else(|| out_of_range("there is no such cell"))?;
            if cell.merged {
                return Err(wrong_shape("this cell is under a neighbour that spans"));
            }
            let mut body = cell.text.take().unwrap_or(default);
            let result = text::set_text(&mut body, paras);
            cell.text = Some(body);
            result
        }
    }
}

/// The first free id of the shapes of a slide, for tools that name no id.
pub fn free_shape_id(slide: &Slide) -> ShapeId {
    smallest_unused(&shapes_used(slide))
}
