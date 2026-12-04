//! The colour adjustments of a picture ([`aster_slides::PictureLook`]) worked
//! into its pixels: a colour made transparent, recolouring (grey, black and
//! white, two colours), brightness and contrast, and transparency, in this
//! order. The slide view draws the adjusted picture like a plain one, from
//! a cache that is keyed by the picture and the look (see
//! `picture::ImageCache::get_adjusted`); the PDF export embeds it as an
//! image of its own.

use aster_slides::{PictureLook, Recolour};

/// What identifies a look in a cache.
pub(crate) type LookKey = [u32; 12];

/// The look as numbers, to be compared and hashed.
pub(crate) fn key(look: &PictureLook) -> LookKey {
    let mut out = [0u32; 12];
    out[0] = look.transparency.to_bits();
    out[1] = look.brightness.to_bits();
    out[2] = look.contrast.to_bits();
    match look.recolour {
        Recolour::None => {}
        Recolour::Grayscale => out[3] = 1,
        Recolour::BlackAndWhite(threshold) => {
            out[3] = 2;
            out[4] = threshold.to_bits();
        }
        Recolour::Duotone(dark, light) => {
            out[3] = 3;
            out[4] = u32::from_be_bytes(dark);
            out[5] = u32::from_be_bytes(light);
        }
    }
    if let Some(clear) = look.clear {
        out[6] = 1;
        out[7] = u32::from_be_bytes(clear);
    }
    out
}

/// How far a pixel's channel may be from the colour that is made
/// transparent and still count as it (the picture may have been through a
/// lossy format).
const CLEAR_TOLERANCE: i16 = 4;

/// The brightness and contrast as a map of a channel (0 to 1).
fn tone(value: f32, brightness: f32, contrast: f32) -> f32 {
    let slope = if contrast >= 0.0 {
        1.0 / (1.0 - contrast.min(0.99))
    } else {
        1.0 + contrast
    };
    ((value - 0.5) * slope + 0.5 + brightness).clamp(0.0, 1.0)
}

fn luminance(r: f32, g: f32, b: f32) -> f32 {
    0.299 * r + 0.587 * g + 0.114 * b
}

/// Work `look` into straight RGBA pixels.
pub(crate) fn apply(pixels: &mut [u8], look: &PictureLook) {
    let look = look.clamped();
    if look.is_plain() {
        return;
    }
    // Brightness and contrast as a table.
    let table: Option<Vec<u8>> = (look.brightness != 0.0 || look.contrast != 0.0).then(|| {
        (0..=255u16)
            .map(|v| {
                (tone(f32::from(v) / 255.0, look.brightness, look.contrast) * 255.0).round() as u8
            })
            .collect()
    });
    let keep = 1.0 - look.transparency;
    for px in pixels.as_chunks_mut::<4>().0 {
        if px[3] == 0 {
            continue;
        }
        if let Some(clear) = look.clear
            && (0..3).all(|i| (i16::from(px[i]) - i16::from(clear[i])).abs() <= CLEAR_TOLERANCE)
        {
            px[3] = 0;
            continue;
        }
        let (r, g, b) = (
            f32::from(px[0]) / 255.0,
            f32::from(px[1]) / 255.0,
            f32::from(px[2]) / 255.0,
        );
        let rgb = match look.recolour {
            Recolour::None => None,
            Recolour::Grayscale => {
                let l = (luminance(r, g, b) * 255.0).round() as u8;
                Some([l, l, l])
            }
            Recolour::BlackAndWhite(threshold) => {
                let v = if luminance(r, g, b) >= threshold {
                    255
                } else {
                    0
                };
                Some([v, v, v])
            }
            Recolour::Duotone(dark, light) => {
                let l = luminance(r, g, b);
                let mix = |i: usize| {
                    (f32::from(dark[i]) + (f32::from(light[i]) - f32::from(dark[i])) * l).round()
                        as u8
                };
                Some([mix(0), mix(1), mix(2)])
            }
        };
        if let Some(rgb) = rgb {
            px[..3].copy_from_slice(&rgb);
        }
        if let Some(table) = &table {
            for channel in &mut px[..3] {
                *channel = table[usize::from(*channel)];
            }
        }
        if keep < 1.0 {
            px[3] = (f32::from(px[3]) * keep).round() as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(pixel: [u8; 4], look: PictureLook) -> [u8; 4] {
        let mut data = pixel;
        apply(&mut data, &look);
        data
    }

    #[test]
    fn a_plain_look_changes_nothing() {
        assert_eq!(
            run([10, 20, 30, 40], PictureLook::default()),
            [10, 20, 30, 40]
        );
    }

    #[test]
    fn transparency_scales_the_alpha() {
        let look = PictureLook {
            transparency: 0.5,
            ..PictureLook::default()
        };
        assert_eq!(run([10, 20, 30, 200], look), [10, 20, 30, 100]);
        let all = PictureLook {
            transparency: 1.0,
            ..PictureLook::default()
        };
        assert_eq!(run([10, 20, 30, 200], all)[3], 0);
    }

    #[test]
    fn brightness_and_contrast_move_the_channels() {
        let bright = PictureLook {
            brightness: 0.2,
            ..PictureLook::default()
        };
        assert_eq!(run([100, 100, 100, 255], bright), [151, 151, 151, 255]);
        assert_eq!(run([250, 0, 128, 255], bright)[0], 255);
        let flat = PictureLook {
            contrast: -1.0,
            ..PictureLook::default()
        };
        // No contrast: everything is middle grey.
        assert_eq!(run([0, 255, 10, 255], flat)[..3], [128, 128, 128]);
        let hard = PictureLook {
            contrast: 0.5,
            ..PictureLook::default()
        };
        let out = run([192, 64, 128, 255], hard);
        // Twice as far from the middle.
        assert!(out[0] > 192 && out[1] < 64);
        assert!((i16::from(out[2]) - 128).abs() <= 1);
    }

    #[test]
    fn recolouring_works_on_the_luminance() {
        let grey = PictureLook {
            recolour: Recolour::Grayscale,
            ..PictureLook::default()
        };
        let out = run([255, 0, 0, 255], grey);
        assert_eq!(out[0], out[1]);
        assert_eq!(out[1], out[2]);
        assert_eq!(out[0], 76);
        let bw = PictureLook {
            recolour: Recolour::BlackAndWhite(0.5),
            ..PictureLook::default()
        };
        assert_eq!(run([255, 255, 255, 255], bw), [255, 255, 255, 255]);
        assert_eq!(run([255, 0, 0, 255], bw), [0, 0, 0, 255]);
        assert_eq!(run([0, 255, 0, 255], bw), [255, 255, 255, 255]);
        let duo = PictureLook {
            recolour: Recolour::Duotone([0, 0, 100, 255], [200, 100, 0, 255]),
            ..PictureLook::default()
        };
        assert_eq!(run([0, 0, 0, 255], duo), [0, 0, 100, 255]);
        assert_eq!(run([255, 255, 255, 255], duo), [200, 100, 0, 255]);
    }

    #[test]
    fn the_cleared_colour_becomes_transparent_with_a_little_room() {
        let look = PictureLook {
            clear: Some([0, 255, 0, 255]),
            ..PictureLook::default()
        };
        assert_eq!(run([0, 255, 0, 255], look)[3], 0);
        assert_eq!(run([2, 253, 3, 255], look)[3], 0);
        assert_eq!(run([0, 200, 0, 255], look)[3], 255);
    }

    #[test]
    fn the_key_tells_looks_apart() {
        let a = PictureLook::default();
        let b = PictureLook {
            brightness: 0.1,
            ..a
        };
        let c = PictureLook {
            recolour: Recolour::BlackAndWhite(0.4),
            ..a
        };
        let d = PictureLook {
            recolour: Recolour::BlackAndWhite(0.5),
            ..a
        };
        assert_eq!(key(&a), key(&PictureLook::default()));
        assert_ne!(key(&a), key(&b));
        assert_ne!(key(&c), key(&d));
    }
}
