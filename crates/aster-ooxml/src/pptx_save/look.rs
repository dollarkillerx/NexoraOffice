//! The look of a shape in the saver: its fill, its outline and its turn.
//!
//! A shape read from the file keeps its element. When the user changed its
//! look, only these are written again, in the shape's `spPr`:
//!
//! - the turn: the `rot`, `flipH` and `flipV` attributes of its `a:xfrm`
//!   (nothing else of the transform; an `a:xfrm` a placeholder did not have
//!   is made with the frame the model has);
//! - the fill: the fill element (`a:noFill`, `a:solidFill` or `a:gradFill`)
//!   is replaced, or put in at the place the schema gives (after the
//!   geometry, before `a:ln`). When only the transparency of a solid or
//!   gradient fill changed, the colour elements stay (a scheme colour stays
//!   a scheme colour) and only their `a:alpha` is set. A fill that did not
//!   change is not touched, whatever else of the shape changed. A picture
//!   fill is never written new (there is no relationship for it);
//! - the outline: in `a:ln`, the width (`w`), the colour (the fill element,
//!   or only its `a:alpha` when only the transparency changed), the dash
//!   (`a:prstDash`) and the arrowheads (`a:headEnd`, `a:tailEnd`) that
//!   differ from what was read; when only the size of an arrowhead changed,
//!   only its `w` and `len` attributes. Its other attributes and children
//!   (joins, caps, extensions) stay. A shape without `a:ln` gets one in
//!   whole;
//! - the outer shadow: the shape's `a:effectLst` is replaced (an empty one
//!   when the shadow was taken away, so that the style's does not show),
//!   after `a:ln` and before `a:scene3d`; a shadow that did not change is
//!   not touched.
//!
//! A shape's style (`p:style` with `fillRef` and `lnRef`) stays as it is:
//! explicit properties win over it. A shape without `spPr` (a placeholder
//! that takes everything from its layout) gets an empty one first.
//!
//! A new shape is written with its fill and outline as the model has them,
//! except that the default look of a new shape is left to its style
//! references (see [`new_look`]).

use aster_slides::{
    Arrow, ArrowKind, ArrowSize, Dash, Fill, Gradient, LineCap, LineJoin, Outline, Rgba, Shadow,
    Shape, ShapeSource,
};

use crate::xml_edit::{
    attribute, children, edit_children, prefix_of, qualified_name, remove_attribute, set_attribute,
};

const FILLS: [&str; 6] = [
    "noFill",
    "solidFill",
    "gradFill",
    "blipFill",
    "pattFill",
    "grpFill",
];
const AFTER_FILL: [&str; 6] = ["ln", "effectLst", "effectDag", "scene3d", "sp3d", "extLst"];
const IN_LINE_AFTER_FILL: [&str; 8] = [
    "prstDash", "custDash", "round", "bevel", "miter", "headEnd", "tailEnd", "extLst",
];

/// Degrees in `[0, 360)`, as the file's 60000ths of a degree keep them.
fn turn(degrees: f64) -> i64 {
    let units = (degrees.rem_euclid(360.0) * 60_000.0).round() as i64;
    units % 21_600_000
}

/// Whether the look of a shape differs from how it was read.
pub(super) fn look_changed(shape: &Shape, source: &ShapeSource) -> bool {
    let then = &source.look;
    shape.fill != then.fill
        || shape.line != then.line
        || shape.shadow != then.shadow
        || turn(shape.rotation) != turn(then.rotation)
        || shape.flip_h != then.flip_h
        || shape.flip_v != then.flip_v
}

/// `element` (a shape in the slide's part) with the look the model has,
/// where it differs from what was read. `group` is how child coordinates
/// map to the slide's, for a frame that has to be made.
pub(super) fn patch_look(
    element: &str,
    shape: &Shape,
    source: &ShapeSource,
    group: Option<[f64; 4]>,
    a: &str,
) -> String {
    let then = &source.look;
    let name = qualified_name(element).to_owned();
    // A graphic frame (table, chart) has its transform outside `spPr` and
    // neither turns nor takes a fill here.
    if name.ends_with("graphicFrame") {
        return element.to_owned();
    }
    let mut out = element.to_owned();
    let turned = turn(shape.rotation) != turn(then.rotation)
        || shape.flip_h != then.flip_h
        || shape.flip_v != then.flip_v;
    let fill_changed = shape.fill != then.fill && !name.ends_with("pic");
    let line_changed = shape.line != then.line;
    let shadow_changed = shape.shadow != then.shadow;
    if !(turned || fill_changed || line_changed || shadow_changed) {
        return out;
    }
    out = with_sp_pr(&out);
    let kids = children(&out);
    let Some(sp_pr) = kids.iter().find(|s| s.name == "spPr").cloned() else {
        return out;
    };
    let mut props = out[sp_pr.start..sp_pr.end].to_owned();
    if turned {
        props = with_turn(&props, shape, group, a);
    }
    if fill_changed {
        let patched = match (&then.fill, &shape.fill) {
            (Some(was), Some(now)) => patch_fill_alpha(&props, was, now, a),
            _ => None,
        };
        props = match patched {
            Some(patched) => patched,
            None => {
                let fill = match &shape.fill {
                    Some(fill) => fill_xml(fill, a),
                    None => format!("<{a}noFill/>"),
                };
                edit_children(&props, &FILLS, &fill, &AFTER_FILL)
            }
        };
    }
    if line_changed {
        props = patch_line(&props, then.line.as_ref(), shape.line.as_ref(), a);
    }
    if shadow_changed {
        // An empty list says "no shadow" where the style would give one.
        let effects = match &shape.shadow {
            Some(shadow) => shadow_xml(shadow, a),
            None => format!("<{a}effectLst/>"),
        };
        props = edit_children(
            &props,
            &["effectLst", "effectDag"],
            &effects,
            &["scene3d", "sp3d", "extLst"],
        );
    }
    format!("{}{props}{}", &out[..sp_pr.start], &out[sp_pr.end..])
}

/// The element with a `spPr` (an empty one in its place when it had none).
fn with_sp_pr(element: &str) -> String {
    let kids = children(element);
    if kids.iter().any(|s| s.name == "spPr") {
        return element.to_owned();
    }
    let p = prefix_of(element);
    // After what comes first (`nvSpPr`, `nvCxnSpPr`, `nvPicPr`, and a
    // picture's `blipFill`), before the style and the text.
    edit_children(
        element,
        &[],
        &format!("<{p}spPr/>"),
        &["style", "txBody", "extLst"],
    )
}

/// `spPr` with `rot`, `flipH` and `flipV` on its transform, which is made
/// from the model's frame if it was not there.
fn with_turn(props: &str, shape: &Shape, group: Option<[f64; 4]>, a: &str) -> String {
    let mut props = props.to_owned();
    if !children(&props).iter().any(|s| s.name == "xfrm") {
        let (x, y, cx, cy) = match group {
            Some([sx, sy, dx, dy]) => (
                ((shape.frame.x as f64 - dx) / sx).round() as i64,
                ((shape.frame.y as f64 - dy) / sy).round() as i64,
                (shape.frame.width as f64 / sx).round() as i64,
                (shape.frame.height as f64 / sy).round() as i64,
            ),
            None => (
                shape.frame.x,
                shape.frame.y,
                shape.frame.width,
                shape.frame.height,
            ),
        };
        let xfrm = format!(
            "<{a}xfrm><{a}off x=\"{x}\" y=\"{y}\"/><{a}ext cx=\"{cx}\" cy=\"{cy}\"/></{a}xfrm>"
        );
        props = edit_children(
            &props,
            &[],
            &xfrm,
            &[
                "custGeom",
                "prstGeom",
                "noFill",
                "solidFill",
                "gradFill",
                "blipFill",
                "pattFill",
                "grpFill",
                "ln",
                "effectLst",
                "effectDag",
                "scene3d",
                "sp3d",
                "extLst",
            ],
        );
    }
    let Some(xfrm) = children(&props).into_iter().find(|s| s.name == "xfrm") else {
        return props;
    };
    let mut tag = props[xfrm.start..xfrm.end].to_owned();
    let units = turn(shape.rotation);
    tag = if units == 0 {
        remove_attribute(&tag, "rot")
    } else {
        set_attribute(&tag, "rot", &units.to_string())
    };
    for (name, on) in [("flipH", shape.flip_h), ("flipV", shape.flip_v)] {
        tag = if on {
            set_attribute(&tag, name, "1")
        } else {
            remove_attribute(&tag, name)
        };
    }
    format!("{}{tag}{}", &props[..xfrm.start], &props[xfrm.end..])
}

fn hex(color: Rgba) -> String {
    format!("{:02X}{:02X}{:02X}", color[0], color[1], color[2])
}

/// A solid fill of a colour, with its alpha if it is not opaque.
pub(super) fn solid_fill(a: &str, color: Rgba) -> String {
    let alpha = match color[3] {
        255 => String::new(),
        value => format!(
            "<{a}alpha val=\"{}\"/>",
            (f64::from(value) / 255.0 * 100_000.0).round() as i64
        ),
    };
    format!(
        "<{a}solidFill><{a}srgbClr val=\"{}\">{alpha}</{a}srgbClr></{a}solidFill>",
        hex(color)
    )
}

/// What the saver writes for a fill: a solid colour or a gradient. A
/// picture (which has no relationship here) is written as no fill.
fn fill_xml(fill: &Fill, a: &str) -> String {
    match fill {
        Fill::Solid(color) => solid_fill(a, *color),
        Fill::Gradient(gradient) => gradient_xml(gradient, a),
        Fill::Picture(_) => format!("<{a}noFill/>"),
    }
}

fn alpha_units(alpha: u8) -> i64 {
    (f64::from(alpha) / 255.0 * 100_000.0).round() as i64
}

/// `a:gradFill` for a gradient.
pub(super) fn gradient_xml(gradient: &Gradient, a: &str) -> String {
    match gradient.stops.as_slice() {
        [] => return format!("<{a}noFill/>"),
        [(_, only)] => return solid_fill(a, *only),
        _ => {}
    }
    let mut out = format!(
        "<{a}gradFill rotWithShape=\"{}\"><{a}gsLst>",
        u8::from(gradient.rotate_with_shape)
    );
    for (position, color) in &gradient.stops {
        let position = (f64::from(position.clamp(0.0, 1.0)) * 100_000.0).round() as i64;
        let alpha = match color[3] {
            255 => String::new(),
            value => format!("<{a}alpha val=\"{}\"/>", alpha_units(value)),
        };
        out.push_str(&format!(
            "<{a}gs pos=\"{position}\"><{a}srgbClr val=\"{}\">{alpha}</{a}srgbClr></{a}gs>",
            hex(*color)
        ));
    }
    out.push_str(&format!("</{a}gsLst>"));
    if let Some(path) = gradient.path {
        let name = match path {
            aster_slides::GradientPath::Circle => "circle",
            aster_slides::GradientPath::Rect => "rect",
            aster_slides::GradientPath::Shape => "shape",
        };
        let [l, t, r, b] = gradient
            .focus
            .map(|share| (f64::from(share) * 100_000.0).round() as i64);
        out.push_str(&format!(
            "<{a}path path=\"{name}\"><{a}fillToRect l=\"{l}\" t=\"{t}\" r=\"{r}\" b=\"{b}\"/></{a}path>"
        ));
    } else {
        let angle = (gradient.angle.rem_euclid(360.0) * 60_000.0).round() as i64 % 21_600_000;
        out.push_str(&format!(
            "<{a}lin ang=\"{angle}\" scaled=\"{}\"/>",
            u8::from(gradient.scaled)
        ));
    }
    out.push_str(&format!("</{a}gradFill>"));
    out
}

const COLORS: [&str; 6] = [
    "srgbClr",
    "schemeClr",
    "sysClr",
    "prstClr",
    "scrgbClr",
    "hslClr",
];

/// A colour element (`colour`) with its transparency set to `alpha`: any
/// `a:alpha` and `a:alphaMod` is taken out, and `a:alpha` put in when the
/// colour is not opaque. Everything else of the element stays.
fn with_alpha(colour: &str, alpha: u8, a: &str) -> String {
    let insert = match alpha {
        255 => String::new(),
        value => format!("<{a}alpha val=\"{}\"/>", alpha_units(value)),
    };
    edit_children(colour, &["alpha", "alphaMod"], &insert, &[])
}

/// `element` (`a:solidFill`, `a:gs`) with the transparency of its colour
/// element set; `None` when it has none.
fn element_with_alpha(element: &str, alpha: u8, a: &str) -> Option<String> {
    let kids = children(element);
    let colour = kids.iter().find(|c| COLORS.contains(&c.name.as_str()))?;
    let patched = with_alpha(&element[colour.start..colour.end], alpha, a);
    Some(format!(
        "{}{patched}{}",
        &element[..colour.start],
        &element[colour.end..]
    ))
}

/// The fill element of `props` for a fill that only differs from `was` in
/// its transparency: the colours as the file has them, the alpha set. `None`
/// when the change is more than that, or the element is not as expected.
fn patch_fill_alpha(props: &str, was: &Fill, now: &Fill, a: &str) -> Option<String> {
    match (was, now) {
        (Fill::Solid(old), Fill::Solid(new)) if old[..3] == new[..3] && old[3] != new[3] => {
            let kids = children(props);
            let fill = kids.iter().find(|c| c.name == "solidFill")?;
            let patched = element_with_alpha(&props[fill.start..fill.end], new[3], a)?;
            Some(format!(
                "{}{patched}{}",
                &props[..fill.start],
                &props[fill.end..]
            ))
        }
        (Fill::Gradient(old), Fill::Gradient(new))
            if old.stops.len() == new.stops.len()
                && old
                    .stops
                    .iter()
                    .zip(&new.stops)
                    .all(|(x, y)| x.0 == y.0 && x.1[..3] == y.1[..3])
                && (
                    old.angle,
                    old.path,
                    old.scaled,
                    old.rotate_with_shape,
                    old.focus,
                ) == (
                    new.angle,
                    new.path,
                    new.scaled,
                    new.rotate_with_shape,
                    new.focus,
                ) =>
        {
            let kids = children(props);
            let fill = kids.iter().find(|c| c.name == "gradFill")?;
            let element = &props[fill.start..fill.end];
            let list = children(element).into_iter().find(|c| c.name == "gsLst")?;
            let list_xml = &element[list.start..list.end];
            let stops = children(list_xml);
            if stops.len() != new.stops.len() {
                return None;
            }
            let mut rebuilt = String::new();
            let mut at = 0;
            for (stop, (_, color)) in stops.iter().zip(&new.stops) {
                rebuilt.push_str(&list_xml[at..stop.start]);
                rebuilt.push_str(&element_with_alpha(
                    &list_xml[stop.start..stop.end],
                    color[3],
                    a,
                )?);
                at = stop.end;
            }
            rebuilt.push_str(&list_xml[at..]);
            let element = format!(
                "{}{rebuilt}{}",
                &element[..list.start],
                &element[list.end..]
            );
            Some(format!(
                "{}{element}{}",
                &props[..fill.start],
                &props[fill.end..]
            ))
        }
        _ => None,
    }
}

/// The fill element of a shape: none, a solid colour or a gradient.
pub(super) fn fill_element(fill: Option<&Fill>, a: &str) -> String {
    match fill {
        Some(fill) => fill_xml(fill, a),
        None => format!("<{a}noFill/>"),
    }
}

pub(super) fn dash_name(dash: Dash) -> &'static str {
    match dash {
        Dash::Solid => "solid",
        Dash::Dot => "dot",
        Dash::Dash => "dash",
        Dash::DashDot => "dashDot",
        Dash::LongDash => "lgDash",
        Dash::LongDashDot => "lgDashDot",
        Dash::LongDashDotDot => "lgDashDotDot",
        Dash::SysDot => "sysDot",
        Dash::SysDash => "sysDash",
        Dash::SysDashDot => "sysDashDot",
        Dash::SysDashDotDot => "sysDashDotDot",
    }
}

fn size_name(size: ArrowSize) -> &'static str {
    match size {
        ArrowSize::Small => "sm",
        ArrowSize::Medium => "med",
        ArrowSize::Large => "lg",
    }
}

fn kind_name(kind: ArrowKind) -> &'static str {
    match kind {
        ArrowKind::Triangle => "triangle",
        ArrowKind::Arrow => "arrow",
        ArrowKind::Stealth => "stealth",
        ArrowKind::Oval => "oval",
        ArrowKind::Diamond => "diamond",
    }
}

/// `a:headEnd` or `a:tailEnd` (`tag`): the arrowhead, or "none".
fn end_xml(tag: &str, arrow: Option<Arrow>, a: &str) -> String {
    match arrow {
        Some(arrow) => format!(
            "<{a}{tag} type=\"{}\" w=\"{}\" len=\"{}\"/>",
            kind_name(arrow.kind),
            size_name(arrow.width),
            size_name(arrow.length)
        ),
        None => format!("<{a}{tag} type=\"none\"/>"),
    }
}

/// A whole `a:ln` for an outline.
pub(super) fn line_xml(line: Option<&Outline>, a: &str) -> String {
    let Some(line) = line else {
        return format!("<{a}ln><{a}noFill/></{a}ln>");
    };
    let mut inner = solid_fill(a, line.color);
    if line.dash != Dash::Solid {
        inner.push_str(&format!("<{a}prstDash val=\"{}\"/>", dash_name(line.dash)));
    }
    if line.join != LineJoin::Round {
        let name = line.join.element();
        if line.join == LineJoin::Miter {
            inner.push_str(&format!("<{a}{name} lim=\"800000\"/>"));
        } else {
            inner.push_str(&format!("<{a}{name}/>"));
        }
    }
    if line.head.is_some() {
        inner.push_str(&end_xml("headEnd", line.head, a));
    }
    if line.tail.is_some() {
        inner.push_str(&end_xml("tailEnd", line.tail, a));
    }
    let cap = if line.cap == LineCap::Flat {
        String::new()
    } else {
        format!(" cap=\"{}\"", line.cap.name())
    };
    format!("<{a}ln w=\"{}\"{cap}>{inner}</{a}ln>", line.width.max(0))
}

/// `props` (a `spPr`) with its outline written for `now`, where it differs
/// from `then`, what was read.
fn patch_line(props: &str, then: Option<&Outline>, now: Option<&Outline>, a: &str) -> String {
    let existing = children(props).into_iter().find(|c| c.name == "ln");
    let Some(span) = existing else {
        return edit_children(props, &[], &line_xml(now, a), &AFTER_FILL[1..]);
    };
    let mut ln = props[span.start..span.end].to_owned();
    match now {
        None => {
            // No line: the outline's fill is none, the rest stays.
            ln = edit_children(&ln, &FILLS, &format!("<{a}noFill/>"), &IN_LINE_AFTER_FILL);
        }
        Some(now) => {
            if then.is_none_or(|t| t.width != now.width) {
                ln = set_attribute(&ln, "w", &now.width.max(0).to_string());
            }
            if then.is_none_or(|t| t.color != now.color) {
                // Only the transparency: the colour element stays.
                let alpha_only = then
                    .filter(|t| t.color[..3] == now.color[..3])
                    .and_then(|t| {
                        patch_fill_alpha(&ln, &Fill::Solid(t.color), &Fill::Solid(now.color), a)
                    });
                ln = match alpha_only {
                    Some(patched) => patched,
                    None => {
                        edit_children(&ln, &FILLS, &solid_fill(a, now.color), &IN_LINE_AFTER_FILL)
                    }
                };
            }
            // Without a line before, what the element says about dashes and
            // ends is not known: write them again.
            if then.is_none_or(|t| t.dash != now.dash)
                && (now.dash != Dash::Solid
                    || then.is_some()
                    || has(&ln, &["prstDash", "custDash"]))
            {
                ln = edit_children(
                    &ln,
                    &["prstDash", "custDash"],
                    &format!("<{a}prstDash val=\"{}\"/>", dash_name(now.dash)),
                    &IN_LINE_AFTER_FILL[2..],
                );
            }
            for (tag, was, is, before) in [
                (
                    "headEnd",
                    then.and_then(|t| t.head),
                    now.head,
                    &IN_LINE_AFTER_FILL[6..],
                ),
                (
                    "tailEnd",
                    then.and_then(|t| t.tail),
                    now.tail,
                    &IN_LINE_AFTER_FILL[7..],
                ),
            ] {
                if then.is_none() && (is.is_some() || has(&ln, &[tag])) {
                    ln = edit_children(&ln, &[tag], &end_xml(tag, is, a), before);
                } else if then.is_some() && was != is {
                    // The same kind of head with another size: only the
                    // size attributes change.
                    let resized = match (was, is) {
                        (Some(old), Some(new)) if old.kind == new.kind => resize_end(&ln, tag, new),
                        _ => None,
                    };
                    ln = match resized {
                        Some(patched) => patched,
                        None => edit_children(&ln, &[tag], &end_xml(tag, is, a), before),
                    };
                }
            }
        }
    }
    format!("{}{ln}{}", &props[..span.start], &props[span.end..])
}

/// `ln` with the `w` and `len` of its arrowhead element `tag` set; `None`
/// when it has no such element.
fn resize_end(ln: &str, tag: &str, arrow: Arrow) -> Option<String> {
    let span = children(ln).into_iter().find(|c| c.name == tag)?;
    let element = &ln[span.start..span.end];
    // Only an element that says what kind of head it is.
    attribute(element, "type")?;
    let element = set_attribute(element, "w", size_name(arrow.width));
    let element = set_attribute(&element, "len", size_name(arrow.length));
    Some(format!("{}{element}{}", &ln[..span.start], &ln[span.end..]))
}

fn has(xml: &str, names: &[&str]) -> bool {
    children(xml)
        .iter()
        .any(|c| names.contains(&c.name.as_str()))
}

/// The fill and outline a new shape's `spPr` carries after its geometry:
/// nothing for the default look of an autoshape (`accent` and
/// `accent_line`, one point), which its style gives; the model's own fill
/// and outline otherwise. A text box (`plain`) has no style: its fill is
/// written (none unless given) and its outline when it has one.
pub(super) fn new_look(
    shape: &Shape,
    accent: Rgba,
    accent_line: Rgba,
    plain: bool,
    a: &str,
) -> String {
    let mut out = new_fill_and_line(shape, accent, accent_line, plain, a);
    if let Some(shadow) = &shape.shadow {
        out.push_str(&shadow_xml(shadow, a));
    }
    out
}

/// `a:effectLst` with an outer shadow.
fn shadow_xml(shadow: &Shadow, a: &str) -> String {
    let alpha = match shadow.color[3] {
        255 => String::new(),
        value => format!("<{a}alpha val=\"{}\"/>", alpha_units(value)),
    };
    let direction = (shadow.direction.rem_euclid(360.0) * 60_000.0).round() as i64 % 21_600_000;
    format!(
        "<{a}effectLst><{a}outerShdw blurRad=\"{}\" dist=\"{}\" dir=\"{direction}\" algn=\"ctr\" rotWithShape=\"{}\"><{a}srgbClr val=\"{}\">{alpha}</{a}srgbClr></{a}outerShdw></{a}effectLst>",
        shadow.blur.max(0),
        shadow.distance,
        u8::from(shadow.rotate_with_shape),
        hex(shadow.color)
    )
}

fn new_fill_and_line(
    shape: &Shape,
    accent: Rgba,
    accent_line: Rgba,
    plain: bool,
    a: &str,
) -> String {
    let mut out = String::new();
    let default_fill = Some(Fill::Solid(accent));
    let default_line = Outline::new(accent_line, 12_700);
    if plain {
        match &shape.fill {
            Some(fill) => out.push_str(&fill_xml(fill, a)),
            None => out.push_str(&format!("<{a}noFill/>")),
        }
        if shape.line.is_some() {
            out.push_str(&line_xml(shape.line.as_ref(), a));
        }
        return out;
    }
    if shape.fill != default_fill {
        match &shape.fill {
            Some(fill) => out.push_str(&fill_xml(fill, a)),
            None => out.push_str(&format!("<{a}noFill/>")),
        }
    }
    if shape.line != Some(default_line) {
        out.push_str(&line_xml(shape.line.as_ref(), a));
    }
    out
}

/// A rotation and flip as the attributes of a new `a:xfrm`.
pub(super) fn turn_attributes(shape: &Shape) -> String {
    let mut out = String::new();
    let units = turn(shape.rotation);
    if units != 0 {
        out.push_str(&format!(" rot=\"{units}\""));
    }
    if shape.flip_h {
        out.push_str(" flipH=\"1\"");
    }
    if shape.flip_v {
        out.push_str(" flipV=\"1\"");
    }
    out
}
