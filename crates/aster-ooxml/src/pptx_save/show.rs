//! The two elements a slide has for its show: `p:transition` and `p:timing`.
//!
//! Both keep their bytes unless something that is in them changed:
//!
//! - the transition is compared with the one read from the file's own
//!   text. A change of only the advance settings or the duration edits the
//!   attributes of the element(s) in place (so an `mc:AlternateContent`
//!   with a `p14:` effect stays as it is); a change of kind or direction
//!   writes the element again (in the classic form for classic kinds, in an
//!   `mc:AlternateContent` with a fade as the fallback for `p14:` kinds and
//!   for a duration that is not one of the three classic speeds); taking it
//!   away removes the element (and its `mc:AlternateContent`). The element
//!   goes between `p:clrMapOvr` and `p:timing`;
//! - the timing is written from the model only when the model's effects
//!   differ from what was read from the file, and only for a slide whose
//!   timing can be taken apart (`Slide::animation_lock` is `None`): then the
//!   main sequence is put together again by [`super::anim`] (the effects
//!   keep their own bytes when untouched, the steps and groups around them
//!   are written new, everything else in `p:timing` stays). Otherwise the
//!   timing keeps its bytes. When a shape of the slide
//!   was deleted, or the user took animations away, the effects that name
//!   it are cut out of the file's tree (an emptied group, click step or
//!   sequence goes with them), so that nothing names a shape that is gone;
//!   a text whose number of paragraphs changed loses its paragraph-level
//!   effects; the entries of the build list for the shapes that are gone
//!   go too; so do the effects that name a group of the file that the
//!   model no longer has (taken apart, or all its shapes deleted), while
//!   a group that was only moved keeps them. A tree that still names a gone shape after that (an
//!   interactive sequence, say) is removed as a whole.

use std::collections::{HashMap, HashSet};

use aster_slides::show::speed_word;
use aster_slides::{Slide, Step, Transition, TransitionKind};

use crate::pptx::show::{read_timing, read_transition};
use crate::xml_edit::{
    Span, attribute, children, find_all, inner, remove_attribute, set_attribute,
};

use super::{insert_after_any, root_prefix, scan};

const NS_MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
const NS_P14: &str = "http://schemas.microsoft.com/office/powerpoint/2010/main";

/// The slide part with its transition and timing brought in line with the
/// model, or `None` when nothing needs to change.
pub(super) fn edit(
    original: &str,
    text: &str,
    slide: &Slide,
    assigned: &HashMap<u32, u32>,
) -> Option<String> {
    let mut out: Option<String> = None;
    if let Some(new) = with_transition(text, &slide.transition) {
        out = Some(new);
    }
    let current = out.as_deref().unwrap_or(text);
    if let Some(new) = with_timing(original, current, slide, assigned) {
        out = Some(new);
    }
    out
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

fn root_span(xml: &str) -> Option<Span> {
    find_all(xml, "sld").into_iter().next()
}

// --- The transition ---

/// Where the slide's transition is: its element, or the
/// `mc:AlternateContent` around it.
fn transition_span(xml: &str) -> Option<Span> {
    let root = root_span(xml)?;
    spans_in(xml, &root).into_iter().find(|child| {
        let element = &xml[child.start..child.end];
        match child.name.as_str() {
            "transition" => true,
            "AlternateContent" => {
                !find_all(element, "transition").is_empty()
                    && find_all(element, "timing").is_empty()
            }
            _ => false,
        }
    })
}

fn with_transition(xml: &str, model: &Option<Transition>) -> Option<String> {
    let file = read_transition(xml.as_bytes()).ok().flatten();
    if &file == model {
        return None;
    }
    let at = transition_span(xml);
    let p = root_prefix(xml).unwrap_or_else(|| "p:".to_owned());
    let replace = |new: Option<String>| -> String {
        match (&at, new) {
            (Some(at), Some(new)) => format!("{}{new}{}", &xml[..at.start], &xml[at.end..]),
            (Some(at), None) => format!("{}{}", &xml[..at.start], &xml[at.end..]),
            (None, Some(new)) => {
                let mut text = xml.to_owned();
                insert_after_any(&mut text, &["cSld", "clrMapOvr"], &new);
                text
            }
            (None, None) => xml.to_owned(),
        }
    };
    let Some(model) = model else {
        return at.is_some().then(|| replace(None));
    };
    // Only the timing fields changed: edit the attributes where they are.
    if let (Some(file), Some(at)) = (&file, &at)
        && file.kind == model.kind
        && file.direction == model.direction
        && file.through_black == model.through_black
    {
        let element = &xml[at.start..at.end];
        let patched = patch_timing(element, file, model);
        let new = format!("{}{patched}{}", &xml[..at.start], &xml[at.end..]);
        if read_transition(new.as_bytes()).ok().flatten().as_ref() == Some(model) {
            return Some(new);
        }
    }
    if !model.kind.writable() {
        return None;
    }
    Some(replace(Some(transition_xml(model, &p))))
}

/// The element(s) of a transition with the advance settings and the
/// duration of `model`.
fn patch_timing(element: &str, file: &Transition, model: &Transition) -> String {
    let mut text = element.to_owned();
    let mut spans = find_all(element, "transition");
    spans.sort_by_key(|s| std::cmp::Reverse(s.start));
    for span in spans {
        let mut tag = text[span.start..span.end].to_owned();
        if file.on_click != model.on_click {
            tag = if model.on_click {
                remove_attribute(&tag, "advClick")
            } else {
                set_attribute(&tag, "advClick", "0")
            };
        }
        if file.after_ms != model.after_ms {
            tag = match model.after_ms {
                Some(ms) => set_attribute(&tag, "advTm", &ms.to_string()),
                None => remove_attribute(&tag, "advTm"),
            };
        }
        if file.duration_ms != model.duration_ms {
            tag = set_attribute(&tag, "spd", speed_word(model.duration_ms));
            if let Some(name) = dur_attribute(&tag) {
                tag = set_attribute(&tag, &name, &model.duration_ms.to_string());
            }
        }
        text.replace_range(span.start..span.end, &tag);
    }
    text
}

/// The name (with its prefix) of the `dur` attribute in an element's start
/// tag.
fn dur_attribute(element: &str) -> Option<String> {
    let (open, _) = inner(element);
    let tag = &element[..open];
    let at = tag.find(":dur=")?;
    let start = tag[..at]
        .rfind(|c: char| c.is_whitespace())
        .map_or(0, |i| i + 1);
    Some(tag[start..at + 4].to_owned())
}

/// A transition as PowerPoint writes it.
pub(super) fn transition_xml(t: &Transition, p: &str) -> String {
    let wrapped =
        t.kind.is_p14() || t.duration_ms != aster_slides::show::speed_ms(speed_word(t.duration_ms));
    let advance = {
        let mut out = String::new();
        if !t.on_click {
            out.push_str(" advClick=\"0\"");
        }
        if let Some(ms) = t.after_ms {
            out.push_str(&format!(" advTm=\"{ms}\""));
        }
        out
    };
    let spd = speed_word(t.duration_ms);
    let classic = |kind: &TransitionKind| -> String {
        format!(
            "<{p}transition spd=\"{spd}\"{advance}>{}</{p}transition>",
            kind_element(kind, t, p)
        )
    };
    if !wrapped {
        return classic(&t.kind);
    }
    let fallback = if t.kind.is_p14() {
        classic(&TransitionKind::Fade)
    } else {
        classic(&t.kind)
    };
    let choice = format!(
        "<{p}transition spd=\"{spd}\" p14:dur=\"{}\"{advance}>{}</{p}transition>",
        t.duration_ms,
        kind_element(&t.kind, t, p)
    );
    format!(
        "<mc:AlternateContent xmlns:mc=\"{NS_MC}\"><mc:Choice xmlns:p14=\"{NS_P14}\" Requires=\"p14\">{choice}</mc:Choice><mc:Fallback>{fallback}</mc:Fallback></mc:AlternateContent>"
    )
}

/// The child that names the kind, with its attributes.
fn kind_element(kind: &TransitionKind, t: &Transition, p: &str) -> String {
    let name = kind.name();
    let prefix = if kind.is_p14() { "p14:" } else { p };
    let mut attrs = String::new();
    let direction = t.direction.filter(|d| kind.directions().contains(d));
    match (kind, direction) {
        (TransitionKind::Split, Some(d)) => {
            if let Some((orient, dir)) = d.split_words() {
                attrs.push_str(&format!(" orient=\"{orient}\" dir=\"{dir}\""));
            }
        }
        (_, Some(d)) => attrs.push_str(&format!(" dir=\"{}\"", d.word())),
        _ => {}
    }
    if t.through_black && kind.has_through_black() {
        attrs.push_str(" thruBlk=\"1\"");
    }
    match kind {
        TransitionKind::Cut if !t.through_black => String::new(),
        TransitionKind::Cut => format!("<{p}cut thruBlk=\"1\"/>"),
        _ => format!("<{prefix}{name}{attrs}/>"),
    }
}

// --- The timing ---

/// The ids of the file's shapes that the model no longer has, and of those
/// whose text has another number of paragraphs than when it was read.
fn dead_ids(original: &str, slide: &Slide) -> (HashSet<u32>, HashSet<u32>) {
    let mut gone = HashSet::new();
    let mut paragraphs = HashSet::new();
    let Some(tree) = scan(original) else {
        return (gone, paragraphs);
    };
    for (index, &(start, end)) in tree.found.shapes.iter().enumerate() {
        let element = &original[start..end];
        let Some(id) = find_all(element, "cNvPr").first().and_then(|s| {
            attribute(&element[s.start..s.end], "id")?
                .parse::<u32>()
                .ok()
        }) else {
            continue;
        };
        let model = slide.shapes.iter().find(|s| {
            !s.inherited
                && s.source
                    .as_ref()
                    .is_some_and(|source| !source.copy && source.index as usize == index)
        });
        match model {
            None => {
                gone.insert(id);
            }
            Some(shape) => {
                let now = shape.text.as_ref().map_or(0, |t| t.paragraphs.len());
                let before = shape.source.as_ref().map_or(0, |s| s.paragraphs.len());
                if now != before {
                    paragraphs.insert(id);
                }
            }
        }
    }
    // A group of the file that the model no longer has (taken apart, or
    // emptied) loses the effects that name it; one that was only moved
    // keeps them.
    for (index, container) in tree.found.groups.iter().enumerate() {
        let element = &original[container.start..container.end];
        let Some(id) = find_all(element, "cNvPr").first().and_then(|s| {
            attribute(&element[s.start..s.end], "id")?
                .parse::<u32>()
                .ok()
        }) else {
            continue;
        };
        let alive = slide.groups.iter().any(|g| {
            g.source
                .as_ref()
                .is_some_and(|source| source.index as usize == index)
        });
        if !alive {
            gone.insert(id);
        }
    }
    (gone, paragraphs)
}

/// Whether the model's effects are those the file has. The model has the
/// theme colours of the behaviours resolved to RGB when it was read, the
/// file read alone has their names: such a colour counts as the same.
fn same_as_file(model: &[Step], file: &[Step]) -> bool {
    use aster_slides::behave::{BehaviourKind, Colour, SetValue};
    if model == file {
        return true;
    }
    if model.len() != file.len() {
        return false;
    }
    let mut patched = model.to_vec();
    for (m, f) in patched.iter_mut().zip(file) {
        if m.effects.len() != f.effects.len() {
            return false;
        }
        for (m, f) in m.effects.iter_mut().zip(&f.effects) {
            if m.behaviours.len() != f.behaviours.len() {
                return false;
            }
            for (m, f) in m.behaviours.iter_mut().zip(&f.behaviours) {
                match (&mut m.kind, &f.kind) {
                    (
                        BehaviourKind::Colour { from, to, .. },
                        BehaviourKind::Colour {
                            from: file_from,
                            to: file_to,
                            ..
                        },
                    ) => {
                        if matches!(file_from, Some(Colour::Scheme(_))) {
                            *from = file_from.clone();
                        }
                        if matches!(file_to, Some(Colour::Scheme(_))) {
                            *to = file_to.clone();
                        }
                    }
                    (
                        BehaviourKind::Set {
                            value: SetValue::Colour(colour),
                            ..
                        },
                        BehaviourKind::Set {
                            value: SetValue::Colour(file_colour @ Colour::Scheme(_)),
                            ..
                        },
                    ) => *colour = file_colour.clone(),
                    // A colour the theme could not give reads as no
                    // behaviour at all.
                    (kind @ BehaviourKind::Other, BehaviourKind::Set { .. }) => {
                        *kind = f.kind.clone();
                    }
                    _ => {}
                }
            }
        }
    }
    patched == file
}

fn with_timing(
    original: &str,
    text: &str,
    slide: &Slide,
    assigned: &HashMap<u32, u32>,
) -> Option<String> {
    let file = read_timing(original.as_bytes()).unwrap_or_default();
    let (mut gone, paragraphs) = dead_ids(original, slide);
    let edited = !same_as_file(&slide.animation, &file);
    if edited && slide.animation_lock.is_none() {
        // The effects were edited and the timing can be taken apart: the
        // main sequence is put together again from them (effects of gone
        // shapes and stale paragraph effects are left out there).
        let own: HashSet<std::sync::Arc<str>> = file
            .iter()
            .flat_map(|s| s.effects.iter())
            .filter_map(|e| e.xml.clone())
            .collect();
        let input = super::anim::Input {
            slide,
            assigned,
            file: &own,
        };
        if let Some(new) = super::anim::rebuild(text, &input) {
            return Some(prune_timing(&new, &gone, &HashSet::new(), false).unwrap_or(new));
        }
    }
    let all = slide.animation.is_empty() && !file.is_empty();
    if edited {
        // Animations taken away here: those of shapes whose effects are not
        // in the model any more.
        for step in &file {
            for effect in &step.effects {
                if !slide
                    .animation
                    .iter()
                    .any(|s| s.effects.iter().any(|e| e.shape == effect.shape))
                {
                    gone.insert(effect.shape);
                }
            }
        }
    }
    if gone.is_empty() && paragraphs.is_empty() && !all {
        return None;
    }
    prune_timing(text, &gone, &paragraphs, all)
}

/// The `p:timing` element of the text without what names a shape in `gone`
/// (or, for paragraph effects, in `paragraphs`), or all of it.
fn prune_timing(
    text: &str,
    gone: &HashSet<u32>,
    paragraphs: &HashSet<u32>,
    all: bool,
) -> Option<String> {
    let root = root_span(text)?;
    let timing = spans_in(text, &root)
        .into_iter()
        .find(|c| c.name == "timing")?;
    if all {
        return Some(format!("{}{}", &text[..timing.start], &text[timing.end..]));
    }
    let element = &text[timing.start..timing.end];
    let new = match prune_element(element, gone, paragraphs) {
        Pruned::Same => return None,
        Pruned::Changed(new) => new,
        Pruned::Remove => String::new(),
    };
    Some(format!(
        "{}{new}{}",
        &text[..timing.start],
        &text[timing.end..]
    ))
}

enum Pruned {
    Same,
    Changed(String),
    Remove,
}

/// The targets of an element: shape id and whether it is a paragraph range.
fn targets(element: &str) -> Vec<(u32, bool)> {
    find_all(element, "spTgt")
        .iter()
        .filter_map(|s| {
            let target = &element[s.start..s.end];
            let id = attribute(target, "spid")?.parse().ok()?;
            Some((id, !find_all(target, "pRg").is_empty()))
        })
        .collect()
}

fn names_dead(element: &str, gone: &HashSet<u32>, paragraphs: &HashSet<u32>) -> bool {
    targets(element)
        .iter()
        .any(|(id, range)| gone.contains(id) || (*range && paragraphs.contains(id)))
}

/// Whether every target of an effect is dead (and it has some).
fn effect_dead(element: &str, gone: &HashSet<u32>, paragraphs: &HashSet<u32>) -> bool {
    let all = targets(element);
    !all.is_empty()
        && all
            .iter()
            .all(|(id, range)| gone.contains(id) || (*range && paragraphs.contains(id)))
}

/// Child `name` of the element at `parent`, in `text`.
fn child_named(text: &str, parent: &Span, name: &str) -> Option<Span> {
    spans_in(text, parent).into_iter().find(|c| c.name == name)
}

fn prune_element(timing: &str, gone: &HashSet<u32>, paragraphs: &HashSet<u32>) -> Pruned {
    let whole = Span {
        name: "timing".into(),
        start: 0,
        end: timing.len(),
    };
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let list = child_named(timing, &whole, "tnLst");
    let root_list = list
        .as_ref()
        .and_then(|l| child_named(timing, l, "par"))
        .and_then(|p| child_named(timing, &p, "cTn"))
        .and_then(|c| child_named(timing, &c, "childTnLst"));
    let mut sequences_left = 0;
    if let Some(root_list) = &root_list {
        for seq in spans_in(timing, root_list)
            .into_iter()
            .filter(|c| c.name == "seq")
        {
            let seq_text = &timing[seq.start..seq.end];
            let main = child_named(timing, &seq, "cTn").is_some_and(|c| {
                attribute(&timing[c.start..c.end], "nodeType").as_deref() == Some("mainSeq")
            });
            if main {
                match prune_main(timing, &seq, gone, paragraphs) {
                    Pruned::Same => sequences_left += 1,
                    Pruned::Changed(new) => {
                        sequences_left += 1;
                        edits.push((seq.start, seq.end, new));
                    }
                    Pruned::Remove => edits.push((seq.start, seq.end, String::new())),
                }
            } else if names_dead(seq_text, gone, paragraphs) {
                // An interactive sequence that starts from, or plays on, a
                // shape that is gone.
                edits.push((seq.start, seq.end, String::new()));
            } else {
                sequences_left += 1;
            }
        }
        let others = spans_in(timing, root_list)
            .iter()
            .filter(|c| c.name != "seq")
            .count();
        if sequences_left == 0 && others == 0 && !edits.is_empty() {
            return Pruned::Remove;
        }
    }
    // The build list: entries for shapes that are gone.
    if let Some(builds) = child_named(timing, &whole, "bldLst") {
        let kids = spans_in(timing, &builds);
        let dead: Vec<&Span> = kids
            .iter()
            .filter(|k| {
                attribute(&timing[k.start..k.end], "spid")
                    .and_then(|v| v.parse::<u32>().ok())
                    .is_some_and(|id| gone.contains(&id))
            })
            .collect();
        if !dead.is_empty() {
            if dead.len() == kids.len() {
                edits.push((builds.start, builds.end, String::new()));
            } else {
                for k in dead {
                    edits.push((k.start, k.end, String::new()));
                }
            }
        }
    }
    if edits.is_empty() {
        // Nothing of it was named, unless something odd is: then all of it
        // goes.
        return if names_dead(timing, gone, &HashSet::new()) {
            Pruned::Remove
        } else {
            Pruned::Same
        };
    }
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut out = timing.to_owned();
    for (start, end, new) in edits {
        out.replace_range(start..end, &new);
    }
    // Whatever still names a shape that is gone: the tree as a whole goes.
    if names_dead(&out, gone, &HashSet::new()) {
        return Pruned::Remove;
    }
    Pruned::Changed(out)
}

/// The main sequence: effects of dead shapes cut out.
fn prune_main(text: &str, seq: &Span, gone: &HashSet<u32>, paragraphs: &HashSet<u32>) -> Pruned {
    let Some(clicks) =
        child_named(text, seq, "cTn").and_then(|c| child_named(text, &c, "childTnLst"))
    else {
        return Pruned::Same;
    };
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    let click_pars: Vec<Span> = spans_in(text, &clicks)
        .into_iter()
        .filter(|c| c.name == "par")
        .collect();
    let mut clicks_left = 0usize;
    for click in &click_pars {
        let Some(list) =
            child_named(text, click, "cTn").and_then(|c| child_named(text, &c, "childTnLst"))
        else {
            clicks_left += 1;
            continue;
        };
        let groups: Vec<Span> = spans_in(text, &list)
            .into_iter()
            .filter(|c| c.name == "par")
            .collect();
        // Every effect of the step: (span, dead).
        let mut all_effects: Vec<(Span, Span, bool)> = Vec::new();
        let mut group_info: Vec<(usize, usize)> = Vec::new();
        for (g, group) in groups.iter().enumerate() {
            let Some(group_list) =
                child_named(text, group, "cTn").and_then(|c| child_named(text, &c, "childTnLst"))
            else {
                continue;
            };
            let first = all_effects.len();
            for effect in spans_in(text, &group_list)
                .into_iter()
                .filter(|c| c.name == "par")
            {
                let dead = effect_dead(&text[effect.start..effect.end], gone, paragraphs);
                all_effects.push((effect, groups[g].clone(), dead));
            }
            group_info.push((first, all_effects.len()));
        }
        if all_effects.is_empty() || !all_effects.iter().any(|e| e.2) {
            clicks_left += 1;
            continue;
        }
        if all_effects.iter().all(|e| e.2) {
            edits.push((click.start, click.end, String::new()));
            continue;
        }
        clicks_left += 1;
        let mut removed_groups: Vec<usize> = Vec::new();
        for (g, (from, to)) in group_info.iter().enumerate() {
            let slice = &all_effects[*from..*to];
            if slice.is_empty() {
                continue;
            }
            if slice.iter().all(|e| e.2) {
                removed_groups.push(g);
                edits.push((groups[g].start, groups[g].end, String::new()));
            } else {
                for (effect, _, dead) in slice {
                    if *dead {
                        edits.push((effect.start, effect.end, String::new()));
                    }
                }
            }
        }
        // The click that started the step is gone: the first effect left
        // starts it.
        let first_was_click = child_named(text, &all_effects[0].0, "cTn").is_some_and(|c| {
            attribute(&text[c.start..c.end], "nodeType").as_deref() == Some("clickEffect")
        });
        if first_was_click
            && all_effects[0].2
            && let Some((effect, _, _)) = all_effects.iter().find(|e| !e.2)
            && let Some(ctn) = child_named(text, effect, "cTn")
        {
            let tag = &text[ctn.start..ctn.end];
            if attribute(tag, "nodeType").as_deref() != Some("clickEffect") {
                // The start tag only; the effect's children are not touched.
                let (open, _) = inner(tag);
                let new_tag = set_attribute(&tag[..open], "nodeType", "clickEffect");
                edits.push((ctn.start, ctn.start + open, new_tag));
            }
        }
    }
    if edits.is_empty() {
        return Pruned::Same;
    }
    if clicks_left == 0 && !click_pars.is_empty() {
        return Pruned::Remove;
    }
    // Edits are nested in at most this way: a removed element holds none of
    // the others.
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut out = text[seq.start..seq.end].to_owned();
    for (start, end, new) in edits {
        out.replace_range(start - seq.start..end - seq.start, &new);
    }
    Pruned::Changed(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use aster_slides::Direction;

    /// A step with one emphasis effect whose colour behaviour has `colour`.
    fn coloured(colour: aster_slides::behave::Colour) -> Vec<Step> {
        use aster_slides::behave::{Attr, Behaviour, BehaviourKind, Timing};
        use aster_slides::{Effect, EffectClass};
        vec![Step {
            effects: vec![Effect {
                shape: 5,
                class: EffectClass::Emphasis,
                behaviours: vec![Behaviour {
                    timing: Timing::default(),
                    kind: BehaviourKind::Colour {
                        attr: Attr::TextColour,
                        from: None,
                        to: Some(colour),
                        by: None,
                    },
                }],
                ..Default::default()
            }],
            auto: false,
        }]
    }

    #[test]
    fn a_theme_colour_resolved_at_reading_is_not_an_edit() {
        use aster_slides::behave::Colour;
        let file = coloured(Colour::Scheme("hlink".into()));
        let model = coloured(Colour::Rgb([0, 0, 255]));
        assert!(same_as_file(&model, &file));
        // An RGB colour of the file is compared as it is.
        assert!(!same_as_file(
            &coloured(Colour::Rgb([1, 2, 3])),
            &coloured(Colour::Rgb([0, 0, 255]))
        ));
        // A different number of effects is an edit.
        assert!(!same_as_file(&[], &file));
    }

    const P: &str = "xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"";

    fn slide_with(extra: &str) -> String {
        format!(
            "<p:sld {P}><p:cSld><p:spTree/></p:cSld><p:clrMapOvr><a:masterClrMapping xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"/></p:clrMapOvr>{extra}</p:sld>"
        )
    }

    fn effect(id: u32, node: &str, spid: u32) -> String {
        format!(
            "<p:par><p:cTn id=\"{id}\" presetID=\"10\" presetClass=\"entr\" presetSubtype=\"0\" fill=\"hold\" nodeType=\"{node}\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst><p:set><p:cBhvr><p:cTn id=\"{}\" dur=\"1\" fill=\"hold\"/><p:tgtEl><p:spTgt spid=\"{spid}\"/></p:tgtEl></p:cBhvr></p:set></p:childTnLst></p:cTn></p:par>",
            id + 1
        )
    }

    fn group(id: u32, effects: &str) -> String {
        format!(
            "<p:par><p:cTn id=\"{id}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>{effects}</p:childTnLst></p:cTn></p:par>"
        )
    }

    fn click(id: u32, groups: &str) -> String {
        format!(
            "<p:par><p:cTn id=\"{id}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"indefinite\"/></p:stCondLst><p:childTnLst>{groups}</p:childTnLst></p:cTn></p:par>"
        )
    }

    fn timing(steps: &str, builds: &str) -> String {
        format!(
            "<p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" restart=\"never\" nodeType=\"tmRoot\"><p:childTnLst><p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst>{steps}</p:childTnLst></p:cTn><p:prevCondLst><p:cond evt=\"onPrev\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:prevCondLst></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst>{builds}</p:timing>"
        )
    }

    fn set(ids: &[u32]) -> HashSet<u32> {
        ids.iter().copied().collect()
    }

    #[test]
    fn effects_of_a_gone_shape_are_cut_out_with_what_they_empty() {
        let steps = format!(
            "{}{}",
            click(3, &group(4, &effect(5, "clickEffect", 7))),
            click(
                10,
                &format!(
                    "{}{}",
                    group(11, &effect(12, "clickEffect", 8)),
                    group(
                        15,
                        &format!(
                            "{}{}",
                            effect(16, "withEffect", 7),
                            effect(19, "withEffect", 9)
                        )
                    )
                )
            )
        );
        let xml = slide_with(&timing(
            &steps,
            "<p:bldLst><p:bldP spid=\"7\" grpId=\"0\"/><p:bldP spid=\"8\" grpId=\"0\"/></p:bldLst>",
        ));
        let new = prune_timing(&xml, &set(&[7]), &set(&[]), false).unwrap();
        assert!(!new.contains("spid=\"7\""), "{new}");
        assert!(new.contains("spid=\"8\"") && new.contains("spid=\"9\""));
        // The first click step went; the second has its click effect and
        // the other follower.
        assert_eq!(new.matches("clickEffect").count(), 1);
        assert_eq!(read_timing(new.as_bytes()).unwrap().len(), 1);
        assert!(new.contains("<p:prevCondLst>"));
        // The build list lost its entry for 7 only.
        assert!(new.contains("<p:bldP spid=\"8\""));

        // Everything gone: the timing goes.
        let none = prune_timing(&xml, &set(&[7, 8, 9]), &set(&[]), false).unwrap();
        assert!(!none.contains("timing"), "{none}");
        assert!(none.ends_with("</p:clrMapOvr></p:sld>"));
    }

    #[test]
    fn the_follower_becomes_the_click_when_the_click_effect_goes() {
        let steps = click(
            3,
            &group(
                4,
                &format!(
                    "{}{}",
                    effect(5, "clickEffect", 7),
                    effect(8, "withEffect", 9)
                ),
            ),
        );
        let xml = slide_with(&timing(&steps, ""));
        let new = prune_timing(&xml, &set(&[7]), &set(&[]), false).unwrap();
        assert!(new.contains("nodeType=\"clickEffect\""), "{new}");
        assert!(!new.contains("withEffect"));
        let steps = read_timing(new.as_bytes()).unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].effects[0].shape, 9);
    }

    #[test]
    fn nothing_changes_when_no_shape_named_is_gone() {
        let xml = slide_with(&timing(
            &click(3, &group(4, &effect(5, "clickEffect", 7))),
            "",
        ));
        assert!(prune_timing(&xml, &set(&[99]), &set(&[]), false).is_none());
    }

    #[test]
    fn paragraph_effects_go_when_the_paragraphs_changed() {
        let one = effect(5, "clickEffect", 7).replace(
            "<p:spTgt spid=\"7\"/>",
            "<p:spTgt spid=\"7\"><p:txEl><p:pRg st=\"0\" end=\"0\"/></p:txEl></p:spTgt>",
        );
        let xml = slide_with(&timing(
            &format!(
                "{}{}",
                click(3, &group(4, &one)),
                click(10, &group(11, &effect(12, "clickEffect", 7)))
            ),
            "",
        ));
        let new = prune_timing(&xml, &set(&[]), &set(&[7]), false).unwrap();
        assert_eq!(read_timing(new.as_bytes()).unwrap().len(), 1);
        assert!(!new.contains("pRg"));
    }

    #[test]
    fn an_interactive_sequence_on_a_gone_shape_is_removed() {
        let xml = slide_with(
            "<p:timing><p:tnLst><p:par><p:cTn id=\"1\" nodeType=\"tmRoot\"><p:childTnLst><p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"2\" nodeType=\"mainSeq\"><p:childTnLst/></p:cTn></p:seq><p:seq concurrent=\"1\"><p:cTn id=\"20\" nodeType=\"interactiveSeq\"><p:stCondLst><p:cond evt=\"onClick\"><p:tgtEl><p:spTgt spid=\"7\"/></p:tgtEl></p:cond></p:stCondLst><p:childTnLst/></p:cTn></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>",
        );
        let new = prune_timing(&xml, &set(&[7]), &set(&[]), false).unwrap();
        assert!(!new.contains("spid"), "{new}");
    }

    #[test]
    fn transitions_are_edited_in_place_or_written_in_the_right_form() {
        let t = Transition {
            kind: TransitionKind::Push,
            direction: Some(Direction::Up),
            ..Transition::new(TransitionKind::Push)
        };
        let xml = slide_with("");
        let with = with_transition(&xml, &Some(t.clone())).unwrap();
        // After clrMapOvr, classic, no alternate content for a classic speed.
        assert!(
            with.contains(
                "</p:clrMapOvr><p:transition spd=\"med\"><p:push dir=\"u\"/></p:transition></p:sld>"
            ),
            "{with}"
        );
        assert_eq!(read_transition(with.as_bytes()).unwrap().unwrap(), t);
        assert!(with_transition(&with, &Some(t.clone())).is_none());

        // A change of the advance settings edits the attribute.
        let mut timed = t.clone();
        timed.on_click = false;
        timed.after_ms = Some(2500);
        let new = with_transition(&with, &Some(timed.clone())).unwrap();
        assert!(new.contains("advClick=\"0\" advTm=\"2500\""), "{new}");
        assert!(new.contains("<p:push dir=\"u\"/>"));
        assert_eq!(read_transition(new.as_bytes()).unwrap().unwrap(), timed);

        // A p14 kind is written with a classic fade for older programs.
        let mut vortex = Transition::new(TransitionKind::Vortex);
        vortex.duration_ms = 2000;
        vortex.direction = Some(Direction::Right);
        let new = with_transition(&with, &Some(vortex.clone())).unwrap();
        assert!(new.contains("<mc:AlternateContent"), "{new}");
        assert!(new.contains("Requires=\"p14\""));
        assert!(new.contains("<p14:vortex dir=\"r\"/>"));
        assert!(new.contains("<mc:Fallback><p:transition spd=\"slow\"><p:fade/>"));
        assert!(!new.contains("<p:push"));
        assert_eq!(read_transition(new.as_bytes()).unwrap().unwrap(), vortex);

        // Only the duration of that one changes: the alternate content stays.
        let mut longer = vortex.clone();
        longer.duration_ms = 3000;
        let longer_xml = with_transition(&new, &Some(longer.clone())).unwrap();
        assert!(longer_xml.contains("p14:dur=\"3000\""), "{longer_xml}");
        assert!(longer_xml.contains("<p14:vortex dir=\"r\"/>"));

        // And back to none: the whole wrapper goes.
        let none = with_transition(&longer_xml, &None).unwrap();
        assert_eq!(none, xml);
    }

    #[test]
    fn every_known_kind_written_reads_back_the_same() {
        for kind in TransitionKind::KNOWN.iter().filter(|k| k.writable()) {
            let dirs: Vec<Option<Direction>> = if kind.directions().is_empty() {
                vec![None]
            } else {
                kind.directions().iter().map(|d| Some(*d)).collect()
            };
            for direction in dirs {
                for ms in [500, 700] {
                    let t = Transition {
                        kind: kind.clone(),
                        direction,
                        through_black: kind.has_through_black(),
                        duration_ms: ms,
                        on_click: true,
                        after_ms: Some(1000),
                    };
                    let xml = transition_xml(&t, "p:");
                    let doc = slide_with(&xml);
                    let back = read_transition(doc.as_bytes()).unwrap().unwrap();
                    assert_eq!(back, t, "{xml}");
                }
            }
        }
    }
}
