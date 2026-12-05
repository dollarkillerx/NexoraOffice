//! A worksheet's links written from the model: `<hyperlinks>` with a
//! relationship (`TargetMode="External"`) for each address outside the
//! workbook, and a place (`location`) for each in it.
//!
//! The element is written whole from the sheet's links; a relationship an
//! address already has is reused, a new address gets the next free id. A
//! relationship whose link went stays in the part (nothing refers to it).

use aster_sheets::Hyperlink;

use super::{attribute, split_bom, start_tag, top_level, unescape};

/// The namespace of `r:id`.
const REL_NAMESPACE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const HYPERLINK_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";

/// The worksheet children that come after `<hyperlinks>`.
const AFTER_LINKS: [&str; 20] = [
    "printOptions",
    "pageMargins",
    "pageSetup",
    "headerFooter",
    "rowBreaks",
    "colBreaks",
    "customProperties",
    "cellWatches",
    "ignoredErrors",
    "smartTags",
    "drawing",
    "legacyDrawing",
    "legacyDrawingHF",
    "drawingHF",
    "picture",
    "oleObjects",
    "controls",
    "webPublishItems",
    "tableParts",
    "extLst",
];

/// The worksheet with its links, and the relationships part when it
/// changed.
pub(super) struct Linked {
    pub xml: Vec<u8>,
    pub rels: Option<Vec<u8>>,
}

fn attribute_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// `bytes` with `<hyperlinks>` written from `links`; `rels` is the sheet's
/// relationships part, if it has one.
pub(super) fn links_xml(bytes: &[u8], rels: Option<&[u8]>, links: &[Hyperlink]) -> Linked {
    let (bom, xml) = split_bom(bytes);
    let text = String::from_utf8_lossy(xml).into_owned();
    let children = top_level(xml);
    let p = children
        .iter()
        .find(|(name, ..)| name == "sheetData")
        .map(|(_, start, _)| {
            let (_, name) = start_tag(&text[*start..]);
            name.rsplit_once(':')
                .map_or(String::new(), |(p, _)| format!("{p}:"))
        })
        .unwrap_or_default();
    // The prefix the document uses for relationships, or one declared on
    // the element itself.
    let root = text
        .match_indices('<')
        .find(|(i, _)| !matches!(text.as_bytes().get(i + 1), Some(b'?' | b'!')))
        .map(|(i, _)| i);
    let declared = root.and_then(|at| {
        let end = text[at..].find('>').map_or(text.len(), |i| at + i);
        let tag = &text[at..end];
        tag.match_indices("xmlns:").find_map(|(i, m)| {
            let rest = &tag[i + m.len()..];
            let (prefix, after) = rest.split_once('=')?;
            let value = after.trim_start().get(1..)?;
            value
                .starts_with("http")
                .then_some(())
                .filter(|_| value.contains("officeDocument/relationships"))
                .map(|_| prefix.trim().to_owned())
        })
    });
    let (r, declaration) = match declared {
        Some(prefix) => (format!("{prefix}:"), String::new()),
        None => ("r:".to_owned(), format!(" xmlns:r=\"{REL_NAMESPACE}\"")),
    };

    let mut rels_text = rels.map(|b| String::from_utf8_lossy(b).into_owned());
    let mut rels_changed = false;
    let mut items = String::new();
    let mut declares = false;
    for link in links {
        let mut item = format!("<{p}hyperlink ref=\"{}\"", link.range);
        if let Some(address) = link.address.as_deref().filter(|a| !a.is_empty()) {
            let id = relationship(&mut rels_text, address, &mut rels_changed);
            item.push_str(&format!(" {r}id=\"{id}\""));
            declares = true;
        }
        if let Some(location) = link.location.as_deref().filter(|l| !l.is_empty()) {
            item.push_str(&format!(" location=\"{}\"", attribute_text(location)));
        }
        if let Some(tooltip) = link.tooltip.as_deref().filter(|t| !t.is_empty()) {
            item.push_str(&format!(" tooltip=\"{}\"", attribute_text(tooltip)));
        }
        if let Some(display) = link.display.as_deref().filter(|d| !d.is_empty()) {
            item.push_str(&format!(" display=\"{}\"", attribute_text(display)));
        }
        item.push_str("/>");
        items.push_str(&item);
    }
    let element = if links.is_empty() {
        String::new()
    } else {
        let namespace = if declares { declaration } else { String::new() };
        format!("<{p}hyperlinks{namespace}>{items}</{p}hyperlinks>")
    };
    let found = children.iter().find(|(name, ..)| name == "hyperlinks");
    let (start, end) = match found {
        Some(&(_, start, end)) => (start, end),
        None if element.is_empty() => {
            return Linked {
                xml: bytes.to_vec(),
                rels: None,
            };
        }
        None => {
            let at = children
                .iter()
                .find(|(name, ..)| AFTER_LINKS.contains(&name.as_str()))
                .map(|(_, start, _)| *start)
                .unwrap_or_else(|| text.rfind("</").unwrap_or(text.len()));
            (at, at)
        }
    };
    Linked {
        xml: [bom, &xml[..start], element.as_bytes(), &xml[end..]].concat(),
        rels: rels_changed.then(|| rels_text.unwrap_or_default().into_bytes()),
    }
}

/// The id of the relationship to an external address in the part (made if
/// there is none; the part too).
fn relationship(rels: &mut Option<String>, address: &str, changed: &mut bool) -> String {
    let text = rels.get_or_insert_with(|| {
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"></Relationships>".to_owned()
    });
    for (name, start, end) in top_level(text.as_bytes()) {
        if name != "Relationship" {
            continue;
        }
        let tag = &text[start..end];
        let is_link = attribute(tag.as_bytes(), "Type").is_some_and(|t| t.ends_with("/hyperlink"));
        let external = attribute(tag.as_bytes(), "TargetMode")
            .is_some_and(|m| m.eq_ignore_ascii_case("External"));
        if is_link
            && external
            && attribute(tag.as_bytes(), "Target").is_some_and(|t| unescape(&t) == address)
            && let Some(id) = attribute(tag.as_bytes(), "Id")
        {
            return id;
        }
    }
    let id = format!("rId{}", super::sheets::free_rel_number(text.as_bytes()));
    let item = format!(
        "<Relationship Id=\"{id}\" Type=\"{HYPERLINK_TYPE}\" Target=\"{}\" TargetMode=\"External\"/>",
        attribute_text(address)
    );
    *text = String::from_utf8_lossy(&super::sheets::append_to_root(text.as_bytes(), &item))
        .into_owned();
    *changed = true;
    id
}
