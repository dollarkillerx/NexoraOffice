//! Reading the drawing guides of a presentation (see
//! [`aster_slides::guides`]): `p15:sldGuideLst` in `presentation.xml` (the
//! newer place) and `p:guideLst` in `viewProps.xml` (the older one).
//!
//! PowerPoint 2013 and later write both and read the newer, so that is what
//! counts when the file has that list (even an empty one); the older list is
//! read only from a file that has no newer one (PowerPoint 2010 and before,
//! or a program that does not know the extension).
//!
//! Neither can fail a file: a list that does not parse reads as the guides
//! up to the damage, and a list that is far too long is cut at
//! [`MAX_GUIDES`].

use aster_slides::guides::{LEGACY_ID_BASE, units_to_emu};
use aster_slides::{Guide, GuideOrientation, GuideOrigin};

use crate::xml::{Ev, XmlReader};

/// More guides than this are not read: PowerPoint itself stops far below.
pub(crate) const MAX_GUIDES: usize = 1_000;

/// The guides of `presentation.xml`: those of the first `sldGuideLst`
/// anywhere in it, or `None` when it has no such element.
pub(crate) fn read_presentation(bytes: &[u8]) -> Option<Vec<Guide>> {
    read(bytes, "sldGuideLst", GuideOrigin::Presentation)
}

/// The guides of `viewProps.xml`: those of its first `guideLst`.
pub(crate) fn read_view_props(bytes: &[u8]) -> Vec<Guide> {
    read(bytes, "guideLst", GuideOrigin::ViewProps).unwrap_or_default()
}

fn read(bytes: &[u8], list: &str, origin: GuideOrigin) -> Option<Vec<Guide>> {
    let mut guides = Vec::new();
    let mut reader = XmlReader::new(bytes, "guides");
    // Walk to the list; stop at the first one.
    loop {
        match reader.next() {
            Ok(Ev::Open(tag)) if tag.is(list) => break,
            Ok(Ev::Eof) | Err(_) => return None,
            _ => {}
        }
    }
    let mut depth = 1usize;
    // The guide a colour belongs to, and how deep that guide is.
    let mut open_guide: Option<usize> = None;
    let mut guide_depth = 0usize;
    loop {
        let Ok(event) = reader.next() else {
            break;
        };
        match event {
            Ev::Open(tag) => {
                depth += 1;
                if tag.is("guide") && depth == 2 && guides.len() < MAX_GUIDES {
                    let orientation = match tag.attr("orient").as_deref() {
                        Some("horz") => GuideOrientation::Horizontal,
                        _ => GuideOrientation::Vertical,
                    };
                    guides.push(Guide {
                        id: tag
                            .attr_i64("id")
                            .and_then(|id| u32::try_from(id).ok())
                            .unwrap_or(0),
                        orientation,
                        position: units_to_emu(tag.attr_i64("pos").unwrap_or(0)),
                        color: None,
                        origin,
                    });
                    open_guide = Some(guides.len() - 1);
                    guide_depth = depth;
                } else if tag.is("srgbClr")
                    && let Some(at) = open_guide.filter(|_| depth > guide_depth)
                    && guides[at].color.is_none()
                {
                    guides[at].color = tag.attr("val").and_then(|v| rgb(&v));
                }
            }
            Ev::Close => {
                if depth <= guide_depth {
                    open_guide = None;
                }
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            Ev::Text(_) => {}
            Ev::Eof => break,
        }
    }
    match origin {
        GuideOrigin::Presentation => unique_ids(&mut guides),
        GuideOrigin::ViewProps => {
            for (at, guide) in guides.iter_mut().enumerate() {
                guide.id = LEGACY_ID_BASE + at as u32;
            }
        }
    }
    Some(guides)
}

/// A colour written as six hexadecimal digits.
fn rgb(text: &str) -> Option<[u8; 3]> {
    let text = text.trim();
    if text.len() != 6 || !text.is_ascii() {
        return None;
    }
    let part = |i: usize| u8::from_str_radix(&text[i..i + 2], 16).ok();
    Some([part(0)?, part(2)?, part(4)?])
}

/// Every guide of the newer list gets an id of its own: a missing, zero,
/// repeated or too large one is replaced by a free number.
fn unique_ids(guides: &mut [Guide]) {
    let mut taken = std::collections::HashSet::new();
    let mut again = Vec::new();
    for (at, guide) in guides.iter().enumerate() {
        if guide.id == 0 || guide.id >= LEGACY_ID_BASE || !taken.insert(guide.id) {
            again.push(at);
        }
    }
    let mut next = guides
        .iter()
        .map(|g| g.id)
        .filter(|id| *id < LEGACY_ID_BASE)
        .max()
        .unwrap_or(0);
    for at in again {
        next += 1;
        guides[at].id = next;
    }
}

/// The guides a presentation shows: the newer list when the file has one,
/// else the older.
pub(crate) fn shown(presentation: &[u8], view_props: Option<&[u8]>) -> Vec<Guide> {
    match read_presentation(presentation) {
        Some(guides) => guides,
        None => view_props.map(read_view_props).unwrap_or_default(),
    }
}
