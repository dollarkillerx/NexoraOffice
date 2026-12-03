//! Drawing formatting marks (see [`aster_layout::MarkItem`]): the pilcrow,
//! the dots of spaces, arrows for tabs and line breaks, and the dotted line
//! of a break. Everything is drawn as vector shapes in the marks' colour so
//! it does not depend on a font having the characters.

use aster_layout::{MARK_COLOR, MarkItem, MarkKind};
use vello_cpu::RenderContext;
use vello_cpu::kurbo::{BezPath, Circle, Point, Rect, Shape as _, Stroke};
use vello_cpu::peniko::Color;

fn paint(ctx: &mut RenderContext) {
    let [r, g, b, a] = MARK_COLOR;
    ctx.set_paint(Color::from_rgba8(r, g, b, a));
}

fn stroke(ctx: &mut RenderContext, path: &BezPath, width: f64) {
    paint(ctx);
    ctx.set_stroke(Stroke::new(width.max(0.75)));
    ctx.stroke_path(path);
}

fn fill(ctx: &mut RenderContext, path: &BezPath) {
    paint(ctx);
    ctx.fill_path(path);
}

fn head(path: &mut BezPath, tip: Point, dx: f64, size: f64) {
    // A small open arrow head: two strokes back from the tip.
    path.move_to((tip.x + dx * size, tip.y - size * 0.7));
    path.line_to(tip);
    path.line_to((tip.x + dx * size, tip.y + size * 0.7));
}

/// Draw `mark` (not its label) with the page's origin at `(ox, oy)` device
/// pixels and `s` pixels to a point.
pub(crate) fn draw_mark(ctx: &mut RenderContext, mark: &MarkItem, ox: f64, oy: f64, s: f64) {
    let f = f64::from(mark.size) * s;
    let x = ox + f64::from(mark.x) * s;
    let base = oy + f64::from(mark.baseline) * s;
    let w = f64::from(mark.width) * s;
    let line = (f * 0.05).max(0.75);
    match mark.kind {
        MarkKind::Space => {
            let r = (f * 0.055).max(0.7);
            fill(
                ctx,
                &Circle::new((x + w / 2.0, base - f * 0.28), r).to_path(0.1),
            );
        }
        MarkKind::NoBreakSpace => {
            let r = (f * 0.13).max(1.0);
            stroke(
                ctx,
                &Circle::new((x + w / 2.0, base - f * 0.62), r).to_path(0.1),
                line,
            );
        }
        MarkKind::Tab => {
            let y = base - f * 0.28;
            let (a, b) = (x + (w * 0.1).min(f * 0.1), x + w - (w * 0.1).min(f * 0.1));
            if b - a > 1.0 {
                let mut path = BezPath::new();
                path.move_to((a, y));
                path.line_to((b, y));
                head(
                    &mut path,
                    Point::new(b, y),
                    -1.0,
                    (f * 0.16).min((b - a) * 0.5),
                );
                stroke(ctx, &path, line);
            }
        }
        MarkKind::LineBreak => {
            // Down, then left, with the head pointing left.
            let (right, top, low, left) =
                (x + f * 0.55, base - f * 0.7, base - f * 0.25, x + f * 0.1);
            let mut path = BezPath::new();
            path.move_to((right, top));
            path.line_to((right, low));
            path.line_to((left, low));
            head(&mut path, Point::new(left, low), 1.0, f * 0.14);
            stroke(ctx, &path, line);
        }
        MarkKind::Paragraph => {
            let px = x + f * 0.1;
            let top = base - f * 0.72;
            let bar = (f * 0.06).max(0.9);
            fill(
                ctx,
                &vello_cpu::kurbo::Ellipse::new(
                    (px + f * 0.2, top + f * 0.2),
                    (f * 0.2, f * 0.2),
                    0.0,
                )
                .to_path(0.1),
            );
            for bx in [px + f * 0.2, px + f * 0.38] {
                fill(ctx, &Rect::new(bx, top, bx + bar, base).to_path(0.1));
            }
            // The bowl's open right side.
            fill(
                ctx,
                &Rect::new(px + f * 0.2, top, px + f * 0.38 + bar, top + f * 0.04).to_path(0.1),
            );
        }
        MarkKind::CellEnd => {
            let c = Point::new(x + f * 0.24, base - f * 0.26);
            let r = f * 0.13;
            let mut path = Circle::new(c, r).to_path(0.1);
            for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                path.move_to((c.x + dx * r, c.y + dy * r));
                path.line_to((c.x + dx * r * 1.9, c.y + dy * r * 1.9));
            }
            stroke(ctx, &path, line);
        }
        MarkKind::PageBreak | MarkKind::ColumnBreak | MarkKind::SectionBreak(_) => {
            dotted(ctx, mark, x, base, w, f, line, ox, s);
        }
    }
}

/// An anchor: a ring on top of a shaft, a cross bar, and two curved flukes
/// at the bottom, with its foot on `base` and `x` its left edge; `f` is its
/// height in pixels.
pub(crate) fn draw_anchor(ctx: &mut RenderContext, x: f64, base: f64, f: f64) {
    let line = (f * 0.07).max(1.0);
    let cx = x + f * 0.35;
    let top = base - f * 0.9;
    let r = f * 0.1;
    let mut path = Circle::new((cx, top + r), r).to_path(0.1);
    // The shaft and the cross bar.
    path.move_to((cx, top + 2.0 * r));
    path.line_to((cx, base - f * 0.05));
    path.move_to((cx - f * 0.14, top + f * 0.32));
    path.line_to((cx + f * 0.14, top + f * 0.32));
    // The flukes: an arc from each side up to the shaft's foot.
    path.move_to((cx - f * 0.34, base - f * 0.3));
    path.quad_to((cx - f * 0.3, base - f * 0.02), (cx, base - f * 0.05));
    path.quad_to(
        (cx + f * 0.3, base - f * 0.02),
        (cx + f * 0.34, base - f * 0.3),
    );
    stroke(ctx, &path, line);
}

#[allow(clippy::too_many_arguments)]
fn dotted(
    ctx: &mut RenderContext,
    mark: &MarkItem,
    x: f64,
    base: f64,
    w: f64,
    f: f64,
    line: f64,
    ox: f64,
    s: f64,
) {
    let y = base - f * 0.28;
    let pitch = (f * 0.3).max(2.5);
    // Where the label is, the dots stop.
    let hole = mark.label.as_ref().map(|label| {
        let left = ox + f64::from(label.x) * s;
        let width = f64::from(label.paragraph.width()) * s;
        let gap = 4.0 * s;
        (left - gap, left + width + gap)
    });
    paint(ctx);
    let mut at = x + pitch / 2.0;
    while at < x + w {
        if hole.is_none_or(|(a, b)| at < a || at > b) {
            ctx.fill_rect(&Rect::new(
                at - line / 2.0,
                y - line / 2.0,
                at + line / 2.0,
                y + line / 2.0,
            ));
        }
        at += pitch;
    }
}
