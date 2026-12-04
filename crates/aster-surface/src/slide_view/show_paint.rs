//! Drawing text in a colour an animation effect changes it to.

use aster_text::Paragraph;
use vello_cpu::kurbo::Rect;
use vello_cpu::{Glyph, RenderContext, Resources};

use super::color;
use crate::glyphs;

/// Draw the lines of a paragraph in the current transform, all in `rgb`
/// (the shades behind the glyphs stay; underlines and strikethroughs are
/// drawn solid in the same colour).
pub(super) fn draw_text_tinted(
    ctx: &mut RenderContext,
    resources: &mut Resources,
    paragraph: &Paragraph,
    scale: f32,
    buffer: &mut Vec<Glyph>,
    rgb: [u8; 3],
) {
    let tint = [rgb[0], rgb[1], rgb[2], 0xff];
    for ([x0, y0, x1, y1], rgba) in paragraph.shades(f32::MIN, f32::MAX) {
        ctx.set_paint(color(rgba));
        ctx.fill_rect(&Rect::new(
            f64::from(x0),
            f64::from(y0),
            f64::from(x1),
            f64::from(y1),
        ));
    }
    for run in paragraph.draw_runs(f32::MIN, f32::MAX) {
        buffer.clear();
        buffer.extend(run.glyphs.iter().map(|glyph| Glyph {
            id: glyph.id,
            x: glyph.x,
            y: glyph.y,
        }));
        let face = glyphs::Face {
            font: &run.face.font,
            size: run.face.size,
            coords: &run.face.coords,
            embolden: run.face.embolden,
            skew: run.skew,
        };
        glyphs::draw_face(ctx, resources, &face, color(tint), buffer);
    }
    for line in paragraph.decorations(f32::MIN, f32::MAX, scale) {
        ctx.set_paint(color(tint));
        let (x0, x1) = (f64::from(line.x0), f64::from(line.x1));
        let (y, t) = (f64::from(line.y), f64::from(line.thickness).max(0.5));
        ctx.fill_rect(&Rect::new(x0, y, x1, y + t));
    }
}
