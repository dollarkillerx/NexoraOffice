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

use aster_writer::{Drawing, DrawingContent, Inline, TextBox};

use super::{Saver, children, find_all, inner};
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

/// The drawing of `now` is the one that was read as `then`: the same, or
/// the same box with other text.
pub(super) fn same_drawing(then: &Drawing, now: &Drawing) -> bool {
    if then.content == now.content {
        return true;
    }
    match (&then.content, &now.content) {
        (DrawingContent::TextBox(a), DrawingContent::TextBox(b)) => {
            a.fill == b.fill && a.line == b.line && a.insets == b.insets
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
    let same_shape = po.len() == pc.len()
        && po.iter().zip(&pc).all(|(a, b)| a.name == b.name)
        && !pc.is_empty();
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
}
