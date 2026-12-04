//! Putting the main animation sequence of a slide together again from the
//! model's effects.
//!
//! The effects of a slide that can be edited ([`aster_slides::AnimationLock`])
//! each carry the XML of their node ([`aster_slides::Effect::xml`]): the
//! bytes of the file's node for an effect that came from the file, the node
//! the catalogue wrote for a new one. The main sequence is made of them:
//!
//! - an effect whose XML is one of the file's keeps it byte for byte, even
//!   when other effects around it changed; an effect that was edited has
//!   its XML as the edit patched it (see `crate::animate`);
//! - the click steps and the groups around the effects (a click step holds
//!   one group for the effects that start together and one more for each
//!   effect that starts after the one before) are written new, with the
//!   nesting, `nodeType` words and start conditions PowerPoint uses;
//! - `p:cTn id`s stay as they are where they are unique in the part's
//!   timing and are numbered above the highest one where not (a copy of an
//!   effect, a new one); the `p:tn val` references in a renumbered effect
//!   follow;
//! - effects of autoshapes get a `grpId` where they have none, and the
//!   build list (`p:bldLst`) has an entry for each `grpId` an autoshape has
//!   and none for what nothing names any more;
//! - everything else in `p:timing` (interactive sequences, other children of
//!   the root, the sequence's own start tag and its `p:prevCondLst` and
//!   `p:nextCondLst`) keeps its bytes. A slide without `p:timing` gets one,
//!   after the transition and before the extensions.
//!
//! Effects are named by the ids shapes have in the file; the id of a shape
//! made in this session ([`aster_slides::Shape::anim_id`]) is replaced by
//! the id it was written with. An effect whose shape is not on the written
//! slide is left out.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use aster_slides::animate::step_groups;
use aster_slides::{Effect, EffectClass, Slide, Start, Step};

use crate::xml_edit::{
    Span, attribute, children, edit_children, find_all, inner, qualified_name, set_attribute,
};

use super::{NS_A, drawing_prefix, insert_after_any, root_prefix, scan};

/// What the saver knows when it writes the timing.
pub(super) struct Input<'a> {
    pub slide: &'a Slide,
    /// The ids shapes made here were written with (`Shape::anim_id` to the
    /// id in the part).
    pub assigned: &'a HashMap<u32, u32>,
    /// The XML of the effects as the file has them.
    pub file: &'a HashSet<Arc<str>>,
}

/// An entry the build list needs.
struct Need {
    spid: u32,
    grp: u32,
    paragraphs: bool,
    background: bool,
}

/// The part's text with its main sequence made from the model's effects, or
/// `None` when nothing needs to change or the timing cannot be edited here.
pub(super) fn rebuild(text: &str, input: &Input<'_>) -> Option<String> {
    let slide = input.slide;
    let p = root_prefix(text).unwrap_or_else(|| "p:".to_owned());
    let a = drawing_prefix(text);
    let shapes = shape_kinds(text);
    let resolved = |effect: &Effect| -> Option<u32> {
        let id = input
            .assigned
            .get(&effect.shape)
            .copied()
            .unwrap_or(effect.shape);
        shapes.contains_key(&id).then_some(id)
    };
    // The steps that play, with the effects that have a shape on the
    // written slide and XML to write.
    let mut steps: Vec<Step> = slide.playable_steps();
    for step in &mut steps {
        step.effects
            .retain(|e| resolved(e).is_some() && e.xml.is_some());
    }
    steps.retain(|s| !s.effects.is_empty());
    for step in &mut steps {
        if !step.auto
            && let Some(first) = step.effects.first_mut()
        {
            first.start = Start::OnClick;
        }
    }

    let root = root_span(text)?;
    let timing = child_named(text, &root, "timing");
    let found = timing.as_ref().map(|t| locate(text, t));
    if let Some(found) = &found
        && found.root_ctn.is_none()
    {
        // Not the shape of a timing we know how to add to.
        return None;
    }

    // Numbers: those the part's timing uses outside the main sequence stay
    // reserved; new ones start above every number in sight.
    let mut reserved: HashSet<u32> = HashSet::new();
    let mut highest = 2u32;
    if let (Some(t), Some(f)) = (&timing, &found) {
        for (span, id) in ctn_ids(&text[t.start..t.end]) {
            let (from, to) = (span.start + t.start, span.end + t.start);
            highest = highest.max(id);
            let in_main = f
                .main
                .as_ref()
                .and_then(|m| m.list.as_ref())
                .is_some_and(|l| from > l.start && to <= l.end);
            if !in_main {
                reserved.insert(id);
            }
        }
    } else {
        reserved.extend([1, 2]);
    }
    let mut groups = GroupIds::default();
    for step in &steps {
        for effect in &step.effects {
            let own = effect.xml.as_deref().unwrap_or("");
            for (_, id) in ctn_ids(own) {
                highest = highest.max(id);
            }
            if let Some(g) = ctn_attr(own, "grpId").and_then(|g| g.parse::<u32>().ok())
                && let Some(id) = resolved(effect)
            {
                groups.reserve(id, effect, g);
            }
        }
    }
    let mut used = reserved;
    let mut next = highest;

    let mut needs: Vec<Need> = Vec::new();
    let mut effect_xml: Vec<Vec<String>> = Vec::new();
    for step in &steps {
        let mut texts = Vec::new();
        for (i, effect) in step.effects.iter().enumerate() {
            let Some(id) = resolved(effect) else {
                continue;
            };
            let mut xml = effect.xml.as_deref().unwrap_or("").to_owned();
            let from_file = input.file.contains(xml.as_str());
            xml = adapt(&xml, &p, &a, text);
            if effect.shape != id {
                xml = replace_spid(&xml, effect.shape, id);
            }
            if i == 0 && !step.auto {
                xml = patch_ctn(&xml, |tag| set_attribute(tag, "nodeType", "clickEffect"));
            }
            if shapes.get(&id) == Some(&Kind::Sp) {
                if !from_file {
                    let wants = ctn_attr(&xml, "grpId").and_then(|g| g.parse::<u32>().ok());
                    let g = groups.assign(id, effect, wants);
                    if wants != Some(g) {
                        xml = patch_ctn(&xml, |tag| set_attribute(tag, "grpId", &g.to_string()));
                    }
                }
                if let Some(g) = ctn_attr(&xml, "grpId").and_then(|g| g.parse::<u32>().ok()) {
                    let background = slide
                        .shape_with_id(effect.shape)
                        .and_then(|s| slide.shapes.get(s))
                        .is_none_or(|s| {
                            s.fill.is_some()
                                || s.line.is_some()
                                || s.text
                                    .as_ref()
                                    .is_none_or(|t| t.paragraphs.iter().all(|p| p.is_empty()))
                        });
                    needs.push(Need {
                        spid: id,
                        grp: g,
                        paragraphs: effect.paragraphs.is_some(),
                        background,
                    });
                }
            }
            let own = ctn_ids(&xml);
            let mut seen = HashSet::new();
            let clash = own
                .iter()
                .any(|(_, n)| used.contains(n) || !seen.insert(*n));
            if clash {
                let mut map: HashMap<u32, u32> = HashMap::new();
                for (_, n) in &own {
                    next += 1;
                    map.entry(*n).or_insert(next);
                    used.insert(next);
                }
                xml = renumber(&xml, &own, &map);
            } else {
                used.extend(own.iter().map(|(_, n)| *n));
            }
            texts.push(xml);
        }
        effect_xml.push(texts);
    }

    // The sequence's number: its own, or a new one.
    let seq_id = found
        .as_ref()
        .and_then(|f| f.main.as_ref())
        .map_or(2, |m| m.id);
    let mut alloc = || {
        next += 1;
        next
    };
    let mut clicks = String::new();
    for (step, texts) in steps.iter().zip(&effect_xml) {
        let mut body = String::new();
        for (base, range) in step_groups(step) {
            let effects: String = texts
                [range.start.min(texts.len())..range.end.min(texts.len())]
                .concat();
            let id = alloc();
            body.push_str(&format!(
                "<{p}par><{p}cTn id=\"{id}\" fill=\"hold\"><{p}stCondLst><{p}cond delay=\"{base}\"/></{p}stCondLst><{p}childTnLst>{effects}</{p}childTnLst></{p}cTn></{p}par>"
            ));
        }
        let id = alloc();
        let auto = if step.auto {
            format!("<{p}cond evt=\"onBegin\" delay=\"0\"><{p}tn val=\"{seq_id}\"/></{p}cond>")
        } else {
            String::new()
        };
        clicks.push_str(&format!(
            "<{p}par><{p}cTn id=\"{id}\" fill=\"hold\"><{p}stCondLst><{p}cond delay=\"indefinite\"/>{auto}</{p}stCondLst><{p}childTnLst>{body}</{p}childTnLst></{p}cTn></{p}par>"
        ));
    }

    let none = steps.is_empty();
    match (&timing, &found) {
        (Some(t), Some(f)) => {
            let element = &text[t.start..t.end];
            let new = match with_main(element, t, f, &clicks, seq_id, &p, none)? {
                Rebuilt::Remove => String::new(),
                Rebuilt::Text(new) => with_builds(&new, &needs, &p),
            };
            (new != element).then(|| format!("{}{new}{}", &text[..t.start], &text[t.end..]))
        }
        _ => {
            if none {
                return None;
            }
            let new = with_builds(&new_timing(&clicks, seq_id, &p), &needs, &p);
            let mut out = text.to_owned();
            insert_after_any(
                &mut out,
                &["cSld", "clrMapOvr", "transition", "AlternateContent"],
                &new,
            );
            Some(out)
        }
    }
}

// --- What kind of shape an id names ---

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Sp,
    Other,
}

/// The shapes and groups of the part by id, and whether each is an
/// autoshape (`p:sp`).
fn shape_kinds(text: &str) -> HashMap<u32, Kind> {
    let mut out = HashMap::new();
    let Some(tree) = scan(text) else {
        return out;
    };
    let mut take = |start: usize, end: usize| {
        let element = &text[start..end];
        let name = qualified_name(element);
        let local = name.rsplit_once(':').map_or(name, |(_, l)| l);
        let Some(id) = find_all(element, "cNvPr").first().and_then(|s| {
            attribute(&element[s.start..s.end], "id")?
                .parse::<u32>()
                .ok()
        }) else {
            return;
        };
        out.entry(id).or_insert(if local == "sp" {
            Kind::Sp
        } else {
            Kind::Other
        });
    };
    for &(start, end) in &tree.found.shapes {
        take(start, end);
    }
    for group in &tree.found.groups {
        take(group.start, group.end);
    }
    out
}

// --- grpId ---

#[derive(Default)]
struct GroupIds {
    /// Per shape id: the numbers taken, with the class and whether the
    /// effect is for paragraphs.
    taken: HashMap<u32, Vec<(u32, EffectClass, bool)>>,
}

impl GroupIds {
    fn reserve(&mut self, id: u32, effect: &Effect, grp: u32) {
        let list = self.taken.entry(id).or_default();
        if !list.iter().any(|t| t.0 == grp) {
            list.push((grp, effect.class, effect.paragraphs.is_some()));
        }
    }

    /// The `grpId` of an effect: its own when taken by effects of its kind,
    /// else that of an effect of the same class and kind on the shape, else
    /// the smallest number free.
    fn assign(&mut self, id: u32, effect: &Effect, own: Option<u32>) -> u32 {
        let para = effect.paragraphs.is_some();
        let list = self.taken.entry(id).or_default();
        if let Some(g) = own
            && list
                .iter()
                .any(|t| t.0 == g && t.1 == effect.class && t.2 == para)
        {
            return g;
        }
        if let Some(t) = list.iter().find(|t| t.1 == effect.class && t.2 == para) {
            return t.0;
        }
        let g = (0..).find(|g| !list.iter().any(|t| t.0 == *g)).unwrap_or(0);
        list.push((g, effect.class, para));
        g
    }
}

// --- Effect text ---

/// The end of the start tag that begins at `start`.
fn tag_end(xml: &str, start: usize, fallback: usize) -> usize {
    xml[start..].find('>').map_or(fallback, |i| start + i + 1)
}

fn ctn_attr(xml: &str, name: &str) -> Option<String> {
    let span = find_all(xml, "cTn").into_iter().next()?;
    attribute(
        &xml[span.start..tag_end(xml, span.start, span.end)],
        name,
    )
}

/// The XML with the start tag of its own `p:cTn` changed by `f`.
fn patch_ctn(xml: &str, f: impl FnOnce(&str) -> String) -> String {
    let Some(span) = find_all(xml, "cTn").into_iter().next() else {
        return xml.to_owned();
    };
    let end = tag_end(xml, span.start, span.end);
    format!("{}{}{}", &xml[..span.start], f(&xml[span.start..end]), &xml[end..])
}

/// `(span, id)` of every `p:cTn` of the XML that has a numeric id.
fn ctn_ids(xml: &str) -> Vec<(Span, u32)> {
    find_all(xml, "cTn")
        .into_iter()
        .filter_map(|span| {
            let id = attribute(&xml[span.start..tag_end(xml, span.start, span.end)], "id")?
                .parse()
                .ok()?;
            Some((span, id))
        })
        .collect()
}

/// Apply start-tag edits, last first.
fn apply(xml: &str, mut edits: Vec<(usize, usize, String)>) -> String {
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut out = xml.to_owned();
    for (start, end, new) in edits {
        out.replace_range(start..end, &new);
    }
    out
}

/// The effect's XML with its `p:cTn` ids replaced by `map` and the `val` of
/// its `p:tn` references following.
fn renumber(xml: &str, own: &[(Span, u32)], map: &HashMap<u32, u32>) -> String {
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for (span, id) in own {
        let end = tag_end(xml, span.start, span.end);
        let new = map.get(id).copied().unwrap_or(*id);
        edits.push((
            span.start,
            end,
            set_attribute(&xml[span.start..end], "id", &new.to_string()),
        ));
    }
    for span in find_all(xml, "tn") {
        let end = tag_end(xml, span.start, span.end);
        let tag = &xml[span.start..end];
        if let Some(old) = attribute(tag, "val").and_then(|v| v.parse::<u32>().ok())
            && let Some(new) = map.get(&old)
        {
            edits.push((span.start, end, set_attribute(tag, "val", &new.to_string())));
        }
    }
    apply(xml, edits)
}

/// Every `spid` that is `from` becomes `to`.
fn replace_spid(xml: &str, from: u32, to: u32) -> String {
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for span in find_all(xml, "spTgt") {
        let end = tag_end(xml, span.start, span.end);
        let tag = &xml[span.start..end];
        if attribute(tag, "spid").and_then(|v| v.parse::<u32>().ok()) == Some(from) {
            edits.push((span.start, end, set_attribute(tag, "spid", &to.to_string())));
        }
    }
    apply(xml, edits)
}

/// An effect's XML in the part's prefixes: the catalogue writes `p:` and
/// `a:`; a file's own effects already have the part's.
fn adapt(xml: &str, p: &str, a: &str, part: &str) -> String {
    let mut out = xml.to_owned();
    if xml.starts_with("<p:") && p != "p:" {
        out = out
            .replace("<p:", &format!("<{p}"))
            .replace("</p:", &format!("</{p}"));
    }
    if xml.contains("<a:") {
        if a != "a:" {
            out = out
                .replace("<a:", &format!("<{a}"))
                .replace("</a:", &format!("</{a}"));
        } else if !part.contains(NS_A) {
            // The part never declared the drawing namespace.
            out = out.replace("<a:srgbClr", &format!("<a:srgbClr xmlns:a=\"{NS_A}\""));
        }
    }
    out
}

// --- Where things are in the timing ---

fn root_span(xml: &str) -> Option<Span> {
    find_all(xml, "sld").into_iter().next()
}

fn spans_in(text: &str, parent: &Span) -> Vec<Span> {
    children(&text[parent.start..parent.end])
        .into_iter()
        .map(|c| Span {
            name: c.name,
            start: c.start + parent.start,
            end: c.end + parent.start,
        })
        .collect()
}

fn child_named(text: &str, parent: &Span, name: &str) -> Option<Span> {
    spans_in(text, parent).into_iter().find(|c| c.name == name)
}

struct Main {
    seq: Span,
    ctn: Span,
    /// Its `p:childTnLst`, when it has one.
    list: Option<Span>,
    id: u32,
}

struct Located {
    /// The root time node's `p:cTn` and its `p:childTnLst`.
    root_ctn: Option<Span>,
    root_list: Option<Span>,
    main: Option<Main>,
}

fn locate(text: &str, timing: &Span) -> Located {
    let root_ctn = child_named(text, timing, "tnLst")
        .and_then(|l| child_named(text, &l, "par"))
        .and_then(|p| child_named(text, &p, "cTn"));
    let root_list = root_ctn
        .as_ref()
        .and_then(|c| child_named(text, c, "childTnLst"));
    let main = root_list.as_ref().and_then(|list| {
        spans_in(text, list).into_iter().find_map(|seq| {
            if seq.name != "seq" {
                return None;
            }
            let ctn = child_named(text, &seq, "cTn")?;
            let tag = &text[ctn.start..tag_end(text, ctn.start, ctn.end)];
            if attribute(tag, "nodeType").as_deref() != Some("mainSeq") {
                return None;
            }
            let id = attribute(tag, "id")?.parse().ok()?;
            let list = child_named(text, &ctn, "childTnLst");
            Some(Main { seq, ctn, list, id })
        })
    });
    Located {
        root_ctn,
        root_list,
        main,
    }
}

enum Rebuilt {
    /// Nothing but the main sequence was in the timing and it has no steps
    /// left: the whole element goes.
    Remove,
    Text(String),
}

fn standard_conds(p: &str) -> String {
    format!(
        "<{p}prevCondLst><{p}cond evt=\"onPrev\" delay=\"0\"><{p}tgtEl><{p}sldTgt/></{p}tgtEl></{p}cond></{p}prevCondLst><{p}nextCondLst><{p}cond evt=\"onNext\" delay=\"0\"><{p}tgtEl><{p}sldTgt/></{p}tgtEl></{p}cond></{p}nextCondLst>"
    )
}

/// The timing element with the clicks as its main sequence's children.
/// `None` when the element is not shaped to take them.
fn with_main(
    element: &str,
    timing: &Span,
    found: &Located,
    clicks: &str,
    seq_id: u32,
    p: &str,
    none: bool,
) -> Option<Rebuilt> {
    let shift = |s: &Span| Span {
        name: s.name.clone(),
        start: s.start - timing.start,
        end: s.end - timing.start,
    };
    let whole = Span {
        name: "timing".into(),
        start: 0,
        end: element.len(),
    };
    let list_xml = format!("<{p}childTnLst>{clicks}</{p}childTnLst>");
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    match &found.main {
        Some(main) => {
            let seq = shift(&main.seq);
            let ctn = shift(&main.ctn);
            let ctn_text = &element[ctn.start..ctn.end];
            if none {
                let only_main = found.root_list.as_ref().is_some_and(|l| {
                    spans_in(element, &shift(l))
                        .iter()
                        .all(|c| c.start == seq.start)
                }) && spans_in(element, &whole)
                    .iter()
                    .all(|c| matches!(c.name.as_str(), "tnLst" | "bldLst"));
                if only_main {
                    return Some(Rebuilt::Remove);
                }
            }
            let mut ctn_new = match (none, main.list.as_ref().map(shift)) {
                (true, Some(l)) => format!(
                    "{}{}",
                    &element[ctn.start..l.start],
                    &element[l.end..ctn.end]
                ),
                (true, None) => ctn_text.to_owned(),
                (false, Some(l)) => format!(
                    "{}{list_xml}{}",
                    &element[ctn.start..l.start],
                    &element[l.end..ctn.end]
                ),
                (false, None) => edit_children(ctn_text, &[], &list_xml, &["subTnLst"]),
            };
            let mut seq_new;
            if none {
                seq_new = format!(
                    "{}{ctn_new}{}",
                    &element[seq.start..ctn.start],
                    &element[ctn.end..seq.end]
                );
            } else {
                // A sequence that had no steps may lack what PowerPoint's
                // has: a duration, the flags of the sequence, its lists.
                if attribute(&ctn_new, "dur").is_none() {
                    let end = ctn_new.find('>').map_or(0, |i| i + 1);
                    let tag = set_attribute(&ctn_new[..end], "dur", "indefinite");
                    ctn_new = format!("{tag}{}", &ctn_new[end..]);
                }
                seq_new = format!(
                    "{}{ctn_new}{}",
                    &element[seq.start..ctn.start],
                    &element[ctn.end..seq.end]
                );
                let end = seq_new.find('>').map_or(0, |i| i + 1);
                let mut tag = seq_new[..end].to_owned();
                if attribute(&tag, "concurrent").is_none() {
                    tag = set_attribute(&tag, "concurrent", "1");
                }
                if attribute(&tag, "nextAc").is_none() {
                    tag = set_attribute(&tag, "nextAc", "seek");
                }
                seq_new = format!("{tag}{}", &seq_new[end..]);
                let kids: Vec<String> = children(&seq_new).into_iter().map(|c| c.name).collect();
                if !kids
                    .iter()
                    .any(|k| k == "prevCondLst" || k == "nextCondLst")
                {
                    seq_new = edit_children(&seq_new, &[], &standard_conds(p), &["subTnLst"]);
                }
            }
            edits.push((seq.start, seq.end, seq_new));
        }
        None => {
            if none {
                return Some(Rebuilt::Text(element.to_owned()));
            }
            let seq = format!(
                "<{p}seq concurrent=\"1\" nextAc=\"seek\"><{p}cTn id=\"{seq_id}\" dur=\"indefinite\" nodeType=\"mainSeq\">{list_xml}</{p}cTn>{}</{p}seq>",
                standard_conds(p)
            );
            match (&found.root_list, &found.root_ctn) {
                (Some(l), _) => {
                    let l = shift(l);
                    let open = tag_end(element, l.start, l.end) - l.start;
                    if element[l.start..l.start + open].ends_with("/>") {
                        edits.push((
                            l.start,
                            l.end,
                            format!("<{p}childTnLst>{seq}</{p}childTnLst>"),
                        ));
                    } else {
                        edits.push((l.start + open, l.start + open, seq));
                    }
                }
                (None, Some(c)) => {
                    let c = shift(c);
                    let new = edit_children(
                        &element[c.start..c.end],
                        &[],
                        &format!("<{p}childTnLst>{seq}</{p}childTnLst>"),
                        &["subTnLst"],
                    );
                    edits.push((c.start, c.end, new));
                }
                (None, None) => return None,
            }
        }
    }
    Some(Rebuilt::Text(apply(element, edits)))
}

/// A whole timing element for a slide that has none (the numbers 1 and 2
/// are the root's and the sequence's).
fn new_timing(clicks: &str, seq_id: u32, p: &str) -> String {
    format!(
        "<{p}timing><{p}tnLst><{p}par><{p}cTn id=\"1\" dur=\"indefinite\" restart=\"never\" nodeType=\"tmRoot\"><{p}childTnLst><{p}seq concurrent=\"1\" nextAc=\"seek\"><{p}cTn id=\"{seq_id}\" dur=\"indefinite\" nodeType=\"mainSeq\"><{p}childTnLst>{clicks}</{p}childTnLst></{p}cTn>{}</{p}seq></{p}childTnLst></{p}cTn></{p}par></{p}tnLst></{p}timing>",
        standard_conds(p)
    )
}

// --- The build list ---

/// The timing element with its build list brought in line with `needs` and
/// with what the effects name: entries nothing names any more go, entries
/// needed and missing are added.
fn with_builds(timing: &str, needs: &[Need], p: &str) -> String {
    let whole = Span {
        name: "timing".into(),
        start: 0,
        end: timing.len(),
    };
    let existing = child_named(timing, &whole, "bldLst");
    // The shapes named by effects of any sequence, and the (shape, grpId)
    // pairs of the effect nodes.
    let mut named: HashSet<u32> = HashSet::new();
    let mut pairs: HashSet<(u32, u32)> = HashSet::new();
    let spid_of = |text: &str| attribute(text, "spid").and_then(|v| v.parse::<u32>().ok());
    for span in find_all(timing, "spTgt") {
        if let Some(id) = spid_of(&timing[span.start..tag_end(timing, span.start, span.end)]) {
            named.insert(id);
        }
    }
    for span in find_all(timing, "cTn") {
        let end = tag_end(timing, span.start, span.end);
        let Some(g) = attribute(&timing[span.start..end], "grpId").and_then(|v| v.parse::<u32>().ok())
        else {
            continue;
        };
        let element = &timing[span.start..span.end];
        for t in find_all(element, "spTgt") {
            if let Some(id) = spid_of(&element[t.start..tag_end(element, t.start, t.end)]) {
                pairs.insert((id, g));
            }
        }
    }
    let with_group: HashSet<u32> = pairs.iter().map(|p| p.0).collect();
    let mut kept: Vec<String> = Vec::new();
    let mut have: HashSet<(u32, u32)> = HashSet::new();
    let old: Vec<String> = existing
        .as_ref()
        .map(|list| {
            spans_in(timing, list)
                .iter()
                .map(|k| timing[k.start..k.end].to_owned())
                .collect()
        })
        .unwrap_or_default();
    if let Some(list) = &existing {
        for kid in spans_in(timing, list) {
            let text = &timing[kid.start..kid.end];
            let grp = attribute(text, "grpId").and_then(|v| v.parse::<u32>().ok());
            let Some(spid) = spid_of(text) else {
                kept.push(text.to_owned());
                continue;
            };
            let keep = if kid.name == "bldP" {
                grp.is_some_and(|g| pairs.contains(&(spid, g)))
                    || (named.contains(&spid) && !with_group.contains(&spid))
            } else {
                named.contains(&spid)
            };
            if keep {
                if let Some(g) = grp {
                    have.insert((spid, g));
                }
                kept.push(text.to_owned());
            }
        }
    }
    let mut seen: HashSet<(u32, u32)> = HashSet::new();
    for need in needs {
        if have.contains(&(need.spid, need.grp)) || !seen.insert((need.spid, need.grp)) {
            continue;
        }
        let build = if need.paragraphs {
            " build=\"p\""
        } else if need.background {
            " animBg=\"1\""
        } else {
            ""
        };
        kept.push(format!(
            "<{p}bldP spid=\"{}\" grpId=\"{}\"{build}/>",
            need.spid, need.grp
        ));
    }
    if old == kept {
        return timing.to_owned();
    }
    let list_xml = if kept.is_empty() {
        String::new()
    } else {
        format!("<{p}bldLst>{}</{p}bldLst>", kept.concat())
    };
    match existing {
        Some(list) => format!("{}{list_xml}{}", &timing[..list.start], &timing[list.end..]),
        None => {
            // After the node lists, before any extensions.
            let at = child_named(timing, &whole, "tnLst").map_or_else(|| inner(timing).0, |l| l.end);
            format!("{}{list_xml}{}", &timing[..at], &timing[at..])
        }
    }
}
