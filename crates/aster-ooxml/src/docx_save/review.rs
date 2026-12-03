//! The parts that hold what reviewing adds to a document: the switch of
//! change tracking in `word/settings.xml`, and `word/comments.xml` with the
//! parts that hang off it.
//!
//! **Settings.** Only `w:trackRevisions` is spliced in or out, at its place
//! in the schema's sequence; every other byte of the part stays. A document
//! with no settings part gets a minimal one when tracking is turned on.
//!
//! **Comments.** A comment that was read and is as it was stays byte for byte;
//! one whose text changed is written again (its start tag, `w:pPr`, and the
//! reference mark `w:annotationRef` are kept, and the last paragraph keeps its
//! start tag with the `w14:paraId` the extension parts refer to), one that is
//! gone is cut out, and new ones go at the end. A document with none gets a
//! part, a relationship and a content type. Taking a comment away also takes
//! its entries out of `commentsExtended.xml`, `commentsIds.xml` and
//! `commentsExtensible.xml` (found by the `w14:paraId` of its last
//! paragraph), and the replies of a comment that went lose the link to it
//! (`w15:paraIdParent`), so that no entry names a paragraph that is not
//! there.
//!
//! **Threads.** A reply, or a thread marked resolved or open again, is
//! written as an entry of `word/commentsExtended.xml` (`w15:commentEx` with
//! `w15:paraIdParent` and `w15:done`) naming the last paragraph of the
//! comment by its `w14:paraId`. Comments that need an entry and have no
//! `w14:paraId` get one (a fresh, unused number; the start tag of that
//! paragraph is the only byte of the comment that changes, and the root of
//! `comments.xml` declares `w14` and lists it as ignorable if it did not).
//! Existing entries are edited in place (only the two attributes), missing
//! ones are appended, and a part is made (with its relationship and content
//! type) when a document has none. Entries in `commentsIds.xml` and
//! `commentsExtensible.xml` are not made for new comments, nor is a
//! `people.xml` entry: they are optional.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use aster_writer::{Comment, Document};

use super::{Rels, free_part};
use crate::error::Result;
use crate::package::{Package, Relationship};
use crate::xml_edit::{
    children, edit_children, escape, escape_attribute, find_all, inner, prefix_of,
    remove_attribute, set_attribute, text_of,
};

/// The value of the attribute whose local name is `local`, whatever its
/// prefix, and its full name.
fn attribute_named(xml: &str, local: &str) -> Option<(String, String)> {
    let (open, _) = inner(xml);
    let tag = &xml[..open];
    let bytes = tag.as_bytes();
    let mut i = 1;
    while i < bytes.len() && !bytes[i].is_ascii_whitespace() && !matches!(bytes[i], b'>' | b'/') {
        i += 1;
    }
    loop {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' {
            if matches!(bytes[i], b'>' | b'/') {
                return None;
            }
            i += 1;
        }
        let name = tag.get(start..i)?;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if bytes.get(i) != Some(&b'=') {
            return None;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let quote = *bytes.get(i).filter(|q| matches!(q, b'"' | b'\''))?;
        let from = i + 1;
        let to = from + tag.get(from..)?.find(quote as char)?;
        i = to + 1;
        if name.rsplit(':').next() == Some(local) {
            return Some((name.to_owned(), tag[from..to].to_owned()));
        }
    }
}

fn attribute(xml: &str, local: &str) -> Option<String> {
    attribute_named(xml, local).map(|(_, value)| value)
}

/// The element without the attribute whose local name is `local`.
fn without_attribute(xml: &str, local: &str) -> String {
    match attribute_named(xml, local) {
        Some((name, _)) => remove_attribute(xml, &name),
        None => xml.to_owned(),
    }
}

const DECL_XML: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const SETTINGS_CT: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml";
const COMMENTS_CT: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml";
const EXTENDED_CT: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.commentsExtended+xml";
const EXTENDED_REL: &str =
    "http://schemas.microsoft.com/office/2011/relationships/commentsExtended";
const W14_NS: &str = "http://schemas.microsoft.com/office/word/2010/wordml";
const W15_NS: &str = "http://schemas.microsoft.com/office/word/2012/wordml";
const MC_NS: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";

/// The children of `w:settings` that follow `w:trackRevisions` in the
/// schema's sequence.
pub(super) const AFTER_TRACK: &[&str] = &[
    "doNotTrackMoves",
    "doNotTrackFormatting",
    "documentProtection",
    "autoFormatOverride",
    "styleLockTheme",
    "styleLockQFSet",
    "defaultTabStop",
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

/// `settings` (the text of a settings part) with change tracking on or off.
pub fn settings_with(settings: &str, on: bool) -> String {
    let Some(root) = find_all(settings, "settings").into_iter().next() else {
        return settings.to_owned();
    };
    let element = &settings[root.start..root.end];
    let prefix = prefix_of(element);
    let insert = if on {
        format!("<{prefix}trackRevisions/>")
    } else {
        String::new()
    };
    let mut edited = edit_children(element, &["trackRevisions"], &insert, AFTER_TRACK);
    // A part that has nothing left in it is the empty element it may have
    // been.
    if !on && children(&edited).is_empty() {
        let (open, close) = inner(&edited);
        if open == close && edited[..open].ends_with('>') && !edited[..open].ends_with("/>") {
            let start = edited[..open].trim_end_matches('>').to_owned();
            edited = format!("{start}/>");
        }
    }
    format!(
        "{}{edited}{}",
        &settings[..root.start],
        &settings[root.end..]
    )
}

/// A settings part with nothing in it but change tracking.
fn new_settings() -> String {
    format!("{DECL_XML}<w:settings xmlns:w=\"{W_NS}\"><w:trackRevisions/></w:settings>")
}

/// What the save has to do about reviewing: parts replaced and added, and
/// content types to add.
pub struct Out<'a> {
    pub replaced: &'a mut HashMap<String, Vec<u8>>,
    pub added: &'a mut Vec<(String, Vec<u8>)>,
    pub types_edit: &'a mut Vec<String>,
}

pub fn write(
    package: &mut Package,
    relationships: &[Relationship],
    original: &Document,
    document: &Document,
    rels: &mut Rels,
    out: Out<'_>,
) -> Result<()> {
    let related = |kind: &str| {
        relationships
            .iter()
            .find(|r| r.kind == kind)
            .and_then(|r| r.target.clone())
    };
    if original.settings.track_changes != document.settings.track_changes {
        let on = document.settings.track_changes;
        match related("settings").filter(|name| package.has(name)) {
            Some(name) => {
                let bytes = package.read(&name)?;
                let (bom, text) = text_of(&bytes);
                let new = settings_with(&text, on);
                if new != text {
                    out.replaced
                        .insert(name.to_ascii_lowercase(), [bom, new.into_bytes()].concat());
                }
            }
            None if on => {
                let name = free_part(package, "word/settings", "xml");
                let target = name.rsplit('/').next().unwrap_or("settings.xml");
                rels.add("settings", target, false);
                out.added.push((name.clone(), new_settings().into_bytes()));
                out.types_edit.push(format!(
                    "<Override PartName=\"/{}\" ContentType=\"{SETTINGS_CT}\"/>",
                    escape_attribute(&name)
                ));
            }
            None => {}
        }
    }
    comments(package, relationships, original, document, rels, out)
}

/// What happened to the comments since reading, by id.
struct Changes<'a> {
    removed: Vec<i64>,
    changed: Vec<&'a Arc<Comment>>,
    added: Vec<&'a Arc<Comment>>,
}

fn changes<'a>(original: &Document, document: &'a Document) -> Changes<'a> {
    let mut out = Changes {
        removed: Vec::new(),
        changed: Vec::new(),
        added: Vec::new(),
    };
    for old in &original.comments {
        match document.comments.iter().find(|c| c.id == old.id) {
            None => out.removed.push(old.id),
            Some(now) if !Arc::ptr_eq(now, old) && **now != **old => out.changed.push(now),
            Some(_) => {}
        }
    }
    for now in &document.comments {
        if !original.comments.iter().any(|c| c.id == now.id) {
            out.added.push(now);
        }
    }
    out
}

fn comments(
    package: &mut Package,
    relationships: &[Relationship],
    original: &Document,
    document: &Document,
    rels: &mut Rels,
    mut out: Out<'_>,
) -> Result<()> {
    let todo = changes(original, document);
    let wanted = entry_ids(original, document);
    if todo.removed.is_empty()
        && todo.changed.is_empty()
        && todo.added.is_empty()
        && wanted.is_empty()
    {
        return Ok(());
    }
    let find = |kind: &str| {
        relationships
            .iter()
            .find(|r| r.kind == kind)
            .and_then(|r| r.target.clone())
    };
    let existing = find("comments").filter(|name| package.has(name));
    let mut ids = ParaIds::default();
    if !wanted.is_empty() {
        ids = ParaIds::scan(package)?;
    }
    // The `w14:paraId` of the last paragraph of each comment that has one
    // (or was given one here), by comment id.
    let mut para_of: HashMap<i64, String> = HashMap::new();
    let Some(name) = existing else {
        // No part: one with the new comments.
        if todo.added.is_empty() {
            return Ok(());
        }
        let name = free_part(package, "word/comments", "xml");
        let target = name.rsplit('/').next().unwrap_or("comments.xml");
        rels.add("comments", target, false);
        let mut body = String::new();
        for c in &todo.added {
            let para = wanted.contains(&c.id).then(|| ids.fresh());
            if let Some(para) = &para {
                para_of.insert(c.id, para.clone());
            }
            body.push_str(&new_comment(&document.styles, c, "w:", para.as_deref()));
        }
        let mut part = format!("{DECL_XML}<w:comments xmlns:w=\"{W_NS}\">{body}</w:comments>");
        if !para_of.is_empty() {
            part = declare_w14(&part);
        }
        out.added.push((name.clone(), part.into_bytes()));
        out.types_edit.push(format!(
            "<Override PartName=\"/{}\" ContentType=\"{COMMENTS_CT}\"/>",
            escape_attribute(&name)
        ));
        write_entries(package, &find, document, &wanted, &para_of, rels, &mut out)?;
        return Ok(());
    };
    let bytes = package.read(&name)?;
    let (bom, text) = text_of(&bytes);
    let w = {
        let root = find_all(&text, "comments").into_iter().next();
        root.map_or_else(|| "w:".to_owned(), |r| prefix_of(&text[r.start..r.end]))
    };
    let mut paragraph_ids: HashSet<String> = HashSet::new();
    let mut new_text = text.clone();
    let mut gave_ids = false;
    // The ids first, in the order of the part, so that they run with it.
    let mut spans = find_all(&text, "comment");
    let mut fresh: HashMap<i64, String> = HashMap::new();
    for span in &spans {
        let element = &text[span.start..span.end];
        let Some(id) = attribute(element, "id").and_then(|id| id.trim().parse::<i64>().ok()) else {
            continue;
        };
        if todo.removed.contains(&id) {
            continue;
        }
        match last_paragraph_id(element) {
            Some(para) => {
                para_of.insert(id, para);
            }
            None if wanted.contains(&id) => {
                fresh.insert(id, ids.fresh());
            }
            None => {}
        }
    }
    // From the end, so that the ranges stay good.
    spans.sort_by_key(|s| std::cmp::Reverse(s.start));
    for span in spans {
        let element = &text[span.start..span.end];
        let Some(id) = attribute(element, "id").and_then(|id| id.trim().parse::<i64>().ok()) else {
            continue;
        };
        if todo.removed.contains(&id) {
            paragraph_ids.extend(last_paragraph_id(element));
            new_text.replace_range(span.start..span.end, "");
            continue;
        }
        let mut edited = todo
            .changed
            .iter()
            .find(|c| c.id == id)
            .map(|now| rewritten(element, now, &w));
        if let Some(para) = fresh.get(&id) {
            edited = Some(with_para_id(edited.as_deref().unwrap_or(element), para));
            para_of.insert(id, para.clone());
            gave_ids = true;
        }
        if let Some(edited) = edited {
            new_text.replace_range(span.start..span.end, &edited);
        }
    }
    if !todo.added.is_empty() {
        let mut items = String::new();
        for c in &todo.added {
            let para = wanted.contains(&c.id).then(|| ids.fresh());
            if let Some(para) = &para {
                para_of.insert(c.id, para.clone());
                gave_ids = true;
            }
            items.push_str(&new_comment(&document.styles, c, &w, para.as_deref()));
        }
        // The root may be an empty element (`<w:comments/>`), which is
        // opened up.
        match find_all(&new_text, "comments").into_iter().next() {
            Some(root) => {
                let edited = edit_children(&new_text[root.start..root.end], &[], &items, &[]);
                new_text.replace_range(root.start..root.end, &edited);
            }
            None => {
                let at = new_text.rfind("</").unwrap_or(new_text.len());
                new_text.insert_str(at, &items);
            }
        }
    }
    if gave_ids {
        new_text = declare_w14(&new_text);
    }
    if new_text != text {
        out.replaced.insert(
            name.to_ascii_lowercase(),
            [bom, new_text.into_bytes()].concat(),
        );
    }
    write_entries(package, &find, document, &wanted, &para_of, rels, &mut out)?;
    if !paragraph_ids.is_empty() {
        drop_entries(package, &find, &paragraph_ids, out.replaced)?;
    }
    Ok(())
}

/// The comments that need an entry in `commentsExtended.xml`: those whose
/// thread data (the first comment of their thread, resolved or not) is not
/// what the file said, and the first comment of each of their threads.
fn entry_ids(original: &Document, document: &Document) -> Vec<i64> {
    let meta = |doc: &Document, id: i64| (doc.comment_parent(id), doc.comment_resolved(id));
    let mut ids: Vec<i64> = document
        .comments
        .iter()
        .map(|c| c.id)
        .filter(|&id| match original.comment(id) {
            Some(_) => meta(original, id) != meta(document, id),
            None => meta(document, id) != (None, false),
        })
        .collect();
    for id in ids.clone() {
        let root = document.thread_root(id);
        if !ids.contains(&root) {
            ids.push(root);
        }
    }
    ids
}

/// The `w14:paraId`s in use in the package, and a way to make unused ones.
#[derive(Default)]
struct ParaIds {
    used: HashSet<String>,
    next: u32,
}

impl ParaIds {
    fn scan(package: &mut Package) -> Result<Self> {
        let mut used = HashSet::new();
        for name in package.part_names() {
            let lower = name.to_ascii_lowercase();
            if !lower.starts_with("word/") || !lower.ends_with(".xml") {
                continue;
            }
            let bytes = package.read(&name)?;
            let (_, text) = text_of(&bytes);
            for key in ["paraId=\"", "paraIdParent=\""] {
                let mut rest = text.as_str();
                while let Some(at) = rest.find(key) {
                    rest = &rest[at + key.len()..];
                    if let Some(end) = rest.find('"') {
                        used.insert(rest[..end].to_ascii_uppercase());
                    }
                }
            }
        }
        Ok(ParaIds {
            used,
            next: 0x1000_0000,
        })
    }

    /// An id not used so far (eight hexadecimal digits, below 0x80000000).
    fn fresh(&mut self) -> String {
        loop {
            let id = format!("{:08X}", self.next);
            self.next += 1;
            if self.used.insert(id.clone()) {
                return id;
            }
        }
    }
}

/// The comment element with the `w14:paraId` on its last paragraph.
fn with_para_id(element: &str, para: &str) -> String {
    let Some(last) = children(element).into_iter().rfind(|c| c.name == "p") else {
        return element.to_owned();
    };
    let paragraph = set_attribute(&element[last.start..last.end], "w14:paraId", para);
    format!(
        "{}{paragraph}{}",
        &element[..last.start],
        &element[last.end..]
    )
}

/// The part with `w14` declared on its root, and listed as ignorable.
fn declare_w14(xml: &str) -> String {
    let Some(root) = find_all(xml, "comments").into_iter().next() else {
        return xml.to_owned();
    };
    let element = &xml[root.start..root.end];
    let Some(end) = element.find('>').map(|i| i + 1) else {
        return xml.to_owned();
    };
    let tag = &element[..end];
    let (head, tail) = match tag.strip_suffix("/>") {
        Some(head) => (head, "/>"),
        None => (&tag[..tag.len() - 1], ">"),
    };
    let mut head = head.to_owned();
    if !head.contains("xmlns:w14=") {
        head.push_str(&format!(" xmlns:w14=\"{W14_NS}\""));
    }
    match attribute_named(tag, "Ignorable") {
        Some((name, value)) => {
            if !value.split_whitespace().any(|v| v == "w14") {
                head = head.replacen(
                    &format!("{name}=\"{value}\""),
                    &format!("{name}=\"{value} w14\""),
                    1,
                );
            }
        }
        None => {
            if !head.contains("xmlns:mc=") {
                head.push_str(&format!(" xmlns:mc=\"{MC_NS}\""));
            }
            head.push_str(" mc:Ignorable=\"w14\"");
        }
    }
    format!(
        "{}{head}{tail}{}{}",
        &xml[..root.start],
        &element[end..],
        &xml[root.end..]
    )
}

/// What `commentsExtended.xml` says about one comment.
struct Entry {
    para: String,
    parent: Option<String>,
    done: bool,
}

/// Write the entries of the threads that changed into
/// `word/commentsExtended.xml`: edit the ones there, append the missing
/// ones, make the part when a document has none and needs one.
fn write_entries(
    package: &mut Package,
    find: &dyn Fn(&str) -> Option<String>,
    document: &Document,
    wanted: &[i64],
    para_of: &HashMap<i64, String>,
    rels: &mut Rels,
    out: &mut Out<'_>,
) -> Result<()> {
    let entries: Vec<Entry> = wanted
        .iter()
        .filter_map(|&id| {
            Some(Entry {
                para: para_of.get(&id)?.clone(),
                parent: document
                    .comment_parent(id)
                    .and_then(|p| para_of.get(&p).cloned()),
                done: document.comment_resolved(id),
            })
        })
        .collect();
    if entries.is_empty() {
        return Ok(());
    }
    let Some(name) = find("commentsExtended").filter(|n| package.has(n)) else {
        // A part is made only for what a reader would not assume anyway.
        let entries: Vec<&Entry> = entries
            .iter()
            .filter(|e| e.parent.is_some() || e.done)
            .collect();
        if entries.is_empty() {
            return Ok(());
        }
        let items: String = entries.iter().map(|e| entry_xml("w15:", e)).collect();
        let name = free_part(package, "word/commentsExtended", "xml");
        let target = name.rsplit('/').next().unwrap_or("commentsExtended.xml");
        rels.add_typed(EXTENDED_REL, target, false);
        let part =
            format!("{DECL_XML}<w15:commentsEx xmlns:w15=\"{W15_NS}\">{items}</w15:commentsEx>");
        out.added.push((name.clone(), part.into_bytes()));
        out.types_edit.push(format!(
            "<Override PartName=\"/{}\" ContentType=\"{EXTENDED_CT}\"/>",
            escape_attribute(&name)
        ));
        return Ok(());
    };
    let bytes = current(package, out.replaced, &name)?;
    let (bom, text) = text_of(&bytes);
    let prefix = find_all(&text, "commentsEx")
        .into_iter()
        .next()
        .map_or_else(|| "w15:".to_owned(), |r| prefix_of(&text[r.start..r.end]));
    let mut new_text = text.clone();
    let mut missing = String::new();
    let mut spans = find_all(&text, "commentEx");
    spans.sort_by_key(|s| std::cmp::Reverse(s.start));
    let mut seen: HashSet<&str> = HashSet::new();
    for span in &spans {
        if let Some(para) = attribute(&text[span.start..span.end], "paraId")
            && let Some(e) = entries.iter().find(|e| e.para == para)
        {
            seen.insert(&e.para);
            let item = &text[span.start..span.end];
            let was_done =
                attribute(item, "done").is_some_and(|d| matches!(d.trim(), "1" | "true" | "on"));
            if attribute(item, "paraIdParent") == e.parent && was_done == e.done {
                continue;
            }
            let mut edited = without_attribute(&without_attribute(item, "paraIdParent"), "done");
            if let Some(parent) = &e.parent {
                edited = set_attribute(&edited, &format!("{prefix}paraIdParent"), parent);
            }
            edited = set_attribute(
                &edited,
                &format!("{prefix}done"),
                if e.done { "1" } else { "0" },
            );
            new_text.replace_range(span.start..span.end, &edited);
        }
    }
    for e in &entries {
        if !seen.contains(e.para.as_str()) && (e.parent.is_some() || e.done || !spans.is_empty()) {
            missing.push_str(&entry_xml(&prefix, e));
        }
    }
    if !missing.is_empty() {
        match find_all(&new_text, "commentsEx").into_iter().next() {
            Some(root) => {
                let edited = edit_children(&new_text[root.start..root.end], &[], &missing, &[]);
                new_text.replace_range(root.start..root.end, &edited);
            }
            None => {
                let at = new_text.rfind("</").unwrap_or(new_text.len());
                new_text.insert_str(at, &missing);
            }
        }
    }
    if new_text != text {
        out.replaced.insert(
            name.to_ascii_lowercase(),
            [bom, new_text.into_bytes()].concat(),
        );
    }
    Ok(())
}

fn entry_xml(prefix: &str, entry: &Entry) -> String {
    let parent = entry
        .parent
        .as_ref()
        .map(|p| format!(" {prefix}paraIdParent=\"{p}\""))
        .unwrap_or_default();
    format!(
        "<{prefix}commentEx {prefix}paraId=\"{}\"{parent} {prefix}done=\"{}\"/>",
        entry.para,
        if entry.done { 1 } else { 0 }
    )
}

/// The bytes of a part as the save has them so far.
fn current(
    package: &mut Package,
    replaced: &HashMap<String, Vec<u8>>,
    name: &str,
) -> Result<Vec<u8>> {
    match replaced.get(&name.to_ascii_lowercase()) {
        Some(bytes) => Ok(bytes.clone()),
        None => package.read(name),
    }
}

/// The `w14:paraId` of the last paragraph of a comment element.
fn last_paragraph_id(element: &str) -> Option<String> {
    let last = children(element).into_iter().rfind(|c| c.name == "p")?;
    attribute(&element[last.start..last.end], "paraId")
}

/// What to do with an entry of an extension part: its new text, or none to
/// keep it.
type Fix<'a> = &'a dyn Fn(&str) -> Option<String>;

/// The entries of the parts that hang off the comments for comments that
/// are gone: removed, and the replies' link to them removed.
fn drop_entries(
    package: &mut Package,
    find: &dyn Fn(&str) -> Option<String>,
    gone: &HashSet<String>,
    replaced: &mut HashMap<String, Vec<u8>>,
) -> Result<()> {
    // Which durable ids go: found in `commentsIds` first.
    let mut durable: HashSet<String> = HashSet::new();
    if let Some(name) = find("commentsIds").filter(|n| package.has(n)) {
        let bytes = current(package, replaced, &name)?;
        let (_, text) = text_of(&bytes);
        for span in find_all(&text, "commentId") {
            let item = &text[span.start..span.end];
            if attribute(item, "paraId").is_some_and(|id| gone.contains(&id))
                && let Some(d) = attribute(item, "durableId")
            {
                durable.insert(d);
            }
        }
    }
    let parts: [(&str, &str, Fix<'_>); 3] = [
        ("commentsExtended", "commentEx", &|item| {
            if attribute(item, "paraId").is_some_and(|id| gone.contains(&id)) {
                return Some(String::new());
            }
            if attribute(item, "paraIdParent").is_some_and(|id| gone.contains(&id)) {
                return Some(without_attribute(item, "paraIdParent"));
            }
            None
        }),
        ("commentsIds", "commentId", &|item| {
            attribute(item, "paraId")
                .is_some_and(|id| gone.contains(&id))
                .then(String::new)
        }),
        ("commentsExtensible", "commentExtensible", &|item| {
            attribute(item, "durableId")
                .is_some_and(|id| durable.contains(&id))
                .then(String::new)
        }),
    ];
    for (kind, element, fix) in parts {
        let Some(name) = find(kind).filter(|n| package.has(n)) else {
            continue;
        };
        let bytes = current(package, replaced, &name)?;
        let (bom, text) = text_of(&bytes);
        let mut new = text.clone();
        let mut spans = find_all(&text, element);
        spans.sort_by_key(|s| std::cmp::Reverse(s.start));
        for span in spans {
            let item = &text[span.start..span.end];
            if let Some(replacement) = fix(item) {
                new.replace_range(span.start..span.end, &replacement);
            }
        }
        if new != text {
            replaced.insert(name.to_ascii_lowercase(), [bom, new.into_bytes()].concat());
        }
    }
    Ok(())
}

/// The run with the reference mark a comment's first paragraph starts with.
fn made_reference(styles: &aster_writer::StyleSheet, w: &str) -> String {
    let style = if styles.get("CommentReference").is_some() {
        format!("<{w}rPr><{w}rStyle {w}val=\"CommentReference\"/></{w}rPr>")
    } else {
        String::new()
    };
    format!("<{w}r>{style}<{w}annotationRef/></{w}r>")
}

/// A comment made here: its element.
fn new_comment(
    styles: &aster_writer::StyleSheet,
    comment: &Comment,
    w: &str,
    para: Option<&str>,
) -> String {
    let mut out = format!(
        "<{w}comment {w}id=\"{}\" {w}author=\"{}\"",
        comment.id,
        escape_attribute(&comment.author)
    );
    if let Some(date) = &comment.date {
        out.push_str(&format!(" {w}date=\"{}\"", escape_attribute(date)));
    }
    out.push_str(&format!(
        " {w}initials=\"{}\">",
        escape_attribute(&comment.initials)
    ));
    let ppr = if styles.get("CommentText").is_some() {
        format!("<{w}pPr><{w}pStyle {w}val=\"CommentText\"/></{w}pPr>")
    } else {
        String::new()
    };
    let count = comment.paragraphs.len().max(1);
    for k in 0..count {
        let text = comment.paragraphs.get(k).map_or("", String::as_str);
        let reference = if k == 0 {
            made_reference(styles, w)
        } else {
            String::new()
        };
        let id = match para {
            Some(para) if k + 1 == count => format!(" w14:paraId=\"{para}\""),
            _ => String::new(),
        };
        out.push_str(&format!(
            "<{w}p{id}>{ppr}{reference}{}</{w}p>",
            text_run(w, text)
        ));
    }
    out.push_str(&format!("</{w}comment>"));
    out
}

fn text_run(w: &str, text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    format!(
        "<{w}r><{w}t xml:space=\"preserve\">{}</{w}t></{w}r>",
        escape(text)
    )
}

/// A comment element read from the file, with the text of `now`: its start
/// tag stays; each paragraph keeps its properties and the first its
/// reference mark; the last paragraph keeps the start tag of the old last
/// one (the `w14:paraId` the extension parts name), the others that of the
/// old paragraph in their place if there is one.
fn rewritten(element: &str, now: &Comment, w: &str) -> String {
    let (open, close) = inner(element);
    let old: Vec<&str> = children(element)
        .into_iter()
        .filter(|c| c.name == "p")
        .map(|c| &element[c.start..c.end])
        .collect();
    let reference = old
        .first()
        .and_then(|p| {
            children(p)
                .into_iter()
                .find(|c| c.name == "r" && p[c.start..c.end].contains("annotationRef"))
                .map(|c| p[c.start..c.end].to_owned())
        })
        .unwrap_or_default();
    let mut out = element[..open].to_owned();
    let count = now.paragraphs.len().max(1);
    for k in 0..count {
        let text = now.paragraphs.get(k).map_or("", String::as_str);
        let source = if k + 1 == count {
            old.last().copied()
        } else if k + 1 < old.len() {
            old.get(k).copied()
        } else {
            None
        };
        let (start, props) = match source {
            Some(p) => {
                let (p_open, _) = inner(p);
                let ppr = children(p)
                    .into_iter()
                    .find(|c| c.name == "pPr")
                    .map(|c| p[c.start..c.end].to_owned());
                (p[..p_open].to_owned(), ppr.unwrap_or_default())
            }
            None => (format!("<{w}p>"), String::new()),
        };
        let mark = if k == 0 { reference.as_str() } else { "" };
        out.push_str(&format!("{start}{props}{mark}{}</{w}p>", text_run(w, text)));
    }
    out.push_str(&element[close..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracking_is_spliced_into_the_settings_and_out_again() {
        let xml = "<?xml version=\"1.0\"?>\n<w:settings xmlns:w=\"u\"><w:zoom w:percent=\"100\"/><w:defaultTabStop w:val=\"720\"/><w:compat/></w:settings>";
        let on = settings_with(xml, true);
        assert_eq!(
            on,
            "<?xml version=\"1.0\"?>\n<w:settings xmlns:w=\"u\"><w:zoom w:percent=\"100\"/><w:trackRevisions/><w:defaultTabStop w:val=\"720\"/><w:compat/></w:settings>"
        );
        assert_eq!(settings_with(&on, false), xml);
        // Nothing after it: at the end. An old element with a value goes.
        let short =
            "<w:settings xmlns:w=\"u\"><w:zoom/><w:trackRevisions w:val=\"0\"/></w:settings>";
        assert_eq!(
            settings_with(short, true),
            "<w:settings xmlns:w=\"u\"><w:zoom/><w:trackRevisions/></w:settings>"
        );
        // An empty root is opened.
        assert_eq!(
            settings_with("<w:settings xmlns:w=\"u\"/>", true),
            "<w:settings xmlns:w=\"u\"><w:trackRevisions/></w:settings>"
        );
        assert_eq!(
            settings_with("<w:settings xmlns:w=\"u\"/>", false),
            "<w:settings xmlns:w=\"u\"/>"
        );
    }
}
