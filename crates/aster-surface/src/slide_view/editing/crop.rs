//! Crop mode: cropping a picture on the slide.
//!
//! [`SlideView::begin_crop`] enters it for the one selected picture. The view
//! then shows the whole picture, dimmed where it is outside the crop; the
//! picture's frame has eight crop handles (black brackets, not the round
//! white resize squares: their cursors are `Cursor::Crop*`), and the corners
//! of the dimmed whole picture have small hollow squares of their own. With
//! the pointer:
//!
//! - a press on a crop handle and a drag crops that edge (or two edges for a
//!   corner; Shift keeps the ratio of the frame). The pixels of the picture
//!   stay where they are on the slide, so the frame follows the cut edge;
//! - a press inside the frame and a drag moves the picture under the crop;
//! - a press on a corner of the whole picture and a drag scales the picture
//!   under the crop (about the opposite corner, in proportion);
//! - a press anywhere else ends the mode (accepting) and then acts as an
//!   ordinary press (it selects what is there).
//!
//! Return ends it accepting, Escape gives up. Every other command, going to
//! another slide, undo and redo end it first, accepting (so that undo
//! takes the whole crop back in one step). The whole session is one step of
//! undo. Alt (crop from the centre) is not supported: the pointer functions
//! take no Alt flag.
//!
//! While the mode lasts the picture's crop and frame are changed live
//! (outside the history, as every drag is); only the end puts one step in.

use aster_slides::picture::{clamp_crop, frame_for_crop};
use aster_slides::{Frame, Shape, Slide};
use vello_cpu::kurbo::{Affine, Point, Rect, Stroke, Vec2};

use super::{Change, Cursor, HANDLE, Handle, SlideView, Step, groups};
use crate::slide_view::{color, shape_transform};
use std::sync::Arc;

/// What a crop handle is: the eight handles of the frame, and the corners of
/// the whole picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CropHandleKind {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
    /// A corner of the whole picture (scales the picture under the crop):
    /// top left, top right, bottom right, bottom left.
    PictureTopLeft,
    PictureTopRight,
    PictureBottomRight,
    PictureBottomLeft,
}

/// A handle in crop mode: where it is on the view (physical pixels, its
/// centre) and the cursor over it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CropHandle {
    pub kind: CropHandleKind,
    pub x: f64,
    pub y: f64,
    pub cursor: Cursor,
}

/// Crop mode: the picture and the slide as it was when the mode began.
#[derive(Clone, Debug)]
pub(crate) struct CropMode {
    shape: usize,
    before: Box<Slide>,
    grab: Option<Grab>,
}

#[derive(Clone, Copy, Debug)]
enum GrabKind {
    Edge(Handle),
    Picture,
    Corner(Handle),
}

/// A press being followed, with the state it began from.
#[derive(Clone, Copy, Debug)]
struct Grab {
    kind: GrabKind,
    from: Point,
    frame: Frame,
    crop: [f64; 4],
}

/// The EMU the picture takes for one whole picture: across and down.
fn scales(frame: Frame, crop: [f64; 4]) -> (f64, f64) {
    (
        frame.width as f64 / (1.0 - crop[0] - crop[2]).max(1e-3),
        frame.height as f64 / (1.0 - crop[1] - crop[3]).max(1e-3),
    )
}

/// The cursor of a crop handle: the resize cursor of its direction, as a
/// crop one.
fn crop_cursor(cursor: Cursor) -> Cursor {
    match cursor {
        Cursor::ResizeX => Cursor::CropX,
        Cursor::ResizeY => Cursor::CropY,
        Cursor::ResizeDown => Cursor::CropDown,
        Cursor::ResizeUp => Cursor::CropUp,
        other => other,
    }
}

impl SlideView {
    /// Whether a picture can be cropped now: exactly one picture of the
    /// slide is selected, no show runs, no composition is in progress.
    pub fn can_begin_crop(&self) -> bool {
        !self.presenting && !self.is_composing() && self.crop_target().is_some()
    }

    /// The one selected picture that is the slide's own, by index.
    pub(super) fn crop_target(&self) -> Option<usize> {
        let super::Selection::Shape(index) = self.selection else {
            return None;
        };
        let shape = self
            .presentation
            .slides
            .get(self.current)?
            .shapes
            .get(index)?;
        (!shape.inherited && shape.picture.is_some()).then_some(index)
    }

    /// Whether the view is in crop mode.
    pub fn is_cropping(&self) -> bool {
        self.cropping.is_some()
    }

    /// Enter crop mode for the selected picture. False where
    /// [`SlideView::can_begin_crop`] is, or when already in it.
    pub fn begin_crop(&mut self) -> bool {
        self.commit_preedit();
        if self.cropping.is_some() || !self.can_begin_crop() {
            return false;
        }
        let Some(shape) = self.crop_target() else {
            return false;
        };
        self.drag = None;
        self.goal_x = None;
        self.cropping = Some(CropMode {
            shape,
            before: Box::new(self.presentation.slides[self.current].clone()),
            grab: None,
        });
        self.touch();
        true
    }

    /// Leave crop mode: `accept` keeps the crop (one step of undo when it
    /// changed anything), else the picture is as it was. False when not in
    /// the mode.
    pub fn end_crop(&mut self, accept: bool) -> bool {
        let Some(mode) = self.cropping.take() else {
            return false;
        };
        let index = self.current;
        if index >= self.presentation.slides.len() {
            self.touch();
            return true;
        }
        if accept {
            let after = self.presentation.slides[index].clone();
            if after != *mode.before {
                let selection = self.selection.clone();
                self.push(Step {
                    change: Change::Slide(index, mode.before, Box::new(after)),
                    before: (index, selection.clone()),
                    after: (index, selection),
                    typing: None,
                });
            }
        } else {
            Arc::make_mut(&mut self.presentation).slides[index] = *mode.before;
        }
        self.forget(Some(index));
        true
    }

    /// Commands that change the slide end crop mode first, accepting.
    pub(in crate::slide_view) fn leave_crop(&mut self) {
        if self.cropping.is_some() {
            self.end_crop(true);
        }
    }

    /// The picture in crop mode.
    fn cropped(&self) -> Option<(usize, &Shape)> {
        let mode = self.cropping.as_ref()?;
        let shape = self
            .presentation
            .slides
            .get(self.current)?
            .shapes
            .get(mode.shape)?;
        shape.picture.is_some().then_some((mode.shape, shape))
    }

    /// The corners of the whole picture, in the shape's own (unturned,
    /// unflipped) rectangle on the view: top left, top right, bottom right,
    /// bottom left.
    fn picture_corners(&self, shape: &Shape) -> [Point; 4] {
        let (rect, _) = self.placed(shape);
        let (_, per) = self.page();
        let crop = shape.picture.as_ref().map_or([0.0; 4], |p| p.crop);
        let (sx, sy) = scales(shape.frame, crop);
        let (x0, y0) = (rect.x0 - crop[0] * sx * per, rect.y0 - crop[1] * sy * per);
        let (x1, y1) = (x0 + sx * per, y0 + sy * per);
        [
            Point::new(x0, y0),
            Point::new(x1, y0),
            Point::new(x1, y1),
            Point::new(x0, y1),
        ]
    }

    /// The handles of crop mode, with where they are on the view and their
    /// cursors; empty when not in the mode.
    pub fn crop_handles(&self) -> Vec<CropHandle> {
        let Some((_, shape)) = self.cropped() else {
            return Vec::new();
        };
        let flips = (shape.flip_h, shape.flip_v);
        let mut out: Vec<CropHandle> = self
            .handles(shape)
            .into_iter()
            .map(|(handle, at)| CropHandle {
                kind: match handle {
                    Handle::TopLeft => CropHandleKind::TopLeft,
                    Handle::Top => CropHandleKind::Top,
                    Handle::TopRight => CropHandleKind::TopRight,
                    Handle::Right => CropHandleKind::Right,
                    Handle::BottomRight => CropHandleKind::BottomRight,
                    Handle::Bottom => CropHandleKind::Bottom,
                    Handle::BottomLeft => CropHandleKind::BottomLeft,
                    Handle::Left => CropHandleKind::Left,
                },
                x: at.x,
                y: at.y,
                cursor: crop_cursor(groups::handle_cursor(handle, shape.rotation, flips)),
            })
            .collect();
        let (_, transform) = self.placed(shape);
        let corners = self.picture_corners(shape);
        for (i, (kind, handle)) in [
            (CropHandleKind::PictureTopLeft, Handle::TopLeft),
            (CropHandleKind::PictureTopRight, Handle::TopRight),
            (CropHandleKind::PictureBottomRight, Handle::BottomRight),
            (CropHandleKind::PictureBottomLeft, Handle::BottomLeft),
        ]
        .into_iter()
        .enumerate()
        {
            let at = transform * corners[i];
            out.push(CropHandle {
                kind,
                x: at.x,
                y: at.y,
                cursor: crop_cursor(groups::handle_cursor(handle, shape.rotation, flips)),
            });
        }
        out
    }

    /// What is under a point in crop mode.
    fn crop_hit(&self, point: Point) -> Option<GrabKind> {
        let (_, shape) = self.cropped()?;
        let reach = HANDLE * self.s() * 1.5;
        let near = |at: Point| (at - point).hypot() <= reach;
        if let Some((handle, _)) = self.handles(shape).into_iter().find(|(_, at)| near(*at)) {
            return Some(GrabKind::Edge(handle));
        }
        let (rect, transform) = self.placed(shape);
        let corners = self.picture_corners(shape);
        for (i, handle) in [
            Handle::TopLeft,
            Handle::TopRight,
            Handle::BottomRight,
            Handle::BottomLeft,
        ]
        .into_iter()
        .enumerate()
        {
            if near(transform * corners[i]) {
                return Some(GrabKind::Corner(handle));
            }
        }
        let local = transform.inverse() * point;
        rect.contains(local).then_some(GrabKind::Picture)
    }

    /// A press in crop mode: `None` for a press that ended it (the caller
    /// goes on with the ordinary press), else whether anything changed.
    pub(super) fn crop_press(&mut self, x: f64, y: f64) -> Option<bool> {
        self.cropping.as_ref()?;
        let point = Point::new(x, y);
        let Some(kind) = self.crop_hit(point) else {
            self.end_crop(true);
            return None;
        };
        let (_, shape) = self.cropped()?;
        let grab = Grab {
            kind,
            from: point,
            frame: shape.frame,
            crop: shape.picture.as_ref()?.crop,
        };
        if let Some(mode) = &mut self.cropping {
            mode.grab = Some(grab);
        }
        Some(false)
    }

    /// The pointer moved in crop mode; `None` when not in it.
    pub(super) fn crop_drag(&mut self, x: f64, y: f64, shift: bool) -> Option<bool> {
        let mode = self.cropping.as_ref()?;
        let Some(grab) = mode.grab else {
            return Some(false);
        };
        let index = self.current;
        let shape_index = mode.shape;
        let shape = self
            .presentation
            .slides
            .get(index)?
            .shapes
            .get(shape_index)?;
        let (_, per) = self.page();
        // The movement in the picture's own axes, EMU.
        let (_, transform) = self.placed(shape);
        let c = transform.as_coeffs();
        let linear = Affine::new([c[0], c[1], c[2], c[3], 0.0, 0.0]);
        let moved = linear.inverse() * Point::new(x - grab.from.x, y - grab.from.y);
        let delta = Vec2::new(moved.x / per, moved.y / per);
        let (rotation, flips) = (shape.rotation, (shape.flip_h, shape.flip_v));
        let (crop, frame) = match grab.kind {
            GrabKind::Edge(handle) => {
                let crop = edge_crop(grab.frame, grab.crop, handle, delta, shift);
                (
                    crop,
                    frame_for_crop(grab.frame, grab.crop, crop, rotation, flips),
                )
            }
            GrabKind::Picture => (shifted_crop(grab.frame, grab.crop, delta), grab.frame),
            GrabKind::Corner(handle) => (
                scaled_crop(grab.frame, grab.crop, handle, delta),
                grab.frame,
            ),
        };
        let slide = &mut Arc::make_mut(&mut self.presentation).slides[index];
        let found = slide.shapes.get_mut(shape_index)?;
        let picture = found.picture.as_mut()?;
        if picture.crop == crop && found.frame == frame {
            return Some(false);
        }
        picture.crop = crop;
        found.frame = frame;
        self.forget(Some(index));
        Some(true)
    }

    /// The button went up in crop mode: the grab is over (the mode goes on).
    pub(super) fn crop_release(&mut self) -> Option<bool> {
        let mode = self.cropping.as_mut()?;
        let was = mode.grab.take().is_some();
        if was {
            self.touch();
        }
        Some(was)
    }

    /// The pointer's look over a point in crop mode.
    pub(super) fn crop_cursor_at(&self, point: Point) -> Option<Cursor> {
        let (_, shape) = self.cropped()?;
        let flips = (shape.flip_h, shape.flip_v);
        Some(match self.crop_hit(point) {
            Some(GrabKind::Edge(handle) | GrabKind::Corner(handle)) => {
                crop_cursor(groups::handle_cursor(handle, shape.rotation, flips))
            }
            Some(GrabKind::Picture) => Cursor::Move,
            None => Cursor::Default,
        })
    }

    /// The whole picture dimmed around the frame, the frame, and the crop
    /// handles.
    pub(super) fn draw_crop(&mut self, page: Rect) {
        let presentation = self.presentation.clone();
        let Some(slide) = presentation.slides.get(self.current) else {
            return;
        };
        let Some(mode) = &self.cropping else {
            return;
        };
        let Some(shape) = slide.shapes.get(mode.shape) else {
            return;
        };
        let Some(picture) = &shape.picture else {
            return;
        };
        let s = self.s();
        let per = page.width() / presentation.size.0.max(1) as f64;
        let rect = Self::frame_rect(&shape.frame, page, per);
        let transform = shape_transform(shape, rect);
        let [tl, _, br, _] = self.picture_corners(shape);
        let whole = Rect::new(tl.x, tl.y, br.x, br.y);
        if let Some(image) = self.images.get_adjusted(&picture.image, &picture.look) {
            let (w, h) = (f64::from(image.width()), f64::from(image.height()));
            let paint = Affine::translate((whole.x0, whole.y0))
                * Affine::scale_non_uniform(whole.width() / w, whole.height() / h);
            // The four strips of the whole picture outside the frame.
            let strips = [
                Rect::new(whole.x0, whole.y0, whole.x1, rect.y0.min(whole.y1)),
                Rect::new(whole.x0, rect.y1.max(whole.y0), whole.x1, whole.y1),
                Rect::new(
                    whole.x0,
                    rect.y0.max(whole.y0),
                    rect.x0.min(whole.x1),
                    rect.y1.min(whole.y1),
                ),
                Rect::new(
                    rect.x1.max(whole.x0),
                    rect.y0.max(whole.y0),
                    whole.x1,
                    rect.y1.min(whole.y1),
                ),
            ];
            self.ctx.set_transform(transform);
            // The renderer cannot give an image an opacity: a layer does.
            self.ctx.push_opacity_layer(0.4);
            self.ctx.set_paint(vello_cpu::Image {
                image: vello_cpu::ImageSource::Pixmap(image),
                sampler: vello_cpu::peniko::ImageSampler {
                    quality: vello_cpu::peniko::ImageQuality::Medium,
                    ..Default::default()
                },
            });
            self.ctx.set_paint_transform(paint);
            for strip in strips {
                if strip.width() > 0.0 && strip.height() > 0.0 {
                    self.ctx.fill_rect(&strip);
                }
            }
            self.ctx.set_paint_transform(Affine::IDENTITY);
            self.ctx.pop_layer();
        }
        // The frame, and the outline of the whole picture.
        self.ctx.set_transform(transform);
        let line = (1.5 * s).round().max(1.0);
        self.ctx.set_paint(color(self.style.accent));
        self.ctx.set_stroke(Stroke::new(line));
        self.ctx.stroke_rect(&rect);
        self.ctx
            .set_stroke(Stroke::new(s.max(1.0)).with_dashes(0.0, [4.0 * s, 3.0 * s]));
        self.ctx.stroke_rect(&whole);
        // The crop handles: black brackets outside the frame's corners and
        // bars outside its edges.
        let thick = 3.0 * s;
        let long = 14.0 * s;
        self.ctx.set_paint(color([0x1a, 0x1a, 0x1a, 0xff]));
        for handle in Handle::ALL {
            let (fx, fy) = handle.at();
            let (px, py) = (rect.x0 + rect.width() * fx, rect.y0 + rect.height() * fy);
            let out_x = if fx == 0.0 { -1.0 } else { 1.0 };
            let out_y = if fy == 0.0 { -1.0 } else { 1.0 };
            let bars: [(f64, f64, f64, f64); 2] = if fx != 0.5 && fy != 0.5 {
                [
                    (
                        px + out_x * thick,
                        py,
                        px - out_x * long,
                        py + out_y * thick,
                    ),
                    (
                        px,
                        py + out_y * thick,
                        px + out_x * thick,
                        py - out_y * long,
                    ),
                ]
            } else if fy == 0.5 {
                [
                    (px, py - long, px + out_x * thick, py + long),
                    (0.0, 0.0, 0.0, 0.0),
                ]
            } else {
                [
                    (px - long, py, px + long, py + out_y * thick),
                    (0.0, 0.0, 0.0, 0.0),
                ]
            };
            for (a, b, c, d) in bars {
                let bar = Rect::new(a.min(c), b.min(d), a.max(c), b.max(d));
                if bar.width() > 0.0 && bar.height() > 0.0 {
                    self.ctx.fill_rect(&bar);
                }
            }
        }
        // The corners of the whole picture, where they are not the frame's.
        self.ctx.set_transform(Affine::IDENTITY);
        let half = HANDLE * s / 2.0;
        let (_, transform) = self.placed(shape);
        for (i, corner) in self.picture_corners(shape).into_iter().enumerate() {
            let frame_corner = [
                Point::new(rect.x0, rect.y0),
                Point::new(rect.x1, rect.y0),
                Point::new(rect.x1, rect.y1),
                Point::new(rect.x0, rect.y1),
            ][i];
            if (corner - frame_corner).hypot() < HANDLE * s {
                continue;
            }
            let at = transform * corner;
            let square = Rect::new(at.x - half, at.y - half, at.x + half, at.y + half);
            self.ctx.set_paint(color([0xff, 0xff, 0xff, 0xff]));
            self.ctx.fill_rect(&square);
            self.ctx.set_paint(color(self.style.accent));
            self.ctx.set_stroke(Stroke::new(s.max(1.0)));
            self.ctx.stroke_rect(&square);
        }
    }
}

/// The crop after dragging `handle` by `delta` (EMU, in the picture's axes)
/// from the frame and crop the drag began with. `keep` keeps the frame's
/// ratio at a corner.
pub(super) fn edge_crop(
    frame: Frame,
    crop: [f64; 4],
    handle: Handle,
    delta: Vec2,
    keep: bool,
) -> [f64; 4] {
    let crop = clamp_crop(crop);
    let (sx, sy) = scales(frame, crop);
    let (fx, fy) = handle.at();
    let mut c = crop;
    if fx == 0.0 {
        c[0] = crop[0] + delta.x / sx;
    } else if fx == 1.0 {
        c[2] = crop[2] - delta.x / sx;
    }
    if fy == 0.0 {
        c[1] = crop[1] + delta.y / sy;
    } else if fy == 1.0 {
        c[3] = crop[3] - delta.y / sy;
    }
    if keep && fx != 0.5 && fy != 0.5 && frame.width > 0 && frame.height > 0 {
        let (w0, h0) = (frame.width as f64, frame.height as f64);
        let (w1, h1) = (sx * (1.0 - c[0] - c[2]), sy * (1.0 - c[1] - c[3]));
        let grow = (w1 / w0).max(h1 / h0).max(0.0);
        let (vw, vh) = (w0 * grow / sx, h0 * grow / sy);
        if fx == 0.0 {
            c[0] = 1.0 - c[2] - vw;
        } else {
            c[2] = 1.0 - c[0] - vw;
        }
        if fy == 0.0 {
            c[1] = 1.0 - c[3] - vh;
        } else {
            c[3] = 1.0 - c[1] - vh;
        }
    }
    clamp_crop(c)
}

/// The crop after moving the picture by `delta` under a frame that stays.
pub(super) fn shifted_crop(frame: Frame, crop: [f64; 4], delta: Vec2) -> [f64; 4] {
    let crop = clamp_crop(crop);
    let (sx, sy) = scales(frame, crop);
    // How far it can go before a margin is more than a whole picture.
    let limit = |a: f64, b: f64, scale: f64, d: f64| d.clamp(-scale * (b + 1.0), scale * (a + 1.0));
    let dx = limit(crop[0], crop[2], sx, delta.x);
    let dy = limit(crop[1], crop[3], sy, delta.y);
    [
        crop[0] - dx / sx,
        crop[1] - dy / sy,
        crop[2] + dx / sx,
        crop[3] + dy / sy,
    ]
}

/// The crop after dragging the corner `handle` of the whole picture by
/// `delta`: the picture scales in proportion about the opposite corner,
/// under the frame that stays.
pub(super) fn scaled_crop(frame: Frame, crop: [f64; 4], handle: Handle, delta: Vec2) -> [f64; 4] {
    let crop = clamp_crop(crop);
    let (sx, sy) = scales(frame, crop);
    let (fx, fy) = handle.at();
    // The whole picture: its left and top edges, and the opposite corner.
    let left = frame.x as f64 - crop[0] * sx;
    let top = frame.y as f64 - crop[1] * sy;
    let corner = (left + fx * sx, top + fy * sy);
    let opposite = (left + (1.0 - fx) * sx, top + (1.0 - fy) * sy);
    let arm = (corner.0 - opposite.0, corner.1 - opposite.1);
    let length = arm.0 * arm.0 + arm.1 * arm.1;
    if length <= 0.0 {
        return crop;
    }
    let pulled = (arm.0 + delta.x, arm.1 + delta.y);
    let grow = ((pulled.0 * arm.0 + pulled.1 * arm.1) / length).clamp(0.05, 20.0);
    let (nx, ny) = (sx * grow, sy * grow);
    let (nleft, ntop) = (opposite.0 - (1.0 - fx) * nx, opposite.1 - (1.0 - fy) * ny);
    let (fr, fb) = (
        (frame.x + frame.width) as f64,
        (frame.y + frame.height) as f64,
    );
    clamp_crop([
        (frame.x as f64 - nleft) / nx,
        (frame.y as f64 - ntop) / ny,
        (nleft + nx - fr) / nx,
        (ntop + ny - fb) / ny,
    ])
}
