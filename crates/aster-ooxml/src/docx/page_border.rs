//! The borders around a section's pages (`w:pgBorders`): read into
//! [`PageBorders`], never written (the element stays in the file's bytes).
//!
//! Only borders that are lines are kept: the line styles of a paragraph
//! border. A side whose style is an art border (a pattern of pictures such
//! as an apple or a star) or is none is left out, so the layout draws what
//! it can and nothing for the rest.

use aster_writer::{PageBorderShow, PageBorders};

use super::dom::Node;
use super::props::{Env, parse_border};

/// The values of `w:val` that are lines; everything else on a page border
/// is an art border.
const LINE_STYLES: &[&str] = &[
    "single",
    "thick",
    "double",
    "dotted",
    "dashed",
    "dotDash",
    "dotDotDash",
    "triple",
    "thinThickSmallGap",
    "thickThinSmallGap",
    "thinThickThinSmallGap",
    "thinThickMediumGap",
    "thickThinMediumGap",
    "thinThickThinMediumGap",
    "thinThickLargeGap",
    "thickThinLargeGap",
    "thinThickThinLargeGap",
    "wave",
    "doubleWave",
    "dashSmallGap",
    "dashDotStroked",
    "threeDEmboss",
    "threeDEngrave",
    "outset",
    "inset",
];

/// The page borders of a `w:sectPr`, `None` when it has none that can be
/// drawn.
pub(super) fn page_borders(sect: &Node<'_>, env: &Env) -> Option<PageBorders> {
    let node = sect.child("pgBorders")?;
    let mut sides = [None; 4];
    for child in &node.children {
        let at = match child.local() {
            b"left" => 0,
            b"top" => 1,
            b"right" => 2,
            b"bottom" => 3,
            _ => continue,
        };
        let line = child
            .attr("val")
            .is_some_and(|v| LINE_STYLES.contains(&v.as_str()));
        if line {
            sides[at] = parse_border(child, env).flatten();
        }
    }
    if sides.iter().all(Option::is_none) {
        return None;
    }
    let show = match node.attr("display").as_deref() {
        Some("firstPage") => PageBorderShow::FirstPage,
        Some("notFirstPage") => PageBorderShow::NotFirstPage,
        _ => PageBorderShow::AllPages,
    };
    Some(PageBorders {
        sides,
        from_text: node.attr("offsetFrom").as_deref() == Some("text"),
        show,
    })
}
