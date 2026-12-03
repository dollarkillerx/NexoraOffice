//! Writing styles back (`word/styles.xml`) and the distance of the default
//! tab stops (`word/settings.xml`).
//!
//! `styles.xml` is rewritten only inside the `w:style` elements of the styles
//! that were changed ([`aster_writer::StyleSheet::edits`]): in the `w:pPr` and
//! `w:rPr` of such a style only the properties that were set are replaced
//! (or added at the place the schema gives them), everything else in the
//! element (names, links, unknown children, other properties) stays as it was.
//! A style that was made here is appended to the part whole. The paragraphs
//! and runs that follow a changed style are not rewritten: they are as they
//! were read (see `edit::style::restyle`).
//!
//! The settings part gets `w:defaultTabStop` when the distance was changed.

use std::sync::Arc;

use aster_writer::{
    Document, ParaFields, ParaProps, RunFields, RunLook, Style, StyleEdit, StyleKind, StyleSheet,
    TabStop, Underline, UnderlineStyle, VertAlign,
};

use super::page_settings::{DECL_XML, SETTINGS_CT, W_NS};
use super::props::{PPR_ORDER, align_name, child_text, put, rpr_patch, tabs_relative, toggle, val};
use super::review::Out;
use super::{Rels, free_part};
use crate::error::Result;
use crate::package::{Package, Relationship};
use crate::xml_edit::{
    append_to_root, edit_children, escape_attribute, find_all, is_bare, prefix_of,
    remove_attribute, set_attribute, text_of,
};

/// The children of `w:style` in the order the schema gives them.
const STYLE_ORDER: &[&str] = &[
    "name",
    "aliases",
    "basedOn",
    "next",
    "link",
    "autoRedefine",
    "hidden",
    "uiPriority",
    "semiHidden",
    "unhideWhenUsed",
    "qFormat",
    "locked",
    "personal",
    "personalCompose",
    "personalReply",
    "rsid",
    "pPr",
    "rPr",
    "tblPr",
    "trPr",
    "tcPr",
    "tblStylePr",
];

/// The children of `w:settings` that follow `w:defaultTabStop`.
const AFTER_DEFAULT_TAB: &[&str] = &[
    "autoHyphenation",
    "consecutiveHyphenLimit",
    "hyphenationZone",
    "doNotHyphenateCaps",
    "showEnvelope",
    "summaryLength",
    "clickAndTypeStyle",
    "defaultTableStyle",
    "evenAndOddHeaders",
    "bookFoldRevPrinting",
    "bookFoldPrinting",
    "bookFoldPrintingSheets",
    "drawingGridHorizontalSpacing",
    "drawingGridVerticalSpacing",
    "displayHorizontalDrawingGridEvery",
    "displayVerticalDrawingGridEvery",
    "doNotUseMarginsForDrawingGridOrigin",
    "drawingGridHorizontalOrigin",
    "drawingGridVerticalOrigin",
    "doNotShadeFormData",
    "noPunctuationKerning",
    "characterSpacingControl",
    "printTwoOnOne",
    "strictFirstAndLastChars",
    "noLineBreaksAfter",
    "noLineBreaksBefore",
    "savePreviewPicture",
    "doNotValidateAgainstSchema",
    "saveInvalidXml",
    "ignoreMixedContent",
    "alwaysShowPlaceholderText",
    "doNotDemarcateInvalidXml",
    "saveXmlDataOnly",
    "useXSLTWhenSaving",
    "saveThroughXslt",
    "showXMLTags",
    "alwaysMergeEmptyNamespace",
    "updateFields",
    "hdrShapeDefaults",
    "footnotePr",
    "endnotePr",
    "compat",
    "docVars",
    "rsids",
    "mathPr",
    "attachedSchema",
    "themeFontLang",
    "clrSchemeMapping",
    "doNotIncludeSubdocsInStats",
    "doNotAutoCompressPictures",
    "forceUpgrade",
    "captions",
    "readModeInkLockDown",
    "smartTagType",
    "schemaLibrary",
    "shapeDefaults",
    "doNotEmbedSmartTags",
    "decimalSymbol",
    "listSeparator",
];

/// Write the styles and the default tab distance that changed since
/// `original`, the document as read.
pub fn write(
    package: &mut Package,
    relationships: &[Relationship],
    old_styles: &StyleSheet,
    old_tab: i32,
    document: &Document,
    rels: &mut Rels,
    out: Out<'_>,
) -> Result<()> {
    let Out {
        replaced,
        added,
        types_edit,
    } = out;
    let related = |kind: &str| {
        relationships
            .iter()
            .find(|r| r.kind == kind)
            .and_then(|r| r.target.clone())
            .filter(|name| package.has(name))
    };
    let styles_name = related("styles");
    let settings_name = related("settings");
    if !document.styles.edits.is_empty() {
        match styles_name {
            Some(name) => {
                let bytes = package.read(&name)?;
                let (bom, text) = text_of(&bytes);
                let new = styles_with(&text, old_styles, document);
                if new != text {
                    replaced.insert(name.to_ascii_lowercase(), [bom, new.into_bytes()].concat());
                }
            }
            None => {
                // A file without a styles part gets one that holds the styles
                // that were changed or made.
                let empty = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"></w:styles>";
                let new = styles_with(empty, old_styles, document);
                let name = free_part(package, "word/styles", "xml");
                let target = name.rsplit('/').next().unwrap_or("styles.xml");
                rels.add("styles", target, false);
                added.push((name.clone(), new.into_bytes()));
                types_edit.push(format!(
                    "<Override PartName=\"/{}\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>",
                    escape_attribute(&name)
                ));
            }
        }
    }
    if old_tab != document.settings.default_tab {
        let tab = document.settings.default_tab;
        if let Some(name) = settings_name {
            let key = name.to_ascii_lowercase();
            let (bom, text) = match replaced.get(&key) {
                // Another change of the settings part is already in.
                Some(bytes) => text_of(bytes),
                None => text_of(&package.read(&name)?),
            };
            let new = settings_with_tab(&text, tab);
            if new != text {
                replaced.insert(key, [bom, new.into_bytes()].concat());
            }
        } else if let Some(entry) = added
            .iter_mut()
            .find(|(name, _)| name.to_ascii_lowercase().starts_with("word/settings"))
        {
            // A settings part made by this save (for change tracking or a
            // page switch) is added to, not made twice.
            let text = String::from_utf8_lossy(&entry.1).into_owned();
            entry.1 = settings_with_tab(&text, tab).into_bytes();
        } else {
            let empty = format!("{DECL_XML}<w:settings xmlns:w=\"{W_NS}\"></w:settings>");
            let name = free_part(package, "word/settings", "xml");
            let target = name.rsplit('/').next().unwrap_or("settings.xml");
            rels.add("settings", target, false);
            added.push((name.clone(), settings_with_tab(&empty, tab).into_bytes()));
            types_edit.push(format!(
                "<Override PartName=\"/{}\" ContentType=\"{SETTINGS_CT}\"/>",
                escape_attribute(&name)
            ));
        }
    }
    Ok(())
}

/// `settings` with `w:defaultTabStop` set to `twips`.
pub fn settings_with_tab(settings: &str, twips: i32) -> String {
    let Some(root) = find_all(settings, "settings").into_iter().next() else {
        return settings.to_owned();
    };
    let element = &settings[root.start..root.end];
    let prefix = prefix_of(element);
    let insert = format!("<{prefix}defaultTabStop {prefix}val=\"{twips}\"/>");
    let edited = match crate::xml_edit::children(element)
        .into_iter()
        .find(|c| c.name == "defaultTabStop")
    {
        // Keep the element as it is, with the value set.
        Some(span) => {
            let old = &element[span.start..span.end];
            let new = set_attribute(old, &format!("{prefix}val"), &twips.to_string());
            format!("{}{new}{}", &element[..span.start], &element[span.end..])
        }
        None => edit_children(element, &[], &insert, AFTER_DEFAULT_TAB),
    };
    format!(
        "{}{edited}{}",
        &settings[..root.start],
        &settings[root.end..]
    )
}

/// `styles` with the changed and the new styles written.
pub fn styles_with(styles: &str, old_styles: &StyleSheet, document: &Document) -> String {
    let mut text = styles.to_owned();
    let mut appended = String::new();
    let w = find_all(&text, "style")
        .first()
        .map(|s| prefix_of(&text[s.start..s.end]))
        .or_else(|| {
            find_all(&text, "styles")
                .first()
                .map(|s| prefix_of(&text[s.start..s.end]))
        })
        .unwrap_or_else(|| "w:".to_owned());
    for edit in &document.styles.edits {
        let Some(style) = document.styles.get(&edit.id) else {
            continue;
        };
        let old = old_styles.get(&edit.id);
        if edit.added || old.is_none() {
            appended.push_str(&new_style(&w, document, style, edit));
            continue;
        }
        let id_name = format!("{w}styleId");
        let span = find_all(&text, "style").into_iter().find(|s| {
            crate::xml_edit::attribute(&text[s.start..s.end], &id_name).as_deref()
                == Some(&*edit.id)
        });
        let Some(span) = span else {
            // A style the file does not spell out (the default one made up
            // by the reader): it is written in full.
            appended.push_str(&new_style(&w, document, style, edit));
            continue;
        };
        let element = text[span.start..span.end].to_owned();
        let new = modified_style(&w, document, &element, style, old, edit);
        text = format!("{}{new}{}", &text[..span.start], &text[span.end..]);
    }
    if appended.is_empty() {
        return text;
    }
    String::from_utf8_lossy(&append_to_root(text.as_bytes(), &appended)).into_owned()
}

fn parent_tabs(document: &Document, style: &Style) -> Vec<TabStop> {
    style
        .based_on
        .as_deref()
        .and_then(|id| document.styles.get(id))
        .map_or_else(
            || document.styles.default_para.tabs.clone(),
            |p| p.para.tabs.clone(),
        )
}

fn modified_style(
    w: &str,
    document: &Document,
    element: &str,
    style: &Style,
    old: Option<&Style>,
    edit: &StyleEdit,
) -> String {
    let mut e = element.to_owned();
    if edit.based_on {
        let base = style
            .based_on
            .as_deref()
            .map_or(String::new(), |b| val(w, "basedOn", b));
        e = put(&e, STYLE_ORDER, "basedOn", &base);
    }
    if edit.next {
        let next = style
            .next
            .as_deref()
            .map_or(String::new(), |n| val(w, "next", n));
        e = put(&e, STYLE_ORDER, "next", &next);
    }
    let mut para = edit.para;
    // An indent given in characters is as wide as the style's font size makes
    // it; when the size changes, the width the model holds is written out.
    let size_changed = edit.run.contains(RunFields::SIZE)
        && old.is_some_and(|o| (o.run.size - style.run.size).abs() > f32::EPSILON);
    if size_changed && let Some(ind) = child_text(&e, "pPr").and_then(|p| child_text(p, "ind")) {
        let has = |names: &[&str]| names.iter().any(|n| ind.contains(&format!("{w}{n}=")));
        if has(&["leftChars", "startChars"]) {
            para.insert(ParaFields::LEFT);
        }
        if has(&["rightChars", "endChars"]) {
            para.insert(ParaFields::RIGHT);
        }
        if has(&["hangingChars", "firstLineChars"]) {
            para.insert(ParaFields::FIRST);
        }
    }
    if !para.is_empty() {
        let old_ppr = child_text(&e, "pPr").map(str::to_owned);
        let ppr = ppr_for_style(
            w,
            old_ppr.as_deref(),
            para,
            old.map(|o| &o.para),
            &style.para,
            &parent_tabs(document, style),
            size_changed,
        );
        e = put(&e, STYLE_ORDER, "pPr", &ppr);
    }
    if !edit.run.is_empty() {
        let old_rpr = child_text(&e, "rPr").map(str::to_owned);
        let rpr = rpr_for_style(
            w,
            old_rpr.as_deref(),
            edit.run,
            old.map(|o| &o.run),
            &style.run,
        );
        e = put(&e, STYLE_ORDER, "rPr", &rpr);
    }
    e
}

fn new_style(w: &str, document: &Document, style: &Style, edit: &StyleEdit) -> String {
    let kind = if edit.added {
        format!("{w}customStyle=\"1\" ")
    } else if document.styles.default_style.as_deref() == Some(&*style.id) {
        format!("{w}default=\"1\" ")
    } else {
        String::new()
    };
    let type_name = match style.kind {
        StyleKind::Character => "character",
        _ => "paragraph",
    };
    let mut out = format!(
        "<{w}style {w}type=\"{type_name}\" {kind}{w}styleId=\"{}\"><{w}name {w}val=\"{}\"/>",
        escape_attribute(&style.id),
        escape_attribute(&style.name)
    );
    if let Some(base) = &style.based_on {
        out.push_str(&val(w, "basedOn", base));
    }
    if let Some(next) = &style.next {
        out.push_str(&val(w, "next", next));
    }
    out.push_str(&val(w, "uiPriority", style.priority));
    if style.quick {
        out.push_str(&format!("<{w}qFormat/>"));
    }
    // What the style sets itself: the fields it was made with and every one
    // set since (a style the reader made up has only the edit's).
    let para = edit.para.union(style.own_para);
    let run = edit.run.union(style.own_run);
    if !para.is_empty() && style.kind == StyleKind::Paragraph {
        out.push_str(&ppr_for_style(
            w,
            None,
            para,
            None,
            &style.para,
            &parent_tabs(document, style),
            true,
        ));
    }
    if !run.is_empty() {
        out.push_str(&rpr_for_style(w, None, run, None, &style.run));
    }
    out.push_str(&format!("</{w}style>"));
    out
}

/// The `w:pPr` of a style with the fields in `flags` written from `new`
/// (only where they differ from `old`, unless `force`); empty where nothing
/// is left.
fn ppr_for_style(
    w: &str,
    old_xml: Option<&str>,
    flags: ParaFields,
    old: Option<&ParaProps>,
    new: &ParaProps,
    parent_tabs: &[TabStop],
    force: bool,
) -> String {
    let mut ppr = old_xml.map_or_else(|| format!("<{w}pPr></{w}pPr>"), str::to_owned);
    let differing = old.map_or(ParaFields::ALL, |o| ParaFields::differing(o, new));
    let want = |f: ParaFields| flags.contains(f) && (force || differing.contains(f));
    macro_rules! set {
        ($name:expr, $element:expr) => {
            ppr = put(&ppr, PPR_ORDER, $name, &$element)
        };
    }
    if want(ParaFields::KEEP_NEXT) {
        set!("keepNext", toggle(w, "keepNext", new.keep_next));
    }
    if want(ParaFields::KEEP_LINES) {
        set!("keepLines", toggle(w, "keepLines", new.keep_lines));
    }
    if want(ParaFields::PAGE_BREAK) {
        set!(
            "pageBreakBefore",
            toggle(w, "pageBreakBefore", new.page_break_before)
        );
    }
    if want(ParaFields::WIDOW) {
        set!("widowControl", toggle(w, "widowControl", new.widow_control));
    }
    if want(ParaFields::TABS) {
        let tabs = tabs_relative(w, Some(parent_tabs), &new.tabs);
        set!("tabs", tabs);
    }
    // The list a style carries is written whenever it was set: the fields
    // compared above never include it.
    if flags.contains(ParaFields::NUM)
        && let Some(list) = new.list
    {
        let mut el = format!("<{w}numPr>");
        if list.level > 0 {
            el.push_str(&val(w, "ilvl", list.level));
        }
        el.push_str(&val(w, "numId", list.list));
        el.push_str(&format!("</{w}numPr>"));
        set!("numPr", el);
    }
    if want(ParaFields::SNAP) {
        set!("snapToGrid", toggle(w, "snapToGrid", new.snap_to_grid));
    }
    if want(ParaFields::BEFORE) || want(ParaFields::AFTER) || want(ParaFields::LINE) {
        let mut el =
            child_text(&ppr, "spacing").map_or_else(|| format!("<{w}spacing/>"), str::to_owned);
        if want(ParaFields::BEFORE) {
            el = remove_attribute(&el, &format!("{w}beforeLines"));
            el = remove_attribute(&el, &format!("{w}beforeAutospacing"));
            el = set_attribute(&el, &format!("{w}before"), &new.space_before.to_string());
            if new.space_before_auto {
                el = set_attribute(&el, &format!("{w}beforeAutospacing"), "1");
            }
        }
        if want(ParaFields::AFTER) {
            el = remove_attribute(&el, &format!("{w}afterLines"));
            el = remove_attribute(&el, &format!("{w}afterAutospacing"));
            el = set_attribute(&el, &format!("{w}after"), &new.space_after.to_string());
            if new.space_after_auto {
                el = set_attribute(&el, &format!("{w}afterAutospacing"), "1");
            }
        }
        if want(ParaFields::LINE) {
            let (line, rule) = match new.line {
                aster_writer::LineSpacing::Multiple(m) => ((m * 240.0).round() as i64, "auto"),
                aster_writer::LineSpacing::AtLeast(t) => (i64::from(t), "atLeast"),
                aster_writer::LineSpacing::Exactly(t) => (i64::from(t), "exact"),
            };
            el = set_attribute(&el, &format!("{w}line"), &line.to_string());
            el = set_attribute(&el, &format!("{w}lineRule"), rule);
        }
        set!("spacing", el);
    }
    if want(ParaFields::LEFT) || want(ParaFields::RIGHT) || want(ParaFields::FIRST) {
        let mut el = child_text(&ppr, "ind").map_or_else(|| format!("<{w}ind/>"), str::to_owned);
        if want(ParaFields::LEFT) {
            for name in ["leftChars", "start", "startChars"] {
                el = remove_attribute(&el, &format!("{w}{name}"));
            }
            el = set_attribute(&el, &format!("{w}left"), &new.indent_left.to_string());
        }
        if want(ParaFields::RIGHT) {
            for name in ["rightChars", "end", "endChars"] {
                el = remove_attribute(&el, &format!("{w}{name}"));
            }
            el = set_attribute(&el, &format!("{w}right"), &new.indent_right.to_string());
        }
        if want(ParaFields::FIRST) {
            for name in ["hanging", "hangingChars", "firstLine", "firstLineChars"] {
                el = remove_attribute(&el, &format!("{w}{name}"));
            }
            el = if new.first_line < 0 {
                set_attribute(&el, &format!("{w}hanging"), &(-new.first_line).to_string())
            } else {
                set_attribute(&el, &format!("{w}firstLine"), &new.first_line.to_string())
            };
        }
        set!("ind", el);
    }
    if want(ParaFields::CONTEXTUAL) {
        set!(
            "contextualSpacing",
            toggle(w, "contextualSpacing", new.contextual_spacing)
        );
    }
    if want(ParaFields::ALIGN) {
        set!("jc", val(w, "jc", align_name(new.align)));
    }
    if want(ParaFields::OUTLINE) {
        set!(
            "outlineLvl",
            val(w, "outlineLvl", new.outline_level.unwrap_or(9))
        );
    }
    if is_bare(&ppr) { String::new() } else { ppr }
}

/// A look that differs from `look` in every field of `fields`.
fn unlike(look: &RunLook, fields: RunFields) -> RunLook {
    let mut out = look.clone();
    let face = |f: &Option<Arc<str>>| match f {
        Some(_) => None,
        None => Some(Arc::<str>::from("-")),
    };
    if fields.contains(RunFields::FONT) {
        out.font = face(&look.font);
    }
    if fields.contains(RunFields::EAST_ASIAN_FONT) {
        out.east_asian_font = face(&look.east_asian_font);
    }
    if fields.contains(RunFields::SIZE) {
        out.size = look.size + 1.0;
    }
    if fields.contains(RunFields::BOLD) {
        out.bold = !look.bold;
    }
    if fields.contains(RunFields::ITALIC) {
        out.italic = !look.italic;
    }
    if fields.contains(RunFields::UNDERLINE) {
        out.underline = match look.underline {
            Some(_) => None,
            None => Some(Underline {
                style: UnderlineStyle::Single,
                color: None,
            }),
        };
    }
    if fields.contains(RunFields::STRIKE) {
        out.strike = !look.strike;
    }
    if fields.contains(RunFields::DOUBLE_STRIKE) {
        out.double_strike = !look.double_strike;
    }
    if fields.contains(RunFields::COLOR) {
        out.color = match look.color {
            Some(_) => None,
            None => Some([1, 2, 3, 255]),
        };
    }
    if fields.contains(RunFields::HIGHLIGHT) {
        out.highlight = match look.highlight {
            Some(_) => None,
            None => Some([1, 2, 3, 255]),
        };
    }
    if fields.contains(RunFields::SHADING) {
        out.shading = match look.shading {
            Some(_) => None,
            None => Some([1, 2, 3, 255]),
        };
    }
    if fields.contains(RunFields::POSITION) {
        out.position = match look.position {
            VertAlign::Baseline => VertAlign::Superscript,
            _ => VertAlign::Baseline,
        };
    }
    if fields.contains(RunFields::CAPS) {
        out.caps = !look.caps;
    }
    if fields.contains(RunFields::SMALL_CAPS) {
        out.small_caps = !look.small_caps;
    }
    if fields.contains(RunFields::HIDDEN) {
        out.hidden = !look.hidden;
    }
    if fields.contains(RunFields::SPACING) {
        out.spacing = look.spacing + 1;
    }
    if fields.contains(RunFields::SCALE) {
        out.scale = look.scale + 1.0;
    }
    if fields.contains(RunFields::RAISE) {
        out.raise = look.raise + 1.0;
    }
    out
}

/// The `w:rPr` of a style with the fields in `flags` written from `new`
/// (where they differ from `old`; every one for a style made here); empty
/// where nothing is left.
fn rpr_for_style(
    w: &str,
    old_xml: Option<&str>,
    flags: RunFields,
    old: Option<&RunLook>,
    new: &RunLook,
) -> String {
    let src = match old {
        Some(old) => {
            let mut src = new.clone();
            RunFields::copy(flags, old, &mut src);
            src
        }
        None => unlike(new, flags),
    };
    // A character style name makes every value explicit: nothing is left
    // out for being the paragraph base's.
    let marker: Option<Arc<str>> = Some(Arc::from("-"));
    rpr_patch(w, old_xml, &src, &marker, new, &marker, new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_tab_is_set_in_place_or_added_in_order() {
        let xml = "<w:settings xmlns:w=\"u\"><w:zoom w:percent=\"100\"/><w:defaultTabStop w:val=\"720\"/><w:compat/></w:settings>";
        assert_eq!(
            settings_with_tab(xml, 360),
            "<w:settings xmlns:w=\"u\"><w:zoom w:percent=\"100\"/><w:defaultTabStop w:val=\"360\"/><w:compat/></w:settings>"
        );
        let without =
            "<w:settings xmlns:w=\"u\"><w:zoom w:percent=\"100\"/><w:compat/></w:settings>";
        assert_eq!(
            settings_with_tab(without, 360),
            "<w:settings xmlns:w=\"u\"><w:zoom w:percent=\"100\"/><w:defaultTabStop w:val=\"360\"/><w:compat/></w:settings>"
        );
    }
}
