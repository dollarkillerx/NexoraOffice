//! A sheet's drawing written back: pictures and charts moved, resized,
//! deleted, copied in or newly made.
//!
//! The drawing part the file has is the starting point. Its anchors are
//! found the way the reader finds the pictures (an anchor that holds a
//! `pic` or a `graphicFrame` and a place is picture number *n*; shapes and
//! groups are not counted). A picture the model still has, and did not
//! change, keeps its anchor byte for byte; one that moved or was resized
//! gets new `from`/`to` (or `from`/`ext`, or `pos`/`ext`) elements of the
//! kind it had and keeps everything else in its anchor; one that went has
//! its anchor taken out, with its relationship and, when nothing else uses
//! them, its media or chart part; new ones are added after the others
//! with their media or chart parts, relationships and content types. A sheet
//! with no drawing gets one, with the `<drawing>` element in its schema
//! place.
//!
//! A chart that was edited has its chart part written again from the model
//! ([`crate::chart_write`]); a chart part that other anchors share is not
//! overwritten: the edited chart gets a part of its own.

use std::collections::{BTreeMap, HashMap, HashSet};

use aster_sheets::model::Sheet;
use aster_sheets::{Placement, Workbook};
use quick_xml::Reader;
use quick_xml::events::Event;

use super::{
    DrawingEdit, current, key, local, remove_element, set_attribute, split_bom, start_tag,
    top_level,
};
use crate::error::{Error, Result};
use crate::package::Package;

const REL_BASE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const XDR: &str = "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
const A_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const C_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const DRAWING_TYPE: &str = "application/vnd.openxmlformats-officedocument.drawing+xml";
const CHART_TYPE: &str = "application/vnd.openxmlformats-officedocument.drawingml.chart+xml";
const EMU: f64 = 9_525.0;

/// The worksheet children that come after `<drawing>`.
const AFTER_DRAWING: [&str; 9] = [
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

/// What saving the drawings of a sheet gets and gives back.
pub(super) struct Ctx<'a> {
    pub package: &'a mut Package,
    pub replaced: &'a mut HashMap<String, Vec<u8>>,
    pub removed: &'a mut HashSet<String>,
    pub added: &'a mut Vec<(String, Vec<u8>)>,
    pub types: &'a mut Vec<(bool, String, String)>,
}

impl Ctx<'_> {
    fn taken(&self, name: &str) -> bool {
        let k = key(name);
        self.package.has(name)
            || self.added.iter().any(|(n, _)| key(n) == k)
            || self.replaced.contains_key(&k)
    }

    fn free_name(&self, stem: &str, extension: &str) -> String {
        (1..)
            .map(|n| format!("{stem}{n}{extension}"))
            .find(|name| !self.taken(name))
            .unwrap_or_default()
    }

    /// A part as this save has it so far, wherever it is.
    pub(super) fn read_part(&mut self, name: &str) -> Result<Vec<u8>> {
        self.read(name)
    }

    pub(super) fn put_part(&mut self, name: &str, bytes: Vec<u8>) {
        self.put(name, bytes);
    }

    fn read(&mut self, name: &str) -> Result<Vec<u8>> {
        let k = key(name);
        if let Some((_, bytes)) = self.added.iter().find(|(n, _)| key(n) == k) {
            return Ok(bytes.clone());
        }
        current(self.package, self.replaced, name)
    }

    fn exists(&self, name: &str) -> bool {
        let k = key(name);
        self.added.iter().any(|(n, _)| key(n) == k) || self.package.has(name)
    }

    /// Put a part's new bytes where this save keeps them.
    fn put(&mut self, name: &str, bytes: Vec<u8>) {
        let k = key(name);
        if let Some(slot) = self.added.iter_mut().find(|(n, _)| key(n) == k) {
            slot.1 = bytes;
        } else if self.package.has(name) {
            self.replaced.insert(k, bytes);
        } else {
            self.added.push((name.to_owned(), bytes));
        }
    }

    /// Add relationships to a relationships part, making it if it is not
    /// there.
    fn add_rels(&mut self, rels_part: &str, items: &str) -> Result<()> {
        if items.is_empty() {
            return Ok(());
        }
        if self.exists(rels_part) {
            let bytes = self.read(rels_part)?;
            self.put(rels_part, super::sheets::append_to_root(&bytes, items));
        } else {
            let bytes = format!(
                "{}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{items}</Relationships>",
                super::XML_DECLARATION
            );
            self.put(rels_part, bytes.into_bytes());
        }
        Ok(())
    }

    /// Take a part out of the package, with its relationships part and its
    /// content type entry.
    fn drop_part(&mut self, name: &str) -> Result<()> {
        if !self.package.has(name) {
            self.added.retain(|(n, _)| key(n) != key(name));
            return Ok(());
        }
        self.removed.insert(key(name));
        self.removed.insert(key(&crate::package::rels_name(name)));
        self.replaced.remove(&key(name));
        let types = "[Content_Types].xml";
        let bytes = current(self.package, self.replaced, types)?;
        let wanted = format!("/{name}");
        if let Some(edited) = remove_element(&bytes, types, "Override", |attr| {
            attr("PartName").is_some_and(|n| n.eq_ignore_ascii_case(&wanted))
        })? {
            self.replaced.insert(key(types), edited);
        }
        Ok(())
    }

    /// Whether some relationships part other than `except` targets a part
    /// by its file name.
    fn used_elsewhere(&mut self, target: &str, except: &str) -> bool {
        let file = target.rsplit('/').next().unwrap_or(target).to_owned();
        let names: Vec<String> = self
            .package
            .part_names()
            .into_iter()
            .filter(|n| n.to_ascii_lowercase().ends_with(".rels") && key(n) != key(except))
            .collect();
        for name in names {
            if let Ok(bytes) = current(self.package, self.replaced, &name) {
                let text = String::from_utf8_lossy(&bytes);
                if text.contains(&format!("/{file}\"")) || text.contains(&format!("\"{file}\"")) {
                    return true;
                }
            }
        }
        false
    }
}

/// One anchor of a drawing as found in its XML.
#[derive(Debug)]
struct Found {
    start: usize,
    end: usize,
    /// Holds a picture or graphic and a place: counted as a picture.
    bearing: bool,
    /// Relationship ids the anchor uses: the picture, the chart.
    embed: Option<String>,
    chart: Option<String>,
    /// The start tag of the `chart` element and its `r:id` attribute's
    /// name, for pointing the anchor at another part.
    chart_tag: Option<(usize, usize, String)>,
}

fn is_anchor(name: &str) -> bool {
    matches!(name, "twoCellAnchor" | "oneCellAnchor" | "absoluteAnchor")
}

/// The anchors of a drawing, as the reader counts them.
fn scan(xml: &[u8], part: &str) -> Result<Vec<Found>> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().check_end_names = false;
    let mut out: Vec<Found> = Vec::new();
    struct Open {
        start: usize,
        depth: usize,
        from: bool,
        to: bool,
        ext: bool,
        found: bool,
        // Names of the open elements inside the anchor.
        stack: Vec<String>,
        // Inside the first picture or graphic frame: its depth.
        inside: Option<usize>,
        embed: Option<String>,
        chart: Option<String>,
        chart_tag: Option<(usize, usize, String)>,
    }
    let mut open: Option<Open> = None;
    let mut depth = 0usize;
    loop {
        let before = reader.buffer_position() as usize;
        let event = reader
            .read_event()
            .map_err(|e| Error::broken(part, e.to_string()))?;
        let after = reader.buffer_position() as usize;
        match event {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let empty = matches!(event, Event::Empty(_));
                let name = local(e).to_owned();
                match &mut open {
                    None => {
                        if is_anchor(&name) {
                            let o = Open {
                                start: before,
                                depth,
                                from: false,
                                to: false,
                                ext: false,
                                found: false,
                                stack: Vec::new(),
                                inside: None,
                                embed: None,
                                chart: None,
                                chart_tag: None,
                            };
                            if empty {
                                // An empty anchor holds nothing.
                                out.push(Found {
                                    start: before,
                                    end: after,
                                    bearing: false,
                                    embed: None,
                                    chart: None,
                                    chart_tag: None,
                                });
                            } else {
                                open = Some(o);
                            }
                        }
                    }
                    Some(o) => {
                        let level = o.stack.len();
                        let eligible = o.stack.iter().all(|n| {
                            matches!(n.as_str(), "AlternateContent" | "Choice" | "Fallback")
                        });
                        if level == 0 {
                            match name.as_str() {
                                "from" => o.from = true,
                                "to" => o.to = true,
                                "ext" => o.ext = true,
                                _ => {}
                            }
                        }
                        if o.inside.is_none()
                            && !o.found
                            && eligible
                            && matches!(name.as_str(), "pic" | "graphicFrame")
                        {
                            o.found = true;
                            o.inside = Some(level);
                        } else if o.inside.is_some() {
                            let attrs = super::attributes(e);
                            if name == "blip" {
                                o.embed = o.embed.take().or_else(|| {
                                    attrs
                                        .iter()
                                        .find(|(k, _)| k.rsplit(':').next() == Some("embed"))
                                        .map(|(_, v)| v.clone())
                                });
                            } else if name == "chart"
                                && o.chart.is_none()
                                && let Some((k, v)) = attrs
                                    .iter()
                                    .find(|(k, _)| k.rsplit(':').next() == Some("id"))
                            {
                                o.chart = Some(v.clone());
                                o.chart_tag = Some((before, after, k.clone()));
                            }
                        }
                        if !empty {
                            o.stack.push(name);
                        } else if o.inside == Some(level) {
                            o.inside = None;
                        }
                    }
                }
                if !empty {
                    depth += 1;
                }
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                if let Some(o) = &mut open {
                    if o.stack.is_empty() && depth == o.depth {
                        let bearing = o.found && ((o.from && o.to) || o.ext);
                        out.push(Found {
                            start: o.start,
                            end: after,
                            bearing,
                            embed: o.embed.take(),
                            chart: o.chart.take(),
                            chart_tag: o.chart_tag.take(),
                        });
                        open = None;
                    } else {
                        o.stack.pop();
                        if o.inside == Some(o.stack.len()) {
                            o.inside = None;
                        }
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
        if out.len() > 100_000 {
            return Err(Error::broken(part, "too many anchors"));
        }
    }
    Ok(out)
}

fn emu(px: f64) -> i64 {
    (px * EMU).round().clamp(0.0, 9.0e12) as i64
}

fn anchor_xml(p: &str, tag: &str, a: &aster_sheets::Anchor) -> String {
    format!(
        "<{p}{tag}><{p}col>{}</{p}col><{p}colOff>{}</{p}colOff><{p}row>{}</{p}row><{p}rowOff>{}</{p}rowOff></{p}{tag}>",
        a.cell.col,
        emu(a.dx),
        a.cell.row,
        emu(a.dy)
    )
}

/// The elements that say where an anchor is, for the kind of placement.
fn placement_xml(p: &str, placement: &Placement) -> String {
    match placement {
        Placement::TwoCell { from, to } => {
            format!("{}{}", anchor_xml(p, "from", from), anchor_xml(p, "to", to))
        }
        Placement::OneCell {
            from,
            width,
            height,
        } => format!(
            "{}<{p}ext cx=\"{}\" cy=\"{}\"/>",
            anchor_xml(p, "from", from),
            emu(*width),
            emu(*height)
        ),
        Placement::Absolute {
            x,
            y,
            width,
            height,
        } => format!(
            "<{p}pos x=\"{}\" y=\"{}\"/><{p}ext cx=\"{}\" cy=\"{}\"/>",
            emu(*x),
            emu(*y),
            emu(*width),
            emu(*height)
        ),
    }
}

fn kind_name(placement: &Placement) -> &'static str {
    match placement {
        Placement::TwoCell { .. } => "twoCellAnchor",
        Placement::OneCell { .. } => "oneCellAnchor",
        Placement::Absolute { .. } => "absoluteAnchor",
    }
}

/// An anchor with its place rewritten: its object and everything else in
/// it stay as they were.
fn replace_place(anchor: &str, placement: &Placement) -> String {
    let (tag, name) = start_tag(anchor);
    let prefix = name
        .rsplit_once(':')
        .map_or(String::new(), |(p, _)| format!("{p}:"));
    let old_kind = name.rsplit(':').next().unwrap_or("");
    let new_kind = kind_name(placement);
    let rest: Vec<(String, String)> = super::children(anchor)
        .into_iter()
        .filter(|(n, _)| !matches!(n.as_str(), "from" | "to" | "pos" | "ext"))
        .collect();
    let mut open = tag.to_owned();
    if old_kind != new_kind {
        open = open.replacen(old_kind, new_kind, 1);
        // `editAs` belongs to two-cell anchors only.
        if new_kind != "twoCellAnchor"
            && let Some(at) = open.find(" editAs=")
        {
            let quote = open[at + 8..].chars().next().unwrap_or('"');
            if let Some(len) = open[at + 9..].find(quote) {
                open.replace_range(at..at + 9 + len + 1, "");
            }
        }
    }
    let mut out = open;
    out.push_str(&placement_xml(&prefix, placement));
    for (_, text) in &rest {
        out.push_str(text);
    }
    out.push_str(&format!("</{prefix}{new_kind}>"));
    out
}

/// The sniffed extension and content type of an image.
fn image_kind(bytes: &[u8]) -> (&'static str, &'static str) {
    if bytes.starts_with(b"\x89PNG") {
        ("png", "image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        ("jpeg", "image/jpeg")
    } else if bytes.starts_with(b"GIF8") {
        ("gif", "image/gif")
    } else if bytes.starts_with(b"BM") {
        ("bmp", "image/bmp")
    } else if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
        ("tiff", "image/tiff")
    } else {
        ("png", "image/png")
    }
}

fn picture_anchor(
    placement: &Placement,
    id: u32,
    name: &str,
    rid: &str,
    width: f64,
    height: f64,
) -> String {
    let kind = kind_name(placement);
    let name = super::escape(name);
    let (w, h) = (emu(width), emu(height));
    let edit = if matches!(placement, Placement::TwoCell { .. }) {
        " editAs=\"oneCell\""
    } else {
        ""
    };
    format!(
        "<xdr:{kind} xmlns:xdr=\"{XDR}\" xmlns:a=\"{A_NS}\"{edit}>{}<xdr:pic><xdr:nvPicPr><xdr:cNvPr id=\"{id}\" name=\"{name}\"/><xdr:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></xdr:cNvPicPr></xdr:nvPicPr><xdr:blipFill><a:blip xmlns:r=\"{REL_BASE}\" r:embed=\"{rid}\"/><a:stretch><a:fillRect/></a:stretch></xdr:blipFill><xdr:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{w}\" cy=\"{h}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></xdr:spPr></xdr:pic><xdr:clientData/></xdr:{kind}>",
        placement_xml("xdr:", placement)
    )
}

fn chart_anchor(placement: &Placement, id: u32, name: &str, rid: &str) -> String {
    let kind = kind_name(placement);
    let name = super::escape(name);
    format!(
        "<xdr:{kind} xmlns:xdr=\"{XDR}\" xmlns:a=\"{A_NS}\">{}<xdr:graphicFrame macro=\"\"><xdr:nvGraphicFramePr><xdr:cNvPr id=\"{id}\" name=\"{name}\"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/></xdr:xfrm><a:graphic><a:graphicData uri=\"{C_NS}\"><c:chart xmlns:c=\"{C_NS}\" xmlns:r=\"{REL_BASE}\" r:id=\"{rid}\"/></a:graphicData></a:graphic></xdr:graphicFrame><xdr:clientData/></xdr:{kind}>",
        placement_xml("xdr:", placement)
    )
}

/// `<drawing r:id=...>` in a worksheet, where the schema puts it.
fn drawing_element(bytes: &[u8], id: &str) -> Vec<u8> {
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
    let root_end = text.find('>').unwrap_or(0);
    let mut root = text[..root_end].to_owned();
    let decl = format!("=\"{REL_BASE}\"");
    let element = match root.find(&decl).and_then(|at| {
        let before = &root[..at];
        let name_at = before.rfind("xmlns:")? + "xmlns:".len();
        Some(before[name_at..].to_owned())
    }) {
        Some(r) => format!("<{p}drawing {r}:id=\"{id}\"/>"),
        None => {
            root.clear();
            format!("<{p}drawing xmlns:r=\"{REL_BASE}\" r:id=\"{id}\"/>")
        }
    };
    let at = children
        .iter()
        .find(|(name, ..)| AFTER_DRAWING.contains(&name.as_str()))
        .map(|(_, start, _)| *start)
        .unwrap_or_else(|| text.rfind("</").unwrap_or(text.len()));
    [bom, &xml[..at], element.as_bytes(), &xml[at..]].concat()
}

fn relative_to(folder: &str, target: &str) -> String {
    let from: Vec<&str> = folder.split('/').filter(|s| !s.is_empty()).collect();
    let to: Vec<&str> = target.split('/').filter(|s| !s.is_empty()).collect();
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut parts: Vec<String> = vec!["..".to_owned(); from.len() - common];
    parts.extend(to[common..].iter().map(|s| (*s).to_owned()));
    parts.join("/")
}

/// What saving a sheet's pictures needs to know.
pub(super) struct Save<'a> {
    pub workbook: &'a Workbook,
    pub sheet: &'a Sheet,
    pub edits: &'a [DrawingEdit],
    /// How many pictures the file's drawing had when the edits were
    /// worked out, to be sure the anchors found are the same ones.
    pub baseline: usize,
}

/// Write the pictures of one sheet. `part` is the worksheet's part and
/// `sheet_xml` its bytes so far; they come back changed when the sheet
/// needed a `<drawing>` element.
pub(super) fn write(
    ctx: &mut Ctx<'_>,
    save: &Save<'_>,
    part: &str,
    sheet_xml: Vec<u8>,
) -> Result<Vec<u8>> {
    let mut sheet_xml = sheet_xml;
    let sheet_rels = crate::package::rels_name(part);
    let rels = if ctx.exists(&sheet_rels) && ctx.package.has(&sheet_rels) {
        ctx.package.relationships(part)?
    } else {
        Vec::new()
    };
    let sheet_folder = part.rsplit_once('/').map_or("", |(d, _)| d).to_owned();
    let base = sheet_folder
        .rsplit_once('/')
        .map_or("", |(d, _)| d)
        .to_owned();
    let existing = rels
        .iter()
        .find(|r| r.kind == "drawing")
        .and_then(|r| r.target.clone())
        .filter(|t| ctx.package.has(t));
    let (drawing_part, mut xml) = match existing {
        Some(target) => {
            let bytes = ctx.read(&target)?;
            (target, bytes)
        }
        None => {
            let target = ctx.free_name(&format!("{base}/drawings/drawing"), ".xml");
            let rid = {
                let rels_bytes = if ctx.exists(&sheet_rels) {
                    ctx.read(&sheet_rels)?
                } else {
                    Vec::new()
                };
                format!("rId{}", super::sheets::free_rel_number(&rels_bytes))
            };
            let relative = relative_to(&sheet_folder, &target);
            ctx.add_rels(
                &sheet_rels,
                &format!(
                    "<Relationship Id=\"{rid}\" Type=\"{REL_BASE}/drawing\" Target=\"{relative}\"/>"
                ),
            )?;
            ctx.types
                .push((false, format!("/{target}"), DRAWING_TYPE.to_owned()));
            sheet_xml = drawing_element(&sheet_xml, &rid);
            let blank = format!(
                "{}<xdr:wsDr xmlns:xdr=\"{XDR}\" xmlns:a=\"{A_NS}\"></xdr:wsDr>",
                super::XML_DECLARATION
            );
            (target, blank.into_bytes())
        }
    };
    let drawing_rels = crate::package::rels_name(&drawing_part);
    let drawing_folder = drawing_part
        .rsplit_once('/')
        .map_or("", |(d, _)| d)
        .to_owned();
    let drawing_base = drawing_folder
        .rsplit_once('/')
        .map_or("", |(d, _)| d)
        .to_owned();
    let rel_list: BTreeMap<String, (String, String)> =
        if ctx.exists(&drawing_rels) && ctx.package.has(&drawing_rels) {
            ctx.package
                .relationships(&drawing_part)?
                .into_iter()
                .filter_map(|r| Some((r.id, (r.kind, r.target?))))
                .collect()
        } else {
            BTreeMap::new()
        };
    let mut rels_bytes = if ctx.exists(&drawing_rels) {
        ctx.read(&drawing_rels)?
    } else {
        Vec::new()
    };
    let mut next_rid = super::sheets::free_rel_number(&rels_bytes);

    let (bom, body) = split_bom(&xml);
    let bom = bom.to_vec();
    let body = body.to_vec();
    let anchors = scan(&body, &drawing_part)?;
    let bearing: Vec<&Found> = anchors.iter().filter(|a| a.bearing).collect();
    if bearing.len() != save.baseline {
        return Err(Error::broken(
            &drawing_part,
            format!(
                "the drawing has {} pictures, {} were expected",
                bearing.len(),
                save.baseline
            ),
        ));
    }
    let text = String::from_utf8_lossy(&body).into_owned();
    // Anchor ids already used, for the new ones.
    let mut next_id = text
        .match_indices("cNvPr")
        .filter_map(|(at, _)| {
            let rest = &text[at..text[at..].find('>').map_or(text.len(), |e| at + e)];
            let k = rest.find(" id=")? + 4;
            let quote = rest[k..].chars().next()?;
            rest[k + 1..].split(quote).next()?.parse::<u32>().ok()
        })
        .max()
        .unwrap_or(0)
        + 1;

    let mut new_rels = String::new();
    let mut out = String::with_capacity(text.len() + 2048);
    let mut at = 0usize;
    let mut ordinal = 0usize;
    // Relationship ids still used by anchors that stay.
    let mut kept_ids: HashSet<String> = HashSet::new();
    let mut dropped: Vec<(String, String)> = Vec::new();
    // Charts to write again: (part, picture index).
    let mut rewrite_charts: Vec<(String, usize)> = Vec::new();
    for anchor in &anchors {
        out.push_str(&text[at..anchor.start]);
        at = anchor.end;
        let original = &text[anchor.start..anchor.end];
        if !anchor.bearing {
            out.push_str(original);
            continue;
        }
        let k = ordinal;
        ordinal += 1;
        let Some((i, edit)) = save
            .edits
            .iter()
            .enumerate()
            .find(|(_, e)| e.origin == Some(k))
        else {
            // The picture was deleted.
            for id in [&anchor.embed, &anchor.chart].into_iter().flatten() {
                if let Some((_, target)) = rel_list.get(id) {
                    dropped.push((id.clone(), target.clone()));
                }
            }
            continue;
        };
        let Some(picture) = save.sheet.pictures.get(i) else {
            out.push_str(original);
            continue;
        };
        let mut anchor_text = original.to_owned();
        if edit.placement {
            anchor_text = replace_place(&anchor_text, &picture.placement);
        }
        if edit.chart
            && let (Some(chart), Some(rid)) = (&picture.chart, &anchor.chart)
            && chart.ex.is_none()
            && let Some((kind, target)) = rel_list.get(rid)
            && kind == "chart"
        {
            // Shared with another anchor of the drawing, or used by another
            // part: this chart gets a part of its own.
            let users = save
                .edits
                .iter()
                .filter(|e| e.origin != edit.origin)
                .filter_map(|e| e.origin)
                .filter_map(|o| bearing.get(o))
                .filter(|a| {
                    a.chart
                        .as_ref()
                        .and_then(|r| rel_list.get(r))
                        .map(|(_, t)| t)
                        == Some(target)
                })
                .count();
            let shared = users > 0
                || rel_list
                    .iter()
                    .filter(|(id, (_, t))| *id != rid && t == target)
                    .count()
                    > 0
                || ctx.used_elsewhere(target, &drawing_rels);
            if shared {
                let new_part = ctx.free_name(&format!("{drawing_base}/charts/chart"), ".xml");
                let relative = relative_to(&drawing_folder, &new_part);
                let new_id = format!("rId{next_rid}");
                next_rid += 1;
                new_rels.push_str(&format!(
                    "<Relationship Id=\"{new_id}\" Type=\"{REL_BASE}/chart\" Target=\"{relative}\"/>"
                ));
                ctx.types
                    .push((false, format!("/{new_part}"), CHART_TYPE.to_owned()));
                if let Some((tag_start, tag_end, attr)) = &anchor.chart_tag {
                    let tag = &text[*tag_start..*tag_end];
                    let new_tag = set_attribute(tag, attr, &new_id);
                    let from = tag_start - anchor.start;
                    let to = tag_end - anchor.start;
                    anchor_text = if edit.placement {
                        // The anchor was rewritten: change the id in it.
                        anchor_text.replacen(tag, &new_tag, 1)
                    } else {
                        format!("{}{}{}", &original[..from], new_tag, &original[to..])
                    };
                }
                kept_ids.insert(new_id);
                rewrite_charts.push((new_part, i));
            } else {
                kept_ids.insert(rid.clone());
                rewrite_charts.push((target.clone(), i));
            }
        } else {
            for id in [&anchor.embed, &anchor.chart].into_iter().flatten() {
                kept_ids.insert(id.clone());
            }
        }
        if edit.chart && anchor.chart.is_some() {
            // `kept_ids` for the id in use was set above.
        }
        out.push_str(&anchor_text);
    }
    out.push_str(&text[at..]);

    // New pictures and charts go at the end.
    let mut tail = String::new();
    for (i, (edit, picture)) in save.edits.iter().zip(&save.sheet.pictures).enumerate() {
        if edit.origin.is_some() {
            continue;
        }
        let id = next_id;
        next_id += 1;
        let name = if picture.name.is_empty() {
            format!("Picture {id}")
        } else {
            picture.name.clone()
        };
        if let Some(chart) = &picture.chart {
            let Some(xml) = crate::chart_write::chart_xml(chart, save.workbook) else {
                continue;
            };
            let new_part = ctx.free_name(&format!("{drawing_base}/charts/chart"), ".xml");
            let relative = relative_to(&drawing_folder, &new_part);
            let rid = format!("rId{next_rid}");
            next_rid += 1;
            new_rels.push_str(&format!(
                "<Relationship Id=\"{rid}\" Type=\"{REL_BASE}/chart\" Target=\"{relative}\"/>"
            ));
            ctx.types
                .push((false, format!("/{new_part}"), CHART_TYPE.to_owned()));
            ctx.put(&new_part, xml.into_bytes());
            tail.push_str(&chart_anchor(&picture.placement, id, &name, &rid));
            let _ = i;
        } else if let Some(image) = &picture.image {
            let (ext, content_type) = image_kind(image);
            let new_part =
                ctx.free_name(&format!("{drawing_base}/media/image"), &format!(".{ext}"));
            let relative = relative_to(&drawing_folder, &new_part);
            let rid = format!("rId{next_rid}");
            next_rid += 1;
            new_rels.push_str(&format!(
                "<Relationship Id=\"{rid}\" Type=\"{REL_BASE}/image\" Target=\"{relative}\"/>"
            ));
            ctx.types
                .push((true, ext.to_owned(), content_type.to_owned()));
            ctx.put(&new_part, image.to_vec());
            let rect = aster_sheets::object::placement_rect(save.sheet, &picture.placement);
            tail.push_str(&picture_anchor(
                &picture.placement,
                id,
                &name,
                &rid,
                rect.w,
                rect.h,
            ));
        }
    }
    if !tail.is_empty() {
        match out.rfind("</") {
            Some(close) => out.insert_str(close, &tail),
            None => {
                // A drawing written as an empty element: open it.
                let trimmed = out.trim_end().to_owned();
                if let Some(open) = trimmed.strip_suffix("/>") {
                    let name = open
                        .rsplit_once('<')
                        .map(|(_, tag)| tag.split_whitespace().next().unwrap_or("").to_owned())
                        .unwrap_or_default();
                    out = format!("{open}>{tail}</{name}>");
                } else {
                    out.push_str(&tail);
                }
            }
        }
    }

    // Charts that were edited.
    for (target, index) in rewrite_charts {
        if let Some(chart) = save
            .sheet
            .pictures
            .get(index)
            .and_then(|p| p.chart.as_ref())
            && let Some(xml) = crate::chart_write::chart_xml(chart, save.workbook)
        {
            ctx.put(&target, xml.into_bytes());
        }
    }

    // Deleted pictures: their relationships, and the parts nothing else
    // uses.
    let mut remove_ids: HashSet<String> = HashSet::new();
    for (id, target) in &dropped {
        if kept_ids.contains(id) {
            continue;
        }
        remove_ids.insert(id.clone());
        let still = rel_list.iter().any(|(other, (_, t))| {
            other != id && t == target && !dropped.iter().any(|(d, _)| d == other)
        });
        if !still && !ctx.used_elsewhere(target, &drawing_rels) {
            let is_chart = target.contains("/charts/");
            ctx.drop_part(target)?;
            if is_chart {
                // Its style and colours parts go with it.
                let chart_rels = crate::package::rels_name(target);
                if ctx.package.has(&chart_rels)
                    && let Ok(list) = ctx.package.relationships(target)
                {
                    for rel in list {
                        if let Some(t) = rel.target
                            && ctx.package.has(&t)
                            && !ctx.used_elsewhere(&t, &chart_rels)
                            && matches!(rel.kind.as_str(), "chartStyle" | "chartColorStyle")
                        {
                            ctx.drop_part(&t)?;
                        }
                    }
                }
            }
        }
    }
    if !remove_ids.is_empty() && ctx.exists(&drawing_rels) {
        let mut bytes = ctx.read(&drawing_rels)?;
        for id in &remove_ids {
            if let Some(edited) = remove_element(&bytes, &drawing_rels, "Relationship", |attr| {
                attr("Id").as_deref() == Some(id.as_str())
            })? {
                bytes = edited;
            }
        }
        ctx.put(&drawing_rels, bytes);
        rels_bytes = ctx.read(&drawing_rels)?;
    }
    let _ = &rels_bytes;
    ctx.add_rels(&drawing_rels, &new_rels)?;
    let bytes = [bom.as_slice(), out.as_bytes()].concat();
    xml = bytes;
    ctx.put(&drawing_part, xml);
    Ok(sheet_xml)
}
