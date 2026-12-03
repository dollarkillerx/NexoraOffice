//! The settings of the pages that live in `word/settings.xml`: different odd
//! and even pages (`w:evenAndOddHeaders`), mirror margins (`w:mirrorMargins`)
//! and the gutter at the top (`w:gutterAtTop`).
//!
//! Only the elements of the settings that differ from what was read are
//! touched: one that is now on is written as an empty element (an element of
//! the same name that was there, with a `w:val` of its own, is replaced), one
//! that is now off is taken out, each in the place the schema's sequence
//! gives it. Every other byte of the part stays. A document with no settings
//! part gets a minimal one when one of them is turned on; when this save has
//! already made one (for change tracking), that one is added to.

use aster_writer::{Document, Settings};

use super::review::{AFTER_TRACK, Out};
use super::{Rels, free_part};
use crate::error::Result;
use crate::package::{Package, Relationship};
use crate::xml_edit::{
    children, edit_children, escape_attribute, find_all, inner, prefix_of, text_of,
};

pub(super) const DECL_XML: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
pub(super) const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
pub(super) const SETTINGS_CT: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml";

/// The children of `w:settings` before `w:trackRevisions` in the schema's
/// sequence, from the first that follows `w:zoom`'s neighbours up to the
/// last that matters here.
const BEFORE_TRACK: &[&str] = &[
    "writeProtection",
    "view",
    "zoom",
    "removePersonalInformation",
    "removeDateAndTime",
    "doNotDisplayPageBoundaries",
    "displayBackgroundShape",
    "printPostScriptOverText",
    "printFractionalCharacterWidth",
    "printFormsData",
    "embedTrueTypeFonts",
    "embedSystemFonts",
    "saveSubsetFonts",
    "saveFormsData",
    "mirrorMargins",
    "alignBordersAndEdges",
    "bordersDoNotSurroundHeader",
    "bordersDoNotSurroundFooter",
    "gutterAtTop",
    "hideSpellingErrors",
    "hideGrammaticalErrors",
    "activeWritingStyle",
    "proofState",
    "formsDesign",
    "attachedTemplate",
    "linkStyles",
    "stylePaneFormatFilter",
    "stylePaneSortMethod",
    "documentType",
    "mailMerge",
    "revisionView",
    "trackRevisions",
];

/// The children of `w:settings` that follow `name` in the schema's sequence.
fn after(name: &str) -> Vec<&'static str> {
    let order: Vec<&'static str> = BEFORE_TRACK
        .iter()
        .chain(AFTER_TRACK.iter())
        .copied()
        .collect();
    match order.iter().position(|n| *n == name) {
        Some(at) => order[at + 1..].to_vec(),
        None => Vec::new(),
    }
}

/// The three switches, in the order they are written.
fn switches(s: &Settings) -> [(&'static str, bool); 3] {
    [
        ("mirrorMargins", s.mirror_margins),
        ("gutterAtTop", s.gutter_at_top),
        ("evenAndOddHeaders", s.even_and_odd_headers),
    ]
}

/// The switches that differ between `then` and `now`: name and what it is
/// to be.
fn changed(then: &Settings, now: &Settings) -> Vec<(&'static str, bool)> {
    switches(then)
        .into_iter()
        .zip(switches(now))
        .filter(|(a, b)| a.1 != b.1)
        .map(|(_, b)| b)
        .collect()
}

/// `settings` (the text of a settings part) with the switches in `changes`
/// set.
pub(super) fn settings_with(settings: &str, changes: &[(&'static str, bool)]) -> String {
    let Some(root) = find_all(settings, "settings").into_iter().next() else {
        return settings.to_owned();
    };
    let mut element = settings[root.start..root.end].to_owned();
    let prefix = prefix_of(&element);
    for (name, on) in changes {
        let insert = if *on {
            format!("<{prefix}{name}/>")
        } else {
            String::new()
        };
        element = edit_children(&element, &[name], &insert, &after(name));
    }
    // A part that has nothing left in it is the empty element it may have
    // been.
    if children(&element).is_empty() {
        let (open, close) = inner(&element);
        if open == close && element[..open].ends_with('>') && !element[..open].ends_with("/>") {
            let start = element[..open].trim_end_matches('>').to_owned();
            element = format!("{start}/>");
        }
    }
    format!(
        "{}{element}{}",
        &settings[..root.start],
        &settings[root.end..]
    )
}

/// A settings part with nothing in it but the switches that are on.
fn new_settings(changes: &[(&'static str, bool)]) -> String {
    let mut inside = String::new();
    // In the schema's order.
    for name in BEFORE_TRACK.iter().chain(AFTER_TRACK.iter()) {
        if changes.iter().any(|(n, on)| n == name && *on) {
            inside.push_str(&format!("<w:{name}/>"));
        }
    }
    format!("{DECL_XML}<w:settings xmlns:w=\"{W_NS}\">{inside}</w:settings>")
}

/// Put the page switches of `document` into the settings part where they
/// differ from `original`'s.
pub(super) fn write(
    package: &mut Package,
    relationships: &[Relationship],
    original: &Document,
    document: &Document,
    rels: &mut Rels,
    out: Out<'_>,
) -> Result<()> {
    let changes = changed(&original.settings, &document.settings);
    if changes.is_empty() {
        return Ok(());
    }
    let related = relationships
        .iter()
        .find(|r| r.kind == "settings")
        .and_then(|r| r.target.clone())
        .filter(|name| package.has(name));
    if let Some(name) = related {
        let key = name.to_ascii_lowercase();
        // The part may have been changed already in this save.
        let bytes = match out.replaced.get(&key) {
            Some(bytes) => bytes.clone(),
            None => package.read(&name)?,
        };
        let (bom, text) = text_of(&bytes);
        let new = settings_with(&text, &changes);
        if new != text {
            out.replaced.insert(key, [bom, new.into_bytes()].concat());
        }
        return Ok(());
    }
    // A part made by this save (for change tracking) is added to.
    if let Some(entry) = out
        .added
        .iter_mut()
        .find(|(name, _)| name.to_ascii_lowercase().starts_with("word/settings"))
    {
        let text = String::from_utf8_lossy(&entry.1).into_owned();
        entry.1 = settings_with(&text, &changes).into_bytes();
        return Ok(());
    }
    // Switching things off leaves nothing to make.
    if !changes.iter().any(|(_, on)| *on) {
        return Ok(());
    }
    let name = free_part(package, "word/settings", "xml");
    let target = name.rsplit('/').next().unwrap_or("settings.xml");
    rels.add("settings", target, false);
    out.added
        .push((name.clone(), new_settings(&changes).into_bytes()));
    out.types_edit.push(format!(
        "<Override PartName=\"/{}\" ContentType=\"{SETTINGS_CT}\"/>",
        escape_attribute(&name)
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTINGS: &str = "<?xml version=\"1.0\"?>\n<w:settings xmlns:w=\"u\"><w:zoom w:percent=\"100\"/><w:proofState w:spelling=\"clean\"/><w:defaultTabStop w:val=\"720\"/><w:characterSpacingControl w:val=\"doNotCompress\"/><w:compat/></w:settings>";

    #[test]
    fn switches_go_where_the_schema_puts_them() {
        let out = settings_with(
            SETTINGS,
            &[
                ("mirrorMargins", true),
                ("gutterAtTop", true),
                ("evenAndOddHeaders", true),
            ],
        );
        let at = |needle: &str| {
            out.find(needle)
                .unwrap_or_else(|| panic!("{needle} in {out}"))
        };
        assert!(at("<w:zoom") < at("<w:mirrorMargins/>"));
        assert!(at("<w:mirrorMargins/>") < at("<w:gutterAtTop/>"));
        assert!(at("<w:gutterAtTop/>") < at("<w:proofState"));
        assert!(at("<w:defaultTabStop") < at("<w:evenAndOddHeaders/>"));
        assert!(at("<w:evenAndOddHeaders/>") < at("<w:characterSpacingControl"));
        // And off again: the bytes are what they were.
        let back = settings_with(
            &out,
            &[
                ("mirrorMargins", false),
                ("gutterAtTop", false),
                ("evenAndOddHeaders", false),
            ],
        );
        assert_eq!(back, SETTINGS);
    }

    #[test]
    fn an_element_with_a_value_of_its_own_is_replaced() {
        let text =
            "<w:settings xmlns:w=\"u\"><w:mirrorMargins w:val=\"0\"/><w:compat/></w:settings>";
        assert_eq!(
            settings_with(text, &[("mirrorMargins", true)]),
            "<w:settings xmlns:w=\"u\"><w:mirrorMargins/><w:compat/></w:settings>"
        );
    }

    #[test]
    fn an_empty_settings_element_is_opened_up_and_closed_again() {
        let text = "<w:settings xmlns:w=\"u\"/>";
        let on = settings_with(text, &[("evenAndOddHeaders", true)]);
        assert_eq!(
            on,
            "<w:settings xmlns:w=\"u\"><w:evenAndOddHeaders/></w:settings>"
        );
        assert_eq!(settings_with(&on, &[("evenAndOddHeaders", false)]), text);
    }

    #[test]
    fn only_the_switches_that_differ_are_listed() {
        let then = Settings::default();
        let mut now = then.clone();
        assert!(changed(&then, &now).is_empty());
        now.gutter_at_top = true;
        assert_eq!(changed(&then, &now), vec![("gutterAtTop", true)]);
    }
}
