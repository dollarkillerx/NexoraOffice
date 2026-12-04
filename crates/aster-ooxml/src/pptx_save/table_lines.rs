//! The lines, margins and text direction of a table cell in the saver.
//!
//! These live in the cell's `a:tcPr`: the attributes `marL`, `marR`, `marT`
//! and `marB` (margins), `vert` (text direction) and `anchor`, and the child
//! elements `a:lnL`, `a:lnR`, `a:lnT`, `a:lnB` (the sides), `a:lnTlToBr` and
//! `a:lnBlToTr` (the diagonals), in that order, before the fill.
//!
//! A cell read from the file keeps its `a:tcPr`; only what differs from how
//! the cell was read is written:
//!
//! - a margin that changed sets its attribute;
//! - the direction sets or removes `vert` (a direction the model does not
//!   know, kept as read, is left alone);
//! - a side whose line changed is written in its element: the width, the
//!   colour, the dash and nothing else of an element that was there (its
//!   cap, compound type, joins, extensions stay); a side that gained a line
//!   gets a whole element, and a side "with no line" a `noFill` one, which
//!   hides the table style's line; sides that did not change keep their
//!   bytes;
//! - a diagonal is written the same way and taken out when it has no line.
//!
//! A cell written new gets all of these it has.

use aster_slides::{Dash, Outline, TableCell, TextBody};

use super::look::dash_name;
use crate::xml_edit::{children, edit_children, remove_attribute, set_attribute};

/// The sides in the schema's order with the model's index (left, top, right,
/// bottom) of each, then the diagonals.
const SIDES: [(&str, usize); 4] = [("lnL", 0), ("lnR", 2), ("lnT", 1), ("lnB", 3)];
const DIAGONALS: [&str; 2] = ["lnTlToBr", "lnBlToTr"];

/// What follows the lines in `a:tcPr`.
const AFTER_LINES: [&str; 9] = [
    "cell3D",
    "noFill",
    "solidFill",
    "gradFill",
    "blipFill",
    "pattFill",
    "grpFill",
    "headers",
    "extLst",
];
const IN_LINE_AFTER_FILL: [&str; 8] = [
    "prstDash", "custDash", "round", "bevel", "miter", "headEnd", "tailEnd", "extLst",
];
const FILLS: [&str; 5] = ["noFill", "solidFill", "gradFill", "pattFill", "blipFill"];

fn same_side(now: &TableCell, was: &TableCell, side: usize) -> bool {
    now.own_borders[side] == was.own_borders[side]
        && (!now.own_borders[side] || now.borders[side] == was.borders[side])
}

/// Whether the cell's margins, direction, lines or diagonals differ from
/// how it was read.
pub(super) fn props_changed(now: &TableCell, was: &TableCell) -> bool {
    insets(now) != insets(was)
        || now.direction != was.direction
        || now.diagonals != was.diagonals
        || (0..4).any(|side| !same_side(now, was, side))
}

fn insets(cell: &TableCell) -> [i64; 4] {
    cell.text
        .as_ref()
        .map_or(TextBody::default().insets, |body| body.insets)
}

/// The margin attributes and `vert` of a new cell's `a:tcPr`.
pub(super) fn new_attributes(cell: &TableCell) -> String {
    let mut out = String::new();
    let defaults = TextBody::default().insets;
    for (name, (value, default)) in ["marL", "marT", "marR", "marB"]
        .iter()
        .zip(insets(cell).into_iter().zip(defaults))
    {
        if value != default {
            out.push_str(&format!(" {name}=\"{value}\""));
        }
    }
    if let Some(value) = cell.direction.attribute()
        && value != "horz"
    {
        out.push_str(&format!(" vert=\"{value}\""));
    }
    out
}

fn color_xml(color: [u8; 4], a: &str) -> String {
    format!(
        "<{a}solidFill><{a}srgbClr val=\"{:02X}{:02X}{:02X}\"/></{a}solidFill>",
        color[0], color[1], color[2]
    )
}

/// A whole line element for `name`; `None` is a line with no fill.
fn element_xml(name: &str, line: Option<&Outline>, a: &str) -> String {
    match line {
        Some(line) => format!(
            "<{a}{name} w=\"{}\" cap=\"flat\" cmpd=\"sng\" algn=\"ctr\">{}<{a}prstDash val=\"{}\"/><{a}round/><{a}headEnd type=\"none\" w=\"med\" len=\"med\"/><{a}tailEnd type=\"none\" w=\"med\" len=\"med\"/></{a}{name}>",
            line.width.max(0),
            color_xml(line.color, a),
            dash_name(line.dash)
        ),
        None => format!("<{a}{name} w=\"12700\" cmpd=\"sng\"><{a}noFill/></{a}{name}>"),
    }
}

/// The line elements of a new cell's `a:tcPr`, in the schema's order: the
/// sides it sets itself, and its diagonals.
pub(super) fn new_lines(cell: &TableCell, a: &str) -> String {
    let mut out = String::new();
    for (name, side) in SIDES {
        if cell.own_borders[side] {
            out.push_str(&element_xml(name, cell.borders[side].as_ref(), a));
        }
    }
    for (name, line) in DIAGONALS.iter().zip(&cell.diagonals) {
        if let Some(line) = line {
            out.push_str(&element_xml(name, Some(line), a));
        }
    }
    out
}

/// An existing line element with the line the model has now, where it
/// differs from what was read (`then`).
fn patch_element(element: &str, then: Option<&Outline>, now: Option<&Outline>, a: &str) -> String {
    let Some(now) = now else {
        return edit_children(
            element,
            &FILLS,
            &format!("<{a}noFill/>"),
            &IN_LINE_AFTER_FILL,
        );
    };
    let mut out = element.to_owned();
    if then.is_none_or(|t| t.width != now.width) {
        out = set_attribute(&out, "w", &now.width.max(0).to_string());
    }
    // What the element says is not known when it had no line before.
    if then.is_none_or(|t| t.color != now.color) {
        out = edit_children(&out, &FILLS, &color_xml(now.color, a), &IN_LINE_AFTER_FILL);
    }
    let has_dash = children(&out)
        .iter()
        .any(|c| c.name == "prstDash" || c.name == "custDash");
    if then.is_none_or(|t| t.dash != now.dash) && (now.dash != Dash::Solid || has_dash) {
        out = edit_children(
            &out,
            &["prstDash", "custDash"],
            &format!("<{a}prstDash val=\"{}\"/>", dash_name(now.dash)),
            &IN_LINE_AFTER_FILL[2..],
        );
    }
    out
}

/// `props` (a cell's `a:tcPr`) with what differs from `was` written for
/// `now`.
pub(super) fn patch_props(props: &str, now: &TableCell, was: &TableCell, a: &str) -> String {
    let mut props = props.to_owned();
    let (insets_now, insets_was) = (insets(now), insets(was));
    for (name, side) in [("marL", 0), ("marT", 1), ("marR", 2), ("marB", 3)] {
        if insets_now[side] != insets_was[side] {
            props = set_attribute(&props, name, &insets_now[side].to_string());
        }
    }
    if now.direction != was.direction {
        match now.direction.attribute() {
            Some("horz") => props = remove_attribute(&props, "vert"),
            Some(value) => props = set_attribute(&props, "vert", value),
            None => {}
        }
    }
    // The elements in the schema's order, each with those after it.
    let order: Vec<&str> = SIDES
        .iter()
        .map(|(name, _)| *name)
        .chain(DIAGONALS)
        .collect();
    for (i, name) in order.iter().enumerate() {
        let before: Vec<&str> = order[i + 1..].iter().copied().chain(AFTER_LINES).collect();
        let existing = children(&props)
            .into_iter()
            .find(|c| c.name == *name)
            .map(|c| (c.start, c.end));
        let new = if let Some(&(_, side)) = SIDES.iter().find(|s| s.0 == *name) {
            // A side that is not its own any more has no element to write.
            if same_side(now, was, side) || !now.own_borders[side] {
                continue;
            }
            let line = now.borders[side];
            let then = was.own_borders[side].then_some(was.borders[side]).flatten();
            match existing {
                Some((start, end)) => {
                    patch_element(&props[start..end], then.as_ref(), line.as_ref(), a)
                }
                None => element_xml(name, line.as_ref(), a),
            }
        } else {
            let which = usize::from(*name == DIAGONALS[1]);
            if now.diagonals[which] == was.diagonals[which] {
                continue;
            }
            match (existing, now.diagonals[which]) {
                (Some((start, end)), Some(line)) => patch_element(
                    &props[start..end],
                    was.diagonals[which].as_ref(),
                    Some(&line),
                    a,
                ),
                (None, Some(line)) => element_xml(name, Some(&line), a),
                // A diagonal with no line: no element.
                (_, None) => String::new(),
            }
        };
        props = edit_children(&props, &[name], &new, &before);
    }
    props
}
