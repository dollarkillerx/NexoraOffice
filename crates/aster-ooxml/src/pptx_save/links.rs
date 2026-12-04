//! What the saver writes for links (`a:hlinkClick`).
//!
//! A link on text sits in the run's properties (`a:rPr`), a link on a shape
//! in its `p:cNvPr`. Only what changed is written: a run whose link is as it
//! was read keeps its properties element as it is; a changed link replaces
//! (or takes out) the `a:hlinkClick` child in the place the schema gives it,
//! after `a:sym` and before `a:hlinkMouseOver`, `a:rtl` and `a:extLst`.
//!
//! An address is a relationship of the slide's part, of the type hyperlink
//! with `TargetMode="External"`, one per distinct address (an existing one
//! is reused); a link to a slide is a relationship of the type slide to that
//! slide's part plus `action="ppaction://hlinksldjump"`; the jumps to the
//! next, previous, first and last slide and the end of the show are an
//! action and an empty `r:id`. A relationship that the written part no
//! longer refers to is taken out, and the slide's `.rels` part is written
//! only when a relationship came or went.
//!
//! The ids the writers need are worked out before the slide is written
//! ([`prepare`]): the writers of paragraphs and runs only look them up.

use std::collections::{HashMap, HashSet};

use aster_slides::{Link, LinkKind, Run, Shape, Slide, TextBody};

use super::{Kinds, REL, Rels, relative};
use crate::xml_edit::{
    append_to_root, attribute, edit_children, escape_attribute, find_all, free_rel_number,
};

/// The longest address written (see `aster_slides::link::MAX_ADDRESS`).
use aster_slides::link::MAX_ADDRESS;

/// The relationship ids of the links a slide's writers need, by what they
/// point at.
#[derive(Default)]
pub(super) struct LinkIds {
    ids: HashMap<String, String>,
    /// The prefix the part gives the relationships namespace, with its
    /// colon, and whether this part does not declare it (then each element
    /// declares it).
    prefix: String,
    declare: bool,
}

fn key(kind: &LinkKind) -> Option<String> {
    match kind {
        LinkKind::Address(url) => Some(format!("a:{url}")),
        LinkKind::Slide(id) => Some(format!("s:{id}")),
        _ => None,
    }
}

impl LinkIds {
    /// The `a:hlinkClick` element for `link`; empty for a link that cannot
    /// be written (another kind of link, a slide that is not there).
    pub fn click_xml(&self, link: &Link, a: &str) -> String {
        let (r, declare) = (&self.prefix, self.declare);
        let ns = if declare {
            format!(" xmlns:{}=\"{REL}\"", r.trim_end_matches(':'))
        } else {
            String::new()
        };
        let mut attrs = String::new();
        match &link.kind {
            LinkKind::Address(_) | LinkKind::Slide(_) => {
                let Some(id) = key(&link.kind).and_then(|k| self.ids.get(&k)) else {
                    return String::new();
                };
                attrs.push_str(&format!(" {r}id=\"{id}\""));
                if matches!(link.kind, LinkKind::Slide(_)) {
                    attrs.push_str(" action=\"ppaction://hlinksldjump\"");
                }
            }
            other => {
                let Some(action) = other.jump_action() else {
                    return String::new();
                };
                attrs.push_str(&format!(" {r}id=\"\" action=\"{action}\""));
            }
        }
        if let Some(tip) = &link.tooltip {
            attrs.push_str(&format!(" tooltip=\"{}\"", escape_attribute(tip)));
        }
        if link.own_color {
            format!(
                "<{a}hlinkClick{ns}{attrs}><{a}extLst><{a}ext uri=\"{{A12FA001-AC4F-418D-AE19-62706E023703}}\"><ahyp:hlinkClr xmlns:ahyp=\"http://schemas.microsoft.com/office/drawing/2018/hyperlinkcolor\" val=\"tx\"/></{a}ext></{a}extLst></{a}hlinkClick>"
            )
        } else {
            format!("<{a}hlinkClick{ns}{attrs}/>")
        }
    }
}

/// Every text body of a slide's own shapes, with its shape.
fn bodies(slide: &Slide) -> Vec<&TextBody> {
    let mut out = Vec::new();
    for shape in slide.shapes.iter().filter(|s| !s.inherited) {
        out.extend(shape.text.as_ref());
        for cell in shape
            .table
            .iter()
            .flat_map(|t| t.rows.iter())
            .flat_map(|r| r.cells.iter())
        {
            out.extend(cell.text.as_ref());
        }
    }
    out
}

/// Whether a run's link differs from the one it was read with.
fn run_changed(run: &Run) -> bool {
    run.link != run.source.as_ref().and_then(|s| s.original.link.clone())
}

/// Whether a shape's link differs from the one it was read with.
pub(super) fn shape_changed(shape: &Shape) -> bool {
    match &shape.source {
        Some(source) => shape.link != source.link,
        None => shape.link.is_some(),
    }
}

/// The links of a slide that need a relationship written: those on shapes
/// and runs whose link is not as read.
fn needed(slide: &Slide) -> Vec<LinkKind> {
    let mut out: Vec<LinkKind> = Vec::new();
    let mut add = |link: &Link| {
        if key(&link.kind).is_some() && !out.contains(&link.kind) {
            out.push(link.kind.clone());
        }
    };
    for shape in slide.shapes.iter().filter(|s| !s.inherited) {
        if shape_changed(shape)
            && let Some(link) = &shape.link
        {
            add(link);
        }
    }
    for body in bodies(slide) {
        for run in body.paragraphs.iter().flat_map(|p| &p.runs) {
            if run_changed(run)
                && let Some(link) = &run.link
            {
                add(link);
            }
        }
    }
    out
}

/// The prefix a part gives the relationships namespace, with its colon.
fn rel_prefix(xml: &str) -> Option<String> {
    let at = xml.find(&format!("=\"{REL}\""))?;
    let declared = &xml[..at];
    let start = declared.rfind("xmlns:")?;
    let name = &declared[start + 6..];
    (!name.is_empty() && !name.contains(char::is_whitespace)).then(|| format!("{name}:"))
}

/// Add an external relationship; returns its id.
fn add_external(rels: &mut Rels, kind: &str, target: &str) -> String {
    let id = format!("rId{}", free_rel_number(&rels.text));
    let item = format!(
        "<Relationship Id=\"{id}\" Type=\"{}\" Target=\"{}\" TargetMode=\"External\"/>",
        escape_attribute(kind),
        escape_attribute(target)
    );
    rels.text = String::from_utf8_lossy(&append_to_root(rels.text.as_bytes(), &item)).into_owned();
    rels.changed = true;
    id
}

/// The id of a relationship of `rels` of this type (its last segment) and
/// target text.
fn find_rel(rels: &Rels, kind: &str, target: &str) -> Option<String> {
    let suffix = format!("/{kind}");
    find_all(&rels.text, "Relationship")
        .iter()
        .find_map(|span| {
            let xml = &rels.text[span.start..span.end];
            let found = attribute(xml, "Type")?;
            let internal = !xml.contains("TargetMode=\"External\"");
            (found.ends_with(&suffix)
                && attribute(xml, "Target").as_deref() == Some(target)
                && (internal == (kind == "slide")))
                .then(|| attribute(xml, "Id"))
                .flatten()
        })
}

/// The relationship ids the writers of a slide's links need. `xml` is the
/// slide part the writing starts from (for the prefix of the relationships
/// namespace), `targets` gives each slide's id its part. New relationships
/// are added to `rels`.
pub(super) fn prepare(
    slide: &Slide,
    xml: &str,
    part: &str,
    rels: &mut Rels,
    kinds: &Kinds,
    targets: &HashMap<u64, String>,
) -> LinkIds {
    let prefix = rel_prefix(xml);
    let mut ids = LinkIds {
        ids: HashMap::new(),
        declare: prefix.is_none(),
        prefix: prefix.unwrap_or_else(|| "r:".to_owned()),
    };
    for kind in needed(slide) {
        let Some(k) = key(&kind) else { continue };
        let id = match &kind {
            LinkKind::Address(url) => {
                if url.len() > MAX_ADDRESS || url.chars().any(char::is_control) {
                    continue;
                }
                match find_rel(rels, "hyperlink", &escape_attribute(url)) {
                    Some(id) => id,
                    None => add_external(rels, &kinds.of("hyperlink"), url),
                }
            }
            LinkKind::Slide(slide_id) => {
                let Some(target) = targets.get(slide_id) else {
                    continue;
                };
                let relative = relative(part, target);
                match find_rel(rels, "slide", &escape_attribute(&relative)) {
                    Some(id) => id,
                    None => rels.add(&kinds.of("slide"), &relative),
                }
            }
            _ => continue,
        };
        ids.ids.insert(k, id);
    }
    ids
}

/// `props` (an `a:rPr`) with `run`'s link written where it differs from
/// `original`'s (what was read).
pub(super) fn with_run_link(
    props: &str,
    run: &Run,
    original: Option<&Run>,
    ids: &LinkIds,
    a: &str,
) -> String {
    let then = original.and_then(|o| o.link.as_ref());
    if then == run.link.as_ref() {
        return props.to_owned();
    }
    let new = run
        .link
        .as_ref()
        .map(|link| ids.click_xml(link, a))
        .unwrap_or_default();
    edit_children(
        props,
        &["hlinkClick"],
        &new,
        &["hlinkMouseOver", "rtl", "extLst"],
    )
}

/// A shape element with its link written in its `p:cNvPr`.
pub(super) fn with_shape_link(
    element: &str,
    link: Option<&Link>,
    ids: &LinkIds,
    a: &str,
) -> String {
    let Some(span) = find_all(element, "cNvPr").into_iter().next() else {
        return element.to_owned();
    };
    let new = link.map(|l| ids.click_xml(l, a)).unwrap_or_default();
    let tag = edit_children(
        &element[span.start..span.end],
        &["hlinkClick"],
        &new,
        &["hlinkHover", "extLst"],
    );
    format!("{}{tag}{}", &element[..span.start], &element[span.end..])
}

/// The ids `r:id` (or any other attribute) of the relationships that
/// `xml` names.
fn referenced(xml: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let bytes = xml.as_bytes();
    let mut at = 0;
    while let Some(found) = xml[at..].find("=\"rId") {
        let start = at + found + 2;
        let Some(end) = xml[start..].find('"') else {
            break;
        };
        out.insert(xml[start..start + end].to_owned());
        at = start + end;
        if at >= bytes.len() {
            break;
        }
    }
    out
}

/// Take out of `rels` the hyperlink and slide relationships that `old` (the
/// part as it was) named and `new` (the part as written) no longer does.
pub(super) fn drop_unused(rels: &mut Rels, old: &str, new: &str) {
    let (was, is) = (referenced(old), referenced(new));
    let gone: Vec<String> = find_all(&rels.text, "Relationship")
        .iter()
        .filter_map(|span| {
            let xml = &rels.text[span.start..span.end];
            let kind = attribute(xml, "Type")?;
            let id = attribute(xml, "Id")?;
            ((kind.ends_with("/hyperlink") || kind.ends_with("/slide"))
                && was.contains(&id)
                && !is.contains(&id))
            .then_some(id)
        })
        .collect();
    for id in gone {
        rels.remove_id(&id);
    }
}

/// The part each slide id points at, for the slides of the presentation as
/// written: `parts[i]` is the part of the `i`th slide.
pub(super) fn targets(slides: &[Slide], parts: &[String]) -> HashMap<u64, String> {
    let mut out = HashMap::new();
    for (slide, part) in slides.iter().zip(parts) {
        if slide.id != 0 {
            out.entry(slide.id).or_insert_with(|| part.clone());
        }
    }
    out
}
