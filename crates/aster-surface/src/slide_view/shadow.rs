//! Outer shadows (`a:outerShdw`) of shapes and pictures.
//!
//! The shadow is the shape's outline (or a picture's box) moved by
//! `dist` along `dir`, drawn under the shape in the shadow's colour:
//!
//! - a rectangle or rounded rectangle with a blur is drawn with the
//!   renderer's blurred rounded rectangle (one fill, a true Gaussian with a
//!   deviation of half the blur radius);
//! - any other outline with a blur is drawn as up to six translucent copies,
//!   each a little wider than the next and together as dense as the colour's
//!   alpha, which is a soft edge but not a Gaussian;
//! - without a blur, or on a thumbnail (`main` false), one copy.
//!
//! A shape without a fill, an outline or a picture casts none (PowerPoint
//! casts the text's shadow then; that is not drawn). The skew and scale of a
//! shadow (`kx`, `ky`, `sx`, `sy`) and its alignment are not read.

use aster_slides::{Geometry, Role, Shape};
use vello_cpu::kurbo::{Affine, Rect, Stroke, Vec2};

use super::shapes::Part;
use super::{SlideView, color};

/// The most copies a blurred outline is drawn in.
const MAX_COPIES: usize = 6;

impl SlideView {
    /// The shadow of `shape` under it. `transform` is the shape's own
    /// (rotation and flips about the frame's centre); `px_per_emu` the page
    /// scale; `main` is false for a thumbnail.
    pub(super) fn draw_shadow(
        &mut self,
        shape: &Shape,
        parts: &[Part],
        frame: Rect,
        transform: Affine,
        px_per_emu: f64,
        main: bool,
    ) {
        let Some(shadow) = shape.shadow else {
            return;
        };
        let has_fill = shape.fill.is_some() && shape.geometry != Geometry::Line;
        let casts = has_fill
            || shape.line.is_some()
            || (shape.role == Role::Picture && shape.picture.is_some());
        if !casts || shadow.color[3] == 0 || parts.is_empty() {
            return;
        }
        // Where the shadow is, in page pixels, then in the shape's own.
        let distance = (shadow.distance as f64 * px_per_emu).clamp(-4_000.0, 4_000.0);
        let direction = if shadow.rotate_with_shape {
            shadow.direction + shape.rotation
        } else {
            shadow.direction
        };
        let (sin, cos) = direction.to_radians().sin_cos();
        let page_offset = Vec2::new(cos * distance, sin * distance);
        let linear = transform.as_coeffs();
        let linear = Affine::new([linear[0], linear[1], linear[2], linear[3], 0.0, 0.0]);
        let offset = if linear.determinant().abs() > 1e-9 {
            linear.inverse() * page_offset.to_point()
        } else {
            page_offset.to_point()
        };
        let offset = Vec2::new(offset.x, offset.y);
        let blur = (shadow.blur as f64 * px_per_emu).clamp(0.0, 400.0);
        let line_px = shape
            .line
            .map_or(0.0, |line| (line.width as f64 * px_per_emu).max(0.5));
        let paint = color(shadow.color);
        self.ctx
            .set_transform(transform * Affine::translate(offset));
        // A plain box with a blur: one blurred rectangle.
        let boxed = matches!(shape.geometry, Geometry::Rect | Geometry::RoundRect)
            && (has_fill || shape.role == Role::Picture);
        if boxed && blur >= 0.75 && main {
            let radius = if shape.geometry == Geometry::RoundRect {
                let adjust = shape
                    .adjust
                    .iter()
                    .find(|(name, _)| name == "adj")
                    .map_or(16_667.0, |(_, value)| *value);
                (frame.width().min(frame.height()) * (adjust / 100_000.0).clamp(0.0, 0.5)) as f32
            } else {
                0.0
            };
            self.ctx.set_paint(paint);
            self.ctx
                .fill_blurred_rounded_rect(&frame, radius, (blur / 2.0) as f32, false);
            self.ctx.set_transform(Affine::IDENTITY);
            return;
        }
        let copies = if main && blur >= 0.75 {
            ((blur / 1.5).ceil() as usize).clamp(2, MAX_COPIES)
        } else {
            1
        };
        let total = f64::from(shadow.color[3]) / 255.0;
        let mut covered = 0.0;
        for i in 0..copies {
            // From the widest, faintest copy to the exact one.
            let reach = if copies == 1 {
                0.0
            } else {
                blur * 0.6 * (copies - 1 - i) as f64 / (copies - 1) as f64
            };
            let target = total * (i + 1) as f64 / copies as f64;
            let alpha = ((target - covered) / (1.0 - covered)).clamp(0.0, 1.0);
            covered = target;
            let mut rgba = shadow.color;
            rgba[3] = (alpha * 255.0).round() as u8;
            self.ctx.set_paint(color(rgba));
            for part in parts {
                self.shadow_part(part, has_fill, line_px, reach, shape);
            }
        }
        self.ctx.set_transform(Affine::IDENTITY);
    }

    /// One path of the shadow, grown by `reach` pixels all round.
    fn shadow_part(
        &mut self,
        part: &Part,
        has_fill: bool,
        line_px: f64,
        reach: f64,
        shape: &Shape,
    ) {
        let paints_fill = part.fill && (has_fill || shape.role == Role::Picture);
        if paints_fill {
            self.ctx.fill_path(&part.path);
        }
        let stroked = part.stroke && shape.line.is_some();
        let width = if stroked { line_px } else { 0.0 } + reach * 2.0;
        if (stroked || (paints_fill && reach > 0.0)) && width > 0.0 {
            self.ctx.set_stroke(Stroke::new(width));
            self.ctx.stroke_path(&part.path);
        }
    }
}
