//! What a slide does in a show: its transition (`p:transition`) and the click
//! steps of its main animation sequence (`p:timing`).
//!
//! Neither can fail a file: an element that does not parse, nests too deeply
//! or is too big reads as nothing. Interactive sequences (started by
//! clicking a shape) are not read; they only keep their bytes.

use std::sync::Arc;

use aster_slides::show::{MAX_DURATION_MS, speed_ms};
use aster_slides::{
    AnimationLock, Direction, Effect, EffectClass, Start, Step, Transition, TransitionKind,
};

use crate::error::Result;
use crate::xml::{Ev, Tag, XmlReader, each_child};

/// The part's transition, animation steps and whether the steps can be
/// edited (see [`AnimationLock`]).
pub(crate) fn read_slide(bytes: &[u8]) -> (Option<Transition>, Vec<Step>, Option<AnimationLock>) {
    let (steps, lock) = match read_animation(bytes) {
        Ok(read) => read,
        Err(_) => (Vec::new(), Some(AnimationLock::Unreadable)),
    };
    (read_transition(bytes).ok().flatten(), steps, lock)
}

// --- Transitions ---

/// The transition of a slide part. PowerPoint writes the kinds it added
/// later in an `mc:AlternateContent` with a classic transition to fall back
/// on: the choice's kind is taken when it is one this program knows, else
/// the fallback's.
pub(crate) fn read_transition(bytes: &[u8]) -> Result<Option<Transition>> {
    let mut reader = XmlReader::new(bytes, "slide");
    let mut found: Vec<Transition> = Vec::new();
    loop {
        match reader.next()? {
            Ev::Open(tag) if tag.is("spTree") => reader.skip()?,
            Ev::Open(tag) if tag.is("transition") => {
                found.push(one_transition(&mut reader, &tag)?);
                if found.len() >= 4 {
                    break;
                }
            }
            Ev::Eof => break,
            _ => {}
        }
    }
    let known = found
        .iter()
        .position(|t| !matches!(t.kind, TransitionKind::Other(_)))
        .unwrap_or(0);
    Ok(found.into_iter().nth(known))
}

/// After a `transition` open.
fn one_transition(reader: &mut XmlReader<'_>, tag: &Tag<'_>) -> Result<Transition> {
    let mut transition = Transition::new(TransitionKind::Cut);
    transition.duration_ms = tag
        .attr("dur")
        .and_then(|v| v.trim().parse::<u32>().ok())
        .map(|ms| ms.min(MAX_DURATION_MS))
        .unwrap_or_else(|| speed_ms(tag.attr("spd").as_deref().unwrap_or("fast")));
    transition.on_click = tag.attr_bool("advClick").unwrap_or(true);
    transition.after_ms = tag
        .attr_i64("advTm")
        .and_then(|ms| u32::try_from(ms).ok())
        .map(|ms| ms.min(24 * 3_600_000));
    let mut kind_seen = false;
    each_child(reader, |reader, child| {
        let name = String::from_utf8_lossy(child.local()).into_owned();
        if !kind_seen && !matches!(name.as_str(), "sndAc" | "extLst") {
            kind_seen = true;
            let kind = TransitionKind::from_name(&name);
            transition.through_black = child.attr_bool("thruBlk").unwrap_or(false);
            transition.direction = if kind == TransitionKind::Split {
                let (orient, dir) = (child.attr("orient"), child.attr("dir"));
                (orient.is_some() || dir.is_some())
                    .then(|| Direction::from_split_words(orient.as_deref(), dir.as_deref()))
            } else {
                child.attr("dir").and_then(|d| Direction::from_word(&d))
            };
            transition.kind = kind;
        }
        reader.skip()
    })?;
    Ok(transition)
}

// --- Animation ---

/// Deeper than any real animation tree.
const MAX_TREE_DEPTH: usize = 40;
/// More nodes than any real slide has (PowerPoint writes about ten per
/// effect).
const MAX_TREE_NODES: usize = 60_000;
const MAX_EFFECTS: usize = 5_000;
const MAX_DELAY_MS: u32 = 3_600_000;

/// The attributes of the animation tree that are kept. The second group
/// is what the behaviours of an effect need (see `behave.rs`).
const KEPT: &[&str] = &[
    "nodeType",
    "presetID",
    "presetClass",
    "presetSubtype",
    "delay",
    "dur",
    "spid",
    "st",
    "end",
    "evt",
    "accel",
    "decel",
    "autoRev",
    "repeatCount",
    "fill",
    "calcmode",
    "valueType",
    "tm",
    "fmla",
    "transition",
    "filter",
    "path",
    "origin",
    "by",
    "from",
    "to",
    "x",
    "y",
    "val",
    "clrSpc",
    "dir",
    "additive",
    "r",
    "g",
    "b",
    "h",
    "s",
    "l",
];

/// The animation tree as far as it is read: names, the kept attributes,
/// the text of `attrName` and the children.
pub(super) struct Node {
    pub(super) name: String,
    pub(super) attrs: Vec<(&'static str, String)>,
    pub(super) text: String,
    pub(super) kids: Vec<Node>,
    /// Where the element is in the part (bytes after any byte order mark).
    span: (usize, usize),
}

impl Node {
    pub(super) fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.as_str())
    }

    pub(super) fn kid(&self, name: &str) -> Option<&Node> {
        self.kids.iter().find(|k| k.name == name)
    }

    pub(super) fn number(&self, name: &str) -> Option<u32> {
        self.attr(name)?.trim().parse().ok()
    }
}

fn node(
    reader: &mut XmlReader<'_>,
    tag: &Tag<'_>,
    depth: usize,
    budget: &mut usize,
) -> Result<Option<Node>> {
    if depth > MAX_TREE_DEPTH || *budget == 0 {
        reader.skip()?;
        return Ok(None);
    }
    *budget -= 1;
    let start = reader.opened_at();
    let mut out = Node {
        name: String::from_utf8_lossy(tag.local()).into_owned(),
        attrs: KEPT
            .iter()
            .filter_map(|&name| Some((name, tag.attr(name)?)))
            .collect(),
        text: String::new(),
        kids: Vec::new(),
        span: (start, start),
    };
    if out.name == "attrName" {
        // The only text the tree keeps: which attribute a behaviour acts on.
        out.text = reader.text()?.chars().take(64).collect();
        return Ok(Some(out));
    }
    let mut too_big = false;
    each_child(reader, |reader, child| {
        match node(reader, &child, depth + 1, budget)? {
            Some(kid) => out.kids.push(kid),
            None => too_big = true,
        }
        Ok(())
    })?;
    out.span.1 = reader.position();
    Ok((!too_big).then_some(out))
}

/// The click steps of the main sequence of a slide part.
pub(crate) fn read_timing(bytes: &[u8]) -> Result<Vec<Step>> {
    Ok(read_animation(bytes)?.0)
}

/// The click steps of the main sequence of a slide part, and whether they
/// can be edited: the timing is built the way PowerPoint builds it (a main
/// sequence of click steps, of groups, of effects each for one shape) or
/// there is none (one can be made).
pub(crate) fn read_animation(bytes: &[u8]) -> Result<(Vec<Step>, Option<AnimationLock>)> {
    let mut reader = XmlReader::new(bytes, "slide");
    let body = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let mut depth = 0usize;
    loop {
        match reader.next()? {
            Ev::Open(tag) if tag.is("spTree") => reader.skip()?,
            // A timing that is not a child of the root (in an alternate
            // content, say) is not one the saver would find.
            Ev::Open(tag) if tag.is("timing") && depth != 1 => {
                reader.skip()?;
                return Ok((Vec::new(), Some(AnimationLock::Structure)));
            }
            Ev::Open(tag) if tag.is("timing") => {
                let mut budget = MAX_TREE_NODES;
                let Some(tree) = node(&mut reader, &tag, 0, &mut budget)? else {
                    return Ok((Vec::new(), Some(AnimationLock::Unreadable)));
                };
                return Ok(analyze(&tree, body));
            }
            Ev::Eof => return Ok((Vec::new(), None)),
            Ev::Open(_) => depth += 1,
            Ev::Close => depth = depth.saturating_sub(1),
            Ev::Text(_) => {}
        }
    }
}

/// The steps of a timing tree and the lock on editing them.
fn analyze(timing: &Node, body: &[u8]) -> (Vec<Step>, Option<AnimationLock>) {
    let (steps, count) = steps_of(timing, body);
    let lock = lock_of(timing, body, count);
    (steps, lock)
}

/// Why the effects of a timing tree cannot be edited, if they cannot: the
/// saver takes the main sequence apart in its three levels and puts it
/// together again, so it must have them, and every effect must be one
/// effect of one shape.
fn lock_of(timing: &Node, body: &[u8], effect_nodes: usize) -> Option<AnimationLock> {
    let Some(root) = timing
        .kid("tnLst")
        .and_then(|l| l.kid("par"))
        .and_then(|p| p.kid("cTn"))
    else {
        return Some(AnimationLock::Structure);
    };
    let mains: Vec<&Node> = root
        .kid("childTnLst")
        .into_iter()
        .flat_map(|l| &l.kids)
        .filter(|k| k.name == "seq")
        .filter(|seq| {
            seq.kid("cTn")
                .and_then(|c| c.attr("nodeType"))
                .is_some_and(|t| t == "mainSeq")
        })
        .collect();
    if mains.len() > 1 {
        return Some(AnimationLock::Structure);
    }
    let main = mains.first()?;
    let clicks = main
        .kid("cTn")
        .and_then(|c| c.kid("childTnLst"))
        .map(|l| l.kids.as_slice())
        .unwrap_or(&[]);
    let mut found = 0usize;
    for click in clicks {
        let ctn = click.kid("cTn").filter(|_| click.name == "par");
        let Some(ctn) = ctn else {
            return Some(AnimationLock::Structure);
        };
        // What starts a click step: a click, or the start of the slide.
        let conds = ctn
            .kid("stCondLst")
            .map(|l| l.kids.as_slice())
            .unwrap_or(&[]);
        if conds
            .iter()
            .any(|c| c.attr("delay") != Some("indefinite") && c.attr("evt") != Some("onBegin"))
        {
            return Some(AnimationLock::Structure);
        }
        let groups = ctn
            .kid("childTnLst")
            .map(|l| l.kids.as_slice())
            .unwrap_or(&[]);
        for group in groups {
            let gctn = group.kid("cTn").filter(|_| group.name == "par");
            let Some(gctn) = gctn else {
                return Some(AnimationLock::Structure);
            };
            let effects = gctn
                .kid("childTnLst")
                .map(|l| l.kids.as_slice())
                .unwrap_or(&[]);
            for effect in effects {
                if effect.name != "par" || effect.kid("cTn").is_none() {
                    return Some(AnimationLock::Structure);
                }
                let mut one = Vec::new();
                effects_of(effect, 0, body, &mut one);
                if one.len() != 1 {
                    return Some(AnimationLock::Effect);
                }
                found += 1;
            }
        }
    }
    // The effects counted when reading and here are the same ones.
    (found != effect_nodes).then_some(AnimationLock::Effect)
}

/// The effect of one effect node (`p:par`) written alone, as the saver
/// keeps it and edits make it: `None` when it is not one effect of one
/// shape.
pub(crate) fn read_effect_xml(xml: &str) -> Option<Effect> {
    let mut reader = XmlReader::new(xml.as_bytes(), "effect");
    let tag = loop {
        match reader.next().ok()? {
            Ev::Open(tag) if tag.is("par") => break tag,
            Ev::Eof => return None,
            _ => {}
        }
    };
    let mut budget = MAX_TREE_NODES;
    let tree = node(&mut reader, &tag, 0, &mut budget).ok()??;
    let mut out = Vec::new();
    effects_of(&tree, 0, xml.as_bytes(), &mut out);
    (out.len() == 1).then(|| out.remove(0))
}

fn steps_of(timing: &Node, body: &[u8]) -> (Vec<Step>, usize) {
    let mut steps = Vec::new();
    let mut effects = 0;
    let Some(root) = timing
        .kid("tnLst")
        .and_then(|l| l.kid("par"))
        .and_then(|p| p.kid("cTn"))
        .and_then(|c| c.kid("childTnLst"))
    else {
        return (steps, 0);
    };
    let main = root
        .kids
        .iter()
        .filter(|k| k.name == "seq")
        .find(|seq| {
            seq.kid("cTn")
                .and_then(|c| c.attr("nodeType"))
                .is_some_and(|t| t == "mainSeq")
        })
        .and_then(|seq| seq.kid("cTn"))
        .and_then(|c| c.kid("childTnLst"));
    for click in main.into_iter().flat_map(|l| &l.kids) {
        if click.name != "par" {
            continue;
        }
        if let Some(step) = click_step(click, body, &mut effects) {
            steps.push(step);
        }
        if effects >= MAX_EFFECTS {
            break;
        }
    }
    (steps, effects)
}

/// The delay of the node's first start condition that has a time.
fn start_delay(ctn: &Node) -> u32 {
    ctn.kid("stCondLst")
        .into_iter()
        .flat_map(|l| &l.kids)
        .find_map(|cond| cond.number("delay"))
        .unwrap_or(0)
        .min(MAX_DELAY_MS)
}

fn click_step(click: &Node, body: &[u8], count: &mut usize) -> Option<Step> {
    let ctn = click.kid("cTn")?;
    let auto = ctn
        .kid("stCondLst")
        .is_some_and(|l| l.kids.iter().any(|c| c.attr("evt") == Some("onBegin")));
    let mut step = Step {
        effects: Vec::new(),
        auto,
    };
    for group in ctn
        .kid("childTnLst")?
        .kids
        .iter()
        .filter(|k| k.name == "par")
    {
        let Some(group_ctn) = group.kid("cTn") else {
            continue;
        };
        let base = start_delay(group_ctn);
        for effect in group_ctn
            .kid("childTnLst")
            .into_iter()
            .flat_map(|l| &l.kids)
            .filter(|k| k.name == "par")
        {
            effects_of(effect, base, body, &mut step.effects);
            *count += 1;
        }
    }
    (!step.effects.is_empty()).then_some(step)
}

/// The effect(s) of one effect node: one for each shape (or range of
/// paragraphs) it targets.
fn effects_of(effect: &Node, base: u32, body: &[u8], out: &mut Vec<Effect>) {
    let Some(ctn) = effect.kid("cTn") else {
        return;
    };
    let kind = ctn.attr("nodeType");
    let class = match ctn.attr("presetClass") {
        Some("entr") => EffectClass::Entrance,
        Some("exit") => EffectClass::Exit,
        Some("emph") => EffectClass::Emphasis,
        Some("path") => EffectClass::Path,
        Some(_) => EffectClass::Other,
        None if matches!(kind, Some("clickEffect" | "withEffect" | "afterEffect")) => {
            EffectClass::Other
        }
        None => return,
    };
    let start = match kind {
        Some("clickEffect") => Start::OnClick,
        Some("afterEffect") => Start::AfterPrevious,
        _ => Start::WithPrevious,
    };
    let mut targets: Vec<(u32, Option<(u32, u32)>)> = Vec::new();
    let mut duration = 0u32;
    walk(ctn, &mut |n| {
        if n.name == "spTgt"
            && let Some(spid) = n.number("spid")
        {
            let range = n
                .kid("txEl")
                .and_then(|t| t.kid("pRg"))
                .and_then(|r| Some((r.number("st")?, r.number("end")?)));
            if !targets.contains(&(spid, range)) {
                targets.push((spid, range));
            }
        } else if n.name == "cTn"
            && let Some(dur) = n.number("dur")
        {
            duration = duration.max(dur.min(aster_slides::animate::MAX_EFFECT_MS));
        }
    });
    let own = start_delay(ctn);
    let delay = base.saturating_add(own).min(MAX_DELAY_MS);
    let from = effect.span.0.min(body.len());
    let to = effect.span.1.min(body.len()).max(from);
    let xml: Arc<str> = Arc::from(String::from_utf8_lossy(&body[from..to]).as_ref());
    let behaviours = super::behave::behaviours_of(ctn);
    // The effect lasts until its last behaviour is over.
    let played = behaviours
        .iter()
        .map(|b| b.timing.end_ms().min(u64::from(MAX_DURATION_MS)) as u32)
        .max()
        .unwrap_or(0);
    let duration = duration.max(played);
    for (shape, paragraphs) in targets {
        out.push(Effect {
            shape,
            paragraphs,
            class,
            preset: ctn.number("presetID").unwrap_or(0),
            subtype: ctn.number("presetSubtype").unwrap_or(0),
            start,
            delay_ms: delay,
            duration_ms: duration,
            own_delay_ms: own,
            xml: Some(xml.clone()),
            behaviours: behaviours.clone(),
        });
    }
}

fn walk(node: &Node, f: &mut impl FnMut(&Node)) {
    f(node);
    for kid in &node.kids {
        walk(kid, f);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: &str = "xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"";

    fn effect(id: u32, class: &str, node: &str, delay: u32, spid: u32) -> String {
        format!(
            "<p:par><p:cTn id=\"{id}\" presetID=\"10\" presetClass=\"{class}\" presetSubtype=\"0\" fill=\"hold\" nodeType=\"{node}\"><p:stCondLst><p:cond delay=\"{delay}\"/></p:stCondLst><p:childTnLst><p:set><p:cBhvr><p:cTn id=\"{}\" dur=\"1\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst></p:cTn><p:tgtEl><p:spTgt spid=\"{spid}\"/></p:tgtEl></p:cBhvr></p:set><p:animEffect transition=\"in\" filter=\"fade\"><p:cBhvr><p:cTn id=\"{}\" dur=\"500\"/><p:tgtEl><p:spTgt spid=\"{spid}\"/></p:tgtEl></p:cBhvr></p:animEffect></p:childTnLst></p:cTn></p:par>",
            id + 1,
            id + 2
        )
    }

    fn timing(steps: &str) -> String {
        format!(
            "<p:sld {P}><p:cSld><p:spTree/></p:cSld><p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" restart=\"never\" nodeType=\"tmRoot\"><p:childTnLst><p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst>{steps}</p:childTnLst></p:cTn></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst></p:timing></p:sld>"
        )
    }

    fn step(first: u32, effects: &str) -> String {
        format!(
            "<p:par><p:cTn id=\"{first}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"indefinite\"/></p:stCondLst><p:childTnLst><p:par><p:cTn id=\"{}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>{effects}</p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>",
            first + 1
        )
    }

    #[test]
    fn click_steps_with_following_effects() {
        let xml = timing(&format!(
            "{}{}",
            step(
                3,
                &format!(
                    "{}{}",
                    effect(5, "entr", "clickEffect", 0, 4),
                    effect(9, "entr", "withEffect", 200, 6)
                )
            ),
            step(20, &effect(22, "exit", "clickEffect", 0, 4))
        ));
        let steps = read_timing(xml.as_bytes()).unwrap();
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0].effects.len(), 2);
        assert_eq!(steps[0].effects[0].shape, 4);
        assert_eq!(steps[0].effects[0].start, Start::OnClick);
        assert_eq!(steps[0].effects[0].duration_ms, 500);
        assert_eq!(steps[0].effects[1].start, Start::WithPrevious);
        assert_eq!(steps[0].effects[1].delay_ms, 200);
        assert_eq!(steps[1].effects[0].class, EffectClass::Exit);
        assert!(!steps[0].auto);
    }

    #[test]
    fn a_paragraph_range_is_read() {
        let mut one = effect(5, "entr", "clickEffect", 0, 4);
        one = one.replace(
            "<p:spTgt spid=\"4\"/>",
            "<p:spTgt spid=\"4\"><p:txEl><p:pRg st=\"1\" end=\"2\"/></p:txEl></p:spTgt>",
        );
        let steps = read_timing(timing(&step(3, &one)).as_bytes()).unwrap();
        assert_eq!(steps[0].effects.len(), 1);
        assert_eq!(steps[0].effects[0].paragraphs, Some((1, 2)));
    }

    #[test]
    fn a_broken_or_absent_tree_reads_as_no_animation() {
        assert!(
            read_timing(format!("<p:sld {P}/>").as_bytes())
                .unwrap()
                .is_empty()
        );
        let broken = format!("<p:sld {P}><p:timing><p:tnLst><p:par><p:cTn");
        assert!(read_timing(broken.as_bytes()).is_err());
        assert!(read_slide(broken.as_bytes()).1.is_empty());
        // Nested far too deep.
        let deep = "<p:par><p:cTn>".repeat(200);
        let xml = format!("<p:sld {P}><p:timing>{deep}</p:timing></p:sld>");
        assert!(read_slide(xml.as_bytes()).1.is_empty());
    }

    #[test]
    fn transitions_classic_and_in_alternate_content() {
        let classic = format!(
            "<p:sld {P}><p:cSld><p:spTree/></p:cSld><p:transition spd=\"slow\" advClick=\"0\" advTm=\"3000\"><p:push dir=\"u\"/></p:transition></p:sld>"
        );
        let t = read_transition(classic.as_bytes()).unwrap().unwrap();
        assert_eq!(t.kind, TransitionKind::Push);
        assert_eq!(t.direction, Some(Direction::Up));
        assert_eq!(t.duration_ms, 1000);
        assert!(!t.on_click);
        assert_eq!(t.after_ms, Some(3000));

        let mc = format!(
            "<p:sld {P} xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" xmlns:p14=\"http://schemas.microsoft.com/office/powerpoint/2010/main\"><p:cSld><p:spTree/></p:cSld><mc:AlternateContent><mc:Choice Requires=\"p14\"><p:transition spd=\"slow\" p14:dur=\"2000\"><p14:vortex dir=\"r\"/></p:transition></mc:Choice><mc:Fallback><p:transition spd=\"slow\"><p:fade/></p:transition></mc:Fallback></mc:AlternateContent></p:sld>"
        );
        let t = read_transition(mc.as_bytes()).unwrap().unwrap();
        assert_eq!(t.kind, TransitionKind::Vortex);
        assert_eq!(t.direction, Some(Direction::Right));
        assert_eq!(t.duration_ms, 2000);

        // A kind we do not know: the fallback is used.
        let odd = mc.replace("p14:vortex", "p14:somethingnew");
        let t = read_transition(odd.as_bytes()).unwrap().unwrap();
        assert_eq!(t.kind, TransitionKind::Fade);

        let split = format!(
            "<p:sld {P}><p:transition><p:split orient=\"vert\" dir=\"in\"/></p:transition></p:sld>"
        );
        let t = read_transition(split.as_bytes()).unwrap().unwrap();
        assert_eq!(t.direction, Some(Direction::VerticalIn));
        assert_eq!(t.duration_ms, 500);
        assert!(
            read_transition(format!("<p:sld {P}/>").as_bytes())
                .unwrap()
                .is_none()
        );
    }
}
