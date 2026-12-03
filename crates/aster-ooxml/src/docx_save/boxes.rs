//! Text boxes whose text was edited.
//!
//! The content of a text box is `w:txbxContent`, usually present twice in a
//! drawing: in the DrawingML shape (`wps:txbx`, inside `mc:Choice`) and again
//! in the VML fallback (`v:textbox`, inside `mc:Fallback`); an old file has
//! only the VML form (`w:pict`). The reader takes the first copy, the model
//! has one box.
//!
//! When the blocks of a box are not what was read, the first copy is
//! spliced like the body is: its paragraphs that are as read stay as they
//! were, changed ones are rewritten, made ones are written. Every other
//! copy of the same box is brought in step *by bytes*: where it has as many
//! blocks as the first copy had, the blocks that are as they were are left
//! alone and the ones that changed are replaced by what the first copy now
//! has; otherwise the whole content is replaced by the first copy's new
//! content. So no copy keeps the old text, and a copy the edit did not touch
//! is not rewritten. A box that was not edited is not looked at: its run's
//! bytes are copied.
//!
//! **A box made here** (or pasted from another file; the shell prepares such
//! a paste with `aster_writer::edit::for_other_document`, which leaves out
//! what this saver cannot write, so that nothing pasted is dropped on
//! saving) is written from the model: an `mc:AlternateContent` whose `mc:Choice Requires="wps"` holds a
//! `w:drawing` with a `wp:anchor` (or a `wp:inline` when it sits in the
//! line) and a `wps:wsp`, and whose `mc:Fallback` holds the same box in the
//! old VML form (`w:pict`, `v:rect`, `v:textbox`) with its size, place,
//! wrap, fill, outline and text, as Word writes it, for Word 2007 and the
//! programs that read only that. Both copies are written from the model
//! whenever the box is saved, so a later change to its text or its frame is
//! in both. A shape without text made here (a new shape) is the DrawingML
//! choice alone. The namespaces they need and the root element does not
//! declare (`mc`, `wps`, `v`, `w10`, and `wp` and `a` where missing) are
//! declared on the `mc:AlternateContent` element itself, so the root element
//! and every other byte of the part stay as they were; no `mc:Ignorable` is
//! needed, because nothing here is an extension that may be ignored: the
//! choice says what it requires and the fallback is Word 2007's own
//! vocabulary. Its content is written like any blocks that have no place in
//! the file yet.

use std::sync::Arc;

use aster_writer::graphic::{
    Arrow, ArrowKind, ArrowSize, BoxShape, Dash, Geometry, Outline, Xform,
};
use aster_writer::{Drawing, DrawingContent, Inline, Rgba, TextBox};

use super::{
    A_NS, MC_NS, Saver, WP_NS, WPS_NS, children, escape_attribute, find_all, hex, inner,
    prefix_for, root_tag,
};
use crate::xml_edit::Span;

/// When a run's drawing is the text box that was read with other text:
/// what it was and what it is.
pub(super) fn box_edit<'d>(
    then: &'d Drawing,
    now: &'d Drawing,
) -> Option<(&'d TextBox, &'d TextBox)> {
    let (DrawingContent::TextBox(a), DrawingContent::TextBox(b)) = (&then.content, &now.content)
    else {
        return None;
    };
    (a.blocks != b.blocks).then_some((a, b))
}

/// The drawing of `now` is the one that was read as `then`: the same, the
/// same box with other text (or fitting its text no longer), or the same
/// picture with another crop.
pub(super) fn same_drawing(then: &Drawing, now: &Drawing) -> bool {
    if then.content == now.content {
        return true;
    }
    match (&then.content, &now.content) {
        // The fill and the line are patched into the bytes (`shapes.rs`).
        (DrawingContent::TextBox(a), DrawingContent::TextBox(b)) => a.insets == b.insets,
        (DrawingContent::Picture(a), DrawingContent::Picture(b)) => {
            Arc::ptr_eq(&a.image, &b.image) || a.image == b.image
        }
        _ => super::shapes::same_graphic(then, now),
    }
}

/// The first spans of `spans` that do not lie inside an earlier one.
fn outermost(spans: Vec<Span>) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    for span in spans {
        if out.last().is_none_or(|last| span.start >= last.end) {
            out.push(span);
        }
    }
    out
}

/// The children (blocks) of the content `xml`, with their byte ranges in it.
fn blocks_of(xml: &str) -> Vec<Span> {
    const OPEN: &str = "<x>";
    let wrapped = format!("{OPEN}{xml}</x>");
    children(&wrapped)
        .into_iter()
        .filter(|c| !c.name.is_empty())
        .map(|c| Span {
            name: c.name,
            start: c.start - OPEN.len(),
            end: c.end - OPEN.len(),
        })
        .collect()
}

/// `copy`, another copy of the content whose first copy was `old` and is now
/// `new`.
fn sync_copy(old: &str, new: &str, copy: &str) -> String {
    let (po, pn, pc) = (blocks_of(old), blocks_of(new), blocks_of(copy));
    let same_shape =
        po.len() == pc.len() && po.iter().zip(&pc).all(|(a, b)| a.name == b.name) && !pc.is_empty();
    if !same_shape {
        return new.to_owned();
    }
    let mut out = String::new();
    out.push_str(&copy[..pc[0].start]);
    let mut from = 0;
    for block in &pn {
        let bytes = &new[block.start..block.end];
        let same = (from..po.len()).find(|&i| &old[po[i].start..po[i].end] == bytes);
        match same {
            Some(i) => {
                out.push_str(&copy[pc[i].start..pc[i].end]);
                from = i + 1;
            }
            None => out.push_str(bytes),
        }
    }
    out.push_str(&copy[pc[pc.len() - 1].end..]);
    out
}

impl Saver<'_> {
    /// The run element at `range`, a drawing with a text box, written for
    /// the box now having other blocks: every copy of its content spliced as
    /// described above. The element as it was when it has no content to
    /// write into.
    pub(super) fn with_box_text(
        &mut self,
        range: &std::ops::Range<usize>,
        then: &TextBox,
        now: &TextBox,
    ) -> String {
        let Some(element) = self.slice(range) else {
            return String::new();
        };
        let spans = outermost(find_all(element, "txbxContent"));
        let Some(first) = spans.first() else {
            return element.to_owned();
        };
        let (open, close) = inner(&element[first.start..first.end]);
        if open == close && element[first.start..first.end].ends_with("/>") {
            return element.to_owned();
        }
        let (start, end) = (first.start + open, first.start + close);
        let region = range.start + start..range.start + end;
        let old = &element[start..end];
        let new = self.container(region, &then.blocks, &now.blocks);
        let mut out = String::with_capacity(element.len() + new.len());
        out.push_str(&element[..start]);
        out.push_str(&new);
        let mut at = end;
        for copy in &spans[1..] {
            let (open, close) = inner(&element[copy.start..copy.end]);
            if open == close && element[copy.start..copy.end].ends_with("/>") {
                continue;
            }
            let (start, end) = (copy.start + open, copy.start + close);
            out.push_str(&element[at..start]);
            out.push_str(&sync_copy(old, &new, &element[start..end]));
            at = end;
        }
        out.push_str(&element[at..]);
        out
    }

    /// The `wps:txbx` for a shape in `content` (the children of its run) that
    /// was given text: the blocks written from the model, which have no place
    /// in the file yet. `None` where the content has no shape.
    pub(super) fn shape_text_xml(&mut self, content: &str, text_box: &TextBox) -> Option<String> {
        let wps = super::shapes::shape_prefix(content)?;
        let w = self.w.clone();
        let mut paragraphs = String::new();
        for block in &text_box.blocks {
            paragraphs.push_str(&self.block_elsewhere(block));
        }
        Some(format!(
            "<{wps}txbx><{w}txbxContent>{paragraphs}</{w}txbxContent></{wps}txbx>"
        ))
    }

    /// For a run read from the file: whether it is a text box with other
    /// text than it was read with.
    pub(super) fn box_change<'d>(
        &'d self,
        run: &'d aster_writer::Run,
        key: &super::RunKey,
    ) -> Option<(&'d TextBox, &'d TextBox)> {
        let (Inline::Drawing(now), Some(then)) = (&run.kind, self.drawings.get(key)) else {
            return None;
        };
        box_edit(then, now)
    }

    /// The run content for a text box that has no element in the file: see
    /// the module documentation. `None` for a box with nothing to write.
    pub(super) fn text_box_xml(&mut self, drawing: &Drawing, text_box: &TextBox) -> Option<String> {
        let mut paragraphs = String::new();
        for block in &text_box.blocks {
            paragraphs.push_str(&self.block_elsewhere(block));
        }
        self.wsp_content(
            drawing,
            Some((text_box, &paragraphs)),
            text_box.shape.as_deref(),
        )
    }

    /// The run content for a shape without text that has no element in the
    /// file (a new shape).
    pub(super) fn new_shape_xml(&mut self, drawing: &Drawing, shape: &BoxShape) -> Option<String> {
        self.wsp_content(drawing, None, Some(shape))
    }

    /// The namespace prefixes a drawing made here needs, and the
    /// declarations of those the root element does not have, which the
    /// `mc:AlternateContent` element carries.
    fn drawing_names(&mut self, vml: bool) -> Names {
        let mut declared = String::new();
        let root = root_tag(self.text).to_owned();
        let mut prefix = |uri: &str, preferred: &str| -> String {
            if let Some(found) = prefix_for(self.text, uri) {
                return found;
            }
            let name = std::iter::once(preferred.to_owned())
                .chain((1..).map(|n| format!("{preferred}{n}")))
                .find(|name| {
                    !root.contains(&format!("xmlns:{name}="))
                        && !declared.contains(&format!("xmlns:{name}="))
                })
                .expect("some name is free");
            declared.push_str(&format!(" xmlns:{name}=\"{uri}\""));
            format!("{name}:")
        };
        let mc = prefix(MC_NS, "mc");
        let wps = prefix(WPS_NS, "wps");
        let (v, w10) = if vml {
            (prefix(V_NS, "v"), prefix(W10_NS, "w10"))
        } else {
            (String::new(), String::new())
        };
        // `wp` and `a` are those of the pictures: where the root does not
        // declare them, this element does.
        for (name, uri) in &self.undeclared {
            if (uri == &WP_NS || uri == &A_NS) && !declared.contains(&format!("xmlns:{name}=")) {
                declared.push_str(&format!(" xmlns:{name}=\"{uri}\""));
            }
        }
        Names {
            mc,
            wps,
            v,
            w10,
            declared,
        }
    }

    /// `mc:AlternateContent` for a `wps:wsp` made here: the DrawingML choice
    /// and, for a text box, the old-format copy (see the module
    /// documentation). `text` is the box's text with its paragraphs written;
    /// `shape` how it is drawn when it is more than a rectangle.
    fn wsp_content(
        &mut self,
        drawing: &Drawing,
        text: Option<(&TextBox, &str)>,
        shape: Option<&BoxShape>,
    ) -> Option<String> {
        let (w, wp, a) = (self.w.clone(), self.wp.clone(), self.a.clone());
        let names = self.drawing_names(text.is_some());
        let Names {
            mc, wps, declared, ..
        } = &names;
        self.next_docpr += 1;
        let id = self.next_docpr;
        let (cx, cy) = (drawing.size.0.max(0), drawing.size.1.max(0));
        let descr = drawing.alt.as_deref().map_or(String::new(), |alt| {
            format!(" descr=\"{}\"", escape_attribute(alt))
        });
        // What the shape looks like: the shape where there is one, the
        // box's own fill and line otherwise.
        let (fill, line) = match (shape, text) {
            (Some(shape), _) => (shape.look.fill, shape.look.line.as_ref().map(LineOut::of)),
            (None, Some((text_box, _))) => (
                text_box.fill,
                text_box.line.as_ref().map(|border| LineOut {
                    color: border.color.unwrap_or([0, 0, 0, 255]),
                    width: (f64::from(border.width.max(0.0)) * 12_700.0).round() as i64,
                    dash: Dash::Solid,
                    head: None,
                    tail: None,
                }),
            ),
            (None, None) => (None, None),
        };
        let fill_xml = match fill {
            Some(color) => super::shapes::solid_fill(&a, color),
            None => format!("<{a}noFill/>"),
        };
        let line_xml = ln_xml(&a, line.as_ref());
        let geometry = geometry_xml(&a, shape);
        let turn = shape.map_or(String::new(), |shape| xfrm_attributes(shape.xform));
        let extent = format!(
            "<{wp}extent cx=\"{cx}\" cy=\"{cy}\"/><{wp}effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>"
        );
        let (name, nv, txbx, body) = match text {
            Some((text_box, paragraphs)) => {
                let [left, top, right, bottom] = text_box.insets;
                let fit = if text_box.autofit {
                    "spAutoFit"
                } else {
                    "noAutofit"
                };
                (
                    "Text Box",
                    format!("<{wps}cNvSpPr txBox=\"1\"/>"),
                    format!("<{wps}txbx><{w}txbxContent>{paragraphs}</{w}txbxContent></{wps}txbx>"),
                    format!(
                        "<{wps}bodyPr rot=\"0\" vert=\"horz\" wrap=\"square\" lIns=\"{left}\" tIns=\"{top}\" rIns=\"{right}\" \
bIns=\"{bottom}\" anchor=\"t\" anchorCtr=\"0\"><{a}{fit}/></{wps}bodyPr>"
                    ),
                )
            }
            None => (
                "Shape",
                format!("<{wps}cNvSpPr/>"),
                String::new(),
                format!("<{wps}bodyPr/>"),
            ),
        };
        let tail = format!(
            "<{wp}docPr id=\"{id}\" name=\"{name} {id}\"{descr}/><{wp}cNvGraphicFramePr/>\
<{a}graphic><{a}graphicData uri=\"{WPS_NS}\"><{wps}wsp>{nv}\
<{wps}spPr><{a}xfrm{turn}><{a}off x=\"0\" y=\"0\"/><{a}ext cx=\"{cx}\" cy=\"{cy}\"/></{a}xfrm>\
{geometry}{fill_xml}{line_xml}</{wps}spPr>{txbx}{body}</{wps}wsp>\
</{a}graphicData></{a}graphic>"
        );
        let holder = match &drawing.float {
            Some(float) => super::drawing::anchor_xml(&wp, float, &extent, &tail),
            None => format!(
                "<{wp}inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">{extent}{tail}</{wp}inline>"
            ),
        };
        let fallback = match text {
            Some((text_box, paragraphs)) => {
                let copy = vml_copy(
                    &names,
                    drawing,
                    text_box,
                    fill,
                    line.as_ref(),
                    paragraphs,
                    id,
                    &w,
                );
                format!("<{mc}Fallback>{copy}</{mc}Fallback>")
            }
            None => String::new(),
        };
        Some(format!(
            "<{mc}AlternateContent{declared}><{mc}Choice Requires=\"wps\"><{w}drawing>{holder}</{w}drawing></{mc}Choice>{fallback}</{mc}AlternateContent>"
        ))
    }
}

const V_NS: &str = "urn:schemas-microsoft-com:vml";
const W10_NS: &str = "urn:schemas-microsoft-com:office:word";

/// The prefixes of the namespaces a drawing made here uses, and the
/// declarations its element carries.
struct Names {
    mc: String,
    wps: String,
    v: String,
    w10: String,
    declared: String,
}

/// An outline as it is written.
struct LineOut {
    color: Rgba,
    /// EMU.
    width: i64,
    dash: Dash,
    head: Option<Arrow>,
    tail: Option<Arrow>,
}

impl LineOut {
    fn of(outline: &Outline) -> LineOut {
        LineOut {
            color: outline.color,
            width: (outline.width.max(0.0) * 12_700.0).round() as i64,
            dash: outline.dash,
            head: outline.head,
            tail: outline.tail,
        }
    }
}

/// `a:ln` for an outline: its width in EMU and its colour, how it is dashed
/// where it is not solid and its arrow heads; none draws no line.
fn ln_xml(a: &str, line: Option<&LineOut>) -> String {
    let Some(line) = line else {
        return format!("<{a}ln><{a}noFill/></{a}ln>");
    };
    let mut out = format!(
        "<{a}ln w=\"{}\"><{a}solidFill><{a}srgbClr val=\"{}\"/></{a}solidFill>",
        line.width,
        hex(line.color)
    );
    if line.dash != Dash::Solid {
        out.push_str(&format!(
            "<{a}prstDash val=\"{}\"/>",
            super::shapes::dash_name(line.dash)
        ));
    }
    for (tag, end) in [("headEnd", line.head), ("tailEnd", line.tail)] {
        if let Some(arrow) = end {
            let kind = match arrow.kind {
                ArrowKind::Triangle => "triangle",
                ArrowKind::Arrow => "arrow",
                ArrowKind::Stealth => "stealth",
                ArrowKind::Oval => "oval",
                ArrowKind::Diamond => "diamond",
            };
            let size = |size: ArrowSize| match size {
                ArrowSize::Small => "sm",
                ArrowSize::Medium => "med",
                ArrowSize::Large => "lg",
            };
            out.push_str(&format!(
                "<{a}{tag} type=\"{kind}\" w=\"{}\" len=\"{}\"/>",
                size(arrow.width),
                size(arrow.length)
            ));
        }
    }
    out.push_str(&format!("</{a}ln>"));
    out
}

/// The geometry element: the preset of `shape` with its adjust values, a
/// rectangle for no shape or custom geometry (which is not written).
fn geometry_xml(a: &str, shape: Option<&BoxShape>) -> String {
    let (name, adjust) = match shape.map(|s| &s.look.geometry) {
        Some(Geometry::Preset { name, adjust }) => (name.as_str(), adjust.as_slice()),
        _ => ("rect", &[][..]),
    };
    let mut list = String::new();
    for (key, value) in adjust.iter().take(16) {
        if value.is_finite() {
            list.push_str(&format!(
                "<{a}gd name=\"{}\" fmla=\"val {}\"/>",
                escape_attribute(key),
                value.round() as i64
            ));
        }
    }
    format!(
        "<{a}prstGeom prst=\"{}\"><{a}avLst>{list}</{a}avLst></{a}prstGeom>",
        escape_attribute(name)
    )
}

/// The attributes of an `a:xfrm` for a turn and flips.
fn xfrm_attributes(xform: Xform) -> String {
    let mut out = String::new();
    if xform.rotation != 0.0 && xform.rotation.is_finite() {
        out.push_str(&format!(
            " rot=\"{}\"",
            (xform.rotation * 60_000.0).round() as i64
        ));
    }
    if xform.flip_h {
        out.push_str(" flipH=\"1\"");
    }
    if xform.flip_v {
        out.push_str(" flipV=\"1\"");
    }
    out
}

/// Points as VML writes them.
fn pt(emu: i64) -> String {
    let points = (emu as f64 / 12_700.0 * 100.0).round() / 100.0;
    format!("{points}pt")
}

/// The old-format copy of a text box made here: a `w:pict` with a
/// `v:rect` that has the size, the place, the wrap, the fill, the outline
/// and the text of the box.
#[allow(clippy::too_many_arguments)]
fn vml_copy(
    names: &Names,
    drawing: &Drawing,
    text_box: &TextBox,
    fill: Option<Rgba>,
    line: Option<&LineOut>,
    paragraphs: &str,
    id: u32,
    w: &str,
) -> String {
    let Names { v, w10, .. } = names;
    let mut style = String::new();
    let mut wrap = String::new();
    if let Some(float) = &drawing.float {
        style.push_str("position:absolute;");
        let (left, left_from) = vml_position(&float.x, true);
        let (top, top_from) = vml_position(&float.y, false);
        style.push_str(&left);
        style.push_str(&top);
        style.push_str(&format!(
            "width:{};height:{};{}",
            pt(drawing.size.0),
            pt(drawing.size.1),
            vml_z_index(float.behind)
        ));
        style.push_str(&vml_distance(&float.distance));
        style.push_str(&left_from);
        style.push_str(&top_from);
        wrap = vml_wrap(w10, float).unwrap_or_default();
    } else {
        style.push_str(&format!(
            "width:{};height:{};",
            pt(drawing.size.0),
            pt(drawing.size.1)
        ));
    }
    style.push_str("v-text-anchor:top");
    let [left, top, right, bottom] = text_box.insets;
    let fit = if text_box.autofit {
        " style=\"mso-fit-shape-to-text:t\""
    } else {
        ""
    };
    let colours = format!(
        "{} {}",
        match fill {
            Some(color) => format!("fillcolor=\"#{}\"", hex(color)),
            None => "filled=\"f\"".to_owned(),
        },
        match line {
            Some(line) => format!(
                "strokecolor=\"#{}\" strokeweight=\"{}\"",
                hex(line.color),
                pt(line.width)
            ),
            None => "stroked=\"f\"".to_owned(),
        }
    );
    format!(
        "<{w}pict><{v}rect id=\"Text Box {id}\" style=\"{style}\" {colours}>\
<{v}textbox inset=\"{},{},{},{}\"{fit}><{w}txbxContent>{paragraphs}</{w}txbxContent></{v}textbox>{wrap}</{v}rect></{w}pict>",
        pt(left),
        pt(top),
        pt(right),
        pt(bottom)
    )
}

/// The `style` declarations (each ending in `;`) that put a floating
/// drawing on one axis in the old format: where, and what from.
pub(super) fn vml_position(axis: &aster_writer::FloatAxis, horizontal: bool) -> (String, String) {
    use aster_writer::{FloatAt, FloatFrom};
    let (margin, start, end) = if horizontal {
        ("margin-left", "left", "right")
    } else {
        ("margin-top", "top", "bottom")
    };
    let place = match axis.at {
        FloatAt::Offset(emu) => format!("{margin}:{};", pt(emu)),
        FloatAt::Start => format!("mso-position-{}:{start};", margin_axis(margin)),
        FloatAt::Center => format!("mso-position-{}:center;", margin_axis(margin)),
        FloatAt::End => format!("mso-position-{}:{end};", margin_axis(margin)),
    };
    let from = if horizontal {
        match axis.from {
            FloatFrom::Page => "page",
            FloatFrom::Margin => "margin",
            FloatFrom::Text => "char",
            FloatFrom::Column | FloatFrom::Paragraph => "text",
        }
    } else {
        match axis.from {
            FloatFrom::Page => "page",
            FloatFrom::Margin | FloatFrom::Column => "margin",
            FloatFrom::Text => "line",
            FloatFrom::Paragraph => "text",
        }
    };
    let relative = format!("mso-position-{}-relative:{from};", margin_axis(margin));
    (place, relative)
}

/// The `z-index` declaration: under the text or over it.
pub(super) fn vml_z_index(behind: bool) -> String {
    format!(
        "z-index:{};",
        if behind { -251_657_216 } else { 251_659_264 }
    )
}

/// The four wrap distances as `style` declarations.
pub(super) fn vml_distance(distance: &[i64; 4]) -> String {
    let [left, top, right, bottom] = *distance;
    format!(
        "mso-wrap-distance-left:{};mso-wrap-distance-top:{};mso-wrap-distance-right:{};mso-wrap-distance-bottom:{};",
        pt(left),
        pt(top),
        pt(right),
        pt(bottom)
    )
}

/// The `w10:wrap` element (with the prefix `w10`, such as `w10:`) for a
/// float's wrap; `None` when text does not wrap around it.
pub(super) fn vml_wrap(w10: &str, float: &aster_writer::Float) -> Option<String> {
    use aster_writer::{Wrap, WrapText};
    let side = match float.wrap_text {
        WrapText::BothSides => "",
        WrapText::Left => " side=\"left\"",
        WrapText::Right => " side=\"right\"",
        WrapText::Largest => " side=\"largest\"",
    };
    let kind = match float.wrap {
        Wrap::None => return None,
        Wrap::Square => "square",
        Wrap::Tight => "tight",
        Wrap::TopAndBottom => "topAndBottom",
    };
    Some(format!("<{w10}wrap type=\"{kind}\"{side}/>"))
}

/// `horizontal` or `vertical` for `margin-left` and `margin-top`.
fn margin_axis(margin: &str) -> &'static str {
    if margin == "margin-left" {
        "horizontal"
    } else {
        "vertical"
    }
}
