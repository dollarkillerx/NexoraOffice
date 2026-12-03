//! Saving headers, footers, footnotes and endnotes.
//!
//! They are spliced the way the body is: a story that is as it was read is
//! not written at all (its part stays byte for byte, compressed bytes and
//! all); one that changed is read again, and its blocks are copied, changed
//! or written where they now are, with the bytes between them as they were.
//! Each part has its own relationships (a link or a picture in a header is
//! related from the header's part), its own saver, and shares what must be
//! unique over the package (part names, picture ids) with the others.
//!
//! **Made since reading.**
//! - A header or footer with no part gets one (`word/headerN.xml`,
//!   `word/footerN.xml`), a relationship from the main part, a content-type
//!   override, and a `headerReference` or `footerReference` as the first
//!   child of the `sectPr` of the section that introduces it (the later
//!   sections that show it have none: the file format makes them follow the
//!   one before). Only that element is put into the `sectPr`; the rest of
//!   its bytes stay.
//! - New footnotes are added to the footnotes part, as `w:footnote` elements
//!   after the others; footnotes that are gone are dropped, element and all.
//!   A file with no footnotes part gets one, with the separator and the
//!   continuation separator Word looks for, a relationship and a content
//!   type. (`settings.xml` is left as it is: it does not list them.)
//!
//! A note's own mark (the number at its start) is written as `footnoteRef`
//! or `endnoteRef`, and a page-number field as a simple field with its last
//! result.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use aster_writer::edit::same_blocks;
use aster_writer::{Block, Document, MarginalKind, MarginalSlot, Note, Section, Story};

use super::{
    Carried, Media, Saver, add_namespace, collect_media, escape_attribute, is_element, prefix_for,
    root_tag, section_key,
};
use crate::error::{Error, Result};
use crate::package::{Package, rels_name};
use crate::xml_edit::{
    attribute, children, edit_children, find_all, inner, qualified_name, set_attribute,
};

const DECL: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const CT: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";

/// The children of `w:settings` that come after `footnotePr` in the schema's
/// order (the first is `endnotePr`).
const SETTINGS_AFTER_FOOTNOTES: [&str; 19] = [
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

const SLOTS: [MarginalSlot; 3] = [
    MarginalSlot::Default,
    MarginalSlot::First,
    MarginalSlot::Even,
];

fn slot_name(slot: MarginalSlot) -> &'static str {
    match slot {
        MarginalSlot::Default => "default",
        MarginalSlot::First => "first",
        MarginalSlot::Even => "even",
    }
}

/// A header or footer part to make.
pub(super) struct NewPart {
    marginal: usize,
    name: String,
    kind: MarginalKind,
}

/// What a save adds to the package for stories.
pub(super) struct Plan {
    parts: Vec<NewPart>,
    /// The name of the footnotes part to make, if the file has none.
    footnotes: Option<String>,
    /// The same for the endnotes.
    endnotes: Option<String>,
}

/// A name for a part in `dir` starting `stem`, not taken (case does not
/// matter); it is taken now.
fn free_name(taken: &mut HashSet<String>, dir: &str, stem: &str, number_first: bool) -> String {
    let make = |n: usize| {
        if n == 0 && !number_first {
            format!("{dir}{stem}.xml")
        } else {
            format!("{dir}{stem}{}.xml", n.max(1))
        }
    };
    let mut n = usize::from(number_first);
    loop {
        let name = make(n);
        if taken.insert(name.to_ascii_lowercase()) {
            return name;
        }
        n += 1;
    }
}

/// Decide the new parts and give the relationships and section references
/// they need. Called before the main part is written.
pub(super) fn plan(
    main: &str,
    original: &Document,
    document: &Document,
    saver: &mut Saver<'_>,
) -> Plan {
    let dir = main
        .rsplit_once('/')
        .map_or(String::new(), |(dir, _)| format!("{dir}/"));
    let sections = document.sections();
    let mut kinds: HashMap<usize, MarginalKind> = HashMap::new();
    for (_, section) in &sections {
        for slot in SLOTS {
            if let Some(i) = section.headers.get(slot) {
                kinds.entry(i).or_insert(MarginalKind::Header);
            }
            if let Some(i) = section.footers.get(slot) {
                kinds.entry(i).or_insert(MarginalKind::Footer);
            }
        }
    }
    let mut parts = Vec::new();
    let mut rids: HashMap<usize, String> = HashMap::new();
    for (i, story) in document.marginals.iter().enumerate() {
        if story.part.is_some() {
            continue;
        }
        let Some(&kind) = kinds.get(&i) else {
            continue;
        };
        let (stem, rel) = match kind {
            MarginalKind::Header => ("header", "header"),
            MarginalKind::Footer => ("footer", "footer"),
        };
        let name = free_name(&mut saver.media.taken, &dir, stem, true);
        let target = name.rsplit('/').next().unwrap_or(&name).to_owned();
        rids.insert(i, saver.rels.add(rel, &target, false));
        parts.push(NewPart {
            marginal: i,
            name,
            kind,
        });
    }
    for (i, rid) in &rids {
        saver.marginal_rids.insert(*i, rid.clone());
    }
    // What a section's `sectPr` names is made to say what the model shows. A
    // reference goes into a section that shows a story its predecessor does
    // not and whose own bytes name none for that place: the later sections
    // that show the same story follow the one before. That is also what keeps
    // a section's headers when the section before it, which named them, is
    // gone. A reference the model no longer has (a section linked to the one
    // before, a header removed, a story that is gone) is taken out, and one
    // that names another story than the section shows is made to name it. A
    // reference that names a story the model still shows in the section is
    // left as it is, and so is one that leads nowhere (the reader never saw
    // it, the model says nothing about it).
    let (w, r) = (saver.w.clone(), saver.r.clone());
    let by_rid: HashMap<String, usize> = saver
        .marginal_rids
        .iter()
        .map(|(i, rid)| (rid.clone(), *i))
        .collect();
    for (n, (_, section)) in sections.iter().enumerate() {
        let bytes = section
            .source
            .as_ref()
            .and_then(|range| saver.text.get(range.clone()))
            .filter(|b| is_element(b, "sectPr"));
        let mut xml = String::new();
        let mut changes: Vec<RefChange> = Vec::new();
        for (kind, slots) in [
            (MarginalKind::Header, &section.headers),
            (MarginalKind::Footer, &section.footers),
        ] {
            let element = match kind {
                MarginalKind::Header => "headerReference",
                MarginalKind::Footer => "footerReference",
            };
            for slot in SLOTS {
                let index = slots.get(slot);
                let before = n.checked_sub(1).and_then(|p| {
                    let (_, earlier): &(usize, &std::sync::Arc<Section>) = &sections[p];
                    match kind {
                        MarginalKind::Header => earlier.headers.get(slot),
                        MarginalKind::Footer => earlier.footers.get(slot),
                    }
                });
                let own = index.filter(|i| before != Some(*i));
                let wanted = own.and_then(|i| saver.marginal_rids.get(&i).cloned());
                let named = bytes.and_then(|b| named_reference(b, &w, &r, element, slot));
                let Some(old) = named else {
                    if let Some(rid) = wanted {
                        xml.push_str(&format!(
                            "<{w}{element} {w}type=\"{}\" {r}id=\"{rid}\"/>",
                            slot_name(slot)
                        ));
                    }
                    continue;
                };
                let shown = by_rid.get(&old).copied();
                if shown.is_some() && shown == index {
                    continue;
                }
                match wanted {
                    Some(rid) => changes.push(RefChange::Set { element, slot, rid }),
                    None if shown.is_some() || saver.dropped_rids.contains(&old) => {
                        changes.push(RefChange::Remove { element, slot });
                    }
                    None => {}
                }
            }
        }
        let key = section_key(section);
        if !xml.is_empty() {
            saver.new_refs.insert(key, xml);
        }
        if !changes.is_empty() {
            saver.ref_changes.insert(key, changes);
        }
    }
    for rid in saver.dropped_rids.clone() {
        saver.rels.remove(&rid);
    }
    let note_part =
        |saver: &mut Saver<'_>, part: Option<&str>, any: bool, stem: &str, rel: &str| {
            (part.is_none() && any).then(|| {
                let name = free_name(&mut saver.media.taken, &dir, stem, false);
                let target = name.rsplit('/').next().unwrap_or(&name).to_owned();
                saver.rels.add(rel, &target, false);
                name
            })
        };
    let footnotes = note_part(
        saver,
        original.footnotes.part.as_deref(),
        !document.footnotes.notes.is_empty(),
        "footnotes",
        "footnotes",
    );
    let endnotes = note_part(
        saver,
        original.endnotes.part.as_deref(),
        !document.endnotes.notes.is_empty(),
        "endnotes",
        "endnotes",
    );
    Plan {
        parts,
        footnotes,
        endnotes,
    }
}

/// What the references of a `sectPr` that was read need besides new ones.
pub(super) enum RefChange {
    /// Take the reference of the slot out.
    Remove {
        element: &'static str,
        slot: MarginalSlot,
    },
    /// Make the reference of the slot name another part.
    Set {
        element: &'static str,
        slot: MarginalSlot,
        rid: String,
    },
}

/// The slot a reference element of the `sectPr` is for (any type but `first`
/// and `even` is the default one, as the reader takes it).
fn slot_of_reference(element: &str, w: &str) -> MarginalSlot {
    match attribute(element, &format!("{w}type")).as_deref() {
        Some("first") => MarginalSlot::First,
        Some("even") => MarginalSlot::Even,
        _ => MarginalSlot::Default,
    }
}

/// The relationship id the `sectPr` `bytes` names for the slot, if it has a
/// reference element for it.
fn named_reference(
    bytes: &str,
    w: &str,
    r: &str,
    element: &str,
    slot: MarginalSlot,
) -> Option<String> {
    children(bytes).iter().find_map(|c| {
        let text = &bytes[c.start..c.end];
        (c.name == element && slot_of_reference(text, w) == slot)
            .then(|| attribute(text, &format!("{r}id")).unwrap_or_default())
    })
}

/// The `sectPr` `xml` with the changes made to its header and footer
/// references. Everything else stays as it is.
pub(super) fn with_reference_changes(xml: &str, w: &str, r: &str, changes: &[RefChange]) -> String {
    let mut out = String::new();
    let mut at = 0;
    for c in children(xml) {
        let wanted = changes.iter().find(|change| {
            let (element, slot) = match change {
                RefChange::Remove { element, slot } | RefChange::Set { element, slot, .. } => {
                    (*element, *slot)
                }
            };
            c.name == element && slot_of_reference(&xml[c.start..c.end], w) == slot
        });
        let Some(change) = wanted else {
            continue;
        };
        out.push_str(&xml[at..c.start]);
        at = c.end;
        if let RefChange::Set { rid, .. } = change {
            out.push_str(&set_attribute(&xml[c.start..c.end], &format!("{r}id"), rid));
        }
    }
    out.push_str(&xml[at..]);
    out
}

/// Put `refs` into the `sectPr` element `xml` as its first children.
pub(super) fn with_references(xml: &str, refs: &str) -> String {
    let (open, _) = inner(xml);
    if xml[..open].ends_with("/>") {
        let qname = qualified_name(xml).to_owned();
        let start = xml[..open - 2].trim_end();
        return format!("{start}>{refs}</{qname}>");
    }
    // After the references there are, so that headers and footers keep the
    // order in which a reader finds them; before everything else.
    let at = children(xml)
        .iter()
        .filter(|c| matches!(c.name.as_str(), "headerReference" | "footerReference"))
        .map(|c| c.end)
        .max()
        .unwrap_or(open);
    format!("{}{refs}{}", &xml[..at], &xml[at..])
}

/// The original headers and footers whose parts the document no longer has,
/// by the name of the part.
pub(super) fn dropped_marginals<'a>(original: &'a Document, document: &Document) -> Vec<&'a str> {
    original
        .marginals
        .iter()
        .filter_map(|o| o.part.as_deref())
        .filter(|part| {
            !document
                .marginals
                .iter()
                .any(|m| m.part.as_deref() == Some(*part))
        })
        .collect()
}

/// The relationship kinds of parts only the part that has them needs: a
/// picture, a chart, the parts a diagram is made of, an embedded object, and
/// what belongs to a chart (its workbook, its drawing, its theme override,
/// style and colours).
const OWNED_KINDS: &[&str] = &[
    "image",
    "chart",
    "chartEx",
    "chartUserShapes",
    "userShapes",
    "themeOverride",
    "package",
    "oleObject",
    "diagramData",
    "diagramLayout",
    "diagramQuickStyle",
    "diagramColors",
    "diagramDrawing",
    "chartStyle",
    "chartColorStyle",
    "audio",
    "video",
    "media",
];

/// The parts `name` has relationships to that only it can need (see
/// [`OWNED_KINDS`]), by lower-cased name, where the package has them.
fn owned_by(package: &mut Package, name: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for rel in package.relationships(name)? {
        if OWNED_KINDS.contains(&rel.kind.as_str())
            && let Some(target) = rel.target
            && package.has(&target)
        {
            out.push(target.to_ascii_lowercase());
        }
    }
    Ok(out)
}

/// The parts a save leaves out: the parts of headers and footers that are
/// gone, their relationships parts, and every part that only they (or parts
/// that only they led to) used: pictures, charts with their workbooks and
/// drawings, the parts of diagrams, embedded objects, each with its
/// relationships part. A part another part that stays still relates to
/// stays, with everything that part leads to. Names as the package has them.
pub(super) fn removed_parts(
    package: &mut Package,
    original: &Document,
    document: &Document,
) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    // What the gone parts lead to, and what that leads to: candidates.
    let mut candidates: HashSet<String> = HashSet::new();
    let mut leads: HashMap<String, Vec<String>> = HashMap::new();
    for part in dropped_marginals(original, document) {
        if !package.has(part) {
            continue;
        }
        out.push(part.to_owned());
        let rels = rels_name(part);
        if package.has(&rels) {
            out.push(rels);
        }
        let mut queue = owned_by(package, part)?;
        while let Some(name) = queue.pop() {
            if !candidates.insert(name.clone()) {
                continue;
            }
            let next = owned_by(package, &name)?;
            queue.extend(next.iter().cloned());
            leads.insert(name, next);
        }
    }
    if candidates.is_empty() {
        return Ok(out);
    }
    // A candidate a part that stays relates to stays, and so does what it
    // leads to.
    let gone: HashSet<String> = out.iter().map(|n| n.to_ascii_lowercase()).collect();
    let mut keep: Vec<String> = Vec::new();
    for name in package.part_names() {
        let key = name.to_ascii_lowercase();
        if gone.contains(&key) || candidates.contains(&key) || key.ends_with(".rels") {
            continue;
        }
        for rel in package.relationships(&name)? {
            if let Some(target) = rel.target {
                let target = target.to_ascii_lowercase();
                if candidates.contains(&target) {
                    keep.push(target);
                }
            }
        }
    }
    while let Some(name) = keep.pop() {
        if candidates.remove(&name)
            && let Some(next) = leads.get(&name)
        {
            keep.extend(next.iter().cloned());
        }
    }
    // A candidate that stays because a kept candidate relates to it was
    // handled above; one only another gone candidate leads to goes.
    let mut left: Vec<String> = Vec::new();
    for name in package.part_names() {
        let key = name.to_ascii_lowercase();
        if candidates.contains(&key) {
            let rels = rels_name(&name);
            if package.has(&rels) {
                left.push(rels);
            }
            left.push(name);
        }
    }
    left.sort();
    out.extend(left);
    Ok(out)
}

/// The text of `[Content_Types].xml` without the overrides of `parts`.
pub(super) fn types_without(types: &str, parts: &[String]) -> String {
    let named: HashSet<String> = parts
        .iter()
        .map(|p| format!("/{}", p.trim_start_matches('/')).to_ascii_lowercase())
        .collect();
    let mut out = String::new();
    let mut at = 0;
    for span in find_all(types, "Override") {
        let xml = &types[span.start..span.end];
        let hit = attribute(xml, "PartName")
            .is_some_and(|name| named.contains(&name.to_ascii_lowercase()));
        if hit {
            out.push_str(&types[at..span.start]);
            at = span.end;
        }
    }
    out.push_str(&types[at..]);
    out
}

/// What the whole save needs to hand on between parts.
struct Ctx<'a> {
    package: &'a mut Package,
    main: &'a str,
    original: &'a Document,
    document: &'a Document,
    carried: Carried,
    replaced: &'a mut HashMap<String, Vec<u8>>,
    added: &'a mut Vec<(String, Vec<u8>)>,
    types_edit: &'a mut Vec<String>,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn write(
    package: &mut Package,
    main: &str,
    original: &Document,
    document: &Document,
    plan: &Plan,
    carried: Carried,
    replaced: &mut HashMap<String, Vec<u8>>,
    added: &mut Vec<(String, Vec<u8>)>,
    types_edit: &mut Vec<String>,
) -> Result<()> {
    let mut cx = Ctx {
        package,
        main,
        original,
        document,
        carried,
        replaced,
        added,
        types_edit,
    };
    // Headers and footers that were read.
    for model in &document.marginals {
        let Some(part) = model.part.as_deref() else {
            continue;
        };
        let Some(orig) = original
            .marginals
            .iter()
            .find(|o| o.part.as_deref() == Some(part))
        else {
            continue;
        };
        if same_blocks(&model.blocks, &orig.blocks) || !cx.package.has(part) {
            continue;
        }
        cx.splice_story(part, &orig.blocks, &model.blocks)?;
    }
    // Footnotes and endnotes that were read.
    for endnotes in [false, true] {
        let (orig, model) = if endnotes {
            (&original.endnotes, &document.endnotes)
        } else {
            (&original.footnotes, &document.footnotes)
        };
        let Some(part) = orig.part.as_deref() else {
            continue;
        };
        if !cx.package.has(part) || same_notes(&orig.notes, &model.notes) {
            continue;
        }
        cx.splice_notes(part, endnotes, &orig.notes, &model.notes)?;
    }
    // Made since reading.
    for part in &plan.parts {
        let story = &document.marginals[part.marginal];
        cx.new_story(part, story)?;
    }
    if let Some(name) = &plan.footnotes {
        cx.new_notes(name, false)?;
    }
    if let Some(name) = &plan.endnotes {
        cx.new_notes(name, true)?;
    }
    if plan.footnotes.is_some() || plan.endnotes.is_some() {
        cx.separators_in_settings(plan.footnotes.is_some(), plan.endnotes.is_some())?;
    }
    Ok(())
}

fn same_notes(a: &[Note], b: &[Note]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x.id == y.id && same_blocks(&x.blocks, &y.blocks))
}

impl Ctx<'_> {
    fn read_text(&mut self, part: &str) -> Result<String> {
        let bytes = self.package.read(part)?;
        String::from_utf8(bytes).map_err(|_| Error::broken(part, "not UTF-8 text"))
    }

    /// The relationships text of a part (empty if it has none).
    fn rels_of(&mut self, part: &str) -> Result<String> {
        let rels = rels_name(part);
        Ok(if self.package.has(&rels) {
            String::from_utf8_lossy(&self.package.read(&rels)?).into_owned()
        } else {
            super::EMPTY_RELS.to_owned()
        })
    }

    /// A saver for `text` with what is shared taken from the others.
    fn saver<'t>(&self, text: &'t str, orig_blocks: &'t [Block], rels: String) -> Saver<'t>
    where
        Self: 't,
    {
        let mut saver = Saver::new(text, self.original, orig_blocks, self.document, rels);
        saver.media = Media::new(self.main, self.carried.taken.clone());
        saver.next_docpr = saver.next_docpr.max(self.carried.docpr);
        saver
    }

    /// Take over what a saver made: its pictures, its relationships, and
    /// what must stay unique.
    fn finish(
        &mut self,
        saver: &Saver<'_>,
        part: &str,
        text: Option<String>,
        new_part: bool,
    ) -> Result<()> {
        let mut taken = saver.media.taken.clone();
        self.carried.docpr = saver.next_docpr;
        collect_media(
            self.package,
            &saver.media,
            &mut taken,
            self.added,
            self.types_edit,
        )?;
        self.carried.taken = taken;
        let rels = rels_name(part);
        if saver.rels.changed {
            let bytes = saver.rels.text.clone().into_bytes();
            if self.package.has(&rels) {
                self.replaced.insert(rels.to_ascii_lowercase(), bytes);
            } else {
                self.added.push((rels, bytes));
            }
        }
        if let Some(text) = text {
            if new_part {
                self.added.push((part.to_owned(), text.into_bytes()));
            } else {
                self.replaced
                    .insert(part.to_ascii_lowercase(), text.into_bytes());
            }
        }
        Ok(())
    }

    /// A header or footer part that was read and has changed.
    fn splice_story(&mut self, part: &str, orig: &[Block], model: &[Block]) -> Result<()> {
        let text = self.read_text(part)?;
        let rels = self.rels_of(part)?;
        let mut saver = self.saver(&text, orig, rels);
        let new_text = saver.story_text(orig, model);
        let changed = (new_text != text).then_some(new_text);
        self.finish(&saver, part, changed, false)
    }

    /// A header or footer made since reading.
    fn new_story(&mut self, part: &NewPart, story: &Story) -> Result<()> {
        let root = match part.kind {
            MarginalKind::Header => "hdr",
            MarginalKind::Footer => "ftr",
        };
        let skeleton = format!(
            "{DECL}<w:{root} xmlns:w=\"{W_NS}\" xmlns:r=\"{}\"></w:{root}>",
            super::REL_NS
        );
        let mut saver = self.saver(&skeleton, &[], super::EMPTY_RELS.to_owned());
        let text = saver.story_text(&[], &story.blocks);
        let override_type = match part.kind {
            MarginalKind::Header => "header",
            MarginalKind::Footer => "footer",
        };
        self.types_edit.push(format!(
            "<Override PartName=\"/{}\" ContentType=\"{CT}.{override_type}+xml\"/>",
            escape_attribute(&part.name)
        ));
        self.finish(&saver, &part.name, Some(text), true)
    }

    /// The footnotes part of a file that had none.
    fn new_notes(&mut self, name: &str, endnotes: bool) -> Result<()> {
        let (root, note) = if endnotes {
            ("endnotes", "endnote")
        } else {
            ("footnotes", "footnote")
        };
        let separator = |kind: &str, id: i32, element: &str| {
            format!(
                "<w:{note} w:type=\"{kind}\" w:id=\"{id}\"><w:p><w:pPr><w:spacing w:after=\"0\" w:line=\"240\" w:lineRule=\"auto\"/></w:pPr><w:r><w:{element}/></w:r></w:p></w:{note}>"
            )
        };
        let skeleton = format!(
            "{DECL}<w:{root} xmlns:w=\"{W_NS}\" xmlns:r=\"{}\">{}{}</w:{root}>",
            super::REL_NS,
            separator("separator", -1, "separator"),
            separator("continuationSeparator", 0, "continuationSeparator"),
        );
        let notes = if endnotes {
            &self.document.endnotes.notes
        } else {
            &self.document.footnotes.notes
        };
        let mut saver = self.saver(&skeleton, &[], super::EMPTY_RELS.to_owned());
        let text = saver.notes_text(endnotes, &[], notes);
        self.types_edit.push(format!(
            "<Override PartName=\"/{}\" ContentType=\"{CT}.{root}+xml\"/>",
            escape_attribute(name)
        ));
        self.finish(&saver, name, Some(text), true)
    }

    /// `word/settings.xml` names the separator notes of a footnotes or
    /// endnotes part (`footnotePr` and `endnotePr` with a `footnote` or
    /// `endnote` child for each, here the ids -1 and 0 the new part gives
    /// its separator and continuation separator). Word writes them whenever
    /// a document has the part, and the specification lists the separators
    /// there, so a part made here gets them. Only the element is put in, in
    /// the place the schema gives it; the rest of the part stays as it was.
    /// A package with no settings part is left alone.
    fn separators_in_settings(&mut self, footnotes: bool, endnotes: bool) -> Result<()> {
        let rels = self.package.relationships(self.main)?;
        let Some(part) = rels
            .iter()
            .find(|r| r.kind == "settings")
            .and_then(|r| r.target.clone())
            .filter(|name| self.package.has(name))
        else {
            return Ok(());
        };
        let key = part.to_ascii_lowercase();
        let mut text = match self.replaced.get(&key) {
            Some(bytes) => String::from_utf8_lossy(bytes).into_owned(),
            None => self.read_text(&part)?,
        };
        let start = root_tag(&text).as_ptr() as usize - text.as_ptr() as usize;
        let w = prefix_for(&text, W_NS).unwrap_or_else(|| "w:".to_owned());
        let mut root = text[start..].to_owned();
        let mut changed = false;
        for (wanted, name, note) in [
            (footnotes, "footnotePr", "footnote"),
            (endnotes, "endnotePr", "endnote"),
        ] {
            if !wanted || children(&root).iter().any(|c| c.name == name) {
                continue;
            }
            let element =
                format!("<{w}{name}><{w}{note} {w}id=\"-1\"/><{w}{note} {w}id=\"0\"/></{w}{name}>");
            // What follows them in the schema's order.
            let after: &[&str] = if name == "footnotePr" {
                &SETTINGS_AFTER_FOOTNOTES
            } else {
                &SETTINGS_AFTER_FOOTNOTES[1..]
            };
            root = edit_children(&root, &[], &element, after);
            changed = true;
        }
        if changed {
            text = format!("{}{root}", &text[..start]);
            self.replaced.insert(key, text.into_bytes());
        }
        Ok(())
    }

    /// A footnotes or endnotes part that was read and has changed.
    fn splice_notes(
        &mut self,
        part: &str,
        endnotes: bool,
        orig: &[Note],
        model: &[Note],
    ) -> Result<()> {
        let text = self.read_text(part)?;
        let rels = self.rels_of(part)?;
        let blocks: Vec<Block> = orig.iter().flat_map(|n| n.blocks.iter().cloned()).collect();
        let mut saver = self.saver(&text, &blocks, rels);
        let new_text = saver.notes_text(endnotes, orig, model);
        let changed = (new_text != text).then_some(new_text);
        self.finish(&saver, part, changed, false)
    }
}

impl Saver<'_> {
    /// The start of the root element of the part, its inside, and whether
    /// it is written `<x/>`.
    fn root_region(&self) -> (usize, Range<usize>, bool) {
        let text = self.text;
        let tag = root_tag(text);
        let start = tag.as_ptr() as usize - text.as_ptr() as usize;
        let (open, close) = inner(&text[start..]);
        let empty = open == close && text[start..start + open].ends_with("/>");
        (start, start + open..start + close, empty)
    }

    /// The text of a header or footer part with its blocks `orig` (as read
    /// from it) now `model`.
    pub(super) fn story_text(&mut self, orig: &[Block], model: &[Block]) -> String {
        let text = self.text;
        let (start, region, empty) = self.root_region();
        let out = if empty {
            // `<w:hdr/>`: it needs an end tag to hold anything.
            let qname = qualified_name(&text[start..]).to_owned();
            let open = &text[..region.start - 2].trim_end().to_owned();
            let blocks = self.container(region.end..region.end, orig, model);
            format!("{open}>{blocks}</{qname}>{}", &text[region.end..])
        } else {
            let blocks = self.container(region.clone(), orig, model);
            format!("{}{blocks}{}", &text[..region.start], &text[region.end..])
        };
        self.with_namespaces(out)
    }

    /// The namespaces the blocks written here need declared on the root.
    fn with_namespaces(&self, mut out: String) -> String {
        if self.needs_rel_namespace && self.rels.changed {
            out = add_namespace(&out, "r", super::REL_NS);
        }
        if self.wrote_picture {
            for (prefix, uri) in &self.undeclared {
                out = add_namespace(&out, prefix, uri);
            }
        }
        out
    }

    /// The text of a footnotes (or endnotes) part with its notes `orig` (as
    /// read from it) now `model`: changed notes spliced, gone ones dropped,
    /// new ones added after the others. The separators stay.
    pub(super) fn notes_text(&mut self, endnotes: bool, orig: &[Note], model: &[Note]) -> String {
        let text = self.text;
        let (start, region, empty) = self.root_region();
        let local = if endnotes { "endnote" } else { "footnote" };
        let root = &text[start..];
        let originals: HashMap<i32, &Note> = orig.iter().map(|n| (n.id, n)).collect();
        let models: HashMap<i32, &Note> = model.iter().map(|n| (n.id, n)).collect();
        let mut out = String::new();
        let mut at = 0;
        if !empty {
            for kid in children(root) {
                if kid.name != local {
                    continue;
                }
                let (from, to) = (start + kid.start, start + kid.end);
                let xml = &text[from..to];
                let id_name = format!("{}id", self.w);
                let Some(id) =
                    attribute(xml, &id_name).and_then(|id| id.trim().parse::<i32>().ok())
                else {
                    continue;
                };
                // Separators and the like are not notes.
                let Some(&was) = originals.get(&id) else {
                    continue;
                };
                match models.get(&id) {
                    None => {
                        out.push_str(&text[at..from]);
                        at = to;
                    }
                    Some(now) => {
                        self.in_note = Some((endnotes, id));
                        let (open, close) = inner(xml);
                        if open == close {
                            out.push_str(&text[at..from]);
                            out.push_str(&self.note_element(endnotes, now));
                            at = to;
                        } else {
                            let inside = from + open..from + close;
                            let blocks = self.container(inside.clone(), &was.blocks, &now.blocks);
                            out.push_str(&text[at..inside.start]);
                            out.push_str(&blocks);
                            at = inside.end;
                        }
                    }
                }
            }
        }
        self.in_note = None;
        let added: Vec<&Note> = model
            .iter()
            .filter(|n| !originals.contains_key(&n.id))
            .collect();
        let mut tail = String::new();
        for note in added {
            tail.push_str(&self.note_element(endnotes, note));
        }
        let out = if empty {
            let qname = qualified_name(root).to_owned();
            let open = text[..region.start - 2].trim_end();
            format!("{open}>{tail}</{qname}>{}", &text[region.end..])
        } else {
            out.push_str(&text[at..region.end]);
            out.push_str(&tail);
            out.push_str(&text[region.end..]);
            out
        };
        self.with_namespaces(out)
    }

    /// A note written from the model.
    fn note_element(&mut self, endnotes: bool, note: &Note) -> String {
        let w = self.w.clone();
        let local = if endnotes { "endnote" } else { "footnote" };
        self.in_note = Some((endnotes, note.id));
        let mut out = format!("<{w}{local} {w}id=\"{}\">", note.id);
        for block in &note.blocks {
            out.push_str(&self.block_elsewhere(block));
        }
        out.push_str(&format!("</{w}{local}>"));
        self.in_note = None;
        out
    }
}
