//! Reading what a picture's `a:blip` says about its colours.
//!
//! Read: `a:alphaModFix` (transparency), `a:lum` (brightness and contrast),
//! `a:grayscl`, `a:biLevel`, `a:duotone` (two colours) and `a:clrChange` (the
//! colour that becomes transparent). The newer image effects PowerPoint
//! writes in `a:extLst` (`a14:imgProps`) are not read: the file's picture
//! already has them worked in, and their bytes stay as they are. Colours
//! are resolved against the theme after the slide is read ([`resolve`]).

use aster_slides::{PictureLook, Recolour};

use super::Colors;
use crate::drawingml::{ColorSpec, is_color, read_color};
use crate::error::Result;
use crate::xml::{Tag, XmlReader, each_child};

/// The colour adjustments of a blip as written.
#[derive(Clone, Debug, Default)]
pub(super) struct RawLook {
    /// `alphaModFix amt`, 0 to 1 (1 opaque).
    alpha: Option<f64>,
    bright: f64,
    contrast: f64,
    gray: bool,
    /// `biLevel thresh`, 0 to 1.
    bilevel: Option<f64>,
    duotone: Option<(ColorSpec, ColorSpec)>,
    clear: Option<ColorSpec>,
}

fn share(tag: &Tag<'_>, name: &str, default: f64) -> f64 {
    let value = tag.attr_f64(name).unwrap_or(default) / 100_000.0;
    if value.is_finite() {
        value
    } else {
        default / 100_000.0
    }
}

/// After the open of `a:blip`.
pub(super) fn read_look(reader: &mut XmlReader<'_>) -> Result<RawLook> {
    let mut look = RawLook::default();
    each_child(reader, |reader, child| match child.local() {
        b"alphaModFix" => {
            look.alpha = Some(share(&child, "amt", 100_000.0).clamp(0.0, 1.0));
            reader.skip()
        }
        b"lum" => {
            look.bright = share(&child, "bright", 0.0).clamp(-1.0, 1.0);
            look.contrast = share(&child, "contrast", 0.0).clamp(-1.0, 1.0);
            reader.skip()
        }
        b"grayscl" => {
            look.gray = true;
            reader.skip()
        }
        b"biLevel" => {
            look.bilevel = Some(share(&child, "thresh", 50_000.0).clamp(0.0, 1.0));
            reader.skip()
        }
        b"duotone" => {
            let mut colours: Vec<ColorSpec> = Vec::new();
            each_child(reader, |reader, c| {
                if is_color(&c) {
                    colours.extend(read_color(reader, &c)?);
                    Ok(())
                } else {
                    reader.skip()
                }
            })?;
            if let [dark, light, ..] = colours.as_slice() {
                look.duotone = Some((dark.clone(), light.clone()));
            }
            Ok(())
        }
        b"clrChange" => each_child(reader, |reader, c| {
            if c.is("clrFrom") {
                each_child(reader, |reader, colour| {
                    if is_color(&colour) && look.clear.is_none() {
                        look.clear = read_color(reader, &colour)?;
                        Ok(())
                    } else {
                        reader.skip()
                    }
                })
            } else {
                reader.skip()
            }
        }),
        _ => reader.skip(),
    })?;
    Ok(look)
}

/// The look with its colours resolved. A picture with a recolouring of two
/// kinds takes the first the file lists in the order duotone, black and
/// white, grey.
pub(super) fn resolve(raw: &RawLook, colors: &Colors<'_>) -> PictureLook {
    let recolour = if let Some((dark, light)) = &raw.duotone {
        Recolour::Duotone(colors.color(dark), colors.color(light))
    } else if let Some(threshold) = raw.bilevel {
        Recolour::BlackAndWhite(threshold as f32)
    } else if raw.gray {
        Recolour::Grayscale
    } else {
        Recolour::None
    };
    PictureLook {
        transparency: raw.alpha.map_or(0.0, |a| (1.0 - a) as f32),
        brightness: raw.bright as f32,
        contrast: raw.contrast as f32,
        recolour,
        clear: raw.clear.as_ref().map(|c| colors.color(c)),
    }
    .clamped()
}
