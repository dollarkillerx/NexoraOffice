//! Saving the drawing guides (see [`aster_slides::guides`]).
//!
//! Only the list that holds the guides changes, and inside it only the
//! `guide` elements that changed. The list is the newer one,
//! `p15:sldGuideLst` in an extension of `presentation.xml`:
//!
//! - a guide that moved gets a new `pos` (and `orient`) attribute in its
//!   own element, one that is gone loses its element, a new one is appended
//!   (an id, its position and a colour);
//! - a file that has no such list (an older one, whose guides were read
//!   from `viewProps.xml`) gets one when its guides are changed: `p:extLst`
//!   (when missing) and a `p:ext` with the uri PowerPoint uses, which
//!   declares the `p15` namespace itself, holding all the guides with new
//!   ids. `viewProps.xml` is never written: a program that knows the
//!   newer list reads that and ignores the older one, as PowerPoint does.
//!
//! Guides are matched by id. A file whose guides were not touched keeps
//! `presentation.xml` byte for byte, and positions are compared in the
//! file's own unit (1/576 inch), so a guide that did not move by a whole
//! unit is not written again.

use aster_slides::guides::emu_to_units;
use aster_slides::{Guide, GuideOrientation};

use super::{NS_A, Parts, root_prefix};
use crate::package::Relationship;
use crate::pptx::guides as read;
use crate::xml_edit::{
    Span, children, find_all, inner, qualified_name, remove_attribute, set_attribute,
};

/// The namespace of the 2012 PowerPoint extensions, `p15`.
const NS_P15: &str = "http://schemas.microsoft.com/office/powerpoint/2012/main";
/// The `uri` of the extension that holds the slide guides.
const GUIDES_URI: &str = "{EFAFB233-063F-42B5-8137-9DF3F51BA10A}";
/// The grey PowerPoint gives its guides, as written in a new one.
const NEW_COLOR: [u8; 3] = [0xA4, 0xA3, 0xA4];

/// The guides the older place of the file (`viewProps.xml`) has.
pub(super) fn older_guides(parts: &mut Parts, main_rels: &[Relationship]) -> Vec<Guide> {
    let Some(part) = main_rels
        .iter()
        .find(|rel| rel.kind == "viewProps")
        .and_then(|rel| rel.target.clone())
        .filter(|part| parts.has(part))
    else {
        return Vec::new();
    };
    parts
        .get(&part)
        .map(|bytes| read::read_view_props(&bytes))
        .unwrap_or_default()
}

/// `presentation.xml` with its guide list brought in line with `guides`;
/// `None` when nothing changes. `older` is what the file's older place
/// holds (what a file without the newer list shows).
pub(super) fn with_guides(pres: &str, older: &[Guide], guides: &[Guide]) -> Option<String> {
    let lists = find_all(pres, "sldGuideLst");
    let Some(list) = lists.first() else {
        // Nothing to write while the guides are those of the older place.
        let same = guides.len() == older.len()
            && guides.iter().zip(older).all(|(a, b)| {
                a.orientation == b.orientation
                    && emu_to_units(a.position) == emu_to_units(b.position)
            });
        if same {
            return None;
        }
        let renumbered: Vec<Guide> = guides
            .iter()
            .enumerate()
            .map(|(at, g)| Guide {
                id: at as u32 + 1,
                ..g.clone()
            })
            .collect();
        return add_list(pres, &renumbered);
    };
    let file = read::read_presentation(pres.as_bytes()).unwrap_or_default();
    let wanted: Vec<&Guide> = guides.iter().collect();
    let element = &pres[list.start..list.end];
    let new = edit_list(element, &file, &wanted, pres)?;
    Some(format!("{}{new}{}", &pres[..list.start], &pres[list.end..]))
}

/// One list element with its `guide` children brought in line: `file` are
/// the guides the reader found in it (in order, with the ids it gave them),
/// `wanted` the ones that should be there; `whole` is the part the element
/// is in. `None` when nothing differs.
fn edit_list(element: &str, file: &[Guide], wanted: &[&Guide], whole: &str) -> Option<String> {
    let spans: Vec<Span> = children(element)
        .into_iter()
        .filter(|s| s.name == "guide")
        .collect();
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for (span, seen) in spans.iter().zip(file) {
        let tag = &element[span.start..span.end];
        match wanted.iter().find(|w| w.id == seen.id) {
            None => edits.push((span.start, span.end, String::new())),
            Some(now) => {
                let moved = emu_to_units(now.position) != emu_to_units(seen.position);
                let turned = now.orientation != seen.orientation;
                if !moved && !turned {
                    continue;
                }
                let mut new = tag.to_owned();
                if moved {
                    new = set_attribute(&new, "pos", &emu_to_units(now.position).to_string());
                }
                if turned {
                    new = match now.orientation {
                        GuideOrientation::Horizontal => set_attribute(&new, "orient", "horz"),
                        GuideOrientation::Vertical => remove_attribute(&new, "orient"),
                    };
                }
                edits.push((span.start, span.end, new));
            }
        }
    }
    let prefix = {
        let name = qualified_name(element);
        name.split_once(':')
            .map_or(String::new(), |(p, _)| format!("{p}:"))
    };
    let new_items: String = wanted
        .iter()
        .filter(|w| !file.iter().any(|f| f.id == w.id))
        .map(|g| new_guide(&prefix, g, whole))
        .collect();
    if edits.is_empty() && new_items.is_empty() {
        return None;
    }
    let mut out = element.to_owned();
    for (start, end, text) in edits.into_iter().rev() {
        out.replace_range(start..end, &text);
    }
    if !new_items.is_empty() {
        let (open, close) = inner(&out);
        if open == close && out[..open].ends_with("/>") {
            let name = qualified_name(&out).to_owned();
            out = format!("{}>{new_items}</{name}>", &out[..open - 2]);
        } else {
            out.insert_str(close, &new_items);
        }
    }
    Some(out)
}

/// A new `p15:guide`. `context` is the part it goes into, to see whether
/// the DrawingML prefix is declared there.
fn new_guide(prefix: &str, guide: &Guide, context: &str) -> String {
    let orient = match guide.orientation {
        GuideOrientation::Horizontal => " orient=\"horz\"",
        GuideOrientation::Vertical => "",
    };
    let [r, g, b] = guide.color.unwrap_or(NEW_COLOR);
    format!(
        "<{prefix}guide id=\"{}\"{orient} pos=\"{}\"><{prefix}clr><a:srgbClr{} val=\"{r:02X}{g:02X}{b:02X}\"/></{prefix}clr></{prefix}guide>",
        guide.id,
        emu_to_units(guide.position),
        if context.contains(&format!("xmlns:a=\"{NS_A}\"")) {
            ""
        } else {
            " xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\""
        },
    )
}

/// The newer list added to a part that has none: in the `extLst` of the
/// root (made when missing, as its last child).
fn add_list(pres: &str, wanted: &[Guide]) -> Option<String> {
    let p = root_prefix(pres)?;
    let items: String = wanted.iter().map(|g| new_guide("p15:", g, pres)).collect();
    let ext = format!(
        "<{p}ext uri=\"{GUIDES_URI}\"><p15:sldGuideLst xmlns:p15=\"{NS_P15}\">{items}</p15:sldGuideLst></{p}ext>"
    );
    let root_at = pres.find(&format!("<{p}presentation"))?;
    let root = &pres[root_at..];
    let spans = children(root);
    match spans.iter().find(|s| s.name == "extLst") {
        Some(list) => {
            let element = &root[list.start..list.end];
            let (open, close) = inner(element);
            let new = if open == close && element[..open].ends_with("/>") {
                let name = qualified_name(element);
                format!("{}>{ext}</{name}>", &element[..open - 2])
            } else {
                format!("{}{ext}{}", &element[..close], &element[close..])
            };
            Some(format!(
                "{}{new}{}",
                &pres[..root_at + list.start],
                &pres[root_at + list.end..]
            ))
        }
        None => {
            let (_, close) = inner(root);
            if close >= root.len() {
                return None;
            }
            let list = format!("<{p}extLst>{ext}</{p}extLst>");
            Some(format!(
                "{}{list}{}",
                &pres[..root_at + close],
                &pres[root_at + close..]
            ))
        }
    }
}
