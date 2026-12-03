//! Text boxes: their frame, their content, and the fragments that make the
//! content something the editor can point at.
//!
//! A text box's content is laid out like a cell's: blocks stacked in the
//! frame less its insets. When the box can be addressed (it is anchored in
//! the body, a header or footer, a note, a table cell of those: see
//! [`aster_writer::TextBoxId`]) its paragraphs are recorded as fragments
//! with paths in the box's own story, so that hit testing, carets,
//! selections, line ends and the arrow keys work in it like in a note, and
//! pictures in it know which drawing they are. A box inside a box has an id
//! too (down to [`aster_writer::ID_DEPTH`] levels) and is recorded the same
//! way; boxes deeper than that are drawn as frames only.
//!
//! The box keeps its size: text that does not fit is cut off by the frame,
//! as before. A box that fits its text ([`TextBox::autofit`]) is as tall as
//! its text needs, with its width as it is: the paragraph that anchors it is
//! given the box with that height before it is shaped ([`has_fitting_box`],
//! [`Cx::fitted_paragraph`]; the result is kept with the layouter), so that
//! the line height of an inline box, the wrap around a floating one and
//! the frame all agree. The height each such box has is in
//! [`crate::Layout::fitted`], for whoever writes it back to the model. Fragments carry the frame as their `clip` and the queries use
//! it: a place beyond the bottom of the box has its caret drawn as a thin
//! bar on the bottom edge, selection rectangles are cut to the frame, and a
//! click can only land on a paragraph that shows at least a line.

use std::sync::Arc;

use aster_writer::{DrawingContent, Inline, Paragraph, Path, StoryId, TextBox};

use crate::cx::{Cx, EmitCtx, Layer, Layers, Out, Paths, border_color};
use crate::display::{FrameItem, Item, Rect, Turn};
use crate::shape::emu_pt;
use crate::turned::{origin_in, turn_of};

/// The most a box is made tall: about 220 metres, as the reader takes sizes.
const MAX_EMU: i64 = 200_000_000;

/// A paragraph with the heights its fitting text boxes need.
pub(crate) struct Fitted {
    /// Keeps the paragraph alive so that its address stays its identity.
    _keep: Arc<Paragraph>,
    pub(crate) paragraph: Arc<Paragraph>,
    pub(crate) generation: u64,
}

/// Whether `para` anchors a text box that fits its text.
pub(crate) fn has_fitting_box(para: &Paragraph) -> bool {
    para.runs.iter().any(|run| {
        matches!(&run.kind, Inline::Drawing(d)
            if matches!(&d.content, DrawingContent::TextBox(t) if t.autofit))
    })
}

impl Cx<'_> {
    /// How tall a box `width` EMU wide that fits its text is, EMU: its text
    /// laid out in the width less the insets, and the insets above and
    /// below.
    fn fitting_height(&mut self, width: i64, text_box: &TextBox) -> i64 {
        let [l, t, r, b] = text_box.insets.map(emu_pt);
        let inner = (emu_pt(width).max(0.0) - l - r).max(0.0);
        let stack = self.layout_stack(&text_box.blocks, &Paths::None, inner, 1);
        let points = f64::from(stack.height + t + b);
        ((points * 12_700.0).round() as i64).clamp(1, MAX_EMU)
    }

    /// How wide a box `height` EMU tall whose text runs down or up the page
    /// and that fits its text is, EMU: the lines stack to the depth the
    /// text needs, and the insets are added at both sides.
    fn fitting_width(&mut self, height: i64, text_box: &TextBox) -> i64 {
        let [l, t, r, b] = text_box.insets.map(emu_pt);
        let line_len = (emu_pt(height).max(0.0) - t - b).max(1.0);
        let stack = self.layout_turned(&text_box.blocks, &Paths::None, line_len, 1);
        let points = f64::from(stack.height + l + r);
        ((points * 12_700.0).round() as i64).clamp(1, MAX_EMU)
    }

    /// `para` with every text box in it that fits its text given the height
    /// the text needs. The same `Arc` is given back for the same paragraph
    /// of the document for as long as the layouter is used on it, so that
    /// what is shaped is found again.
    pub(crate) fn fitted_paragraph(&mut self, para: &Arc<Paragraph>) -> Arc<Paragraph> {
        let key = Arc::as_ptr(para) as usize;
        let generation = self.lay.generation;
        if let Some(entry) = self.lay.fits.get_mut(&key) {
            entry.generation = generation;
            return entry.paragraph.clone();
        }
        let mut fitted = (**para).clone();
        for run in &mut fitted.runs {
            let Inline::Drawing(drawing) = &mut run.kind else {
                continue;
            };
            let DrawingContent::TextBox(text_box) = &drawing.content else {
                continue;
            };
            if !text_box.autofit {
                continue;
            }
            // A box whose lines run down the page grows across them, not
            // along them.
            if text_box.direction.is_vertical() && !self.turned && !self.vsection {
                let width = self.fitting_width(drawing.size.1, text_box);
                if width != drawing.size.0 {
                    Arc::make_mut(drawing).size.0 = width;
                }
                continue;
            }
            let height = self.fitting_height(drawing.size.0, text_box);
            if height != drawing.size.1 {
                Arc::make_mut(drawing).size.1 = height;
            }
        }
        let paragraph = Arc::new(fitted);
        self.lay.fits.insert(
            key,
            Fitted {
                _keep: para.clone(),
                paragraph: paragraph.clone(),
                generation,
            },
        );
        paragraph
    }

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
        match &text_box.shape {
            Some(shape) => self.emit_box_shape(shape, rect, layer, out),
            None => layer.of(out.layers).push(Item::Frame(frame)),
        }
        if ec.depth >= 3 {
            return;
        }
        // A box that is drawn as another shape keeps its text in that
        // shape's text rectangle.
        let base = text_box
            .shape
            .as_ref()
            .map_or(rect, |shape| self.box_text_rect(shape, rect));
        let inner = Rect::new(
            base.x0 + l,
            base.y0 + t,
            (base.x1 - r).max(base.x0 + l),
            (base.y1 - b).max(base.y0 + t),
        );
        let story = source.and_then(|(path, offset)| self.text_box_story(path, offset));
        // Text that runs down or up the page: a turned block (`turned.rs`);
        // inside one, nothing is turned again.
        let (turn, upright) = if self.turned || self.vsection {
            (Turn::None, false)
        } else {
            turn_of(text_box.direction)
        };
        if text_box.autofit
            && !turn.is_turned()
            && let Some(id) = story
        {
            self.lay.fitted.push((id, rect.height()));
        }
        let record = story.is_some() && ec.record && !self.turned;
        let paths = match story {
            Some(id) => Paths::Story(id),
            None => Paths::None,
        };
        // Text with no colour of its own takes the one of the shape it is in.
        let outer_text = self.text_color;
        self.text_color = text_box.shape.as_ref().and_then(|shape| shape.text_color);
        let stack = if turn.is_turned() {
            self.layout_turned(&text_box.blocks, &paths, inner.height(), ec.depth + 1)
        } else {
            self.layout_stack(&text_box.blocks, &paths, inner.width(), ec.depth + 1)
        };
        self.text_color = outer_text;
        let inner_ec = EmitCtx {
            record,
            depth: ec.depth + 1,
            bounds: None,
            column: if record { inner } else { ec.column },
            clip: record.then_some(rect),
            real: None,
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
            if turn.is_turned() {
                // The lines stack from the side they start at: the first
                // one is at the right (down) or at the left (up).
                self.emit_turned(
                    &stack,
                    turn,
                    upright,
                    origin_in(turn, inner, 0.0),
                    inner.height(),
                    inner.width(),
                    &inner_ec,
                    &mut sub,
                );
            } else {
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
        }
        let target = layer.of(out.layers);
        target.push(Item::PushClip(rect));
        target.extend(nested.into_items());
        target.push(Item::PopClip);
    }
}
