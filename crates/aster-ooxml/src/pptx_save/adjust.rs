//! The adjust values of a preset shape in the saver.
//!
//! A shape read from the file keeps its element. When the user changed an
//! adjust value (`Shape::adjust`), only the shape's `a:avLst` is written
//! again, inside the `a:prstGeom` of its `spPr`: a `a:gd` whose value changed
//! is replaced by `<a:gd name=".." fmla="val N"/>`, one that went back to the
//! default (the value is gone from the model) is taken out, a new one is
//! added at the end, and every other guide stays as the file has it. A shape
//! without an own `a:prstGeom` (it takes its geometry from its layout) is
//! left alone.

use aster_slides::{Shape, ShapeSource};

use crate::xml_edit::{attribute, children, edit_children, prefix_of};

/// Whether the adjust values differ from how they were read.
pub(super) fn changed(shape: &Shape, source: &ShapeSource) -> bool {
    shape.adjust != source.look.adjust
}

/// `element` with the adjust values the model has.
pub(super) fn patch(element: &str, shape: &Shape, source: &ShapeSource) -> String {
    let then = &source.look.adjust;
    let Some(props) = children(element).into_iter().find(|s| s.name == "spPr") else {
        return element.to_owned();
    };
    let props_xml = &element[props.start..props.end];
    let Some(geometry) = children(props_xml)
        .into_iter()
        .find(|s| s.name == "prstGeom")
    else {
        return element.to_owned();
    };
    let geometry_xml = &props_xml[geometry.start..geometry.end];
    let a = prefix_of(geometry_xml);
    let value_of =
        |list: &[(String, f64)], name: &str| list.iter().find(|(n, _)| n == name).map(|(_, v)| *v);
    let gd = |name: &str, value: f64| {
        format!(
            "<{a}gd name=\"{name}\" fmla=\"val {}\"/>",
            value.round() as i64
        )
    };
    let usable = |name: &str| !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric());
    // The guides the file has, in its order.
    let old = children(geometry_xml)
        .into_iter()
        .find(|s| s.name == "avLst")
        .map(|list| {
            let list_xml = &geometry_xml[list.start..list.end];
            children(list_xml)
                .into_iter()
                .map(|s| list_xml[s.start..s.end].to_owned())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let mut out = String::new();
    let mut written: Vec<String> = Vec::new();
    for item in &old {
        let name = attribute(item, "name").unwrap_or_default();
        match (value_of(then, &name), value_of(&shape.adjust, &name)) {
            // Gone from the model: back to the default.
            (Some(_), None) => {}
            // Changed.
            (Some(was), Some(now)) if was != now && now.is_finite() && usable(&name) => {
                out.push_str(&gd(&name, now));
                written.push(name);
            }
            _ => {
                out.push_str(item);
                written.push(name);
            }
        }
    }
    for (name, value) in &shape.adjust {
        if !written.contains(name) && value.is_finite() && usable(name) {
            out.push_str(&gd(name, *value));
        }
    }
    let list = if out.is_empty() {
        format!("<{a}avLst/>")
    } else {
        format!("<{a}avLst>{out}</{a}avLst>")
    };
    let geometry_new = edit_children(geometry_xml, &["avLst"], &list, &["extLst"]);
    let props_new = format!(
        "{}{geometry_new}{}",
        &props_xml[..geometry.start],
        &props_xml[geometry.end..]
    );
    format!(
        "{}{props_new}{}",
        &element[..props.start],
        &element[props.end..]
    )
}
