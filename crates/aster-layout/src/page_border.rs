//! The borders around a page (`w:pgBorders` of the section): four lines,
//! measured from the page's edge or from the text area, in the section's
//! line styles. Art borders are not read (see the reader), so there are only
//! lines to draw. The page's text and header are not moved by them.

use aster_writer::{PageBorderShow, PageBorders};

use crate::cx::{border_color, rule_style};
use crate::display::{Item, Rect};

/// Where a side is, when the file names no border for the neighbour that
/// decides how far the lines reach: 24 points, Word's usual distance.
const DEFAULT_SPACE: f32 = 24.0;

/// Push the lines of `borders` for a page `width` by `height` whose text
/// area is `text`. `first` is whether it is the first page of its section.
pub(crate) fn emit(
    borders: &PageBorders,
    width: f32,
    height: f32,
    text: Rect,
    first: bool,
    rules: &mut Vec<Item>,
) {
    let shown = match borders.show {
        PageBorderShow::AllPages => true,
        PageBorderShow::FirstPage => first,
        PageBorderShow::NotFirstPage => !first,
    };
    if !shown || !(width > 1.0 && height > 1.0) {
        return;
    }
    let space = |at: usize| borders.sides[at].map_or(DEFAULT_SPACE, |b| b.space.clamp(0.0, 31.0));
    let thick = |at: usize| borders.sides[at].map_or(0.0, |b| b.width);
    // The centre line of each side.
    let (left, top, right, bottom) = if borders.from_text {
        (
            text.x0 - space(0) - thick(0) / 2.0,
            text.y0 - space(1) - thick(1) / 2.0,
            text.x1 + space(2) + thick(2) / 2.0,
            text.y1 + space(3) + thick(3) / 2.0,
        )
    } else {
        (
            space(0) + thick(0) / 2.0,
            space(1) + thick(1) / 2.0,
            width - space(2) - thick(2) / 2.0,
            height - space(3) - thick(3) / 2.0,
        )
    };
    // Whatever the offsets, nothing is drawn outside the page.
    let left = left.clamp(0.0, width);
    let right = right.clamp(0.0, width);
    let top = top.clamp(0.0, height);
    let bottom = bottom.clamp(0.0, height);
    if right <= left || bottom <= top {
        return;
    }
    for (at, from, to) in [
        (0, (left, top), (left, bottom)),
        (1, (left, top), (right, top)),
        (2, (right, top), (right, bottom)),
        (3, (left, bottom), (right, bottom)),
    ] {
        if let Some(b) = &borders.sides[at] {
            rules.push(Item::Rule {
                from,
                to,
                width: b.width.max(0.25),
                color: border_color(b),
                style: rule_style(b.style),
            });
        }
    }
}
