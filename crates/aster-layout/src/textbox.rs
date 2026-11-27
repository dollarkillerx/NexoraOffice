//! Text boxes: their frame, their content, and the fragments that make the
//! content something the editor can point at.
//!
//! A text box's content is laid out like a cell's: blocks stacked in the
//! frame less its insets. When the box can be addressed (it is anchored in
//! the body, a header or footer, a note, a table cell of those: see
//! [`aster_writer::TextBoxId`]) its paragraphs are recorded as fragments
//! with paths in the box's own story, so that hit testing, carets,
//! selections, line ends and the arrow keys work in it like in a note, and
//! pictures in it know which drawing they are. A box inside a box is drawn
//! but not recorded.
//!
//! The box keeps its size: text that does not fit is cut off by the frame,
//! as before. Fragments carry the frame as their `clip` and the queries use
//! it: a place beyond the bottom of the box has its caret drawn as a thin
//! bar on the bottom edge, selection rectangles are cut to the frame, and a
//! click can only land on a paragraph that shows at least a line.

use aster_writer::{Path, StoryId, TextBox};

use crate::cx::{Cx, EmitCtx, Layer, Layers, Out, Paths, border_color};
use crate::display::{FrameItem, Item, Rect};
use crate::shape::emu_pt;

impl Cx<'_> {
    /// The story of the text box anchored at byte `offset` of the paragraph
    /// at `path`, if it has one.
    pub(crate) fn text_box_story(&mut self, path: &Path, offset: usize) -> Option<StoryId> {
        let doc = self.doc;
        let map = self.boxes.get_or_insert_with(|| {
            doc.text_box_sites()
                .into_iter()
                .map(|site| ((site.host, site.offset), site.id))
                .collect()
        });
        map.get(&(path.clone(), offset)).copied()
    }

    /// Draw a text box in `rect`: its frame, then its content cut to the
    /// frame. `source` is the paragraph and offset that anchor it.
    pub(crate) fn emit_text_box(
        &mut self,
        text_box: &TextBox,
        source: Option<(&Path, usize)>,
        rect: Rect,
        layer: Layer,
        ec: &EmitCtx,
        out: &mut Out<'_>,
    ) {
        let [l, t, r, b] = text_box.insets.map(emu_pt);
        let frame = FrameItem {
            rect,
            fill: text_box.fill,
            line: text_box
                .line
                .as_ref()
                .map(|border| (border.width.max(0.25), border_color(border))),
        };
        layer.of(out.layers).push(Item::Frame(frame));
        if ec.depth >= 3 {
            return;
        }
        let inner = Rect::new(
            rect.x0 + l,
            rect.y0 + t,
            (rect.x1 - r).max(rect.x0 + l),
            (rect.y1 - b).max(rect.y0 + t),
        );
        let story = source
            .and_then(|(path, offset)| self.text_box_story(path, offset))
            .filter(|_| ec.depth == 0);
        let record = story.is_some() && ec.record;
        let paths = match story {
            Some(id) => Paths::Story(id),
            None => Paths::None,
        };
        let stack = self.layout_stack(&text_box.blocks, &paths, inner.width(), ec.depth + 1);
        let inner_ec = EmitCtx {
            record,
            depth: ec.depth + 1,
            bounds: None,
            column: if record { inner } else { ec.column },
            clip: record.then_some(rect),
            ..*ec
        };
        // The box's content has layers of its own so that it stays together
        // in the paint order.
        let mut nested = Layers::default();
        let mut frags = Vec::new();
        let mut grids = Vec::new();
        {
            let mut sub = if record {
                Out {
                    layers: &mut nested,
                    frags: &mut *out.frags,
                    grids: &mut *out.grids,
                }
            } else {
                Out {
                    layers: &mut nested,
                    frags: &mut frags,
                    grids: &mut grids,
                }
            };
            self.emit_stack(
                &stack,
                inner.x0,
                inner.y0,
                f32::NEG_INFINITY,
                f32::INFINITY,
                &inner_ec,
                &mut sub,
            );
        }
        let target = layer.of(out.layers);
        target.push(Item::PushClip(rect));
        target.extend(nested.into_items());
        target.push(Item::PopClip);
    }
}
