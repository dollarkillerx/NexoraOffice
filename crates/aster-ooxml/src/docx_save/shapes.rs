//! Shapes, groups and charts that were changed, and the fill and line of
//! text boxes.
//!
//! A shape, group or chart is not written from the model. Its element keeps
//! its bytes; when the user changed it, only these parts are written again:
//!
//! - the size: `wp:extent`, and the frame inside the graphic (`a:ext` of the
//!   `a:xfrm` of a shape's `wps:spPr` or of a group's `wpg:grpSpPr`; a chart
//!   has none). The child space of a group (`a:chOff`, `a:chExt`) stays, so
//!   the children scale with the frame;
//! - the place and the wrap (`drawing.rs`);
//! - the fill and the outline of a shape or text box, in `wps:spPr`: the fill
//!   element, the width, the colour and the dash of `a:ln`; whatever else
//!   the outline has (joins, arrow heads) stays;
//! - the text of a shape that had none: a `wps:txbx` put in before the
//!   `wps:bodyPr`.
//!
//! The old-format copy of a drawing in `mc:AlternateContent` (`mc:Fallback`)
//! would lie after such a change, so it is dropped (see
//! [`without_fallback`]); the DrawingML choice stays.

use aster_writer::graphic::{BoxShape, Dash};
use aster_writer::{Drawing, DrawingContent, Graphic, Rgba};

use crate::xml_edit::{
    children, edit_children, find_all, prefix_of, qualified_name, set_attribute,
};

/// What of a shape's look the saver writes.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Paint {
    fill: Option<Rgba>,
    fill_other: bool,
    /// Colour, width in EMU, dash.
    line: Option<(Rgba, i64, Dash)>,
}

fn emu(points: f64) -> i64 {
    (points * 12_700.0).round() as i64
}

/// The look of a shape or text box; `None` for any other drawing.
pub(super) fn paint_of(drawing: &Drawing) -> Option<Paint> {
    let of = |shape: &BoxShape| Paint {
        fill: shape.look.fill,
        fill_other: shape.fill_other,
        line: shape
            .look
            .line
            .as_ref()
            .map(|line| (line.color, emu(line.width), line.dash)),
    };
    match &drawing.content {
        DrawingContent::Graphic(Graphic::Shape(shape)) => Some(of(shape)),
        DrawingContent::TextBox(text_box) => Some(match &text_box.shape {
            Some(shape) => of(shape),
            None => Paint {
                fill: text_box.fill,
                fill_other: false,
                line: text_box.line.as_ref().map(|border| {
                    (
                        border.color.unwrap_or([0, 0, 0, 255]),
                        emu(f64::from(border.width)),
                        Dash::Solid,
                    )
                }),
            },
        }),
        _ => None,
    }
}

/// A shape that had no text now has some.
pub(super) fn text_added(then: &Drawing, now: &Drawing) -> bool {
    matches!(then.content, DrawingContent::Graphic(Graphic::Shape(_)))
        && matches!(now.content, DrawingContent::TextBox(_))
}

/// The drawing of `now` is the one that was read as `then`, as far as
/// shapes, groups and charts go: the same kind of graphic (a shape with the
/// same outline, whatever its fill and line), or a shape that has been
/// given text.
pub(super) fn same_graphic(then: &Drawing, now: &Drawing) -> bool {
    match (&then.content, &now.content) {
        (DrawingContent::Graphic(a), DrawingContent::Graphic(b)) => match (a, b) {
            (Graphic::Shape(p), Graphic::Shape(q)) => {
                p.look.geometry == q.look.geometry && p.xform == q.xform
            }
            (Graphic::Group { group: p, xform: x }, Graphic::Group { group: q, xform: y }) => {
                x == y && (std::sync::Arc::ptr_eq(p, q) || p == q)
            }
            (Graphic::Chart(p), Graphic::Chart(q)) => std::sync::Arc::ptr_eq(p, q) || p == q,
            _ => false,
        },
        (DrawingContent::Graphic(Graphic::Shape(p)), DrawingContent::TextBox(t)) => t
            .shape
            .as_ref()
            .is_some_and(|q| p.look.geometry == q.look.geometry && p.xform == q.xform),
        _ => false,
    }
}

const FILLS: [&str; 6] = [
    "noFill",
    "solidFill",
    "gradFill",
    "blipFill",
    "pattFill",
    "grpFill",
];
const AFTER_FILL: [&str; 6] = ["ln", "effectLst", "effectDag", "scene3d", "sp3d", "extLst"];
const IN_LINE_AFTER_FILL: [&str; 7] = [
    "prstDash", "custDash", "round", "bevel", "miter", "headEnd", "tailEnd",
];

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
        super::hex(color)
    )
}

/// The prefix of the DrawingML namespace in `element` (`a:`), taken from
/// its `graphic`.
fn drawing_prefix(element: &str) -> String {
    find_all(element, "graphic")
        .into_iter()
        .next()
        .map_or_else(|| "a:".to_owned(), |g| prefix_of(&element[g.start..g.end]))
}

/// `element` (a `wp:inline` or `wp:anchor`) with the fill and the outline
/// of its shape written for `now`, where they differ from `then`.
pub(super) fn patch_look(element: &str, then: &Paint, now: &Paint) -> String {
    let Some(sp) = find_all(element, "spPr").into_iter().next() else {
        return element.to_owned();
    };
    let a = drawing_prefix(element);
    let mut text = element[sp.start..sp.end].to_owned();
    if then.fill != now.fill || then.fill_other != now.fill_other {
        let fill = match now.fill {
            Some(color) => solid_fill(&a, color),
            None => format!("<{a}noFill/>"),
        };
        text = edit_children(&text, &FILLS, &fill, &AFTER_FILL);
    }
    if then.line != now.line {
        text = patch_line(&text, &a, then, now);
    }
    format!("{}{text}{}", &element[..sp.start], &element[sp.end..])
}

fn patch_line(sp: &str, a: &str, then: &Paint, now: &Paint) -> String {
    let existing = children(sp).into_iter().find(|c| c.name == "ln");
    let Some((color, width, dash)) = now.line else {
        // No line: the fill of the outline is none, the rest stays.
        return match existing {
            Some(span) => {
                let ln = edit_children(
                    &sp[span.start..span.end],
                    &FILLS,
                    &format!("<{a}noFill/>"),
                    &IN_LINE_AFTER_FILL,
                );
                format!("{}{ln}{}", &sp[..span.start], &sp[span.end..])
            }
            None => edit_children(
                sp,
                &[],
                &format!("<{a}ln><{a}noFill/></{a}ln>"),
                &AFTER_FILL[1..],
            ),
        };
    };
    let before = then.line;
    let Some(span) = existing else {
        let ln = format!(
            "<{a}ln w=\"{width}\">{}<{a}prstDash val=\"{}\"/></{a}ln>",
            solid_fill(a, color),
            dash_name(dash)
        );
        return edit_children(sp, &[], &ln, &AFTER_FILL[1..]);
    };
    let mut ln = sp[span.start..span.end].to_owned();
    if before.is_none_or(|b| b.1 != width) {
        ln = set_attribute(&ln, "w", &width.to_string());
    }
    if before.is_none_or(|b| b.0 != color) {
        ln = edit_children(&ln, &FILLS, &solid_fill(a, color), &IN_LINE_AFTER_FILL);
    }
    if before.is_none_or(|b| b.2 != dash) {
        ln = edit_children(
            &ln,
            &["prstDash", "custDash"],
            &format!("<{a}prstDash val=\"{}\"/>", dash_name(dash)),
            &IN_LINE_AFTER_FILL[2..],
        );
    }
    format!("{}{ln}{}", &sp[..span.start], &sp[span.end..])
}

/// The `a:ext` of the first `xfrm` in the `holder` (`spPr` or `grpSpPr`) of
/// `element`, as a range of `element`.
fn frame_ext(element: &str, holder: &str) -> Option<std::ops::Range<usize>> {
    let sp = find_all(element, holder).into_iter().next()?;
    let text = &element[sp.start..sp.end];
    let xfrm = children(text).into_iter().find(|c| c.name == "xfrm")?;
    let ext = children(&text[xfrm.start..xfrm.end])
        .into_iter()
        .find(|c| c.name == "ext")?;
    Some(sp.start + xfrm.start + ext.start..sp.start + xfrm.start + ext.end)
}

/// `element` (a `wp:inline` or `wp:anchor`) with the size of its graphic
/// written: `wp:extent` and the frame of the shape or group. Nothing else
/// is touched.
pub(super) fn patch_size(element: &str, graphic: &Graphic, size: (i64, i64)) -> String {
    let set = |tag: &str| {
        let tag = set_attribute(tag, "cx", &size.0.to_string());
        set_attribute(&tag, "cy", &size.1.to_string())
    };
    let mut out = element.to_owned();
    // The frame comes later in the element than the extent: it goes first so
    // that the ranges stay right.
    let holder = match graphic {
        Graphic::Shape(_) => Some("spPr"),
        Graphic::Group { .. } => Some("grpSpPr"),
        Graphic::Chart(_) => None,
    };
    if let Some(range) = holder.and_then(|h| frame_ext(&out, h)) {
        let new = set(&out[range.clone()]);
        out.replace_range(range, &new);
    }
    if let Some(extent) = children(&out).into_iter().find(|c| c.name == "extent") {
        let new = set(&out[extent.start..extent.end]);
        out.replace_range(extent.start..extent.end, &new);
    }
    out
}

/// `element` with `txbx` (the `wps:txbx` of a shape's new text) put in
/// before the `bodyPr` of its shape, whose text is anchored at the top
/// where the file anchored it elsewhere.
pub(super) fn put_text(element: &str, txbx: &str) -> String {
    let Some(wsp) = find_all(element, "wsp").into_iter().next() else {
        return element.to_owned();
    };
    let text = &element[wsp.start..wsp.end];
    let kids = children(text);
    let new = match kids.iter().find(|c| c.name == "bodyPr") {
        Some(body) => {
            let tag = set_attribute(&text[body.start..body.end], "anchor", "t");
            format!("{}{txbx}{tag}{}", &text[..body.start], &text[body.end..])
        }
        None => edit_children(text, &[], txbx, &[]),
    };
    format!("{}{new}{}", &element[..wsp.start], &element[wsp.end..])
}

/// The prefix `wps:` of the shape in `element`.
pub(super) fn shape_prefix(element: &str) -> Option<String> {
    find_all(element, "wsp")
        .into_iter()
        .next()
        .map(|s| prefix_of(&element[s.start..s.end]))
}

/// `content` without the `mc:Fallback` (the old-format copy of the
/// DrawingML drawing, which would not show the change) of the first
/// `mc:AlternateContent` it has, when its drawing is in a `mc:Choice`
/// (`in_fallback` says it is not).
pub(super) fn without_fallback(content: &str, in_fallback: bool) -> String {
    if in_fallback {
        return content.to_owned();
    }
    let Some(alternate) = find_all(content, "AlternateContent").into_iter().next() else {
        return content.to_owned();
    };
    let inside = &content[alternate.start..alternate.end];
    let Some(fallback) = children(inside).into_iter().find(|c| c.name == "Fallback") else {
        return content.to_owned();
    };
    debug_assert!(qualified_name(&inside[fallback.start..fallback.end]).ends_with("Fallback"));
    let (start, end) = (
        alternate.start + fallback.start,
        alternate.start + fallback.end,
    );
    format!("{}{}", &content[..start], &content[end..])
}
