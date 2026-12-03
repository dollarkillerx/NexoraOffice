//! Turned blocks: table cells, text boxes and sections whose lines run down
//! or up the page.
//!
//! A turned block is laid out as an ordinary stack of blocks whose width is
//! the length of its lines (the inner height of the cell or box) and whose
//! height, the depth the lines stack to, is what comes out. It is then
//! emitted like any stack, into display items of its own, and those are
//! moved onto the page: a quarter turn about the block's origin (see
//! [`Turn`]). Text items keep their paragraphs and say they are turned, so
//! that the painters draw real, turned text; rectangles and rules are
//! turned into rectangles and rules; pictures stay upright about the turned
//! middle of their rectangle. Fragments (what the queries look at) keep the
//! turn, and `query.rs` goes through it.
//!
//! Simplifications, all of this module:
//!
//! - Inside a turned block nothing is turned again: a cell or box in it
//!   runs horizontally in the block.
//! - A floating drawing in a turned block is drawn upright where its offsets
//!   (counted in the block's own directions) put it, kept inside the block;
//!   text does not move for it. There are no formatting marks (inline
//!   drawings are there, upright), tab leaders are not drawn, and a text
//!   box inside one is drawn but not recorded for the queries.
//! - Tables in a turned block cannot be dragged (no grid lines recorded).
//! - Change bars and comment marks are put beside the page's margin at the
//!   height of the block, one for each colour, not one for each line.

use aster_writer::TextDir;

use crate::cx::{Cx, EmitCtx, Frag, Layers, Out, Paths, RealPage, Stack};
use crate::display::{Item, Rect, Rgba, RuleStyle, Turn};

/// The quarter turn a direction asks for, and whether East Asian characters
/// stand upright in it.
pub(crate) fn turn_of(direction: TextDir) -> (Turn, bool) {
    match direction {
        TextDir::Horizontal => (Turn::None, false),
        TextDir::Down => (Turn::Cw, false),
        TextDir::DownUpright => (Turn::Cw, true),
        TextDir::Up => (Turn::Ccw, false),
    }
}

/// Where the origin of a turned block is on the page when the block fills
/// `rect` along its lines and `offset` is how far its first line is moved
/// from the edge it starts at.
pub(crate) fn origin_in(turn: Turn, rect: Rect, offset: f32) -> (f32, f32) {
    match turn {
        Turn::Cw => (rect.x1 - offset, rect.y0),
        Turn::Ccw => (rect.x0 + offset, rect.y1),
        Turn::None => (rect.x0, rect.y0 + offset),
    }
}

impl Cx<'_> {
    /// Lay blocks out as a turned block whose lines are `line_len` long.
    pub(crate) fn layout_turned(
        &mut self,
        blocks: &[aster_writer::Block],
        paths: &Paths,
        line_len: f32,
        depth: u8,
    ) -> Stack {
        let outer = std::mem::replace(&mut self.turned, true);
        let stack = self.layout_stack(blocks, paths, line_len, depth);
        self.turned = outer;
        stack
    }

    /// Put a stack laid out by [`Cx::layout_turned`] on the page with its
    /// origin at `origin`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn emit_turned(
        &mut self,
        stack: &Stack,
        turn: Turn,
        upright: bool,
        origin: (f32, f32),
        line_len: f32,
        depth: f32,
        ec: &EmitCtx,
        out: &mut Out<'_>,
    ) {
        let outer = std::mem::replace(&mut self.turned, true);
        let outer_depth = std::mem::replace(&mut self.turn_depth, depth.max(stack.height));
        let marks_from = self.turn_marks.len();
        let inner = EmitCtx {
            bounds: None,
            column: Rect::new(0.0, 0.0, line_len, 0.0),
            real: None,
            ..*ec
        };
        let mut nested = Layers::default();
        let mut frags = Vec::new();
        let mut grids = Vec::new();
        {
            let mut sub = Out {
                layers: &mut nested,
                frags: &mut frags,
                grids: &mut grids,
            };
            self.emit_stack(
                stack,
                0.0,
                0.0,
                f32::NEG_INFINITY,
                f32::INFINITY,
                &inner,
                &mut sub,
            );
        }
        self.turned = outer;
        self.turn_depth = outer_depth;
        let marks = self.turn_marks.split_off(marks_from);

        put(nested.shade, turn, upright, origin, &mut out.layers.shade);
        put(nested.behind, turn, upright, origin, &mut out.layers.behind);
        put(nested.body, turn, upright, origin, &mut out.layers.body);
        put(nested.rules, turn, upright, origin, &mut out.layers.rules);
        put(nested.front, turn, upright, origin, &mut out.layers.front);
        for mut frag in frags {
            let at = turn.map(origin, (frag.x, frag.y));
            frag.x = at.0;
            frag.y = at.1;
            let b = frag.bounds;
            frag.bounds = turn.rect(origin, [b.x0, b.y0, b.x1, b.y1]);
            frag.turn = turn;
            out.frags.push(frag);
        }

        // Change bars and comment marks beside the margin, at the height
        // the block takes.
        if !marks.is_empty() {
            let (y0, y1) = match turn {
                Turn::Ccw => (origin.1 - line_len, origin.1),
                _ => (origin.1, origin.1 + line_len),
            };
            let mut bars: Vec<Rgba> = Vec::new();
            let mut notes: Vec<Rgba> = Vec::new();
            for (color, comment) in marks {
                let list = if comment { &mut notes } else { &mut bars };
                if !list.contains(&color) {
                    list.push(color);
                }
            }
            let bar_x = (ec.margin.x0 - 5.0).max(1.5);
            for color in bars {
                out.layers.rules.push(Item::Rule {
                    from: (bar_x, y0),
                    to: (bar_x, y1),
                    width: 1.5,
                    color,
                    style: RuleStyle::Single,
                });
            }
            for color in notes {
                let left = ec.margin.x1 + 4.0;
                out.layers.rules.push(Item::Fill {
                    rect: Rect::new(left, y0 + 1.0, left + 7.0, y0 + 7.0),
                    color,
                });
            }
        }
    }
}

/// Move the items of a block onto the page.
pub(crate) fn put(
    items: Vec<Item>,
    turn: Turn,
    upright: bool,
    origin: (f32, f32),
    into: &mut Vec<Item>,
) {
    let page = |r: &Rect| turn.rect(origin, [r.x0, r.y0, r.x1, r.y1]);
    // The rectangle of something that stays upright: the same size about
    // the turned middle.
    let upright_rect = |r: &Rect| {
        let (w, h) = (r.width(), r.height());
        let c = turn.map(origin, ((r.x0 + r.x1) / 2.0, (r.y0 + r.y1) / 2.0));
        Rect::new(c.0 - w / 2.0, c.1 - h / 2.0, c.0 + w / 2.0, c.1 + h / 2.0)
    };
    for item in items {
        match item {
            Item::Fill { rect, color } => into.push(Item::Fill {
                rect: page(&rect),
                color,
            }),
            Item::Rule {
                from,
                to,
                width,
                color,
                style,
            } => into.push(Item::Rule {
                from: turn.map(origin, from),
                to: turn.map(origin, to),
                width,
                color,
                style,
            }),
            Item::Text(mut text) => {
                let at = turn.map(origin, (text.x, text.y));
                text.x = at.0;
                text.y = at.1;
                text.turn = turn;
                text.upright = upright;
                into.push(Item::Text(text));
            }
            Item::Picture(mut picture) => {
                picture.rect = upright_rect(&picture.rect);
                into.push(Item::Picture(picture));
            }
            Item::Frame(mut frame) => {
                frame.rect = page(&frame.rect);
                into.push(Item::Frame(frame));
            }
            Item::Shape(mut shape) => {
                let now = upright_rect(&shape.bounds);
                let (dx, dy) = (now.x0 - shape.bounds.x0, now.y0 - shape.bounds.y0);
                shape.at = (shape.at.0 + dx, shape.at.1 + dy);
                shape.bounds = now;
                into.push(Item::Shape(shape));
            }
            Item::Chart(mut chart) => {
                chart.rect = upright_rect(&chart.rect);
                into.push(Item::Chart(chart));
            }
            Item::Placeholder { rect, label } => into.push(Item::Placeholder {
                rect: upright_rect(&rect),
                label,
            }),
            // The marker of a shape, group or chart follows what it marks,
            // which stays upright.
            Item::Object(mut object) => {
                object.rect = upright_rect(&object.rect);
                into.push(Item::Object(object));
            }
            Item::PushClip(rect) => into.push(Item::PushClip(page(&rect))),
            Item::PopClip => into.push(Item::PopClip),
            // Not drawn in a turned block.
            Item::Leader(_) | Item::Mark(_) => {}
        }
    }
}

/// The layers of a laid-out page of a vertical section turned onto the real
/// page.
pub(crate) fn turn_layers(layers: Layers, real: &RealPage) -> Layers {
    let mut out = Layers::default();
    let (turn, upright, origin) = (real.turn, real.upright, real.origin);
    put(layers.shade, turn, upright, origin, &mut out.shade);
    put(layers.behind, turn, upright, origin, &mut out.behind);
    put(layers.body, turn, upright, origin, &mut out.body);
    put(layers.rules, turn, upright, origin, &mut out.rules);
    put(layers.front, turn, upright, origin, &mut out.front);
    out
}

/// A fragment of a laid-out page of a vertical section, moved onto the real
/// page.
pub(crate) fn turn_frag(frag: &mut Frag, turn: Turn, origin: (f32, f32)) {
    let at = turn.map(origin, (frag.x, frag.y));
    frag.x = at.0;
    frag.y = at.1;
    let b = frag.bounds;
    frag.bounds = turn.rect(origin, [b.x0, b.y0, b.x1, b.y1]);
    frag.clip = frag
        .clip
        .map(|c| turn.rect(origin, [c.x0, c.y0, c.x1, c.y1]));
    frag.turn = turn;
}
