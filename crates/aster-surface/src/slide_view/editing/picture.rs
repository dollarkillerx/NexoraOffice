//! Commands for pictures: cropping by numbers, filling and fitting the
//! frame, replacing the image, resetting, the natural size, saving the
//! image out, colour adjustments, and inserting at a place. (Crop mode on
//! the slide is in `crop.rs`.)
//!
//! Crop commands act on the one selected picture; the colour commands and
//! the resets act on every selected picture. Each is one step of undo, ends
//! crop mode first (accepting), commits a composition, and is refused (false
//! or an error) while a show runs; the `can_` queries say whether the menu
//! may offer them. A picture of the layout or master is not edited.
//!
//! A crop is shares of the whole picture cut off the left, top, right and
//! bottom, each from -1 (a margin as wide as the picture) to just under 1,
//! with at least 1 % of the picture visible each way; the frame follows the
//! crop so that the pixels stay where they are on the slide (the crop and
//! the frame of the model: `aster_slides::picture`).

use std::sync::Arc;

use aster_slides::picture::{
    clamp_crop, crop_for_ratio, crop_to_fill_or_fit, natural_frame, set_crop,
};
use aster_slides::{Frame, Geometry, Picture, PictureLook, Recolour, Role, Shape};

use super::{Selection, SlideView};
use crate::picture_info;

/// The most pixels a picture may have when it replaces another or is
/// inserted: the decoder's own limit.
const MAX_PIXELS: u64 = aster_image::MAX_PIXELS;

/// The bytes of a picture as the file has them, and the extension of a file
/// that holds them.
#[derive(Clone, Debug, PartialEq)]
pub struct PictureBytes {
    pub bytes: Arc<[u8]>,
    /// `png`, `jpg`, `gif`, `bmp`, `tif`, `emf`, `wmf`, `svg`, or `bin`
    /// for a kind that is not known.
    pub extension: &'static str,
}

/// Why a picture could not be put in the place of another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureError {
    /// No picture is selected that can be replaced, or a show runs.
    NotAPicture,
    /// A format that is not decoded (GIF, BMP, TIFF, EMF, WMF, SVG ...):
    /// only PNG and JPEG are.
    Unsupported,
    /// More pixels than a picture may have.
    TooLarge,
    /// The file is damaged.
    Broken,
}

/// The one value of all the items, or `None` when there are none or they
/// differ.
fn shared<T: PartialEq>(mut items: impl Iterator<Item = T>) -> Option<T> {
    let first = items.next()?;
    items.all(|item| item == first).then_some(first)
}

impl SlideView {
    /// The selected shapes that are pictures of the slide itself.
    fn picture_shapes(&self) -> Vec<usize> {
        let Some(slide) = self.presentation.slides.get(self.current) else {
            return Vec::new();
        };
        if !matches!(
            self.selection,
            Selection::Shape(_) | Selection::Shapes(_) | Selection::Objects { .. }
        ) {
            return Vec::new();
        }
        self.selection
            .shapes()
            .into_iter()
            .filter(|&i| {
                slide
                    .shapes
                    .get(i)
                    .is_some_and(|s| !s.inherited && s.picture.is_some())
            })
            .collect()
    }

    fn picture_at(&self, index: usize) -> Option<&Picture> {
        self.presentation
            .slides
            .get(self.current)?
            .shapes
            .get(index)?
            .picture
            .as_ref()
    }

    /// Whether the colour commands and the resets have a picture to act on
    /// and may be used: no show runs and no composition is in progress.
    pub fn can_set_picture_look(&self) -> bool {
        !self.presenting && !self.is_composing() && !self.picture_shapes().is_empty()
    }

    /// Whether the crop commands, replacing and saving out have their one
    /// picture.
    pub fn can_edit_picture(&self) -> bool {
        !self.presenting && !self.is_composing() && self.crop_target().is_some()
    }

    // --- The crop ---

    /// The crop of the one selected picture: shares cut off the left, top,
    /// right and bottom.
    pub fn picture_crop(&self) -> Option<[f64; 4]> {
        Some(self.picture_at(self.crop_target()?)?.crop)
    }

    /// Whether the one selected picture is cropped.
    pub fn can_reset_crop(&self) -> bool {
        self.can_edit_picture() && self.picture_crop().is_some_and(|c| c != [0.0; 4])
    }

    /// Crop the one selected picture: `crop` (left, top, right, bottom,
    /// shares of the whole picture, brought into range) and the frame that
    /// keeps its pixels where they are. False when nothing changes.
    pub fn set_picture_crop(&mut self, crop: [f64; 4]) -> bool {
        self.commit_preedit();
        if !self.can_edit_picture() {
            return false;
        }
        let Some(index) = self.crop_target() else {
            return false;
        };
        self.edit(None, move |slide, _, _| {
            slide
                .shapes
                .get_mut(index)
                .is_some_and(|shape| set_crop(shape, crop))
        })
    }

    /// Take the crop off the one selected picture (the frame grows back).
    pub fn reset_crop(&mut self) -> bool {
        self.set_picture_crop([0.0; 4])
    }

    /// Crop to the ratio `width : height`: the largest centred part of what
    /// is visible now (as the frame shows it) with that ratio. False for a
    /// ratio that is not a positive number, or when the picture has it.
    pub fn crop_to_ratio(&mut self, width: f64, height: f64) -> bool {
        self.commit_preedit();
        if !self.can_edit_picture() {
            return false;
        }
        let Some(index) = self.crop_target() else {
            return false;
        };
        let Some(shape) = self.presentation.slides[self.current].shapes.get(index) else {
            return false;
        };
        let Some(crop) = shape
            .picture
            .as_ref()
            .and_then(|p| crop_for_ratio(shape.frame, p.crop, width, height))
        else {
            return false;
        };
        self.set_picture_crop(crop)
    }

    /// The crop that makes the picture fill the frame (`fill`) or lie whole
    /// inside it, keeping the frame as it is.
    fn fill_or_fit(&mut self, fill: bool) -> bool {
        self.commit_preedit();
        if !self.can_edit_picture() {
            return false;
        }
        let Some(index) = self.crop_target() else {
            return false;
        };
        let Some((frame, image)) = self.presentation.slides[self.current]
            .shapes
            .get(index)
            .and_then(|s| Some((s.frame, s.picture.as_ref()?.image.clone())))
        else {
            return false;
        };
        let Some(info) = picture_info::read(&image) else {
            return false;
        };
        if frame.width <= 0 || frame.height <= 0 {
            return false;
        }
        let Some(crop) = crop_to_fill_or_fit(
            frame.width as f64 / frame.height as f64,
            f64::from(info.width) / f64::from(info.height),
            fill,
        ) else {
            return false;
        };
        // The frame stays: only the crop changes.
        self.edit(None, move |slide, _, _| {
            let Some(picture) = slide.shapes.get_mut(index).and_then(|s| s.picture.as_mut()) else {
                return false;
            };
            let crop = clamp_crop(crop);
            if picture.crop == crop {
                return false;
            }
            picture.crop = crop;
            true
        })
    }

    /// Crop > Fill: the picture covers the whole frame (the parts that do
    /// not fit are cropped). False for a picture whose size cannot be read
    /// (not a PNG or JPEG), or when it already is so.
    pub fn crop_fill(&mut self) -> bool {
        self.fill_or_fit(true)
    }

    /// Crop > Fit: the whole picture lies inside the frame, with margins
    /// where its ratio differs (negative crops).
    pub fn crop_fit(&mut self) -> bool {
        self.fill_or_fit(false)
    }

    // --- Replacing, resetting, saving out ---

    /// Put the image in `bytes` (PNG or JPEG) in the place of the selected
    /// picture's. The shape stays the same (its id, outline, shadow, link,
    /// turn and animation targets): its frame keeps its width and place
    /// (the top-left corner, or the centre for a turned picture), the
    /// height follows the new picture's ratio, the crop is reset; the
    /// colour adjustments stay. `name` is the file's name; the model has no
    /// alternative text yet, so it is not kept. One step of undo.
    pub fn replace_picture(&mut self, bytes: Arc<[u8]>, _name: &str) -> Result<(), PictureError> {
        self.commit_preedit();
        if !self.can_edit_picture() {
            return Err(PictureError::NotAPicture);
        }
        let Some(index) = self.crop_target() else {
            return Err(PictureError::NotAPicture);
        };
        let info = check_image(&bytes)?;
        let ratio = f64::from(info.height) / f64::from(info.width);
        self.edit(None, move |slide, _, _| {
            let Some(shape) = slide.shapes.get_mut(index) else {
                return false;
            };
            let Some(picture) = shape.picture.as_mut() else {
                return false;
            };
            picture.image = bytes;
            picture.crop = [0.0; 4];
            let height = ((shape.frame.width as f64 * ratio).round() as i64).max(1);
            if shape.rotation != 0.0 {
                shape.frame.y += (shape.frame.height - height) / 2;
            }
            shape.frame.height = height;
            true
        });
        Ok(())
    }

    /// The image of the one selected picture as the file has it, and the
    /// extension a file of it has (for "Save as picture"); any kind, also
    /// those that are not drawn.
    pub fn picture_bytes(&self) -> Option<PictureBytes> {
        let picture = self.picture_at(self.crop_target()?)?;
        Some(PictureBytes {
            bytes: picture.image.clone(),
            extension: extension_of(&picture.image),
        })
    }

    /// Whether any selected picture has a crop or colour adjustments to
    /// take off.
    pub fn can_reset_picture(&self) -> bool {
        self.can_set_picture_look()
            && self.picture_shapes().into_iter().any(|i| {
                self.picture_at(i)
                    .is_some_and(|p| p.crop != [0.0; 4] || !p.look.is_plain())
            })
    }

    /// Reset the selected pictures: no crop (the frame grows back), no
    /// colour adjustments. One step of undo; false when there is nothing to
    /// take off.
    pub fn reset_picture(&mut self) -> bool {
        self.commit_preedit();
        if !self.can_set_picture_look() {
            return false;
        }
        let targets = self.picture_shapes();
        self.edit(None, move |slide, _, _| {
            let mut changed = false;
            for &index in &targets {
                let Some(shape) = slide.shapes.get_mut(index) else {
                    continue;
                };
                changed |= set_crop(shape, [0.0; 4]);
                if let Some(picture) = shape.picture.as_mut()
                    && !picture.look.is_plain()
                {
                    picture.look = PictureLook::default();
                    changed = true;
                }
            }
            changed
        })
    }

    /// Whether the selected pictures can be given their natural size: some
    /// picture has a size the file's header tells (PNG or JPEG).
    pub fn can_reset_picture_size(&self) -> bool {
        self.can_set_picture_look()
            && self.picture_shapes().into_iter().any(|i| {
                self.picture_at(i)
                    .is_some_and(|p| picture_info::read(&p.image).is_some())
            })
    }

    /// Give the selected pictures the size of their pixels: at the
    /// resolution the file says, else 96 to the inch; of the part that is
    /// visible, cut back to the slide; the centre stays. One step of undo;
    /// false when nothing changes (or no picture has a readable header).
    pub fn reset_picture_size(&mut self) -> bool {
        self.commit_preedit();
        if !self.can_set_picture_look() {
            return false;
        }
        let page = self.presentation.size;
        let targets = self.picture_shapes();
        // Sizes first: they need the file's headers only.
        let sizes: Vec<(usize, (i64, i64))> = targets
            .iter()
            .filter_map(|&i| {
                let picture = self.picture_at(i)?;
                let info = picture_info::read(&picture.image)?;
                let (w, h) =
                    natural_frame((info.width, info.height), info.dpi.unwrap_or(96.0), page);
                let [l, t, r, b] = picture.crop;
                Some((
                    i,
                    (
                        ((w as f64 * (1.0 - l - r)).round() as i64).max(1),
                        ((h as f64 * (1.0 - t - b)).round() as i64).max(1),
                    ),
                ))
            })
            .collect();
        if sizes.is_empty() {
            return false;
        }
        self.edit(None, move |slide, _, _| {
            let mut changed = false;
            for (index, (w, h)) in sizes {
                let Some(shape) = slide.shapes.get_mut(index) else {
                    continue;
                };
                let (cx, cy) = (
                    shape.frame.x + shape.frame.width / 2,
                    shape.frame.y + shape.frame.height / 2,
                );
                let frame = Frame::new(cx - w / 2, cy - h / 2, w, h);
                if frame != shape.frame {
                    shape.frame = frame;
                    changed = true;
                }
            }
            changed
        })
    }

    // --- Colours ---

    /// Change the look of every selected picture; `f` returns the new look.
    pub(super) fn edit_looks(&mut self, f: impl Fn(&PictureLook) -> PictureLook + 'static) -> bool {
        self.commit_preedit();
        if !self.can_set_picture_look() {
            return false;
        }
        let targets = self.picture_shapes();
        self.edit(None, move |slide, _, _| {
            let mut changed = false;
            for &index in &targets {
                let Some(picture) = slide.shapes.get_mut(index).and_then(|s| s.picture.as_mut())
                else {
                    continue;
                };
                let look = f(&picture.look).clamped();
                if look != picture.look {
                    picture.look = look;
                    changed = true;
                }
            }
            changed
        })
    }

    /// How much one can see through the selected pictures, in percent (0
    /// to 100), when they all agree.
    pub fn picture_transparency(&self) -> Option<f64> {
        self.shared_look(|l| l.transparency)
            .map(|v| f64::from(v) * 100.0)
    }

    /// Brightness, -100 to 100 percent, when the selected pictures agree.
    pub fn picture_brightness(&self) -> Option<f64> {
        self.shared_look(|l| l.brightness)
            .map(|v| f64::from(v) * 100.0)
    }

    /// Contrast, -100 to 100 percent, when the selected pictures agree.
    pub fn picture_contrast(&self) -> Option<f64> {
        self.shared_look(|l| l.contrast)
            .map(|v| f64::from(v) * 100.0)
    }

    /// How the selected pictures are recoloured, when they all agree.
    pub fn picture_recolour(&self) -> Option<Recolour> {
        self.shared_look(|l| l.recolour)
    }

    fn shared_look<T: PartialEq>(&self, value: impl Fn(&PictureLook) -> T) -> Option<T> {
        shared(
            self.picture_shapes()
                .into_iter()
                .filter_map(|i| Some(value(&self.picture_at(i)?.look))),
        )
    }

    /// Transparency of the selected pictures in percent, 0 to 100 (values
    /// outside are brought in; not a number is refused).
    pub fn set_picture_transparency(&mut self, percent: f64) -> bool {
        if !percent.is_finite() {
            return false;
        }
        let value = (percent.clamp(0.0, 100.0) / 100.0) as f32;
        self.edit_looks(move |look| PictureLook {
            transparency: value,
            ..*look
        })
    }

    /// Brightness in percent, -100 to 100.
    pub fn set_picture_brightness(&mut self, percent: f64) -> bool {
        if !percent.is_finite() {
            return false;
        }
        let value = (percent.clamp(-100.0, 100.0) / 100.0) as f32;
        self.edit_looks(move |look| PictureLook {
            brightness: value,
            ..*look
        })
    }

    /// Contrast in percent, -100 to 100.
    pub fn set_picture_contrast(&mut self, percent: f64) -> bool {
        if !percent.is_finite() {
            return false;
        }
        let value = (percent.clamp(-100.0, 100.0) / 100.0) as f32;
        self.edit_looks(move |look| PictureLook {
            contrast: value,
            ..*look
        })
    }

    /// Recolour the selected pictures: none, grey, black and white (the
    /// threshold from 0 to 1) or two colours.
    pub fn set_picture_recolour(&mut self, recolour: Recolour) -> bool {
        self.edit_looks(move |look| PictureLook { recolour, ..*look })
    }

    // --- Inserting ---

    /// Insert a picture with its middle at the view point `(x, y)` (physical
    /// pixels: where a file was dropped), at its size at 96 pixels an inch,
    /// at most two thirds of the slide, and kept on the slide. `pixels` is
    /// the picture's size. The picture is selected.
    pub fn insert_picture_at(
        &mut self,
        image: Arc<[u8]>,
        pixels: (u32, u32),
        x: f64,
        y: f64,
    ) -> bool {
        self.commit_preedit();
        if self.count() == 0 || self.presenting || !x.is_finite() || !y.is_finite() {
            return false;
        }
        let (page, per) = self.page();
        let centre = ((x - page.x0) / per, (y - page.y0) / per);
        self.edit(None, move |slide, selection, (w, h)| {
            let (width, height) =
                natural_frame(pixels, 96.0, ((w * 2 / 3).max(1), (h * 2 / 3).max(1)));
            let left = (centre.0.round() as i64 - width / 2).clamp(0, (w - width).max(0));
            let top = (centre.1.round() as i64 - height / 2).clamp(0, (h - height).max(0));
            let mut shape = Shape::new(
                Frame::new(left, top, width, height),
                Geometry::Rect,
                Role::Picture,
            );
            shape.picture = Some(Picture::new(image));
            slide.shapes.push(shape);
            *selection = Selection::Shape(slide.shapes.len() - 1);
            true
        })
    }
}

/// A frame resized by an edge handle of a picture with its ratio locked:
/// the other side follows, about the middle of the edge opposite.
pub(super) fn proportional_edge(old: Frame, new: Frame, handle: super::Handle) -> Frame {
    let (fx, fy) = handle.at();
    if old.width <= 0 || old.height <= 0 {
        return new;
    }
    if fy == 0.5 {
        let height =
            ((new.width as f64 * old.height as f64 / old.width as f64).round() as i64).max(1);
        Frame::new(new.x, old.y + (old.height - height) / 2, new.width, height)
    } else if fx == 0.5 {
        let width =
            ((new.height as f64 * old.width as f64 / old.height as f64).round() as i64).max(1);
        Frame::new(old.x + (old.width - width) / 2, new.y, width, new.height)
    } else {
        new
    }
}

/// The file's header looked at: a PNG or JPEG of a size a picture may have.
fn check_image(bytes: &[u8]) -> Result<picture_info::PictureInfo, PictureError> {
    match aster_image::sniff(bytes) {
        aster_image::Kind::Png | aster_image::Kind::Jpeg => {}
        _ => return Err(PictureError::Unsupported),
    }
    let info = picture_info::read(bytes).ok_or(PictureError::Broken)?;
    if u64::from(info.width) * u64::from(info.height) > MAX_PIXELS {
        return Err(PictureError::TooLarge);
    }
    // Decoded as far as one can tell it is whole (a small copy is enough).
    match aster_image::decode(bytes, 64) {
        Ok(_) => Ok(info),
        Err(aster_image::Error::TooLarge { .. }) => Err(PictureError::TooLarge),
        Err(aster_image::Error::Unsupported(_)) => Err(PictureError::Unsupported),
        Err(aster_image::Error::Broken(_)) => Err(PictureError::Broken),
    }
}

/// The extension of a file that holds these bytes.
fn extension_of(bytes: &[u8]) -> &'static str {
    use aster_image::Kind;
    match aster_image::sniff(bytes) {
        Kind::Png => "png",
        Kind::Jpeg => "jpg",
        Kind::Gif => "gif",
        Kind::Bmp => "bmp",
        Kind::Tiff => "tif",
        Kind::Emf => "emf",
        Kind::Wmf => "wmf",
        Kind::Svg => "svg",
        Kind::Unknown => "bin",
    }
}
