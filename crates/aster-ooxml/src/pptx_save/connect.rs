//! Connections of connectors and changed geometry of shapes in the saver.
//!
//! A connector (`p:cxnSp`) says what its two ends are glued to in its
//! `p:cNvCxnSpPr`: `a:stCxn` and `a:endCxn`, each the id of a shape and the
//! number of its connection site. They are written again only for a
//! connector whose model differs from what was read (a copy, a new one, one
//! glued or cut loose, one whose shape was deleted), by replacing those two
//! children and leaving every other child of `p:cNvCxnSpPr` as it is.
//!
//! A shape made in this session has no id until its element is written, so
//! the elements say `id="MARK uid END"` (the model's [`aster_slides::Shape::uid`]
//! between two control characters) and the slide's text is resolved once
//! every id is known ([`resolve`]); a connection whose shape is not on the
//! slide is taken out then, so that no id is named that is not there.
//!
//! A shape whose preset changed (`change_shape`, a connector routed to
//! another kind) gets its `a:prstGeom` (or `a:custGeom`) replaced by the new
//! preset with the model's adjust values; nothing else of the shape is
//! touched.

use std::collections::HashMap;

use aster_slides::{Shape, ShapeSource};

use crate::xml_edit::{children, edit_children, find_all};

const MARK: char = '\u{1}';
const END: char = '\u{2}';

/// Whether the connections differ from how they were read.
pub(super) fn changed(shape: &Shape, source: &ShapeSource) -> bool {
    source.connector && shape.connections != source.connections
}

/// Whether the preset differs from the one in the element as read.
pub(super) fn geometry_changed(shape: &Shape, source: &ShapeSource) -> bool {
    shape.geometry.preset_name() != source.preset.as_deref()
}

/// The `a:stCxn` and `a:endCxn` of a shape, with ids not known yet.
pub(super) fn connection_xml(shape: &Shape, a: &str) -> String {
    let mut out = String::new();
    for (name, end) in [("stCxn", 0), ("endCxn", 1)] {
        if let Some(c) = shape.connections[end] {
            out.push_str(&format!(
                "<{a}{name} id=\"{MARK}{}{END}\" idx=\"{}\"/>",
                c.shape, c.site
            ));
        }
    }
    out
}

/// The element with the connections the model has in its `p:cNvCxnSpPr`.
pub(super) fn with_connections(element: &str, shape: &Shape, a: &str) -> String {
    let Some(span) = find_all(element, "cNvCxnSpPr").into_iter().next() else {
        return element.to_owned();
    };
    let new = edit_children(
        &element[span.start..span.end],
        &["stCxn", "endCxn"],
        &connection_xml(shape, a),
        &["extLst"],
    );
    format!("{}{new}{}", &element[..span.start], &element[span.end..])
}

/// The element with its `a:prstGeom` or `a:custGeom` replaced by `geometry`
/// (a new `a:prstGeom` with its adjust list), put where the schema has it.
pub(super) fn with_geometry(element: &str, geometry: &str) -> String {
    let kids = children(element);
    let Some(props) = kids.iter().find(|s| s.name == "spPr") else {
        return element.to_owned();
    };
    let text = &element[props.start..props.end];
    let new = edit_children(
        text,
        &["prstGeom", "custGeom"],
        geometry,
        &[
            "noFill",
            "solidFill",
            "gradFill",
            "blipFill",
            "pattFill",
            "grpFill",
            "ln",
            "effectLst",
            "effectDag",
            "scene3d",
            "sp3d",
            "extLst",
        ],
    );
    format!("{}{new}{}", &element[..props.start], &element[props.end..])
}

/// The slide's text with every connection's marked id replaced by the
/// element id of the shape (`ids`: by the shapes' `uid`); a connection to a
/// shape that is not there is taken out.
pub(super) fn resolve(body: &str, ids: &HashMap<u32, u32>) -> String {
    if !body.contains(MARK) {
        return body.to_owned();
    }
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(at) = rest.find(MARK) {
        // The element the mark is in starts at the last `<` before it.
        let before = &rest[..at];
        let start = before.rfind('<').unwrap_or(0);
        let after = &rest[at + MARK.len_utf8()..];
        let Some(end_at) = after.find(END) else {
            break;
        };
        let uid: Option<u32> = after[..end_at].parse().ok();
        let tail = &after[end_at + END.len_utf8()..];
        let element_end = tail.find("/>").map_or(tail.len(), |i| i + 2);
        match uid.and_then(|u| ids.get(&u)) {
            Some(id) => {
                out.push_str(&rest[..at]);
                out.push_str(&id.to_string());
                rest = tail;
            }
            None => {
                out.push_str(&rest[..start]);
                rest = &tail[element_end..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_become_ids_and_unknown_ones_vanish() {
        let body = format!(
            "<p:cNvCxnSpPr><a:stCxn id=\"{MARK}7{END}\" idx=\"3\"/><a:endCxn id=\"{MARK}9{END}\" idx=\"1\"/></p:cNvCxnSpPr>"
        );
        let ids: HashMap<u32, u32> = [(7, 42)].into_iter().collect();
        assert_eq!(
            resolve(&body, &ids),
            "<p:cNvCxnSpPr><a:stCxn id=\"42\" idx=\"3\"/></p:cNvCxnSpPr>"
        );
        assert_eq!(resolve("<a/>", &ids), "<a/>");
    }
}
