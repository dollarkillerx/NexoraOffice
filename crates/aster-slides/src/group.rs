//! Groups of shapes.
//!
//! A slide keeps its shapes flat, in drawing order, as the reader flattens
//! `p:grpSp` elements; each shape says which group it is directly in
//! ([`Shape::group`]) and the slide lists its groups ([`Slide::groups`]),
//! each with its parent. The shapes of a group (and of its groups) are next
//! to each other in [`Slide::shapes`].
//!
//! Everything has two places: where it is drawn, and where the file says it
//! is. A shape's `frame`, `rotation` and flips are where it is drawn, on the
//! slide, whatever groups it is in; a [`Group`]'s `pose` is its box on the
//! slide in the same terms (turned and flipped with all the groups around
//! it). What the file says is relative to the group the element is in: its
//! `a:xfrm` is in that group's child space (`chOff`, `chExt`), which the
//! group's own transform maps into its parent's. [`Group::forward`] and
//! [`Group::inverse`] go between the two, with the rules of DrawingML: the
//! child space is scaled onto the group's box (about its centre), mirrored
//! by the flips, then turned by the rotation. A child's size scales along
//! its own axes, and its turn adds to the group's (mirrored when exactly one
//! flip is on).
//!
//! Editing keeps both in step: a group that moves, scales, turns or flips
//! takes everything in it along ([`Slide::transform_group`]), so that the
//! file keeps the children's own transforms and only the group's changes.
//! The saver finds what changed by asking what the file's numbers would be
//! drawn as under the group as it is now ([`ShapeSource::child`]) and
//! comparing that with the shape.
//!
//! A group made here ([`Slide::group_objects`]) has a child space that is
//! its own box and no turn of its own, so that its members' transforms are
//! the same numbers inside it as outside.

use crate::{Frame, Shape, Slide};

/// Where something stands: its frame (unturned), its clockwise rotation in
/// degrees and its flips. For a shape or group in a group, either as drawn
/// on the slide or as the file says (child space), as the name of the
/// place says.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Pose {
    pub frame: Frame,
    pub rotation: f64,
    pub flip_h: bool,
    pub flip_v: bool,
}

impl Pose {
    pub fn new(frame: Frame) -> Self {
        Self {
            frame,
            ..Self::default()
        }
    }

    /// Where a shape is drawn.
    pub fn of(shape: &Shape) -> Self {
        Self {
            frame: shape.frame,
            rotation: shape.rotation,
            flip_h: shape.flip_h,
            flip_v: shape.flip_v,
        }
    }

    /// Put this in a shape as where it is drawn.
    pub fn put(&self, shape: &mut Shape) {
        shape.frame = self.frame;
        shape.rotation = self.rotation;
        shape.flip_h = self.flip_h;
        shape.flip_v = self.flip_v;
    }

    /// The same place: the same frame and flips, and a rotation that is the
    /// same turn (to the file's precision).
    pub fn same(&self, other: &Pose) -> bool {
        self.frame == other.frame
            && self.flip_h == other.flip_h
            && self.flip_v == other.flip_v
            && turn_units(self.rotation) == turn_units(other.rotation)
    }

    /// The centre of the frame.
    pub fn centre(&self) -> (f64, f64) {
        (
            self.frame.x as f64 + self.frame.width as f64 / 2.0,
            self.frame.y as f64 + self.frame.height as f64 / 2.0,
        )
    }

    /// The box this takes on the slide as drawn: its frame turned about its
    /// centre, as left, top, right, bottom.
    pub fn drawn_bounds(&self) -> (f64, f64, f64, f64) {
        let (cx, cy) = self.centre();
        let (w, h) = (self.frame.width as f64, self.frame.height as f64);
        let (sin, cos) = self.rotation.to_radians().sin_cos();
        let half_w = (w / 2.0 * cos).abs() + (h / 2.0 * sin).abs();
        let half_h = (w / 2.0 * sin).abs() + (h / 2.0 * cos).abs();
        (cx - half_w, cy - half_h, cx + half_w, cy + half_h)
    }
}

/// A rotation in the file's 60000ths of a degree, in `[0, 21600000)`.
fn turn_units(degrees: f64) -> i64 {
    if !degrees.is_finite() {
        return 0;
    }
    ((degrees.rem_euclid(360.0) * 60_000.0).round() as i64) % 21_600_000
}

fn normal(degrees: f64) -> f64 {
    turn_units(degrees) as f64 / 60_000.0
}

fn emu(value: f64) -> i64 {
    if value.is_finite() {
        value.round().clamp(-1.0e12, 1.0e12) as i64
    } else {
        0
    }
}

/// A pose in floating point: centre and size.
#[derive(Clone, Copy, Debug)]
struct Pf {
    cx: f64,
    cy: f64,
    w: f64,
    h: f64,
    rot: f64,
    fh: bool,
    fv: bool,
}

impl Pf {
    fn of(pose: &Pose) -> Self {
        let (cx, cy) = pose.centre();
        Self {
            cx,
            cy,
            w: pose.frame.width as f64,
            h: pose.frame.height as f64,
            rot: pose.rotation,
            fh: pose.flip_h,
            fv: pose.flip_v,
        }
    }

    fn pose(&self) -> Pose {
        Pose {
            frame: Frame::new(
                emu(self.cx - self.w / 2.0),
                emu(self.cy - self.h / 2.0),
                emu(self.w).max(0),
                emu(self.h).max(0),
            ),
            rotation: normal(self.rot),
            flip_h: self.fh,
            flip_v: self.fv,
        }
    }
}

/// A group's place as the maths needs it.
#[derive(Clone, Copy, Debug)]
struct Space {
    at: Pf,
    /// Child space: x, y, width, height.
    ch: [f64; 4],
}

impl Space {
    /// How much the child space is scaled, per axis.
    fn scale(&self) -> (f64, f64) {
        let axis = |own: f64, child: f64| {
            if child > 0.0 && own.is_finite() {
                own / child
            } else {
                1.0
            }
        };
        (axis(self.at.w, self.ch[2]), axis(self.at.h, self.ch[3]))
    }

    fn forward(&self, c: &Pf) -> Pf {
        let (sx, sy) = self.scale();
        let mut x = (c.cx - (self.ch[0] + self.ch[2] / 2.0)) * sx;
        let mut y = (c.cy - (self.ch[1] + self.ch[3] / 2.0)) * sy;
        if self.at.fh {
            x = -x;
        }
        if self.at.fv {
            y = -y;
        }
        let (sin, cos) = self.at.rot.to_radians().sin_cos();
        let mirrored = self.at.fh != self.at.fv;
        Pf {
            cx: self.at.cx + x * cos - y * sin,
            cy: self.at.cy + x * sin + y * cos,
            w: c.w * sx,
            h: c.h * sy,
            rot: if mirrored { -c.rot } else { c.rot } + self.at.rot,
            fh: c.fh != self.at.fh,
            fv: c.fv != self.at.fv,
        }
    }

    fn inverse(&self, e: &Pf) -> Pf {
        let (mut sx, mut sy) = self.scale();
        if sx.abs() < 1e-9 {
            sx = 1.0;
        }
        if sy.abs() < 1e-9 {
            sy = 1.0;
        }
        let (sin, cos) = (-self.at.rot).to_radians().sin_cos();
        let (dx, dy) = (e.cx - self.at.cx, e.cy - self.at.cy);
        let mut x = dx * cos - dy * sin;
        let mut y = dx * sin + dy * cos;
        if self.at.fh {
            x = -x;
        }
        if self.at.fv {
            y = -y;
        }
        let mirrored = self.at.fh != self.at.fv;
        let turned = e.rot - self.at.rot;
        Pf {
            cx: self.ch[0] + self.ch[2] / 2.0 + x / sx,
            cy: self.ch[1] + self.ch[3] / 2.0 + y / sy,
            w: e.w / sx,
            h: e.h / sy,
            rot: if mirrored { -turned } else { turned },
            fh: e.fh != self.at.fh,
            fv: e.fv != self.at.fv,
        }
    }
}

/// A group of shapes (and groups) on a slide.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    /// Unique on its slide. The groups read from a part of the file have the
    /// number of their element (counting `p:grpSp` in document order from 0)
    /// plus 1.
    pub id: u32,
    /// The group it is directly in; `None` on the slide itself.
    pub parent: Option<u32>,
    /// Where its box is drawn.
    pub pose: Pose,
    /// What its children's transforms are measured in (`chOff`, `chExt`).
    /// Scaling a group changes its box, not this. Only when its members
    /// change does it follow them ([`Slide::settle_groups`]), and then
    /// together with the box, so that every member stays where it is drawn
    /// and what a member's element says stays true.
    pub child_space: Frame,
    pub name: String,
    /// Where it was read from; `None` for a group made here.
    pub source: Option<GroupSource>,
}

/// A group as read from its slide's part.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct GroupSource {
    /// Which `p:grpSp` of the part, counting them in document order.
    pub index: u32,
    /// The transform of the element, in the child space of `in_group`.
    pub pose: Pose,
    /// The group whose child space `pose` is in (`None`: the slide).
    pub in_group: Option<u32>,
    /// The element has a transform (a group without one is drawn as if its
    /// child space were the slide).
    pub has_xfrm: bool,
    /// The `p:cNvPr id` of the element, which animations name the group by;
    /// 0 when unknown.
    pub id: u32,
    /// Its `a:hlinkClick`, as read (kept in the bytes; not set here).
    pub link: Option<crate::Link>,
    /// The child space (`chOff`, `chExt`) as read. The group's frame follows
    /// its members (see [`Slide::settle_groups`]), which changes the child
    /// space and the box together; the saver writes both again when this is
    /// not what the group has.
    pub child_space: Frame,
}

impl Group {
    fn space(&self) -> Space {
        Space {
            at: Pf::of(&self.pose),
            ch: [
                self.child_space.x as f64,
                self.child_space.y as f64,
                self.child_space.width as f64,
                self.child_space.height as f64,
            ],
        }
    }

    /// Where something that has `child` in this group's child space is
    /// drawn on the slide.
    pub fn forward(&self, child: &Pose) -> Pose {
        self.space().forward(&Pf::of(child)).pose()
    }

    /// The transform in this group's child space of something drawn at `at`
    /// on the slide.
    pub fn inverse(&self, at: &Pose) -> Pose {
        self.space().inverse(&Pf::of(at)).pose()
    }
}

/// One thing on a slide that moves as a whole: a shape or a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Object {
    Shape(usize),
    Group(u32),
}

/// Where an order command puts objects among their neighbours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Front,
    Back,
    /// One place nearer the front.
    Forward,
    /// One place nearer the back.
    Backward,
}

/// The most levels of groups followed (a loop in a damaged slide stops
/// here).
const DEEPEST: usize = 300;

impl Slide {
    pub fn group_at(&self, id: u32) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }

    fn group_position(&self, id: u32) -> Option<usize> {
        self.groups.iter().position(|g| g.id == id)
    }

    /// The groups around a group or shape, from the innermost out; `from`
    /// is the group it is directly in.
    pub fn group_chain(&self, from: Option<u32>) -> Vec<u32> {
        let mut chain = Vec::new();
        let mut at = from;
        while let Some(id) = at {
            if chain.len() >= DEEPEST || chain.contains(&id) {
                break;
            }
            let Some(group) = self.group_at(id) else {
                break;
            };
            chain.push(id);
            at = group.parent;
        }
        chain
    }

    /// The outermost group a shape is in.
    pub fn outermost_group(&self, shape: usize) -> Option<u32> {
        self.group_chain(self.shapes.get(shape)?.group)
            .last()
            .copied()
    }

    /// The groups around shape `shape`, from the innermost out.
    pub fn shape_chain(&self, shape: usize) -> Vec<u32> {
        self.shapes
            .get(shape)
            .map(|s| self.group_chain(s.group))
            .unwrap_or_default()
    }

    /// Whether group `id` is `inside` or inside it.
    pub fn group_within(&self, id: u32, inside: u32) -> bool {
        self.group_chain(Some(id)).contains(&inside)
    }

    /// The shapes in a group, at any depth, ascending.
    pub fn members(&self, id: u32) -> Vec<usize> {
        self.shapes
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.inherited && s.group.is_some_and(|g| self.group_within(g, id)))
            .map(|(i, _)| i)
            .collect()
    }

    /// The groups in a group, at any depth (not itself).
    pub fn inner_groups(&self, id: u32) -> Vec<u32> {
        self.groups
            .iter()
            .filter(|g| g.id != id && self.group_within(g.id, id))
            .map(|g| g.id)
            .collect()
    }

    /// The object that contains shape `shape` and sits directly in `scope`
    /// (a group, or `None` for the slide): the shape itself when it is
    /// directly in `scope`, else the group of `scope` it is in. `None` when
    /// the shape is not in `scope`.
    pub fn object_in(&self, scope: Option<u32>, shape: usize) -> Option<Object> {
        let found = self.shapes.get(shape)?;
        if found.group == scope {
            return Some(Object::Shape(shape));
        }
        let chain = self.group_chain(found.group);
        match scope {
            None => chain.last().map(|&g| Object::Group(g)),
            Some(scope) => {
                let at = chain.iter().position(|&g| g == scope)?;
                at.checked_sub(1).map(|i| Object::Group(chain[i]))
            }
        }
    }

    /// The group an object is directly in.
    pub fn parent_of(&self, object: Object) -> Option<Option<u32>> {
        match object {
            Object::Shape(i) => self.shapes.get(i).map(|s| s.group),
            Object::Group(g) => self.group_at(g).map(|g| g.parent),
        }
    }

    /// The shapes of some objects, ascending.
    pub fn leaves(&self, objects: &[Object]) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        for object in objects {
            match *object {
                Object::Shape(i) => out.push(i),
                Object::Group(g) => out.extend(self.members(g)),
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Where an object is drawn.
    pub fn pose_of(&self, object: Object) -> Option<Pose> {
        match object {
            Object::Shape(i) => self.shapes.get(i).map(Pose::of),
            Object::Group(g) => self.group_at(g).map(|g| g.pose),
        }
    }

    /// The box of some objects on the slide as drawn, left, top, right,
    /// bottom in EMU; a group counts by its own box.
    pub fn bounds_of(&self, objects: &[Object]) -> Option<(f64, f64, f64, f64)> {
        let mut all: Option<(f64, f64, f64, f64)> = None;
        for object in objects {
            let b = self.pose_of(*object)?.drawn_bounds();
            all = Some(all.map_or(b, |a| {
                (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))
            }));
        }
        all
    }

    /// An id no group has and none that anything still names: a shape's
    /// `source.child_in` or a group's `source.in_group` may name a group
    /// that was taken apart, and a new group with its id would be taken for
    /// the space those numbers are in.
    fn new_group_id(&self) -> u32 {
        let named = self
            .shapes
            .iter()
            .filter_map(|s| s.source.as_ref().and_then(|src| src.child_in))
            .chain(
                self.groups
                    .iter()
                    .filter_map(|g| g.source.as_ref().and_then(|src| src.in_group)),
            );
        self.groups
            .iter()
            .map(|g| g.id)
            .chain(named)
            .max()
            .map_or(1, |m| m + 1)
    }

    /// Groups with no shape in them are taken out; the shapes' groups that
    /// do not exist are cleared.
    pub fn tidy_groups(&mut self) {
        let known: Vec<u32> = self.groups.iter().map(|g| g.id).collect();
        for shape in &mut self.shapes {
            if shape.group.is_some_and(|g| !known.contains(&g)) {
                shape.group = None;
            }
        }
        loop {
            let used: Vec<u32> = self
                .shapes
                .iter()
                .filter_map(|s| s.group)
                .chain(self.groups.iter().filter_map(|g| g.parent))
                .collect();
            let before = self.groups.len();
            self.groups.retain(|g| used.contains(&g.id));
            if self.groups.len() == before {
                break;
            }
        }
        let known: Vec<u32> = self.groups.iter().map(|g| g.id).collect();
        for group in &mut self.groups {
            if group.parent.is_some_and(|p| !known.contains(&p)) {
                group.parent = None;
            }
        }
    }

    // --- Making and dissolving ---

    /// Whether the objects can be made into one group: two or more, all
    /// directly in the same group (or all on the slide), none from the
    /// layout, and no placeholder among their shapes.
    pub fn can_group(&self, objects: &[Object]) -> bool {
        if objects.len() < 2 {
            return false;
        }
        let mut parent = None;
        for (n, object) in objects.iter().enumerate() {
            let Some(p) = self.parent_of(*object) else {
                return false;
            };
            if n == 0 {
                parent = Some(p);
            } else if parent != Some(p) {
                return false;
            }
            if objects[..n].contains(object) {
                return false;
            }
        }
        self.leaves(objects).iter().all(|&i| {
            self.shapes.get(i).is_some_and(|s| {
                !s.inherited
                    && s.placeholder.is_none()
                    && !matches!(s.role, crate::Role::Title | crate::Role::Body | crate::Role::Footer)
                    // In an `AlternateContent` group that is not modelled.
                    && !(s.source.as_ref().is_some_and(|src| src.group.is_some() && src.child.is_none()))
            })
        })
    }

    /// Make a group of the objects (see [`Slide::can_group`]). Its shapes are
    /// put together where the topmost of them was. Returns the new group's
    /// id.
    pub fn group_objects(&mut self, objects: &[Object]) -> Option<u32> {
        if !self.can_group(objects) {
            return None;
        }
        let parent = self.parent_of(objects[0])?;
        let id = self.new_group_id();
        let leaves = self.leaves(objects);
        // The box, in the child space of the parent.
        let mut bounds: Option<(f64, f64, f64, f64)> = None;
        for object in objects {
            let at = self.pose_of(*object)?;
            let in_parent = match parent.and_then(|p| self.group_at(p)) {
                Some(p) => p.inverse(&at),
                None => at,
            };
            let b = in_parent.drawn_bounds();
            bounds = Some(bounds.map_or(b, |a| {
                (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))
            }));
        }
        let (l, t, r, b) = bounds?;
        let file = Pose::new(Frame::new(
            emu(l),
            emu(t),
            emu(r - l).max(0),
            emu(b - t).max(0),
        ));
        let pose = match parent.and_then(|p| self.group_at(p)) {
            Some(p) => p.forward(&file),
            None => file,
        };
        let name = self.unused_group_name();
        // Members the user changed since they were read (resized, moved,
        // turned) are not what their element says: they are not redrawn
        // from it below.
        let parent_group = parent.and_then(|p| self.group_at(p)).cloned();
        let changed: Vec<usize> = leaves
            .iter()
            .copied()
            .filter(|&i| member_changed(&self.shapes[i], parent, parent_group.as_ref()))
            .collect();
        // The members' transforms are the same numbers inside the new group
        // as inside the parent: what a member read from the file says stays
        // true, now of the new group.
        for object in objects {
            match *object {
                Object::Shape(i) => {
                    let shape = &mut self.shapes[i];
                    shape.group = Some(id);
                    carry_into(shape, parent, id);
                }
                Object::Group(g) => {
                    if let Some(pos) = self.group_position(g) {
                        let group = &mut self.groups[pos];
                        group.parent = Some(id);
                        if let Some(source) = group.source.as_mut()
                            && source.in_group == parent
                        {
                            source.in_group = Some(id);
                        }
                    }
                }
            }
        }
        self.groups.push(Group {
            id,
            parent,
            pose,
            child_space: file.frame,
            name,
            source: None,
        });
        // What the members are drawn as, from what they say.
        self.settle(id, &changed);
        // Together, where the topmost one was.
        let top = *leaves.last()?;
        let mut moved = Vec::with_capacity(leaves.len());
        for &i in leaves.iter().rev() {
            moved.push(self.shapes.remove(i));
        }
        moved.reverse();
        let at = top + 1 - leaves.len();
        for (k, shape) in moved.into_iter().enumerate() {
            self.shapes.insert(at + k, shape);
        }
        Some(id)
    }

    fn unused_group_name(&self) -> String {
        let mut n = self.groups.len() + 1;
        loop {
            let name = format!("Group {n}");
            if !self.groups.iter().any(|g| g.name == name) {
                return name;
            }
            n += 1;
        }
    }

    /// Redraw the file-read members of a new group from what their element
    /// says (the group maps its child space onto the slide as the group
    /// around it did, up to rounding).
    fn settle(&mut self, id: u32, skip: &[usize]) {
        let Some(group) = self.group_at(id).cloned() else {
            return;
        };
        for (i, shape) in self.shapes.iter_mut().enumerate() {
            if shape.group != Some(id) || skip.contains(&i) {
                continue;
            }
            if let Some(source) = &shape.source
                && !source.copy
                && source.child_in == Some(id)
                && let Some(child) = source.child
            {
                group.forward(&child).put(shape);
            }
        }
    }

    /// Dissolve a group: its shapes and groups are in its parent. Returns
    /// what was in it, as objects of the parent.
    pub fn ungroup(&mut self, id: u32) -> Vec<Object> {
        let Some(at) = self.group_position(id) else {
            return Vec::new();
        };
        let parent = self.groups[at].parent;
        self.groups.remove(at);
        let mut out = Vec::new();
        for (i, shape) in self.shapes.iter_mut().enumerate() {
            if shape.group == Some(id) {
                shape.group = parent;
                out.push(Object::Shape(i));
            }
        }
        for group in &mut self.groups {
            if group.parent == Some(id) {
                group.parent = parent;
                out.push(Object::Group(group.id));
            }
        }
        out
    }

    // --- Moving ---

    /// Make `id` stand at `pose`, taking everything in it along. A group is
    /// moved, scaled, turned or flipped by changing its pose.
    pub fn transform_group(&mut self, id: u32, pose: Pose) {
        let Some(at) = self.group_position(id) else {
            return;
        };
        let old = self.groups[at].pose;
        let space = self.groups[at].child_space;
        self.remap(&[Object::Group(id)], &old, &pose, space, false, false);
        if let Some(at) = self.group_position(id) {
            self.groups[at].pose = pose;
        }
    }

    /// Several objects at once, as if they were in a group whose box is
    /// `from` and it becomes `to`: each object (and everything in it) goes
    /// where it would be. `swap_quarters`: a shape turned a quarter turn
    /// relative to `from` takes the scale of the other axis for its width.
    pub fn remap_objects(
        &mut self,
        objects: &[Object],
        from: &Pose,
        to: &Pose,
        swap_quarters: bool,
    ) {
        self.remap(objects, from, to, from.frame, swap_quarters, true);
    }

    fn remap(
        &mut self,
        objects: &[Object],
        from: &Pose,
        to: &Pose,
        space: Frame,
        swap: bool,
        roots: bool,
    ) {
        let before = Group {
            id: 0,
            parent: None,
            pose: *from,
            child_space: space,
            name: String::new(),
            source: None,
        };
        let after = Group {
            pose: *to,
            ..before.clone()
        };
        let (b, a) = (before.space(), after.space());
        let ((bx, by), (ax, ay)) = (b.scale(), a.scale());
        let (kx, ky) = (ax / bx.max(1e-9), ay / by.max(1e-9));
        let carry = |pose: &Pose| -> Pose {
            let mut inside = b.inverse(&Pf::of(pose));
            if swap && kx > 1e-9 && ky > 1e-9 {
                let quarter =
                    ((pose.rotation - from.rotation).rem_euclid(180.0) - 90.0).abs() < 1.0;
                if quarter {
                    inside.w *= ky / kx;
                    inside.h *= kx / ky;
                }
            }
            a.forward(&inside).pose()
        };
        let leaves = self.leaves(objects);
        let mut group_ids: Vec<u32> = Vec::new();
        for object in objects {
            if let Object::Group(g) = *object {
                if roots {
                    group_ids.push(g);
                }
                group_ids.extend(self.inner_groups(g));
            }
        }
        for i in leaves {
            let moved = carry(&Pose::of(&self.shapes[i]));
            moved.put(&mut self.shapes[i]);
        }
        for g in group_ids {
            if let Some(at) = self.group_position(g) {
                let moved = carry(&self.groups[at].pose);
                self.groups[at].pose = moved;
            }
        }
    }

    /// Move objects by EMU, with every shape and group in them.
    pub fn shift_objects(&mut self, objects: &[Object], dx: i64, dy: i64) {
        let leaves = self.leaves(objects);
        for i in leaves {
            self.shapes[i].frame.x += dx;
            self.shapes[i].frame.y += dy;
        }
        for object in objects {
            if let Object::Group(g) = *object {
                let mut ids = self.inner_groups(g);
                ids.push(g);
                for id in ids {
                    if let Some(at) = self.group_position(id) {
                        self.groups[at].pose.frame.x += dx;
                        self.groups[at].pose.frame.y += dy;
                    }
                }
            }
        }
    }

    // --- Order ---

    /// The objects directly in `scope`, in drawing order.
    pub fn objects_in(&self, scope: Option<u32>) -> Vec<Object> {
        let mut out: Vec<Object> = Vec::new();
        for (i, shape) in self.shapes.iter().enumerate() {
            if shape.inherited {
                continue;
            }
            if let Some(object) = self.object_in(scope, i)
                && !out.contains(&object)
            {
                out.push(object);
            }
        }
        out
    }

    /// Put objects (all directly in one group, or on the slide) nearer the
    /// front or the back among the objects around them, keeping their order
    /// among themselves. Returns the objects as they are afterwards (shapes
    /// have other numbers), or `None` when nothing moved.
    pub fn order_objects(&mut self, objects: &[Object], order: Order) -> Option<Vec<Object>> {
        let parent = self.parent_of(*objects.first()?)?;
        if objects.iter().any(|o| self.parent_of(*o) != Some(parent)) {
            return None;
        }
        let siblings = self.objects_in(parent);
        let mut wanted: Vec<Object> = Vec::with_capacity(siblings.len());
        let chosen = |o: &Object| objects.contains(o);
        match order {
            Order::Front => {
                wanted.extend(siblings.iter().filter(|o| !chosen(o)));
                wanted.extend(siblings.iter().filter(|o| chosen(o)));
            }
            Order::Back => {
                wanted.extend(siblings.iter().filter(|o| chosen(o)));
                wanted.extend(siblings.iter().filter(|o| !chosen(o)));
            }
            Order::Forward => {
                wanted = siblings.clone();
                for k in (0..wanted.len().saturating_sub(1)).rev() {
                    if chosen(&wanted[k]) && !chosen(&wanted[k + 1]) {
                        wanted.swap(k, k + 1);
                    }
                }
            }
            Order::Backward => {
                wanted = siblings.clone();
                for k in 1..wanted.len() {
                    if chosen(&wanted[k]) && !chosen(&wanted[k - 1]) {
                        wanted.swap(k, k - 1);
                    }
                }
            }
        }
        if wanted == siblings {
            return None;
        }
        // The shapes of the siblings take the places the siblings' shapes
        // had, in the wanted order.
        let mut positions: Vec<usize> = siblings.iter().flat_map(|o| self.leaves(&[*o])).collect();
        positions.sort_unstable();
        let new_order: Vec<usize> = wanted.iter().flat_map(|o| self.leaves(&[*o])).collect();
        if new_order.len() != positions.len() {
            return None;
        }
        let mut old: Vec<Option<Shape>> = std::mem::take(&mut self.shapes)
            .into_iter()
            .map(Some)
            .collect();
        let mut placed: Vec<Option<Shape>> = (0..old.len()).map(|_| None).collect();
        let mut moved_to: Vec<(usize, usize)> = Vec::new();
        for (&pos, &from) in positions.iter().zip(&new_order) {
            placed[pos] = old[from].take();
            moved_to.push((from, pos));
        }
        for (i, slot) in old.iter_mut().enumerate() {
            if placed[i].is_none() {
                placed[i] = slot.take();
            }
        }
        self.shapes = placed.into_iter().flatten().collect();
        let renumber = |o: &Object| match *o {
            Object::Shape(i) => Object::Shape(
                moved_to
                    .iter()
                    .find(|(from, _)| *from == i)
                    .map_or(i, |(_, to)| *to),
            ),
            group => group,
        };
        Some(objects.iter().map(renumber).collect())
    }

    // --- Copies ---

    /// Copies of objects, put just in front of them all on the slide, moved
    /// by `dx`, `dy`. A group becomes a new group of copies of its shapes
    /// (the copies are written as new elements). Returns the objects
    /// of the copies, in order.
    pub fn duplicate_objects(&mut self, objects: &[Object], dx: i64, dy: i64) -> Vec<Object> {
        let leaves = self.leaves(objects);
        let mut group_ids: Vec<u32> = Vec::new();
        for object in objects {
            if let Object::Group(g) = *object {
                group_ids.push(g);
                group_ids.extend(self.inner_groups(g));
            }
        }
        let mut renamed: Vec<(u32, u32)> = Vec::new();
        for (next, &g) in (self.new_group_id()..).zip(group_ids.iter()) {
            renamed.push((g, next));
        }
        let rename = |g: u32| {
            renamed
                .iter()
                .find(|(old, _)| *old == g)
                .map(|(_, new)| *new)
        };
        let mut copies: Vec<Group> = Vec::new();
        for &g in &group_ids {
            let Some(old) = self.group_at(g) else {
                continue;
            };
            let mut pose = old.pose;
            pose.frame.x += dx;
            pose.frame.y += dy;
            copies.push(Group {
                id: rename(g).unwrap_or(0),
                // A copy of a group inside a group that is not copied is a
                // group of the slide.
                parent: old.parent.and_then(rename),
                pose,
                child_space: pose.frame,
                name: old.name.clone(),
                source: None,
            });
        }
        let mut made = Vec::new();
        for &i in &leaves {
            let mut copy = self.shapes[i].clone();
            copy.frame.x += dx;
            copy.frame.y += dy;
            if let Some(source) = &mut copy.source {
                source.copy = true;
            }
            copy.group = copy.group.and_then(rename);
            made.push(copy);
        }
        let first = self.shapes.len();
        self.shapes.extend(made);
        self.renumber_copies(first);
        self.groups.extend(copies);
        let mut out = Vec::new();
        for object in objects {
            match *object {
                Object::Shape(i) => {
                    if let Some(pos) = leaves.iter().position(|&l| l == i) {
                        out.push(Object::Shape(first + pos));
                    }
                }
                Object::Group(g) => {
                    if let Some(new) = rename(g) {
                        out.push(Object::Group(new));
                    }
                }
            }
        }
        out
    }

    /// Take objects off the slide (their shapes, and the groups that are
    /// left empty).
    pub fn delete_objects(&mut self, objects: &[Object]) -> bool {
        let leaves = self.leaves(objects);
        let mut changed = false;
        for &i in leaves.iter().rev() {
            if i < self.shapes.len() && !self.shapes[i].inherited {
                self.shapes.remove(i);
                changed = true;
            }
        }
        if changed {
            self.tidy_groups();
        }
        changed
    }
}

/// Whether a shape that is about to be grouped (in `parent`, whose group is
/// `parent_group`) is drawn differently from what its element, as read,
/// makes of it: the user resized, moved or turned it.
fn member_changed(shape: &Shape, parent: Option<u32>, parent_group: Option<&Group>) -> bool {
    let Some(source) = shape.source.as_ref().filter(|s| !s.copy) else {
        return false;
    };
    let child = match source.child {
        Some(child) if source.child_in == parent => child,
        Some(_) => return false,
        None if parent.is_none() && source.group.is_none() => Pose {
            frame: source.frame,
            rotation: source.look.rotation,
            flip_h: source.look.flip_h,
            flip_v: source.look.flip_v,
        },
        None => return false,
    };
    let expected = match parent_group {
        Some(p) => p.forward(&child),
        None => child,
    };
    !Pose::of(shape).same(&expected)
}

/// The member of a new group keeps its numbers: they were in the child space
/// of its parent (`parent`) and are now in the one of the new group, which
/// is the same.
fn carry_into(shape: &mut Shape, parent: Option<u32>, id: u32) {
    let Some(source) = shape.source.as_mut() else {
        return;
    };
    if source.copy {
        return;
    }
    if source.child.is_none() {
        // A shape on the slide: its transform is its own as read.
        if parent.is_none() && source.group.is_none() {
            source.child = Some(Pose {
                frame: source.frame,
                rotation: source.look.rotation,
                flip_h: source.look.flip_h,
                flip_v: source.look.flip_v,
            });
            source.child_in = Some(id);
        }
    } else if source.child_in == parent {
        source.child_in = Some(id);
    }
}

mod frame;

#[cfg(test)]
mod tests;
