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
//! `a:noAutofit`. The size, the position, the wrap and the order against
//! the text of a drawing that has a VML copy (`mc:Fallback`) are written in
//! the copy's `style` and `w10:wrap` as well.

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
    } else {
        patch_vml(&out, then, now)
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
///
/// The place and the wrap follow too: where the horizontal or vertical
/// position, the side of the text, the wrap distances or the order against
/// the text changed, the declarations of the shape's `style` that say so
/// are written again (and the others kept), and the `w10:wrap` element is
/// written again (put in, where the shape had none and the file uses the
/// prefix, or taken out).
fn patch_vml(content: &str, then: &Drawing, now: &Drawing) -> String {
    let (size_then, size) = (then.size, now.size);
    let place = place_edit(then.float.as_ref(), now.float.as_ref());
    if size_then == size && place.is_none() {
        return content.to_owned();
    }
    let Some(fallback) = find_all(content, "Fallback").into_iter().next() else {
        return content.to_owned();
    };
    let region = &content[fallback.start..fallback.end];
    let new_wrap = |prefix: &str| {
        now.float
            .as_ref()
            .and_then(|f| super::boxes::vml_wrap(prefix, f))
    };
    let mut out = String::with_capacity(region.len());
    let mut at = 0;
    // A shape that was opened and has had no `w10:wrap` yet.
    let mut waiting = false;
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
        if let Some(edit) = &place
            && edit.wrap
            && name.contains(':')
            && local == "wrap"
        {
            waiting = false;
            let prefix = &name[..name.len() - local.len()];
            out.push_str(&new_wrap(prefix).unwrap_or_default());
        } else if let Some(edit) = &place
            && edit.wrap
            && waiting
            && tag.starts_with("</")
            && name.contains(':')
            && matches!(local, "shape" | "rect" | "roundrect" | "oval")
        {
            waiting = false;
            if region.contains("w10:") {
                out.push_str(&new_wrap("w10:").unwrap_or_default());
            }
            out.push_str(tag);
        } else {
            match attribute(tag, "style").filter(|style| vml && has_size(style)) {
                Some(style) => {
                    let mut style = style;
                    if size_then.0 != size.0 {
                        style = set_declaration(&style, "width", size.0);
                    }
                    if size_then.1 != size.1 {
                        style = set_declaration(&style, "height", size.1);
                    }
                    if let Some(edit) = &place {
                        style = edit.apply(&style);
                        waiting = edit.wrap && !tag.ends_with("/>");
                    }
                    out.push_str(&set_attribute(tag, "style", &style));
                }
                None => out.push_str(tag),
            }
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

/// What a change of place does to the `style` of a VML shape.
struct PlaceEdit {
    /// Declarations taken out.
    remove: Vec<&'static str>,
    /// Declarations put in (name, value).
    add: Vec<(String, String)>,
    /// The `w10:wrap` element changes.
    wrap: bool,
}

impl PlaceEdit {
    fn apply(&self, style: &str) -> String {
        if self.remove.is_empty() && self.add.is_empty() {
            return style.to_owned();
        }
        // A declaration that is put in again stays where it was.
        let mut used = vec![false; self.add.len()];
        let mut out: Vec<String> = Vec::new();
        for declaration in style.split(';').filter(|d| !d.trim().is_empty()) {
            let Some((key, _)) = declaration.split_once(':') else {
                out.push(declaration.to_owned());
                continue;
            };
            let key = key.trim();
            if let Some(i) = self.add.iter().position(|(k, _)| k == key) {
                if !used[i] {
                    used[i] = true;
                    out.push(format!("{key}:{}", self.add[i].1));
                }
            } else if !self.remove.contains(&key) {
                out.push(declaration.to_owned());
            }
        }
        for (i, (k, v)) in self.add.iter().enumerate() {
            if !used[i] {
                out.push(format!("{k}:{v}"));
            }
        }
        out.join(";")
    }
}

const HORIZONTAL: [&str; 3] = [
    "margin-left",
    "mso-position-horizontal",
    "mso-position-horizontal-relative",
];
const VERTICAL: [&str; 3] = [
    "margin-top",
    "mso-position-vertical",
    "mso-position-vertical-relative",
];
const DISTANCES: [&str; 4] = [
    "mso-wrap-distance-left",
    "mso-wrap-distance-top",
    "mso-wrap-distance-right",
    "mso-wrap-distance-bottom",
];

/// The edit of a VML shape's style for a drawing that went from `then` to
/// `now`; `None` when nothing about the place or the wrap changed.
fn place_edit(then: Option<&Float>, now: Option<&Float>) -> Option<PlaceEdit> {
    use super::boxes::{vml_distance, vml_position, vml_z_index};
    let declarations = |text: &str| -> Vec<(String, String)> {
        text.split(';')
            .filter_map(|d| d.split_once(':'))
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect()
    };
    if then == now {
        return None;
    }
    let mut edit = PlaceEdit {
        remove: Vec::new(),
        add: Vec::new(),
        wrap: false,
    };
    let wrap_of = |f: Option<&Float>| f.map(|f| (f.wrap, f.wrap_text));
    edit.wrap = wrap_of(then) != wrap_of(now);
    match (then, now) {
        (_, None) => {
            edit.remove.push("position");
            for names in [
                &HORIZONTAL[..],
                &VERTICAL[..],
                &["z-index"][..],
                &DISTANCES[..],
            ] {
                edit.remove.extend_from_slice(names);
            }
        }
        (None, Some(f)) => {
            edit.remove.push("position");
            for names in [
                &HORIZONTAL[..],
                &VERTICAL[..],
                &["z-index"][..],
                &DISTANCES[..],
            ] {
                edit.remove.extend_from_slice(names);
            }
            edit.add.push(("position".into(), "absolute".into()));
            for (axis, horizontal) in [(&f.x, true), (&f.y, false)] {
                let (place, from) = vml_position(axis, horizontal);
                edit.add.extend(declarations(&place));
                edit.add.extend(declarations(&from));
            }
            edit.add.extend(declarations(&vml_z_index(f.behind)));
            edit.add.extend(declarations(&vml_distance(&f.distance)));
        }
        (Some(a), Some(b)) => {
            for (was, is, names, horizontal) in [
                (&a.x, &b.x, &HORIZONTAL, true),
                (&a.y, &b.y, &VERTICAL, false),
            ] {
                let (place, from) = vml_position(is, horizontal);
                if was.at != is.at {
                    edit.remove.extend_from_slice(&names[..2]);
                    edit.add.extend(declarations(&place));
                }
                if was.from != is.from {
                    edit.remove.push(names[2]);
                    edit.add.extend(declarations(&from));
                }
            }
            if a.behind != b.behind {
                edit.remove.push("z-index");
                edit.add.extend(declarations(&vml_z_index(b.behind)));
            }
            if a.distance != b.distance {
                edit.remove.extend_from_slice(&DISTANCES);
                edit.add.extend(declarations(&vml_distance(&b.distance)));
            }
        }
    }
    (!edit.remove.is_empty() || edit.wrap).then_some(edit)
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
            let name = if polygon.is_some_and(WrapPolygon::is_through) {
                "wrapThrough"
            } else {
                "wrapTight"
            };
            let mut out = format!("<{wp}{name} wrapText=\"{side}\"><{wp}wrapPolygon edited=\"0\">");
            for (i, (x, y)) in points.iter().enumerate() {
                let tag = if i == 0 { "start" } else { "lineTo" };
                out.push_str(&format!("<{wp}{tag} x=\"{x}\" y=\"{y}\"/>"));
            }
            // Closed: back to the first point.
            let (x, y) = points[0];
            out.push_str(&format!("<{wp}lineTo x=\"{x}\" y=\"{y}\"/>"));
            out.push_str(&format!("</{wp}wrapPolygon></{wp}{name}>"));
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
