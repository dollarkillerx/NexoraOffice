//! Pictures in the saver: the image, the crop and the colours of a picture.
//!
//! A picture read from the file keeps its `p:pic` element. What is written
//! again, and only when the model differs from how the picture was read
//! ([`aster_slides::ShapeSource::picture`]):
//!
//! - a changed crop: the `a:srcRect` of its `p:blipFill` (taken out when
//!   all four sides are 0; sides that are 0 are left out of it). The new
//!   frame that goes with a crop is the shape's `a:xfrm`, written by the
//!   general frame code;
//! - a replaced image: a new media part (one already written for the same
//!   bytes is reused) and a new relationship; `r:embed` of the same `a:blip`
//!   points at it. The shape's id, name, outline, link and everything else
//!   stay. The old relationship goes when nothing in the slide names it any
//!   more, and the old media part goes when no relationship of the package
//!   names it ([`drop_orphan_media`]). The newer effects of the old image
//!   (`a14:imgProps` in the blip's `a:extLst`) belong to it and are taken
//!   out; other extensions stay;
//! - changed colours: of the children of `a:blip` only those of the kind
//!   that changed (`a:alphaModFix`, `a:lum`, the recolouring `a:grayscl`,
//!   `a:biLevel` or `a:duotone`, `a:clrChange`) are taken out and written
//!   from the model, before `a:extLst`; every other child (`a:alphaBiLevel`,
//!   `a:hsl`, `a:tint`, the extensions ...) keeps its bytes.
//!
//! The image bytes of a picture are never encoded again.

use std::collections::BTreeSet;

use aster_slides::{PictureLook, Recolour, Shape, ShapeSource};

use super::{Context, Parts, REL, Rels, relative};
use crate::error::Result;
use crate::package::resolve;
use crate::xml_edit::{attribute, children, edit_children, find_all, inner, set_attribute};

/// Whether the picture differs from how it was read.
pub(super) fn changed(shape: &Shape, source: &ShapeSource) -> bool {
    match (&shape.picture, &source.picture) {
        (Some(now), Some(then)) => {
            !(std::sync::Arc::ptr_eq(&now.image, &then.image) || now.image == then.image)
                || now.crop != then.crop
                || now.look != then.look
        }
        _ => false,
    }
}

/// `element` (a `p:pic`) with the picture the model has.
pub(super) fn patch(
    element: &str,
    shape: &Shape,
    source: &ShapeSource,
    a: &str,
    context: &mut Context<'_>,
) -> Result<String> {
    let (Some(now), Some(then)) = (&shape.picture, &source.picture) else {
        return Ok(element.to_owned());
    };
    let Some(fill) = children(element).into_iter().find(|s| s.name == "blipFill") else {
        return Ok(element.to_owned());
    };
    let mut fill_xml = element[fill.start..fill.end].to_owned();
    let image_new = !(std::sync::Arc::ptr_eq(&now.image, &then.image) || now.image == then.image);
    if image_new || now.look != then.look {
        let Some(blip) = children(&fill_xml).into_iter().find(|s| s.name == "blip") else {
            return Ok(element.to_owned());
        };
        let mut blip_xml = fill_xml[blip.start..blip.end].to_owned();
        if image_new {
            let media = context
                .media
                .part_for(context.parts, context.types, &now.image);
            let rel = context
                .rels
                .add(&context.kinds.of("image"), &relative(context.part, &media));
            blip_xml = with_embed(&blip_xml, &rel);
            blip_xml = without_image_effects(&blip_xml);
        }
        if now.look != then.look {
            blip_xml = with_look(&blip_xml, &now.look, &then.look, a);
        }
        fill_xml.replace_range(blip.start..blip.end, &blip_xml);
    }
    if now.crop != then.crop {
        let src = crop_xml(now.crop, a);
        fill_xml = edit_children(
            &fill_xml,
            &["srcRect"],
            &src,
            &["tile", "stretch", "extLst"],
        );
    }
    Ok(format!(
        "{}{fill_xml}{}",
        &element[..fill.start],
        &element[fill.end..]
    ))
}

/// The `a:srcRect` of a crop (empty for none).
pub(super) fn crop_xml(crop: [f64; 4], a: &str) -> String {
    let mut out = String::new();
    for (name, share) in ["l", "t", "r", "b"].iter().zip(crop) {
        let value = (share.clamp(-1.0, 1.0) * 100_000.0).round() as i64;
        if value != 0 {
            out.push_str(&format!(" {name}=\"{value}\""));
        }
    }
    if out.is_empty() {
        out
    } else {
        format!("<{a}srcRect{out}/>")
    }
}

/// The children of `a:blip` that say how the colours are changed, in the
/// order of the schema's choice they are written in.
pub(super) fn look_xml(look: &PictureLook, a: &str) -> String {
    let mut out = String::new();
    out.push_str(&alpha_xml(look, a));
    out.push_str(&recolour_xml(look, a));
    out.push_str(&clear_xml(look, a));
    out.push_str(&lum_xml(look, a));
    out
}

fn alpha_xml(look: &PictureLook, a: &str) -> String {
    if look.transparency <= 0.0 {
        return String::new();
    }
    let amount = ((1.0 - f64::from(look.transparency)) * 100_000.0).round() as i64;
    format!("<{a}alphaModFix amt=\"{}\"/>", amount.clamp(0, 100_000))
}

fn lum_xml(look: &PictureLook, a: &str) -> String {
    let value = |v: f32| (f64::from(v) * 100_000.0).round() as i64;
    let (bright, contrast) = (value(look.brightness), value(look.contrast));
    if bright == 0 && contrast == 0 {
        return String::new();
    }
    let mut out = format!("<{a}lum");
    if bright != 0 {
        out.push_str(&format!(" bright=\"{bright}\""));
    }
    if contrast != 0 {
        out.push_str(&format!(" contrast=\"{contrast}\""));
    }
    out.push_str("/>");
    out
}

fn hex(color: [u8; 4]) -> String {
    format!("{:02X}{:02X}{:02X}", color[0], color[1], color[2])
}

fn recolour_xml(look: &PictureLook, a: &str) -> String {
    match look.recolour {
        Recolour::None => String::new(),
        Recolour::Grayscale => format!("<{a}grayscl/>"),
        Recolour::BlackAndWhite(threshold) => format!(
            "<{a}biLevel thresh=\"{}\"/>",
            (f64::from(threshold) * 100_000.0).round() as i64
        ),
        Recolour::Duotone(dark, light) => format!(
            "<{a}duotone><{a}srgbClr val=\"{}\"/><{a}srgbClr val=\"{}\"/></{a}duotone>",
            hex(dark),
            hex(light)
        ),
    }
}

fn clear_xml(look: &PictureLook, a: &str) -> String {
    match look.clear {
        Some(colour) => format!(
            "<{a}clrChange><{a}clrFrom><{a}srgbClr val=\"{c}\"/></{a}clrFrom><{a}clrTo><{a}srgbClr val=\"{c}\"><{a}alpha val=\"0\"/></{a}srgbClr></{a}clrTo></{a}clrChange>",
            c = hex(colour)
        ),
        None => String::new(),
    }
}

/// The blip with the kinds of colour children that differ between `now`
/// and `then` written from `now`.
fn with_look(blip: &str, now: &PictureLook, then: &PictureLook, a: &str) -> String {
    let mut remove: Vec<&str> = Vec::new();
    let mut insert = String::new();
    if now.transparency != then.transparency {
        remove.push("alphaModFix");
        insert.push_str(&alpha_xml(now, a));
    }
    if now.recolour != then.recolour {
        remove.extend(["grayscl", "biLevel", "duotone"]);
        insert.push_str(&recolour_xml(now, a));
    }
    if now.clear != then.clear {
        remove.push("clrChange");
        insert.push_str(&clear_xml(now, a));
    }
    if now.brightness != then.brightness || now.contrast != then.contrast {
        remove.push("lum");
        insert.push_str(&lum_xml(now, a));
    }
    edit_children(blip, &remove, &insert, &["extLst"])
}

/// The blip with `r:embed` (under the prefix the blip uses) set.
fn with_embed(blip: &str, rel: &str) -> String {
    let (open, _) = inner(blip);
    let tag = &blip[..open];
    let name = tag
        .find(":embed=")
        .map(|at| {
            let start = tag[..at]
                .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
                .map_or(0, |i| i + 1);
            tag[start..at + ":embed".len()].to_owned()
        })
        .or_else(|| attribute(blip, "embed").map(|_| "embed".to_owned()));
    match name {
        Some(name) => set_attribute(blip, &name, rel),
        None => {
            // No relationship attribute yet: declare the prefix here.
            let with_ns = set_attribute(blip, "xmlns:r", REL);
            set_attribute(&with_ns, "r:embed", rel)
        }
    }
}

/// The blip without the effects of its old image (`a14:imgProps`, which
/// refer to a part that belongs to the old picture). The extension list
/// goes when nothing else is in it.
fn without_image_effects(blip: &str) -> String {
    let Some(list) = children(blip).into_iter().find(|s| s.name == "extLst") else {
        return blip.to_owned();
    };
    let list_xml = &blip[list.start..list.end];
    let items = children(list_xml);
    let keep: Vec<&str> = items
        .iter()
        .map(|s| &list_xml[s.start..s.end])
        .filter(|xml| !xml.contains("imgProps"))
        .collect();
    if keep.len() == items.len() {
        return blip.to_owned();
    }
    let replacement = if keep.is_empty() {
        String::new()
    } else {
        let (open, close) = inner(list_xml);
        format!(
            "{}{}{}",
            &list_xml[..open],
            keep.concat(),
            &list_xml[close..]
        )
    };
    format!("{}{replacement}{}", &blip[..list.start], &blip[list.end..])
}

/// Take out of `rels` the image relationships that `old` (the part as it
/// was) named and `new` (the part as written) no longer does. The media
/// parts they pointed at are noted in `dropped`, for [`drop_orphan_media`].
pub(super) fn drop_unused_images(
    rels: &mut Rels,
    old: &str,
    new: &str,
    part: &str,
    dropped: &mut BTreeSet<String>,
) {
    let (was, is) = (referenced(old), referenced(new));
    let gone: Vec<(String, String)> = find_all(&rels.text, "Relationship")
        .iter()
        .filter_map(|span| {
            let xml = &rels.text[span.start..span.end];
            let kind = attribute(xml, "Type")?;
            let id = attribute(xml, "Id")?;
            if !kind.ends_with("/image")
                || attribute(xml, "TargetMode").is_some_and(|m| m.eq_ignore_ascii_case("External"))
                || !was.contains(&id)
                || is.contains(&id)
            {
                return None;
            }
            Some((id, resolve(part, &attribute(xml, "Target")?)))
        })
        .collect();
    for (id, target) in gone {
        rels.remove_id(&id);
        dropped.insert(target);
    }
}

/// The relationship ids a part names in attributes.
fn referenced(xml: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut at = 0;
    while let Some(found) = xml[at..].find("=\"rId") {
        let start = at + found + 2;
        let Some(end) = xml[start..].find('"') else {
            break;
        };
        out.insert(xml[start..start + end].to_owned());
        at = start + end;
    }
    out
}

/// Remove the media parts in `dropped` that no relationship of the package
/// points at any more.
pub(super) fn drop_orphan_media(parts: &mut Parts, dropped: &BTreeSet<String>) {
    let candidates: Vec<&String> = dropped
        .iter()
        .filter(|name| name.starts_with("ppt/media/") && parts.has(name))
        .collect();
    if candidates.is_empty() {
        return;
    }
    let names: BTreeSet<String> = parts
        .package
        .part_names()
        .into_iter()
        .chain(parts.added.iter().map(|(n, _)| n.clone()))
        .filter(|n| n.ends_with(".rels") && parts.has(n))
        .collect();
    let mut used: BTreeSet<String> = BTreeSet::new();
    for name in &names {
        let Ok(bytes) = parts.get(name) else { continue };
        let text = String::from_utf8_lossy(&bytes).into_owned();
        // `ppt/slides/_rels/slide1.xml.rels` belongs to `ppt/slides/slide1.xml`.
        let source = match name.rsplit_once("/_rels/") {
            Some((dir, file)) => format!("{dir}/{}", file.trim_end_matches(".rels")),
            None => name
                .trim_start_matches("_rels/")
                .trim_end_matches(".rels")
                .to_owned(),
        };
        for span in find_all(&text, "Relationship") {
            let xml = &text[span.start..span.end];
            if attribute(xml, "TargetMode").is_some_and(|m| m.eq_ignore_ascii_case("External")) {
                continue;
            }
            if let Some(target) = attribute(xml, "Target") {
                used.insert(Parts::key(&resolve(&source, &target)));
            }
        }
    }
    let gone: Vec<String> = candidates
        .into_iter()
        .filter(|name| !used.contains(&Parts::key(name)))
        .cloned()
        .collect();
    for name in gone {
        parts.remove(&name);
    }
}
