//! Groups of shapes, and the box around a group or around several shapes.
//!
//! What a group is (the model in `aster_slides::group`): the slide's shapes
//! stay a flat list in drawing order; a shape's `group` says which group it
//! is in, and the slide's `groups` say where each group is drawn. The
//! selection of groups is [`Selection::Objects`]: the selected groups and
//! every shape in them.
//!
//! What the pointer does:
//!
//! - A click on a shape in a group selects the outermost group that is not
//!   yet part of the selection (nothing selected: the outermost group). A
//!   click on a shape of the selected group selects the next group inside
//!   it, or the shape itself, when the button goes up without having moved;
//!   if it moves, the whole selection moves. A double click on a shape of a
//!   selected group puts the caret in its text. A shape selected inside its
//!   group behaves as any shape (the group is as it was, but for the shape).
//! - Escape goes from a shape in a group to its group, from a group to the
//!   group around it, and from a top group to nothing.
//! - Shift or Cmd click toggles the object (a whole group, or a shape when
//!   the selection is inside a group) in the selection.
//! - A group, or several objects, have a box with eight handles; dragging
//!   one scales everything in it about the opposite handle (Shift keeps the
//!   proportions). A group has a rotation handle too. Text keeps its size.
//!
//! A selected group counts as its shapes for everything that acts on shapes
//! (fills, outlines, text formats, links, copying a look, animations, the
//! commands of the one table in it); commands that need exactly one shape
//! (adjust values, the handles of a shape) refuse. An elbow or curved
//! connector is picked along its line (`connector_hit.rs`).
//!
//! The handles of one rotated or flipped shape were already hit where they
//! are drawn; here the cursor over them follows the direction they point
//! on screen ([`handle_cursor`]).

use std::sync::Arc;

use aster_slides::clip::{PasteOutcome, ShapeClip, as_new_shape, can_write_as_new};
use aster_slides::{Frame, Geometry, Group, Object, Order, Pose, Role, Shape, Slide};
use vello_cpu::kurbo::{Affine, Circle, Line, Point, Rect, Shape as _, Stroke, Vec2};

use super::{
    AlignEdge, Cursor, Drag, HANDLE, Handle, Selection, color, keep_anchor, resize,
    shape_transform, tables,
};
use crate::slide_view::SlideView;

/// How near the pointer must be to the rotation handle, logical pixels.
const ROTATION_REACH: f64 = 8.0;
/// The dot of the rotation handle, logical pixels.
const DOT: f64 = 5.0;
/// Shift snaps a turn to this many degrees.
const SNAP: f64 = 15.0;
/// What a duplicate moves by, EMU (a quarter inch).
const DUPLICATE_SHIFT: i64 = 228_600;

fn emu(value: f64) -> i64 {
    if value.is_finite() {
        value.round().clamp(-1e15, 1e15) as i64
    } else {
        0
    }
}

/// The selection after the groups and shapes of `selection` were checked
/// against `slide`: what is gone is dropped, a group in a selected group is
/// not selected on its own, and the shapes of the groups are all there.
pub(super) fn valid_objects(slide: &Slide, shapes: Vec<usize>, groups: Vec<u32>) -> Selection {
    let mut groups: Vec<u32> = groups
        .into_iter()
        .filter(|&g| slide.group_at(g).is_some())
        .collect();
    groups.sort_unstable();
    groups.dedup();
    let all = groups.clone();
    groups.retain(|&g| !all.iter().any(|&o| o != g && slide.group_within(g, o)));
    let mut shapes: Vec<usize> = shapes
        .into_iter()
        .filter(|&i| i < slide.shapes.len())
        .collect();
    for &g in &groups {
        shapes.extend(slide.members(g));
    }
    shapes.sort_unstable();
    shapes.dedup();
    if groups.is_empty() {
        return Selection::of(shapes);
    }
    Selection::Objects { shapes, groups }
}

/// The selection of exactly these objects of `slide`.
pub(super) fn selection_of(slide: &Slide, objects: &[Object]) -> Selection {
    let groups: Vec<u32> = objects
        .iter()
        .filter_map(|o| match o {
            Object::Group(g) => Some(*g),
            Object::Shape(_) => None,
        })
        .collect();
    valid_objects(slide, slide.leaves(objects), groups)
}

/// The objects of a selection that stand alone: the selected groups that are
/// not in another selected group, and the shapes that are in none of them,
/// in drawing order.
fn objects_of(slide: &Slide, shapes: &[usize], groups: &[u32]) -> Vec<Object> {
    let tops: Vec<u32> = groups
        .iter()
        .copied()
        .filter(|&g| !groups.iter().any(|&o| o != g && slide.group_within(g, o)))
        .collect();
    let mut out: Vec<Object> = Vec::new();
    for &i in shapes {
        let Some(shape) = slide.shapes.get(i) else {
            continue;
        };
        let top = tops
            .iter()
            .find(|&&g| shape.group.is_some_and(|s| slide.group_within(s, g)));
        let object = match top {
            Some(&g) => Object::Group(g),
            None => Object::Shape(i),
        };
        if !out.contains(&object) {
            out.push(object);
        }
    }
    out
}

/// A shape that stands for a box: where the handles are drawn and hit.
fn box_shape(pose: &Pose) -> Shape {
    let mut shape = Shape::new(pose.frame, Geometry::Rect, Role::Shape);
    pose.put(&mut shape);
    shape
}

/// Whether everything in a group can turn (a table, chart or other graphic
/// frame does not).
fn group_turns(slide: &Slide, group: u32) -> bool {
    slide.members(group).iter().all(|&i| {
        !matches!(
            slide.shapes[i].role,
            Role::Table | Role::Chart | Role::Graphic
        )
    })
}

/// The look of the pointer over a resize handle of something with this
/// rotation and flips: the direction the handle points on screen, to eight
/// directions.
pub(super) fn handle_cursor(handle: Handle, rotation: f64, flips: (bool, bool)) -> Cursor {
    let (fx, fy) = handle.at();
    let (mut x, mut y) = (fx - 0.5, fy - 0.5);
    if flips.0 {
        x = -x;
    }
    if flips.1 {
        y = -y;
    }
    let (sin, cos) = if rotation.is_finite() {
        rotation.to_radians().sin_cos()
    } else {
        (0.0, 1.0)
    };
    let (dx, dy) = (x * cos - y * sin, x * sin + y * cos);
    // A resize works along a line: the direction mod half a turn.
    let angle = dy.atan2(dx).to_degrees().rem_euclid(180.0);
    match (angle / 45.0).round() as i64 % 4 {
        0 => Cursor::ResizeX,
        1 => Cursor::ResizeDown,
        2 => Cursor::ResizeY,
        _ => Cursor::ResizeUp,
    }
}

/// The shapes of a clip and the groups they are in, for the clipboard: a
/// group goes along when all its shapes do; a shape whose group does not
/// is in the nearest group that does, or none.
pub(super) fn clip_parts(slide: &Slide, leaves: &[usize]) -> (Vec<Shape>, Vec<Group>) {
    let included: Vec<u32> = slide
        .groups
        .iter()
        .filter(|g| {
            let members = slide.members(g.id);
            !members.is_empty() && members.iter().all(|m| leaves.contains(m))
        })
        .map(|g| g.id)
        .collect();
    let nearest = |from: Option<u32>| -> Option<u32> {
        slide
            .group_chain(from)
            .into_iter()
            .find(|g| included.contains(g))
    };
    let shapes = leaves
        .iter()
        .filter_map(|&i| slide.shapes.get(i))
        .map(|shape| {
            let mut shape = shape.clone();
            shape.group = nearest(shape.group);
            shape
        })
        .collect();
    let groups = slide
        .groups
        .iter()
        .filter(|g| included.contains(&g.id))
        .map(|g| {
            let mut group = g.clone();
            group.parent = nearest(g.parent);
            group
        })
        .collect();
    (shapes, groups)
}

/// What the box around a selection is.
struct BoxInfo {
    pose: Pose,
    objects: Vec<Object>,
    /// The group, when the box is one group's.
    group: Option<u32>,
}

impl SlideView {
    fn current_slide(&self) -> Option<&Slide> {
        self.presentation.slides.get(self.current)
    }

    // --- What is selected ---

    /// The selected things that move as one: a group (with all in it) or a
    /// shape that is in none of the selected groups, in drawing order.
    pub fn selected_objects(&self) -> Vec<Object> {
        let Some(slide) = self.current_slide() else {
            return Vec::new();
        };
        match &self.selection {
            Selection::Objects { shapes, groups } => objects_of(slide, shapes, groups),
            other => other.shapes().into_iter().map(Object::Shape).collect(),
        }
    }

    /// The selected groups (not the ones inside them), ascending.
    pub fn selected_groups(&self) -> Vec<u32> {
        match &self.selection {
            Selection::Objects { groups, .. } => groups.clone(),
            _ => Vec::new(),
        }
    }

    /// Select exactly these shapes and groups of the current slide.
    pub fn select_objects(&mut self, objects: &[Object]) {
        self.leave_text();
        if let Some(slide) = self.current_slide() {
            self.selection = selection_of(slide, objects);
        }
        self.touch();
    }

    /// Whether a command that acts on shapes has to think of groups: a group
    /// is selected, or a shape that is in one.
    pub(super) fn in_groups(&self) -> bool {
        let Some(slide) = self.current_slide() else {
            return false;
        };
        !slide.groups.is_empty()
            && (matches!(self.selection, Selection::Objects { .. })
                || self
                    .selection
                    .shapes()
                    .iter()
                    .any(|&i| slide.shapes.get(i).is_some_and(|s| s.group.is_some())))
    }

    /// The selection after a rubber band touched these shapes: a shape in a
    /// group counts for the outermost group it is in.
    pub(super) fn band_selection(&self, shapes: Vec<usize>) -> Selection {
        match self.current_slide() {
            Some(slide) if !slide.groups.is_empty() => {
                let mut objects: Vec<Object> = Vec::new();
                for i in shapes {
                    if let Some(object) = slide.object_in(None, i)
                        && !objects.contains(&object)
                    {
                        objects.push(object);
                    }
                }
                selection_of(slide, &objects)
            }
            _ => Selection::of(shapes),
        }
    }

    /// The group (or `None`, the slide) that the selected objects are all
    /// directly in; `None` too when they are in different places.
    fn selection_scope(&self) -> Option<u32> {
        let slide = self.current_slide()?;
        let objects = self.selected_objects();
        let first = slide.parent_of(*objects.first()?)?;
        objects
            .iter()
            .all(|o| slide.parent_of(*o) == Some(first))
            .then_some(first)
            .flatten()
    }

    /// Escape: the selection becomes the group the selected objects are in.
    /// False when they are on the slide itself (or in different places).
    pub(super) fn select_parent(&mut self) -> bool {
        let Some(group) = self.selection_scope() else {
            return false;
        };
        let Some(slide) = self.current_slide() else {
            return false;
        };
        self.selection = selection_of(slide, &[Object::Group(group)]);
        true
    }

    // --- Making and dissolving ---

    /// Whether [`SlideView::group`] can make a group of the selection: two or
    /// more shapes or groups that are in the same place (all on the slide,
    /// or all in one group), none of them a placeholder.
    pub fn can_group(&self) -> bool {
        !self.strip_focus
            && !matches!(
                self.selection,
                Selection::Text { .. } | Selection::Cells { .. }
            )
            && self
                .current_slide()
                .is_some_and(|slide| slide.can_group(&self.selected_objects()))
    }

    /// Make one group of the selected shapes and groups. The group is where
    /// the topmost of them was in the drawing order, and is selected. One
    /// step of the history. False where [`SlideView::can_group`] is.
    pub fn group(&mut self) -> bool {
        self.commit_preedit();
        if !self.can_group() {
            return false;
        }
        let objects = self.selected_objects();
        self.edit(None, |slide, selection, _| {
            let Some(id) = slide.group_objects(&objects) else {
                return false;
            };
            *selection = selection_of(slide, &[Object::Group(id)]);
            true
        })
    }

    /// Whether [`SlideView::ungroup`] has a group to take apart.
    pub fn can_ungroup(&self) -> bool {
        !self.strip_focus
            && matches!(&self.selection, Selection::Objects { groups, .. } if !groups.is_empty())
    }

    /// Take the selected groups apart, one level: what was in them is in
    /// the place they were in, and stays selected. One step of the history.
    pub fn ungroup(&mut self) -> bool {
        self.commit_preedit();
        if !self.can_ungroup() {
            return false;
        }
        let objects = self.selected_objects();
        self.edit(None, |slide, selection, _| {
            let mut kept: Vec<Object> = Vec::new();
            let mut changed = false;
            for object in &objects {
                match *object {
                    Object::Group(g) => {
                        let inside = slide.ungroup(g);
                        changed |= !inside.is_empty();
                        kept.extend(inside);
                    }
                    other => kept.push(other),
                }
            }
            if !changed {
                return false;
            }
            *selection = selection_of(slide, &kept);
            true
        })
    }

    // --- Order ---

    /// Whether [`SlideView::order`] has something to move: objects that are
    /// all in the same place (on the slide, or in one group).
    pub fn can_order(&self) -> bool {
        if self.strip_focus {
            return false;
        }
        let Some(slide) = self.current_slide() else {
            return false;
        };
        let objects = self.selected_objects();
        let Some(first) = objects.first().and_then(|o| slide.parent_of(*o)) else {
            return false;
        };
        objects.iter().all(|o| slide.parent_of(*o) == Some(first))
            && slide
                .leaves(&objects)
                .iter()
                .all(|&i| slide.shapes.get(i).is_some_and(|s| !s.inherited))
    }

    /// Move the selected objects to the front or back, or one place forward
    /// or backward, among the objects in the same place: a group is one
    /// object among the slide's, a shape in a group is one among the group's
    /// own. One step of the history. False where nothing moved.
    pub fn order(&mut self, order: Order) -> bool {
        self.commit_preedit();
        if !self.can_order() {
            return false;
        }
        let objects = self.selected_objects();
        self.edit(None, |slide, selection, _| {
            let Some(moved) = slide.order_objects(&objects, order) else {
                return false;
            };
            *selection = match selection.clone() {
                Selection::Text {
                    cell,
                    anchor,
                    caret,
                    ..
                } => match moved.first() {
                    Some(Object::Shape(shape)) => Selection::Text {
                        shape: *shape,
                        cell,
                        anchor,
                        caret,
                    },
                    _ => selection_of(slide, &moved),
                },
                _ => selection_of(slide, &moved),
            };
            true
        })
    }

    // --- Copies, moves, arrangement ---

    /// Copies of the selection, a little down and to the right: a group is
    /// copied as a new group of copies of its shapes; a shape in a group is
    /// copied as a shape of the slide.
    pub(super) fn duplicate_objects_selected(&mut self) -> bool {
        let objects = self.selected_objects();
        if objects.is_empty() {
            return false;
        }
        self.edit(None, |slide, selection, _| {
            let made = slide.duplicate_objects(&objects, DUPLICATE_SHIFT, DUPLICATE_SHIFT);
            if made.is_empty() {
                return false;
            }
            *selection = selection_of(slide, &made);
            true
        })
    }

    pub(super) fn nudge_objects(&mut self, dx: i64, dy: i64) -> bool {
        let objects = self.selected_objects();
        if objects.is_empty() {
            return false;
        }
        self.edit(None, |slide, _, _| {
            slide.shift_objects(&objects, dx, dy);
            true
        })
    }

    /// The boxes of the groups that move along when the selection does.
    pub(super) fn moving_groups(&self, slide: &Slide) -> Vec<(u32, Frame)> {
        let Selection::Objects { groups, .. } = &self.selection else {
            return Vec::new();
        };
        let mut ids: Vec<u32> = Vec::new();
        for &g in groups {
            ids.push(g);
            ids.extend(slide.inner_groups(g));
        }
        ids.sort_unstable();
        ids.dedup();
        ids.into_iter()
            .filter_map(|id| Some((id, slide.group_at(id)?.pose.frame)))
            .collect()
    }

    /// [`SlideView::align`] with groups: each object by the box it is drawn
    /// in.
    pub(super) fn align_objects(&mut self, edge: AlignEdge) -> bool {
        let objects = self.selected_objects();
        if objects.is_empty() {
            return false;
        }
        self.edit(None, |slide, _, (width, height)| {
            let bounds: Vec<(Object, (f64, f64, f64, f64))> = objects
                .iter()
                .filter_map(|&o| Some((o, slide.pose_of(o)?.drawn_bounds())))
                .collect();
            if bounds.is_empty() {
                return false;
            }
            let (x0, y0, x1, y1) = if bounds.len() == 1 {
                (0.0, 0.0, width as f64, height as f64)
            } else {
                bounds
                    .iter()
                    .fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |a, (_, b)| {
                        (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))
                    })
            };
            let mut changed = false;
            for (object, b) in &bounds {
                let (dx, dy) = match edge {
                    AlignEdge::Left => (x0 - b.0, 0.0),
                    AlignEdge::Center => ((x0 + x1) / 2.0 - (b.0 + b.2) / 2.0, 0.0),
                    AlignEdge::Right => (x1 - b.2, 0.0),
                    AlignEdge::Top => (0.0, y0 - b.1),
                    AlignEdge::Middle => (0.0, (y0 + y1) / 2.0 - (b.1 + b.3) / 2.0),
                    AlignEdge::Bottom => (0.0, y1 - b.3),
                };
                if dx.abs() > 0.5 || dy.abs() > 0.5 {
                    slide.shift_objects(&[*object], emu(dx), emu(dy));
                    changed = true;
                }
            }
            changed
        })
    }

    /// [`SlideView::distribute`] with groups.
    pub(super) fn distribute_objects(&mut self, horizontal: bool) -> bool {
        let objects = self.selected_objects();
        if objects.len() < 3 {
            return false;
        }
        self.edit(None, |slide, _, (width, height)| {
            let mut spans: Vec<(Object, f64, f64)> = objects
                .iter()
                .filter_map(|&o| {
                    let b = slide.pose_of(o)?.drawn_bounds();
                    Some(if horizontal {
                        (o, b.0, b.2)
                    } else {
                        (o, b.1, b.3)
                    })
                })
                .collect();
            if spans.is_empty() {
                return false;
            }
            spans.sort_by(|a, b| a.1.total_cmp(&b.1));
            let total: f64 = spans.iter().map(|s| s.2 - s.1).sum();
            let (start, end, gaps) = if spans.len() >= 3 {
                let end = spans.iter().map(|s| s.2).fold(f64::MIN, f64::max);
                (spans[0].1, end, (spans.len() - 1) as f64)
            } else {
                let size = if horizontal { width } else { height } as f64;
                (0.0, size, (spans.len() + 1) as f64)
            };
            let gap = (end - start - total) / gaps;
            let mut at = if spans.len() >= 3 { start } else { start + gap };
            let mut changed = false;
            for (object, from, to) in spans {
                let delta = at - from;
                at += (to - from) + gap;
                if delta.abs() > 0.5 {
                    let (dx, dy) = if horizontal {
                        (emu(delta), 0)
                    } else {
                        (0, emu(delta))
                    };
                    slide.shift_objects(&[object], dx, dy);
                    changed = true;
                }
            }
            changed
        })
    }

    // --- Turning and flipping ---

    /// The pose of the first selected group, for what [`SlideView::rotation`]
    /// and [`SlideView::flips`] say of a group.
    pub(in crate::slide_view) fn selected_group_pose(&self) -> Option<Pose> {
        let slide = self.current_slide()?;
        match self.selected_objects().first()? {
            Object::Group(g) => slide.group_at(*g).map(|g| g.pose),
            Object::Shape(_) => None,
        }
    }

    /// Whether the selection has a group that can turn.
    pub(in crate::slide_view) fn group_can_turn(&self) -> bool {
        let Some(slide) = self.current_slide() else {
            return false;
        };
        self.selected_objects()
            .iter()
            .any(|o| matches!(o, Object::Group(g) if group_turns(slide, *g)))
    }

    /// Change the pose of each selected object with `change` (a group is
    /// turned as a whole, with all in it). `None` when no group is selected
    /// and the ordinary commands apply.
    pub(in crate::slide_view) fn turn_objects(
        &mut self,
        change: impl Fn(&mut Pose) -> bool,
    ) -> Option<bool> {
        if !matches!(self.selection, Selection::Objects { .. }) {
            return None;
        }
        self.commit_preedit();
        let objects = self.selected_objects();
        Some(self.edit(None, |slide, _, _| {
            let mut changed = false;
            for object in &objects {
                match *object {
                    Object::Group(g) => {
                        if !group_turns(slide, g) {
                            continue;
                        }
                        let Some(before) = slide.group_at(g).map(|g| g.pose) else {
                            continue;
                        };
                        let mut pose = before;
                        if change(&mut pose) && !pose.same(&before) {
                            slide.transform_group(g, pose);
                            changed = true;
                        }
                    }
                    Object::Shape(i) => {
                        let Some(shape) = slide.shapes.get_mut(i) else {
                            continue;
                        };
                        if shape.inherited
                            || matches!(shape.role, Role::Table | Role::Chart | Role::Graphic)
                        {
                            continue;
                        }
                        let before = Pose::of(shape);
                        let mut pose = before;
                        if change(&mut pose) && !pose.same(&before) {
                            pose.put(shape);
                            changed = true;
                        }
                    }
                }
            }
            changed
        }))
    }

    // --- Tab ---

    /// Tab and Shift+Tab: select the next or previous object of the slide
    /// (a group counts as one) when one is selected. The shapes of the
    /// layout and master are not selectable. Returns whether the selection
    /// moved.
    pub fn cycle_selection(&mut self, backwards: bool) -> bool {
        let Some(slide) = self.current_slide() else {
            return false;
        };
        let now = match &self.selection {
            Selection::Shape(i) => slide.object_in(None, *i),
            Selection::Objects { .. } => match self.selected_objects().as_slice() {
                [one] => Some(*one),
                _ => None,
            },
            _ => None,
        };
        let Some(now) = now else {
            return false;
        };
        let all = slide.objects_in(None);
        let Some(at) = all.iter().position(|o| *o == now) else {
            return false;
        };
        let next = if backwards {
            all[(at + all.len() - 1) % all.len()]
        } else {
            all[(at + 1) % all.len()]
        };
        if next == now {
            return false;
        }
        self.select_objects(&[next]);
        true
    }

    // --- The pointer ---

    /// What a click on shape `hit` selects: the outermost group around it
    /// that is not in the selection yet, or the shape itself.
    fn click_target(&self, slide: &Slide, hit: usize) -> Object {
        let scope: Vec<u32> = match &self.selection {
            Selection::Objects { groups, .. } => groups
                .iter()
                .flat_map(|&g| slide.group_chain(Some(g)))
                .collect(),
            other => other
                .shape()
                .map(|s| slide.shape_chain(s))
                .unwrap_or_default(),
        };
        slide
            .shape_chain(hit)
            .into_iter()
            .rev()
            .find(|g| !scope.contains(g))
            .map_or(Object::Shape(hit), Object::Group)
    }

    /// A press with groups in play: on a shape in a group, or with groups
    /// selected. `None` when the ordinary handling applies.
    pub(super) fn group_press(
        &mut self,
        point: Point,
        shift: bool,
        toggle: bool,
        _was_strip: bool,
        clicks: u32,
    ) -> Option<bool> {
        let slide = self.current_slide()?;
        if slide.groups.is_empty() {
            return None;
        }
        let hit = self.shape_at(point);
        let grouped = hit.is_some_and(|h| slide.shapes[h].group.is_some());
        if !grouped && !matches!(self.selection, Selection::Objects { .. }) {
            return None;
        }
        let in_text = matches!(self.selection, Selection::Text { shape, .. }
            if self.inside_text(shape, point));
        let extend = toggle || (shift && !in_text);
        let Some(hit) = hit else {
            if !extend {
                return None;
            }
            // A band that keeps what is selected.
            self.commit_preedit();
            let base = self.selection.shapes();
            self.leave_text();
            self.drag = Some(Drag::Band {
                from: point,
                to: point,
                base,
                moved: false,
            });
            self.touch();
            return Some(true);
        };
        let slide = slide.clone();
        if extend {
            self.commit_preedit();
            let scope = self.selection_scope();
            let object = slide
                .object_in(scope, hit)
                .or_else(|| slide.object_in(None, hit))?;
            let mut objects = self.selected_objects();
            match objects.iter().position(|o| *o == object) {
                Some(at) => {
                    objects.remove(at);
                }
                None => objects.push(object),
            }
            self.leave_text();
            self.selection = selection_of(&slide, &objects);
            if objects.contains(&object) {
                match &self.selection {
                    Selection::Shape(shape) => {
                        self.drag = Some(Drag::Pending {
                            shape: *shape,
                            from: point,
                            was_selected: false,
                            text_at: None,
                        });
                    }
                    Selection::None => self.drag = None,
                    _ => self.begin_many(point, None),
                }
            } else {
                self.drag = None;
            }
            self.touch();
            return Some(true);
        }
        let target = self.click_target(&slide, hit);
        let takes_text = slide.shapes[hit].takes_text();
        // Editing text: the ordinary handling of a shape that is selected.
        if target == Object::Shape(hit) && self.selection.shape() == Some(hit) {
            return None;
        }
        if clicks >= 2 && takes_text && target == Object::Shape(hit) {
            self.commit_preedit();
            self.leave_text();
            let at = self.text_at(hit, point).unwrap_or_default();
            self.click_text(hit, at, None, clicks);
            return Some(true);
        }
        self.commit_preedit();
        let in_selection = matches!(&self.selection, Selection::Objects { shapes, .. }
            if shapes.contains(&hit));
        if in_selection {
            // Dragging moves what is selected; a click picks one thing of it:
            // the target when it is one group or shape selected, else the
            // object of the selection that was hit.
            let tops = self.selected_objects();
            let picked = if tops.len() > 1 {
                tops.into_iter()
                    .find(|o| match *o {
                        Object::Shape(i) => i == hit,
                        Object::Group(g) => slide.members(g).contains(&hit),
                    })
                    .unwrap_or(target)
            } else {
                target
            };
            let then = selection_of(&slide, &[picked]);
            self.leave_text();
            self.begin_many(point, None);
            if let Some(Drag::Many { then: slot, .. }) = &mut self.drag {
                *slot = Some(then);
            }
            self.touch();
            return Some(true);
        }
        self.leave_text();
        match target {
            Object::Group(_) => {
                self.selection = selection_of(&slide, &[target]);
                self.begin_many(point, None);
            }
            Object::Shape(shape) => {
                let text_at = if takes_text {
                    self.text_at(shape, point)
                } else {
                    None
                };
                self.selection = Selection::Shape(shape);
                self.drag = Some(Drag::Pending {
                    shape,
                    from: point,
                    was_selected: false,
                    text_at,
                });
            }
        }
        self.touch();
        Some(true)
    }

    // --- The box ---

    /// The box around the selection, when it has handles: one group's own
    /// box, or the box around several objects.
    fn box_info(&self) -> Option<BoxInfo> {
        let slide = self.current_slide()?;
        if !matches!(
            self.selection,
            Selection::Shapes(_) | Selection::Objects { .. }
        ) {
            return None;
        }
        let objects = self.selected_objects();
        if let [Object::Group(g)] = objects.as_slice() {
            return Some(BoxInfo {
                pose: slide.group_at(*g)?.pose,
                group: Some(*g),
                objects,
            });
        }
        if objects.len() < 2 {
            return None;
        }
        let (l, t, r, b) = slide.bounds_of(&objects)?;
        let frame = Frame::new(emu(l), emu(t), emu(r - l).max(1), emu(b - t).max(1));
        Some(BoxInfo {
            pose: Pose::new(frame),
            objects,
            group: None,
        })
    }

    /// A press on a handle of the box, or on a group's rotation handle.
    pub(super) fn box_press(&mut self, point: Point) -> Option<bool> {
        let info = self.box_info()?;
        let shape = box_shape(&info.pose);
        let before = || Box::new(self.presentation.slides[self.current].clone());
        if let Some(group) = info.group
            && self.rotates(&info)
        {
            let (_, handle) = self.rotation_handle(&shape);
            if (handle - point).hypot() <= ROTATION_REACH * self.s() {
                let before = before();
                self.commit_preedit();
                self.drag = Some(Drag::BoxRotate { group, before });
                return Some(true);
            }
        }
        let reach = HANDLE * self.s();
        let (handle, _) = self
            .handles(&shape)
            .into_iter()
            .find(|(_, at)| (*at - point).hypot() <= reach)?;
        let before = before();
        self.commit_preedit();
        self.drag = Some(Drag::Box {
            handle,
            from: point,
            pose: info.pose,
            objects: info.objects,
            group: info.group,
            before,
        });
        Some(true)
    }

    fn rotates(&self, info: &BoxInfo) -> bool {
        match (info.group, self.current_slide()) {
            (Some(group), Some(slide)) => group_turns(slide, group),
            _ => false,
        }
    }

    /// The pointer over a handle of the box.
    pub(super) fn box_cursor(&self, point: Point) -> Option<Cursor> {
        let info = self.box_info()?;
        let shape = box_shape(&info.pose);
        if self.rotates(&info) {
            let (_, handle) = self.rotation_handle(&shape);
            if (handle - point).hypot() <= ROTATION_REACH * self.s() {
                return Some(Cursor::Rotate);
            }
        }
        let reach = HANDLE * self.s();
        let (handle, _) = self
            .handles(&shape)
            .into_iter()
            .find(|(_, at)| (*at - point).hypot() <= reach)?;
        Some(handle_cursor(
            handle,
            info.pose.rotation,
            (info.pose.flip_h, info.pose.flip_v),
        ))
    }

    /// The pointer moved while a handle of the box is dragged: everything in
    /// the box is scaled about the opposite handle.
    pub(super) fn box_drag(&mut self, drag: Drag, point: Point, shift: bool) -> bool {
        let Drag::Box {
            handle,
            from,
            pose,
            objects,
            group,
            before,
        } = drag
        else {
            return false;
        };
        let (_, per) = self.page();
        let (_, transform) = self.placed(&box_shape(&pose));
        let c = transform.as_coeffs();
        let linear = Affine::new([c[0], c[1], c[2], c[3], 0.0, 0.0]);
        let moved = linear.inverse() * Point::new(point.x - from.x, point.y - from.y);
        let delta = Vec2::new(moved.x / per, moved.y / per);
        let resized = resize(pose.frame, handle, delta, shift, false);
        let resized = keep_anchor(
            pose.frame,
            resized,
            handle,
            pose.rotation,
            (pose.flip_h, pose.flip_v),
        );
        let to = Pose {
            frame: resized,
            ..pose
        };
        let mut slide = (*before).clone();
        match group {
            Some(g) => slide.transform_group(g, to),
            None => slide.remap_objects(&objects, &pose, &to, true),
        }
        // A table follows the size of its frame.
        for i in slide.leaves(&objects) {
            if let (Some(old), Some(shape)) = (before.shapes.get(i), slide.shapes.get_mut(i))
                && let Some(table) = shape.table.as_mut()
            {
                tables::scale(table, old.frame, shape.frame);
            }
        }
        self.put_slide(slide)
    }

    /// The pointer moved while a group is turned by its rotation handle.
    pub(super) fn box_rotate_drag(&mut self, group: u32, point: Point, snap: bool) -> bool {
        let Some(Drag::BoxRotate { before, .. }) = self.drag.clone() else {
            return false;
        };
        let Some(old) = before.group_at(group).map(|g| g.pose) else {
            return false;
        };
        let (centre, _) = self.rotation_handle(&box_shape(&old));
        let (dx, dy) = (point.x - centre.x, point.y - centre.y);
        if dx.hypot(dy) < 1.0 {
            return false;
        }
        let mut degrees = dx.atan2(-dy).to_degrees();
        if snap {
            degrees = (degrees / SNAP).round() * SNAP;
        }
        let to = Pose {
            rotation: degrees.rem_euclid(360.0),
            ..old
        };
        let mut slide = (*before).clone();
        slide.transform_group(group, to);
        self.put_slide(slide)
    }

    /// Show `slide` as the current slide while a drag goes on (outside the
    /// history).
    fn put_slide(&mut self, slide: Slide) -> bool {
        let index = self.current;
        if self.presentation.slides.get(index) == Some(&slide) {
            return false;
        }
        match Arc::make_mut(&mut self.presentation).slides.get_mut(index) {
            Some(place) => *place = slide,
            None => return false,
        }
        self.forget(Some(index));
        true
    }

    /// The outlines of the selected groups, and the handles of the box.
    pub(super) fn draw_objects(&mut self, page: Rect) {
        let s = self.s();
        let accent = self.style.accent;
        let presentation = self.presentation.clone();
        let Some(slide) = presentation.slides.get(self.current) else {
            return;
        };
        let per = page.width() / presentation.size.0.max(1) as f64;
        if let Selection::Objects { .. } = &self.selection {
            let line = (1.5 * s).round().max(1.0);
            let objects = self.selected_objects();
            let mut all: Option<Rect> = None;
            for object in &objects {
                let shape = match *object {
                    Object::Group(g) => match slide.group_at(g) {
                        Some(group) => box_shape(&group.pose),
                        None => continue,
                    },
                    Object::Shape(i) => match slide.shapes.get(i) {
                        Some(shape) => shape.clone(),
                        None => continue,
                    },
                };
                let rect = Self::frame_rect(&shape.frame, page, per);
                self.ctx.set_transform(shape_transform(&shape, rect));
                self.ctx.set_paint(color(accent));
                self.ctx.set_stroke(Stroke::new(line));
                if shape.geometry == Geometry::Line {
                    self.ctx.stroke_path(
                        &Line::new((rect.x0, rect.y0), (rect.x1, rect.y1)).to_path(0.1),
                    );
                } else {
                    self.ctx.stroke_rect(&rect);
                }
                self.ctx.set_transform(Affine::IDENTITY);
                let (_, transform) = self.placed(&shape);
                let corners = [
                    Point::new(rect.x0, rect.y0),
                    Point::new(rect.x1, rect.y0),
                    Point::new(rect.x1, rect.y1),
                    Point::new(rect.x0, rect.y1),
                ]
                .map(|p| transform * p);
                let mut bounds = Rect::new(corners[0].x, corners[0].y, corners[0].x, corners[0].y);
                for p in &corners[1..] {
                    bounds = bounds.union_pt(*p);
                }
                all = Some(all.map_or(bounds, |a| a.union(bounds)));
            }
            if let Some(all) = all
                && objects.len() > 1
            {
                self.ctx.set_paint(color(accent));
                self.ctx
                    .set_stroke(Stroke::new(s.max(1.0)).with_dashes(0.0, [4.0 * s, 3.0 * s]));
                self.ctx.stroke_rect(&all.inflate(3.0 * s, 3.0 * s));
            }
        }
        let Some(info) = self.box_info() else {
            return;
        };
        let shape = box_shape(&info.pose);
        let half = HANDLE * s / 2.0;
        self.ctx.set_transform(Affine::IDENTITY);
        for (_, at) in self.handles(&shape) {
            let square = Rect::new(at.x - half, at.y - half, at.x + half, at.y + half);
            self.ctx.set_paint(color([0xff, 0xff, 0xff, 0xff]));
            self.ctx.fill_rect(&square);
            self.ctx.set_paint(color(accent));
            self.ctx.set_stroke(Stroke::new(s.max(1.0)));
            self.ctx.stroke_rect(&square);
        }
        if self.rotates(&info) {
            let (rect, _) = self.placed(&shape);
            let (centre, handle) = self.rotation_handle(&shape);
            let up = info.pose.rotation.to_radians();
            let half = rect.height() / 2.0;
            let edge = Point::new(centre.x + half * up.sin(), centre.y - half * up.cos());
            self.ctx.set_paint(color(accent));
            self.ctx.set_stroke(Stroke::new(s.max(1.0)));
            self.ctx.stroke_path(&Line::new(edge, handle).to_path(0.1));
            let dot = Circle::new(handle, DOT * s);
            self.ctx.set_paint(color([0xff, 0xff, 0xff, 0xff]));
            self.ctx.fill_path(&dot.to_path(0.1));
            self.ctx.set_paint(color(accent));
            self.ctx.stroke_path(&dot.to_path(0.1));
        }
    }

    // --- Paste ---

    /// Paste a clip that has groups: the groups are made again (new ids,
    /// written as new groups), the shapes are put in them; each group or loose
    /// shape moves and is kept on the slide as a whole.
    pub(super) fn paste_grouped(
        &mut self,
        clip: &ShapeClip,
        own_slide: bool,
        shift: i64,
        resized: bool,
    ) -> PasteOutcome {
        let (width, height) = self.presentation.size;
        let mut left_out = 0;
        let mut shapes: Vec<Shape> = Vec::new();
        for shape in &clip.shapes {
            let made = if own_slide && shape.source.is_some() {
                let mut copy = shape.clone();
                if let Some(source) = copy.source.as_mut() {
                    source.copy = true;
                }
                copy
            } else if can_write_as_new(shape) {
                as_new_shape(shape)
            } else {
                left_out += 1;
                continue;
            };
            shapes.push(made);
        }
        // How far each outermost group or loose shape moves: by `shift`, and
        // kept on the slide when it moved or came from a larger one.
        let base = |frame: Frame| -> (i64, i64) {
            let (mut x, mut y) = (frame.x + shift, frame.y + shift);
            if resized || shift > 0 {
                x = x.min(width - frame.width).max(0);
                y = y.min(height - frame.height).max(0);
            }
            (x - frame.x, y - frame.y)
        };
        // On another slide the copies, all together, step aside from a shape
        // that has its corner where theirs is.
        let (aside_x, aside_y) = if own_slide {
            (0, 0)
        } else {
            let moved = |frame: Frame| {
                let (dx, dy) = base(frame);
                Frame {
                    x: frame.x + dx,
                    y: frame.y + dy,
                    ..frame
                }
            };
            let mut frames: Vec<Frame> = clip
                .groups
                .iter()
                .filter(|g| g.parent.is_none())
                .map(|g| moved(g.pose.frame))
                .collect();
            frames.extend(
                shapes
                    .iter()
                    .filter(|s| s.group.is_none())
                    .map(|s| moved(s.frame)),
            );
            self.presentation
                .slides
                .get(self.current)
                .map_or((0, 0), |slide| {
                    aster_slides::place::step_aside(slide, &frames, (width, height))
                })
        };
        let delta = |frame: Frame| -> (i64, i64) {
            let (dx, dy) = base(frame);
            (dx + aside_x, dy + aside_y)
        };
        let root_of = |group: Option<u32>| -> Option<u32> {
            let mut at = group?;
            for _ in 0..300 {
                match clip
                    .groups
                    .iter()
                    .find(|g| g.id == at)
                    .and_then(|g| g.parent)
                {
                    Some(parent) => at = parent,
                    None => break,
                }
            }
            Some(at)
        };
        let pasted_shapes = shapes.len();
        if pasted_shapes == 0 {
            return PasteOutcome {
                pasted: 0,
                left_out,
            };
        }
        let changed = self.edit(None, |slide, selection, _| {
            let mut next = slide.groups.iter().map(|g| g.id).max().map_or(1, |m| m + 1);
            let renamed: Vec<(u32, u32)> = clip
                .groups
                .iter()
                .map(|g| {
                    next += 1;
                    (g.id, next - 1)
                })
                .collect();
            let rename = |g: u32| renamed.iter().find(|(old, _)| *old == g).map(|(_, n)| *n);
            for group in &clip.groups {
                let (dx, dy) = match root_of(Some(group.id)) {
                    Some(root) => match clip.groups.iter().find(|g| g.id == root) {
                        Some(root) => delta(root.pose.frame),
                        None => (0, 0),
                    },
                    None => (0, 0),
                };
                let mut pose = group.pose;
                pose.frame.x += dx;
                pose.frame.y += dy;
                slide.groups.push(Group {
                    id: rename(group.id).unwrap_or(0),
                    parent: group.parent.and_then(rename),
                    pose,
                    child_space: pose.frame,
                    name: group.name.clone(),
                    source: None,
                });
            }
            let first = slide.shapes.len();
            for mut shape in shapes {
                let (dx, dy) = match root_of(shape.group) {
                    Some(root) => match clip.groups.iter().find(|g| g.id == root) {
                        Some(root) => delta(root.pose.frame),
                        None => (0, 0),
                    },
                    None => delta(shape.frame),
                };
                shape.frame.x += dx;
                shape.frame.y += dy;
                shape.group = shape.group.and_then(rename);
                slide.shapes.push(shape);
            }
            slide.renumber_copies(first);
            slide.tidy_groups();
            let mut objects: Vec<Object> = Vec::new();
            for i in first..slide.shapes.len() {
                if let Some(object) = slide.object_in(None, i)
                    && !objects.contains(&object)
                {
                    objects.push(object);
                }
            }
            *selection = selection_of(slide, &objects);
            true
        });
        if !changed {
            return PasteOutcome::default();
        }
        PasteOutcome {
            pasted: pasted_shapes,
            left_out,
        }
    }
}
