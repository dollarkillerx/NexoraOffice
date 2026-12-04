//! What the header of a PNG or JPEG file says about its picture, without
//! decoding it: the size in pixels and the resolution, when the file gives
//! one (PNG `pHYs`, JPEG JFIF density).

/// The size and resolution of a picture file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PictureInfo {
    pub width: u32,
    pub height: u32,
    /// Dots to the inch, when the file says (and it is a sensible number).
    pub dpi: Option<f64>,
}

/// The header of a PNG or JPEG; `None` for another kind or a header that
/// is cut short.
pub(crate) fn read(bytes: &[u8]) -> Option<PictureInfo> {
    match aster_image::sniff(bytes) {
        aster_image::Kind::Png => png(bytes),
        aster_image::Kind::Jpeg => jpeg(bytes),
        _ => None,
    }
}

/// A resolution as the file gives it, or `None` when it is not a number a
/// picture could have (zero, absurdly large or small).
fn sane(dpi: f64) -> Option<f64> {
    (dpi.is_finite() && (1.0..=10_000.0).contains(&dpi)).then_some(dpi)
}

fn be32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn be16(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from(u16::from_be_bytes(
        bytes.get(at..at + 2)?.try_into().ok()?,
    )))
}

fn png(bytes: &[u8]) -> Option<PictureInfo> {
    // Signature, then chunks: length, type, data, checksum.
    let (width, height) = (be32(bytes, 16)?, be32(bytes, 20)?);
    if bytes.get(12..16)? != b"IHDR" || width == 0 || height == 0 {
        return None;
    }
    let mut dpi = None;
    let mut at = 8;
    // The resolution comes before the pixels; a handful of chunks at most.
    for _ in 0..64 {
        let length = be32(bytes, at)? as usize;
        let kind = bytes.get(at + 4..at + 8)?;
        if kind == b"IDAT" || kind == b"IEND" {
            break;
        }
        if kind == b"pHYs" && length >= 9 && bytes.get(at + 16) == Some(&1) {
            // Pixels to the metre across.
            let per_metre = f64::from(be32(bytes, at + 8)?);
            dpi = sane(per_metre * 0.0254);
        }
        at = at.checked_add(length)?.checked_add(12)?;
    }
    Some(PictureInfo { width, height, dpi })
}

fn jpeg(bytes: &[u8]) -> Option<PictureInfo> {
    let mut at = 2;
    let mut dpi = None;
    for _ in 0..256 {
        // Markers start with 0xFF, perhaps after filler bytes.
        while bytes.get(at)? != &0xFF {
            at += 1;
        }
        while bytes.get(at)? == &0xFF {
            at += 1;
        }
        let marker = *bytes.get(at)?;
        at += 1;
        if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            continue;
        }
        let length = be16(bytes, at)? as usize;
        if length < 2 {
            return None;
        }
        let data = at + 2;
        if marker == 0xE0 && bytes.get(data..data + 5) == Some(b"JFIF\0") {
            let units = *bytes.get(data + 7)?;
            let across = f64::from(be16(bytes, data + 8)?);
            dpi = match units {
                1 => sane(across),
                2 => sane(across * 2.54),
                _ => None,
            };
        }
        let is_frame = (0xC0..=0xCF).contains(&marker) && ![0xC4, 0xC8, 0xCC].contains(&marker);
        if is_frame {
            let (height, width) = (be16(bytes, data + 1)?, be16(bytes, data + 3)?);
            if width == 0 || height == 0 {
                return None;
            }
            return Some(PictureInfo { width, height, dpi });
        }
        if marker == 0xDA {
            return None;
        }
        at = at.checked_add(length)?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_header(width: u32, height: u32, per_metre: Option<u32>) -> Vec<u8> {
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        out.extend(13u32.to_be_bytes());
        out.extend(b"IHDR");
        out.extend(width.to_be_bytes());
        out.extend(height.to_be_bytes());
        out.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
        if let Some(n) = per_metre {
            out.extend(9u32.to_be_bytes());
            out.extend(b"pHYs");
            out.extend(n.to_be_bytes());
            out.extend(n.to_be_bytes());
            out.push(1);
            out.extend([0, 0, 0, 0]);
        }
        out.extend(0u32.to_be_bytes());
        out.extend(b"IDAT");
        out
    }

    #[test]
    fn a_png_header_gives_the_size_and_the_resolution() {
        let info = read(&png_header(300, 200, Some(11_811))).unwrap();
        assert_eq!((info.width, info.height), (300, 200));
        assert!((info.dpi.unwrap() - 300.0).abs() < 0.1);
        assert_eq!(read(&png_header(30, 20, None)).unwrap().dpi, None);
        // Nonsense resolutions are not given.
        assert_eq!(read(&png_header(30, 20, Some(0))).unwrap().dpi, None);
        assert_eq!(read(&png_header(30, 20, Some(u32::MAX))).unwrap().dpi, None);
        assert!(read(&png_header(0, 20, None)).is_none());
    }

    #[test]
    fn a_jpeg_header_gives_the_size_and_the_density() {
        let mut jpeg = vec![0xFF, 0xD8];
        // JFIF, 150 dots to the inch.
        jpeg.extend([0xFF, 0xE0, 0, 16]);
        jpeg.extend(b"JFIF\0");
        jpeg.extend([1, 1, 1, 0, 150, 0, 150, 0, 0]);
        // A frame: 8 bits, 40 high, 60 wide.
        jpeg.extend([0xFF, 0xC0, 0, 11, 8, 0, 40, 0, 60, 1, 1, 0x11, 0]);
        let info = read(&jpeg).unwrap();
        assert_eq!((info.width, info.height), (60, 40));
        assert_eq!(info.dpi, Some(150.0));
    }

    #[test]
    fn other_and_damaged_files_give_nothing() {
        assert!(read(b"not a picture").is_none());
        assert!(read(&b"\x89PNG\r\n\x1a\n"[..]).is_none());
        assert!(read(&[0xFF, 0xD8, 0xFF]).is_none());
        let mut loop_forever = vec![0xFF, 0xD8];
        for _ in 0..1000 {
            loop_forever.extend([0xFF, 0xE1, 0, 2]);
        }
        assert!(read(&loop_forever).is_none());
    }
}
