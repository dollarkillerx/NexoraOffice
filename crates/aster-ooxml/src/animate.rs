//! Making and patching animation effects as XML.
//!
//! An effect is the node of the main sequence PowerPoint writes for it: a
//! `p:par` holding a `p:cTn` with `presetID`, `presetClass`,
//! `presetSubtype` and `nodeType` and, inside, the behaviours that make the
//! preset (`p:set`, `p:anim`, `p:animEffect`, `p:animScale`, `p:animMotion`,
//! `p:animClr`). The XML of a preset is fixed by PowerPoint, not by the
//! schema: [`effect_xml`] writes the presets of
//! [`aster_slides::animate::CATALOGUE`] the way real files have them (the
//! element order, attribute spelling and the formulas `#ppt_x` and the like
//! were taken from effects PowerPoint wrote; the tests compare the
//! structure of what is written with such effects).
//!
//! A made effect is then **read with the reader that reads files**
//! ([`make_effect`]): what an effect made here is and what the same effect
//! read back from the saved file is are the same value, and whatever the
//! reader learns of an effect's behaviours is in new effects without more
//! work. The effect keeps its XML ([`Effect::xml`]); edits of one effect
//! (start, delay, duration, shape) patch that XML and read it again
//! ([`set_start`] and the others), and saving writes the XML (see
//! `pptx_save/anim.rs`).
//!
//! The XML is written with the prefixes `p:` and `a:`; saving adapts them to
//! the part's. Ids inside it (`p:cTn id`) start at 1 and are numbered again
//! when the effect is put in a slide's timing. It has no `grpId`: saving
//! gives one to the effects of autoshapes, with the entry of the build list
//! that goes with it.

use std::sync::Arc;

use aster_slides::animate::{
    MAX_DELAY_MS, MAX_EFFECT_MS, MIN_EFFECT_MS, NewEffect, Preset, clamp_share,
};
use aster_slides::{Effect, EffectClass, Start};

use crate::pptx::show::read_effect_xml;
use crate::xml_edit::{attribute, children, find_all, inner, prefix_of, set_attribute};

/// The effect `new` describes, made by writing its XML and reading it. A
/// preset the catalogue cannot write gives `None`.
pub fn make_effect(new: &NewEffect) -> Option<Effect> {
    let xml = effect_xml(new)?;
    let mut effect = read_effect_xml(&xml)?;
    // The effect's own delay is the delay it was given; `delay_ms` is set
    // when the slide's effects are timed.
    effect.delay_ms = effect.own_delay_ms;
    Some(effect)
}

/// The XML of the effect node for `new`; `None` for a preset it cannot
/// write.
pub fn effect_xml(new: &NewEffect) -> Option<String> {
    let preset = new.preset;
    let subtype = new.subtype_used();
    let duration = new.duration_used();
    let mut ids = Ids(1);
    let class = match preset.class {
        EffectClass::Entrance => "entr",
        EffectClass::Exit => "exit",
        EffectClass::Emphasis => "emph",
        EffectClass::Path => "path",
        EffectClass::Other => return None,
    };
    let node = match new.start {
        Start::OnClick => "clickEffect",
        Start::WithPrevious => "withEffect",
        Start::AfterPrevious => "afterEffect",
    };
    let own = ids.next();
    let target = target_xml(new.shape, new.paragraphs);
    let body = behaviours(new, subtype, duration, &mut ids, &target)?;
    let mut extra = String::new();
    // Attributes some presets carry on the effect's own node.
    match (preset.class, preset.preset) {
        (EffectClass::Entrance, 49) => extra.push_str(" decel=\"100000\""),
        (EffectClass::Path, _) => extra.push_str(" accel=\"50000\" decel=\"50000\""),
        _ => {}
    }
    let delay = new.delay_ms.min(MAX_DELAY_MS);
    Some(format!(
        "<p:par><p:cTn id=\"{own}\" presetID=\"{}\" presetClass=\"{class}\" presetSubtype=\"{subtype}\"{extra} fill=\"hold\" nodeType=\"{node}\"><p:stCondLst><p:cond delay=\"{delay}\"/></p:stCondLst><p:childTnLst>{body}</p:childTnLst></p:cTn></p:par>",
        preset.preset
    ))
}

struct Ids(u32);

impl Ids {
    fn next(&mut self) -> u32 {
        let id = self.0;
        self.0 += 1;
        id
    }
}

/// `p:tgtEl` content: the shape, or the paragraphs of it.
fn target_xml(shape: u32, paragraphs: Option<(u32, u32)>) -> String {
    match paragraphs {
        Some((first, last)) => format!(
            "<p:spTgt spid=\"{shape}\"><p:txEl><p:pRg st=\"{first}\" end=\"{last}\"/></p:txEl></p:spTgt>"
        ),
        None => format!("<p:spTgt spid=\"{shape}\"/>"),
    }
}

/// `p:cBhvr` of a behaviour: its time node, target and the attributes it
/// changes.
fn cbhvr(
    ids: &mut Ids,
    target: &str,
    time: &str,
    start: Option<u32>,
    attrs: &[&str],
    additive: bool,
) -> String {
    let id = ids.next();
    let cond = start
        .map(|d| format!("<p:stCondLst><p:cond delay=\"{d}\"/></p:stCondLst>"))
        .unwrap_or_default();
    let node = if cond.is_empty() {
        format!("<p:cTn id=\"{id}\" {time}/>")
    } else {
        format!("<p:cTn id=\"{id}\" {time}>{cond}</p:cTn>")
    };
    let names: String = attrs
        .iter()
        .map(|a| format!("<p:attrName>{a}</p:attrName>"))
        .collect();
    let names = if names.is_empty() {
        String::new()
    } else {
        format!("<p:attrNameLst>{names}</p:attrNameLst>")
    };
    let add = if additive { " additive=\"base\"" } else { "" };
    format!("<p:cBhvr{add}>{node}<p:tgtEl>{target}</p:tgtEl>{names}</p:cBhvr>")
}

/// The `p:set` that makes the shape visible (at the start) or hidden (at
/// `delay`).
fn set_visibility(ids: &mut Ids, target: &str, visible: bool, delay: u32) -> String {
    let b = cbhvr(
        ids,
        target,
        "dur=\"1\" fill=\"hold\"",
        Some(delay),
        &["style.visibility"],
        false,
    );
    let value = if visible { "visible" } else { "hidden" };
    format!("<p:set>{b}<p:to><p:strVal val=\"{value}\"/></p:to></p:set>")
}

fn anim_effect(ids: &mut Ids, target: &str, filter: &str, transition: &str, dur: u32) -> String {
    let b = cbhvr(ids, target, &format!("dur=\"{dur}\""), None, &[], false);
    format!("<p:animEffect transition=\"{transition}\" filter=\"{filter}\">{b}</p:animEffect>")
}

/// A value of `p:tav`: a number or a formula.
fn val(v: &str) -> String {
    if v.parse::<f64>().is_ok() {
        format!("<p:val><p:fltVal val=\"{v}\"/></p:val>")
    } else {
        format!("<p:val><p:strVal val=\"{v}\"/></p:val>")
    }
}

/// A `p:anim` from one value to another over the effect's time.
fn anim(
    ids: &mut Ids,
    target: &str,
    attr: &str,
    from: &str,
    to: &str,
    dur: u32,
    add: bool,
) -> String {
    let b = cbhvr(
        ids,
        target,
        &format!("dur=\"{dur}\" fill=\"hold\""),
        None,
        &[attr],
        add,
    );
    format!(
        "<p:anim calcmode=\"lin\" valueType=\"num\">{b}<p:tavLst><p:tav tm=\"0\">{}</p:tav><p:tav tm=\"100000\">{}</p:tav></p:tavLst></p:anim>",
        val(from),
        val(to)
    )
}

/// The behaviours of a preset.
fn behaviours(
    new: &NewEffect,
    subtype: u32,
    dur: u32,
    ids: &mut Ids,
    target: &str,
) -> Option<String> {
    let preset = new.preset;
    let t = target;
    let mut out = String::new();
    match (preset.class, preset.preset) {
        (EffectClass::Entrance, 1) => out.push_str(&set_visibility(ids, t, true, 0)),
        (EffectClass::Entrance, 10) => {
            out.push_str(&set_visibility(ids, t, true, 0));
            out.push_str(&anim_effect(ids, t, "fade", "in", dur));
        }
        (EffectClass::Entrance, 2) => {
            // Fly in: from outside the slide along one axis.
            let (from_x, from_y) = match subtype {
                1 => ("#ppt_x", "0-#ppt_h/2"),
                2 => ("1+#ppt_w/2", "#ppt_y"),
                8 => ("0-#ppt_w/2", "#ppt_y"),
                _ => ("#ppt_x", "1+#ppt_h/2"),
            };
            out.push_str(&set_visibility(ids, t, true, 0));
            out.push_str(&anim(ids, t, "ppt_x", from_x, "#ppt_x", dur, true));
            out.push_str(&anim(ids, t, "ppt_y", from_y, "#ppt_y", dur, true));
        }
        (EffectClass::Entrance, 22) => {
            let word = match subtype {
                1 => "up",
                2 => "right",
                8 => "left",
                _ => "down",
            };
            out.push_str(&set_visibility(ids, t, true, 0));
            out.push_str(&anim_effect(ids, t, &format!("wipe({word})"), "in", dur));
        }
        (EffectClass::Entrance, 3) => {
            let word = if subtype == 5 {
                "vertical"
            } else {
                "horizontal"
            };
            out.push_str(&set_visibility(ids, t, true, 0));
            out.push_str(&anim_effect(ids, t, &format!("blinds({word})"), "in", dur));
        }
        (EffectClass::Entrance, 12) => {
            let word = match subtype {
                2 => "fromRight",
                4 => "fromBottom",
                8 => "fromLeft",
                _ => "fromTop",
            };
            out.push_str(&set_visibility(ids, t, true, 0));
            out.push_str(&anim_effect(ids, t, &format!("slide({word})"), "in", dur));
        }
        (EffectClass::Entrance, 17) => {
            out.push_str(&set_visibility(ids, t, true, 0));
            out.push_str(&anim(ids, t, "ppt_w", "0", "#ppt_w", dur, false));
            out.push_str(&anim(ids, t, "ppt_h", "#ppt_h", "#ppt_h", dur, false));
        }
        (EffectClass::Entrance, 53) => {
            out.push_str(&set_visibility(ids, t, true, 0));
            out.push_str(&anim(ids, t, "ppt_w", "0", "#ppt_w", dur, false));
            out.push_str(&anim(ids, t, "ppt_h", "0", "#ppt_h", dur, false));
            out.push_str(&anim_effect(ids, t, "fade", "in", dur));
        }
        (EffectClass::Entrance, 49) => {
            out.push_str(&set_visibility(ids, t, true, 0));
            out.push_str(&anim(ids, t, "ppt_w", "0", "#ppt_w", dur, false));
            out.push_str(&anim(ids, t, "ppt_h", "0", "#ppt_h", dur, false));
            out.push_str(&anim(ids, t, "style.rotation", "360", "0", dur, false));
            out.push_str(&anim_effect(ids, t, "fade", "in", dur));
        }
        (EffectClass::Entrance, id @ (42 | 47)) => {
            let from = if id == 42 { "#ppt_y+.1" } else { "#ppt_y-.1" };
            out.push_str(&set_visibility(ids, t, true, 0));
            out.push_str(&anim_effect(ids, t, "fade", "in", dur));
            out.push_str(&anim(ids, t, "ppt_x", "#ppt_x", "#ppt_x", dur, false));
            out.push_str(&anim(ids, t, "ppt_y", from, "#ppt_y", dur, false));
        }
        (EffectClass::Exit, 1) => out.push_str(&set_visibility(ids, t, false, 0)),
        (EffectClass::Exit, 10) => {
            out.push_str(&anim_effect(ids, t, "fade", "out", dur));
            out.push_str(&set_visibility(ids, t, false, dur.saturating_sub(1)));
        }
        (EffectClass::Exit, 16) => {
            out.push_str(&anim_effect(ids, t, "barn(inVertical)", "out", dur));
            out.push_str(&set_visibility(ids, t, false, dur.saturating_sub(1)));
        }
        (EffectClass::Emphasis, 6) => {
            let percent = new.options.scale.clamp(5, 1000) * 1000;
            let b = cbhvr(
                ids,
                t,
                &format!("dur=\"{dur}\" fill=\"hold\""),
                None,
                &[],
                false,
            );
            out.push_str(&format!(
                "<p:animScale>{b}<p:by x=\"{percent}\" y=\"{percent}\"/></p:animScale>"
            ));
        }
        (EffectClass::Emphasis, 1) => {
            let [r, g, bl] = new.options.color;
            let time = format!("dur=\"{dur}\" fill=\"hold\"");
            let b = cbhvr(ids, t, &time, None, &["fillcolor"], false);
            out.push_str(&format!(
                "<p:animClr clrSpc=\"rgb\" dir=\"cw\">{b}<p:to><a:srgbClr val=\"{r:02X}{g:02X}{bl:02X}\"/></p:to></p:animClr>"
            ));
            for (attr, value) in [("fill.type", "solid"), ("fill.on", "true")] {
                let b = cbhvr(ids, t, &time, None, &[attr], false);
                out.push_str(&format!(
                    "<p:set>{b}<p:to><p:strVal val=\"{value}\"/></p:to></p:set>"
                ));
            }
        }
        (EffectClass::Path, 0) => {
            let end = new.options.path.get(1).copied().unwrap_or((0.0, 0.0));
            let (x, y) = (clamp_share(end.0), clamp_share(end.1));
            let b = cbhvr(
                ids,
                t,
                &format!("dur=\"{dur}\" fill=\"hold\""),
                None,
                &["ppt_x", "ppt_y"],
                false,
            );
            out.push_str(&format!(
                "<p:animMotion origin=\"layout\" path=\"M 0 0 L {} {} E\" pathEditMode=\"relative\" rAng=\"0\" ptsTypes=\"AA\">{b}<p:rCtr x=\"{}\" y=\"{}\"/></p:animMotion>",
                number(x),
                number(y),
                (x / 2.0 * 1000.0).round() as i64,
                (y / 2.0 * 1000.0).round() as i64
            ));
        }
        _ => return None,
    }
    Some(out)
}

/// A number of a path as PowerPoint writes them: up to five decimals.
fn number(v: f64) -> String {
    let text = format!("{v:.5}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text.is_empty() || text == "-0" {
        "0".to_owned()
    } else {
        text.to_owned()
    }
}

// --- Patching ---

/// The effect read again from its patched XML: the shape, paragraphs and
/// the like come from the XML, the time `delay_ms` is the own delay (the
/// slide's `retime` works out the rest).
fn reread(effect: &mut Effect, xml: String) -> bool {
    let Some(mut new) = read_effect_xml(&xml) else {
        return false;
    };
    new.delay_ms = new.own_delay_ms;
    *effect = new;
    true
}

fn xml_of(effect: &Effect) -> Option<&str> {
    effect.xml.as_deref()
}

/// The span of the effect's own `p:cTn` in its XML.
fn own_ctn(xml: &str) -> Option<(usize, usize)> {
    let span = find_all(xml, "cTn").into_iter().next()?;
    Some((span.start, span.end))
}

/// Make the effect start on a click, with or after the one before. Only the
/// `nodeType` of its node changes.
pub fn set_start(effect: &mut Effect, start: Start) -> bool {
    let Some(xml) = xml_of(effect) else {
        return false;
    };
    let Some((from, _)) = own_ctn(xml) else {
        return false;
    };
    let tag_end = xml[from..].find('>').map_or(xml.len(), |i| from + i + 1);
    let word = match start {
        Start::OnClick => "clickEffect",
        Start::WithPrevious => "withEffect",
        Start::AfterPrevious => "afterEffect",
    };
    let tag = set_attribute(&xml[from..tag_end], "nodeType", word);
    let new = format!("{}{tag}{}", &xml[..from], &xml[tag_end..]);
    reread(effect, new)
}

/// Set the delay of the effect itself, in milliseconds (clamped to an
/// hour): its first start condition with a time, or one made for it.
pub fn set_own_delay(effect: &mut Effect, ms: u32) -> bool {
    let Some(xml) = xml_of(effect) else {
        return false;
    };
    let ms = ms.min(MAX_DELAY_MS);
    let Some((from, to)) = own_ctn(xml) else {
        return false;
    };
    let element = &xml[from..to];
    let kids = children(element);
    let (open, _) = inner(element);
    let conds = kids.iter().find(|k| k.name == "stCondLst");
    let patched = match conds {
        Some(list) => {
            let list_text = &element[list.start..list.end];
            let cond = children(list_text).into_iter().find(|c| {
                attribute(&list_text[c.start..c.end], "delay")
                    .is_some_and(|d| d.trim().parse::<u32>().is_ok())
            });
            match cond {
                Some(cond) => {
                    let tag =
                        set_attribute(&list_text[cond.start..cond.end], "delay", &ms.to_string());
                    let list_new = format!(
                        "{}{tag}{}",
                        &list_text[..cond.start],
                        &list_text[cond.end..]
                    );
                    format!(
                        "{}{list_new}{}",
                        &element[..list.start],
                        &element[list.end..]
                    )
                }
                None => {
                    let prefix = prefix_of(element);
                    let (lo, _) = inner(list_text);
                    let add = format!("<{prefix}cond delay=\"{ms}\"/>");
                    let list_new = format!("{}{add}{}", &list_text[..lo], &list_text[lo..]);
                    format!(
                        "{}{list_new}{}",
                        &element[..list.start],
                        &element[list.end..]
                    )
                }
            }
        }
        None => {
            let prefix = prefix_of(element);
            let add =
                format!("<{prefix}stCondLst><{prefix}cond delay=\"{ms}\"/></{prefix}stCondLst>");
            format!("{}{add}{}", &element[..open], &element[open..])
        }
    };
    let new = format!("{}{patched}{}", &xml[..from], &xml[to..]);
    reread(effect, new)
}

/// Set how long the effect plays, in milliseconds (10 to 600 000): every
/// time inside it is scaled the same way (a time one short of its length, as
/// the "hide at the end" of an exit has, stays one short). `false` for an
/// effect that plays for no time or that has no XML.
pub fn set_duration(effect: &mut Effect, ms: u32) -> bool {
    let Some(xml) = xml_of(effect) else {
        return false;
    };
    let old = effect.duration_ms;
    if old <= 1 {
        return false;
    }
    let new_ms = ms.clamp(MIN_EFFECT_MS, MAX_EFFECT_MS);
    let Some((from, to)) = own_ctn(xml) else {
        return false;
    };
    // Everything after the effect's own start tag and its own start
    // conditions is the inside: the behaviours' nodes.
    let element = &xml[from..to];
    let kids = children(element);
    let Some(list) = kids.iter().find(|k| k.name == "childTnLst") else {
        return false;
    };
    let inside = &element[list.start..list.end];
    let scaled = scale_times(inside, old, new_ms);
    let new = format!(
        "{}{}{scaled}{}{}",
        &xml[..from],
        &element[..list.start],
        &element[list.end..],
        &xml[to..]
    );
    reread(effect, new)
}

/// `scale_times` of the text of an element: the `dur` of every `p:cTn` and
/// the numeric `delay` of every `p:cond` that has no event.
fn scale_times(text: &str, old: u32, new: u32) -> String {
    let scale = |v: u32| -> u32 {
        if v == old {
            new
        } else if v + 1 == old {
            new.saturating_sub(1)
        } else {
            (f64::from(v) * f64::from(new) / f64::from(old)).round() as u32
        }
    };
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for span in find_all(text, "cTn") {
        let tag_end = text[span.start..]
            .find('>')
            .map_or(span.end, |i| span.start + i + 1);
        let tag = &text[span.start..tag_end];
        if let Some(d) = attribute(tag, "dur").and_then(|d| d.trim().parse::<u32>().ok())
            && d > 1
        {
            edits.push((
                span.start,
                tag_end,
                set_attribute(tag, "dur", &scale(d).to_string()),
            ));
        }
    }
    for span in find_all(text, "cond") {
        let tag_end = text[span.start..]
            .find('>')
            .map_or(span.end, |i| span.start + i + 1);
        let tag = &text[span.start..tag_end];
        if attribute(tag, "evt").is_some() {
            continue;
        }
        if let Some(d) = attribute(tag, "delay").and_then(|d| d.trim().parse::<u32>().ok())
            && d > 0
        {
            edits.push((
                span.start,
                tag_end,
                set_attribute(tag, "delay", &scale(d).to_string()),
            ));
        }
    }
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut out = text.to_owned();
    for (start, end, new) in edits {
        out.replace_range(start..end, &new);
    }
    out
}

/// The effect `old` made into `preset` (with `subtype`, or the default):
/// for the same shape and paragraphs, starting the same way and after the
/// same delay, playing as long when both play for a time. Written new, so
/// what only the old one had (a colour, a path) is not kept; `old`'s
/// options are why a preset that takes some cannot be changed this way.
/// `None` when the catalogue cannot write the preset.
pub fn change_preset(
    old: &Effect,
    preset: &'static Preset,
    subtype: Option<u32>,
) -> Option<Effect> {
    let mut new = NewEffect::new(preset, old.shape);
    if let Some(subtype) = subtype {
        new.subtype = subtype;
    }
    new.start = old.start;
    new.delay_ms = old.own_delay_ms.min(MAX_DELAY_MS);
    new.paragraphs = old.paragraphs.filter(|_| preset.paragraphs);
    if !preset.instant() && old.duration_ms > 1 {
        new.duration_ms = Some(old.duration_ms);
    }
    make_effect(&new)
}

/// The same effect for another shape (the one effects call `shape`):
/// the `spid` of every target is replaced. The copy of an effect that
/// goes with a copy of its shape. `None` for an effect without XML.
pub fn retarget(effect: &Effect, shape: u32) -> Option<Effect> {
    let xml = xml_of(effect)?;
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for span in find_all(xml, "spTgt") {
        let tag_end = xml[span.start..]
            .find('>')
            .map_or(span.end, |i| span.start + i + 1);
        let tag = &xml[span.start..tag_end];
        edits.push((
            span.start,
            tag_end,
            set_attribute(tag, "spid", &shape.to_string()),
        ));
    }
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut out = xml.to_owned();
    for (start, end, new) in edits {
        out.replace_range(start..end, &new);
    }
    let mut copy = effect.clone();
    reread(&mut copy, out).then_some(copy)
}

/// The XML of an effect as a shared string, for tests and tools.
pub fn xml_arc(effect: &Effect) -> Option<Arc<str>> {
    effect.xml.clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use aster_slides::animate::{CATALOGUE, Options, by_key};

    fn new(key: &str) -> NewEffect {
        NewEffect::new(by_key(key).unwrap(), 7)
    }

    #[test]
    fn every_preset_and_subtype_reads_back_as_itself() {
        for preset in CATALOGUE {
            for sub in preset.subtypes {
                let mut n = NewEffect::new(preset, 7);
                n.subtype = sub.value;
                n.options = Options::line_to(0.2, -0.1);
                let effect = make_effect(&n).unwrap_or_else(|| panic!("{}", preset.key));
                assert_eq!(effect.class, preset.class, "{}", preset.key);
                assert_eq!(effect.preset, preset.preset);
                assert_eq!(effect.subtype, sub.value, "{}", preset.key);
                assert_eq!(effect.shape, 7);
                assert_eq!(effect.start, Start::OnClick);
                let want = if preset.instant() {
                    1
                } else {
                    preset.duration_ms
                };
                assert_eq!(effect.duration_ms, want, "{}", preset.key);
                assert!(effect.xml.is_some());
            }
        }
    }

    #[test]
    fn paragraphs_start_and_delay_are_written() {
        let mut n = new("fade");
        n.paragraphs = Some((2, 2));
        n.start = Start::AfterPrevious;
        n.delay_ms = 250;
        let effect = make_effect(&n).unwrap();
        assert_eq!(effect.paragraphs, Some((2, 2)));
        assert_eq!(effect.start, Start::AfterPrevious);
        assert_eq!(effect.own_delay_ms, 250);
        let xml = effect.xml.unwrap();
        assert!(xml.contains("<p:pRg st=\"2\" end=\"2\"/>"));
        assert!(xml.contains("nodeType=\"afterEffect\""));
    }

    #[test]
    fn the_path_is_written_as_powerpoint_writes_it() {
        let mut n = new("path");
        n.options = Options::line_to(0.25, -0.125);
        let xml = effect_xml(&n).unwrap();
        assert!(xml.contains("path=\"M 0 0 L 0.25 -0.125 E\""), "{xml}");
        assert!(xml.contains("<p:rCtr x=\"125\" y=\"-63\"/>"), "{xml}");
        assert!(xml.contains("presetID=\"0\" presetClass=\"path\""));
    }

    #[test]
    fn patches_read_back() {
        let mut e = make_effect(&new("fly-in")).unwrap();
        assert!(set_duration(&mut e, 1500));
        assert_eq!(e.duration_ms, 1500);
        assert_eq!(e.xml.as_deref().unwrap().matches("dur=\"1500\"").count(), 2);
        assert!(set_own_delay(&mut e, 300));
        assert_eq!(e.own_delay_ms, 300);
        assert!(set_start(&mut e, Start::WithPrevious));
        assert_eq!(e.start, Start::WithPrevious);
        assert_eq!(e.duration_ms, 1500);
        let t = retarget(&e, 99).unwrap();
        assert_eq!(t.shape, 99);
        assert_eq!(e.shape, 7);
        assert!(!t.xml.as_deref().unwrap().contains("spid=\"7\""));
        // The effect that hides at the end hides at the new end.
        let mut out = make_effect(&new("fade-out")).unwrap();
        assert!(set_duration(&mut out, 2000));
        assert!(out.xml.as_deref().unwrap().contains("delay=\"1999\""));
        assert_eq!(out.duration_ms, 2000);
        // No time to set for an effect that happens at once.
        let mut appear = make_effect(&new("appear")).unwrap();
        assert!(!set_duration(&mut appear, 500));
        // Clamped.
        assert!(set_duration(&mut out, 1));
        assert_eq!(out.duration_ms, MIN_EFFECT_MS);
    }
}
