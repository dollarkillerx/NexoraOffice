//! Groups in the saver: finding them in a slide part, writing a slide whose
//! groups, or the shapes in them, changed.
//!
//! A slide's shapes and groups are written as a tree again from the model
//! (`Slide::groups`, `Shape::group`, drawing order), every element from the
//! file wherever the model puts it:
//!
//! - a shape or group read from the file keeps its element's bytes; a
//!   shape that changed is patched as before (`patch_shape`), a group that
//!   did not change and has nothing changed in it is copied whole;
//! - a moved, scaled, turned or flipped group has its `a:xfrm` written
//!   again (`off`, `ext`, `rot`, `flipH`, `flipV`; `chOff` and `chExt` stay),
//!   in its parent's child space; the shapes inside keep their own
//!   transforms, which the group maps. A shape or group counts as unchanged
//!   when the group around it would draw what the file's numbers say
//!   ([`aster_slides::ShapeSource::child`], [`aster_slides::GroupSource::pose`]);
//!   one that is somewhere else than the file puts it, or that was changed,
//!   gets the transform that draws it where it is under the group it is in;
//! - a group made here is a new `p:grpSp` with an id and a name, a child
//!   space that is its own box (or what the model says), around its members'
//!   elements, which move into it as they were;
//! - a group dissolved is not written: its members' elements are in the
//!   group around it (or on the slide) with their transforms converted. What
//!   else was in the removed `p:grpSp` (extensions) goes.
//!
//! Elements the reader did not take as shapes (and groups it did not read)
//! stay where they were.

use std::collections::{HashMap, HashSet};

use aster_slides::{Group, Object, Pose, Shape, ShapeSource, Slide};

use super::{Context, Item};
use crate::error::Result;
use crate::xml_edit::{
    Span, children, edit_children, escape_attribute, inner, qualified_name, remove_attribute,
    set_attribute,
};

/// A child of a `p:spTree` or `p:grpSp`.
#[derive(Clone, Debug)]
pub(super) struct Kid {
    pub span: Span,
    /// The shapes in it (by the reader's index): one for a shape, several
    /// for an `AlternateContent` with groups in it.
    pub shapes: Vec<usize>,
    /// For a `p:grpSp` read as a group: its number.
    pub group: Option<usize>,
}

/// The children of a `p:spTree` or `p:grpSp`.
#[derive(Clone, Debug, Default)]
pub(super) struct Container {
    pub start: usize,
    pub end: usize,
    pub kids: Vec<Kid>,
    /// The first child that is not the container's own properties.
    pub lead: usize,
}

/// A slide part's tree.
#[derive(Default)]
pub(super) struct Found {
    pub root: Container,
    /// By group number.
    pub groups: Vec<Container>,
    /// Where each shape's element is: `(start, end)`.
    pub shapes: Vec<(usize, usize)>,
    /// For each shape the container (`None`: the tree) and the child of it
    /// that has it.
    pub home: Vec<(Option<usize>, usize)>,
}

struct Counter {
    shapes: usize,
    groups: usize,
}

pub(super) fn find_tree(xml: &str, start: usize, end: usize) -> Found {
    let mut found = Found::default();
    let mut count = Counter {
        shapes: 0,
        groups: 0,
    };
    found.root = walk(xml, start, end, None, &mut count, &mut found);
    found
}

fn absolute(span: Span, base: usize) -> Span {
    Span {
        name: span.name,
        start: span.start + base,
        end: span.end + base,
    }
}

fn walk(
    xml: &str,
    start: usize,
    end: usize,
    owner: Option<usize>,
    count: &mut Counter,
    found: &mut Found,
) -> Container {
    let mut container = Container {
        start,
        end,
        ..Container::default()
    };
    let spans = children(&xml[start..end]);
    for span in spans {
        let span = absolute(span, start);
        let at = container.kids.len();
        let mut kid = Kid {
            span: span.clone(),
            shapes: Vec::new(),
            group: None,
        };
        match span.name.as_str() {
            "sp" | "cxnSp" | "pic" | "graphicFrame" => {
                kid.shapes.push(count.shapes);
                found.shapes.push((span.start, span.end));
                found.home.push((owner, at));
                count.shapes += 1;
            }
            "grpSp" => {
                let g = count.groups;
                count.groups += 1;
                found.groups.push(Container::default());
                let built = walk(xml, span.start, span.end, Some(g), count, found);
                found.groups[g] = built;
                kid.group = Some(g);
            }
            "AlternateContent" => {
                let mut shapes = Vec::new();
                alternate(xml, &span, count, found, &mut shapes);
                for &i in &shapes {
                    found.home[i] = (owner, at);
                }
                kid.shapes = shapes;
            }
            _ => {}
        }
        container.kids.push(kid);
    }
    container.lead = container
        .kids
        .iter()
        .position(|k| k.span.name != "nvGrpSpPr" && k.span.name != "grpSpPr")
        .unwrap_or(container.kids.len());
    container
}

/// The shapes in the first choice of an `AlternateContent`, as the reader
/// counts them (groups in it are not groups).
fn alternate(xml: &str, span: &Span, count: &mut Counter, found: &mut Found, out: &mut Vec<usize>) {
    let Some(choice) = children(&xml[span.start..span.end])
        .into_iter()
        .find(|c| c.name == "Choice")
    else {
        return;
    };
    let base = span.start + choice.start;
    for child in children(&xml[base..span.start + choice.end]) {
        let child = absolute(child, base);
        shapes_in(xml, &child, count, found, out);
    }
}

fn shapes_in(xml: &str, span: &Span, count: &mut Counter, found: &mut Found, out: &mut Vec<usize>) {
    match span.name.as_str() {
        "sp" | "cxnSp" | "pic" | "graphicFrame" => {
            out.push(count.shapes);
            found.shapes.push((span.start, span.end));
            found.home.push((None, 0));
            count.shapes += 1;
        }
        "grpSp" => {
            for child in children(&xml[span.start..span.end]) {
                shapes_in(xml, &absolute(child, span.start), count, found, out);
            }
        }
        "AlternateContent" => alternate(xml, span, count, found, out),
        _ => {}
    }
}

// --- What the file's numbers become ---

/// The transform of a shape as the file should say it, for a shape of the
/// model; `None` when the model needs no change to the shape's element
/// transform beyond what the ordinary comparison finds. The shape (a copy
/// with the file's numbers when they must change) and the source it is
/// compared with.
pub(super) fn adjusted(
    slide: &Slide,
    shape: &Shape,
    source: &ShapeSource,
) -> Option<(Option<Shape>, ShapeSource)> {
    if shape.group.is_none() && source.child.is_none() {
        return None;
    }
    let model = Pose::of(shape);
    let container = shape.group.and_then(|g| slide.group_at(g));
    let child = source.child.unwrap_or(Pose {
        frame: source.frame,
        rotation: source.look.rotation,
        flip_h: source.look.flip_h,
        flip_v: source.look.flip_v,
    });
    let same_space =
        source.child_in == shape.group && (shape.group.is_none() || container.is_some());
    let expected = same_space.then(|| match container {
        Some(c) => c.forward(&child),
        None => child,
    });
    let mut then = source.clone();
    then.group = None;
    if expected.is_some_and(|e| model.same(&e)) {
        // What the file says still draws what is there.
        model.put_source(&mut then);
        return Some((None, then));
    }
    child.put_source(&mut then);
    let file = match container {
        Some(c) => c.inverse(&model),
        None => model,
    };
    let mut moved = shape.clone();
    file.put(&mut moved);
    Some((Some(moved), then))
}

trait PutSource {
    fn put_source(&self, source: &mut ShapeSource);
}

impl PutSource for Pose {
    fn put_source(&self, source: &mut ShapeSource) {
        source.frame = self.frame;
        source.look.rotation = self.rotation;
        source.look.flip_h = self.flip_h;
        source.look.flip_v = self.flip_v;
    }
}

/// The transform the group's element should say, and whether it differs from
/// the one it has.
pub(super) fn group_pose(slide: &Slide, group: &Group) -> (Pose, bool) {
    let parent = group.parent.and_then(|p| slide.group_at(p));
    let file = match parent {
        Some(p) => p.inverse(&group.pose),
        None => group.pose,
    };
    let Some(source) = &group.source else {
        return (file, true);
    };
    let same_space =
        source.in_group == group.parent && (group.parent.is_none() || parent.is_some());
    if same_space {
        let expected = match parent {
            Some(p) => p.forward(&source.pose),
            None => source.pose,
        };
        if expected.same(&group.pose) {
            return (source.pose, false);
        }
    }
    (file, !file.same(&source.pose) || !source.has_xfrm)
}

/// Whether a group read from the file has another child space than the
/// element says (its frame followed its members): its `chOff` and `chExt`
/// are written again with its `off` and `ext`.
fn child_changed(group: &Group) -> bool {
    group
        .source
        .as_ref()
        .is_some_and(|s| s.child_space != group.child_space)
}

fn turn_units(degrees: f64) -> i64 {
    if !degrees.is_finite() {
        return 0;
    }
    ((degrees.rem_euclid(360.0) * 60_000.0).round() as i64) % 21_600_000
}

fn turn_attributes(pose: &Pose) -> String {
    let mut out = String::new();
    let units = turn_units(pose.rotation);
    if units != 0 {
        out.push_str(&format!(" rot=\"{units}\""));
    }
    if pose.flip_h {
        out.push_str(" flipH=\"1\"");
    }
    if pose.flip_v {
        out.push_str(" flipV=\"1\"");
    }
    out
}

/// A group's `a:xfrm`.
fn xfrm_xml(pose: &Pose, child: &aster_slides::Frame, a: &str) -> String {
    format!(
        "<{a}xfrm{}><{a}off x=\"{}\" y=\"{}\"/><{a}ext cx=\"{}\" cy=\"{}\"/><{a}chOff x=\"{}\" y=\"{}\"/><{a}chExt cx=\"{}\" cy=\"{}\"/></{a}xfrm>",
        turn_attributes(pose),
        pose.frame.x,
        pose.frame.y,
        pose.frame.width,
        pose.frame.height,
        child.x,
        child.y,
        child.width,
        child.height
    )
}

/// The head of a group's element (up to its first child that is a shape)
/// with `pose` as its transform.
fn patch_head(
    head: &str,
    pose: &Pose,
    child: &aster_slides::Frame,
    write_child: bool,
    a: &str,
) -> String {
    let Some(props) = children(head).into_iter().find(|s| s.name == "grpSpPr") else {
        return head.to_owned();
    };
    let text = &head[props.start..props.end];
    let new = match children(text).into_iter().find(|s| s.name == "xfrm") {
        Some(xfrm) => {
            let element = &text[xfrm.start..xfrm.end];
            let mut changed = element.to_owned();
            let kids = children(&changed);
            // Rewrite `off` and `ext` from the back so the ranges hold.
            let mut spans: Vec<&Span> = kids
                .iter()
                .filter(|s| {
                    s.name == "off"
                        || s.name == "ext"
                        || (write_child && (s.name == "chOff" || s.name == "chExt"))
                })
                .collect();
            spans.sort_by_key(|s| std::cmp::Reverse(s.start));
            for span in spans {
                let tag = &changed[span.start..span.end];
                let new = match span.name.as_str() {
                    "off" => set_attribute(
                        &set_attribute(tag, "x", &pose.frame.x.to_string()),
                        "y",
                        &pose.frame.y.to_string(),
                    ),
                    "ext" => set_attribute(
                        &set_attribute(tag, "cx", &pose.frame.width.to_string()),
                        "cy",
                        &pose.frame.height.to_string(),
                    ),
                    "chOff" => set_attribute(
                        &set_attribute(tag, "x", &child.x.to_string()),
                        "y",
                        &child.y.to_string(),
                    ),
                    _ => set_attribute(
                        &set_attribute(tag, "cx", &child.width.to_string()),
                        "cy",
                        &child.height.to_string(),
                    ),
                };
                changed.replace_range(span.start..span.end, &new);
            }
            if write_child {
                // A transform that lacks its child space gets one.
                let has = |xml: &str, n: &str| children(xml).iter().any(|s| s.name == n);
                if !has(&changed, "chOff") {
                    changed = edit_children(
                        &changed,
                        &[],
                        &format!("<{a}chOff x=\"{}\" y=\"{}\"/>", child.x, child.y),
                        &["chExt", "extLst"],
                    );
                }
                if !has(&changed, "chExt") {
                    changed = edit_children(
                        &changed,
                        &[],
                        &format!("<{a}chExt cx=\"{}\" cy=\"{}\"/>", child.width, child.height),
                        &["extLst"],
                    );
                }
            }
            let units = turn_units(pose.rotation);
            changed = if units == 0 {
                remove_attribute(&changed, "rot")
            } else {
                set_attribute(&changed, "rot", &units.to_string())
            };
            for (name, on) in [("flipH", pose.flip_h), ("flipV", pose.flip_v)] {
                changed = if on {
                    set_attribute(&changed, name, "1")
                } else {
                    remove_attribute(&changed, name)
                };
            }
            format!("{}{changed}{}", &text[..xfrm.start], &text[xfrm.end..])
        }
        None => edit_children(
            text,
            &[],
            &xfrm_xml(pose, child, a),
            &[
                "noFill",
                "solidFill",
                "gradFill",
                "blipFill",
                "pattFill",
                "grpFill",
                "effectLst",
                "effectDag",
                "scene3d",
                "extLst",
            ],
        ),
    };
    format!("{}{new}{}", &head[..props.start], &head[props.end..])
}

// --- Writing ---

/// What goes in a tree.
pub(super) enum Node {
    /// An item by its place in the list of items.
    Item(usize),
    Group(u32),
}

/// Everything the writing of one slide's tree needs.
pub(super) struct Writer<'a> {
    pub xml: &'a str,
    pub found: &'a Found,
    pub slide: &'a Slide,
    pub items: &'a [Item<'a>],
    /// The slide's own shapes' places in `slide.shapes`, in order.
    pub places: &'a [usize],
    /// Elements of changed shapes, by file index.
    pub patched: &'a HashMap<usize, String>,
    /// File shapes the model had when read, and groups.
    pub represented: &'a HashSet<usize>,
    pub represented_groups: &'a HashSet<usize>,
    /// File shapes that were in the model and are not any more.
    pub deleted: &'a std::collections::BTreeSet<usize>,
    pub a: &'a str,
    pub next_id: u32,
    pub emitted: HashSet<usize>,
    /// The element id of each shape of the model (by its `uid`), for the
    /// connections: those read from the file as they are, the others as
    /// they are written.
    pub ids: HashMap<u32, u32>,
}

impl Writer<'_> {
    /// The model's children of a container, in drawing order.
    fn nodes(&self, container: Option<u32>) -> Vec<Node> {
        let mut out: Vec<Node> = Vec::new();
        let mut seen: Vec<u32> = Vec::new();
        for (n, &place) in self.places.iter().enumerate() {
            match self.slide.object_in(container, place) {
                Some(Object::Shape(_)) => out.push(Node::Item(n)),
                Some(Object::Group(g)) if !seen.contains(&g) => {
                    seen.push(g);
                    out.push(Node::Group(g));
                }
                Some(Object::Group(_)) | None => {}
            }
        }
        out
    }

    fn kid_represented(&self, kid: &Kid) -> bool {
        kid.shapes.iter().any(|i| self.represented.contains(i))
            || kid
                .group
                .is_some_and(|g| self.represented_groups.contains(&g))
    }

    /// A shape's element, or a unit with it: with the changes of the shapes
    /// in it. Returns the text and whether it differs from the file's.
    fn unit_text(&self, kid: &Kid) -> (String, bool) {
        let span = &kid.span;
        let single = matches!(span.name.as_str(), "sp" | "cxnSp" | "pic" | "graphicFrame");
        if single {
            return match kid.shapes.first().and_then(|i| self.patched.get(i)) {
                Some(new) => (new.clone(), true),
                None => (self.xml[span.start..span.end].to_owned(), false),
            };
        }
        let mut text = self.xml[span.start..span.end].to_owned();
        let mut edits: Vec<(usize, usize, String)> = Vec::new();
        for &i in &kid.shapes {
            let (start, end) = self.found.shapes[i];
            let (start, end) = (start - span.start, end - span.start);
            if self.deleted.contains(&i) {
                edits.push((start, end, String::new()));
            } else if let Some(new) = self.patched.get(&i) {
                edits.push((start, end, new.clone()));
            }
        }
        let dirty = !edits.is_empty();
        edits.sort_by_key(|e| std::cmp::Reverse(e.0));
        for (start, end, new) in edits {
            text.replace_range(start..end, &new);
        }
        (text, dirty)
    }

    /// Write what is in a container: `file` is its element's children as the
    /// file has them (`None` for a group made here). Returns the text of the
    /// children and whether they are exactly the file's.
    pub fn children(
        &mut self,
        container: Option<u32>,
        file: Option<&Container>,
        context: &mut Context<'_>,
    ) -> Result<(String, bool)> {
        let nodes = self.nodes(container);
        let (items, found, slide) = (self.items, self.found, self.slide);
        let mut out = String::new();
        let mut clean = true;
        let mut cursor = match container {
            Some(_) => file.map_or(0, |f| f.lead),
            None => 0,
        };
        let mut last = 0usize;
        // Elements that stay: before the first shape, the container's own
        // properties (the root's; a group's are in its head).
        if let Some(f) = file
            && container.is_none()
        {
            self.flush(f, f.lead, &mut cursor, &mut out);
        }
        for node in nodes {
            match node {
                Node::Item(n) => match &items[n] {
                    Item::File(index, _) => {
                        let (owner, k) = found.home[*index];
                        let at_home = file.is_some_and(|f| self.same_container(f, owner));
                        let unit = self.kid_at(owner, k).clone();
                        if self.emitted.contains(&unit.span.start) {
                            continue;
                        }
                        if at_home {
                            if let Some(f) = file {
                                self.flush(f, k, &mut cursor, &mut out);
                            }
                            if k < last {
                                clean = false;
                            }
                            last = k;
                        } else {
                            clean = false;
                        }
                        let (text, dirty) = self.unit_text(&unit);
                        clean &= !dirty;
                        out.push_str(&text);
                        self.emitted.insert(unit.span.start);
                    }
                    Item::Copy(index, shape) => {
                        clean = false;
                        let (start, end) = found.shapes[*index];
                        let element = &self.xml[start..end];
                        let source = shape.source.as_ref().expect("from the file");
                        let id = self.next_id;
                        self.next_id += 1;
                        if shape.anim_id != 0 {
                            context.assigned.insert(shape.anim_id, id);
                        }
                        // A copy with the id of a shape of the file was not
                        // numbered again: it is not glued to what the original
                        // is, and the original keeps its place in the map.
                        let same_id = shape.uid != 0 && self.ids.contains_key(&shape.uid);
                        let mut own = Shape::clone(shape);
                        if same_id {
                            own.connections = [None, None];
                        } else {
                            self.ids.insert(shape.uid, id);
                        }
                        let shape = &own;
                        out.push_str(&super::patch_for(
                            element,
                            shape,
                            source,
                            Some(id),
                            slide,
                            self.a,
                            context,
                        )?);
                    }
                    Item::New(shape) => {
                        clean = false;
                        let id = self.next_id;
                        self.next_id += 1;
                        if shape.anim_id != 0 {
                            context.assigned.insert(shape.anim_id, id);
                        }
                        self.ids.insert(shape.uid, id);
                        // A new shape in a group says where it is in the
                        // group's child space.
                        let in_group = shape.group.and_then(|g| slide.group_at(g)).map(|g| {
                            let mut moved = (*shape).clone();
                            g.inverse(&Pose::of(shape)).put(&mut moved);
                            moved
                        });
                        let shape = in_group.as_ref().unwrap_or(shape);
                        let element = super::new_shape(shape, id, self.a, context)?;
                        out.push_str(&match &shape.link {
                            Some(link) => super::links::with_shape_link(
                                &element,
                                Some(link),
                                context.links,
                                self.a,
                            ),
                            None => element,
                        });
                    }
                },
                Node::Group(g) => {
                    let Some(group) = slide.group_at(g) else {
                        continue;
                    };
                    let source_index = group
                        .source
                        .as_ref()
                        .map(|s| s.index as usize)
                        .filter(|&i| i < found.groups.len());
                    match source_index {
                        Some(gi) => {
                            let (owner, k) = self.group_home(gi);
                            let span_start = found.groups[gi].start;
                            if self.emitted.contains(&span_start) {
                                continue;
                            }
                            let at_home = file.is_some_and(|f| self.same_container(f, owner));
                            if at_home {
                                if let Some(f) = file {
                                    self.flush(f, k, &mut cursor, &mut out);
                                }
                                if k < last {
                                    clean = false;
                                }
                                last = k;
                            } else {
                                clean = false;
                            }
                            let (text, same) = self.file_group(group, gi, context)?;
                            clean &= same;
                            out.push_str(&text);
                            self.emitted.insert(span_start);
                        }
                        None => {
                            clean = false;
                            out.push_str(&self.new_group(group, context)?);
                        }
                    }
                }
            }
        }
        if let Some(f) = file {
            self.flush(f, f.kids.len(), &mut cursor, &mut out);
            // Something of the file's is not here any more.
            for kid in &f.kids {
                if self.kid_represented(kid) && !self.emitted.contains(&kid.span.start) {
                    clean = false;
                }
            }
        }
        Ok((out, clean))
    }

    fn same_container(&self, file: &Container, owner: Option<usize>) -> bool {
        match owner {
            None => file.start == self.found.root.start,
            Some(g) => self.found.groups[g].start == file.start,
        }
    }

    fn kid_at(&self, owner: Option<usize>, k: usize) -> &Kid {
        match owner {
            None => &self.found.root.kids[k],
            Some(g) => &self.found.groups[g].kids[k],
        }
    }

    /// Where a group's element is: its container and place in it.
    fn group_home(&self, gi: usize) -> (Option<usize>, usize) {
        let start = self.found.groups[gi].start;
        let find = |c: &Container| c.kids.iter().position(|k| k.span.start == start);
        if let Some(k) = find(&self.found.root) {
            return (None, k);
        }
        for (g, c) in self.found.groups.iter().enumerate() {
            if let Some(k) = find(c) {
                return (Some(g), k);
            }
        }
        (None, 0)
    }

    /// Copy the children of the file's container that are not in the model
    /// (unknown elements) up to `upto`, in place.
    fn flush(&mut self, file: &Container, upto: usize, cursor: &mut usize, out: &mut String) {
        while *cursor < upto.min(file.kids.len()) {
            let kid = &file.kids[*cursor];
            if !self.emitted.contains(&kid.span.start) && !self.kid_represented(kid) {
                out.push_str(&self.xml[kid.span.start..kid.span.end]);
                self.emitted.insert(kid.span.start);
            }
            *cursor += 1;
        }
    }

    /// A group read from the file, with its children as the model has them.
    fn file_group(
        &mut self,
        group: &Group,
        gi: usize,
        context: &mut Context<'_>,
    ) -> Result<(String, bool)> {
        let file = self.found.groups[gi].clone();
        let element = &self.xml[file.start..file.end];
        let (open, close) = inner(element);
        let empty = open == close && element[..open].ends_with("/>");
        let (head, tail) = if empty {
            (
                format!("{}>", &element[..open - 2]),
                format!("</{}>", qualified_name(element)),
            )
        } else {
            let head_end = file
                .kids
                .get(file.lead)
                .map_or(close, |k| k.span.start - file.start);
            (element[..head_end].to_owned(), element[close..].to_owned())
        };
        let (pose, changed) = group_pose(self.slide, group);
        let child_new = child_changed(group);
        let head = if changed || child_new {
            patch_head(&head, &pose, &group.child_space, child_new, self.a)
        } else {
            head
        };
        let (body, clean) = self.children(Some(group.id), Some(&file), context)?;
        let same = clean && !changed && !child_new;
        if same {
            return Ok((element.to_owned(), true));
        }
        Ok((format!("{head}{body}{tail}"), false))
    }

    /// A group made here.
    fn new_group(&mut self, group: &Group, context: &mut Context<'_>) -> Result<String> {
        let id = self.next_id;
        self.next_id += 1;
        let (pose, _) = group_pose(self.slide, group);
        let a = self.a.to_owned();
        let (body, _) = self.children(Some(group.id), None, context)?;
        let name = escape_attribute(&group.name);
        Ok(format!(
            "<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"{id}\" name=\"{name}\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr>{}</p:grpSpPr>{body}</p:grpSp>",
            xfrm_xml(&pose, &group.child_space, &a)
        ))
    }
}

/// Whether a slide's groups are as the file has them: the same groups in
/// the same groups, each where the file draws it.
pub(super) fn groups_unchanged(slide: &Slide, represented: &HashSet<usize>) -> bool {
    if slide.groups.len() != represented.len() {
        return false;
    }
    slide.groups.iter().all(|g| {
        let Some(source) = &g.source else {
            return false;
        };
        represented.contains(&(source.index as usize))
            && source.in_group == g.parent
            && !group_pose(slide, g).1
            && !child_changed(g)
    })
}
