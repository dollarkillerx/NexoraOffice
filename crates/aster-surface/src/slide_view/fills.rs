//! Fills of shapes, table cells and backgrounds: solid colours, gradients
//! and pictures.
//!
//! - Linear gradients use the renderer's linear gradient. `scaled` draws the
//!   gradient in a unit square that is stretched over the frame, so that its
//!   angle follows the frame's proportions; otherwise the angle is the real
//!   one. A gradient that does not turn with its shape (`rotWithShape` off)
//!   is drawn at its angle minus the shape's rotation.
//! - `circle` path gradients are the renderer's radial gradient, stretched
//!   to the frame (an ellipse that reaches the farthest corner), starting at
//!   the focus. `rect` and `shape` path gradients are drawn as 32 nested
//!   rectangles shrinking to the focus (`shape` is not drawn following the
//!   outline), stacked when the colours are opaque and as separate bands
//!   when they are not. The focus is the centre of `fillToRect`; the tile
//!   rectangle is not used.
//! - Pictures are cut to the area. Stretched, the picture fills the area
//!   inset by `fillRect` and cropped by `srcRect`; tiled, copies of it the
//!   size it has at 96 dpi times the scale, from the aligned corner, mirrored
//!   in turn when asked (the crop is not applied to tiles). A picture that
//!   cannot be decoded is not drawn.

use std::sync::Arc;

use aster_slides::{Fill, Gradient, GradientPath, PictureFill, PictureMode, Rgba};
use vello_cpu::kurbo::{Affine, BezPath, Point, Rect};
use vello_cpu::peniko::{Color, Extend, ImageQuality, ImageSampler};
use vello_cpu::{Image, ImageSource, Pixmap};

use super::{SlideView, color};

/// Where a fill is drawn: the turn of the shape it is in and the scale of
/// the page.
#[derive(Clone, Copy, Debug)]
pub(super) struct FillAt {
    /// The shape's rotation, degrees clockwise.
    pub turn: f64,
    /// Page pixels per EMU.
    pub px_per_emu: f64,
}

impl FillAt {
    /// A fill that is not in a turned shape.
    pub fn flat(px_per_emu: f64) -> Self {
        Self {
            turn: 0.0,
            px_per_emu,
        }
    }
}

/// Nested rectangles a rectangular path gradient is drawn in.
const RINGS: usize = 32;
/// 96 dpi: EMU of a tiled picture's pixel.
const EMU_PER_TILE_PIXEL: f64 = 9_525.0;

/// The colour of a gradient at `at`: stops are in order of position.
pub(super) fn sample(stops: &[(f32, Rgba)], at: f32) -> Rgba {
    let Some(first) = stops.first() else {
        return [0, 0, 0, 0];
    };
    if at <= first.0 {
        return first.1;
    }
    for pair in stops.windows(2) {
        let ((a, ca), (b, cb)) = (pair[0], pair[1]);
        if at <= b {
            let share = if b > a { (at - a) / (b - a) } else { 1.0 };
            return std::array::from_fn(|i| {
                (f32::from(ca[i]) + (f32::from(cb[i]) - f32::from(ca[i])) * share).round() as u8
            });
        }
    }
    stops.last().map_or(first.1, |last| last.1)
}

impl SlideView {
    /// Paint `fill` over `area` (a path in `frame`, before `transform`).
    pub(super) fn fill_area(
        &mut self,
        fill: &Fill,
        area: &BezPath,
        frame: Rect,
        transform: Affine,
        at: FillAt,
    ) {
        self.ctx.set_transform(transform);
        match fill {
            Fill::Solid(rgba) => {
                self.ctx.set_paint(color(*rgba));
                self.ctx.fill_path(area);
            }
            Fill::Gradient(gradient) => self.paint_gradient(gradient, area, frame, at),
            Fill::Picture(picture) => self.fill_picture(picture, area, frame, at),
        }
        self.ctx.set_paint_transform(Affine::IDENTITY);
        self.ctx.set_transform(Affine::IDENTITY);
    }

    fn paint_gradient(&mut self, gradient: &Gradient, area: &BezPath, frame: Rect, at: FillAt) {
        let stops: Vec<(f32, Rgba)> = gradient
            .stops
            .iter()
            .map(|(position, rgba)| (position.clamp(0.0, 1.0), *rgba))
            .collect();
        match stops.as_slice() {
            [] => return,
            [(_, only)] => {
                self.ctx.set_paint(color(*only));
                self.ctx.fill_path(area);
                return;
            }
            _ => {}
        }
        let colors: Vec<(f32, Color)> = stops.iter().map(|(p, c)| (*p, color(*c))).collect();
        let (w, h) = (frame.width().max(1e-6), frame.height().max(1e-6));
        // The unit square stretched over the frame.
        let unit = Affine::translate((frame.x0, frame.y0)) * Affine::scale_non_uniform(w, h);
        match gradient.path {
            None => {
                let turn = if gradient.rotate_with_shape {
                    0.0
                } else {
                    at.turn
                };
                let (sin, cos) = (gradient.angle - turn).to_radians().sin_cos();
                let (start, end) = if gradient.scaled {
                    let half = (cos.abs() + sin.abs()) / 2.0;
                    self.ctx.set_paint_transform(unit);
                    (
                        (0.5 - cos * half, 0.5 - sin * half),
                        (0.5 + cos * half, 0.5 + sin * half),
                    )
                } else {
                    let half = (w * cos.abs() + h * sin.abs()) / 2.0;
                    let center = frame.center();
                    (
                        (center.x - cos * half, center.y - sin * half),
                        (center.x + cos * half, center.y + sin * half),
                    )
                };
                self.ctx.set_paint(
                    vello_cpu::peniko::Gradient::new_linear(start, end).with_stops(&colors[..]),
                );
                self.ctx.fill_path(area);
            }
            Some(GradientPath::Circle) => {
                let (fx, fy) = gradient.focus_point();
                // As far as the farthest corner.
                let radius = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]
                    .iter()
                    .map(|(x, y)| (x - fx).hypot(y - fy))
                    .fold(0.0_f64, f64::max)
                    .max(1e-3);
                self.ctx.set_paint_transform(unit);
                self.ctx.set_paint(
                    vello_cpu::peniko::Gradient::new_radial((fx, fy), radius as f32)
                        .with_stops(&colors[..]),
                );
                self.ctx.fill_path(area);
            }
            Some(GradientPath::Rect | GradientPath::Shape) => {
                self.fill_rings(&stops, gradient, area, frame);
            }
        }
    }

    /// A rectangular path gradient: rectangles shrinking to the focus, from
    /// the outer colour (position 1) to the inner one (position 0).
    fn fill_rings(
        &mut self,
        stops: &[(f32, Rgba)],
        gradient: &Gradient,
        area: &BezPath,
        frame: Rect,
    ) {
        let (fx, fy) = gradient.focus_point();
        let focus = Point::new(
            frame.x0 + fx * frame.width(),
            frame.y0 + fy * frame.height(),
        );
        let scaled = |k: f64| {
            Rect::new(
                focus.x + (frame.x0 - focus.x) * k,
                focus.y + (frame.y0 - focus.y) * k,
                focus.x + (frame.x1 - focus.x) * k,
                focus.y + (frame.y1 - focus.y) * k,
            )
        };
        let opaque = stops.iter().all(|(_, c)| c[3] == 255);
        self.ctx.push_clip_layer(area);
        // The colour beyond the frame's edge, when the focus is off centre.
        for i in 0..RINGS {
            let outer = 1.0 - i as f64 / RINGS as f64;
            let inner = 1.0 - (i + 1) as f64 / RINGS as f64;
            let at = (outer - 0.5 / RINGS as f64) as f32;
            self.ctx.set_paint(color(sample(stops, at)));
            if opaque || i == RINGS - 1 {
                self.ctx.fill_path(&scaled(outer).to_path_cw());
            } else {
                // A band: the outer rectangle with the inner one cut out.
                let mut band = scaled(outer).to_path_cw();
                band.extend(scaled(inner).to_path_ccw());
                self.ctx.fill_path(&band);
            }
        }
        self.ctx.pop_layer();
    }

    fn fill_picture(&mut self, fill: &PictureFill, area: &BezPath, frame: Rect, at: FillAt) {
        let Some(image) = self.images.get(&fill.image) else {
            return;
        };
        let alpha = if fill.alpha.is_finite() {
            fill.alpha.clamp(0.0, 1.0)
        } else {
            1.0
        };
        // The renderer cannot give an image sampler an opacity (it stops
        // with "not implemented"), so a layer carries it.
        if alpha < 1.0 {
            self.ctx.push_opacity_layer(alpha);
        }
        self.draw_picture(fill, &image, area, frame, at);
        if alpha < 1.0 {
            self.ctx.pop_layer();
        }
    }

    fn draw_picture(
        &mut self,
        fill: &PictureFill,
        image: &Arc<Pixmap>,
        area: &BezPath,
        frame: Rect,
        at: FillAt,
    ) {
        let (iw, ih) = (f64::from(image.width()), f64::from(image.height()));
        match &fill.mode {
            PictureMode::Stretch { insets } => {
                let [l, t, r, b] = *insets;
                let rect = Rect::new(
                    frame.x0 + l * frame.width(),
                    frame.y0 + t * frame.height(),
                    frame.x1 - r * frame.width(),
                    frame.y1 - b * frame.height(),
                );
                if !(rect.width() > 0.0 && rect.height() > 0.0) {
                    return;
                }
                let [cl, ct, cr, cb] = fill.crop;
                let source_w = (iw * (1.0 - cl - cr)).max(1e-3);
                let source_h = (ih * (1.0 - ct - cb)).max(1e-3);
                let paint = Affine::translate((rect.x0, rect.y0))
                    * Affine::scale_non_uniform(rect.width() / source_w, rect.height() / source_h)
                    * Affine::translate((-cl * iw, -ct * ih));
                self.ctx.push_clip_layer(area);
                self.ctx
                    .set_paint(picture_paint(image, Extend::Pad, Extend::Pad));
                self.ctx.set_paint_transform(paint);
                self.ctx.fill_rect(&rect);
                self.ctx.pop_layer();
            }
            PictureMode::Tile(tile) => {
                let (sx, sy) = (
                    if tile.scale.0.is_finite() {
                        tile.scale.0
                    } else {
                        1.0
                    },
                    if tile.scale.1.is_finite() {
                        tile.scale.1
                    } else {
                        1.0
                    },
                );
                let per = at.px_per_emu;
                let tile_w = (iw * EMU_PER_TILE_PIXEL * per * sx.clamp(0.01, 100.0)).max(2.0);
                let tile_h = (ih * EMU_PER_TILE_PIXEL * per * sy.clamp(0.01, 100.0)).max(2.0);
                let (ax, ay) = (f64::from(tile.align.0), f64::from(tile.align.1));
                let x = frame.x0 + (frame.width() - tile_w) * ax + tile.offset.0 as f64 * per;
                let y = frame.y0 + (frame.height() - tile_h) * ay + tile.offset.1 as f64 * per;
                // Copies start at the aligned corner and run in both
                // directions.
                let paint =
                    Affine::translate((x, y)) * Affine::scale_non_uniform(tile_w / iw, tile_h / ih);
                let extend = |flip: bool| {
                    if flip {
                        Extend::Reflect
                    } else {
                        Extend::Repeat
                    }
                };
                self.ctx.set_paint(picture_paint(
                    image,
                    extend(tile.flip.0),
                    extend(tile.flip.1),
                ));
                self.ctx.set_paint_transform(paint);
                self.ctx.fill_path(area);
            }
        }
    }
}

fn picture_paint(image: &Arc<Pixmap>, x: Extend, y: Extend) -> Image {
    Image {
        image: ImageSource::Pixmap(image.clone()),
        sampler: ImageSampler {
            x_extend: x,
            y_extend: y,
            quality: ImageQuality::Medium,
            alpha: 1.0,
        },
    }
}

/// A rectangle as a path whose winding is the reverse of
/// [`RectPaths::to_path_cw`], for cutting a hole.
trait RectPaths {
    fn to_path_cw(&self) -> BezPath;
    fn to_path_ccw(&self) -> BezPath;
}

impl RectPaths for Rect {
    fn to_path_cw(&self) -> BezPath {
        let mut path = BezPath::new();
        path.move_to((self.x0, self.y0));
        path.line_to((self.x1, self.y0));
        path.line_to((self.x1, self.y1));
        path.line_to((self.x0, self.y1));
        path.close_path();
        path
    }

    fn to_path_ccw(&self) -> BezPath {
        let mut path = BezPath::new();
        path.move_to((self.x0, self.y0));
        path.line_to((self.x0, self.y1));
        path.line_to((self.x1, self.y1));
        path.line_to((self.x1, self.y0));
        path.close_path();
        path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_read_off_the_stops() {
        let stops = [(0.0, [0, 0, 0, 255]), (1.0, [200, 100, 50, 255])];
        assert_eq!(sample(&stops, 0.0), [0, 0, 0, 255]);
        assert_eq!(sample(&stops, 0.5), [100, 50, 25, 255]);
        assert_eq!(sample(&stops, 2.0), [200, 100, 50, 255]);
        assert_eq!(sample(&stops, -1.0), [0, 0, 0, 255]);
        let late = [(0.5, [10, 10, 10, 0]), (0.5, [20, 20, 20, 255])];
        assert_eq!(sample(&late, 0.25), [10, 10, 10, 0]);
        assert_eq!(sample(&[], 0.3), [0, 0, 0, 0]);
    }
}
