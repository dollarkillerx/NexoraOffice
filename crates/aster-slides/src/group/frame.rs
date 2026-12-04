//! A group's frame follows its members.
//!
//! After an edit that moved, resized, turned, added or took away a member of
//! a group (or text that made a member grow), the group's frame is the
//! bounds of its members again, up the chain of groups around it, without
//! moving anything that is drawn.
//!
//! A group has two boxes: where it is drawn (`pose`: `a:off`, `a:ext`) and the
//! space its members' own numbers are in (`child_space`: `a:chOff`,
//! `a:chExt`). Both are changed, to the same bounds, one in each space: the
//! members' numbers do not change (a member that was not edited keeps its
//! element's bytes) and the mapping from them to the slide is the same, so
//! nothing moves. The mapping is the same because the scale (box over child
//! space) is kept: the new box is the old mapping applied to the new child
//! space. Groups made here and the usual groups of a file have a scale of
//! one, where this is exact to the EMU; a group that scales its children is
//! kept to rounding, which can make its members' numbers differ by an EMU
//! (they are then written again).
//!
//! A group left with a single member (or group) by a member being taken out
//! is dissolved, as PowerPoint does; one left with none goes with
//! [`Slide::tidy_groups`]. A group that had a single member when the edit
//! began is left alone.

use super::*;

/// What a group directly holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Shape(u32),
    Group(u32),
}

/// The direct members of group `id` with where each is in the group's child
/// space.
fn members(slide: &Slide, id: u32) -> Vec<(Key, Pose)> {
    let Some(group) = slide.group_at(id) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for shape in &slide.shapes {
        if !shape.inherited && shape.group == Some(id) {
            out.push((Key::Shape(shape.uid), group.inverse(&Pose::of(shape))));
        }
    }
    for other in &slide.groups {
        if other.parent == Some(id) {
            out.push((Key::Group(other.id), group.inverse(&other.pose)));
        }
    }
    out
}

fn near(a: &Pose, b: &Pose) -> bool {
    let close = |x: i64, y: i64| (x - y).abs() <= 2;
    close(a.frame.x, b.frame.x)
        && close(a.frame.y, b.frame.y)
        && close(a.frame.width, b.frame.width)
        && close(a.frame.height, b.frame.height)
        && a.flip_h == b.flip_h
        && a.flip_v == b.flip_v
        && (a.rotation - b.rotation)
            .rem_euclid(360.0)
            .min((b.rotation - a.rotation).rem_euclid(360.0))
            < 0.01
}

fn same_members(a: &[(Key, Pose)], b: &[(Key, Pose)]) -> bool {
    a.len() == b.len()
        && a.iter().all(|(key, pose)| {
            b.iter()
                .find(|(k, _)| k == key)
                .is_some_and(|(_, other)| near(pose, other))
        })
}

impl Slide {
    /// The groups made over again after an edit (`before` is the slide as it
    /// was): a group whose members were edited gets the bounds of its
    /// members as its frame, and a group left with one member is dissolved
    /// (see the module). Shapes must have their ids
    /// ([`Slide::assign_uids`]). Returns whether anything changed.
    pub fn settle_groups(&mut self, before: &Slide) -> bool {
        if self.groups.is_empty() {
            return false;
        }
        let mut changed = false;
        // A group of two that lost one: it goes.
        let lonely: Vec<u32> = self
            .groups
            .iter()
            .filter(|g| {
                members(self, g.id).len() == 1
                    && before
                        .group_at(g.id)
                        .is_some_and(|b| members(before, b.id).len() > 1)
            })
            .map(|g| g.id)
            .collect();
        for id in lonely {
            // Its member goes where the group was in the group around it.
            if self.group_at(id).is_some() && members(self, id).len() == 1 {
                self.ungroup(id);
                changed = true;
            }
        }
        // The innermost first: a group's box is one of its group's members.
        let mut order: Vec<(usize, u32)> = self
            .groups
            .iter()
            .map(|g| (self.group_chain(Some(g.id)).len(), g.id))
            .collect();
        order.sort_by_key(|a| std::cmp::Reverse(a.0));
        for (_, id) in order {
            let Some(old) = before.group_at(id) else {
                continue;
            };
            let now = members(self, id);
            if now.is_empty() || same_members(&members(before, old.id), &now) {
                continue;
            }
            changed |= self.fit_group(id, &now);
        }
        changed
    }

    /// Make the frame of group `id` the bounds of `members` (its members and
    /// their poses in its child space).
    fn fit_group(&mut self, id: u32, members: &[(Key, Pose)]) -> bool {
        let Some(at) = self.group_position(id) else {
            return false;
        };
        let mut bounds: Option<(f64, f64, f64, f64)> = None;
        for (_, pose) in members {
            let b = pose.drawn_bounds();
            bounds = Some(bounds.map_or(b, |a| {
                (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))
            }));
        }
        let Some((l, t, r, b)) = bounds else {
            return false;
        };
        let child = Frame::new(emu(l), emu(t), emu(r - l).max(0), emu(b - t).max(0));
        // A box with no width or height would lose the scale.
        if child.width <= 0 || child.height <= 0 || child == self.groups[at].child_space {
            return false;
        }
        let pose = self.groups[at].forward(&Pose::new(child));
        self.groups[at].pose = pose;
        self.groups[at].child_space = child;
        true
    }
}

#[cfg(test)]
mod tests;
