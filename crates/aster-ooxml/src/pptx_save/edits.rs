//! Small edits the saver makes to a slide part's elements for commands of
//! the view: a hidden slide, a changed layout, copied shapes.
//!
//! Each returns the text unchanged (`None`, or the same element) when there
//! is nothing to do, so that a part that needs no edit keeps its bytes.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use aster_slides::{Frame, Placeholder, Shape};

use crate::xml_edit::{
    attribute, children, edit_children, escape_attribute, find_all, remove_attribute, set_attribute,
};

use super::Context;

/// Where the root element of a part starts: past the declaration, comments
/// and processing instructions.
fn root_start(xml: &str) -> Option<usize> {
    let mut at = 0;
    while let Some(found) = xml[at..].find('<') {
        let start = at + found;
        match xml.as_bytes().get(start + 1) {
            Some(b'?' | b'!') => {
                at = start + xml[start..].find('>').map_or(xml.len() - start, |i| i + 1);
            }
            Some(_) => return Some(start),
            None => return None,
        }
    }
    None
}

/// Whether a slide part's root element says the slide is hidden
/// (`show="0"`).
pub fn is_hidden(xml: &str) -> bool {
    root_start(xml)
        .and_then(|start| attribute(&xml[start..], "show"))
        .is_some_and(|v| v == "0" || v.eq_ignore_ascii_case("false"))
}

/// The slide part with `show="0"` on its root element when `hidden`, and
/// with that attribute taken away when not (and it said hidden); `None`
/// when it already says so. Nothing else changes.
pub fn with_show(xml: &str, hidden: bool) -> Option<String> {
    if is_hidden(xml) == hidden {
        return None;
    }
    let start = root_start(xml)?;
    let root = &xml[start..];
    let changed = if hidden {
        set_attribute(root, "show", "0")
    } else {
        remove_attribute(root, "show")
    };
    Some(format!("{}{changed}", &xml[..start]))
}

/// The placeholder a shape element says it is, as the reader reads it.
fn element_placeholder(element: &str) -> Option<Placeholder> {
    let span = find_all(element, "ph").into_iter().next()?;
    let tag = &element[span.start..span.end];
    Some(Placeholder {
        kind: attribute(tag, "type").unwrap_or_else(|| "obj".to_owned()),
        idx: attribute(tag, "idx")
            .and_then(|v| v.parse::<i64>().ok())
            .and_then(|i| u32::try_from(i).ok()),
    })
}

/// Whether the placeholder the model gives a shape is not the one its
/// element has (a layout change matched it to another one).
pub fn placeholder_differs(element: &str, shape: &Shape) -> bool {
    match (&shape.placeholder, element_placeholder(element)) {
        (Some(model), Some(file)) => *model != file,
        _ => false,
    }
}

/// The shape element with its `ph` element's type and index as the model
/// has them (a missing type is the `obj` of the reader; the type is left
/// out for it, as PowerPoint writes it).
pub fn with_placeholder(element: &str, shape: &Shape) -> String {
    let Some(model) = &shape.placeholder else {
        return element.to_owned();
    };
    if !placeholder_differs(element, shape) {
        return element.to_owned();
    }
    let Some(span) = find_all(element, "ph").into_iter().next() else {
        return element.to_owned();
    };
    let mut tag = element[span.start..span.end].to_owned();
    tag = if model.kind == "obj" {
        remove_attribute(&tag, "type")
    } else {
        set_attribute(&tag, "type", &model.kind)
    };
    tag = match model.idx {
        Some(idx) => set_attribute(&tag, "idx", &idx.to_string()),
        None => remove_attribute(&tag, "idx"),
    };
    format!("{}{tag}{}", &element[..span.start], &element[span.end..])
}

/// The frame the layout of the slide being written gives a placeholder.
pub fn layout_frame(context: &Context<'_>, placeholder: &Placeholder) -> Option<Frame> {
    context
        .slide
        .layout
        .and_then(|l| context.presentation.layouts.get(l))
        .and_then(|layout| {
            layout
                .slide
                .shapes
                .iter()
                .chain(&layout.footers)
                .find(|s| s.placeholder.as_ref() == Some(placeholder))
                .map(|s| s.frame)
        })
}

/// Whether the element has a transform of its own.
pub fn has_transform(element: &str) -> bool {
    !find_all(element, "xfrm").is_empty()
}

/// A copy of a shape element has a creation id of its own: the one it
/// carries (`a16:creationId`) stands for the shape it was copied from.
/// Made from the old one, the new shape id and the part, so that saving
/// the same thing twice gives the same bytes.
pub fn with_new_creation_id(element: &str, new_id: u32, part: &str) -> String {
    let Some(span) = find_all(element, "creationId").into_iter().next() else {
        return element.to_owned();
    };
    let tag = &element[span.start..span.end];
    let Some(old) = attribute(tag, "id") else {
        return element.to_owned();
    };
    let mut halves = [0u64; 2];
    for (i, half) in halves.iter_mut().enumerate() {
        let mut hasher = DefaultHasher::new();
        (i, &old, new_id, part).hash(&mut hasher);
        *half = hasher.finish();
    }
    let guid = format!(
        "{{{:08X}-{:04X}-{:04X}-{:04X}-{:012X}}}",
        (halves[0] >> 32) as u32,
        (halves[0] >> 16) as u16,
        (halves[0] as u16 & 0x0FFF) | 0x4000,
        (halves[1] >> 48) as u16 & 0x3FFF | 0x8000,
        halves[1] & 0xFFFF_FFFF_FFFF
    );
    let new = set_attribute(tag, "id", &guid);
    format!("{}{new}{}", &element[..span.start], &element[span.end..])
}

/// A new run's properties with its typefaces written where they differ from
/// what its level gives (`look`), so that text pasted from another
/// presentation keeps its fonts.
pub fn with_fonts(
    props: &str,
    font: Option<&str>,
    east_asian: Option<&str>,
    look: (Option<&str>, Option<&str>),
    a: &str,
) -> String {
    fn wants<'a>(own: Option<&'a str>, inherited: Option<&str>) -> Option<&'a str> {
        own.filter(|f| Some(*f) != inherited)
    }
    let (latin, ea) = (wants(font, look.0), wants(east_asian, look.1));
    if latin.is_none() && ea.is_none() {
        return props.to_owned();
    }
    // Only for properties that name no typeface yet (a new run's).
    if children(props)
        .iter()
        .any(|s| s.name == "latin" || s.name == "ea")
    {
        return props.to_owned();
    }
    let mut new = String::new();
    for (name, face) in [("latin", latin), ("ea", ea)] {
        if let Some(face) = face {
            new.push_str(&format!(
                "<{a}{name} typeface=\"{}\"/>",
                escape_attribute(face)
            ));
        }
    }
    // The order of the schema: after fills and effects, before the symbol
    // and link elements.
    let after = ["cs", "sym", "hlinkClick", "hlinkMouseOver", "rtl", "extLst"];
    edit_children(props, &[], &new, &after)
}

/// A copy of a connector without the shapes it is glued to (`a:stCxn` and
/// `a:endCxn`): the ids name shapes of the original's place.
pub fn without_connections(element: &str) -> String {
    let mut out = element.to_owned();
    for name in ["stCxn", "endCxn"] {
        while let Some(span) = find_all(&out, name).into_iter().next() {
            out.replace_range(span.start..span.end, "");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_show_attribute_follows_the_slide() {
        let xml = "<?xml version=\"1.0\"?>\n<p:sld xmlns:p=\"urn:p\"><p:cSld/></p:sld>";
        assert!(!is_hidden(xml));
        let hidden = with_show(xml, true).unwrap();
        assert_eq!(
            hidden,
            "<?xml version=\"1.0\"?>\n<p:sld xmlns:p=\"urn:p\" show=\"0\"><p:cSld/></p:sld>"
        );
        assert!(is_hidden(&hidden));
        assert_eq!(with_show(&hidden, true), None);
        assert_eq!(with_show(&hidden, false).as_deref(), Some(xml));
    }

    #[test]
    fn a_copy_gets_another_creation_id() {
        let element = "<p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"x\"><a:extLst><a:ext uri=\"{FF2B5EF4-FFF2-40B4-BE49-F238E27FC236}\"><a16:creationId xmlns:a16=\"urn:a16\" id=\"{11111111-2222-3333-4444-555555555555}\"/></a:ext></a:extLst></p:cNvPr></p:nvSpPr></p:sp>";
        let a = with_new_creation_id(element, 7, "ppt/slides/slide1.xml");
        assert_ne!(a, element);
        assert_eq!(a, with_new_creation_id(element, 7, "ppt/slides/slide1.xml"));
        assert_ne!(a, with_new_creation_id(element, 8, "ppt/slides/slide1.xml"));
        assert!(!a.contains("11111111"));
        assert!(a.contains("xmlns:a16=\"urn:a16\""));
    }
}
