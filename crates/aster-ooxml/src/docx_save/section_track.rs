//! Writing the tracked change of a section back (`w:sectPrChange`).
//!
//! A record that is as it was read keeps its bytes. An accepted one is taken
//! out; a rejected one is taken out and the children of the old `sectPr`
//! that the model has no field for (and so the ordinary patch does not
//! write) are taken from the old element of the original bytes. A record
//! made here is written from the model's old values.

use aster_writer::{Section, SectionWas};

use super::section::from_model;
use crate::xml_edit::{children, edit_children, escape_attribute};

/// The children of `sectPr` the section patch does not write: put back from
/// the old `sectPr` when a change is rejected.
const RESTORED: [&str; 13] = [
    "footnotePr",
    "endnotePr",
    "paperSrc",
    "pgBorders",
    "lnNumType",
    "formProt",
    "vAlign",
    "noEndnote",
    "textDirection",
    "bidi",
    "rtlGutter",
    "docGrid",
    "printerSettings",
];

fn child_of<'x>(xml: &'x str, name: &str) -> Option<&'x str> {
    children(xml)
        .into_iter()
        .find(|c| c.name == name)
        .map(|c| &xml[c.start..c.end])
}

/// The `sectPrChange` element for the old values `was`.
fn record(w: &str, was: &SectionWas, current: &str) -> String {
    let mut old = Section::default();
    was.restore(&mut old);
    let mut out = format!(
        "<{w}sectPrChange {w}id=\"{}\" {w}author=\"{}\"",
        was.change.id,
        escape_attribute(&was.change.author)
    );
    if let Some(date) = &was.change.date {
        out.push_str(&format!(" {w}date=\"{}\"", escape_attribute(date)));
    }
    out.push('>');
    let mut inner = from_model(w, &old, "");
    // What the model has no field for is the same as it is now (an edit of the
    // page setup does not touch it): the old element keeps it, so that
    // rejecting the change gives it back.
    for name in RESTORED {
        if child_of(&inner, name).is_none()
            && let Some(element) = child_of(current, name)
        {
            inner = edit_children(
                &inner,
                &[],
                element,
                &["bidi", "rtlGutter", "docGrid", "printerSettings"],
            );
        }
    }
    out.push_str(&inner);
    out.push_str(&format!("</{w}sectPrChange>"));
    out
}

/// `xml`, the patched `sectPr` (`bytes` is how it was read), with the record
/// of the change as the model has it.
pub(super) fn patch_record(
    w: &str,
    bytes: &str,
    xml: String,
    then: &Section,
    now: &Section,
) -> String {
    if then.was == now.was {
        return xml;
    }
    let mut xml = xml;
    if now.was.as_ref().is_some_and(|was| was.rejected)
        && then.was.as_ref().is_some_and(|t| !t.rejected)
        && let Some(old) = child_of(bytes, "sectPrChange").and_then(|c| child_of(c, "sectPr"))
    {
        for name in RESTORED {
            let element = child_of(old, name).unwrap_or("");
            xml = edit_children(&xml, &[name], element, &["sectPrChange"]);
        }
    }
    let element = match now.was.as_ref().filter(|was| !was.rejected) {
        Some(was) => record(w, was, &xml),
        None => String::new(),
    };
    edit_children(&xml, &["sectPrChange"], &element, &[])
}
