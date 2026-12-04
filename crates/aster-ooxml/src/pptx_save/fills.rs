//! Fills of every kind and outer shadows, as the saver writes them over what
//! the file had.
//!
//! - **Gradients.** A gradient the user changed is written into the file's
//!   own `a:gradFill` where there was one: its attributes (`flip`, and
//!   `rotWithShape` unless that is what changed) and children other than the
//!   stops and the direction (`a:tileRect`, extensions) stay; the stops come
//!   in order of position; the direction is the file's `a:lin` or `a:path`
//!   with only the attributes that changed set (`ang`, `scaled`, `path`, the
//!   `a:fillToRect` of a path), or a new one when the kind changed. A stop
//!   keeps the colour element of the file (a scheme colour stays a scheme
//!   colour, with its adjustments) when its colour is one the fill had
//!   before, and only its `a:alpha` is set when that changed. Any other
//!   stop's colour is an `a:srgbClr`. A solid fill that becomes a gradient
//!   lends its colour element to the stop of the same colour.
//! - **Pictures.** A picture fill is a `a:blipFill` with the media part
//!   (written once for the same bytes), the relationship in the slide's
//!   relationships (the one a part already has for that part is reused) and
//!   the content type default for the extension. When only how the picture
//!   lies, its crop or its transparency changed, the file's own element is
//!   kept and only `a:stretch`/`a:tile`, `a:srcRect` or the `a:alphaModFix`
//!   of the blip is replaced. The relationship and media part of a picture
//!   that is replaced stay in the package, as those of a deleted picture do.
//! - **Shadows.** The outer shadow is the `a:outerShdw` in the shape's
//!   `a:effectLst`. Other effects of the list (glow, inner shadow, soft edge,
//!   reflection) keep their bytes; an `a:outerShdw` of the file is changed
//!   in its attributes that changed (and its colour as a gradient stop's),
//!   keeping `algn`, `sx`, `sy`, `kx`, `ky`; taking the shadow away removes
//!   only the `a:outerShdw`. A list left empty is written `<a:effectLst/>`
//!   when the shape's style has an effect reference (`a:effectRef` with an
//!   index above 0: the style's shadow must not show) and taken out
//!   otherwise. A shape with an `a:effectDag` (a freely built effect) is
//!   left as it is.

use std::sync::Arc;

use aster_slides::{
    Fill, Gradient, GradientPath, PictureFill, PictureMode, Rgba, Shadow, Slide, Tile,
};

use crate::xml_edit::{
    attribute, children, edit_children, find_all, qualified_name, set_attribute,
};

use super::look::{gradient_xml, hex, solid_fill, with_alpha};
use super::{Context, REL, relative};

fn same_image(a: &Arc<[u8]>, b: &Arc<[u8]>) -> bool {
    Arc::ptr_eq(a, b) || **a == **b
}

/// The relationship id the slide has for the media part at `target`.
fn existing_rel(text: &str, target: &str) -> Option<String> {
    find_all(text, "Relationship").into_iter().find_map(|span| {
        let element = &text[span.start..span.end];
        let is_image = attribute(element, "Type").is_some_and(|t| t.ends_with("/image"));
        (is_image && attribute(element, "Target").as_deref() == Some(target))
            .then(|| attribute(element, "Id"))
            .flatten()
    })
}

/// The relationship id for a picture in this slide part: the media part is
/// written (once for the same bytes) and the relationship made the first time
/// it is asked for.
pub(super) fn ensure_picture(context: &mut Context<'_>, image: &Arc<[u8]>) -> String {
    if let Some((_, id)) = context.pictures.iter().find(|(i, _)| same_image(i, image)) {
        return id.clone();
    }
    let media = context.media.part_for(context.parts, context.types, image);
    let target = relative(context.part, &media);
    let id = existing_rel(&context.rels.text, &target)
        .unwrap_or_else(|| context.rels.add(&context.kinds.of("image"), &target));
    context.pictures.push((image.clone(), id.clone()));
    id
}

fn picture_rel<'c>(context: &'c Context<'_>, image: &Arc<[u8]>) -> Option<&'c str> {
    context
        .pictures
        .iter()
        .find(|(i, _)| same_image(i, image))
        .map(|(_, id)| id.as_str())
}

/// Make the media parts and relationships of the picture fills the slide
/// needs written: those of new shapes, of fills that changed to another
/// picture, and of new or changed table cells. (The writers only look the
/// relationship up, so that they need no more than a shared context.)
pub(super) fn prepare(context: &mut Context<'_>) {
    let slide: &Slide = context.slide;
    for shape in slide.shapes.iter().filter(|s| !s.inherited) {
        if let Some(Fill::Picture(picture)) = &shape.fill {
            let then = shape.source.as_ref().and_then(|s| s.look.fill.as_ref());
            if !keeps_picture(then, picture) {
                ensure_picture(context, &picture.image);
            }
        }
        let Some(table) = &shape.table else { continue };
        for row in &table.rows {
            for cell in &row.cells {
                let Some(Some(Fill::Picture(picture))) = &cell.own_fill else {
                    continue;
                };
                let then = cell
                    .origin
                    .and_then(|(r, c)| {
                        let source = table.source.as_ref()?;
                        source.original.rows.get(r as usize)?.cells.get(c as usize)
                    })
                    .and_then(|was| was.own_fill.as_ref())
                    .and_then(|fill| fill.as_ref());
                if !keeps_picture(then, picture) {
                    ensure_picture(context, &picture.image);
                }
            }
        }
    }
}

/// Whether the element of the file for `then` is kept for `picture`: the
/// same bytes lie in it already.
fn keeps_picture(then: Option<&Fill>, picture: &PictureFill) -> bool {
    matches!(then, Some(Fill::Picture(was)) if same_image(&was.image, &picture.image))
}

// --- The fill element ---

/// The element for a fill (`a:noFill`, `a:solidFill`, `a:gradFill`,
/// `a:blipFill`). `old` is the element that holds the fill as the file had
/// it (a shape's `spPr`, a cell's `tcPr`) and `then` the model's fill as
/// read from it.
pub(super) fn fill_for(
    old: Option<&str>,
    then: Option<&Fill>,
    now: Option<&Fill>,
    a: &str,
    context: &Context<'_>,
) -> String {
    let in_old = |name: &str| {
        let parent = old?;
        children(parent)
            .into_iter()
            .find(|c| c.name == name)
            .map(|c| &parent[c.start..c.end])
    };
    match now {
        None => format!("<{a}noFill/>"),
        Some(Fill::Solid(color)) => solid_fill(a, *color),
        Some(Fill::Gradient(gradient)) => {
            let palette = match then {
                Some(Fill::Gradient(was)) => in_old("gradFill").and_then(|e| palette_of(e, was)),
                Some(Fill::Solid(was)) => in_old("solidFill").and_then(|e| solid_palette(e, *was)),
                _ => None,
            };
            let patchable = matches!(then, Some(Fill::Gradient(_)))
                .then(|| in_old("gradFill"))
                .flatten();
            gradient_for(patchable, then, gradient, palette, a)
        }
        Some(Fill::Picture(picture)) => {
            let old_picture = match (then, in_old("blipFill")) {
                (Some(Fill::Picture(was)), Some(element)) => Some((element, was)),
                _ => None,
            };
            picture_for(old_picture, picture, a, context)
        }
    }
}

// --- Gradients ---

/// What a stop of the file had: its position, its colour as the model reads
/// it and the colour element as the file writes it.
struct OldStop {
    position: f32,
    color: Rgba,
    element: String,
    used: bool,
}

/// The colour elements of the stops of a `a:gradFill` element, in the order
/// of the model's stops (the reader sorts them by position, keeping the
/// order of equal ones); `None` when they do not line up with the model.
fn palette_of(element: &str, was: &Gradient) -> Option<Vec<OldStop>> {
    let list = children(element).into_iter().find(|c| c.name == "gsLst")?;
    let list_xml = &element[list.start..list.end];
    let mut stops: Vec<(f64, String)> = Vec::new();
    for stop in children(list_xml).into_iter().filter(|c| c.name == "gs") {
        let xml = &list_xml[stop.start..stop.end];
        let position = attribute(xml, "pos")
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0)
            / 100_000.0;
        // A stop without a colour the reader knows is not in the model.
        let Some(colour) = children(xml)
            .into_iter()
            .find(|c| COLORS.contains(&c.name.as_str()))
        else {
            continue;
        };
        stops.push((
            position.clamp(0.0, 1.0),
            xml[colour.start..colour.end].to_owned(),
        ));
    }
    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    if stops.len() != was.stops.len() {
        return None;
    }
    Some(
        stops
            .into_iter()
            .zip(&was.stops)
            .map(|((_, element), (position, color))| OldStop {
                position: *position,
                color: *color,
                element,
                used: false,
            })
            .collect(),
    )
}

const COLORS: [&str; 6] = [
    "srgbClr",
    "schemeClr",
    "sysClr",
    "prstClr",
    "scrgbClr",
    "hslClr",
];

/// The colour element of a `a:solidFill` as a one-stop palette.
fn solid_palette(element: &str, was: Rgba) -> Option<Vec<OldStop>> {
    let colour = children(element)
        .into_iter()
        .find(|c| COLORS.contains(&c.name.as_str()))?;
    Some(vec![OldStop {
        position: 0.0,
        color: was,
        element: element[colour.start..colour.end].to_owned(),
        used: false,
    }])
}

fn position_units(position: f32) -> i64 {
    (f64::from(position.clamp(0.0, 1.0)) * 100_000.0).round() as i64
}

/// `a:gsLst` for the stops of `now`: a stop whose colour is one the palette
/// had keeps that colour element.
fn stops_xml(now: &Gradient, mut palette: Vec<OldStop>, a: &str) -> String {
    let mut out = format!("<{a}gsLst>");
    for (position, color) in &now.stops {
        let found = palette
            .iter()
            .position(|old| !old.used && old.color[..3] == color[..3] && old.position == *position)
            .or_else(|| {
                palette
                    .iter()
                    .position(|old| !old.used && old.color[..3] == color[..3])
            });
        let colour = match found {
            Some(i) => {
                palette[i].used = true;
                let old = &palette[i];
                if old.color[3] == color[3] {
                    old.element.clone()
                } else {
                    with_alpha(&old.element, color[3], a)
                }
            }
            None => {
                let alpha = match color[3] {
                    255 => String::new(),
                    value => format!(
                        "<{a}alpha val=\"{}\"/>",
                        (f64::from(value) / 255.0 * 100_000.0).round() as i64
                    ),
                };
                format!("<{a}srgbClr val=\"{}\">{alpha}</{a}srgbClr>", hex(*color))
            }
        };
        out.push_str(&format!(
            "<{a}gs pos=\"{}\">{colour}</{a}gs>",
            position_units(*position)
        ));
    }
    out.push_str(&format!("</{a}gsLst>"));
    out
}

fn path_name(path: GradientPath) -> &'static str {
    match path {
        GradientPath::Circle => "circle",
        GradientPath::Rect => "rect",
        GradientPath::Shape => "shape",
    }
}

fn angle_units(angle: f64) -> i64 {
    (angle.rem_euclid(360.0) * 60_000.0).round() as i64 % 21_600_000
}

fn focus_xml(focus: [f32; 4], a: &str) -> String {
    let [l, t, r, b] = focus.map(|share| (f64::from(share) * 100_000.0).round() as i64);
    format!("<{a}fillToRect l=\"{l}\" t=\"{t}\" r=\"{r}\" b=\"{b}\"/>")
}

/// The `a:lin` or `a:path` for `now`, made from the file's own (`old`: the
/// `a:gradFill`; `then`: the gradient as read) where there is one.
fn direction_xml(old: Option<(&str, &Gradient)>, now: &Gradient, a: &str) -> String {
    let find = |element: &str, name: &str| {
        children(element)
            .into_iter()
            .find(|c| c.name == name)
            .map(|c| element[c.start..c.end].to_owned())
    };
    match (now.path, old) {
        (None, Some((element, then))) => {
            if let Some(lin) = find(element, "lin") {
                if then.path.is_none() && then.angle == now.angle && then.scaled == now.scaled {
                    return lin;
                }
                let mut lin = lin;
                if then.path.is_some() || then.angle != now.angle {
                    lin = set_attribute(&lin, "ang", &angle_units(now.angle).to_string());
                }
                if then.path.is_some() || then.scaled != now.scaled {
                    lin = set_attribute(&lin, "scaled", if now.scaled { "1" } else { "0" });
                }
                return lin;
            }
        }
        (Some(path), Some((element, then))) => {
            if let Some(old_path) = find(element, "path") {
                if then.path == now.path && then.focus == now.focus {
                    return old_path;
                }
                let mut changed = old_path;
                if then.path != now.path {
                    changed = set_attribute(&changed, "path", path_name(path));
                }
                if then.path.is_none() || then.focus != now.focus {
                    changed =
                        edit_children(&changed, &["fillToRect"], &focus_xml(now.focus, a), &[]);
                }
                return changed;
            }
        }
        _ => {}
    }
    match now.path {
        Some(path) => format!(
            "<{a}path path=\"{}\">{}</{a}path>",
            path_name(path),
            focus_xml(now.focus, a)
        ),
        None => format!(
            "<{a}lin ang=\"{}\" scaled=\"{}\"/>",
            angle_units(now.angle),
            u8::from(now.scaled)
        ),
    }
}

/// `a:gradFill` for `now`. `old` is the file's own element for the gradient
/// `then` (kept as far as it goes: see the module's doc); `palette` the
/// colour elements the stops may take over.
fn gradient_for(
    old: Option<&str>,
    then: Option<&Fill>,
    now: &Gradient,
    palette: Option<Vec<OldStop>>,
    a: &str,
) -> String {
    if now.stops.len() < 2 {
        return gradient_xml(now, a);
    }
    let was = match then {
        Some(Fill::Gradient(was)) => Some(was),
        _ => None,
    };
    let stops = stops_xml(now, palette.unwrap_or_default(), a);
    match (old, was) {
        (Some(element), Some(was)) => {
            let direction = direction_xml(Some((element, was)), now, a);
            let mut out = element.to_owned();
            if was.rotate_with_shape != now.rotate_with_shape {
                out = set_attribute(
                    &out,
                    "rotWithShape",
                    if now.rotate_with_shape { "1" } else { "0" },
                );
            }
            edit_children(
                &out,
                &["gsLst", "lin", "path"],
                &format!("{stops}{direction}"),
                &["tileRect", "extLst"],
            )
        }
        _ => format!(
            "<{a}gradFill rotWithShape=\"{}\">{stops}{}</{a}gradFill>",
            u8::from(now.rotate_with_shape),
            direction_xml(None, now, a)
        ),
    }
}

// --- Pictures ---

fn alpha_xml(alpha: f32, a: &str) -> String {
    if alpha >= 1.0 {
        String::new()
    } else {
        format!(
            "<{a}alphaModFix amt=\"{}\"/>",
            (f64::from(alpha.max(0.0)) * 100_000.0).round() as i64
        )
    }
}

fn crop_xml(crop: [f64; 4], a: &str) -> String {
    if crop.iter().all(|c| *c == 0.0) {
        return String::new();
    }
    let mut out = format!("<{a}srcRect");
    for (name, share) in ["l", "t", "r", "b"].iter().zip(crop) {
        let value = (share.clamp(-1.0, 1.0) * 100_000.0).round() as i64;
        if value != 0 {
            out.push_str(&format!(" {name}=\"{value}\""));
        }
    }
    out.push_str("/>");
    out
}

fn align_name((x, y): (f32, f32)) -> &'static str {
    let column = (x.clamp(0.0, 1.0) * 2.0).round() as usize;
    let row = (y.clamp(0.0, 1.0) * 2.0).round() as usize;
    [["tl", "t", "tr"], ["l", "ctr", "r"], ["bl", "b", "br"]][row][column]
}

fn tile_xml(tile: &Tile, a: &str) -> String {
    let flip = match tile.flip {
        (false, false) => "none",
        (true, false) => "x",
        (false, true) => "y",
        (true, true) => "xy",
    };
    format!(
        "<{a}tile tx=\"{}\" ty=\"{}\" sx=\"{}\" sy=\"{}\" flip=\"{flip}\" algn=\"{}\"/>",
        tile.offset.0,
        tile.offset.1,
        (tile.scale.0 * 100_000.0).round() as i64,
        (tile.scale.1 * 100_000.0).round() as i64,
        align_name(tile.align)
    )
}

fn mode_xml(mode: &PictureMode, a: &str) -> String {
    match mode {
        PictureMode::Tile(tile) => tile_xml(tile, a),
        PictureMode::Stretch { insets } => {
            let mut rect = format!("<{a}fillRect");
            for (name, share) in ["l", "t", "r", "b"].iter().zip(insets) {
                let value = (share.clamp(-10.0, 10.0) * 100_000.0).round() as i64;
                if value != 0 {
                    rect.push_str(&format!(" {name}=\"{value}\""));
                }
            }
            rect.push_str("/>");
            format!("<{a}stretch>{rect}</{a}stretch>")
        }
    }
}

/// `a:blipFill` for `now`, made from the file's own element (`old`, with the
/// picture `was` it had) when it holds the same bytes.
fn picture_for(
    old: Option<(&str, &PictureFill)>,
    now: &PictureFill,
    a: &str,
    context: &Context<'_>,
) -> String {
    if let Some((element, was)) = old
        && same_image(&was.image, &now.image)
    {
        let mut out = element.to_owned();
        if (was.alpha - now.alpha).abs() > 1e-4
            && let Some(blip) = children(&out).into_iter().find(|c| c.name == "blip")
        {
            let patched = edit_children(
                &out[blip.start..blip.end],
                &["alphaModFix"],
                &alpha_xml(now.alpha, a),
                &["extLst"],
            );
            out = format!("{}{patched}{}", &out[..blip.start], &out[blip.end..]);
        }
        if was.crop != now.crop {
            out = edit_children(
                &out,
                &["srcRect"],
                &crop_xml(now.crop, a),
                &["tile", "stretch", "extLst"],
            );
        }
        if was.mode != now.mode {
            out = edit_children(
                &out,
                &["stretch", "tile"],
                &mode_xml(&now.mode, a),
                &["extLst"],
            );
        }
        return out;
    }
    let Some(rel) = picture_rel(context, &now.image) else {
        return format!("<{a}noFill/>");
    };
    format!(
        "<{a}blipFill dpi=\"0\" rotWithShape=\"1\"><{a}blip xmlns:r=\"{REL}\" r:embed=\"{rel}\">{}</{a}blip>{}{}</{a}blipFill>",
        alpha_xml(now.alpha, a),
        crop_xml(now.crop, a),
        mode_xml(&now.mode, a)
    )
}

/// A picture fill for a background, with the relationship made now.
pub(super) fn background_picture(
    picture: &PictureFill,
    a: &str,
    context: &mut Context<'_>,
) -> String {
    ensure_picture(context, &picture.image);
    picture_for(None, picture, a, context)
}

// --- Shadows ---

fn shadow_attributes(element: &str, then: Option<&Shadow>, now: &Shadow) -> String {
    let mut out = element.to_owned();
    let direction = angle_units(now.direction).to_string();
    for (name, value, same) in [
        (
            "blurRad",
            now.blur.max(0).to_string(),
            then.is_some_and(|t| t.blur == now.blur),
        ),
        (
            "dist",
            now.distance.to_string(),
            then.is_some_and(|t| t.distance == now.distance),
        ),
        (
            "dir",
            direction,
            then.is_some_and(|t| angle_units(t.direction) == angle_units(now.direction)),
        ),
        (
            "rotWithShape",
            u8::from(now.rotate_with_shape).to_string(),
            then.is_some_and(|t| t.rotate_with_shape == now.rotate_with_shape),
        ),
    ] {
        if !same {
            out = set_attribute(&out, name, &value);
        }
    }
    out
}

fn new_outer_shadow(shadow: &Shadow, a: &str) -> String {
    let alpha = match shadow.color[3] {
        255 => String::new(),
        value => format!(
            "<{a}alpha val=\"{}\"/>",
            (f64::from(value) / 255.0 * 100_000.0).round() as i64
        ),
    };
    format!(
        "<{a}outerShdw blurRad=\"{}\" dist=\"{}\" dir=\"{}\" algn=\"ctr\" rotWithShape=\"{}\"><{a}srgbClr val=\"{}\">{alpha}</{a}srgbClr></{a}outerShdw>",
        shadow.blur.max(0),
        shadow.distance,
        angle_units(shadow.direction),
        u8::from(shadow.rotate_with_shape),
        hex(shadow.color)
    )
}

/// The `a:outerShdw` element of the file for `now`: its own element with
/// what changed set.
fn patched_outer_shadow(element: &str, then: Option<&Shadow>, now: &Shadow, a: &str) -> String {
    let mut out = shadow_attributes(element, then, now);
    let colour = children(&out)
        .into_iter()
        .find(|c| COLORS.contains(&c.name.as_str()));
    let same_rgb = then.is_some_and(|t| t.color[..3] == now.color[..3]);
    let same_alpha = then.is_some_and(|t| t.color[3] == now.color[3]);
    match colour {
        Some(span) if same_rgb => {
            if !same_alpha {
                let new = with_alpha(&out[span.start..span.end], now.color[3], a);
                out = format!("{}{new}{}", &out[..span.start], &out[span.end..]);
            }
        }
        _ => {
            let alpha = match now.color[3] {
                255 => String::new(),
                value => format!(
                    "<{a}alpha val=\"{}\"/>",
                    (f64::from(value) / 255.0 * 100_000.0).round() as i64
                ),
            };
            let new = format!(
                "<{a}srgbClr val=\"{}\">{alpha}</{a}srgbClr>",
                hex(now.color)
            );
            out = edit_children(&out, &COLORS, &new, &[]);
        }
    }
    out
}

/// Whether the element's style has an effect reference above 0.
fn style_has_effect(element: &str) -> bool {
    let kids = children(element);
    let Some(style) = kids.iter().find(|c| c.name == "style") else {
        return false;
    };
    let style_xml = &element[style.start..style.end];
    children(style_xml)
        .into_iter()
        .find(|c| c.name == "effectRef")
        .and_then(|c| attribute(&style_xml[c.start..c.end], "idx"))
        .and_then(|idx| idx.parse::<u32>().ok())
        .is_some_and(|idx| idx > 0)
}

const AFTER_EFFECTS: [&str; 3] = ["scene3d", "sp3d", "extLst"];
const AFTER_OUTER: [&str; 4] = ["prstShdw", "reflection", "softEdge", "extLst"];

/// `props` (a shape's `spPr`) with its outer shadow set to `now` where it
/// differs from `then`. `shape` is the whole element, for its style.
pub(super) fn patch_shadow(
    props: &str,
    shape: &str,
    then: Option<&Shadow>,
    now: Option<&Shadow>,
    a: &str,
) -> String {
    let kids = children(props);
    if kids.iter().any(|c| c.name == "effectDag") {
        return props.to_owned();
    }
    let list = kids.iter().find(|c| c.name == "effectLst").cloned();
    let Some(list) = list else {
        return match now {
            Some(now) => edit_children(
                props,
                &[],
                &format!("<{a}effectLst>{}</{a}effectLst>", new_outer_shadow(now, a)),
                &AFTER_EFFECTS,
            ),
            // The style's shadow is what was read: say it is not wanted.
            None if style_has_effect(shape) => {
                edit_children(props, &[], &format!("<{a}effectLst/>"), &AFTER_EFFECTS)
            }
            None => props.to_owned(),
        };
    };
    let list_xml = &props[list.start..list.end];
    let own = children(list_xml)
        .into_iter()
        .find(|c| c.name == "outerShdw");
    let new_list = match (now, own) {
        (Some(now), Some(own)) => {
            let patched = patched_outer_shadow(&list_xml[own.start..own.end], then, now, a);
            format!(
                "{}{patched}{}",
                &list_xml[..own.start],
                &list_xml[own.end..]
            )
        }
        (Some(now), None) => edit_children(list_xml, &[], &new_outer_shadow(now, a), &AFTER_OUTER),
        (None, Some(_)) => {
            let rest = edit_children(list_xml, &["outerShdw"], "", &[]);
            if children(&rest).is_empty() {
                if style_has_effect(shape) {
                    format!("<{a}effectLst/>")
                } else {
                    String::new()
                }
            } else {
                rest
            }
        }
        (None, None) => list_xml.to_owned(),
    };
    // An empty list the style would give a shadow to stays as `<a:effectLst/>`.
    let new_list = if !new_list.is_empty() && children(&new_list).is_empty() && now.is_none() {
        if style_has_effect(shape) {
            format!("<{}/>", qualified_name(&new_list))
        } else {
            String::new()
        }
    } else {
        new_list
    };
    format!("{}{new_list}{}", &props[..list.start], &props[list.end..])
}
