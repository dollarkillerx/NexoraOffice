//! Drawings in the line and floating: `wp:inline` and `wp:anchor`.
//!
//! A drawing read from the file keeps its element. When its size, its place
//! or how text wraps around it changed, only the parts of the element that
//! say so are written again (the extent, the position, the wrap, the
//! distances, `behindDoc`); everything else, the graphic and whatever is
//! under it (effects, outlines, shape properties) included, is copied byte
//! for byte. Going from the line to floating or back builds the other kind
//! of element from the same parts.
//!
//! A crop is the `a:srcRect` of the picture's `blipFill`: written again, put
//! in after the `a:blip`, or taken out, when the crop changed. A text box
//! that stops fitting its text has its `a:spAutoFit` replaced by
//! `a:noAutofit`. The size of a drawing that has a VML copy (`mc:Fallback`)
//! is written in the copy's `style` as well.

use aster_writer::{
    Drawing, DrawingContent, Float, FloatAt, FloatAxis, FloatFrom, Wrap, WrapPolygon, WrapText,
};

use super::shapes;
use crate::xml_edit::{
    Span, attribute, children, find_all, inner, prefix_of, qualified_name, remove_attribute,
    set_attribute,
};

/// What the file said about a drawing's size and place, against what the
/// model says now: both, when they differ in a way that is written.
pub(super) fn changed<'d>(
    then: &'d Drawing,
    now: &'d Drawing,
) -> Option<(&'d Drawing, &'d Drawing)> {
    (then.size != now.size
        || then.float != now.float
        || crop_of(then) != crop_of(now)
        || autofit_of(then) != autofit_of(now)
        || shapes::paint_of(then) != shapes::paint_of(now)
        || shapes::text_added(then, now))
    .then_some((then, now))
}

fn crop_of(drawing: &Drawing) -> Option<[f64; 4]> {
    match &drawing.content {
        DrawingContent::Picture(picture) => Some(picture.crop),
        _ => None,
    }
}

fn autofit_of(drawing: &Drawing) -> Option<bool> {
    match &drawing.content {
        DrawingContent::TextBox(text_box) => Some(text_box.autofit),
        _ => None,
    }
}

/// `content` (the children of a run or one `w:drawing`) with the drawing's
/// element written for `now`, which is `then` changed in size or place.
/// Content without such an element (an old VML shape) is returned as it
/// is.
///
/// `text` is the `wps:txbx` of a shape that now has text (see
/// [`shapes::text_added`]).
pub(super) fn patch_drawing(
    content: &str,
    then: &Drawing,
    now: &Drawing,
    text: Option<&str>,
) -> String {
    let Some(span) = holder(content) else {
        return content.to_owned();
    };
    let element = &content[span.start..span.end];
    let mut element = if then.size == now.size {
        element.to_owned()
    } else if let DrawingContent::Graphic(graphic) = &now.content {
        shapes::patch_size(element, graphic, now.size)
    } else {
        super::patch_extent(element, then.size, now.size)
    };
    let paint = (shapes::paint_of(then), shapes::paint_of(now));
    if let (Some(a), Some(b)) = &paint
        && a != b
    {
        element = shapes::patch_look(&element, a, b);
    }
    if let Some(txbx) = text {
        element = shapes::put_text(&element, txbx);
    }
    if let (Some(a), Some(b)) = (crop_of(then), crop_of(now))
        && a != b
    {
        element = patch_crop(&element, b);
    }
    if let (Some(a), Some(b)) = (autofit_of(then), autofit_of(now))
        && a != b
    {
        element = patch_autofit(&element, b);
    }
    let is_anchor = local(&element) == "anchor";
    let written = match (&now.float, is_anchor) {
        (None, false) => element,
        (None, true) => anchor_to_inline(&element),
        (Some(float), true) => patch_anchor(&element, then.float.as_ref(), float),
        (Some(float), false) => inline_to_anchor(&element, float),
    };
    let out = format!(
        "{}{written}{}",
        &content[..span.start],
        &content[span.end..]
    );
    // A shape, group or chart, and a text box whose look or text is new,
    // loses the old-format copy, which would not show it.
    let in_fallback = find_all(content, "Fallback")
        .into_iter()
        .next()
        .is_some_and(|f| f.start <= span.start && span.end <= f.end);
    let look_changed = paint.0 != paint.1 || text.is_some();
    let graphic = matches!(now.content, DrawingContent::Graphic(_));
    let text_box = matches!(now.content, DrawingContent::TextBox(_));
    if graphic || (text_box && look_changed) {
        shapes::without_fallback(&out, in_fallback)
    } else if then.size != now.size {
        patch_vml_size(&out, then.size, now.size)
    } else {
        out
    }
}

/// `element` (a `wp:inline` or `wp:anchor`) with the crop of its picture:
/// the `a:srcRect` in its `blipFill` written for `crop`, or, where it had
/// none, put in right after the `a:blip`. A crop of nothing takes the
/// element out. Nothing else changes.
fn patch_crop(element: &str, crop: [f64; 4]) -> String {
    let tag = |prefix: &str| {
        let mut tag = format!("<{prefix}srcRect");
        for (name, share) in ["l", "t", "r", "b"].iter().zip(crop) {
            let value = (share.clamp(0.0, 1.0) * 100_000.0).round() as i64;
            if value > 0 {
                tag.push_str(&format!(" {name}=\"{value}\""));
            }
        }
        tag.push_str("/>");
        tag
    };
    let none = crop.iter().all(|share| *share <= 0.0);
    if let Some(old) = find_all(element, "srcRect").into_iter().next() {
        let new = if none {
            String::new()
        } else {
            tag(&prefix_of(&element[old.start..old.end]))
        };
        return format!("{}{new}{}", &element[..old.start], &element[old.end..]);
    }
    if none {
        return element.to_owned();
    }
    match find_all(element, "blip").into_iter().next() {
        Some(blip) => format!(
            "{}{}{}",
            &element[..blip.end],
            tag(&prefix_of(&element[blip.start..blip.end])),
            &element[blip.end..]
        ),
        None => element.to_owned(),
    }
}

/// `element` with the text fitting of its text box (`bodyPr`) set: the
/// `a:spAutoFit`, `a:noAutofit` or `a:normAutofit` it has replaced by the
/// one `fit` says, or that one put in (a `bodyPr` that is empty is opened
/// for it).
fn patch_autofit(element: &str, fit: bool) -> String {
    let Some(body) = find_all(element, "bodyPr").into_iter().next() else {
        return element.to_owned();
    };
    let text = &element[body.start..body.end];
    let word = if fit { "spAutoFit" } else { "noAutofit" };
    let a = find_all(element, "graphic")
        .into_iter()
        .next()
        .map_or_else(String::new, |g| prefix_of(&element[g.start..g.end]));
    let found = children(text)
        .into_iter()
        .find(|c| matches!(c.name.as_str(), "spAutoFit" | "noAutofit" | "normAutofit"));
    let new = match found {
        Some(old) => {
            let prefix = prefix_of(&text[old.start..old.end]);
            format!(
                "{}<{prefix}{word}/>{}",
                &text[..old.start],
                &text[old.end..]
            )
        }
        None => {
            let (open, close) = inner(text);
            if open == close && text.ends_with("/>") {
                let head = text[..text.len() - 2].trim_end();
                let name = qualified_name(text);
                format!("{head}><{a}{word}/></{name}>")
            } else {
                format!("{}<{a}{word}/>{}", &text[..close], &text[close..])
            }
        }
    };
    format!("{}{new}{}", &element[..body.start], &element[body.end..])
}

/// `content` with the width and height of the VML shapes in its
/// `mc:Fallback` (the old-format copy of a DrawingML shape) set to `size`
/// (EMU) from `then`: the declarations in their `style` of the sides that
/// changed.
fn patch_vml_size(content: &str, then: (i64, i64), size: (i64, i64)) -> String {
    let Some(fallback) = find_all(content, "Fallback").into_iter().next() else {
        return content.to_owned();
    };
    let region = &content[fallback.start..fallback.end];
    let mut out = String::with_capacity(region.len());
    let mut at = 0;
    while let Some(i) = region[at..].find('<') {
        let start = at + i;
        let Some(len) = region[start..].find('>') else {
            break;
        };
        let tag = &region[start..start + len + 1];
        out.push_str(&region[at..start]);
        let name = qualified_name(tag);
        let local = name.rsplit(':').next().unwrap_or(name);
        let vml = name.contains(':') && matches!(local, "shape" | "rect" | "roundrect" | "oval");
        match attribute(tag, "style").filter(|style| vml && has_size(style)) {
            Some(style) => {
                let mut style = style;
                if then.0 != size.0 {
                    style = set_declaration(&style, "width", size.0);
                }
                if then.1 != size.1 {
                    style = set_declaration(&style, "height", size.1);
                }
                out.push_str(&set_attribute(tag, "style", &style));
            }
            None => out.push_str(tag),
        }
        at = start + len + 1;
    }
    out.push_str(&region[at..]);
    format!(
        "{}{out}{}",
        &content[..fallback.start],
        &content[fallback.end..]
    )
}

fn has_size(style: &str) -> bool {
    let has = |name: &str| {
        style
            .split(';')
            .any(|d| d.split_once(':').is_some_and(|(k, _)| k.trim() == name))
    };
    has("width") && has("height")
}

/// The declaration `name` of a CSS `style` set to `emu` in points.
fn set_declaration(style: &str, name: &str, emu: i64) -> String {
    let points = (emu as f64 / 12_700.0 * 100.0).round() / 100.0;
    style
        .split(';')
        .map(|declaration| match declaration.split_once(':') {
            Some((key, _)) if key.trim() == name => format!("{key}:{points}pt"),
            _ => declaration.to_owned(),
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// The `wp:inline` or `wp:anchor` of `content` the reader reads: the first
/// one, or, where it is in an `mc:AlternateContent`, the first of the
/// branch the reader chooses (the first `mc:Choice` whose required
/// namespaces it understands, else the fallback, else the first choice), so
/// that a drawing whose choice is a kind of drawing we do not model (a
/// chart) is written in its fallback picture, the one that was read.
fn holder(content: &str) -> Option<Span> {
    let first = first_holder(content)?;
    let alternates = find_all(content, "AlternateContent");
    let Some(alternate) = alternates
        .iter()
        .filter(|a| a.start <= first.start && first.end <= a.end)
        .min_by_key(|a| a.end - a.start)
    else {
        return Some(first);
    };
    const UNDERSTOOD: [&str; 10] = [
        "wps", "wpg", "wp14", "w14", "w15", "w16se", "w16cid", "w16", "wpc", "a14",
    ];
    let inside = &content[alternate.start..alternate.end];
    let shift = |spans: Vec<Span>| {
        spans
            .into_iter()
            .map(|span| Span {
                name: span.name,
                start: span.start + alternate.start,
                end: span.end + alternate.start,
            })
            .collect::<Vec<_>>()
    };
    let choices = shift(find_all(inside, "Choice"));
    let understood = |span: &Span| {
        attribute(&content[span.start..span.end], "Requires")
            .is_some_and(|req| req.split_whitespace().all(|p| UNDERSTOOD.contains(&p)))
    };
    let chosen = choices
        .iter()
        .find(|c| understood(c))
        .cloned()
        .or_else(|| shift(find_all(inside, "Fallback")).into_iter().next())
        .or_else(|| choices.first().cloned())?;
    first_holder(&content[chosen.start..chosen.end]).map(|span| Span {
        name: span.name,
        start: span.start + chosen.start,
        end: span.end + chosen.start,
    })
}

/// The first `wp:inline` or `wp:anchor` in `content`.
fn first_holder(content: &str) -> Option<Span> {
    ["inline", "anchor"]
        .iter()
        .filter_map(|name| find_all(content, name).into_iter().next())
        .min_by_key(|span| span.start)
}

fn local(element: &str) -> &str {
    let name = qualified_name(element);
    name.rsplit(':').next().unwrap_or(name)
}

// ---------------------------------------------------------------------------
// Pieces of an anchor
// ---------------------------------------------------------------------------

fn relative_from(from: FloatFrom, horizontal: bool) -> &'static str {
    match (from, horizontal) {
        (FloatFrom::Page, _) => "page",
        (FloatFrom::Margin, _) => "margin",
        (FloatFrom::Column, true) => "column",
        (FloatFrom::Column, false) => "margin",
        (FloatFrom::Text, true) => "character",
        (FloatFrom::Text, false) => "line",
        (FloatFrom::Paragraph, true) => "column",
        (FloatFrom::Paragraph, false) => "paragraph",
    }
}

/// What goes inside `positionH` or `positionV`.
fn axis_content(wp: &str, axis: &FloatAxis, horizontal: bool) -> String {
    match axis.at {
        FloatAt::Offset(offset) => format!("<{wp}posOffset>{offset}</{wp}posOffset>"),
        FloatAt::Start => align(wp, if horizontal { "left" } else { "top" }),
        FloatAt::Center => align(wp, "center"),
        FloatAt::End => align(wp, if horizontal { "right" } else { "bottom" }),
    }
}

fn align(wp: &str, word: &str) -> String {
    format!("<{wp}align>{word}</{wp}align>")
}

fn axis_xml(wp: &str, axis: &FloatAxis, horizontal: bool) -> String {
    let name = if horizontal { "positionH" } else { "positionV" };
    format!(
        "<{wp}{name} relativeFrom=\"{}\">{}</{wp}{name}>",
        relative_from(axis.from, horizontal),
        axis_content(wp, axis, horizontal)
    )
}

/// The wrap element. A tight wrap needs an outline: `polygon` if the model
/// has one, the frame otherwise.
pub(super) fn wrap_xml(
    wp: &str,
    wrap: Wrap,
    side: WrapText,
    polygon: Option<&WrapPolygon>,
) -> String {
    let side = wrap_text_word(side);
    match wrap {
        Wrap::None => format!("<{wp}wrapNone/>"),
        Wrap::Square => format!("<{wp}wrapSquare wrapText=\"{side}\"/>"),
        Wrap::TopAndBottom => format!("<{wp}wrapTopAndBottom/>"),
        Wrap::Tight => {
            let frame = [(0, 0), (0, 21600), (21600, 21600), (21600, 0)];
            let points: Vec<(u16, u16)> =
                polygon.map_or_else(|| frame.to_vec(), |p| p.points().to_vec());
            let mut out =
                format!("<{wp}wrapTight wrapText=\"{side}\"><{wp}wrapPolygon edited=\"0\">");
            for (i, (x, y)) in points.iter().enumerate() {
                let tag = if i == 0 { "start" } else { "lineTo" };
                out.push_str(&format!("<{wp}{tag} x=\"{x}\" y=\"{y}\"/>"));
            }
            // Closed: back to the first point.
            let (x, y) = points[0];
            out.push_str(&format!("<{wp}lineTo x=\"{x}\" y=\"{y}\"/>"));
            out.push_str(&format!("</{wp}wrapPolygon></{wp}wrapTight>"));
            out
        }
    }
}

fn wrap_text_word(side: WrapText) -> &'static str {
    match side {
        WrapText::BothSides => "bothSides",
        WrapText::Left => "left",
        WrapText::Right => "right",
        WrapText::Largest => "largest",
    }
}

const WRAPS: [&str; 5] = [
    "wrapNone",
    "wrapSquare",
    "wrapTight",
    "wrapThrough",
    "wrapTopAndBottom",
];

/// The start tag of `wp:anchor` for `float`; `extra` are attributes of an
/// element it is made from, written as `" name=\"value\""`.
fn anchor_open(wp: &str, float: &Float, extra: &str) -> String {
    let [left, top, right, bottom] = float.distance;
    format!(
        "<{wp}anchor distT=\"{top}\" distB=\"{bottom}\" distL=\"{left}\" distR=\"{right}\" \
simplePos=\"0\" relativeHeight=\"251658240\" behindDoc=\"{}\" locked=\"0\" layoutInCell=\"1\" \
allowOverlap=\"1\"{extra}>",
        u8::from(float.behind)
    )
}

/// A whole `wp:anchor` for a drawing made here: `extent` and `effect`
/// (the extent elements) and `tail` (`docPr`, `cNvGraphicFramePr` and the
/// graphic).
pub(super) fn anchor_xml(wp: &str, float: &Float, extent: &str, tail: &str) -> String {
    format!(
        "{}<{wp}simplePos x=\"0\" y=\"0\"/>{}{}{extent}{}{tail}</{wp}anchor>",
        anchor_open(wp, float, ""),
        axis_xml(wp, &float.x, true),
        axis_xml(wp, &float.y, false),
        wrap_xml(wp, float.wrap, float.wrap_text, float.polygon.as_ref())
    )
}

// ---------------------------------------------------------------------------
// Changing an element
// ---------------------------------------------------------------------------

/// The attributes of the start tag of `element`, as `" name=\"value\""`,
/// without the ones named.
fn attributes_without(element: &str, names: &[&str]) -> String {
    let mut element = element.to_owned();
    for name in names {
        element = remove_attribute(&element, name);
    }
    let (open, _) = inner(&element);
    let tag = &element[..open];
    let rest = &tag[1 + qualified_name(&element).len()..];
    rest.trim_end_matches('>').trim_end_matches('/').to_owned()
}

/// The text of the child of `element` named `name`.
fn child<'e>(element: &'e str, name: &str) -> Option<&'e str> {
    children(element)
        .into_iter()
        .find(|c| c.name == name)
        .map(|c| &element[c.start..c.end])
}

const DEFAULT_EFFECT: &str = "effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"";

/// A `wp:inline` for the parts of a `wp:anchor` that stay, or a `wp:anchor`
/// for those of a `wp:inline` (`new` says which; the parts are the extent,
/// the effect extent, the document properties, the frame locks and the
/// graphic). Attributes the old element had that belong to both (extension
/// ids) stay.
fn inline_to_anchor(element: &str, float: &Float) -> String {
    let wp = prefix_of(element);
    let attrs = attributes_without(element, &["distT", "distB", "distL", "distR"]);
    let extent = child(element, "extent").unwrap_or("").to_owned();
    let effect = child(element, "effectExtent")
        .map_or_else(|| format!("<{wp}{DEFAULT_EFFECT}/>"), str::to_owned);
    let tail: String = ["docPr", "cNvGraphicFramePr", "graphic"]
        .iter()
        .filter_map(|name| child(element, name))
        .collect();
    format!(
        "{}<{wp}simplePos x=\"0\" y=\"0\"/>{}{}{extent}{effect}{}{tail}</{wp}anchor>",
        anchor_open(&wp, float, &attrs),
        axis_xml(&wp, &float.x, true),
        axis_xml(&wp, &float.y, false),
        wrap_xml(&wp, float.wrap, float.wrap_text, float.polygon.as_ref())
    )
}

fn anchor_to_inline(element: &str) -> String {
    let wp = prefix_of(element);
    let attrs = attributes_without(
        element,
        &[
            "distT",
            "distB",
            "distL",
            "distR",
            "simplePos",
            "relativeHeight",
            "behindDoc",
            "locked",
            "layoutInCell",
            "allowOverlap",
        ],
    );
    let parts: String = [
        "extent",
        "effectExtent",
        "docPr",
        "cNvGraphicFramePr",
        "graphic",
    ]
    .iter()
    .filter_map(|name| child(element, name))
    .collect();
    format!(
        "<{wp}inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"{attrs}>{parts}</{wp}inline>"
    )
}

/// The `wp:anchor` with the parts that differ between `then` and `now`
/// written again. Where `then` is not known everything is.
fn patch_anchor(element: &str, then: Option<&Float>, now: &Float) -> String {
    let wp = prefix_of(element);
    let mut out = element.to_owned();
    if then.is_none_or(|t| t.behind != now.behind) {
        out = set_attribute(&out, "behindDoc", if now.behind { "1" } else { "0" });
    }
    if then.is_none_or(|t| t.distance != now.distance) {
        let [left, top, right, bottom] = now.distance;
        for (name, value) in [
            ("distT", top),
            ("distB", bottom),
            ("distL", left),
            ("distR", right),
        ] {
            out = set_attribute(&out, name, &value.to_string());
        }
    }
    if then.is_none_or(|t| t.x != now.x) {
        out = replace_axis(&out, &wp, &now.x, true, then.map(|t| t.x.from));
    }
    if then.is_none_or(|t| t.y != now.y) {
        out = replace_axis(&out, &wp, &now.y, false, then.map(|t| t.y.from));
    }
    if then.is_none_or(|t| t.wrap != now.wrap || t.polygon != now.polygon) {
        out = replace_wrap(&out, &wp, now.wrap, now.wrap_text, now.polygon.as_ref());
    } else if then.is_some_and(|t| t.wrap_text != now.wrap_text) {
        out = set_wrap_side(&out, now.wrap_text);
    }
    out
}

/// `positionH` or `positionV` for `axis`. Where the reference is the one
/// the file had, its start tag stays as written (the file may say
/// `leftMargin` where the model says page).
fn replace_axis(
    element: &str,
    wp: &str,
    axis: &FloatAxis,
    horizontal: bool,
    was: Option<FloatFrom>,
) -> String {
    let name = if horizontal { "positionH" } else { "positionV" };
    let found = children(element).into_iter().find(|c| c.name == name);
    let new = match (&found, was) {
        (Some(old), Some(from)) if from == axis.from => {
            let text = &element[old.start..old.end];
            let (open, close) = inner(text);
            if text[..open].ends_with("/>") {
                axis_xml(wp, axis, horizontal)
            } else {
                format!(
                    "{}{}{}",
                    &text[..open],
                    axis_content(wp, axis, horizontal),
                    &text[close..]
                )
            }
        }
        _ => axis_xml(wp, axis, horizontal),
    };
    put(
        element,
        found,
        &new,
        if horizontal {
            &["positionV", "extent"]
        } else {
            &["extent"]
        },
    )
}

/// The wrap element as it is, with only the side text goes on changed
/// (a polygon or other attributes it has stay).
fn set_wrap_side(element: &str, side: WrapText) -> String {
    let Some(old) = children(element)
        .into_iter()
        .find(|c| WRAPS.contains(&c.name.as_str()))
    else {
        return element.to_owned();
    };
    let changed = set_attribute(
        &element[old.start..old.end],
        "wrapText",
        wrap_text_word(side),
    );
    format!("{}{changed}{}", &element[..old.start], &element[old.end..])
}

fn replace_wrap(
    element: &str,
    wp: &str,
    wrap: Wrap,
    side: WrapText,
    polygon: Option<&WrapPolygon>,
) -> String {
    let found = children(element)
        .into_iter()
        .find(|c| WRAPS.contains(&c.name.as_str()));
    put(
        element,
        found,
        &wrap_xml(wp, wrap, side, polygon),
        &["docPr", "cNvGraphicFramePr", "graphic"],
    )
}

/// `new` in place of the child `found`, or before the first child named in
/// `before` (at the end of the element if none).
fn put(element: &str, found: Option<Span>, new: &str, before: &[&str]) -> String {
    if let Some(old) = found {
        return format!("{}{new}{}", &element[..old.start], &element[old.end..]);
    }
    let at = children(element)
        .into_iter()
        .find(|c| before.contains(&c.name.as_str()))
        .map_or_else(|| inner(element).1, |c| c.start);
    format!("{}{new}{}", &element[..at], &element[at..])
}

/// The attribute `name` of the first element in `element` that has it:
/// for finding a picture's relationship id.
pub(super) fn first_attribute(
    element: &str,
    local_name: &str,
    attribute_name: &str,
) -> Option<String> {
    let span = find_all(element, local_name).into_iter().next()?;
    attribute(&element[span.start..span.end], attribute_name)
}

#[cfg(test)]
mod wrap_side_tests {
    use super::*;

    #[test]
    fn only_the_side_is_rewritten_when_only_the_side_changed() {
        let element = r#"<wp:anchor behindDoc="0"><wp:wrapTight wrapText="bothSides"><wp:wrapPolygon edited="1"><wp:start x="3" y="4"/></wp:wrapPolygon></wp:wrapTight><wp:docPr id="1"/></wp:anchor>"#;
        let out = set_wrap_side(element, WrapText::Right);
        assert_eq!(out, element.replace("bothSides", "right"));
        // A wrap that has no side yet gets one.
        let out = set_wrap_side(
            r#"<wp:anchor><wp:wrapSquare/><wp:docPr id="1"/></wp:anchor>"#,
            WrapText::Left,
        );
        assert!(out.contains(r#"<wp:wrapSquare wrapText="left"/>"#), "{out}");
        assert_eq!(
            wrap_xml("wp:", Wrap::Square, WrapText::Largest, None),
            r#"<wp:wrapSquare wrapText="largest"/>"#
        );
    }
}
