//! Saving an edited presentation back into its package (ADR 0001).
//!
//! The file as first read is always the starting point, and the model is
//! compared with what was read from it ([`aster_slides::SlideSource`] and
//! the other sources):
//!
//! - parts not touched are copied as they were, compressed bytes and all;
//!   relationship parts and `[Content_Types].xml` included;
//! - in a changed slide only the changed shapes are written again: a
//!   moved or resized shape gets new `off` and `ext` in its transform, a
//!   shape whose text changed gets new paragraphs; inside them a paragraph
//!   or run that did not change is written as it was, and one that did
//!   keeps its properties element with only the changed attributes and
//!   colour replaced. Shapes not changed keep their bytes, wherever they
//!   move in the drawing order;
//!   A chart is a shape like another: untouched, its graphic frame and its
//!   parts keep their bytes; moved or resized, only its `off` and `ext`
//!   change (a chart that is shown as the picture of an `mc:AlternateContent`
//!   moves in its chart element; the fallback picture, which only a program
//!   that does not know the chart reads, keeps the frame it had);
//! - links (see `links.rs`): a run whose link changed gets its `a:hlinkClick`
//!   written (or taken out) in its properties, a shape whose link changed in
//!   its `p:cNvPr`; the slide's relationships for addresses and slides are
//!   added (an existing one reused) or taken out when nothing names them any
//!   more, and the `.rels` part is written only then;
//! - a group is saved by `pptx_save/groups.rs`: an untouched group keeps its
//!   bytes; a moved, scaled, turned or flipped one gets new `off`, `ext`,
//!   `rot` and flip attributes in its own `a:xfrm` (`chOff` and `chExt`
//!   stay); a shape moved inside a group is written in the group's child
//!   space; a new group (`p:grpSp`, fresh id and name, child space equal to
//!   its box) wraps the elements of its members, which keep their bytes;
//!   a dissolved group's wrapper goes and each child's `a:xfrm` becomes a
//!   slide transform;
//! - new shapes, slides, notes and pictures become new elements and parts
//!   with their relationships and content types; a copied slide is a copy
//!   of its part with its own notes;
//! - a deleted slide's part, relationships and notes go, with their
//!   entries in `presentation.xml`, its relationships and the content
//!   types.
//!
//! Since the file as read stays the base, saving again after an undo
//! writes what is on screen, and so does a recovery record.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use aster_slides::{
    Align, Frame, Geometry, LevelLook, Levels, List, Outline, Paragraph, Presentation, Role, Run,
    Shape, ShapeSource, Slide, TextBody,
};

use crate::error::{Error, Result};
use crate::package::{Kind, Package, rels_name, resolve};
use crate::xml_edit::{
    Span, append_to_root, attribute, children, edit_children, escape, escape_attribute, find_all,
    free_rel_number, inner, is_bare, prefix_of, remove_attribute, rename, set_attribute, text_of,
};

mod adjust;
mod anim;
mod app;
pub mod blank;
mod connect;
mod deck;
mod edits;
mod fills;
mod groups;
mod guides;
mod links;
mod look;
mod notes;
mod picture;
mod show;
mod table;
mod table_lines;
mod text;

const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const NS_A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const NS_P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const CT_PML: &str = "application/vnd.openxmlformats-officedocument.presentationml";
const TYPES: &str = "[Content_Types].xml";

/// A part as this save has it so far.
struct Parts {
    package: Package,
    replaced: HashMap<String, Vec<u8>>,
    removed: HashSet<String>,
    added: Vec<(String, Vec<u8>)>,
}

impl Parts {
    fn key(name: &str) -> String {
        name.trim_start_matches('/').to_ascii_lowercase()
    }

    fn has(&self, name: &str) -> bool {
        let key = Self::key(name);
        !self.removed.contains(&key)
            && (self.package.has(name) || self.added.iter().any(|(n, _)| Self::key(n) == key))
    }

    fn get(&mut self, name: &str) -> Result<Vec<u8>> {
        let key = Self::key(name);
        if let Some(bytes) = self.replaced.get(&key) {
            return Ok(bytes.clone());
        }
        if let Some((_, bytes)) = self.added.iter().find(|(n, _)| Self::key(n) == key) {
            return Ok(bytes.clone());
        }
        self.package.read(name)
    }

    fn put(&mut self, name: &str, bytes: Vec<u8>) {
        let key = Self::key(name);
        if let Some(slot) = self.added.iter_mut().find(|(n, _)| Self::key(n) == key) {
            slot.1 = bytes;
        } else if self.package.has(name) {
            self.replaced.insert(key, bytes);
        } else {
            self.added.push((name.to_owned(), bytes));
        }
    }

    fn remove(&mut self, name: &str) {
        let key = Self::key(name);
        self.replaced.remove(&key);
        self.added.retain(|(n, _)| Self::key(n) != key);
        if self.package.has(name) {
            self.removed.insert(key);
        }
    }

    /// A media part of the package (not taken away) that holds exactly these
    /// bytes. Only the first few hundred are looked at.
    fn media_with(&mut self, image: &[u8]) -> Option<String> {
        let names: Vec<String> = self
            .package
            .part_names()
            .into_iter()
            .chain(self.added.iter().map(|(n, _)| n.clone()))
            .filter(|n| n.to_ascii_lowercase().starts_with("ppt/media/") && self.has(n))
            .take(512)
            .collect();
        names
            .into_iter()
            .find(|name| self.get(name).is_ok_and(|bytes| bytes == image))
    }

    /// A free part name `{stem}{n}.{extension}`.
    fn free(&self, stem: &str, extension: &str) -> String {
        (1..)
            .map(|n| format!("{stem}{n}.{extension}"))
            .find(|name| !self.has(name) && !self.removed.contains(&Self::key(name)))
            .expect("some number is free")
    }
}

/// Relationship types in this package's spelling (Transitional or Strict).
struct Kinds {
    base: String,
}

impl Kinds {
    fn read(rels: &str) -> Self {
        let base = rels
            .match_indices("Type=\"")
            .find_map(|(at, m)| {
                let rest = &rels[at + m.len()..];
                let value = &rest[..rest.find('"')?];
                let (base, _) = value.rsplit_once('/')?;
                base.contains("officeDocument").then(|| base.to_owned())
            })
            .unwrap_or_else(|| REL.to_owned());
        Self { base }
    }

    fn of(&self, kind: &str) -> String {
        format!("{}/{kind}", self.base)
    }
}

/// The path from one part's folder to another part.
fn relative(from: &str, to: &str) -> String {
    let from_dir: Vec<&str> = from
        .rsplit_once('/')
        .map_or(Vec::new(), |(d, _)| d.split('/').collect());
    let to_parts: Vec<&str> = to.split('/').collect();
    let common = from_dir
        .iter()
        .zip(&to_parts)
        .take_while(|(a, b)| a == b)
        .count();
    let mut out: Vec<String> = vec!["..".to_owned(); from_dir.len() - common];
    out.extend(to_parts[common..].iter().map(|s| (*s).to_owned()));
    out.join("/")
}

/// Relationships of one part, with new ones added as needed.
struct Rels {
    part: String,
    text: String,
    changed: bool,
}

impl Rels {
    fn load(parts: &mut Parts, source: &str) -> Result<Self> {
        let part = rels_name(source);
        let text = if parts.has(&part) {
            text_of(&parts.get(&part)?).1
        } else {
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"></Relationships>".to_owned()
        };
        Ok(Self {
            part,
            text,
            changed: false,
        })
    }

    /// A new relationship; returns its id.
    fn add(&mut self, kind: &str, target: &str) -> String {
        let id = format!("rId{}", free_rel_number(&self.text));
        let item = format!(
            "<Relationship Id=\"{id}\" Type=\"{}\" Target=\"{}\"/>",
            escape_attribute(kind),
            escape_attribute(target)
        );
        self.text =
            String::from_utf8_lossy(&append_to_root(self.text.as_bytes(), &item)).into_owned();
        self.changed = true;
        id
    }

    /// Take out the relationships whose type ends in `/{kind}`.
    fn remove_kind(&mut self, kind: &str) {
        let suffix = format!("/{kind}\"");
        for span in find_all(&self.text, "Relationship").into_iter().rev() {
            if self.text[span.start..span.end].contains(&suffix) {
                self.text.replace_range(span.start..span.end, "");
                self.changed = true;
            }
        }
    }

    /// Point the relationships whose type ends in `/{kind}` at `target`.
    fn retarget(&mut self, kind: &str, target: &str) {
        let suffix = format!("/{kind}\"");
        for span in find_all(&self.text, "Relationship").into_iter().rev() {
            let element = &self.text[span.start..span.end];
            if element.contains(&suffix) {
                let new = set_attribute(element, "Target", target);
                self.text.replace_range(span.start..span.end, &new);
                self.changed = true;
            }
        }
    }

    fn remove_id(&mut self, id: &str) {
        for span in find_all(&self.text, "Relationship").into_iter().rev() {
            if attribute(&self.text[span.start..span.end], "Id").as_deref() == Some(id) {
                self.text.replace_range(span.start..span.end, "");
                self.changed = true;
            }
        }
    }

    fn store(self, parts: &mut Parts) {
        if self.changed {
            parts.put(&self.part, self.text.into_bytes());
        }
    }
}

/// `[Content_Types].xml`, edited.
struct Types {
    text: String,
    bom: Vec<u8>,
    changed: bool,
}

impl Types {
    fn add_override(&mut self, part: &str, content_type: &str) {
        let name = format!("/{part}");
        if find_all(&self.text, "Override").iter().any(|span| {
            attribute(&self.text[span.start..span.end], "PartName")
                .is_some_and(|n| n.eq_ignore_ascii_case(&name))
        }) {
            return;
        }
        let item = format!("<Override PartName=\"{name}\" ContentType=\"{content_type}\"/>");
        self.text =
            String::from_utf8_lossy(&append_to_root(self.text.as_bytes(), &item)).into_owned();
        self.changed = true;
    }

    fn remove_override(&mut self, part: &str) {
        let name = format!("/{part}");
        for span in find_all(&self.text, "Override").into_iter().rev() {
            if attribute(&self.text[span.start..span.end], "PartName")
                .is_some_and(|n| n.eq_ignore_ascii_case(&name))
            {
                self.text.replace_range(span.start..span.end, "");
                self.changed = true;
            }
        }
    }

    fn add_default(&mut self, extension: &str, content_type: &str) {
        let has = find_all(&self.text, "Default").iter().any(|span| {
            attribute(&self.text[span.start..span.end], "Extension")
                .is_some_and(|e| e.eq_ignore_ascii_case(extension))
        });
        if !has {
            let item =
                format!("<Default Extension=\"{extension}\" ContentType=\"{content_type}\"/>");
            // Defaults come first in the list.
            let at = find_all(&self.text, "Default")
                .last()
                .map(|s| s.end)
                .or_else(|| find_all(&self.text, "Override").first().map(|s| s.start))
                .unwrap_or_else(|| self.text.rfind("</").unwrap_or(self.text.len()));
            self.text.insert_str(at, &item);
            self.changed = true;
        }
    }
}

/// Pictures inserted here, written once each.
#[derive(Default)]
struct Media {
    written: Vec<(Arc<[u8]>, String)>,
    /// Media parts whose relationship was taken out of a slide: they go
    /// when no other relationship names them.
    dropped: BTreeSet<String>,
}

impl Media {
    fn part_for(&mut self, parts: &mut Parts, types: &mut Types, image: &Arc<[u8]>) -> String {
        if let Some((_, name)) = self
            .written
            .iter()
            .find(|(bytes, _)| Arc::ptr_eq(bytes, image) || **bytes == **image)
        {
            return name.clone();
        }
        // An image the package already holds is used again (a picture and a
        // fill, or a picture put back, share one part).
        if let Some(name) = parts.media_with(image) {
            self.written.push((image.clone(), name.clone()));
            return name;
        }
        let (extension, content_type) = image_type(image);
        let name = parts.free("ppt/media/image", extension);
        parts.put(&name, image.to_vec());
        types.add_default(extension, content_type);
        self.written.push((image.clone(), name.clone()));
        name
    }
}

fn image_type(bytes: &[u8]) -> (&'static str, &'static str) {
    if bytes.starts_with(b"\x89PNG") {
        ("png", "image/png")
    } else if bytes.starts_with(b"\xFF\xD8") {
        ("jpeg", "image/jpeg")
    } else if bytes.starts_with(b"GIF8") {
        ("gif", "image/gif")
    } else {
        ("bin", "application/octet-stream")
    }
}

/// Save `presentation` over `source`, the file it was read from.
pub fn save(source: Vec<u8>, presentation: &Presentation) -> Result<Vec<u8>> {
    let mut package = Package::open(source)?;
    let main = package.expect(Kind::Pptx)?;
    let main_rels = package.relationships(&main)?;
    let mut parts = Parts {
        package,
        replaced: HashMap::new(),
        removed: HashSet::new(),
        added: Vec::new(),
    };
    let (pres_bom, mut pres) = text_of(&parts.get(&main)?);
    let (types_bom, types_text) = text_of(&parts.get(TYPES)?);
    let mut types = Types {
        text: types_text,
        bom: types_bom,
        changed: false,
    };
    let mut pres_rels = Rels::load(&mut parts, &main)?;
    let kinds = Kinds::read(&pres_rels.text);
    let target_of = |id: &str| {
        main_rels
            .iter()
            .find(|rel| rel.id == id)
            .and_then(|rel| rel.target.clone())
    };

    // The slides as the file lists them.
    let list = main_list(&pres);
    let entries: Vec<(String, Option<String>, u32)> = find_all(&pres, "sldId")
        .iter()
        .filter(|span| {
            list.as_ref()
                .is_some_and(|l| span.start >= l.start && span.end <= l.end)
        })
        .map(|span| {
            let xml = pres[span.start..span.end].to_owned();
            let rel = rel_id(&xml);
            let number = attribute(&xml, "id")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            (xml, rel.and_then(|r| target_of(&r)), number)
        })
        .collect();
    let kept: HashSet<String> = presentation
        .slides
        .iter()
        .filter_map(|s| {
            s.source
                .as_ref()
                .filter(|s| !s.copy)
                .map(|s| s.part.clone())
        })
        .collect();
    let mut next_number = entries.iter().map(|e| e.2).max().unwrap_or(255).max(255) + 1;
    let ea = presentation.east_asian_language.clone();
    let mut media = Media::default();
    let mut notes_master: Option<String> = main_rels
        .iter()
        .find(|rel| rel.kind == "notesMaster")
        .and_then(|rel| rel.target.clone());

    // The part of each slide as written: a new slide's name is chosen up
    // front, so that links can point at it.
    let stem = format!("{}slide", slides_folder(&entries));
    let mut reserved: HashSet<String> = HashSet::new();
    let planned: Vec<String> = presentation
        .slides
        .iter()
        .map(|slide| match slide.source.as_deref() {
            Some(source) if !source.copy => source.part.clone(),
            _ => {
                let name = (1..)
                    .map(|n| format!("{stem}{n}.xml"))
                    .find(|name| {
                        !parts.has(name)
                            && !parts.removed.contains(&Parts::key(name))
                            && !reserved.contains(name)
                    })
                    .expect("some number is free");
                reserved.insert(name.clone());
                name
            }
        })
        .collect();
    let link_targets = links::targets(&presentation.slides, &planned);
    // Each slide in order: its entry in the list.
    let mut items: Vec<String> = Vec::new();
    // For each slide of the output: its number in the list, whether it
    // came from the file as itself, and its part.
    let mut order: Vec<(u32, bool)> = Vec::new();
    let mut written_parts: Vec<String> = Vec::new();
    // What happened to each slide, for the document properties.
    let mut facts: Vec<app::Fact> = Vec::new();
    for (slide_number, slide) in presentation.slides.iter().enumerate() {
        match slide.source.as_deref() {
            Some(source) if !source.copy => {
                let part = source.part.clone();
                let entry = entries
                    .iter()
                    .find(|e| e.1.as_deref() == Some(part.as_str()))
                    .map(|e| e.0.clone());
                let original = text_of(&parts.get(&part)?);
                // A change of the slide size moved every frame: the part is
                // taken as scaled, and what the model says is written on it.
                let scaled = deck::scaled_part(&original.1, &presentation.size_map);
                let base_text: &str = scaled.as_deref().unwrap_or(&original.1);
                let mut rels = Rels::load(&mut parts, &part)?;
                let link_ids =
                    links::prepare(slide, &original.1, &part, &mut rels, &kinds, &link_targets);
                let mut context = Context {
                    presentation,
                    slide,
                    parts: &mut parts,
                    types: &mut types,
                    media: &mut media,
                    rels: &mut rels,
                    kinds: &kinds,
                    part: &part,
                    ea: ea.as_deref(),
                    links: &link_ids,
                    assigned: HashMap::new(),
                    pictures: Vec::new(),
                };
                fills::prepare(&mut context);
                let mut written = write_slide(base_text, slide, false, &mut context)?;
                if written.is_none() && scaled.is_some() {
                    written = scaled.clone();
                }
                if let Some(shown) =
                    edits::with_show(written.as_deref().unwrap_or(base_text), slide.hidden)
                {
                    written = Some(shown);
                }
                if let Some(shown) = show::edit(
                    &original.1,
                    written.as_deref().unwrap_or(base_text),
                    slide,
                    &context.assigned,
                ) {
                    written = Some(shown);
                }
                if let Some(deck) = deck::with_slide_deck(
                    written.as_deref().unwrap_or(base_text),
                    slide,
                    source.own_background.as_ref(),
                    &mut context,
                )? {
                    written = Some(deck);
                }
                // The relationships of links the slide no longer has go.
                if let Some(new) = &written {
                    links::drop_unused(&mut rels, &original.1, new);
                    picture::drop_unused_images(
                        &mut rels,
                        &original.1,
                        new,
                        &part,
                        &mut media.dropped,
                    );
                }
                if let Some(written) = written {
                    let mut bytes = original.0;
                    bytes.extend_from_slice(written.as_bytes());
                    parts.put(&part, bytes);
                }
                let current = layout_of(&mut parts.package, &part);
                sync_layout(&mut rels, &part, current.as_deref(), slide, presentation);
                facts.push(app::Fact {
                    old: entries
                        .iter()
                        .position(|e| e.1.as_deref() == Some(part.as_str())),
                    hidden_changed: edits::is_hidden(&original.1) != slide.hidden,
                    notes_flipped: slide.notes.is_some() != source.notes.is_some(),
                });
                if slide.notes != source.notes {
                    write_notes(
                        &mut parts,
                        &mut types,
                        &mut rels,
                        &kinds,
                        &part,
                        slide.notes.as_deref(),
                        &mut notes_master,
                        &mut pres,
                        &mut pres_rels,
                        ea.as_deref(),
                    )?;
                }
                rels.store(&mut parts);
                written_parts.push(part.clone());
                match entry {
                    Some(entry) => {
                        let number = attribute(&entry, "id")
                            .and_then(|v| v.parse().ok())
                            .unwrap_or(0);
                        order.push((number, true));
                        items.push(entry);
                    }
                    None => {
                        // Read but not listed: list it again.
                        let id = pres_rels.add(&kinds.of("slide"), &relative(&main, &part));
                        items.push(new_entry(&pres, next_number, &id));
                        order.push((next_number, false));
                        next_number += 1;
                    }
                }
            }
            source => {
                // A new slide, or a copy of one read.
                let part = planned[slide_number].clone();
                let mut rels = Rels {
                    part: rels_name(&part),
                    text: String::new(),
                    changed: true,
                };
                let base = match source {
                    Some(source) => {
                        let (_, text) = text_of(&parts.package.read(&source.part)?);
                        let source_rels = rels_name(&source.part);
                        rels.text = if parts.package.has(&source_rels) {
                            text_of(&parts.package.read(&source_rels)?).1
                        } else {
                            String::new()
                        };
                        rels.remove_kind("notesSlide");
                        let current = layout_of(&mut parts.package, &source.part);
                        sync_layout(&mut rels, &part, current.as_deref(), slide, presentation);
                        deck::scaled_part(&text, &presentation.size_map).unwrap_or(text)
                    }
                    None => {
                        rels.text = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"></Relationships>".to_owned();
                        let layout = slide
                            .layout
                            .and_then(|l| presentation.layouts.get(l))
                            .map(|l| l.part.clone())
                            .or_else(|| presentation.layouts.first().map(|l| l.part.clone()))
                            .ok_or_else(|| Error::Broken("no slide layout".to_owned()))?;
                        rels.add(&kinds.of("slideLayout"), &relative(&part, &layout));
                        empty_slide()
                    }
                };
                if rels.text.is_empty() {
                    rels.text = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"></Relationships>".to_owned();
                }
                let link_ids =
                    links::prepare(slide, &base, &part, &mut rels, &kinds, &link_targets);
                let mut context = Context {
                    presentation,
                    slide,
                    parts: &mut parts,
                    types: &mut types,
                    media: &mut media,
                    rels: &mut rels,
                    kinds: &kinds,
                    part: &part,
                    ea: ea.as_deref(),
                    links: &link_ids,
                    assigned: HashMap::new(),
                    pictures: Vec::new(),
                };
                fills::prepare(&mut context);
                let written =
                    write_slide(&base, slide, true, &mut context)?.unwrap_or(base.clone());
                let written = edits::with_show(&written, slide.hidden).unwrap_or(written);
                let written =
                    show::edit(&base, &written, slide, &context.assigned).unwrap_or(written);
                let written = deck::with_slide_deck(
                    &written,
                    slide,
                    source.and_then(|s| s.own_background.as_ref()),
                    &mut context,
                )?
                .unwrap_or(written);
                links::drop_unused(&mut rels, &base, &written);
                picture::drop_unused_images(&mut rels, &base, &written, &part, &mut media.dropped);
                let mut bytes = XML_DECLARATION.as_bytes().to_vec();
                bytes.extend_from_slice(strip_declaration(&written).as_bytes());
                parts.put(&part, bytes);
                types.add_override(&part, &format!("{CT_PML}.slide+xml"));
                if slide.notes.is_some() {
                    write_notes(
                        &mut parts,
                        &mut types,
                        &mut rels,
                        &kinds,
                        &part,
                        slide.notes.as_deref(),
                        &mut notes_master,
                        &mut pres,
                        &mut pres_rels,
                        ea.as_deref(),
                    )?;
                }
                rels.changed = true;
                rels.store(&mut parts);
                let id = pres_rels.add(&kinds.of("slide"), &relative(&main, &part));
                items.push(new_entry(&pres, next_number, &id));
                order.push((next_number, false));
                written_parts.push(part.clone());
                next_number += 1;
                facts.push(app::Fact {
                    old: None,
                    hidden_changed: slide.hidden,
                    notes_flipped: slide.notes.is_some(),
                });
            }
        }
    }

    table::ensure_styles(
        presentation,
        &mut parts,
        &mut types,
        &mut pres_rels,
        &kinds,
        &main,
    );

    // Slides deleted: their parts, notes, relationships and entries.
    let mut deleted_parts: HashSet<String> = HashSet::new();
    let mut deleted_ids: HashSet<String> = HashSet::new();
    for (xml, part, _) in &entries {
        let Some(part) = part else { continue };
        if kept.contains(part) {
            continue;
        }
        let slide_rels = parts.package.relationships(part).unwrap_or_default();
        for rel in slide_rels.iter().filter(|r| r.kind == "notesSlide") {
            if let Some(notes) = &rel.target {
                parts.remove(notes);
                parts.remove(&rels_name(notes));
                types.remove_override(notes);
            }
        }
        parts.remove(part);
        parts.remove(&rels_name(part));
        types.remove_override(part);
        deleted_parts.insert(part.clone());
        if let Some(id) = rel_id(xml) {
            pres_rels.remove_id(&id);
            deleted_ids.insert(id);
        }
    }
    drop_from_custom_shows(&mut pres, &deleted_ids);
    drop_links_to(&mut parts, &written_parts, &deleted_parts)?;

    // The list of slides, if it changed.
    let old: Vec<&String> = entries.iter().map(|e| &e.0).collect();
    if items.iter().collect::<Vec<_>>() != old {
        let span = main_list(&pres).or(list);
        match span {
            Some(span) => {
                let element = &pres[span.start..span.end];
                let (open, close) = inner(element);
                let new = if items.is_empty() {
                    String::new()
                } else if open == close {
                    format!(
                        "{}>{}</{}>",
                        &element[..open - 2],
                        items.concat(),
                        crate::xml_edit::qualified_name(element)
                    )
                } else {
                    format!(
                        "{}{}{}",
                        &element[..open],
                        items.concat(),
                        &element[close..]
                    )
                };
                pres.replace_range(span.start..span.end, &new);
            }
            None if !items.is_empty() => {
                let p = prefix_of(&pres[pres.find('<').unwrap_or(0)..]);
                let p = root_prefix(&pres).unwrap_or(p);
                let list = format!("<{p}sldIdLst>{}</{p}sldIdLst>", items.concat());
                insert_after_any(
                    &mut pres,
                    &["sldMasterIdLst", "notesMasterIdLst", "handoutMasterIdLst"],
                    &list,
                );
            }
            None => {}
        }
        follow_in_sections(&mut pres, &order);
    }
    deck::scale_templates(&mut parts, &main_rels, &presentation.size_map)?;
    if let Some(new) = deck::with_slide_size(&pres, presentation.size) {
        pres = new;
    }
    if let Some(new) = deck::scaled_default_text(&pres, &presentation.size_map) {
        pres = new;
    }
    if let Some(new) = deck::with_special_on_title(&pres, presentation.show_special_on_title) {
        pres = new;
    }
    {
        let older = guides::older_guides(&mut parts, &main_rels);
        if let Some(new) = guides::with_guides(&pres, &older, &presentation.guides) {
            pres = new;
        }
    }
    let pres_bytes = [pres_bom.as_slice(), pres.as_bytes()].concat();
    if pres_bytes != parts.package.read(&main)? {
        parts.put(&main, pres_bytes);
    }
    pres_rels.store(&mut parts);
    app::update(&mut parts, presentation, &facts, entries.len())?;
    if types.changed {
        let bytes = [types.bom.as_slice(), types.text.as_bytes()].concat();
        parts.put(TYPES, bytes);
    }
    picture::drop_orphan_media(&mut parts, &media.dropped);
    let Parts {
        mut package,
        replaced,
        removed,
        added,
    } = parts;
    package.rewrite_adding(&replaced, &removed, &added)
}

const XML_DECLARATION: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

fn strip_declaration(xml: &str) -> &str {
    match xml.strip_prefix("<?xml") {
        Some(rest) => rest
            .find("?>")
            .map_or(xml, |at| rest[at + 2..].trim_start()),
        None => xml,
    }
}

/// The folder new slides go in: where the first slide is.
fn slides_folder(entries: &[(String, Option<String>, u32)]) -> String {
    entries
        .iter()
        .find_map(|e| e.1.as_ref()?.rsplit_once('/').map(|(d, _)| format!("{d}/")))
        .unwrap_or_else(|| "ppt/slides/".to_owned())
}

/// The prefix the presentationml namespace has at the root.
fn root_prefix(xml: &str) -> Option<String> {
    let pattern = format!("=\"{NS_P}\"");
    let at = xml.find(&pattern)?;
    let declared = &xml[..at];
    let start = declared.rfind("xmlns")?;
    let name = &declared[start..];
    Some(match name.strip_prefix("xmlns:") {
        Some(prefix) => format!("{prefix}:"),
        None => String::new(),
    })
}

/// Insert `xml` after the last of the root's children named in `after`
/// (or as its first child).
fn insert_after_any(text: &mut String, after: &[&str], xml: &str) {
    let root_start = text.find("<p:").or_else(|| {
        text.match_indices('<')
            .find(|(i, _)| !text[*i..].starts_with("<?"))
            .map(|(i, _)| i)
    });
    let Some(root_start) = root_start else {
        return;
    };
    let root = &text[root_start..];
    let spans = children(root);
    let at = spans
        .iter()
        .filter(|s| after.contains(&s.name.as_str()))
        .map(|s| s.end)
        .next_back()
        .unwrap_or_else(|| inner(root).0);
    text.insert_str(root_start + at, xml);
}

/// The list of slides itself: the first `sldIdLst` that is not inside an
/// extension (those hold the sections' lists).
fn main_list(pres: &str) -> Option<Span> {
    let extensions = find_all(pres, "extLst");
    find_all(pres, "sldIdLst").into_iter().find(|l| {
        !extensions
            .iter()
            .any(|e| l.start >= e.start && l.end <= e.end)
    })
}

/// The content of a list element (`<p14:sldIdLst>`) replaced by `items`.
fn with_items(element: &str, items: &str) -> String {
    let (open, close) = inner(element);
    if open == close {
        if items.is_empty() {
            element.to_owned()
        } else {
            format!(
                "{}>{items}</{}>",
                &element[..open - 2],
                crate::xml_edit::qualified_name(element)
            )
        }
    } else {
        format!("{}{items}{}", &element[..open], &element[close..])
    }
}

/// Sections list the slides in the new order: a slide from the file stays
/// in its section unless that would put it before an earlier one; a new or
/// copied slide joins the section before it.
fn follow_in_sections(pres: &mut String, order: &[(u32, bool)]) {
    let sections = find_all(pres, "section");
    if sections.is_empty() {
        return;
    }
    let mut section_of: HashMap<u32, usize> = HashMap::new();
    for (index, span) in sections.iter().enumerate() {
        let xml = &pres[span.start..span.end];
        for list in find_all(xml, "sldIdLst") {
            for item in find_all(&xml[list.start..list.end], "sldId") {
                let item = &xml[list.start..list.end][item.start..item.end];
                if let Some(number) = attribute(item, "id").and_then(|v| v.parse().ok()) {
                    section_of.entry(number).or_insert(index);
                }
            }
        }
    }
    let mut assigned: Vec<Vec<u32>> = vec![Vec::new(); sections.len()];
    let mut current = 0;
    for (number, from_file) in order {
        if let Some(&s) = section_of.get(number).filter(|_| *from_file)
            && s >= current
        {
            current = s;
        }
        assigned[current].push(*number);
    }
    for (index, span) in sections.iter().enumerate().rev() {
        let xml = &pres[span.start..span.end];
        let Some(list) = find_all(xml, "sldIdLst").into_iter().next() else {
            continue;
        };
        let element = &xml[list.start..list.end];
        let existing: Vec<u32> = find_all(element, "sldId")
            .iter()
            .filter_map(|i| attribute(&element[i.start..i.end], "id")?.parse().ok())
            .collect();
        if existing == assigned[index] {
            continue;
        }
        let prefix = prefix_of(element);
        let items: String = assigned[index]
            .iter()
            .map(|n| format!("<{prefix}sldId id=\"{n}\"/>"))
            .collect();
        let new = with_items(element, &items);
        pres.replace_range(span.start + list.start..span.start + list.end, &new);
    }
}

/// Custom shows no longer name deleted slides.
fn drop_from_custom_shows(pres: &mut String, deleted: &HashSet<String>) {
    if deleted.is_empty() {
        return;
    }
    let mut remove: Vec<(usize, usize)> = Vec::new();
    for show in find_all(pres, "custShowLst") {
        let xml = &pres[show.start..show.end];
        for item in find_all(xml, "sld") {
            let element = &xml[item.start..item.end];
            if rel_id(element).is_some_and(|id| deleted.contains(&id)) {
                remove.push((show.start + item.start, show.start + item.end));
            }
        }
    }
    for (start, end) in remove.into_iter().rev() {
        pres.replace_range(start..end, "");
    }
}

/// Slides written here lose their links to slides deleted: the
/// relationship and the `hlinkClick` or `hlinkHover` that used it.
fn drop_links_to(parts: &mut Parts, written: &[String], deleted: &HashSet<String>) -> Result<()> {
    if deleted.is_empty() {
        return Ok(());
    }
    for part in written {
        let mut rels = Rels::load(parts, part)?;
        let ids: Vec<String> = find_all(&rels.text, "Relationship")
            .iter()
            .filter_map(|span| {
                let xml = &rels.text[span.start..span.end];
                let kind = attribute(xml, "Type")?;
                let target = attribute(xml, "Target")?;
                (kind.ends_with("/slide") && deleted.contains(&resolve(part, &target)))
                    .then(|| attribute(xml, "Id"))
                    .flatten()
            })
            .collect();
        if ids.is_empty() {
            continue;
        }
        for id in &ids {
            rels.remove_id(id);
        }
        rels.store(parts);
        let (bom, mut xml) = text_of(&parts.get(part)?);
        let mut spans: Vec<Span> = find_all(&xml, "hlinkClick");
        spans.extend(find_all(&xml, "hlinkHover"));
        spans.sort_by_key(|s| s.start);
        let mut changed = false;
        for span in spans.into_iter().rev() {
            if rel_id(&xml[span.start..span.end]).is_some_and(|id| ids.contains(&id)) {
                xml.replace_range(span.start..span.end, "");
                changed = true;
            }
        }
        if changed {
            parts.put(part, [bom.as_slice(), xml.as_bytes()].concat());
        }
    }
    Ok(())
}

/// A `sldId` entry like the file's others.
fn new_entry(pres: &str, number: u32, rel: &str) -> String {
    let p = root_prefix(pres).unwrap_or_else(|| "p:".to_owned());
    format!(
        "<{p}sldId id=\"{number}\" r:id=\"{rel}\" xmlns:r=\"{REL}\"/>",
        p = p
    )
    .replace(&format!(" xmlns:r=\"{REL}\""), &rel_namespace(pres))
}

/// Declare the relationships prefix on new elements only when the root does
/// not.
/// The layout part a slide part is related to, as the file has it.
fn layout_of(package: &mut Package, part: &str) -> Option<String> {
    package
        .relationships(part)
        .ok()?
        .into_iter()
        .find(|rel| rel.kind == "slideLayout")
        .and_then(|rel| rel.target)
}

/// Relate a slide to the layout the model puts it on, when that is not the
/// one the file has (`current`).
fn sync_layout(
    rels: &mut Rels,
    part: &str,
    current: Option<&str>,
    slide: &Slide,
    presentation: &Presentation,
) {
    let Some(layout) = slide.layout.and_then(|l| presentation.layouts.get(l)) else {
        return;
    };
    if current.is_some_and(|c| c != layout.part) {
        rels.retarget("slideLayout", &relative(part, &layout.part));
    }
}

fn rel_namespace(xml: &str) -> String {
    if xml.contains("xmlns:r=") {
        String::new()
    } else {
        format!(" xmlns:r=\"{REL}\"")
    }
}

/// The relationship id of an element (`r:id`, whatever the prefix).
fn rel_id(xml: &str) -> Option<String> {
    let (open, _) = inner(xml);
    let tag = &xml[..open];
    tag.match_indices(":id=")
        .find_map(|(at, m)| {
            let quote = tag[at + m.len()..].chars().next()?;
            let rest = &tag[at + m.len() + 1..];
            Some(rest[..rest.find(quote)?].to_owned())
        })
        .filter(|v| !v.is_empty())
}

fn empty_slide() -> String {
    format!(
        "{XML_DECLARATION}<p:sld xmlns:a=\"{NS_A}\" xmlns:r=\"{REL}\" xmlns:p=\"{NS_P}\"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"
    )
}

// --- Slides ---

struct Context<'a> {
    presentation: &'a Presentation,
    slide: &'a Slide,
    parts: &'a mut Parts,
    types: &'a mut Types,
    media: &'a mut Media,
    rels: &'a mut Rels,
    kinds: &'a Kinds,
    /// The slide's part (new name for a new one).
    part: &'a str,
    ea: Option<&'a str>,
    /// The relationship ids of the links this slide's writers need.
    links: &'a links::LinkIds,
    /// The ids shapes made here were written with, by `Shape::anim_id`.
    assigned: HashMap<u32, u32>,
    /// The pictures this slide's fills use, with the relationship id of each
    /// (see [`fills::prepare`]).
    pictures: Vec<(Arc<[u8]>, String)>,
}

/// The shape tree of a slide part.
struct Tree {
    /// Where its children are.
    inner: (usize, usize),
    /// Its shapes and groups (see [`groups`]).
    found: groups::Found,
    /// The highest shape id in the part.
    max_id: u32,
}

fn scan(xml: &str) -> Option<Tree> {
    let tree = find_all(xml, "spTree").into_iter().next()?;
    let element = &xml[tree.start..tree.end];
    let (open, close) = inner(element);
    let found = groups::find_tree(xml, tree.start, tree.end);
    let max_id = find_all(xml, "cNvPr")
        .iter()
        .filter_map(|s| attribute(&xml[s.start..s.end], "id")?.parse::<u32>().ok())
        .max()
        .unwrap_or(1);
    Some(Tree {
        inner: (tree.start + open, tree.start + close),
        found,
        max_id,
    })
}

/// Whether a shape read from the file differs from how it was read.
fn shape_changed(shape: &Shape, source: &ShapeSource) -> bool {
    source.copy
        || shape.frame != source.frame
        || text_changed(shape, source)
        || text::body_changed(shape, source)
        || look::look_changed(shape, source)
        || links::shape_changed(shape)
        || adjust::changed(shape, source)
        || picture::changed(shape, source)
        || connect::changed(shape, source)
        || connect::geometry_changed(shape, source)
        || shape.table.as_ref().is_some_and(table::changed)
}

/// A shape read from the file needs writing: it changed, or its placeholder
/// is another one than the element says.
fn file_changed(xml: &str, tree: &Tree, index: usize, shape: &Shape, source: &ShapeSource) -> bool {
    shape_changed(shape, source)
        || shape.placeholder.is_some() && {
            let (start, end) = tree.found.shapes[index];
            edits::placeholder_differs(&xml[start..end], shape)
        }
}

/// [`file_changed`] for a shape that may be in a group, or that has been
/// in one: what the element says is compared with what the groups make of it
/// (see [`groups::adjusted`]).
fn file_changed_in(
    xml: &str,
    tree: &Tree,
    index: usize,
    slide: &Slide,
    shape: &Shape,
    source: &ShapeSource,
) -> bool {
    match groups::adjusted(slide, shape, source) {
        None => file_changed(xml, tree, index, shape, source),
        Some((moved, then)) => {
            file_changed(xml, tree, index, moved.as_ref().unwrap_or(shape), &then)
        }
    }
}

/// [`patch_shape`] for a shape that may be in a group.
fn patch_for(
    element: &str,
    shape: &Shape,
    source: &ShapeSource,
    new_id: Option<u32>,
    slide: &Slide,
    a: &str,
    context: &mut Context<'_>,
) -> Result<String> {
    match groups::adjusted(slide, shape, source) {
        None => patch_shape(element, shape, source, new_id, a, context),
        Some((moved, then)) => patch_shape(
            element,
            moved.as_ref().unwrap_or(shape),
            &then,
            new_id,
            a,
            context,
        ),
    }
}

fn text_changed(shape: &Shape, source: &ShapeSource) -> bool {
    let paragraphs: &[Paragraph] = shape.text.as_ref().map_or(&[], |b| &b.paragraphs);
    if paragraphs.len() != source.paragraphs.len() {
        // A body made here for a shape that had none, with nothing typed.
        return !(source.paragraphs.is_empty() && paragraphs.iter().all(Paragraph::is_empty));
    }
    paragraphs
        .iter()
        .zip(&source.paragraphs)
        .any(|(p, s)| match &p.source {
            Some(own) => !Arc::ptr_eq(own, s) || !p.same_as(&s.original) || !run_ends_same(p),
            None => true,
        })
}

/// The end mark looks as read.
fn run_ends_same(p: &Paragraph) -> bool {
    match &p.end.source {
        Some(source) => p.end.same_look(&source.original),
        None => true,
    }
}

/// What goes in the tree: a shape as read, a copy of one, or a new one.
enum Item<'a> {
    File(usize, &'a Shape),
    Copy(usize, &'a Shape),
    New(&'a Shape),
}

/// The slide part for `slide`, or `None` when nothing in it changed. `all`
/// writes every shape (a new or copied slide).
fn write_slide(
    xml: &str,
    slide: &Slide,
    all: bool,
    context: &mut Context<'_>,
) -> Result<Option<String>> {
    let Some(tree) = scan(xml) else {
        return Ok(None);
    };
    let places: Vec<usize> = slide
        .shapes
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.inherited)
        .map(|(i, _)| i)
        .collect();
    let own: Vec<&Shape> = places.iter().map(|&i| &slide.shapes[i]).collect();
    let items: Vec<Item<'_>> = own
        .iter()
        .map(|shape| match &shape.source {
            Some(source) if (source.index as usize) < tree.found.shapes.len() => {
                if source.copy {
                    Item::Copy(source.index as usize, shape)
                } else {
                    Item::File(source.index as usize, shape)
                }
            }
            _ => Item::New(shape),
        })
        .collect();
    let represented: Vec<usize> = slide
        .source
        .as_ref()
        .map(|s| s.shapes.iter().map(|&i| i as usize).collect())
        .unwrap_or_default();
    let represented_groups: HashSet<usize> = slide
        .source
        .as_ref()
        .map(|s| s.groups.iter().map(|&i| i as usize).collect())
        .unwrap_or_default();
    let present: BTreeSet<usize> = items
        .iter()
        .filter_map(|item| match item {
            Item::File(i, _) => Some(*i),
            _ => None,
        })
        .collect();
    let deleted: BTreeSet<usize> = represented
        .iter()
        .copied()
        .filter(|i| !present.contains(i))
        .collect();
    let unchanged = !all
        && deleted.is_empty()
        && items.len() == represented.len()
        && groups::groups_unchanged(slide, &represented_groups)
        && items.iter().zip(&represented).all(|(item, &index)| {
            matches!(item, Item::File(i, shape) if *i == index
                && shape.group == shape.source.as_ref().and_then(|s| s.child_in)
                && !file_changed_in(xml, &tree, *i, slide, shape, shape.source.as_ref().expect("from the file")))
        });
    if unchanged {
        return Ok(None);
    }

    let a = drawing_prefix(xml);
    // Patched elements of shapes read, by file index.
    let mut patched: HashMap<usize, String> = HashMap::new();
    for item in &items {
        if let Item::File(index, shape) = item {
            let source = shape.source.as_ref().expect("from the file");
            if file_changed_in(xml, &tree, *index, slide, shape, source) {
                let (start, end) = tree.found.shapes[*index];
                let element = &xml[start..end];
                patched.insert(
                    *index,
                    patch_for(element, shape, source, None, slide, &a, context)?,
                );
            }
        }
    }
    let represented: HashSet<usize> = represented.into_iter().collect();
    let mut writer = groups::Writer {
        xml,
        found: &tree.found,
        slide,
        items: &items,
        places: &places,
        patched: &patched,
        represented: &represented,
        represented_groups: &represented_groups,
        deleted: &deleted,
        a: &a,
        next_id: tree.max_id + 1,
        emitted: HashSet::new(),
        ids: items
            .iter()
            .filter_map(|item| match item {
                Item::File(_, shape) => shape
                    .source
                    .as_ref()
                    .filter(|s| s.id != 0)
                    .map(|s| (shape.uid, s.id)),
                _ => None,
            })
            .collect(),
    };
    let (body, _) = writer.children(None, Some(&tree.found.root), context)?;
    let body = connect::resolve(&body, &writer.ids);
    let mut out = String::with_capacity(xml.len() + 1024);
    out.push_str(&xml[..tree.inner.0]);
    out.push_str(&body);
    out.push_str(&xml[tree.inner.1..]);
    Ok(Some(out))
}

/// The prefix bound to the DrawingML namespace in a part, with its colon.
fn drawing_prefix(xml: &str) -> String {
    let pattern = format!("=\"{NS_A}\"");
    if let Some(at) = xml.find(&pattern) {
        let declared = &xml[..at];
        if let Some(start) = declared.rfind("xmlns:") {
            return format!("{}:", &declared[start + 6..]);
        }
        return String::new();
    }
    "a:".to_owned()
}

/// A shape element with its new frame, text and (for a copy) id.
fn patch_shape(
    element: &str,
    shape: &Shape,
    source: &ShapeSource,
    new_id: Option<u32>,
    a: &str,
    context: &mut Context<'_>,
) -> Result<String> {
    let mut out = element.to_owned();
    if let Some(id) = new_id
        && let Some(span) = find_all(&out, "cNvPr").into_iter().next()
    {
        let tag = set_attribute(&out[span.start..span.end], "id", &id.to_string());
        out.replace_range(span.start..span.end, &tag);
        // The copy is a shape of its own: its creation id is too.
        out = edits::with_new_creation_id(&out, id, context.part);
        // A copied connector is not glued to the shapes the original is
        // glued to: their ids are not its own.
        out = edits::without_connections(&out);
    }
    // A copy is written at the top of the tree, in slide coordinates.
    let group = if new_id.is_some() { None } else { source.group };
    // A placeholder that has no frame of its own and now stands where its
    // layout puts it keeps inheriting it.
    let inherits_frame = new_id.is_none()
        && !edits::has_transform(&out)
        && shape
            .placeholder
            .as_ref()
            .and_then(|ph| edits::layout_frame(context, ph))
            == Some(shape.frame);
    if (shape.frame != source.frame && !inherits_frame)
        || (new_id.is_some() && source.group.is_some())
    {
        out = with_frame(&out, &shape.frame, group, a);
    }
    if shape.placeholder.is_some() {
        out = edits::with_placeholder(&out, shape);
    }
    let has_body = children(&out).iter().any(|s| s.name == "txBody");
    if (text_changed(shape, source) || (!has_body && text::body_changed(shape, source)))
        && let Some(body) = &shape.text
    {
        let baseline = body.level_looks();
        let paragraphs = paragraphs_xml(body, &baseline, a, context)?;
        out = with_paragraphs(&out, &paragraphs, a, body);
    }
    if text::body_changed(shape, source)
        && has_body
        && let Some(body) = &shape.text
    {
        out = text::with_body_props(&out, body, source, a);
    }
    if look::look_changed(shape, source) {
        out = look::patch_look(&out, shape, source, group, a, context);
    }
    if connect::geometry_changed(shape, source) {
        // The preset changed: its adjust list is the model's.
        out = connect::with_geometry(&out, &geometry_xml(shape, a).0);
    } else if adjust::changed(shape, source) {
        out = adjust::patch(&out, shape, source);
    }
    if picture::changed(shape, source) {
        out = picture::patch(&out, shape, source, a, context)?;
    }
    if (new_id.is_some() && source.connector) || connect::changed(shape, source) {
        out = connect::with_connections(&out, shape, a);
    }
    if let Some(table) = &shape.table
        && table::changed(table)
    {
        out = table::patch(&out, table, a, context)?;
    }
    if links::shape_changed(shape) {
        out = links::with_shape_link(&out, shape.link.as_ref(), context.links, a);
    }
    Ok(out)
}

/// `frame` written into a shape element's transform (child coordinates
/// for a shape in a group).
fn with_frame(element: &str, frame: &Frame, group: Option<[f64; 4]>, a: &str) -> String {
    let (x, y, cx, cy) = match group {
        Some([sx, sy, dx, dy]) => (
            ((frame.x as f64 - dx) / sx).round() as i64,
            ((frame.y as f64 - dy) / sy).round() as i64,
            (frame.width as f64 / sx).round() as i64,
            (frame.height as f64 / sy).round() as i64,
        ),
        None => (frame.x, frame.y, frame.width, frame.height),
    };
    let off_ext = |xfrm: &str, prefix: &str| {
        let mut xfrm = xfrm.to_owned();
        let kids = children(&xfrm);
        let off = format!("<{prefix}off x=\"{x}\" y=\"{y}\"/>");
        let ext = format!("<{prefix}ext cx=\"{cx}\" cy=\"{cy}\"/>");
        match kids.iter().find(|s| s.name == "ext") {
            Some(span) => {
                let new = set_attribute(
                    &set_attribute(&xfrm[span.start..span.end], "cx", &cx.to_string()),
                    "cy",
                    &cy.to_string(),
                );
                xfrm.replace_range(span.start..span.end, &new);
            }
            None => xfrm = edit_children(&xfrm, &[], &ext, &["chOff", "chExt"]),
        }
        let kids = children(&xfrm);
        match kids.iter().find(|s| s.name == "off") {
            Some(span) => {
                let new = set_attribute(
                    &set_attribute(&xfrm[span.start..span.end], "x", &x.to_string()),
                    "y",
                    &y.to_string(),
                );
                xfrm.replace_range(span.start..span.end, &new);
            }
            None => xfrm = edit_children(&xfrm, &[], &off, &["ext", "chOff", "chExt"]),
        }
        xfrm
    };
    let kids = children(element);
    let p = prefix_of(element);
    if crate::xml_edit::qualified_name(element).ends_with("graphicFrame") {
        return match kids.iter().find(|s| s.name == "xfrm") {
            Some(span) => {
                let new = off_ext(&element[span.start..span.end], a);
                format!("{}{new}{}", &element[..span.start], &element[span.end..])
            }
            None => edit_children(
                element,
                &[],
                &format!(
                    "<{p}xfrm>{}</{p}xfrm>",
                    off_ext(&format!("<{p}xfrm/>"), a)
                        .trim_start_matches(&format!("<{p}xfrm>"))
                        .trim_end_matches(&format!("</{p}xfrm>"))
                ),
                &["graphic", "extLst"],
            ),
        };
    }
    let Some(sp_pr) = kids.iter().find(|s| s.name == "spPr") else {
        return element.to_owned();
    };
    let props = &element[sp_pr.start..sp_pr.end];
    let props_kids = children(props);
    let new_props = match props_kids.iter().find(|s| s.name == "xfrm") {
        Some(span) => {
            let new = off_ext(&props[span.start..span.end], a);
            format!("{}{new}{}", &props[..span.start], &props[span.end..])
        }
        None => {
            let xfrm = format!(
                "<{a}xfrm><{a}off x=\"{x}\" y=\"{y}\"/><{a}ext cx=\"{cx}\" cy=\"{cy}\"/></{a}xfrm>"
            );
            let first: Vec<&str> = props_kids.iter().map(|s| s.name.as_str()).collect();
            edit_children(props, &[], &xfrm, &first)
        }
    };
    format!(
        "{}{new_props}{}",
        &element[..sp_pr.start],
        &element[sp_pr.end..]
    )
}

/// A shape element with its paragraphs replaced (a text body added if it
/// had none).
fn with_paragraphs(element: &str, paragraphs: &str, a: &str, body: &TextBody) -> String {
    let kids = children(element);
    let p = prefix_of(element);
    match kids.iter().find(|s| s.name == "txBody") {
        Some(span) => {
            let text_body = &element[span.start..span.end];
            let inner_kids = children(text_body);
            let paras: Vec<&Span> = inner_kids.iter().filter(|s| s.name == "p").collect();
            let new_body = match (paras.first(), paras.last()) {
                (Some(first), Some(last)) => format!(
                    "{}{paragraphs}{}",
                    &text_body[..first.start],
                    &text_body[last.end..]
                ),
                _ => edit_children(text_body, &[], paragraphs, &["extLst"]),
            };
            format!(
                "{}{new_body}{}",
                &element[..span.start],
                &element[span.end..]
            )
        }
        None => {
            let anchor = match body.anchor {
                aster_slides::Anchor::Middle => " anchor=\"ctr\"",
                aster_slides::Anchor::Bottom => " anchor=\"b\"",
                aster_slides::Anchor::Top => "",
            };
            let text_body = format!(
                "<{p}txBody><{a}bodyPr rtlCol=\"0\"{anchor}/><{a}lstStyle/>{paragraphs}</{p}txBody>"
            );
            edit_children(element, &[], &text_body, &["extLst"])
        }
    }
}

// --- Text ---

fn paragraphs_xml(
    body: &TextBody,
    baseline: &Levels,
    a: &str,
    context: &Context<'_>,
) -> Result<String> {
    let mut out = String::new();
    if body.paragraphs.is_empty() {
        out.push_str(&format!(
            "<{a}p><{a}endParaRPr lang=\"{}\"/></{a}p>",
            language_for("", context.ea)
        ));
    }
    for paragraph in &body.paragraphs {
        out.push_str(&paragraph_xml(
            paragraph,
            baseline,
            a,
            context.ea,
            context.links,
        ));
    }
    Ok(out)
}

fn paragraph_xml(
    paragraph: &Paragraph,
    baseline: &Levels,
    a: &str,
    ea: Option<&str>,
    ids: &links::LinkIds,
) -> String {
    if let Some(source) = &paragraph.source
        && !source.xml.is_empty()
        && paragraph.same_as(&source.original)
        && run_ends_same(paragraph)
        && paragraph
            .runs
            .iter()
            .all(|r| r.source.as_ref().is_some_and(|s| !s.xml.is_empty()))
    {
        return source.xml.clone();
    }
    let level = usize::from(paragraph.level.min(8));
    let look = &baseline[level];
    let source = paragraph.source.as_deref();
    let original = source.map(|s| &s.original);
    let mut props = source
        .map(|s| s.props.clone())
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| format!("<{a}pPr/>"));
    let level_same = original.is_some_and(|o| o.level == paragraph.level);
    // Attributes: kept as written when unchanged, dropped when the level
    // gives the same, written otherwise.
    let attr =
        |props: &mut String, name: &str, same_as_read: bool, inherits: bool, value: String| {
            if same_as_read && level_same {
                return;
            }
            *props = if inherits {
                remove_attribute(props, name)
            } else {
                set_attribute(props, name, &value)
            };
        };
    if !original.is_some_and(|o| o.level == paragraph.level) {
        props = if paragraph.level == 0 {
            remove_attribute(&props, "lvl")
        } else {
            set_attribute(&props, "lvl", &paragraph.level.to_string())
        };
    }
    attr(
        &mut props,
        "marL",
        original.is_some_and(|o| o.margin == paragraph.margin),
        paragraph.margin == look.margin,
        paragraph.margin.to_string(),
    );
    attr(
        &mut props,
        "indent",
        original.is_some_and(|o| o.indent == paragraph.indent),
        paragraph.indent == look.indent,
        paragraph.indent.to_string(),
    );
    attr(
        &mut props,
        "algn",
        original.is_some_and(|o| o.align == paragraph.align),
        paragraph.align == look.align,
        align_value(paragraph.align).to_owned(),
    );
    let list_same = original.is_some_and(|o| o.list == paragraph.list) && level_same;
    props = text::with_spacing(&props, paragraph, original, look, a);
    if original.is_none_or(|o| o.bullet_look != paragraph.bullet_look) {
        props = text::with_bullet_look(&props, paragraph, original, look, a);
    } else if !level_same && paragraph.bullet_look == look.bullet {
        props = text::without_bullet_look(&props);
    }
    if !list_same {
        let bullets = ["buNone", "buAutoNum", "buChar", "buBlip"];
        let order = ["tabLst", "defRPr", "extLst"];
        props = if paragraph.list == look.list {
            edit_children(&props, &bullets, "", &order)
        } else {
            let new = match &paragraph.list {
                None => format!("<{a}buNone/>"),
                Some(List::Char(c)) => {
                    let font = if children(&props).iter().any(|s| s.name == "buFont") {
                        String::new()
                    } else {
                        format!("<{a}buFont typeface=\"Arial\"/>")
                    };
                    format!("{font}<{a}buChar char=\"{}\"/>", escape_attribute(c))
                }
                Some(List::Number(scheme, start)) => {
                    let start = if *start == 1 {
                        String::new()
                    } else {
                        format!(" startAt=\"{start}\"")
                    };
                    format!(
                        "<{a}buAutoNum type=\"{}\"{start}/>",
                        escape_attribute(scheme)
                    )
                }
            };
            edit_children(&props, &bullets, &new, &order)
        };
    }
    let mut out = format!("<{a}p>");
    if !is_bare(&props) {
        out.push_str(&props);
    }
    for run in &paragraph.runs {
        out.push_str(&run_xml(run, look, a, ea, ids));
    }
    out.push_str(&end_xml(&paragraph.end, look, a, ea));
    out.push_str(&format!("</{a}p>"));
    out
}

fn align_value(align: Align) -> &'static str {
    match align {
        Align::Left => "l",
        Align::Center => "ctr",
        Align::Right => "r",
        Align::Justify => "just",
    }
}

/// A properties element for `run`: `base` (as written, or new) with what
/// differs from `original` (what was read) written in; a property back to
/// what the level gives is dropped instead.
fn run_props(base: &str, run: &Run, original: Option<&Run>, look: &LevelLook, a: &str) -> String {
    let mut props = base.to_owned();
    let changed = |same: bool| original.is_none_or(|_| !same);
    if changed(original.is_some_and(|o| o.size == run.size)) {
        props = if run.size == look.size && original.is_some() {
            remove_attribute(&props, "sz")
        } else if run.size == look.size {
            props
        } else {
            set_attribute(
                &props,
                "sz",
                &((run.size * 100.0).round() as i64).to_string(),
            )
        };
    }
    let flag = |props: String, name: &str, now: bool, then: Option<bool>, inherited: bool| {
        if then == Some(now) || (then.is_none() && now == inherited) {
            return props;
        }
        if now == inherited && then.is_some() && attribute(&props, name).is_some() {
            return remove_attribute(&props, name);
        }
        set_attribute(&props, name, if now { "1" } else { "0" })
    };
    props = flag(props, "b", run.bold, original.map(|o| o.bold), look.bold);
    props = flag(
        props,
        "i",
        run.italic,
        original.map(|o| o.italic),
        look.italic,
    );
    let was_underlined = original.map_or(look.underline, |o| o.underline);
    if was_underlined != run.underline {
        props = if run.underline {
            set_attribute(&props, "u", "sng")
        } else if was_underlined || attribute(&props, "u").is_some() {
            set_attribute(&props, "u", "none")
        } else {
            props
        };
    }
    let was_struck = original.map_or(look.strike, |o| o.strike);
    if was_struck != run.strike {
        props = if run.strike {
            set_attribute(&props, "strike", "sngStrike")
        } else if was_struck || attribute(&props, "strike").is_some() {
            set_attribute(&props, "strike", "noStrike")
        } else {
            props
        };
    }
    let color_changed = match original {
        Some(o) => o.color != run.color,
        None => run.color != look.color,
    };
    if color_changed {
        let fills = [
            "solidFill",
            "gradFill",
            "noFill",
            "pattFill",
            "blipFill",
            "grpFill",
        ];
        let after = [
            "effectLst",
            "effectDag",
            "highlight",
            "uLnTx",
            "uLn",
            "uFillTx",
            "uFill",
            "latin",
            "ea",
            "cs",
            "sym",
            "hlinkClick",
            "hlinkMouseOver",
            "rtl",
            "extLst",
        ];
        let fill = match run.color {
            Some(color) if Some(color) != look.color || original.is_some() => format!(
                "<{a}solidFill><{a}srgbClr val=\"{:02X}{:02X}{:02X}\"/></{a}solidFill>",
                color[0], color[1], color[2]
            ),
            _ => String::new(),
        };
        props = edit_children(&props, &fills, &fill, &after);
    }
    let props = text::with_baseline_and_fonts(&props, run, original, look, a);
    text::with_char_formats(&props, run, original, look, a)
}

fn run_xml(run: &Run, look: &LevelLook, a: &str, ea: Option<&str>, ids: &links::LinkIds) -> String {
    let source = run.source.as_deref();
    if let Some(source) = source
        && !source.xml.is_empty()
        && source.original.text == run.text
        && run.same_look(&source.original)
    {
        return source.xml.clone();
    }
    // Whether the language of the run is one this writer chose.
    let mut chose_language = source.is_none();
    let base = match source.map(|s| s.props.as_str()).filter(|p| !p.is_empty()) {
        Some(props) => {
            let mut props = rename(props, "rPr");
            // Text typed into an empty paragraph: marked with its own
            // language when it is Japanese, Chinese or Korean.
            let wanted = language_for(&run.text, ea);
            let east_asian = ["ja", "zh", "ko"].iter().any(|l| wanted.starts_with(l));
            let marked = attribute(&props, "lang").unwrap_or_default();
            if source.is_some_and(|s| s.xml.is_empty())
                && east_asian
                && !marked.starts_with(&wanted[..2])
            {
                props = set_attribute(&props, "lang", &wanted);
                chose_language = true;
            }
            props
        }
        None => format!(
            "<{a}rPr lang=\"{}\" dirty=\"0\"/>",
            language_for(&run.text, ea)
        ),
    };
    let props = run_props(&base, run, source.map(|s| &s.original), look, a);
    let props = links::with_run_link(&props, run, source.map(|s| &s.original), ids, a);
    // Text of another presentation keeps its typefaces.
    let props = if source.is_none() {
        edits::with_fonts(
            &props,
            run.font.as_deref(),
            run.east_asian_font.as_deref(),
            (look.font.as_deref(), look.east_asian_font.as_deref()),
            a,
        )
    } else {
        props
    };
    let props = if chose_language {
        with_script_face(&props, run, ea, a)
    } else {
        props
    };
    let props = if is_bare(&props) {
        String::new()
    } else {
        props
    };
    // A field (a slide number, a date) stays a field while it has no breaks.
    let field = source
        .filter(|s| {
            crate::xml_edit::qualified_name(&s.xml).ends_with("fld") && !run.text.contains('\n')
        })
        .map(|s| {
            s.xml[..inner(&s.xml).0]
                .trim_end_matches("/>")
                .trim_end_matches('>')
                .to_owned()
        });
    let mut out = String::new();
    for (i, piece) in run.text.split('\n').enumerate() {
        if i > 0 {
            if props.is_empty() {
                out.push_str(&format!("<{a}br/>"));
            } else {
                out.push_str(&format!("<{a}br>{props}</{a}br>"));
            }
        }
        if piece.is_empty() {
            continue;
        }
        let t = format!("<{a}t>{}</{a}t>", escape(piece));
        match &field {
            Some(open) => {
                let name = crate::xml_edit::qualified_name(open).to_owned();
                out.push_str(&format!("{open}>{props}{t}</{name}>"));
            }
            None => out.push_str(&format!("<{a}r>{props}{t}</{a}r>")),
        }
    }
    out
}

/// A run marked with a language of a script other than the one the
/// presentation's text faces were made for gets the East Asian face it has
/// written down: the theme would give it another one for its language when
/// the file is read again.
fn with_script_face(props: &str, run: &Run, ea: Option<&str>, a: &str) -> String {
    let Some(face) = run.east_asian_font.as_deref() else {
        return props.to_owned();
    };
    let lang = attribute(props, "lang").unwrap_or_default();
    let made_for = ea.unwrap_or("en");
    if crate::drawingml::script_of(&lang) == crate::drawingml::script_of(made_for)
        || children(props).iter().any(|s| s.name == "ea")
    {
        return props.to_owned();
    }
    let new = format!("<{a}ea typeface=\"{}\"/>", escape_attribute(face));
    edit_children(
        props,
        &[],
        &new,
        &["cs", "sym", "hlinkClick", "hlinkMouseOver", "rtl", "extLst"],
    )
}

fn end_xml(end: &Run, look: &LevelLook, a: &str, ea: Option<&str>) -> String {
    let source = end.source.as_deref();
    match source {
        Some(source) if !source.props.is_empty() && end.same_look(&source.original) => {
            return rename(&source.props, "endParaRPr");
        }
        _ => {}
    }
    let base = match source.map(|s| s.props.as_str()).filter(|p| !p.is_empty()) {
        Some(props) => rename(props, "endParaRPr"),
        None => format!(
            "<{a}endParaRPr lang=\"{}\" dirty=\"0\"/>",
            language_for("", ea)
        ),
    };
    let original = source.map(|s| &s.original);
    run_props(&base, end, original, look, a)
}

/// The language a new run is marked with: by its script, else the
/// presentation's.
fn language_for(text: &str, ea: Option<&str>) -> String {
    let has = |range: std::ops::RangeInclusive<char>| text.chars().any(|c| range.contains(&c));
    if has('\u{3040}'..='\u{30FF}') {
        "ja-JP".to_owned()
    } else if has('\u{AC00}'..='\u{D7AF}') {
        "ko-KR".to_owned()
    } else if has('\u{4E00}'..='\u{9FFF}') {
        ea.filter(|l| l.starts_with("zh") || l.starts_with("ja"))
            .unwrap_or("zh-CN")
            .to_owned()
    } else if text.is_empty() {
        ea.unwrap_or("en-US").to_owned()
    } else {
        "en-US".to_owned()
    }
}

// --- New shapes ---

/// A new shape's transform: its frame, and its turn and flips if it has any.
fn frame_xml(shape: &Shape, a: &str) -> String {
    let frame = &shape.frame;
    format!(
        "<{a}xfrm{}><{a}off x=\"{}\" y=\"{}\"/><{a}ext cx=\"{}\" cy=\"{}\"/></{a}xfrm>",
        look::turn_attributes(shape),
        frame.x,
        frame.y,
        frame.width,
        frame.height
    )
}

/// A new shape's element.
fn new_shape(shape: &Shape, id: u32, a: &str, context: &mut Context<'_>) -> Result<String> {
    let p = "p:";
    let look = context.slide.look.clone();
    let name_number = id.saturating_sub(1);
    if let Some(table) = &shape.table {
        return table::new_frame(shape, table, id, a, context);
    }
    if shape.role == Role::Picture
        && let Some(picture) = &shape.picture
    {
        let media = context
            .media
            .part_for(context.parts, context.types, &picture.image);
        let rel = context
            .rels
            .add(&context.kinds.of("image"), &relative(context.part, &media));
        // The crop, the colours, the outline's shape and the line round it
        // are kept.
        let crop = picture::crop_xml(picture.crop, a);
        let colours = picture::look_xml(&picture.look, a);
        let blip = if colours.is_empty() {
            format!("<{a}blip xmlns:r=\"{REL}\" r:embed=\"{rel}\"/>")
        } else {
            format!("<{a}blip xmlns:r=\"{REL}\" r:embed=\"{rel}\">{colours}</{a}blip>")
        };
        let lock = if picture.lock_aspect {
            format!("<{p}cNvPicPr><{a}picLocks noChangeAspect=\"1\"/></{p}cNvPicPr>")
        } else {
            format!("<{p}cNvPicPr/>")
        };
        let (geometry, _) = geometry_xml(shape, a);
        let outline = if shape.line.is_some() {
            look::line_xml(shape.line.as_ref(), a)
        } else {
            String::new()
        };
        return Ok(format!(
            "<{p}pic><{p}nvPicPr><{p}cNvPr id=\"{id}\" name=\"Picture {name_number}\"/>{lock}<{p}nvPr/></{p}nvPicPr><{p}blipFill>{blip}{crop}<{a}stretch><{a}fillRect/></{a}stretch></{p}blipFill><{p}spPr>{}{geometry}{outline}</{p}spPr></{p}pic>",
            frame_xml(shape, a)
        ));
    }
    if shape.geometry.is_line() {
        // The default look (one point in the accent colour) is the theme's.
        let ln = if shape.line == Some(Outline::new(look.accent, 12_700)) {
            format!(
                "<{a}ln w=\"12700\"><{a}solidFill><{a}schemeClr val=\"accent1\"/></{a}solidFill></{a}ln>"
            )
        } else {
            look::line_xml(shape.line.as_ref(), a)
        };
        // An elbow or curved connector keeps its preset and adjust values.
        let (kind, geometry) = match &shape.geometry {
            Geometry::Other(name) if name.starts_with("bent") => {
                ("Elbow", geometry_xml(shape, a).0)
            }
            Geometry::Other(name) if name.starts_with("curved") => {
                ("Curved", geometry_xml(shape, a).0)
            }
            Geometry::Other(_) => ("Straight", geometry_xml(shape, a).0),
            _ => (
                "Straight",
                format!("<{a}prstGeom prst=\"line\"><{a}avLst/></{a}prstGeom>"),
            ),
        };
        return Ok(format!(
            "<{p}cxnSp><{p}nvCxnSpPr><{p}cNvPr id=\"{id}\" name=\"{kind} Connector {name_number}\"/>{}<{p}nvPr/></{p}nvCxnSpPr><{p}spPr>{}{geometry}{ln}</{p}spPr></{p}cxnSp>",
            match connect::connection_xml(shape, a) {
                glue if glue.is_empty() => format!("<{p}cNvCxnSpPr/>"),
                glue => format!("<{p}cNvCxnSpPr>{glue}</{p}cNvCxnSpPr>"),
            },
            frame_xml(shape, a)
        ));
    }
    let empty = TextBody::default();
    let body = shape.text.as_ref().unwrap_or(&empty);
    if let Some(placeholder) = &shape.placeholder {
        // A placeholder of a new slide: where the layout puts it unless moved.
        let layout_shape = context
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
            });
        // Only what differs from the layout's shape is written.
        let mut own = String::new();
        let turned = look::turn_attributes(shape);
        if layout_shape.map(|s| s.frame) != Some(shape.frame) || !turned.is_empty() {
            own.push_str(&frame_xml(shape, a));
        }
        if let Some(layout_shape) = layout_shape {
            if shape.fill != layout_shape.fill {
                own.push_str(&look::fill_element(shape.fill.as_ref(), a, context));
            }
            if shape.line != layout_shape.line {
                own.push_str(&look::line_xml(shape.line.as_ref(), a));
            }
        }
        let sp_pr = if own.is_empty() {
            format!("<{p}spPr/>")
        } else {
            format!("<{p}spPr>{own}</{p}spPr>")
        };
        let kind = if placeholder.kind == "obj" {
            String::new()
        } else {
            format!(" type=\"{}\"", escape_attribute(&placeholder.kind))
        };
        let idx = placeholder
            .idx
            .map_or(String::new(), |i| format!(" idx=\"{i}\""));
        let name = match placeholder.kind.as_str() {
            "title" | "ctrTitle" => "Title",
            "subTitle" => "Subtitle",
            "body" | "obj" => "Content Placeholder",
            "pic" => "Picture Placeholder",
            "dt" => "Date Placeholder",
            "ftr" => "Footer Placeholder",
            "sldNum" => "Slide Number Placeholder",
            _ => "Placeholder",
        };
        let baseline = body.level_looks();
        let paragraphs = paragraphs_xml(body, &baseline, a, context)?;
        return Ok(format!(
            "<{p}sp><{p}nvSpPr><{p}cNvPr id=\"{id}\" name=\"{name} {name_number}\"/><{p}cNvSpPr><{a}spLocks noGrp=\"1\"/></{p}cNvSpPr><{p}nvPr><{p}ph{kind}{idx}/></{p}nvPr></{p}nvSpPr>{sp_pr}<{p}txBody><{a}bodyPr/><{a}lstStyle/>{paragraphs}</{p}txBody></{p}sp>"
        ));
    }
    // A text box has no style: made by the toolbar it fits its text, or it
    // is a rectangle with neither fill nor outline.
    let text_box = shape.geometry == Geometry::Rect
        && (body.grow || shape.fill.is_none() && shape.line.is_none());
    if text_box {
        let baseline = look.text.clone();
        let paragraphs = paragraphs_xml(body, &baseline, a, context)?;
        let body_pr = text::new_body_pr(body, false, true, a);
        let plain = look::new_look(shape, look.accent, look.accent_line, true, a, context);
        return Ok(format!(
            "<{p}sp><{p}nvSpPr><{p}cNvPr id=\"{id}\" name=\"TextBox {name_number}\"/><{p}cNvSpPr txBox=\"1\"/><{p}nvPr/></{p}nvSpPr><{p}spPr>{}<{a}prstGeom prst=\"rect\"><{a}avLst/></{a}prstGeom>{plain}</{p}spPr><{p}txBody>{body_pr}<{a}lstStyle/>{paragraphs}</{p}txBody></{p}sp>",
            frame_xml(shape, a)
        ));
    }
    let (geometry, name) = geometry_xml(shape, a);
    let own_look = look::new_look(shape, look.accent, look.accent_line, false, a, context);
    let body_pr = text::new_body_pr(body, true, false, a);
    // What a shape's text inherits: the text styles in the shape style's
    // colour, left aligned.
    let mut baseline = (*look.text).clone();
    for level in &mut baseline {
        level.color = Some(look.on_accent);
    }
    // Nothing typed and nothing set on the one empty paragraph (it looks as
    // one of a new autoshape does: centred, with the accent's text colour):
    // the short form. Any other look of it is written with it.
    let untouched = body.is_empty() && body.paragraphs.len() <= 1 && {
        let mut made = baseline.clone();
        for level in &mut made {
            level.align = Align::Center;
            level.list = None;
            level.margin = 0;
            level.indent = 0;
        }
        let plain = Paragraph::new_at(0, &made);
        body.paragraphs.iter().all(|p| {
            p.same_as(&plain) && p.end.same_look(&plain.end) && p.end_size == plain.end_size
        })
    };
    let paragraphs = if untouched {
        format!(
            "<{a}p><{a}pPr algn=\"ctr\"/><{a}endParaRPr lang=\"{}\" dirty=\"0\"/></{a}p>",
            language_for("", context.ea)
        )
    } else {
        paragraphs_xml(body, &baseline, a, context)?
    };
    Ok(format!(
        "<{p}sp><{p}nvSpPr><{p}cNvPr id=\"{id}\" name=\"{name} {name_number}\"/><{p}cNvSpPr/><{p}nvPr/></{p}nvSpPr><{p}spPr>{}{geometry}{own_look}</{p}spPr><{p}style><{a}lnRef idx=\"2\"><{a}schemeClr val=\"accent1\"><{a}shade val=\"15000\"/></{a}schemeClr></{a}lnRef><{a}fillRef idx=\"1\"><{a}schemeClr val=\"accent1\"/></{a}fillRef><{a}effectRef idx=\"0\"><{a}schemeClr val=\"accent1\"/></{a}effectRef><{a}fontRef idx=\"minor\"><{a}schemeClr val=\"lt1\"/></{a}fontRef></{p}style><{p}txBody>{body_pr}<{a}lstStyle/>{paragraphs}</{p}txBody></{p}sp>",
        frame_xml(shape, a)
    ))
}

/// A new shape's geometry element (a preset with its adjust values, or a
/// custom geometry with its paths) and the name PowerPoint gives such a
/// shape.
fn geometry_xml(shape: &Shape, a: &str) -> (String, String) {
    if let Geometry::Custom(paths) = &shape.geometry {
        return (custom_geometry_xml(paths, a), "Freeform".to_owned());
    }
    let (preset, name) = match &shape.geometry {
        Geometry::RoundRect => ("roundRect", "Rounded Rectangle".to_owned()),
        Geometry::Ellipse => ("ellipse", "Oval".to_owned()),
        // A preset by its name (a name that is not a plain word is not
        // written: a rectangle is).
        Geometry::Other(preset)
            if !preset.is_empty() && preset.chars().all(|c| c.is_ascii_alphanumeric()) =>
        {
            (preset.as_str(), preset_title(preset))
        }
        _ => ("rect", "Rectangle".to_owned()),
    };
    let adjust: String = shape
        .adjust
        .iter()
        .filter(|(name, value)| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric()) && value.is_finite()
        })
        .map(|(name, value)| format!("<{a}gd name=\"{name}\" fmla=\"val {}\"/>", *value as i64))
        .collect();
    let guides = if adjust.is_empty() {
        format!("<{a}avLst/>")
    } else {
        format!("<{a}avLst>{adjust}</{a}avLst>")
    };
    (
        format!("<{a}prstGeom prst=\"{preset}\">{guides}</{a}prstGeom>"),
        name,
    )
}

/// `a:custGeom` for paths as read: moves, lines, curves and closes in the
/// paths' own coordinates.
fn custom_geometry_xml(paths: &[aster_slides::CustomPath], a: &str) -> String {
    use aster_shapes::Cmd;
    let point = |(x, y): (f64, f64)| {
        format!(
            "<{a}pt x=\"{}\" y=\"{}\"/>",
            x.round() as i64,
            y.round() as i64
        )
    };
    let mut list = String::new();
    for path in paths {
        let mut out = format!("<{a}path");
        if path.w > 0.0 {
            out.push_str(&format!(" w=\"{}\"", path.w.round() as i64));
        }
        if path.h > 0.0 {
            out.push_str(&format!(" h=\"{}\"", path.h.round() as i64));
        }
        if !path.fill {
            out.push_str(" fill=\"none\"");
        }
        if !path.stroke {
            out.push_str(" stroke=\"0\"");
        }
        out.push('>');
        for cmd in &path.cmds {
            match *cmd {
                Cmd::Move(p) => out.push_str(&format!("<{a}moveTo>{}</{a}moveTo>", point(p))),
                Cmd::Line(p) => out.push_str(&format!("<{a}lnTo>{}</{a}lnTo>", point(p))),
                Cmd::Quad(c, p) => out.push_str(&format!(
                    "<{a}quadBezTo>{}{}</{a}quadBezTo>",
                    point(c),
                    point(p)
                )),
                Cmd::Cubic(c1, c2, p) => out.push_str(&format!(
                    "<{a}cubicBezTo>{}{}{}</{a}cubicBezTo>",
                    point(c1),
                    point(c2),
                    point(p)
                )),
                Cmd::Close => out.push_str(&format!("<{a}close/>")),
            }
        }
        out.push_str(&format!("</{a}path>"));
        list.push_str(&out);
    }
    format!(
        "<{a}custGeom><{a}avLst/><{a}gdLst/><{a}ahLst/><{a}cxnLst/><{a}rect l=\"l\" t=\"t\" r=\"r\" b=\"b\"/><{a}pathLst>{list}</{a}pathLst></{a}custGeom>"
    )
}

/// The name PowerPoint shows for a new shape of a preset: its words, as
/// `rightArrow` is "Right Arrow".
fn preset_title(preset: &str) -> String {
    let mut out = String::new();
    for (i, c) in preset.chars().enumerate() {
        if i == 0 {
            out.extend(c.to_uppercase());
        } else {
            if c.is_ascii_uppercase() {
                out.push(' ');
            }
            out.push(c);
        }
    }
    out
}

// --- Notes ---

#[allow(clippy::too_many_arguments)]
fn write_notes(
    parts: &mut Parts,
    types: &mut Types,
    slide_rels: &mut Rels,
    kinds: &Kinds,
    slide_part: &str,
    notes: Option<&str>,
    notes_master: &mut Option<String>,
    pres: &mut String,
    pres_rels: &mut Rels,
    ea: Option<&str>,
) -> Result<()> {
    let existing = find_all(&slide_rels.text, "Relationship")
        .into_iter()
        .map(|s| slide_rels.text[s.start..s.end].to_owned())
        .find(|r| r.contains("/notesSlide\""))
        .and_then(|r| attribute(&r, "Target"))
        .map(|target| resolve(slide_part, &target))
        .filter(|part| parts.has(part));
    let lines: Vec<&str> = notes.map_or(Vec::new(), |n| n.split('\n').collect());
    let paragraphs = |a: &str, props: Option<String>| -> String {
        let mut out = String::new();
        for line in &lines {
            if line.is_empty() {
                out.push_str(&format!(
                    "<{a}p><{a}endParaRPr lang=\"{}\"/></{a}p>",
                    language_for("", ea)
                ));
                continue;
            }
            let props = props.clone().unwrap_or_else(|| {
                format!("<{a}rPr lang=\"{}\" dirty=\"0\"/>", language_for(line, ea))
            });
            out.push_str(&format!(
                "<{a}p><{a}r>{props}<{a}t>{}</{a}t></{a}r></{a}p>",
                escape(line)
            ));
        }
        if out.is_empty() {
            out.push_str(&format!(
                "<{a}p><{a}endParaRPr lang=\"{}\"/></{a}p>",
                language_for("", ea)
            ));
        }
        out
    };
    if let Some(part) = existing {
        let (bom, mut xml) = text_of(&parts.get(&part)?);
        let a = drawing_prefix(&xml);
        // The body placeholder's text.
        let Some(body) = find_all(&xml, "sp").into_iter().find(|span| {
            let sp = &xml[span.start..span.end];
            find_all(sp, "ph").first().is_some_and(|ph| {
                attribute(&sp[ph.start..ph.end], "type").as_deref() == Some("body")
            })
        }) else {
            return Ok(());
        };
        let sp = xml[body.start..body.end].to_owned();
        // The paragraphs it has, kept where their lines did not change.
        let old = children(&sp)
            .into_iter()
            .find(|s| s.name == "txBody")
            .map(|s| notes::paragraphs_of(&sp[s.start..s.end]))
            .unwrap_or_default();
        let language = language_for(&lines.join("\n"), ea);
        let rebuilt = notes::rebuilt(&old, &lines, &a, &language);
        let empty = TextBody::default();
        let new = with_paragraphs(&sp, &rebuilt, &a, &empty);
        xml.replace_range(body.start..body.end, &new);
        parts.put(&part, [bom.as_slice(), xml.as_bytes()].concat());
        return Ok(());
    }
    if notes.is_none() {
        return Ok(());
    }
    let master = match notes_master.clone() {
        Some(master) if parts.has(&master) => master,
        _ => {
            let master = add_notes_master(parts, types, kinds, pres, pres_rels)?;
            *notes_master = Some(master.clone());
            master
        }
    };
    let part = parts.free("ppt/notesSlides/notesSlide", "xml");
    let xml = format!(
        "{XML_DECLARATION}<p:notes xmlns:a=\"{NS_A}\" xmlns:r=\"{REL}\" xmlns:p=\"{NS_P}\"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Slide Image Placeholder 1\"/><p:cNvSpPr><a:spLocks noGrp=\"1\" noRot=\"1\" noChangeAspect=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"sldImg\"/></p:nvPr></p:nvSpPr><p:spPr/></p:sp><p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"Notes Placeholder 2\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"body\" idx=\"1\"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/>{}</p:txBody></p:sp></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>",
        paragraphs("a:", None)
    );
    parts.put(&part, xml.into_bytes());
    types.add_override(&part, &format!("{CT_PML}.notesSlide+xml"));
    let mut rels = Rels {
        part: rels_name(&part),
        text: "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"></Relationships>".to_owned(),
        changed: true,
    };
    rels.add(&kinds.of("notesMaster"), &relative(&part, &master));
    rels.add(&kinds.of("slide"), &relative(&part, slide_part));
    rels.store(parts);
    slide_rels.add(&kinds.of("notesSlide"), &relative(slide_part, &part));
    Ok(())
}

/// A notes master for a presentation that has none, with its own theme.
fn add_notes_master(
    parts: &mut Parts,
    types: &mut Types,
    kinds: &Kinds,
    pres: &mut String,
    pres_rels: &mut Rels,
) -> Result<String> {
    let part = parts.free("ppt/notesMasters/notesMaster", "xml");
    let theme = parts.free("ppt/theme/theme", "xml");
    parts.put(&part, blank::NOTES_MASTER.as_bytes().to_vec());
    parts.put(&theme, blank::theme("Office Theme").into_bytes());
    let mut rels = Rels {
        part: rels_name(&part),
        text: "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"></Relationships>".to_owned(),
        changed: true,
    };
    rels.add(&kinds.of("theme"), &relative(&part, &theme));
    rels.store(parts);
    types.add_override(&part, &format!("{CT_PML}.notesMaster+xml"));
    types.add_override(
        &theme,
        "application/vnd.openxmlformats-officedocument.theme+xml",
    );
    let id = pres_rels.add(
        &kinds.of("notesMaster"),
        &relative("ppt/presentation.xml", &part),
    );
    let p = root_prefix(pres).unwrap_or_else(|| "p:".to_owned());
    let list = format!(
        "<{p}notesMasterIdLst><{p}notesMasterId r:id=\"{id}\"{}/></{p}notesMasterIdLst>",
        rel_namespace(pres)
    );
    insert_after_any(pres, &["sldMasterIdLst"], &list);
    Ok(part)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths() {
        assert_eq!(
            relative("ppt/slides/slide1.xml", "ppt/media/image1.png"),
            "../media/image1.png"
        );
        assert_eq!(
            relative("ppt/presentation.xml", "ppt/slides/slide2.xml"),
            "slides/slide2.xml"
        );
        assert_eq!(
            relative("ppt/notesSlides/notesSlide1.xml", "ppt/slides/slide1.xml"),
            "../slides/slide1.xml"
        );
    }

    #[test]
    fn languages_by_script() {
        assert_eq!(language_for("こんにちは", None), "ja-JP");
        assert_eq!(language_for("你好", None), "zh-CN");
        assert_eq!(language_for("東京", Some("ja-JP")), "ja-JP");
        assert_eq!(language_for("hello", Some("ja-JP")), "en-US");
    }
}
