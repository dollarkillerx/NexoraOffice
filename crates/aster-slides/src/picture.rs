//! Pictures: how a picture is cropped and how it is recoloured.
//!
//! A [`crate::Picture`] shows part of an image in its shape's frame. The
//! crop says how much of the image is cut off each side, as shares of the
//! whole image (`a:srcRect`); a negative share is a margin around the image
//! (the frame is then larger than the picture it shows). What is visible
//! is stretched over the frame, so the picture is distorted unless the
//! frame has the ratio of the visible part.
//!
//! Cropping moves the frame with it so that the pixels of the picture stay
//! where they are on the slide ([`set_crop`]): the edge you cut goes, the
//! rest does not move, as PowerPoint does it (also for a turned or flipped
//! picture: the frame is turned about its own centre, so its position has
//! to be worked out on the slide).
//!
//! The look is what the file says about the picture's colours (`a:blip`
//! children): see [`PictureLook`]. It is drawn when the picture is drawn
//! and written back as it is; the image bytes are never changed.

use crate::{Frame, Picture, Rgba, Shape};

/// The least share of the image that stays visible in each direction.
pub const MIN_VISIBLE: f64 = 0.01;
/// The most a margin can be (a negative crop), as a share of the image.
pub const MAX_MARGIN: f64 = 1.0;

/// How the colours of a picture are changed (`a:grayscl`, `a:biLevel`,
/// `a:duotone`); at most one of them applies.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Recolour {
    #[default]
    None,
    /// Shades of grey (`a:grayscl`).
    Grayscale,
    /// Black and white: lighter than the threshold (0 to 1) is white
    /// (`a:biLevel`).
    BlackAndWhite(f32),
    /// Two colours, the dark and the light one; the picture's greys run
    /// between them (`a:duotone`).
    Duotone(Rgba, Rgba),
}

/// What a picture's `a:blip` says about its colours.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PictureLook {
    /// How much one can see through it: 0 (opaque) to 1 (`a:alphaModFix`
    /// says the opposite, `amt` 100 000 being opaque).
    pub transparency: f32,
    /// -1 to 1: `a:lum bright`, 1 being 100 %.
    pub brightness: f32,
    /// -1 to 1: `a:lum contrast`.
    pub contrast: f32,
    pub recolour: Recolour,
    /// The colour that is made transparent (`a:clrChange`, from colour; the
    /// to colour is only read as "transparent").
    pub clear: Option<Rgba>,
}

impl PictureLook {
    /// Whether the picture is drawn as it is.
    pub fn is_plain(&self) -> bool {
        *self == PictureLook::default()
    }

    /// The look with every value brought into its range (a file or a
    /// command may give anything, also not a number).
    pub fn clamped(mut self) -> Self {
        let unit = |v: f32, lo: f32| if v.is_finite() { v.clamp(lo, 1.0) } else { 0.0 };
        self.transparency = unit(self.transparency, 0.0);
        self.brightness = unit(self.brightness, -1.0);
        self.contrast = unit(self.contrast, -1.0);
        if let Recolour::BlackAndWhite(threshold) = &mut self.recolour {
            *threshold = unit(*threshold, 0.0);
        }
        self
    }
}

impl Picture {
    /// A picture of these bytes, whole, as it is, with its proportions
    /// locked.
    pub fn new(image: std::sync::Arc<[u8]>) -> Self {
        Self {
            image,
            lock_aspect: true,
            ..Self::default()
        }
    }
}

/// A crop brought into range: every side from `-MAX_MARGIN` to less than 1,
/// not a number is 0, and at least [`MIN_VISIBLE`] of the image left in each
/// direction (the sides are cut back in proportion when they leave less).
pub fn clamp_crop(crop: [f64; 4]) -> [f64; 4] {
    let mut c = crop.map(|v| {
        if v.is_finite() {
            v.clamp(-MAX_MARGIN, 1.0 - MIN_VISIBLE)
        } else {
            0.0
        }
    });
    for (a, b) in [(0, 2), (1, 3)] {
        let left = 1.0 - c[a] - c[b];
        if left < MIN_VISIBLE {
            // Take the excess off the cut parts only.
            let cut = c[a].max(0.0) + c[b].max(0.0);
            let excess = MIN_VISIBLE - left;
            if cut > 0.0 {
                let keep = ((cut - excess) / cut).max(0.0);
                c[a] = if c[a] > 0.0 { c[a] * keep } else { c[a] };
                c[b] = if c[b] > 0.0 { c[b] * keep } else { c[b] };
            }
        }
    }
    c
}

/// The offset `(dx, dy)` from a frame's centre in its own axes, as it is on
/// the slide when the frame is flipped and turned (clockwise, degrees).
fn on_slide(dx: f64, dy: f64, rotation: f64, flips: (bool, bool)) -> (f64, f64) {
    let (mut dx, mut dy) = (dx, dy);
    if flips.0 {
        dx = -dx;
    }
    if flips.1 {
        dy = -dy;
    }
    let (sin, cos) = rotation.to_radians().sin_cos();
    (dx * cos - dy * sin, dx * sin + dy * cos)
}

/// The frame that shows the crop `to` with every pixel of the picture where
/// it is on the slide when `frame` shows the crop `from`: the picture keeps
/// its scale, the edges that moved carry the frame with them.
pub fn frame_for_crop(
    frame: Frame,
    from: [f64; 4],
    to: [f64; 4],
    rotation: f64,
    flips: (bool, bool),
) -> Frame {
    let from = clamp_crop(from);
    let to = clamp_crop(to);
    let [l, t, r, b] = from;
    let [l2, t2, r2, b2] = to;
    // EMU of the frame to one whole picture.
    let sx = frame.width as f64 / (1.0 - l - r);
    let sy = frame.height as f64 / (1.0 - t - b);
    let new_w = (sx * (1.0 - l2 - r2)).max(1.0);
    let new_h = (sy * (1.0 - t2 - b2)).max(1.0);
    let (cx, cy) = (
        frame.x as f64 + frame.width as f64 / 2.0,
        frame.y as f64 + frame.height as f64 / 2.0,
    );
    // Where the corner of the new visible part is, from the old centre.
    let from_centre = (
        frame.x as f64 + (l2 - l) * sx - cx,
        frame.y as f64 + (t2 - t) * sy - cy,
    );
    let corner = on_slide(from_centre.0, from_centre.1, rotation, flips);
    let (px, py) = (cx + corner.0, cy + corner.1);
    // The new centre is the corner's half a frame on (in the frame's axes).
    let half = on_slide(new_w / 2.0, new_h / 2.0, rotation, flips);
    let (ncx, ncy) = (px + half.0, py + half.1);
    Frame::new(
        (ncx - new_w / 2.0).round() as i64,
        (ncy - new_h / 2.0).round() as i64,
        new_w.round() as i64,
        new_h.round() as i64,
    )
}

/// Give a picture shape the crop `crop` (brought into range) and the frame
/// that keeps its pixels in place. Returns whether anything changed; false
/// for a shape that is not a picture.
pub fn set_crop(shape: &mut Shape, crop: [f64; 4]) -> bool {
    let Some(picture) = shape.picture.as_ref() else {
        return false;
    };
    let to = clamp_crop(crop);
    let from = picture.crop;
    if from == to {
        return false;
    }
    let frame = frame_for_crop(
        shape.frame,
        from,
        to,
        shape.rotation,
        (shape.flip_h, shape.flip_v),
    );
    shape.frame = frame;
    if let Some(picture) = shape.picture.as_mut() {
        picture.crop = to;
    }
    true
}

/// The crop that leaves the largest centred part of what is visible now
/// with the ratio `width : height` (as the frame shows it: the visible part
/// is taken to have the frame's ratio). `None` for a ratio that is not a
/// positive number or a frame with no size.
pub fn crop_for_ratio(
    frame: Frame,
    current: [f64; 4],
    width: f64,
    height: f64,
) -> Option<[f64; 4]> {
    if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0)
        || frame.width <= 0
        || frame.height <= 0
    {
        return None;
    }
    let want = width / height;
    let have = frame.width as f64 / frame.height as f64;
    let [l, t, r, b] = clamp_crop(current);
    let (vis_w, vis_h) = (1.0 - l - r, 1.0 - t - b);
    let mut out = [l, t, r, b];
    if have > want {
        // Too wide: cut the sides.
        let cut = vis_w * (1.0 - want / have);
        out[0] = l + cut / 2.0;
        out[2] = r + cut / 2.0;
    } else {
        let cut = vis_h * (1.0 - have / want);
        out[1] = t + cut / 2.0;
        out[3] = b + cut / 2.0;
    }
    Some(clamp_crop(out))
}

/// The crop that makes a picture of the natural ratio `image_ratio` (width
/// over height) fill a frame of ratio `frame_ratio` (`fill`), or lie whole
/// inside it (not `fill`; the margins are negative shares).
pub fn crop_to_fill_or_fit(frame_ratio: f64, image_ratio: f64, fill: bool) -> Option<[f64; 4]> {
    if !(frame_ratio.is_finite() && image_ratio.is_finite())
        || frame_ratio <= 0.0
        || image_ratio <= 0.0
    {
        return None;
    }
    // How much wider the picture is than the frame.
    let wider = image_ratio / frame_ratio;
    let mut out = [0.0; 4];
    match (fill, wider > 1.0) {
        // Cut the sides of a wide picture, the top and bottom of a tall one.
        (true, true) => {
            out[0] = (1.0 - 1.0 / wider) / 2.0;
            out[2] = out[0];
        }
        (true, false) => {
            out[1] = (1.0 - wider) / 2.0;
            out[3] = out[1];
        }
        // Margins above and below a wide picture, at the sides of a tall one.
        (false, true) => {
            out[1] = -(wider - 1.0) / 2.0;
            out[3] = out[1];
        }
        (false, false) => {
            out[0] = -(1.0 / wider - 1.0) / 2.0;
            out[2] = out[0];
        }
    }
    Some(clamp_crop(out))
}

/// A picture shape's frame for an image of `width` by `height` pixels at
/// `dpi` dots to the inch, as large as it can be at its own size and still
/// in the slide of `page` EMU (never larger than itself).
pub fn natural_frame(pixels: (u32, u32), dpi: f64, page: (i64, i64)) -> (i64, i64) {
    let dpi = if dpi.is_finite() && dpi >= 1.0 {
        dpi
    } else {
        96.0
    };
    let per_pixel = crate::EMU_PER_INCH / dpi;
    let (mut w, mut h) = (
        f64::from(pixels.0.max(1)) * per_pixel,
        f64::from(pixels.1.max(1)) * per_pixel,
    );
    let fit = (page.0.max(1) as f64 / w)
        .min(page.1.max(1) as f64 / h)
        .min(1.0);
    w *= fit;
    h *= fit;
    (w.round().max(1.0) as i64, h.round().max(1.0) as i64)
}

#[cfg(test)]
#[path = "picture_tests.rs"]
mod tests;
