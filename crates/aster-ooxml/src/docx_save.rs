//! Saving an edited Word document back into its package (ADR 0001).
//!
//! **The rule: bytes that belong to something unchanged are written back
//! exactly; only what changed is rewritten.** The file as first read is the
//! base. It is read again here, and the model is compared with what that
//! gives (the byte ranges of every block and run):
//!
//! - every part but the main document (and `numbering.xml`, `.rels` and the
//!   content types when a list, a link or a picture is added; picture parts
//!   are added) is copied as it was, compressed bytes and all; a document with no change is returned as the
//!   file it was read from, byte for byte. Headers, footers, footnotes and
//!   endnotes that changed are spliced the same way in their own parts, and
//!   new ones get parts of their own: see the `stories` module;
//! - the body is spliced. Between the original blocks the bytes stay as they
//!   are (content-control wrappers, the final `sectPr`, anything unknown). A
//!   block that is as read and in its place is copied; one that is gone has
//!   its element removed; one with no source, or out of its order (moved, or
//!   the second half of a split) is written where it now is.
//! - a table that is where it was is kept as far as it is as read. Only the
//!   content of cells changed: the table's bytes, with those cells' content
//!   spliced. Rows added or removed: the table's start (`tblPr`, `tblGrid`)
//!   and every row that is as read (cells with the same spans, merges,
//!   borders, shading, margins and alignment) are copied; rows made here, and
//!   rows whose cell structure changed (a merge that moved with the row
//!   above it removed, a height set), are written from the model over their
//!   original bytes. Columns added or removed, widths or the indent changed
//!   (`table.rs`): `tblPr` is kept (a width in twips follows the grid, the
//!   indent is the model's), the grid is written again, and so is every row.
//!   A row or cell that was read and is written again keeps its start tag
//!   and the `trPr` and `tcPr` children the model has no field for
//!   (`cnfStyle`, `noWrap`, `hideMark`, `tcFitText`, `textDirection` and the
//!   like) and the modeled ones that are as they were, byte for byte; width,
//!   span, merge, borders, shading, margins and vertical alignment are
//!   written again where they differ from what was read. The content of a
//!   cell that is as read is its own bytes; paragraphs moved in from other
//!   cells (a merge) are copied from theirs. A cell made here has a `tcPr`
//!   of `tcW`, `gridSpan`, `vMerge`, `tcBorders`, `shd`, `tcMar` and
//!   `vAlign` from the model; the borders and shading the table style gives
//!   are written as direct formatting of the final values. A table made here
//!   writes `tblPr` (style, width, borders where every cell has the same,
//!   alignment, indent, layout, cell margins, `tblLook`), `tblGrid` and its
//!   rows the same way.
//! - a changed paragraph keeps its start tag and its `pPr` with only the
//!   changed properties set; the runs are spliced the same way: between the
//!   original runs the bytes (hyperlink, insertion, smart tag and content
//!   control wrappers, white space) stay, a run that is as read and in order
//!   is copied, a removed run's element is removed, a changed run keeps its
//!   `rPr` with only the changed properties set and its text is written
//!   again. A run made here is written where it now is, outside the wrapper
//!   it does not belong to. A run read inside a `w:hyperlink` that has
//!   another link now (none, or another target) leaves the element, which
//!   is dropped when nothing is left in it; neighbouring hyperlinks made
//!   here with one opening tag are one. A link that was read from a field
//!   (`HYPERLINK` instruction) stays in its field.
//! - a paragraph made here has a `pPr` with the style, what differs from the
//!   style, the list and the mark's `rPr`; its runs have an `rPr` with what
//!   differs from the paragraph's base look.
//!
//! - a table row that is written again (cells merged, split, inserted) keeps
//!   the bookmark markers the file had between its cells and rows: those
//!   between rows stay in the bytes between the rows; those between cells
//!   are written before the cell they stood before, or after the last cell
//!   when that one is gone. The markers are not in the model's cells (they
//!   are `Paragraph::lead`); the saver never writes `lead`.
//! - a removed header or footer takes the parts only it used with it
//!   (pictures, charts of both kinds with their workbooks, styles, colours and
//!   drawings, the parts of diagrams); a part something that stays still
//!   relates to stays.
//!
//! **Tracked changes and comments** (`track.rs`). Inserted text still in its
//! `w:ins` stays in the wrapper the file had (the bytes between runs are
//! copied); a run made here that belongs to an insertion (typed into it,
//! a piece of a split) gets a wrapper of its own with the same id, author and
//! date, and one that was accepted leaves it. A wrapper with nothing left in
//! it is dropped. A deletion is a marker whose `w:del` element is copied as it
//! was; an accepted one is gone, a rejected one is written as ordinary runs. A
//! paragraph whose mark was inserted or deleted keeps the record in its
//! `pPr/rPr`; one that moved to the second half of a split is written there;
//! an accepted one is taken out, as are `pPrChange` and `rPrChange` records
//! of an accepted or rejected formatting change (a rejected one is written
//! with the old formatting the model brought back). Comment range markers and
//! the reference run are markers (their bytes are copied).
//!
//! **Recorded changes and comments made here** (`track.rs`, `review.rs`). A
//! deletion recorded by the editor is a marker with no source: it is written
//! as `w:del` (inside `w:ins` when the deleted text was somebody's
//! insertion) with its runs' text as `w:delText`; the text it was made from
//! is gone from the runs, whose elements are removed or rewritten as usual.
//! The ends of a comment's range and its reference made here are written as
//! `w:commentRangeStart`, `w:commentRangeEnd` and a reference run. The
//! switch of change tracking is `w:trackRevisions` in `word/settings.xml`,
//! the only element of that part ever written. `word/comments.xml` is
//! spliced: comments as read stay byte for byte, changed ones are rewritten,
//! removed ones are cut out (with their entries in the extension parts),
//! new ones are appended; a document with none gets the part, a relationship
//! and a content type.
//!
//! **Pictures.** A picture made here (or pasted from another place, with no
//! usable source) is written as `<w:drawing>` with a `wp:inline`, or a
//! `wp:anchor` when it floats (position, wrap, `behindDoc` and the room
//! around it from the model), with the image stored as
//! `word/media/imageN.<ext>` (the extension from the image's first bytes),
//! once for each distinct content (and not at all where the file already
//! has a picture with the same bytes: that relationship is used), a
//! relationship from the main part, a `Default` content type for the
//! extension if the package has none, the `wp`, `a`, `pic` and `r`
//! namespaces declared on the root element if it lacks them, a `wp:docPr` id
//! above every id in the main part and the other story parts, and the crop
//! as `a:srcRect`. A picture that was read and has another size, position
//! or wrap keeps its element with only those parts written again
//! (`drawing.rs`): the extent (`wp:extent` and `a:ext`), the position
//! elements (the reference the file named stays where the model's is the
//! same), the wrap element, `behindDoc` and the distances; going from the
//! line to floating or back builds the other element from the same parts.
//! The graphic and everything under it (effects, outlines, adjustments) is
//! copied byte for byte (a changed crop is written as `a:srcRect`, with the
//! extent). A drawing read from the file that is there twice (a copy pasted
//! into the same file) is written from the same bytes with a `wp:docPr` id
//! of its own and uses the same image part. A chart (`c:chart`, `cx:chart`)
//! is the exception: the copy gets a chart part of its own (same bytes, a
//! relationship, the content type of the original) and copies of the parts
//! that part relates to (workbook, style, colours), so that nothing is shared
//! between two charts. A changed description is not written.
//!
//! What cannot be written from the model, because it only exists as the
//! bytes of a file, is kept by copying those bytes: drawings that were read,
//! markers and sections (a section gains only the references to the headers
//! and footers made since reading). A drawing that is not a picture and a
//! ruby that has no source (one pasted from elsewhere) are left out; so are
//! the other drawings that were not read from this file. A text box that
//! was made here (or pasted) is written from the model (`boxes.rs`). A
//! page-number field that was made here is written as a simple field.
//!
//! Not updated, as with PPTX: `docProps/app.xml` statistics.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use aster_writer::edit::{image_format, rebase_look};
use aster_writer::{
    Align, Annotation, Block, Break, CellAlign, Change, Document, Drawing, DrawingContent, Graphic,
    Inline, Link, List, ListLevel, NumberFormat, ParaSource, Paragraph, Picture, Row, RowHeight,
    RunLook, RunSource, Section, Suffix, Table, VMerge,
};

use crate::docx;
use crate::error::{Error, Result};
use crate::package::{Kind, Package, rels_name};
use crate::xml_edit::{
    append_to_root, attribute, children, escape, escape_attribute, find_all, free_rel_number,
    inner, qualified_name, set_attribute,
};

mod blank;
mod bookmark;
mod boxes;
mod drawing;
mod numbering;
mod page_settings;
mod props;
mod review;
mod section;
mod section_track;
mod shapes;
mod stories;
mod styles;
mod table;
mod table_track;
mod track;
mod xml;

pub use blank::blank;
use props::{SectionEdit, border_element, borders_element, hex, ppr_patch, rpr_patch};
use xml::{Tok, is_balanced, is_element, leading_closes, local, tokens};

const REL_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const REL_BASE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const NUMBERING_CT: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml";
const TYPES: &str = "[Content_Types].xml";
const WP_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const A_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const PIC_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";
const WPS_NS: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";
const MC_NS: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";

type RunKey = (usize, usize, Option<(usize, usize)>);

fn run_key(source: &RunSource) -> RunKey {
    (
        source.range.start,
        source.range.end,
        source.parent.as_ref().map(|p| (p.start, p.end)),
    )
}

/// The insertion a run is inside of, if it is.
fn inserted_of(run: &aster_writer::Run) -> Option<&Change> {
    match &run.annotation {
        Some(Annotation::Inserted(change)) => Some(change),
        _ => None,
    }
}

/// Which section: the address of its `Arc`, which stays put while a document
/// is being saved.
fn section_key(section: &Arc<Section>) -> usize {
    Arc::as_ptr(section) as usize
}

fn range_key(range: &Range<usize>) -> (usize, usize) {
    (range.start, range.end)
}

/// Save `document` over `source`, the file it was read from.
pub fn save(source: Vec<u8>, document: &Document) -> Result<Vec<u8>> {
    let mut package = Package::open(source.clone())?;
    let main = package.expect(Kind::Docx)?;
    let mut original = docx::read(source.clone())?;
    // Paragraphs and runs that only followed a style that was changed are
    // as they were read: the file's paragraphs are resolved against the new
    // styles before they are compared with the model's.
    let old_styles = original.styles.clone();
    if !document.styles.edits.is_empty() {
        aster_writer::edit::style::restyle(&mut original, document.styles.clone());
    }
    // The same for the tables that were given another style or other look
    // switches: their cells and the paragraphs in them follow.
    let style_edits: HashSet<(usize, usize)> =
        aster_writer::edit::follow_table_styles(&mut original, document)
            .iter()
            .filter_map(|path| {
                original
                    .block(path)?
                    .as_table()?
                    .source
                    .as_ref()
                    .map(range_key)
            })
            .collect();
    let bytes = package.read(&main)?;
    let text = String::from_utf8(bytes).map_err(|_| Error::broken(&main, "not UTF-8 text"))?;

    let rels_part = rels_name(&main);
    let rels_text = if package.has(&rels_part) {
        String::from_utf8_lossy(&package.read(&rels_part)?).into_owned()
    } else {
        EMPTY_RELS.to_owned()
    };
    let relationships = package.relationships(&main)?;

    let taken: HashSet<String> = package
        .part_names()
        .iter()
        .map(|name| name.to_ascii_lowercase())
        .collect();
    let docpr_floor = other_docpr_max(&mut package, &main, document);
    let mut saver = Saver::new(&text, &original, &original.body.blocks, document, rels_text);
    saver.style_edits = style_edits;
    saver.media = Media::new(&main, taken);
    saver.next_docpr = saver.next_docpr.max(docpr_floor);
    let rel_of = |part: &str| {
        relationships.iter().find(|r| {
            r.target
                .as_deref()
                .is_some_and(|t| t.eq_ignore_ascii_case(part))
        })
    };
    for (i, story) in document.marginals.iter().enumerate() {
        if let Some(rel) = story.part.as_deref().and_then(rel_of) {
            saver.marginal_rids.insert(i, rel.id.clone());
        }
    }
    for part in stories::dropped_marginals(&original, document) {
        if let Some(rel) = rel_of(part) {
            saver.dropped_rids.insert(rel.id.clone());
        }
    }
    let removed: HashSet<String> = stories::removed_parts(&mut package, &original, document)?
        .iter()
        .map(|name| name.to_ascii_lowercase())
        .collect();
    // Headers, footers and the footnotes part made since reading: their
    // parts and relationships come first, because the sections refer to
    // them.
    let plan = stories::plan(&main, &original, document, &mut saver);
    let new_text = saver.document_text()?;

    let mut replaced: HashMap<String, Vec<u8>> = HashMap::new();
    let mut added: Vec<(String, Vec<u8>)> = Vec::new();
    let mut types_edit: Vec<String> = Vec::new();
    if new_text != text {
        replaced.insert(main.to_ascii_lowercase(), new_text.into_bytes());
    }

    // Lists made since reading.
    let new_lists: Vec<&List> = document
        .numbering
        .lists
        .iter()
        .filter(|list| original.numbering.get(list.id).is_none())
        .collect();
    // The definitions the file has lists of: a list made here on one of them
    // is a `w:num` on it, not a new definition.
    let known_defs: HashSet<u32> = original
        .numbering
        .lists
        .iter()
        .map(|list| list.definition)
        .collect();
    let level_edits = numbering::edits(&original, document);
    if !new_lists.is_empty() || !level_edits.is_empty() {
        let existing = relationships
            .iter()
            .find(|r| r.kind == "numbering")
            .and_then(|r| r.target.clone());
        match existing.filter(|name| package.has(name)) {
            Some(name) => {
                let old = String::from_utf8_lossy(&package.read(&name)?).into_owned();
                let mut new = if new_lists.is_empty() {
                    old.clone()
                } else {
                    numbering_with(&old, &new_lists, &known_defs)
                };
                new = numbering::patch(&new, &level_edits);
                if new != old {
                    replaced.insert(name.to_ascii_lowercase(), new.into_bytes());
                }
            }
            None if new_lists.is_empty() => {}
            None => {
                let name = free_part(&package, "word/numbering", "xml");
                let target = name.rsplit('/').next().unwrap_or("numbering.xml");
                saver.rels.add("numbering", target, false);
                added.push((
                    name.clone(),
                    numbering_new(&new_lists, &known_defs).into_bytes(),
                ));
                types_edit.push(format!(
                    "<Override PartName=\"/{}\" ContentType=\"{NUMBERING_CT}\"/>",
                    escape_attribute(&name)
                ));
            }
        }
    }
    // The switch of change tracking and the comments.
    review::write(
        &mut package,
        &relationships,
        &original,
        document,
        &mut saver.rels,
        review::Out {
            replaced: &mut replaced,
            added: &mut added,
            types_edit: &mut types_edit,
        },
    )?;
    // Different odd and even pages, mirror margins, the gutter at the top.
    page_settings::write(
        &mut package,
        &relationships,
        &original,
        document,
        &mut saver.rels,
        review::Out {
            replaced: &mut replaced,
            added: &mut added,
            types_edit: &mut types_edit,
        },
    )?;
    // The paragraph styles and the default distance of tab stops.
    styles::write(
        &mut package,
        &relationships,
        &old_styles,
        original.settings.default_tab,
        document,
        &mut saver.rels,
        review::Out {
            replaced: &mut replaced,
            added: &mut added,
            types_edit: &mut types_edit,
        },
    )?;
    let mut taken_now = saver.media.taken.clone();
    collect_media(
        &mut package,
        &saver.media,
        &mut taken_now,
        &mut added,
        &mut types_edit,
    )?;
    if saver.rels.changed {
        let bytes = saver.rels.text.clone().into_bytes();
        if package.has(&rels_part) {
            replaced.insert(rels_part.to_ascii_lowercase(), bytes);
        } else {
            added.push((rels_part.clone(), bytes));
        }
    }
    // Headers, footers and notes: spliced like the body, in their own parts.
    let carried = Carried {
        taken: taken_now,
        docpr: saver.next_docpr,
    };
    stories::write(
        &mut package,
        &main,
        &original,
        document,
        &plan,
        carried,
        &mut replaced,
        &mut added,
        &mut types_edit,
    )?;
    if !types_edit.is_empty() || !removed.is_empty() {
        let types = package.read(TYPES)?;
        let types = if removed.is_empty() {
            types
        } else {
            let names: Vec<String> = removed.iter().cloned().collect();
            stories::types_without(&String::from_utf8_lossy(&types), &names).into_bytes()
        };
        let items = types_edit.concat();
        replaced.insert(TYPES.to_ascii_lowercase(), append_to_root(&types, &items));
    }
    if replaced.is_empty() && added.is_empty() && removed.is_empty() {
        // Nothing changed: the file as it was.
        return Ok(source);
    }
    package.rewrite_adding(&replaced, &removed, &added)
}

/// What one part's saver hands the next: the names of the parts taken so
/// far and the last `docPr` id given out, so that pictures made in several
/// parts do not share names or ids.
struct Carried {
    taken: HashSet<String>,
    docpr: u32,
}

/// The image parts a saver made, and the content types they need.
fn collect_media(
    package: &mut Package,
    media: &Media,
    taken: &mut HashSet<String>,
    added: &mut Vec<(String, Vec<u8>)>,
    types_edit: &mut Vec<String>,
) -> Result<()> {
    if media.items.is_empty() && media.chart_copies.is_empty() {
        return Ok(());
    }
    let types = package.read(TYPES)?;
    let types_text = String::from_utf8_lossy(&types).into_owned();
    for (from, to) in &media.chart_copies {
        copy_part(package, from, to, &types_text, taken, added, types_edit, 0)?;
    }
    for item in &media.items {
        added.push((item.part.clone(), item.bytes.to_vec()));
        let entry = format!(
            "<Default Extension=\"{}\" ContentType=\"{}\"/>",
            item.extension, item.content_type
        );
        if !has_default(&types_text, item.extension) && !types_edit.contains(&entry) {
            types_edit.push(entry);
        }
    }
    Ok(())
}

/// The longest chain of parts a copied part leads to that is followed.
const MAX_COPY_DEPTH: usize = 3;

/// Copy the part `from` as `to`, with the parts it relates to (a chart's
/// workbook, style and colours): each gets a name of its own, so that the
/// copy shares nothing with the original and one can be edited or deleted
/// without the other. Parts that are not in the package are left alone.
#[allow(clippy::too_many_arguments)]
fn copy_part(
    package: &mut Package,
    from: &str,
    to: &str,
    types: &str,
    taken: &mut HashSet<String>,
    added: &mut Vec<(String, Vec<u8>)>,
    types_edit: &mut Vec<String>,
    depth: usize,
) -> Result<()> {
    if !package.has(from) {
        return Ok(());
    }
    added.push((to.to_owned(), package.read(from)?));
    // The same content type as the original, where the type is spelled out
    // for the part (not for a default by extension).
    let wanted = format!("/{from}").to_ascii_lowercase();
    for span in find_all(types, "Override") {
        let xml = &types[span.start..span.end];
        if attribute(xml, "PartName").is_some_and(|n| n.to_ascii_lowercase() == wanted)
            && let Some(kind) = attribute(xml, "ContentType")
        {
            types_edit.push(format!(
                "<Override PartName=\"/{}\" ContentType=\"{}\"/>",
                escape_attribute(to),
                kind
            ));
        }
    }
    let rels = rels_name(from);
    if !package.has(&rels) || depth >= MAX_COPY_DEPTH {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&package.read(&rels)?).into_owned();
    let mut out = text.clone();
    for span in find_all(&text, "Relationship").into_iter().rev() {
        let xml = &text[span.start..span.end];
        let external =
            attribute(xml, "TargetMode").is_some_and(|mode| mode.eq_ignore_ascii_case("External"));
        let Some(target) = attribute(xml, "Target").filter(|_| !external) else {
            continue;
        };
        let part = crate::package::resolve(from, &target);
        if !package.has(&part) {
            continue;
        }
        let new_part = unused_name(&part, taken);
        copy_part(
            package,
            &part,
            &new_part,
            types,
            taken,
            added,
            types_edit,
            depth + 1,
        )?;
        // The target is written as it was, with the file name changed.
        let file = new_part.rsplit('/').next().unwrap_or(&new_part);
        let new_target = match target.rsplit_once('/') {
            Some((dir, _)) => format!("{dir}/{file}"),
            None => file.to_owned(),
        };
        let tag = set_attribute(xml, "Target", &new_target);
        out.replace_range(span.start..span.end, &tag);
    }
    added.push((rels_name(to), out.into_bytes()));
    Ok(())
}

/// A name like `part` (the same folder and extension, the number after the
/// stem changed) that no part of the package or of this save has; taken.
fn unused_name(part: &str, taken: &mut HashSet<String>) -> String {
    let (dir, file) = part.rsplit_once('/').map_or(("", part), |(d, f)| (d, f));
    let (stem, extension) = file.rsplit_once('.').map_or((file, ""), |(s, e)| (s, e));
    let stem = stem.trim_end_matches(|c: char| c.is_ascii_digit());
    let dir = if dir.is_empty() {
        String::new()
    } else {
        format!("{dir}/")
    };
    let dot = if extension.is_empty() { "" } else { "." };
    (1..)
        .map(|n| format!("{dir}{stem}{n}{dot}{extension}"))
        .find(|name| taken.insert(name.to_ascii_lowercase()))
        .expect("some number is free")
}

const EMPTY_RELS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"></Relationships>";

fn free_part(package: &Package, stem: &str, extension: &str) -> String {
    let first = format!("{stem}.{extension}");
    if !package.has(&first) {
        return first;
    }
    (1..)
        .map(|n| format!("{stem}{n}.{extension}"))
        .find(|name| !package.has(name))
        .expect("some number is free")
}

/// Whether the content types part has a default type for `extension`.
fn has_default(types: &str, extension: &str) -> bool {
    find_all(types, "Default").iter().any(|span| {
        attribute(&types[span.start..span.end], "Extension")
            .is_some_and(|found| found.eq_ignore_ascii_case(extension))
    })
}

/// The highest `docPr` id in the document's other parts (headers, footers,
/// notes) when the document has a picture to write that was not read, else 0:
/// ids of new pictures start above it and above the main part's own.
fn other_docpr_max(package: &mut Package, main: &str, document: &Document) -> u32 {
    let new_picture = |(_, p): &(aster_writer::Path, &Arc<Paragraph>)| {
        p.runs.iter().any(|r| {
            r.source.is_none() && matches!(&r.kind, Inline::Drawing(d) if matches!(d.content, DrawingContent::Picture(_)))
        })
    };
    let stories = document.all_stories();
    let has_new = stories
        .into_iter()
        .any(|story| document.paragraphs_in(story).iter().any(new_picture));
    if !has_new {
        return 0;
    }
    let mut max = 0;
    for name in package.part_names() {
        let lower = name.to_ascii_lowercase();
        if name == main || !lower.starts_with("word/") || !lower.ends_with(".xml") {
            continue;
        }
        let Ok(bytes) = package.read(&name) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        max = max.max(max_docpr(&text));
    }
    max
}

fn max_docpr(text: &str) -> u32 {
    find_all(text, "docPr")
        .iter()
        .filter_map(|span| attribute(&text[span.start..span.end], "id"))
        .filter_map(|id| id.trim().parse::<u32>().ok())
        .max()
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Pictures made here: the image parts to add
// ---------------------------------------------------------------------------

/// An image part to add to the package.
struct NewImage {
    /// The part's name (`word/media/image1.png`).
    part: String,
    bytes: Arc<[u8]>,
    extension: &'static str,
    content_type: &'static str,
    /// The relationship from the main part.
    rel_id: String,
}

/// The image parts a save adds: each distinct image once.
#[derive(Default)]
struct Media {
    /// The folder next to the main part (`word/media/`).
    dir: String,
    /// The names of the parts in the package, lower case.
    taken: HashSet<String>,
    items: Vec<NewImage>,
    by_bytes: HashMap<Arc<[u8]>, usize>,
    /// Chart parts copied for a second drawing of the same chart (a pasted
    /// copy): the part to copy and the name of its copy.
    chart_copies: Vec<(String, String)>,
}

impl Media {
    fn new(main: &str, taken: HashSet<String>) -> Self {
        let dir = match main.rsplit_once('/') {
            Some((dir, _)) => format!("{dir}/media/"),
            None => "media/".to_owned(),
        };
        Self {
            dir,
            taken,
            ..Self::default()
        }
    }
}

// ---------------------------------------------------------------------------
// Relationships of the main part
// ---------------------------------------------------------------------------

struct Rels {
    text: String,
    changed: bool,
}

impl Rels {
    fn add(&mut self, kind: &str, target: &str, external: bool) -> String {
        self.add_typed(&format!("{REL_BASE}/{kind}"), target, external)
    }

    /// A relationship whose type is given in full (the extension parts of
    /// Word have types outside the standard's namespace).
    fn add_typed(&mut self, kind: &str, target: &str, external: bool) -> String {
        let id = format!("rId{}", free_rel_number(&self.text));
        let mode = if external {
            " TargetMode=\"External\""
        } else {
            ""
        };
        let item = format!(
            "<Relationship Id=\"{id}\" Type=\"{kind}\" Target=\"{}\"{mode}/>",
            escape_attribute(target)
        );
        self.text =
            String::from_utf8_lossy(&append_to_root(self.text.as_bytes(), &item)).into_owned();
        self.changed = true;
        id
    }

    /// Take the relationship with the id `id` out.
    fn remove(&mut self, id: &str) {
        let found = find_all(&self.text, "Relationship")
            .into_iter()
            .find(|span| attribute(&self.text[span.start..span.end], "Id").as_deref() == Some(id));
        if let Some(span) = found {
            self.text = format!("{}{}", &self.text[..span.start], &self.text[span.end..]);
            self.changed = true;
        }
    }

    /// The id of the relationship to an external address, made if there is
    /// none.
    fn hyperlink(&mut self, target: &str) -> String {
        let wanted = escape_attribute(target);
        for span in find_all(&self.text, "Relationship") {
            let xml = &self.text[span.start..span.end];
            let is_link = attribute(xml, "Type").is_some_and(|t| t.ends_with("/hyperlink"));
            if is_link
                && attribute(xml, "Target").as_deref() == Some(wanted.as_str())
                && let Some(id) = attribute(xml, "Id")
            {
                return id;
            }
        }
        self.add("hyperlink", target, true)
    }
}

// ---------------------------------------------------------------------------
// The saver
// ---------------------------------------------------------------------------

struct Saver<'a> {
    text: &'a str,
    original: &'a Document,
    document: &'a Document,
    /// The prefix of the WordprocessingML namespace, with its colon.
    w: String,
    /// The prefix of the relationships namespace, with its colon.
    r: String,
    needs_rel_namespace: bool,
    paras: HashMap<(usize, usize), &'a Paragraph>,
    tables: HashMap<(usize, usize), &'a Table>,
    /// The rows and cells of the original tables, by where they were read
    /// from.
    rows: HashMap<(usize, usize), &'a Row>,
    cells: HashMap<(usize, usize), &'a aster_writer::Cell>,
    runs: HashMap<RunKey, &'a RunSource>,
    /// The base look of the paragraph each original run was in.
    run_bases: HashMap<RunKey, &'a RunLook>,
    /// The drawings of the original runs.
    drawings: HashMap<RunKey, &'a Arc<Drawing>>,
    rels: Rels,
    /// Table cells being written (paragraphs in them are written with their
    /// layout spelled out).
    in_cell: usize,
    media: Media,
    /// The prefixes of the drawing namespaces, with their colons, and which
    /// of them the root element has to declare.
    wp: String,
    a: String,
    pic: String,
    undeclared: Vec<(String, &'static str)>,
    wrote_picture: bool,
    /// The last `docPr` id given out (or found in the file).
    next_docpr: u32,
    /// The drawings of the file that have been written as they were: a
    /// second copy of one (a pasted duplicate) gets an id of its own.
    written_drawings: HashSet<RunKey>,
    /// The opening tags of hyperlinks written here: two of them with
    /// nothing between become one.
    openers: HashSet<String>,
    /// While writing a note: which one it is (`true` for an endnote, and
    /// its id), so that its own mark is written as the mark.
    in_note: Option<(bool, i32)>,
    /// The `headerReference` and `footerReference` elements to put into a
    /// section (by the address of its [`Arc`]) that lacks them: for headers
    /// and footers made since reading, and for sections that no longer have
    /// an earlier one to take them from.
    new_refs: HashMap<usize, String>,
    /// The sections of the original document, by where their `sectPr` was
    /// read from.
    orig_sections: HashMap<(usize, usize), &'a Section>,
    /// The relationship id of each header or footer (an index into the
    /// document's), for those that have a part.
    marginal_rids: HashMap<usize, String>,
    /// The relationship ids of headers and footers that are gone.
    dropped_rids: HashSet<String>,
    /// What the references of the sections that were read need besides
    /// new ones, by section.
    ref_changes: HashMap<usize, Vec<stories::RefChange>>,
    /// A table is being written from the model: its cells name their own
    /// lines.
    explicit_borders: bool,
    /// The original tables (by where they were read from) that have another
    /// style or other look switches.
    style_edits: HashSet<(usize, usize)>,
    /// The bookmark ids of the part, worked out when the first bookmark made
    /// here is written.
    bookmark_ids: Option<bookmark::BookmarkIds>,
}

/// What the original document has, by where it was read from.
#[derive(Default)]
struct Index<'a> {
    paras: HashMap<(usize, usize), &'a Paragraph>,
    tables: HashMap<(usize, usize), &'a Table>,
    rows: HashMap<(usize, usize), &'a Row>,
    cells: HashMap<(usize, usize), &'a aster_writer::Cell>,
    runs: HashMap<RunKey, &'a RunSource>,
    /// The base look of the paragraph each run was in.
    bases: HashMap<RunKey, &'a RunLook>,
    drawings: HashMap<RunKey, &'a Arc<Drawing>>,
}

fn index_blocks<'a>(blocks: &'a [Block], index: &mut Index<'a>) {
    for block in blocks {
        match block {
            Block::Paragraph(p) => {
                if let Some(source) = &p.source {
                    index.paras.insert(range_key(&source.range), p);
                    for run in &source.runs {
                        index.runs.insert(run_key(run), run);
                        index.bases.insert(run_key(run), &p.base);
                    }
                    for run in &p.runs {
                        if let (Some(source), Inline::Drawing(drawing)) = (&run.source, &run.kind) {
                            index.drawings.insert(run_key(source), drawing);
                        }
                        // A drawing in a tracked deletion is written from its
                        // bytes when the deletion is rejected.
                        if let Some(aster_writer::Annotation::Deleted(deleted)) = &run.annotation {
                            for kept in &deleted.runs {
                                if let (Some(source), Inline::Drawing(drawing)) =
                                    (&kept.source, &kept.kind)
                                {
                                    index.runs.insert(run_key(source), source);
                                    index.bases.insert(run_key(source), &p.base);
                                    index.drawings.insert(run_key(source), drawing);
                                }
                            }
                        }
                        // The paragraphs of a text box are read from the file
                        // too, and are spliced when the box was edited.
                        if let Inline::Drawing(drawing) = &run.kind
                            && let DrawingContent::TextBox(text_box) = &drawing.content
                        {
                            index_blocks(&text_box.blocks, index);
                        }
                    }
                }
            }
            Block::Table(t) => {
                if let Some(range) = &t.source {
                    index.tables.insert(range_key(range), t);
                }
                for row in &t.rows {
                    if let Some(range) = &row.source {
                        index.rows.insert(range_key(range), row);
                    }
                    // The cells of a tracked merge or split are in the file
                    // too, after the row's own.
                    let shadow = row.track.shape.iter().flat_map(|s| s.cells.iter());
                    for cell in row.cells.iter().chain(shadow) {
                        if let Some(range) = &cell.source {
                            index.cells.insert(range_key(range), cell);
                        }
                        index_blocks(&cell.blocks, index);
                    }
                }
            }
        }
    }
}

/// The prefix bound to `namespace` in the root element, with its colon.
fn prefix_for(text: &str, namespace: &str) -> Option<String> {
    for (at, _) in text.match_indices("xmlns:") {
        let rest = &text[at + 6..];
        let name_end = rest.find(['=', ' ', '>'])?;
        let after = rest[name_end..].trim_start_matches('=');
        let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let value = &after[1..];
        let end = value.find(quote)?;
        if &value[..end] == namespace {
            return Some(format!("{}:", &rest[..name_end]));
        }
        if at > 4096 {
            break;
        }
    }
    None
}

/// The start tag of the root element.
fn root_tag(text: &str) -> &str {
    let mut at = 0;
    while let Some(i) = text[at..].find('<') {
        let start = at + i;
        let next = text.as_bytes().get(start + 1).copied().unwrap_or(b'>');
        if next.is_ascii_alphabetic() || next == b'_' {
            return match text[start..].find('>') {
                Some(end) => &text[start..start + end + 1],
                None => &text[start..],
            };
        }
        at = start + 1;
    }
    ""
}

impl<'a> Saver<'a> {
    fn new(
        text: &'a str,
        original: &'a Document,
        original_blocks: &'a [Block],
        document: &'a Document,
        rels_text: String,
    ) -> Self {
        let mut index: Index<'a> = Default::default();
        index_blocks(original_blocks, &mut index);
        let Index {
            paras,
            tables,
            rows,
            cells,
            runs,
            bases: run_bases,
            drawings,
        } = index;
        let mut undeclared = Vec::new();
        let mut prefix = |uri: &'static str, preferred: &str| -> String {
            if let Some(found) = prefix_for(text, uri) {
                return found;
            }
            let root = root_tag(text);
            let name = std::iter::once(preferred.to_owned())
                .chain((1..).map(|n| format!("{preferred}{n}")))
                .find(|name| !root.contains(&format!("xmlns:{name}=")))
                .expect("some name is free");
            undeclared.push((name.clone(), uri));
            format!("{name}:")
        };
        let wp = prefix(WP_NS, "wp");
        let a = prefix(A_NS, "a");
        let pic = prefix(PIC_NS, "pic");
        let w = prefix_for(
            text,
            "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
        )
        .unwrap_or_else(|| "w:".to_owned());
        let r = prefix_for(text, REL_NS);
        Self {
            text,
            original,
            document,
            w,
            needs_rel_namespace: r.is_none(),
            r: r.unwrap_or_else(|| "r:".to_owned()),
            paras,
            tables,
            rows,
            cells,
            runs,
            run_bases,
            drawings,
            rels: Rels {
                text: rels_text,
                changed: false,
            },
            in_cell: 0,
            media: Media::default(),
            wp,
            a,
            pic,
            undeclared,
            wrote_picture: false,
            next_docpr: max_docpr(text),
            written_drawings: HashSet::new(),
            openers: HashSet::new(),
            in_note: None,
            new_refs: HashMap::new(),
            orig_sections: original
                .sections()
                .into_iter()
                .filter_map(|(_, s)| s.source.as_ref().map(|r| (range_key(r), &**s)))
                .collect(),
            marginal_rids: HashMap::new(),
            dropped_rids: HashSet::new(),
            ref_changes: HashMap::new(),
            explicit_borders: false,
            style_edits: HashSet::new(),
            bookmark_ids: None,
        }
    }

    /// What an original run's look comes to in a paragraph whose base look is
    /// `base`: what it had from the base of its own paragraph follows.
    fn effective(&self, origin: &RunSource, base: &RunLook) -> RunLook {
        let mut look = origin.look.clone();
        if let Some(old) = self.run_bases.get(&run_key(origin))
            && **old != *base
        {
            rebase_look(&mut look, old, base);
        }
        look
    }

    /// The run is what the file had, read in a paragraph with base `base`.
    fn unchanged(&self, run: &aster_writer::Run, origin: &RunSource, base: &RunLook) -> bool {
        run.text == origin.text
            && run.style == origin.style
            && run.link == origin.link
            && run.annotation == origin.annotation
            && run.look == self.effective(origin, base)
            && self.drawing_change(run, origin).is_none()
            && self.box_change(run, &run_key(origin)).is_none()
    }

    /// For a drawing whose size or place is not what the file had: the
    /// drawing it was and the drawing it is.
    fn drawing_change<'d>(
        &'d self,
        run: &'d aster_writer::Run,
        origin: &RunSource,
    ) -> Option<(&'d Drawing, &'d Drawing)> {
        let (Inline::Drawing(now), Some(then)) = (&run.kind, self.drawings.get(&run_key(origin)))
        else {
            return None;
        };
        drawing::changed(then, now)
    }

    fn slice(&self, range: &Range<usize>) -> Option<&'a str> {
        self.text.get(range.clone())
    }

    /// Note the drawings in paragraphs that are written as they were: a
    /// copy of one elsewhere is a second drawing, whichever is met first.
    fn note_whole_paragraphs(&mut self, blocks: &'a [Block]) {
        for block in blocks {
            match block {
                Block::Paragraph(p) => {
                    let whole = p
                        .source
                        .as_ref()
                        .and_then(|s| self.paras.get(&range_key(&s.range)).copied())
                        .is_some_and(|op| para_unchanged(p, op));
                    if whole {
                        for run in &p.runs {
                            if let (Inline::Drawing(_), Some(source)) = (&run.kind, &run.source) {
                                self.written_drawings.insert(run_key(source));
                            }
                        }
                    }
                }
                Block::Table(t) => {
                    for cell in t.rows.iter().flat_map(|r| &r.cells) {
                        self.note_whole_paragraphs(&cell.blocks);
                    }
                }
            }
        }
    }

    /// The main part's text with the body written again where it changed.
    fn document_text(&mut self) -> Result<String> {
        let document = self.document;
        self.note_whole_paragraphs(&document.body.blocks);
        let text = self.text;
        let body = find_all(text, "body")
            .into_iter()
            .next()
            .ok_or_else(|| Error::broken("document", "no body"))?;
        let element = &text[body.start..body.end];
        let (open, close) = inner(element);
        let mut region = body.start + open..body.start + close;
        // The final section properties stay after everything.
        let last = children(element)
            .into_iter()
            .rev()
            .find(|c| !c.name.is_empty());
        if let Some(last) = last
            && last.name == "sectPr"
        {
            region.end = body.start + last.start;
        }
        let blocks = self.container(
            region.clone(),
            &self.original.body.blocks,
            &self.document.body.blocks,
        );
        let mut out = String::with_capacity(text.len());
        out.push_str(&text[..region.start]);
        out.push_str(&blocks);
        // The final section may have changed, or gained headers and footers.
        let last = &self.document.last_section;
        match last.source.as_ref().filter(|r| {
            r.start >= region.end
                && r.end <= text.len()
                && is_element(&text[(*r).clone()], "sectPr")
        }) {
            Some(range) => {
                out.push_str(&text[region.end..range.start]);
                out.push_str(&self.section_xml(last));
                out.push_str(&text[range.end..]);
            }
            // No `sectPr` in the body: one is written when the section has
            // changed or has references to make.
            None if last.source.is_none()
                && (self.has_reference_work(last) || **last != *self.original.last_section) =>
            {
                out.push_str(&self.section_xml(last));
                out.push_str(&text[region.end..]);
            }
            _ => out.push_str(&text[region.end..]),
        }
        if self.needs_rel_namespace && self.rels.changed {
            out = add_namespace(&out, "r", REL_NS);
        }
        if self.wrote_picture {
            for (prefix, uri) in &self.undeclared {
                out = add_namespace(&out, prefix, uri);
            }
        }
        Ok(out)
    }

    // -- blocks -----------------------------------------------------------

    /// The text inside a body or a table cell, in `region` of the original,
    /// where `orig` were the blocks and `model` are the blocks now.
    fn container(&mut self, region: Range<usize>, orig: &[Block], model: &[Block]) -> String {
        // The original blocks, in order and inside the region.
        let mut ranges: Vec<Range<usize>> = Vec::new();
        for block in orig {
            let range = match block {
                Block::Paragraph(p) => p.source.as_ref().map(|s| s.range.clone()),
                Block::Table(t) => t.source.clone(),
            };
            if let Some(range) = range
                && range.start >= ranges.last().map_or(region.start, |r| r.end)
                && range.end <= region.end
                && range.start < range.end
            {
                ranges.push(range);
            }
        }
        let index: HashMap<(usize, usize), usize> = ranges
            .iter()
            .enumerate()
            .map(|(i, r)| (range_key(r), i))
            .collect();
        let n = ranges.len();
        let gap = |g: usize| -> Range<usize> {
            let start = if g == 0 {
                region.start
            } else {
                ranges[g - 1].end
            };
            let end = if g == n { region.end } else { ranges[g].start };
            start..end
        };
        let mut out = String::new();
        let mut next_gap = 1;
        out.push_str(&self.text[gap(0)]);
        let mut last: isize = -1;
        for block in model {
            let key = match block {
                Block::Paragraph(p) => p.source.as_ref().map(|s| range_key(&s.range)),
                Block::Table(t) => t.source.as_ref().map(range_key),
            };
            let matched = key
                .and_then(|k| index.get(&k).copied())
                .filter(|&i| i as isize > last);
            match matched {
                Some(i) => {
                    for g in next_gap..=i {
                        out.push_str(&self.text[gap(g)]);
                    }
                    next_gap = next_gap.max(i + 1);
                    last = i as isize;
                    out.push_str(&self.block_in_place(block, &ranges[i]));
                }
                None => out.push_str(&self.block_elsewhere(block)),
            }
        }
        for g in next_gap..=n {
            out.push_str(&self.text[gap(g)]);
        }
        out
    }

    /// A block that is where it was.
    fn block_in_place(&mut self, block: &Block, range: &Range<usize>) -> String {
        match block {
            Block::Paragraph(p) => {
                if let Some(op) = self.paras.get(&range_key(range)).copied() {
                    if para_unchanged(p, op) && !self.needs_references(p) {
                        return self.text[range.clone()].to_owned();
                    }
                    if let Some(out) = self.rewrite_in_place(p, op) {
                        return out;
                    }
                }
                self.fresh_paragraph(p)
            }
            Block::Table(t) => self.table_in_place(t, range),
        }
    }

    /// A block with no place of its own in the original: new, moved, the
    /// second half of a split.
    fn block_elsewhere(&mut self, block: &Block) -> String {
        match block {
            Block::Paragraph(p) => {
                if let Some(source) = &p.source
                    && let Some(op) = self.paras.get(&range_key(&source.range)).copied()
                    && para_unchanged(p, op)
                    && !self.needs_references(p)
                    && let Some(bytes) = self.slice(&source.range)
                {
                    return bytes.to_owned();
                }
                self.fresh_paragraph(p)
            }
            Block::Table(t) => {
                if let Some(range) = &t.source
                    && self.tables.contains_key(&range_key(range))
                    && self.slice(range).is_some()
                {
                    return self.table_in_place(t, range);
                }
                self.table_from_model(t)
            }
        }
    }

    // -- paragraphs -------------------------------------------------------

    /// The `sectPr` of a section: its bytes as read, with what changed
    /// written again and the references it lacks put in; or, for a section
    /// made here, written from the model.
    fn section_xml(&self, section: &Arc<Section>) -> String {
        let refs = self.new_refs.get(&section_key(section));
        if let Some(range) = &section.source
            && let Some(bytes) = self.slice(range)
            && is_element(bytes, "sectPr")
        {
            let mut xml = match self.orig_sections.get(&range_key(range)) {
                Some(then) if **then != **section => section::patch(&self.w, bytes, then, section),
                _ => bytes.to_owned(),
            };
            if let Some(changes) = self.ref_changes.get(&section_key(section)) {
                xml = stories::with_reference_changes(&xml, &self.w, &self.r, changes);
            }
            if let Some(refs) = refs {
                xml = stories::with_references(&xml, refs);
            }
            return xml;
        }
        let xml = section::from_model(&self.w, section, refs.map_or("", String::as_str));
        // A tracked change of the page setup of a section made here (the file
        // had none for the last section) is written too.
        if section.was.as_ref().is_some_and(|w| !w.rejected) {
            let then = Section {
                was: None,
                ..(**section).clone()
            };
            return section_track::patch_record(&self.w, &xml, xml.clone(), &then, section);
        }
        xml
    }

    /// The section edit that takes a paragraph's `pPr` from what it carried
    /// to what it carries.
    fn section_edit(&self, now: &Option<Arc<Section>>, then: &Option<Arc<Section>>) -> SectionEdit {
        match (now, then) {
            (None, None) => SectionEdit::Keep,
            (None, Some(_)) => SectionEdit::Remove,
            (Some(a), Some(b)) if a == b && !self.has_reference_work(a) => SectionEdit::Keep,
            (Some(a), _) => SectionEdit::Set(self.section_xml(a)),
        }
    }

    /// The section gets header or footer references written into it, or
    /// taken out of it.
    fn has_reference_work(&self, section: &Arc<Section>) -> bool {
        let key = section_key(section);
        self.new_refs.contains_key(&key) || self.ref_changes.contains_key(&key)
    }

    /// The paragraph carries a section that gets header or footer
    /// references written into it.
    fn needs_references(&self, p: &Paragraph) -> bool {
        p.section
            .as_ref()
            .is_some_and(|s| self.has_reference_work(s))
    }

    /// A paragraph that was where it was and has changed: its start tag, its
    /// `pPr` with the changed properties and the runs spliced. `None` if
    /// the bytes do not fit the model (the caller writes it from the model).
    fn rewrite_in_place(&mut self, model: &Paragraph, op: &Paragraph) -> Option<String> {
        let osrc = op.source.as_ref()?;
        let range = osrc.range.clone();
        let element = self.slice(&range)?;
        let (open_end, close_start) = inner(element);
        let empty = open_end == close_start && element[..open_end].ends_with("/>");
        let qname = qualified_name(element).to_owned();
        let start_tag = if empty {
            format!("{}>", &element[..open_end - 2])
        } else {
            element[..open_end].to_owned()
        };
        let ppr_span = children(element).into_iter().find(|c| c.name == "pPr");
        let content_start = ppr_span.as_ref().map_or(open_end, |c| c.end);
        let content_end = close_start;
        let ppr_old = ppr_span.as_ref().map(|c| &element[c.start..c.end]);

        // The runs of the original, as units of bytes with gaps between.
        let mut units: Vec<Unit> = Vec::new();
        let mut at = range.start + content_start;
        let limit = range.start + content_end;
        for (i, run) in osrc.runs.iter().enumerate() {
            let span = run.parent.clone().unwrap_or_else(|| run.range.clone());
            if let Some(last) = units.last_mut()
                && run.parent.is_some()
                && last.range == span
            {
                last.children.push(i);
                continue;
            }
            if span.start < at || span.end > limit || span.start >= span.end {
                return None;
            }
            if run.parent.is_some() && (run.range.start < span.start || run.range.end > span.end) {
                return None;
            }
            at = span.end;
            units.push(Unit {
                range: span,
                children: vec![i],
                group: run.parent.is_some(),
            });
        }

        let section = self.section_edit(&model.section, &osrc.section);
        let mut src_mark = osrc.mark.clone();
        if op.base != model.base {
            rebase_look(&mut src_mark, &op.base, &model.base);
        }
        let changed = model.props != osrc.props
            || model.mark != src_mark
            || !matches!(section, SectionEdit::Keep);
        let ppr = if changed {
            ppr_patch(
                &self.w,
                ppr_old,
                &osrc.props,
                &model.props,
                Some(
                    self.document
                        .styles
                        .paragraph_look(model.props.style.as_deref())
                        .0,
                ),
                &src_mark,
                &model.mark,
                &model.base,
                section,
                false,
            )
            .unwrap_or_default()
        } else {
            ppr_old.unwrap_or_default().to_owned()
        };
        // Records of tracked changes the paragraph has lost (accepted) or
        // gained (a split paragraph's mark).
        let ppr = track::edit_marks(&self.w, &ppr, &osrc.changes, &model.changes);
        let ppr = self.with_para_records(ppr, model);

        let mut gaps: Vec<Range<usize>> = Vec::with_capacity(units.len() + 1);
        let mut from = range.start + content_start;
        for unit in &units {
            gaps.push(from..unit.range.start);
            from = unit.range.end;
        }
        gaps.push(from..limit);
        let mut content = self.rewrite_runs(model, osrc, &units, gaps)?;
        // No change of formatting is recorded: none of the runs (a paragraph
        // joined to this one brings its own) may carry a record of one.
        if !model.changes.formatting {
            content = track::without_elements(&content, "rPrChange");
        }
        let end_tag = format!("</{qname}>");
        Some(format!("{start_tag}{ppr}{content}{end_tag}"))
    }

    /// The content of a changed paragraph: the original bytes between the
    /// runs, the runs as read, changed or gone, and the runs made here.
    fn rewrite_runs(
        &mut self,
        model: &Paragraph,
        osrc: &ParaSource,
        units: &[Unit],
        gaps: Vec<Range<usize>>,
    ) -> Option<String> {
        let m = units.len();
        let mut unit_of = vec![0usize; osrc.runs.len()];
        for (u, unit) in units.iter().enumerate() {
            for &i in &unit.children {
                unit_of[i] = u;
            }
        }
        let index_of: HashMap<RunKey, usize> = osrc
            .runs
            .iter()
            .enumerate()
            .map(|(i, r)| (run_key(r), i))
            .collect();

        // Which runs stand for which original runs: the first claim in
        // order; anything else is made here or a piece of a split.
        #[derive(Clone, Copy)]
        enum Act {
            InPlace(usize),
            Elsewhere,
        }
        let mut acts = Vec::with_capacity(model.runs.len());
        let mut last: isize = -1;
        for run in &model.runs {
            let claim = run
                .source
                .as_ref()
                .and_then(|s| {
                    index_of
                        .get(&run_key(s))
                        .copied()
                        .filter(|&i| *osrc.runs[i] == **s)
                })
                .filter(|&i| i as isize > last);
            match claim {
                Some(i) => {
                    last = i as isize;
                    acts.push(Act::InPlace(i));
                }
                None => acts.push(Act::Elsewhere),
            }
        }

        // Runs that came out of one `<w:r>` and are all there, in order and
        // as read, are copied as that element.
        let mut skip = vec![false; model.runs.len()];
        let mut whole = vec![false; model.runs.len()];
        for (u, unit) in units.iter().enumerate() {
            if !unit.group {
                continue;
            }
            let members: Vec<(usize, usize)> = acts
                .iter()
                .enumerate()
                .filter_map(|(j, a)| match a {
                    Act::InPlace(i) if unit_of[*i] == u => Some((j, *i)),
                    _ => None,
                })
                .collect();
            let intact = members.len() == unit.children.len()
                && members.iter().enumerate().all(|(n, (j, i))| {
                    *i == unit.children[n]
                        && (n == 0 || *j == members[n - 1].0 + 1)
                        && self.unchanged(&model.runs[*j], &osrc.runs[*i], &model.base)
                });
            if intact {
                whole[members[0].0] = true;
                for (j, _) in &members[1..] {
                    skip[*j] = true;
                }
            }
        }

        let wrapper_links: Vec<Option<Arc<Link>>> = (0..=m)
            .map(|g| {
                units
                    .get(g)
                    .and_then(|u| osrc.runs.get(u.children[0]))
                    .and_then(|r| r.link.clone())
            })
            .collect();
        let mut em = Em {
            text: self.text,
            gaps,
            consumed: vec![0; m + 1],
            out: String::new(),
            open: Vec::new(),
            suspended: Vec::new(),
            dropped: Vec::new(),
            wrapper_links,
        };
        let mut k = 0usize;
        let mut after: Option<Option<Arc<Link>>> = None;
        for (j, run) in model.runs.iter().enumerate() {
            if skip[j] {
                continue;
            }
            match acts[j] {
                Act::InPlace(i) => {
                    let u = unit_of[i];
                    if u + 1 != k {
                        for g in k..=u {
                            em.gap(g);
                        }
                        k = u + 1;
                    }
                    let original = &osrc.runs[i];
                    let relinked = run.link != original.link;
                    // Accepted: out of the insertion's wrapper.
                    let reinserted = inserted_of(run).map(|c| c.id)
                        != original.annotation.as_ref().and_then(|a| match a {
                            Annotation::Inserted(c) => Some(c.id),
                            _ => None,
                        });
                    if !relinked && !reinserted {
                        em.reopen();
                    }
                    let bytes = if whole[j] {
                        self.slice(&units[u].range)?.to_owned()
                    } else if original.parent.is_none()
                        && self.unchanged(run, original, &model.base)
                    {
                        self.slice(&original.range)?.to_owned()
                    } else {
                        self.run_from_origin(run, original, &model.base)?
                    };
                    if relinked || reinserted {
                        let w = self.w.clone();
                        let bytes = em.in_insertion(inserted_of(run), &run.link, bytes, &w);
                        let mut opener = |link: &Link| self.hyperlink_open(link);
                        em.place(&run.link, &bytes, &w, &mut opener);
                    } else {
                        em.out.push_str(&bytes);
                    }
                    after = Some(run.link.clone());
                }
                Act::Elsewhere => {
                    let Some(bytes) = self.run_xml(run, &model.base) else {
                        continue;
                    };
                    let w = self.w.clone();
                    em.leave_after(&run.link, &after, k);
                    let bytes = em.in_insertion(inserted_of(run), &run.link, bytes, &w);
                    let mut opener = |link: &Link| self.hyperlink_open(link);
                    em.place(&run.link, &bytes, &w, &mut opener);
                    after = None;
                }
            }
        }
        for g in k..=m {
            em.gap(g);
        }
        let out = track::without_empty_wrappers(&self.w, &em.out);
        Some(self.join_links(out))
    }

    /// Hyperlinks written here that follow each other with nothing between
    /// them, to the same place, are one.
    fn join_links(&self, mut out: String) -> String {
        let open = format!("<{}hyperlink", self.w);
        let close = format!("</{}hyperlink>", self.w);
        for opener in &self.openers {
            let joint = format!("{close}{opener}");
            let mut from = 0;
            while let Some(i) = out[from..].find(&joint) {
                let at = from + i;
                // The hyperlink that closes there has the same opening tag.
                let same = out[..at]
                    .rfind(&open)
                    .is_some_and(|start| out[start..].starts_with(opener.as_str()));
                if same {
                    out.replace_range(at..at + joint.len(), "");
                    from = at;
                } else {
                    from = at + joint.len();
                }
            }
        }
        out
    }

    /// A paragraph written from the model, with no element to start from
    /// except what its runs carry.
    fn fresh_paragraph(&mut self, p: &Paragraph) -> String {
        let styles = self.document.styles.clone();
        let mut style_props = styles.paragraph_look(p.props.style.as_deref()).0.clone();
        style_props.style = None;
        let section = match &p.section {
            Some(section) => SectionEdit::Set(self.section_xml(section)),
            None => SectionEdit::Keep,
        };
        let ppr = ppr_patch(
            &self.w,
            None,
            &style_props,
            &p.props,
            None,
            &p.base,
            &p.mark,
            &p.base,
            section,
            self.in_cell > 0,
        )
        .unwrap_or_default();
        let w = self.w.clone();
        let ppr = track::edit_marks(&w, &ppr, &aster_writer::ParaChanges::default(), &p.changes);
        let ppr = self.with_para_records(ppr, p);
        let mut out = format!("<{w}p>{ppr}");
        let mut i = 0;
        while i < p.runs.len() {
            let link = p.runs[i].link.clone();
            let mut j = i;
            let mut group = String::new();
            // The insertion whose wrapper is open in `group`.
            let mut open: Option<Change> = None;
            while j < p.runs.len() && p.runs[j].link == link {
                if let Some(bytes) = self.run_xml(&p.runs[j], &p.base) {
                    let now = inserted_of(&p.runs[j]);
                    // A field is wrapped inside, run by run.
                    if let Some(change) = now
                        && bytes.starts_with(&format!("<{w}fldSimple"))
                    {
                        if let Some(change) = open.take() {
                            group.push_str(&track::wrapper_close(&w, &change));
                        }
                        group.push_str(&track::wrap(&w, change, &bytes));
                        j += 1;
                        continue;
                    }
                    if open.as_ref().map(|c| c.id) != now.map(|c| c.id) {
                        if let Some(change) = open.take() {
                            group.push_str(&track::wrapper_close(&w, &change));
                        }
                        if let Some(change) = now {
                            group.push_str(&track::wrapper_open(&w, change));
                            open = Some(change.clone());
                        }
                    }
                    group.push_str(&bytes);
                }
                j += 1;
            }
            if let Some(change) = open.take() {
                group.push_str(&track::wrapper_close(&w, &change));
            }
            match link {
                Some(link) if !group.is_empty() => {
                    out.push_str(&self.hyperlink_open(&link));
                    out.push_str(&group);
                    out.push_str(&format!("</{w}hyperlink>"));
                }
                _ => out.push_str(&group),
            }
            i = j;
        }
        out.push_str(&format!("</{w}p>"));
        if !p.changes.formatting {
            out = track::without_elements(&out, "rPrChange");
        }
        out
    }

    // -- runs -------------------------------------------------------------

    /// `rpr`, a run's properties, with the record of the run's tracked
    /// formatting change: what the run looked like before.
    fn with_run_record(&self, rpr: String, run: &aster_writer::Run, base: &RunLook) -> String {
        let Some(was) = run.was.as_deref() else {
            return rpr;
        };
        let Some(change) = was.change.as_deref() else {
            return rpr;
        };
        let src = self.styled(base, &was.style);
        let before = rpr_patch(&self.w, None, &src, &None, &was.look, &was.style, base);
        track::with_run_record(&self.w, &rpr, change, &before)
    }

    /// `ppr`, a paragraph's properties (or nothing), with the records of its
    /// tracked formatting change: the properties and the mark's look it had.
    fn with_para_records(&self, ppr: String, p: &Paragraph) -> String {
        let Some(was) = p.changes.was.as_deref() else {
            return ppr;
        };
        let w = &self.w;
        let props = was
            .props
            .as_ref()
            .zip(was.change.as_deref())
            .map(|(old, change)| {
                let mut style = self
                    .document
                    .styles
                    .paragraph_look(old.style.as_deref())
                    .0
                    .clone();
                style.style = None;
                let xml = ppr_patch(
                    w,
                    None,
                    &style,
                    old,
                    None,
                    &p.base,
                    &p.base,
                    &p.base,
                    SectionEdit::Keep,
                    self.in_cell > 0,
                )
                .unwrap_or_else(|| format!("<{w}pPr/>"));
                (change, xml)
            });
        let mark = was
            .mark
            .as_ref()
            .zip(was.mark_change.as_deref())
            .map(|(old, change)| {
                (
                    change,
                    rpr_patch(w, None, &p.base, &None, old, &None, &p.base),
                )
            });
        track::with_para_records(
            w,
            &ppr,
            props.as_ref().map(|(c, xml)| (*c, xml.as_str())),
            mark.as_ref().map(|(c, xml)| (*c, xml.as_str())),
        )
    }

    /// The opening tag of a hyperlink element for `link`.
    fn hyperlink_open(&mut self, link: &Link) -> String {
        let w = self.w.clone();
        let mut tag = format!("<{w}hyperlink");
        if let Some(anchor) = link.target.strip_prefix('#') {
            tag.push_str(&format!(" {w}anchor=\"{}\"", escape_attribute(anchor)));
        } else {
            let id = self.rels.hyperlink(&link.target);
            tag.push_str(&format!(" {}id=\"{id}\"", self.r));
        }
        if let Some(tip) = &link.tooltip {
            tag.push_str(&format!(" {w}tooltip=\"{}\"", escape_attribute(tip)));
        }
        tag.push_str(&format!(" {w}history=\"1\">"));
        self.openers.insert(tag.clone());
        tag
    }

    /// A run written wherever the paragraph now has it: from the bytes it
    /// was read from if it has any, otherwise from the model.
    fn run_xml(&mut self, run: &aster_writer::Run, base: &RunLook) -> Option<String> {
        let origin = run
            .source
            .as_ref()
            .and_then(|s| self.runs.get(&run_key(s)).copied().filter(|o| **o == **s))
            // A drawing pasted from another file that happens to have the
            // same place in its file is not the drawing found here.
            .filter(
                |origin| match (&run.kind, self.drawings.get(&run_key(origin))) {
                    (Inline::Drawing(now), Some(then)) => boxes::same_drawing(then, now),
                    _ => true,
                },
            );
        match origin {
            Some(origin) => self.run_from_origin(run, origin, base),
            None => self.run_from_model(run, base),
        }
    }

    /// A run read from the file: its element with the look patched and the
    /// text written again, or its bytes as they were.
    fn run_from_origin(
        &mut self,
        run: &aster_writer::Run,
        origin: &RunSource,
        base: &RunLook,
    ) -> Option<String> {
        let element = self.slice(&origin.range)?;
        // A text box whose text was edited: its element with the content
        // spliced (see `boxes.rs`).
        let boxed = self
            .box_change(run, &run_key(origin))
            .map(|(then, now)| (then.clone(), now.clone()));
        let patched;
        let element = match &boxed {
            Some((then, now)) => {
                patched = self.with_box_text(&origin.range, then, now);
                patched.as_str()
            }
            None => element,
        };
        if matches!(run.kind, Inline::Marker) {
            return (!element.is_empty() && is_balanced(element)).then(|| element.to_owned());
        }
        let same = self.unchanged(run, origin, base);
        // The same drawing a second time (a copy pasted in the same file):
        // its bytes are written again, with an id of its own. It points at
        // the same image part, which is stored once.
        let duplicate = matches!(run.kind, Inline::Drawing(_))
            && !self.written_drawings.insert(run_key(origin));
        let mut src_look = self.effective(origin, base);
        if run.style != origin.style {
            // A character style given or taken: the look the run had is
            // compared with what the new style makes of it, so that what
            // the style itself says is not written again as direct
            // formatting.
            src_look = self.restyled(&src_look, &origin.style, &run.style, base);
        }
        let (start_tag, qname, rpr_old, content) = match &origin.parent {
            None => {
                if !is_element(element, "r") {
                    return None;
                }
                let (open, close) = inner(element);
                let kids = children(element);
                let rpr = kids
                    .iter()
                    .find(|c| c.name == "rPr")
                    .map(|c| &element[c.start..c.end]);
                let content: String = kids
                    .iter()
                    .filter(|c| c.name != "rPr" && c.name != "lastRenderedPageBreak")
                    .map(|c| &element[c.start..c.end])
                    .collect();
                if same {
                    return Some(if duplicate {
                        self.renumbered(element)
                    } else {
                        element.to_owned()
                    });
                }
                let _ = close;
                (
                    element[..open].to_owned(),
                    qualified_name(element).to_owned(),
                    rpr,
                    content,
                )
            }
            Some(parent) => {
                let pelement = self.slice(parent)?;
                if !is_element(pelement, "r") {
                    return None;
                }
                let (open, _) = inner(pelement);
                let rpr = children(pelement)
                    .into_iter()
                    .find(|c| c.name == "rPr")
                    .map(|c| &pelement[c.start..c.end]);
                (
                    pelement[..open].to_owned(),
                    qualified_name(pelement).to_owned(),
                    rpr,
                    element.to_owned(),
                )
            }
        };
        let rpr = if same {
            rpr_old.unwrap_or_default().to_owned()
        } else {
            rpr_patch(
                &self.w,
                rpr_old,
                &src_look,
                &origin.style,
                &run.look,
                &run.style,
                base,
            )
        };
        let rpr = self.with_run_record(rpr, run, base);
        let content = if run.is_text() {
            self.text_element(&run.text)
        } else if let Some((then, now)) = self.drawing_change(run, origin) {
            let (then, now) = (then.clone(), now.clone());
            // A shape that was given text: its `wps:txbx`, written here
            // from the model.
            let text = match &now.content {
                DrawingContent::TextBox(text_box) if shapes::text_added(&then, &now) => {
                    self.shape_text_xml(&content, text_box)
                }
                _ => None,
            };
            drawing::patch_drawing(&content, &then, &now, text.as_deref())
        } else {
            content
        };
        let content = if duplicate {
            self.renumbered(&content)
        } else {
            content
        };
        Some(format!("{start_tag}{rpr}{content}</{qname}>"))
    }

    /// What a run in a paragraph with base look `base` looks like with the
    /// character style `style` and nothing of its own: the style sets what
    /// differs from the document defaults.
    fn styled(&self, base: &RunLook, style: &Option<Arc<str>>) -> RunLook {
        let styles = &self.document.styles;
        let mut look = base.clone();
        let Some(style) = style.as_deref().and_then(|id| styles.get(id)) else {
            return look;
        };
        let (set, default) = (&style.run, &styles.default_run);
        macro_rules! field {
            ($($f:ident),+) => {
                $( if set.$f != default.$f { look.$f = set.$f.clone(); } )+
            };
        }
        field!(
            font,
            east_asian_font,
            size,
            bold,
            italic,
            underline,
            strike,
            double_strike,
            color,
            highlight,
            shading,
            position,
            caps,
            small_caps,
            hidden,
            spacing,
            scale,
            raise
        );
        look
    }

    /// `look`, a run's look under character style `from`, as it would be
    /// under `to`: what `from` set (and the look still has) goes back to the
    /// base, then what `to` sets is applied to what is left at the base.
    /// What the run has of its own stays, which is why only values equal to
    /// the base or to `from` are touched.
    fn restyled(
        &self,
        look: &RunLook,
        from: &Option<Arc<str>>,
        to: &Option<Arc<str>>,
        base: &RunLook,
    ) -> RunLook {
        let styles = &self.document.styles;
        let default = &styles.default_run;
        let mut out = look.clone();
        macro_rules! fields {
            ($($f:ident),+) => {
                $(
                    if let Some(style) = from.as_deref().and_then(|id| styles.get(id))
                        && style.run.$f != default.$f
                        && out.$f == style.run.$f
                    {
                        out.$f = base.$f.clone();
                    }
                    if let Some(style) = to.as_deref().and_then(|id| styles.get(id))
                        && style.run.$f != default.$f
                        && out.$f == base.$f
                    {
                        out.$f = style.run.$f.clone();
                    }
                )+
            };
        }
        fields!(
            font,
            east_asian_font,
            size,
            bold,
            italic,
            underline,
            strike,
            double_strike,
            color,
            highlight,
            shading,
            position,
            caps,
            small_caps,
            hidden,
            spacing,
            scale,
            raise
        );
        out
    }

    fn text_element(&self, text: &str) -> String {
        let w = &self.w;
        format!("<{w}t xml:space=\"preserve\">{}</{w}t>", escape(text))
    }

    /// A run that was not read: written from the model. Things that need
    /// their original bytes (a drawing, a ruby) cannot be.
    fn run_from_model(&mut self, run: &aster_writer::Run, base: &RunLook) -> Option<String> {
        let w = self.w.clone();
        let w = &w;
        let content = match &run.kind {
            Inline::Text => self.text_element(&run.text),
            Inline::Tab => format!("<{w}tab/>"),
            Inline::Break(Break::Line) => format!("<{w}br/>"),
            Inline::Break(Break::Page) => format!("<{w}br {w}type=\"page\"/>"),
            Inline::Break(Break::Column) => format!("<{w}br {w}type=\"column\"/>"),
            // A note's own mark, at the head of the note.
            Inline::Footnote(id) if self.in_note == Some((false, *id)) => {
                format!("<{w}footnoteRef/>")
            }
            Inline::Endnote(id) if self.in_note == Some((true, *id)) => {
                format!("<{w}endnoteRef/>")
            }
            Inline::Footnote(id) => format!("<{w}footnoteReference {w}id=\"{id}\"/>"),
            Inline::Endnote(id) => format!("<{w}endnoteReference {w}id=\"{id}\"/>"),
            Inline::PageNumber(field) => {
                let instruction = match field {
                    aster_writer::PageField::Page => "PAGE",
                    aster_writer::PageField::PageCount => "NUMPAGES",
                    aster_writer::PageField::SectionPages => "SECTIONPAGES",
                };
                let shown = if run.text.trim().is_empty() {
                    "1"
                } else {
                    run.text.as_str()
                };
                let src = self.styled(base, &run.style);
                let rpr = rpr_patch(w, None, &src, &None, &run.look, &run.style, base);
                return Some(format!(
                    "<{w}fldSimple {w}instr=\" {instruction} \"><{w}r>{rpr}{}</{w}r></{w}fldSimple>",
                    self.text_element(shown)
                ));
            }
            Inline::Drawing(drawing) => match &drawing.content {
                DrawingContent::Picture(picture) => self.picture_xml(drawing, picture)?,
                DrawingContent::TextBox(text_box) => self.text_box_xml(drawing, text_box)?,
                DrawingContent::Graphic(Graphic::Shape(shape)) => {
                    self.new_shape_xml(drawing, shape)?
                }
                _ => return None,
            },
            Inline::Marker => return self.marker_xml(run, base),
            Inline::Ruby(_) => {
                return None;
            }
        };
        Some(self.run_with(run, base, &content))
    }

    /// `<w:r>` with the look of `run` (against `base`) around `content`.
    fn run_with(&self, run: &aster_writer::Run, base: &RunLook, content: &str) -> String {
        let w = &self.w;
        let src = self.styled(base, &run.style);
        let rpr = rpr_patch(w, None, &src, &None, &run.look, &run.style, base);
        let rpr = self.with_run_record(rpr, run, base);
        format!("<{w}r>{rpr}{content}</{w}r>")
    }

    /// A marker made here: a tracked deletion with its text, or an end of a
    /// comment's range, or the reference to the comment. Nothing else is
    /// made here.
    fn marker_xml(&mut self, run: &aster_writer::Run, base: &RunLook) -> Option<String> {
        let w = self.w.clone();
        let w = &w;
        if let Some(annotation) = run.annotation.as_ref()
            && !matches!(annotation, Annotation::Deleted(_) | Annotation::Inserted(_))
            && let Some(element) = self.bookmark_element(annotation)
        {
            return Some(element);
        }
        match run.annotation.as_ref()? {
            Annotation::Deleted(deleted) => {
                let mut content = String::new();
                for part in deleted.shown(base) {
                    // A picture is written as the run it is, from the
                    // bytes it was read from or from the model.
                    if matches!(part.kind, Inline::Drawing(_)) {
                        if let Some(bytes) = self.run_xml(&part, base) {
                            content.push_str(&bytes);
                        }
                        continue;
                    }
                    let element = match part.kind {
                        Inline::Text => format!(
                            "<{w}delText xml:space=\"preserve\">{}</{w}delText>",
                            escape(&part.text)
                        ),
                        Inline::Tab => format!("<{w}tab/>"),
                        Inline::Break(Break::Line) => format!("<{w}br/>"),
                        _ => continue,
                    };
                    content.push_str(&self.run_with(&part, base, &element));
                }
                Some(track::deletion(
                    w,
                    &deleted.change,
                    deleted.inside.as_deref(),
                    &content,
                ))
            }
            Annotation::CommentStart(id) => Some(format!("<{w}commentRangeStart {w}id=\"{id}\"/>")),
            Annotation::CommentEnd(id) => Some(format!("<{w}commentRangeEnd {w}id=\"{id}\"/>")),
            Annotation::CommentReference(id) => {
                let style = self
                    .document
                    .styles
                    .get("CommentReference")
                    .map(|_| format!("<{w}rPr><{w}rStyle {w}val=\"CommentReference\"/></{w}rPr>"))
                    .unwrap_or_default();
                Some(format!(
                    "<{w}r>{style}<{w}commentReference {w}id=\"{id}\"/></{w}r>"
                ))
            }
            _ => None,
        }
    }

    /// The element of a bookmark or field marker made here.
    fn bookmark_element(&mut self, annotation: &Annotation) -> Option<String> {
        let (text, document) = (self.text, self.document);
        let ids = self.bookmark_ids.get_or_insert_with(|| {
            bookmark::BookmarkIds::new(
                text,
                aster_writer::edit::bookmark::max_bookmark_id(document),
            )
        });
        bookmark::element(&self.w, annotation, &mut |id| ids.id(id))
    }
}

// ---------------------------------------------------------------------------
// Pictures made here
// ---------------------------------------------------------------------------

impl Saver<'_> {
    /// `content` with the `wp:docPr` ids it has replaced by a new one (ids
    /// must be different in a document).
    fn renumbered(&mut self, content: &str) -> String {
        let mut out = content.to_owned();
        for span in find_all(content, "docPr").into_iter().rev() {
            self.next_docpr += 1;
            let tag = set_attribute(
                &out[span.start..span.end],
                "id",
                &self.next_docpr.to_string(),
            );
            out.replace_range(span.start..span.end, &tag);
        }
        self.own_charts(&out)
    }

    /// `content` where each chart it shows (`c:chart` of the older kind,
    /// `cx:chart` of the newer one) is a copy of a chart part of its own:
    /// the same bytes as the part it was read from, and a relationship to
    /// it (the workbook, style and colours of the chart are copied with it
    /// when the package is written, see `copy_part`). Two drawings that
    /// share a chart part are not valid in Word, and editing or deleting one
    /// of them would change or break the other.
    fn own_charts(&mut self, content: &str) -> String {
        let mut out = content.to_owned();
        let id_name = format!("{}id", self.r);
        // The part this saver writes is in the main part's folder.
        let base = format!("{}x", self.media.dir.trim_end_matches("media/"));
        for span in find_all(content, "chart").into_iter().rev() {
            let element = &content[span.start..span.end];
            let Some(id) = attribute(element, &id_name) else {
                continue;
            };
            let Some(rel) = find_all(&self.rels.text, "Relationship")
                .into_iter()
                .map(|s| self.rels.text[s.start..s.end].to_owned())
                .find(|xml| attribute(xml, "Id").as_deref() == Some(id.as_str()))
            else {
                continue;
            };
            let (Some(kind), Some(target)) = (attribute(&rel, "Type"), attribute(&rel, "Target"))
            else {
                continue;
            };
            let external = attribute(&rel, "TargetMode")
                .is_some_and(|mode| mode.eq_ignore_ascii_case("External"));
            if external || !(kind.ends_with("/chart") || kind.ends_with("/chartEx")) {
                continue;
            }
            let part = crate::package::resolve(&base, &target);
            let copy = unused_name(&part, &mut self.media.taken);
            let file = copy.rsplit('/').next().unwrap_or(&copy);
            let new_target = match target.rsplit_once('/') {
                Some((dir, _)) => format!("{dir}/{file}"),
                None => file.to_owned(),
            };
            let new_id = self.rels.add_typed(&kind, &new_target, false);
            self.media.chart_copies.push((part, copy));
            let tag = set_attribute(element, &id_name, &new_id);
            out.replace_range(span.start..span.end, &tag);
        }
        out
    }

    /// The relationship and file name of a picture the file already has
    /// with exactly these bytes, so that a copy of a picture does not store
    /// the image a second time.
    fn existing_image(&self, image: &Arc<[u8]>) -> Option<(String, String)> {
        let key = self
            .drawings
            .iter()
            .filter(|(_, d)| {
                matches!(&d.content, DrawingContent::Picture(p)
                    if Arc::ptr_eq(&p.image, image) || p.image == *image)
            })
            .map(|(key, _)| *key)
            .min()?;
        let element = self.text.get(key.0..key.1)?;
        let id = drawing::first_attribute(element, "blip", &format!("{}embed", self.r))?;
        let target = find_all(&self.rels.text, "Relationship")
            .into_iter()
            .map(|span| &self.rels.text[span.start..span.end])
            .find(|xml| attribute(xml, "Id").as_deref() == Some(id.as_str()))
            .and_then(|xml| attribute(xml, "Target"))?;
        Some((id, target))
    }

    /// The relationship and part name for `image`, made on first use.
    /// `None` for bytes that are not in a format Word opens.
    fn image_rel(&mut self, image: &Arc<[u8]>) -> Option<(String, String)> {
        let format = image_format(image)?;
        if let Some(found) = self.existing_image(image) {
            return Some(found);
        }
        if let Some(&at) = self.media.by_bytes.get(image) {
            let item = &self.media.items[at];
            return Some((item.rel_id.clone(), item.part.clone()));
        }
        let extension = format.extension();
        // The first number no part of any extension has.
        let part = (1..)
            .map(|n| format!("{}image{n}", self.media.dir))
            .find(|stem| {
                let stem = stem.to_ascii_lowercase();
                !self.media.taken.iter().any(|t| {
                    t.strip_prefix(&stem)
                        .is_some_and(|rest| rest.starts_with('.'))
                })
            })
            .map(|stem| format!("{stem}.{extension}"))
            .expect("some number is free");
        let target = part.rsplit('/').next().unwrap_or(&part);
        let target = format!("media/{target}");
        let rel_id = self.rels.add("image", &target, false);
        self.media.taken.insert(part.to_ascii_lowercase());
        self.media
            .by_bytes
            .insert(image.clone(), self.media.items.len());
        self.media.items.push(NewImage {
            part: part.clone(),
            bytes: image.clone(),
            extension,
            content_type: format.content_type(),
            rel_id: rel_id.clone(),
        });
        Some((rel_id, part))
    }

    /// `<w:drawing>` for a picture made here, in the line or floating. The
    /// image is stored once however often it is used (and not at all again
    /// where the file already holds a picture with the same bytes).
    fn picture_xml(&mut self, drawing: &Drawing, picture: &Picture) -> Option<String> {
        let (rel_id, part) = self.image_rel(&picture.image)?;
        self.next_docpr += 1;
        let id = self.next_docpr;
        self.wrote_picture = true;
        let (w, wp, a, pic, r) = (
            self.w.clone(),
            self.wp.clone(),
            self.a.clone(),
            self.pic.clone(),
            self.r.clone(),
        );
        let (cx, cy) = (drawing.size.0.max(0), drawing.size.1.max(0));
        let file = part.rsplit('/').next().unwrap_or("image");
        let descr = drawing.alt.as_deref().map_or(String::new(), |alt| {
            format!(" descr=\"{}\"", escape_attribute(alt))
        });
        let mut crop = String::new();
        if picture.crop.iter().any(|c| *c > 0.0) {
            crop.push_str(&format!("<{a}srcRect"));
            for (name, share) in ["l", "t", "r", "b"].iter().zip(picture.crop) {
                let value = (share.clamp(0.0, 1.0) * 100_000.0).round() as i64;
                if value > 0 {
                    crop.push_str(&format!(" {name}=\"{value}\""));
                }
            }
            crop.push_str("/>");
        }
        let file = escape_attribute(file);
        let extent = format!(
            "<{wp}extent cx=\"{cx}\" cy=\"{cy}\"/><{wp}effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/>"
        );
        let tail = format!(
            "<{wp}docPr id=\"{id}\" name=\"Picture {id}\"{descr}/>\
<{wp}cNvGraphicFramePr><{a}graphicFrameLocks noChangeAspect=\"1\"/></{wp}cNvGraphicFramePr>\
<{a}graphic><{a}graphicData uri=\"{PIC_NS}\"><{pic}pic><{pic}nvPicPr>\
<{pic}cNvPr id=\"0\" name=\"{file}\"/><{pic}cNvPicPr/></{pic}nvPicPr>\
<{pic}blipFill><{a}blip {r}embed=\"{rel_id}\"/>{crop}<{a}stretch><{a}fillRect/></{a}stretch></{pic}blipFill>\
<{pic}spPr><{a}xfrm><{a}off x=\"0\" y=\"0\"/><{a}ext cx=\"{cx}\" cy=\"{cy}\"/></{a}xfrm>\
<{a}prstGeom prst=\"rect\"><{a}avLst/></{a}prstGeom></{pic}spPr></{pic}pic>\
</{a}graphicData></{a}graphic>"
        );
        let holder = match &drawing.float {
            Some(float) => drawing::anchor_xml(&wp, float, &extent, &tail),
            None => format!(
                "<{wp}inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">{extent}{tail}</{wp}inline>"
            ),
        };
        Some(format!("<{w}drawing>{holder}</{w}drawing>"))
    }
}

/// `content` with the size `then` of a drawing (in `wp:extent` and in the
/// `a:ext` of its transform) changed to `now`; other elements are as they
/// were.
fn patch_extent(content: &str, then: (i64, i64), now: (i64, i64)) -> String {
    let mut out = String::with_capacity(content.len());
    let mut at = 0;
    while let Some(i) = content[at..].find('<') {
        let start = at + i;
        let Some(len) = content[start..].find('>') else {
            break;
        };
        let tag = &content[start..start + len + 1];
        out.push_str(&content[at..start]);
        let name = qualified_name(tag);
        let local = name.rsplit(':').next().unwrap_or(name);
        let matches = (local == "extent" || local == "ext")
            && attribute(tag, "cx").as_deref() == Some(then.0.to_string().as_str())
            && attribute(tag, "cy").as_deref() == Some(then.1.to_string().as_str());
        if matches {
            let tag = set_attribute(tag, "cx", &now.0.to_string());
            out.push_str(&set_attribute(&tag, "cy", &now.1.to_string()));
        } else {
            out.push_str(tag);
        }
        at = start + len + 1;
    }
    out.push_str(&content[at..]);
    out
}

// ---------------------------------------------------------------------------
// Comparing the model with what was read
// ---------------------------------------------------------------------------

struct Unit {
    range: Range<usize>,
    /// Indexes into the paragraph's original runs.
    children: Vec<usize>,
    /// The runs are children of this `<w:r>` (the range is the `<w:r>`).
    group: bool,
}

/// The paragraph is what the file had: the same properties, mark, section
/// and runs, each as read.
fn para_unchanged(model: &Paragraph, op: &Paragraph) -> bool {
    let Some(osrc) = &op.source else {
        return false;
    };
    model.props == osrc.props
        && model.base == op.base
        && model.mark == osrc.mark
        && model.section == osrc.section
        && model.changes == osrc.changes
        && model.runs.len() == osrc.runs.len()
        && model.runs.iter().zip(&op.runs).all(|(run, orig)| {
            run.kind == orig.kind
                && run_same_run(run, orig)
                && run.source.as_ref().map(|s| run_key(s))
                    == orig.source.as_ref().map(|s| run_key(s))
        })
}

fn run_same_run(a: &aster_writer::Run, b: &aster_writer::Run) -> bool {
    a.text == b.text
        && a.look == b.look
        && a.style == b.style
        && a.link == b.link
        && a.annotation == b.annotation
}

/// The table has the rows and cells it was read with, as they were: the
/// same grid and properties, and in every row the same cells with the same
/// spans, merges, borders, shading, margins and alignment.
fn same_structure(model: &Table, ot: &Table) -> bool {
    model.columns == ot.columns
        && model.props == ot.props
        && model.track == ot.track
        && model.rows.len() == ot.rows.len()
        && model.rows.iter().zip(&ot.rows).all(|(r, o)| same_row(r, o))
}

fn row_props_equal(row: &Row, orow: &Row) -> bool {
    row.height == orow.height
        && row.header == orow.header
        && row.cant_split == orow.cant_split
        && row.grid_before == orow.grid_before
        && row.grid_after == orow.grid_after
        && row.inserted == orow.inserted
        && row.deleted == orow.deleted
        && row.track == orow.track
}

fn same_row(row: &Row, orow: &Row) -> bool {
    row.source.is_some()
        && row.source == orow.source
        && row_props_equal(row, orow)
        && row.cells.len() == orow.cells.len()
        && row.cells.iter().zip(&orow.cells).all(|(c, oc)| {
            c.source.is_some()
                && c.source == oc.source
                && c.span == oc.span
                && c.merge == oc.merge
                && c.borders == oc.borders
                && c.shading == oc.shading
                && c.margins == oc.margins
                && c.align == oc.align
                && c.track == oc.track
        })
}

/// Borders every cell has on all four sides, alike.
fn common_borders(table: &Table) -> Option<[Option<aster_writer::Border>; 4]> {
    let first = table.rows.first()?.cells.first()?.borders;
    let same = first[0].is_some()
        && first.iter().all(|b| *b == first[0])
        && table
            .rows
            .iter()
            .all(|r| r.cells.iter().all(|c| c.borders == first));
    same.then_some(first)
}

fn table_unchanged(model: &Table, ot: &Table) -> bool {
    same_structure(model, ot)
        && model.source == ot.source
        && model.rows.iter().zip(&ot.rows).all(|(r, o)| {
            r.cells
                .iter()
                .zip(&o.cells)
                .all(|(c, oc)| cell_unchanged(c, oc))
        })
}

fn cell_unchanged(cell: &aster_writer::Cell, ocell: &aster_writer::Cell) -> bool {
    cell.blocks.len() == ocell.blocks.len()
        && cell
            .blocks
            .iter()
            .zip(&ocell.blocks)
            .all(|(b, ob)| match (b, ob) {
                (Block::Paragraph(p), Block::Paragraph(op)) => {
                    p.source.as_ref().map(|s| range_key(&s.range))
                        == op.source.as_ref().map(|s| range_key(&s.range))
                        && para_unchanged(p, op)
                }
                (Block::Table(t), Block::Table(ot)) => table_unchanged(t, ot),
                _ => false,
            })
}

// ---------------------------------------------------------------------------
// Writing the bytes between runs
// ---------------------------------------------------------------------------

struct Wrapper {
    name: String,
    bytes: String,
    /// Where in the output its opening bytes start, and where its content
    /// does: a wrapper with nothing written since can be dropped.
    out_at: usize,
    body_at: usize,
    /// A hyperlink (or a field that is one): what runs inside have as link.
    link: Option<Arc<Link>>,
}

/// The output of a paragraph's content, with the wrappers the original bytes
/// have open at each point.
struct Em<'t> {
    text: &'t str,
    gaps: Vec<Range<usize>>,
    /// How much of each gap has been written already.
    consumed: Vec<usize>,
    out: String,
    open: Vec<Wrapper>,
    /// Wrappers closed for a run that does not belong inside them and not
    /// yet opened again.
    suspended: Vec<Wrapper>,
    /// Names of wrappers whose opening bytes were taken back out of the
    /// output while others inside them stayed: their closing tags are not
    /// written.
    dropped: Vec<String>,
    /// For a hyperlink opened in a gap: the link of the run that follows.
    wrapper_links: Vec<Option<Arc<Link>>>,
}

impl Em<'_> {
    fn reopen(&mut self) {
        for mut wrapper in std::mem::take(&mut self.suspended) {
            wrapper.out_at = self.out.len();
            self.out.push_str(&wrapper.bytes);
            wrapper.body_at = self.out.len();
            self.open.push(wrapper);
        }
    }

    fn close(&mut self, name: &str, bytes: &str) {
        if self.suspended.pop().is_some() {
            return;
        }
        if self.open.last().is_none_or(|w| w.name != name)
            && let Some(i) = self.dropped.iter().rposition(|n| n == name)
        {
            self.dropped.remove(i);
            return;
        }
        self.open.pop();
        self.out.push_str(bytes);
    }

    /// The bytes before original run `g` that have not been written.
    fn gap(&mut self, g: usize) {
        let Some(range) = self.gaps.get(g).cloned() else {
            return;
        };
        let start = range.start + self.consumed[g];
        let Some(bytes) = self.text.get(start..range.end) else {
            return;
        };
        let Some(toks) = tokens(bytes) else {
            self.reopen();
            self.out.push_str(bytes);
            return;
        };
        for tok in toks {
            match tok {
                Tok::Open(name, bytes) => {
                    self.reopen();
                    let bearing = matches!(local(name), "hyperlink" | "fldSimple");
                    let link = if bearing {
                        self.wrapper_links.get(g).cloned().flatten()
                    } else {
                        None
                    };
                    let out_at = self.out.len();
                    self.out.push_str(bytes);
                    self.open.push(Wrapper {
                        name: name.to_owned(),
                        bytes: bytes.to_owned(),
                        out_at,
                        body_at: self.out.len(),
                        link,
                    });
                }
                Tok::Close(name, bytes) => self.close(name, bytes),
                Tok::Other(bytes) => {
                    self.reopen();
                    self.out.push_str(bytes);
                }
                Tok::Space(bytes) => self.out.push_str(bytes),
            }
        }
        self.consumed[g] = range.end - range.start;
    }

    /// A run that is inside a tracked insertion (or is not) is about to be
    /// written with `link`: the insertion's wrapper is the innermost one
    /// around a run, so a linked run leaves it (the hyperlink goes outside
    /// and gets a wrapper of its own inside), and a run that is no longer
    /// inserted leaves it, staying in the hyperlink the wrapper holds.
    /// Gives back `bytes` in a wrapper of their own when the run needs one
    /// and has none open.
    fn in_insertion(
        &mut self,
        inserted: Option<&Change>,
        link: &Option<Arc<Link>>,
        bytes: String,
        w: &str,
    ) -> String {
        let open = self
            .open
            .iter()
            .rposition(|x| matches!(local(&x.name), "ins" | "moveTo"));
        if let Some(i) = open {
            // A hyperlink written inside the insertion, as some writers do.
            let link_inside = self.open[i + 1..].iter().any(|x| x.link.is_some());
            let same =
                inserted.is_some_and(|c| track::wrapper_is_for(w, &self.open[i].bytes, c.id));
            if same && (link.is_none() || link_inside) {
                return bytes;
            }
            if inserted.is_none() && link_inside {
                self.drop_wrapper(i);
            } else {
                self.step_out(i);
            }
        }
        match inserted {
            Some(change) => track::wrap(w, change, &bytes),
            None => bytes,
        }
    }

    /// Take back the opening bytes of the open wrapper `i`, keeping those
    /// inside it open; its closing tag will not be written.
    fn drop_wrapper(&mut self, i: usize) {
        let wrapper = self.open.remove(i);
        let len = wrapper.body_at - wrapper.out_at;
        self.out.replace_range(wrapper.out_at..wrapper.body_at, "");
        for inner in &mut self.open[i..] {
            inner.out_at -= len;
            inner.body_at -= len;
        }
        self.dropped.push(wrapper.name);
    }

    /// Close the open wrappers from `i` on (the one that is not written to
    /// gets nothing: it is dropped if nothing came into it), to be opened
    /// again if a later run belongs inside.
    fn step_out(&mut self, i: usize) {
        let popped: Vec<Wrapper> = self.open.drain(i..).collect();
        for wrapper in popped.iter().rev() {
            if self.out.len() == wrapper.body_at {
                self.out.truncate(wrapper.out_at);
            } else {
                self.out.push_str(&format!("</{}>", wrapper.name));
            }
        }
        self.suspended.splice(0..0, popped);
    }

    /// Leave the wrappers an original run ends inside, before a run that
    /// follows it and does not have its link.
    fn leave_after(
        &mut self,
        link: &Option<Arc<Link>>,
        after: &Option<Option<Arc<Link>>>,
        next: usize,
    ) {
        // It follows an original run that ends inside wrappers: leave them,
        // unless it has the same link.
        if let Some(previous) = after
            && previous != link
            && let Some(range) = self.gaps.get(next).cloned()
        {
            let start = range.start + self.consumed[next];
            if let Some(rest) = self.text.get(start..range.end) {
                let n = leading_closes(rest);
                if n > 0
                    && let Some(toks) = tokens(&rest[..n])
                {
                    for tok in toks {
                        match tok {
                            Tok::Close(name, b) => self.close(name, b),
                            Tok::Space(b) => self.out.push_str(b),
                            _ => {}
                        }
                    }
                    self.consumed[next] += n;
                }
            }
        }
    }

    /// Write a run with link `link` where the output is: out of a hyperlink
    /// that is not its own, in a hyperlink of its own if it has a link. A
    /// hyperlink left with nothing in it is not written.
    fn place(
        &mut self,
        link: &Option<Arc<Link>>,
        bytes: &str,
        w: &str,
        opener: &mut dyn FnMut(&Link) -> String,
    ) {
        // Inside a hyperlink that is not its own: step out of it.
        let in_suspended = self.suspended.iter().rposition(|w| w.link.is_some());
        let in_open = self.open.iter().rposition(|w| w.link.is_some());
        let mut wrap = link.is_some();
        match (in_suspended, in_open) {
            (Some(i), _) => {
                if &self.suspended[i].link == link {
                    self.reopen();
                    wrap = false;
                }
            }
            (None, Some(i)) => {
                if &self.open[i].link == link {
                    wrap = false;
                } else {
                    self.step_out(i);
                }
            }
            (None, None) => {}
        }
        match (wrap, link) {
            (true, Some(link)) => {
                self.out.push_str(&opener(link));
                self.out.push_str(bytes);
                self.out.push_str(&format!("</{w}hyperlink>"));
            }
            _ => self.out.push_str(bytes),
        }
    }
}

// ---------------------------------------------------------------------------
// Namespaces, lists
// ---------------------------------------------------------------------------

/// Declare a namespace on the root element.
fn add_namespace(text: &str, prefix: &str, uri: &str) -> String {
    let mut at = 0;
    while let Some(i) = text[at..].find('<') {
        let start = at + i;
        let next = text.as_bytes().get(start + 1).copied().unwrap_or(b'>');
        if next.is_ascii_alphabetic() || next == b'_' {
            let Some(end) = text[start..].find('>') else {
                break;
            };
            let end = start + end;
            let insert = if text[..end].ends_with('/') {
                end - 1
            } else {
                end
            };
            return format!(
                "{} xmlns:{prefix}=\"{uri}\"{}",
                &text[..insert],
                &text[insert..]
            );
        }
        at = start + 1;
    }
    text.to_owned()
}

fn format_name(format: &NumberFormat) -> String {
    match format {
        NumberFormat::Decimal => "decimal",
        NumberFormat::DecimalZero => "decimalZero",
        NumberFormat::LowerLetter => "lowerLetter",
        NumberFormat::UpperLetter => "upperLetter",
        NumberFormat::LowerRoman => "lowerRoman",
        NumberFormat::UpperRoman => "upperRoman",
        NumberFormat::Bullet => "bullet",
        NumberFormat::None => "none",
        NumberFormat::DecimalEnclosedCircle => "decimalEnclosedCircle",
        NumberFormat::DecimalFullWidth => "decimalFullWidth",
        NumberFormat::ChineseCounting => "chineseCounting",
        NumberFormat::ChineseLegal => "chineseLegalSimplified",
        NumberFormat::IdeographDigital => "ideographDigital",
        NumberFormat::IdeographTraditional => "ideographTraditional",
        NumberFormat::IdeographZodiac => "ideographZodiac",
        NumberFormat::Aiueo => "aiueoFullWidth",
        NumberFormat::Iroha => "irohaFullWidth",
        NumberFormat::Ordinal => "ordinal",
        NumberFormat::Other(name) => name,
    }
    .to_owned()
}

fn level_xml(index: usize, level: &ListLevel) -> String {
    let suffix = match level.suffix {
        Suffix::Tab => "",
        Suffix::Space => "<w:suff w:val=\"space\"/>",
        Suffix::Nothing => "<w:suff w:val=\"nothing\"/>",
    };
    let legal = if level.legal { "<w:isLgl/>" } else { "" };
    let restart = level
        .restart_after
        .map_or(String::new(), |n| format!("<w:lvlRestart w:val=\"{n}\"/>"));
    let linked = level.style.as_deref().map_or(String::new(), |s| {
        format!("<w:pStyle w:val=\"{}\"/>", escape_attribute(s))
    });
    let jc = match level.align {
        Align::Center => "center",
        Align::Right => "right",
        _ => "left",
    };
    let indent = if level.first_line < 0 {
        format!(
            "<w:ind w:left=\"{}\" w:hanging=\"{}\"/>",
            level.indent_left, -level.first_line
        )
    } else {
        format!(
            "<w:ind w:left=\"{}\" w:firstLine=\"{}\"/>",
            level.indent_left, level.first_line
        )
    };
    format!(
        "<w:lvl w:ilvl=\"{index}\"><w:start w:val=\"{}\"/><w:numFmt w:val=\"{}\"/>{restart}{linked}{legal}{suffix}<w:lvlText w:val=\"{}\"/><w:lvlJc w:val=\"{jc}\"/><w:pPr>{indent}</w:pPr></w:lvl>",
        level.start,
        escape_attribute(&format_name(&level.format)),
        escape_attribute(&level.text)
    )
}

/// The `abstractNum` and `num` elements for new lists; the abstract
/// numbers are `free` where the file already has them. A list on a
/// definition the file has (`known`) refers to it, and writes the start
/// override of each level that restarts.
fn list_elements(text: &str, lists: &[&List], known: &HashSet<u32>) -> (String, String) {
    let mut taken: Vec<u32> = find_all(text, "abstractNum")
        .iter()
        .filter_map(|s| attribute(&text[s.start..s.end], "w:abstractNumId"))
        .filter_map(|v| v.parse().ok())
        .collect();
    let mut abstracts = String::new();
    let mut nums = String::new();
    let mut assigned: HashMap<u32, u32> = HashMap::new();
    for list in lists {
        let id = *assigned.entry(list.definition).or_insert_with(|| {
            if known.contains(&list.definition) {
                return list.definition;
            }
            let id = if taken.contains(&list.definition) {
                taken.iter().max().map_or(0, |m| m + 1)
            } else {
                list.definition
            };
            taken.push(id);
            abstracts.push_str(&format!(
                "<w:abstractNum w:abstractNumId=\"{id}\"><w:multiLevelType w:val=\"hybridMultilevel\"/>"
            ));
            for (i, level) in list.levels.iter().enumerate() {
                abstracts.push_str(&level_xml(i, level));
            }
            abstracts.push_str("</w:abstractNum>");
            id
        });
        let overrides: String = list
            .levels
            .iter()
            .enumerate()
            .filter_map(|(i, level)| {
                level.restart.map(|n| {
                    format!(
                        "<w:lvlOverride w:ilvl=\"{i}\"><w:startOverride w:val=\"{n}\"/></w:lvlOverride>"
                    )
                })
            })
            .collect();
        nums.push_str(&format!(
            "<w:num w:numId=\"{}\"><w:abstractNumId w:val=\"{id}\"/>{overrides}</w:num>",
            list.id
        ));
    }
    (abstracts, nums)
}

fn numbering_new(lists: &[&List], known: &HashSet<u32>) -> String {
    let (abstracts, nums) = list_elements("", lists, known);
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">{abstracts}{nums}</w:numbering>"
    )
}

/// `numbering.xml` with the new lists added: abstract definitions after the
/// last one, lists after the last list.
fn numbering_with(text: &str, lists: &[&List], known: &HashSet<u32>) -> String {
    let (abstracts, nums) = list_elements(text, lists, known);
    let root = text
        .match_indices('<')
        .map(|(i, _)| i)
        .find(|&i| text[i + 1..].starts_with(|c: char| c.is_ascii_alphabetic()))
        .unwrap_or(0);
    // A root without content (`<w:numbering .../>`) is opened first.
    if let Some(gt) = text[root..].find('>').map(|i| root + i)
        && text[..gt].ends_with('/')
    {
        let name: String = text[root + 1..]
            .chars()
            .take_while(|c| !c.is_whitespace() && *c != '/' && *c != '>')
            .collect();
        let opened = format!("{}></{name}>{}", &text[..gt - 1], &text[gt + 1..]);
        return numbering_with(&opened, lists, known);
    }
    let (root_open, _) = inner(&text[root..]);
    let root_open = root + root_open;
    let end = text.rfind("</").unwrap_or(text.len());
    let abstract_at = find_all(text, "abstractNum")
        .last()
        .map_or(root_open, |s| s.end);
    let num_at = find_all(text, "num")
        .last()
        .map_or(end.max(abstract_at), |s| s.end)
        .max(abstract_at);
    let mut out = String::with_capacity(text.len() + abstracts.len() + nums.len());
    out.push_str(&text[..abstract_at]);
    out.push_str(&abstracts);
    out.push_str(&text[abstract_at..num_at]);
    out.push_str(&nums);
    out.push_str(&text[num_at..]);
    out
}
