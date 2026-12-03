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
//! **A box made here** (or pasted from another file) is written from the
//! model: a `w:drawing` with a `wp:anchor` (or a `wp:inline` when it sits in
//! the line) holding a `wps:wsp`, inside `mc:AlternateContent` with
//! `Requires="wps"` and no fallback. The namespaces it needs and the root
//! element does not declare (`mc`, `wps`, and `wp` and `a` where missing) are
//! declared on the `mc:AlternateContent` element itself, so the root element
//! and every other byte of the part stay as they were. Its content is
//! written like any blocks that have no place in the file yet.

use std::sync::Arc;

use aster_writer::{Border, Drawing, DrawingContent, Inline, TextBox};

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
        (DrawingContent::TextBox(a), DrawingContent::TextBox(b)) => {
            a.fill == b.fill && a.line == b.line && a.insets == b.insets
        }
        (DrawingContent::Picture(a), DrawingContent::Picture(b)) => {
            Arc::ptr_eq(&a.image, &b.image) || a.image == b.image
        }
        _ => false,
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
        let (w, wp, a) = (self.w.clone(), self.wp.clone(), self.a.clone());
        let mut declared = String::new();
        let root = root_tag(self.text).to_owned();
        let mut prefix = |uri: &str, preferred: &str| -> String {
            if let Some(found) = prefix_for(self.text, uri) {
                return found;
            }
            let name = std::iter::once(preferred.to_owned())
                .chain((1..).map(|n| format!("{preferred}{n}")))
                .find(|name| !root.contains(&format!("xmlns:{name}=")))
                .expect("some name is free");
            declared.push_str(&format!(" xmlns:{name}=\"{uri}\""));
            format!("{name}:")
        };
        let mc = prefix(MC_NS, "mc");
        let wps = prefix(WPS_NS, "wps");
        // `wp` and `a` are those of the pictures: where the root does not
        // declare them, this element does.
        for (name, uri) in &self.undeclared {
            if (uri == &WP_NS || uri == &A_NS) && !declared.contains(&format!("xmlns:{name}=")) {
                declared.push_str(&format!(" xmlns:{name}=\"{uri}\""));
            }
        }
        self.next_docpr += 1;
        let id = self.next_docpr;
        let (cx, cy) = (drawing.size.0.max(0), drawing.size.1.max(0));
        let descr = drawing.alt.as_deref().map_or(String::new(), |alt| {
            format!(" descr=\"{}\"", escape_attribute(alt))
        });
        let mut paragraphs = String::new();
        for block in &text_box.blocks {
            paragraphs.push_str(&self.block_elsewhere(block));
        }
        let fill = match text_box.fill {
            Some(color) => {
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
            None => format!("<{a}noFill/>"),
        };
        let line = match &text_box.line {
            Some(border) => line_xml(&a, border),
            None => format!("<{a}ln><{a}noFill/></{a}ln>"),
        };
        let [left, top, right, bottom] = text_box.insets;
        let fit = if text_box.autofit {
            "spAutoFit"
        } else {
            "noAutofit"
        };
        let extent = format!(
            "<{wp}extent cx=\"{cx}\" cy=\"{cy}\"/><{wp}effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>"
        );
        let tail = format!(
            "<{wp}docPr id=\"{id}\" name=\"Text Box {id}\"{descr}/><{wp}cNvGraphicFramePr/>\
<{a}graphic><{a}graphicData uri=\"{WPS_NS}\"><{wps}wsp><{wps}cNvSpPr txBox=\"1\"/>\
<{wps}spPr><{a}xfrm><{a}off x=\"0\" y=\"0\"/><{a}ext cx=\"{cx}\" cy=\"{cy}\"/></{a}xfrm>\
<{a}prstGeom prst=\"rect\"><{a}avLst/></{a}prstGeom>{fill}{line}</{wps}spPr>\
<{wps}txbx><{w}txbxContent>{paragraphs}</{w}txbxContent></{wps}txbx>\
<{wps}bodyPr rot=\"0\" vert=\"horz\" wrap=\"square\" lIns=\"{left}\" tIns=\"{top}\" rIns=\"{right}\" \
bIns=\"{bottom}\" anchor=\"t\" anchorCtr=\"0\"><{a}{fit}/></{wps}bodyPr></{wps}wsp>\
</{a}graphicData></{a}graphic>"
        );
        let holder = match &drawing.float {
            Some(float) => super::drawing::anchor_xml(&wp, float, &extent, &tail),
            None => format!(
                "<{wp}inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">{extent}{tail}</{wp}inline>"
            ),
        };
        Some(format!(
            "<{mc}AlternateContent{declared}><{mc}Choice Requires=\"wps\"><{w}drawing>{holder}</{w}drawing></{mc}Choice></{mc}AlternateContent>"
        ))
    }
}

/// `a:ln` for an outline: its width in EMU and its colour (black where it
/// has none).
fn line_xml(a: &str, border: &Border) -> String {
    let width = (f64::from(border.width.max(0.0)) * 12_700.0).round() as i64;
    let color = border.color.unwrap_or([0, 0, 0, 255]);
    format!(
        "<{a}ln w=\"{width}\"><{a}solidFill><{a}srgbClr val=\"{}\"/></{a}solidFill></{a}ln>",
        hex(color)
    )
}
