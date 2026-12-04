//! What the saver writes for the deck as a whole: a slide's own background,
//! whether it hides the graphics of its layout (`showMasterSp`), the slide
//! size (`p:sldSz`) with the transforms of everything it moved, and the
//! switch that keeps the date, footer and slide number off title slides.
//!
//! Each returns `None` (or the same text) when nothing has to change, so
//! that a part that needs no edit keeps its bytes.
//!
//! - **Background.** The slide part's `p:bg` is the first child of
//!   `p:cSld`. Compared with the model (`Slide::background_own`) and what
//!   was read of the slide (`SlideSource::own_background`): if they differ
//!   the element is written again (a solid, gradient or picture fill) or, for a
//!   slide that goes back to its layout's background, taken out. Nothing
//!   else in the slide changes. A picture is a new media part (or one
//!   already written) with a relationship of the slide; the relationship
//!   and media part of a picture background that is replaced stay in the
//!   package, as those of a deleted picture shape do.
//! - **Hide background graphics.** The attribute `showMasterSp="0"` on the
//!   root element of the slide: set, or taken away.
//! - **Size.** `cx`, `cy` and `type` of `p:sldSz`. A size change also moved
//!   every frame: [`scaled_part`] rewrites, in a slide, layout or master
//!   part, the `off` and `ext` of the transform of each shape that stands
//!   directly in the shape tree (a group's own transform, not what is
//!   inside it, since children are placed in the group's own coordinates),
//!   and the `w` of each table column and `h` of each table row; nothing
//!   else in those parts changes.

use aster_slides::deck::SizeMap;
use aster_slides::{Fill, Slide};

use crate::error::Result;
use crate::xml_edit::{
    attribute, children, edit_children, find_all, prefix_of, remove_attribute, set_attribute,
};

use super::{Context, Parts, REL, relative};

/// Where the root element of a part starts.
fn root_start(xml: &str) -> Option<usize> {
    let mut at = 0;
    while let Some(found) = xml[at..].find('<') {
        let start = at + found;
        match xml.as_bytes().get(start + 1) {
            Some(b'?' | b'!') => {
                at = start + xml[start..].find('>').map_or(xml.len() - start, |i| i + 1);
            }
            Some(_) => return Some(start),
            None => return None,
        }
    }
    None
}

fn is_off(value: &str) -> bool {
    value == "0" || value.eq_ignore_ascii_case("false")
}

/// Whether a slide part says `showMasterSp="0"`.
pub(super) fn hides_graphics(xml: &str) -> bool {
    root_start(xml)
        .and_then(|start| attribute(&xml[start..], "showMasterSp"))
        .is_some_and(|v| is_off(&v))
}

/// The root element with `showMasterSp="0"` when `hide`, and without the
/// attribute when not and it said so; `None` when it already says so.
fn with_show_master(xml: &str, hide: bool) -> Option<String> {
    if hides_graphics(xml) == hide {
        return None;
    }
    let start = root_start(xml)?;
    let root = &xml[start..];
    let changed = if hide {
        set_attribute(root, "showMasterSp", "0")
    } else {
        remove_attribute(root, "showMasterSp")
    };
    Some(format!("{}{changed}", &xml[..start]))
}

/// A colour element of a fill (`a:srgbClr` with its alpha).
fn color_xml(color: [u8; 4], a: &str) -> String {
    let alpha = match color[3] {
        255 => String::new(),
        value => format!(
            "<{a}alpha val=\"{}\"/>",
            (f64::from(value) / 255.0 * 100_000.0).round() as i64
        ),
    };
    format!(
        "<{a}srgbClr val=\"{:02X}{:02X}{:02X}\">{alpha}</{a}srgbClr>",
        color[0], color[1], color[2]
    )
}

/// The fill element of a background; `None` for a fill that is not drawn.
fn fill_xml(fill: &Fill, a: &str, context: &mut Context<'_>) -> Option<String> {
    Some(match fill {
        Fill::Solid(color) => format!("<{a}solidFill>{}</{a}solidFill>", color_xml(*color, a)),
        Fill::Gradient(gradient) => super::look::gradient_xml(gradient, a),
        Fill::Picture(picture) => {
            let media = context
                .media
                .part_for(context.parts, context.types, &picture.image);
            let rel = context
                .rels
                .add(&context.kinds.of("image"), &relative(context.part, &media));
            format!(
                "<{a}blipFill dpi=\"0\" rotWithShape=\"1\"><{a}blip xmlns:r=\"{REL}\" r:embed=\"{rel}\"/><{a}srcRect/><{a}stretch><{a}fillRect/></{a}stretch></{a}blipFill>"
            )
        }
    })
}

/// The slide's own background element, written from the model.
fn background_xml(
    fill: &Option<Fill>,
    p: &str,
    a: &str,
    context: &mut Context<'_>,
) -> Option<String> {
    let inner = match fill {
        Some(fill) => fill_xml(fill, a, context)?,
        None => format!("<{a}noFill/>"),
    };
    Some(format!(
        "<{p}bg><{p}bgPr>{inner}<{a}effectLst/></{p}bgPr></{p}bg>"
    ))
}

/// The slide part with its own background and the hiding of the layout's
/// graphics as the model has them. `read` is the background as the part has
/// it (`None` for no `p:bg`).
pub(super) fn with_slide_deck(
    xml: &str,
    slide: &Slide,
    read: Option<&Option<Fill>>,
    context: &mut Context<'_>,
) -> Result<Option<String>> {
    let mut text = xml.to_owned();
    let mut changed = false;
    if let Some(new) = with_show_master(&text, slide.hide_background_graphics) {
        text = new;
        changed = true;
    }
    let wanted: Option<Option<Fill>> = slide.background_own.then(|| slide.background.clone());
    if wanted.as_ref() != read
        && let Some(span) = find_all(&text, "cSld").into_iter().next()
    {
        let element = text[span.start..span.end].to_owned();
        let p = prefix_of(&element);
        let a = super::drawing_prefix(&text);
        let bg = match &wanted {
            Some(fill) => background_xml(fill, &p, &a, context),
            None => Some(String::new()),
        };
        if let Some(bg) = bg {
            let new = edit_children(
                &element,
                &["bg"],
                &bg,
                &["spTree", "custDataLst", "controls", "extLst"],
            );
            if new != element {
                text.replace_range(span.start..span.end, &new);
                changed = true;
            }
        }
    }
    Ok(changed.then_some(text))
}

/// Every layout and master of the package with the frames of its shapes
/// moved and scaled by `map`.
pub(super) fn scale_templates(
    parts: &mut Parts,
    main_rels: &[crate::package::Relationship],
    map: &SizeMap,
) -> Result<()> {
    if map.is_identity() {
        return Ok(());
    }
    let mut names: Vec<String> = Vec::new();
    for master in main_rels.iter().filter(|r| r.kind == "slideMaster") {
        let Some(master) = &master.target else {
            continue;
        };
        names.push(master.clone());
        for layout in parts
            .package
            .relationships(master)
            .unwrap_or_default()
            .into_iter()
            .filter(|r| r.kind == "slideLayout")
        {
            names.extend(layout.target);
        }
    }
    names.sort();
    names.dedup();
    for name in names {
        if !parts.has(&name) {
            continue;
        }
        let (bom, text) = crate::xml_edit::text_of(&parts.get(&name)?);
        if let Some(new) = scaled_part(&text, map) {
            parts.put(&name, [bom.as_slice(), new.as_bytes()].concat());
        }
    }
    Ok(())
}

/// `sldSz` as the model says. The type is the one PowerPoint writes for
/// the sizes it names (4:3 and A4) and left out for any other.
pub(super) fn with_slide_size(pres: &str, size: (i64, i64)) -> Option<String> {
    let span = find_all(pres, "sldSz").into_iter().next()?;
    let element = &pres[span.start..span.end];
    let same = attribute(element, "cx").and_then(|v| v.parse::<i64>().ok()) == Some(size.0)
        && attribute(element, "cy").and_then(|v| v.parse::<i64>().ok()) == Some(size.1);
    if same {
        return None;
    }
    let mut new = set_attribute(element, "cx", &size.0.to_string());
    new = set_attribute(&new, "cy", &size.1.to_string());
    new = match size {
        (9_144_000, 6_858_000) => set_attribute(&new, "type", "screen4x3"),
        (10_692_130, 7_560_310) => set_attribute(&new, "type", "A4"),
        _ => remove_attribute(&new, "type"),
    };
    let mut out = pres.to_owned();
    out.replace_range(span.start..span.end, &new);
    Some(out)
}

/// `showSpecialPlsOnTitleSld` on the root element of `presentation.xml`.
pub(super) fn with_special_on_title(pres: &str, show: bool) -> Option<String> {
    let start = root_start(pres)?;
    let root = &pres[start..];
    let now = attribute(root, "showSpecialPlsOnTitleSld").is_none_or(|v| !is_off(&v));
    if now == show {
        return None;
    }
    let changed = if show {
        remove_attribute(root, "showSpecialPlsOnTitleSld")
    } else {
        set_attribute(root, "showSpecialPlsOnTitleSld", "0")
    };
    Some(format!("{}{changed}", &pres[..start]))
}

/// A slide, layout or master part with the frames of its shapes moved and
/// scaled by `map`; `None` when it has no shape tree or the map does
/// nothing.
pub(super) fn scaled_part(xml: &str, map: &SizeMap) -> Option<String> {
    if map.is_identity() {
        return None;
    }
    let framed = scaled_frames(xml, map);
    let texted = if map.scale != 1.0 {
        scaled_text(framed.as_deref().unwrap_or(xml), map.scale)
    } else {
        None
    };
    texted.or(framed)
}

/// The font sizes (`sz` of `rPr`, `endParaRPr` and `defRPr`: the runs, the
/// end marks and the list styles of the part, the master's text styles
/// among them) and the outline widths (`w` of `ln`) of a part scaled by
/// `scale`; `None` when it has none. Only those attributes change.
fn scaled_text(xml: &str, scale: f64) -> Option<String> {
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for (name, attribute_name, least, most) in [
        ("rPr", "sz", 100, 400_000),
        ("endParaRPr", "sz", 100, 400_000),
        ("defRPr", "sz", 100, 400_000),
        ("ln", "w", 0, 20_116_800),
    ] {
        for span in find_all(xml, name) {
            let tag = &xml[span.start..span.end];
            let open_end = tag.find('>').map_or(tag.len(), |i| i + 1);
            let open = &tag[..open_end];
            let Some(value) = attribute(open, attribute_name).and_then(|v| v.parse::<i64>().ok())
            else {
                continue;
            };
            let scaled = ((value as f64 * scale).round() as i64).clamp(least, most);
            if scaled != value {
                edits.push((
                    span.start,
                    span.start + open_end,
                    set_attribute(open, attribute_name, &scaled.to_string()),
                ));
            }
        }
    }
    if edits.is_empty() {
        return None;
    }
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut out = xml.to_owned();
    for (start, end, new) in edits {
        out.replace_range(start..end, &new);
    }
    Some(out)
}

/// `presentation.xml` with the sizes of its default text style (what text
/// with no other size comes from) scaled, when the slide size change scaled
/// the text.
pub(super) fn scaled_default_text(pres: &str, map: &SizeMap) -> Option<String> {
    if map.scale == 1.0 {
        return None;
    }
    let span = find_all(pres, "defaultTextStyle").into_iter().next()?;
    let new = scaled_text(&pres[span.start..span.end], map.scale)?;
    let mut out = pres.to_owned();
    out.replace_range(span.start..span.end, &new);
    Some(out)
}

fn scaled_frames(xml: &str, map: &SizeMap) -> Option<String> {
    let tree = find_all(xml, "spTree").into_iter().next()?;
    let element = &xml[tree.start..tree.end];
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for unit in children(element) {
        let abs = (tree.start + unit.start, tree.start + unit.end);
        scale_unit(xml, &unit.name, abs, map, &mut edits);
    }
    if edits.is_empty() {
        return None;
    }
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut out = xml.to_owned();
    for (start, end, new) in edits {
        out.replace_range(start..end, &new);
    }
    Some(out)
}

fn scale_unit(
    xml: &str,
    name: &str,
    (start, end): (usize, usize),
    map: &SizeMap,
    edits: &mut Vec<(usize, usize, String)>,
) {
    let element = &xml[start..end];
    match name {
        "sp" | "pic" | "cxnSp" | "grpSp" => {
            let props = if name == "grpSp" { "grpSpPr" } else { "spPr" };
            if let Some(holder) = children(element).into_iter().find(|c| c.name == props) {
                scale_in(xml, start + holder.start, start + holder.end, map, edits);
            }
        }
        "graphicFrame" => {
            scale_in(xml, start, end, map, edits);
            for (tag, attribute_name) in [("gridCol", "w"), ("tr", "h")] {
                for span in find_all(element, tag) {
                    let tag_text = &element[span.start..span.end];
                    if let Some(value) = attribute(tag_text, attribute_name)
                        .and_then(|v| v.parse::<i64>().ok())
                        .filter(|v| *v > 0)
                    {
                        let open_end = tag_text.find('>').map_or(tag_text.len(), |i| i + 1);
                        let new = set_attribute(
                            &tag_text[..open_end],
                            attribute_name,
                            &map.length(value).to_string(),
                        );
                        edits.push((start + span.start, start + span.start + open_end, new));
                    }
                }
            }
        }
        "AlternateContent" => {
            if let Some(choice) = children(element).into_iter().find(|c| c.name == "Choice") {
                let choice_start = start + choice.start;
                let choice_text = &xml[choice_start..start + choice.end];
                for child in children(choice_text) {
                    scale_unit(
                        xml,
                        &child.name,
                        (choice_start + child.start, choice_start + child.end),
                        map,
                        edits,
                    );
                }
            }
        }
        _ => {}
    }
}

/// Scale the `xfrm` that is a child of the element at `start..end`.
fn scale_in(
    xml: &str,
    start: usize,
    end: usize,
    map: &SizeMap,
    edits: &mut Vec<(usize, usize, String)>,
) {
    let holder = &xml[start..end];
    let Some(xfrm) = children(holder).into_iter().find(|c| c.name == "xfrm") else {
        return;
    };
    let xfrm_text = &holder[xfrm.start..xfrm.end];
    for child in children(xfrm_text) {
        let tag = &xfrm_text[child.start..child.end];
        let (first, second, position) = match child.name.as_str() {
            "off" => ("x", "y", true),
            "ext" => ("cx", "cy", false),
            _ => continue,
        };
        let (Some(a), Some(b)) = (
            attribute(tag, first).and_then(|v| v.parse::<i64>().ok()),
            attribute(tag, second).and_then(|v| v.parse::<i64>().ok()),
        ) else {
            continue;
        };
        let (a, b) = if position {
            (map.x(a), map.y(b))
        } else {
            (map.length(a), map.length(b))
        };
        let open_end = tag.find('>').map_or(tag.len(), |i| i + 1);
        let new = set_attribute(
            &set_attribute(&tag[..open_end], first, &a.to_string()),
            second,
            &b.to_string(),
        );
        let at = start + xfrm.start + child.start;
        edits.push((at, at + open_end, new));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_in_the_tree_are_scaled_and_groups_children_are_not() {
        let xml = r#"<p:sld xmlns:p="p" xmlns:a="a"><p:cSld><p:spTree><p:nvGrpSpPr/><p:grpSpPr/>
<p:sp><p:spPr><a:xfrm><a:off x="100" y="200"/><a:ext cx="1000" cy="400"/></a:xfrm></p:spPr></p:sp>
<p:grpSp><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="800" cy="800"/><a:chOff x="0" y="0"/><a:chExt cx="800" cy="800"/></a:xfrm></p:grpSpPr>
<p:sp><p:spPr><a:xfrm><a:off x="10" y="10"/><a:ext cx="100" cy="100"/></a:xfrm></p:spPr></p:sp></p:grpSp>
<p:graphicFrame><p:xfrm><a:off x="0" y="0"/><a:ext cx="500" cy="100"/></p:xfrm><a:graphic><a:graphicData><a:tbl><a:tblGrid><a:gridCol w="300"/><a:gridCol w="200"/></a:tblGrid><a:tr h="100"><a:tc/></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>
</p:spTree></p:cSld></p:sld>"#;
        let map = SizeMap {
            scale: 0.5,
            dx: 10.0,
            dy: 0.0,
        };
        let out = scaled_part(xml, &map).expect("changed");
        assert!(out.contains(r#"<a:off x="60" y="100"/><a:ext cx="500" cy="200"/>"#));
        assert!(out.contains(
            r#"<a:ext cx="400" cy="400"/><a:chOff x="0" y="0"/><a:chExt cx="800" cy="800"/>"#
        ));
        assert!(out.contains(r#"<a:off x="10" y="10"/><a:ext cx="100" cy="100"/>"#));
        assert!(out.contains(r#"<a:gridCol w="150"/><a:gridCol w="100"/>"#));
        assert!(out.contains(r#"<a:tr h="50">"#));
        assert!(scaled_part(xml, &SizeMap::default()).is_none());
    }

    #[test]
    fn the_size_the_attribute_and_the_flag() {
        let pres =
            r#"<p:presentation xmlns:p="p"><p:sldSz cx="12192000" cy="6858000"/></p:presentation>"#;
        assert!(with_slide_size(pres, (12_192_000, 6_858_000)).is_none());
        let out = with_slide_size(pres, (9_144_000, 6_858_000)).unwrap();
        assert!(out.contains(r#"cx="9144000""#) && out.contains(r#"type="screen4x3""#));
        let out = with_special_on_title(pres, false).unwrap();
        assert!(out.contains(r#"showSpecialPlsOnTitleSld="0""#));
        assert!(with_special_on_title(pres, true).is_none());
        let sld = r#"<?xml version="1.0"?><p:sld xmlns:p="p" showMasterSp="0"><p:cSld/></p:sld>"#;
        assert!(hides_graphics(sld));
        let shown = with_show_master(sld, false).unwrap();
        assert!(!shown.contains("showMasterSp"));
        assert!(with_show_master(sld, true).is_none());
    }

    #[test]
    fn sizes_and_line_widths_are_scaled_where_they_are_set_and_nowhere_else() {
        let xml = r#"<p:sld xmlns:p="p" xmlns:a="a"><a:r><a:rPr lang="en" sz="2000" b="1"/><a:t>x</a:t></a:r><a:r><a:rPr lang="en"/></a:r><a:endParaRPr sz="1800"/><a:lstStyle><a:lvl1pPr><a:defRPr sz="4400"/></a:lvl1pPr></a:lstStyle><a:ln w="12700"><a:solidFill/></a:ln><a:ln><a:noFill/></a:ln></p:sld>"#;
        let map = SizeMap {
            scale: 0.75,
            dx: 5.0,
            dy: 0.0,
        };
        let out = scaled_part(xml, &map).expect("changed");
        assert!(out.contains(r#"sz="1500" b="1""#));
        assert!(out.contains(r#"<a:endParaRPr sz="1350"/>"#));
        assert!(out.contains(r#"<a:defRPr sz="3300"/>"#));
        assert!(out.contains(r#"<a:ln w="9525">"#));
        assert!(out.contains(r#"<a:rPr lang="en"/>"#) && out.contains("<a:ln><a:noFill/>"));
        // Only the position moved: sizes stay (the "keep" mode).
        let keep = SizeMap {
            scale: 1.0,
            dx: 5.0,
            dy: 0.0,
        };
        assert!(scaled_part(xml, &keep).is_none());
        let pres = r#"<p:presentation xmlns:p="p" xmlns:a="a"><p:defaultTextStyle><a:lvl1pPr><a:defRPr sz="1800"/></a:lvl1pPr></p:defaultTextStyle></p:presentation>"#;
        assert!(
            scaled_default_text(pres, &map)
                .unwrap()
                .contains(r#"sz="1350""#)
        );
        assert!(scaled_default_text(pres, &keep).is_none());
    }
}
