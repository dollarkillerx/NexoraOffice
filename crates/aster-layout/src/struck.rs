//! A drawing in a tracked deletion (a text box, picture, shape or chart that
//! was deleted while tracking) stays where it was and is laid out; with
//! markup on it is drawn as a deleted table cell is: a light tint of the
//! author's colour over it and a line from corner to corner. Both go on top
//! of everything the drawing is made of, in the layer the drawing is in: a
//! drawing in front of the text is above the layer of rules, so a rule
//! there would be hidden by the drawing itself.

use std::sync::Arc;

use aster_writer::Drawing;

use crate::cx::{Cx, Layer, Out};
use crate::display::{Item, Rect, RuleStyle};
use crate::shape::Shaped;

/// Opacity (of 255) of the tint over a deleted drawing.
pub(crate) const TINT: u8 = 0x40;

impl Cx<'_> {
    /// Tint and strike the drawing if it is one of a deletion.
    pub(crate) fn emit_struck(
        &mut self,
        shaped: &Shaped,
        drawing: &Arc<Drawing>,
        rect: Rect,
        layer: Layer,
        out: &mut Out<'_>,
    ) {
        let key = Arc::as_ptr(drawing) as usize;
        let Some((_, color)) = shaped.struck.iter().find(|(k, _)| *k == key) else {
            return;
        };
        let color = *color;
        let items = layer.of(out.layers);
        items.push(Item::Fill {
            rect,
            color: [color[0], color[1], color[2], TINT],
        });
        items.push(Item::Rule {
            from: (rect.x0, rect.y0),
            to: (rect.x1, rect.y1),
            width: 1.5,
            color,
            style: RuleStyle::Single,
        });
    }
}
