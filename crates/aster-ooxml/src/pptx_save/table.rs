//! Saving tables (ADR 0001).
//!
//! A table read from the file is compared with the table as read
//! ([`aster_slides::TableSource`]); `origin` on its rows and cells and
//! `column_origin` say which row, cell and column of the file each is:
//!
//! - nothing edited: the graphic frame keeps its bytes;
//! - text typed into a cell: that cell's paragraphs are written again (a
//!   paragraph or run that did not change keeps its bytes); every other
//!   cell, row and `a:tblPr` keeps its bytes;
//! - rows added or removed: the rows of the file that are still there keep
//!   their bytes as they were, new ones are written;
//! - columns added or removed: `a:tblGrid` is written again (each column of
//!   the file keeps its `a:gridCol` with a new width if it has one); a row
//!   that gains or loses a cell keeps the bytes of its other cells and its
//!   start tag;
//! - merging and splitting set or remove `gridSpan`, `rowSpan`, `hMerge`
//!   and `vMerge` on the cells they concern;
//! - a cell fill is written into the cell's `a:tcPr` in the place the
//!   schema has fills; the vertical alignment is the `anchor` attribute of
//!   `a:tcPr`;
//! - margins, text direction, the sides and the diagonals of a cell are
//!   written in its `a:tcPr` where they changed (see [`super::table_lines`]);
//! - the options (`firstRow`, `bandRow` and the rest) are the attributes of
//!   `a:tblPr` and the style is its `a:tableStyleId`; only those that were
//!   switched are written, the rest of `a:tblPr` keeps its bytes;
//! - the frame's `a:ext` follows the table's size (the view keeps the
//!   frame at the sum of the columns and rows).
//!
//! A table made here is a new `p:graphicFrame`: `a:tblPr` with the flags
//! and the style id, `a:tblGrid`, rows of cells with `a:txBody` and
//! `a:tcPr`. The style is not written into the package: PowerPoint knows
//! its default style by id, and a package without `ppt/tableStyles.xml`
//! gets that part, empty, with the default style id.
//!
//! The look a cell takes from its table style by position is not in the
//! cell's XML, so text that follows it moves with the position: the saver
//! first gives such runs back the look they were read with
//! ([`unstyled`]), so that a row inserted above the header does not write
//! `b="0"` into the old header's runs.

use aster_slides::{Anchor, Fill, Levels, Paragraph, Shape, Table, TableCell, TextBody};

use super::table_lines;
use super::{Context, escape_attribute, frame_xml, paragraphs_xml, with_paragraphs};
use crate::error::Result;
use crate::xml_edit::{
    attribute, children, edit_children, find_all, inner, prefix_of, qualified_name,
    remove_attribute, set_attribute,
};

/// The fills a cell's `a:tcPr` can hold.
const FILLS: [&str; 6] = [
    "noFill",
    "solidFill",
    "gradFill",
    "blipFill",
    "pattFill",
    "grpFill",
];

/// A run's look that follows the style (it is the cell's level look now)
/// goes back to the look it was read with; a run typed here, and a look the
/// user gave a run, keep what they have.
fn unstyled(paragraph: &Paragraph, levels: &Levels) -> Paragraph {
    let mut out = paragraph.clone();
    let level = &levels[usize::from(paragraph.level.min(8))];
    let ends = std::iter::once(&mut out.end);
    for run in out.runs.iter_mut().chain(ends) {
        let Some(source) = run.source.clone() else {
            continue;
        };
        if !source.own_bold && run.bold == level.bold {
            run.bold = source.original.bold;
        }
        if !source.own_italic && run.italic == level.italic {
            run.italic = source.original.italic;
        }
        if !source.own_color && run.color == level.color {
            run.color = source.original.color;
        }
    }
    out
}

/// Whether a paragraph is as it was read.
fn same_paragraph(now: &Paragraph, was: &Paragraph, levels: &Levels) -> bool {
    match (&now.source, &was.source) {
        (Some(a), Some(b)) => {
            std::sync::Arc::ptr_eq(a, b) && {
                let plain = unstyled(now, levels);
                plain.same_as(&b.original)
                    && match &plain.end.source {
                        Some(end) => plain.end.same_look(&end.original),
                        None => true,
                    }
            }
        }
        _ => false,
    }
}

fn text_changed(now: Option<&TextBody>, was: Option<&TextBody>) -> bool {
    match (now, was) {
        (None, None) => false,
        (Some(body), None) | (None, Some(body)) => !body.is_empty(),
        (Some(now), Some(was)) => {
            let levels = now.level_looks();
            now.paragraphs.len() != was.paragraphs.len()
                || now
                    .paragraphs
                    .iter()
                    .zip(&was.paragraphs)
                    .any(|(a, b)| !same_paragraph(a, b, &levels))
        }
    }
}

fn anchor_of(cell: &TableCell) -> Option<Anchor> {
    cell.text.as_ref().map(|body| body.anchor)
}

fn cell_changed(cell: &TableCell, was: &TableCell) -> bool {
    cell.span != was.span
        || cell.merged != was.merged
        || cell.own_fill != was.own_fill
        || anchor_of(cell) != anchor_of(was)
        || table_lines::props_changed(cell, was)
        || text_changed(cell.text.as_ref(), was.text.as_ref())
}

/// Whether the table differs from how it was read.
pub(super) fn changed(table: &Table) -> bool {
    let Some(source) = &table.source else {
        return false;
    };
    let was = &source.original;
    if table.columns != was.columns
        || table.column_origin != was.column_origin
        || table.rows.len() != was.rows.len()
        || table.flags != was.flags
        || table.style_id != was.style_id
    {
        return true;
    }
    table.rows.iter().enumerate().any(|(r, row)| {
        let Some(old) = was.rows.get(r) else {
            return true;
        };
        row.origin != Some(r as u32)
            || row.height != old.height
            || row.cells.len() != old.cells.len()
            || row.cells.iter().enumerate().any(|(c, cell)| {
                cell.origin != Some((r as u32, c as u32)) || cell_changed(cell, &old.cells[c])
            })
    })
}

/// The `a:tc` elements of a row element, with their ranges.
fn cells_of(row: &str) -> Vec<(usize, usize)> {
    children(row)
        .into_iter()
        .filter(|s| s.name == "tc")
        .map(|s| (s.start, s.end))
        .collect()
}

/// What writing the rows and cells of one table needs.
struct Rows<'t, 'c, 'x> {
    table: &'t Table,
    /// The `a:tbl` element as read.
    tbl: &'t str,
    /// The `a:tr` elements in it.
    file_rows: Vec<(usize, usize)>,
    was: &'t Table,
    a: &'t str,
    context: &'c Context<'x>,
}

/// A graphic frame element with its table written again where it changed.
pub(super) fn patch(
    element: &str,
    table: &Table,
    a: &str,
    context: &mut Context<'_>,
) -> Result<String> {
    let Some(source) = &table.source else {
        return Ok(element.to_owned());
    };
    let Some(tbl) = find_all(element, "tbl").into_iter().next() else {
        return Ok(element.to_owned());
    };
    let text = &element[tbl.start..tbl.end];
    let kids = children(text);
    let was = &source.original;
    let rows = Rows {
        table,
        tbl: text,
        file_rows: kids
            .iter()
            .filter(|s| s.name == "tr")
            .map(|s| (s.start, s.end))
            .collect(),
        was,
        a,
        context,
    };
    let mut edits: Vec<(usize, usize, String)> = Vec::new();

    // The columns.
    if (table.columns != was.columns || table.column_origin != was.column_origin)
        && let Some(grid) = kids.iter().find(|s| s.name == "tblGrid")
    {
        let new = grid_xml(table, &text[grid.start..grid.end], a);
        edits.push((grid.start, grid.end, new));
    }

    // The options and the style.
    if (table.flags != was.flags || table.style_id != was.style_id)
        && let Some(props) = kids.iter().find(|s| s.name == "tblPr")
    {
        let new = props_xml(table, was, &text[props.start..props.end], a);
        edits.push((props.start, props.end, new));
    }

    // The rows: in place when they are the file's, in the file's order.
    let in_place = table.rows.len() == rows.file_rows.len()
        && table
            .rows
            .iter()
            .enumerate()
            .all(|(r, row)| row.origin == Some(r as u32));
    if in_place {
        for (r, &(start, end)) in rows.file_rows.iter().enumerate() {
            let new = rows.row(r)?;
            if new != text[start..end] {
                edits.push((start, end, new));
            }
        }
    } else {
        let mut all = String::new();
        for r in 0..table.rows.len() {
            all.push_str(&rows.row(r)?);
        }
        match (rows.file_rows.first(), rows.file_rows.last()) {
            (Some((first, _)), Some((_, last))) => edits.push((*first, *last, all)),
            _ => {
                let end = inner(text).1;
                edits.push((end, end, all));
            }
        }
    }
    let mut out = text.to_owned();
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    for (start, end, new) in edits {
        out.replace_range(start..end, &new);
    }
    Ok(format!(
        "{}{out}{}",
        &element[..tbl.start],
        &element[tbl.end..]
    ))
}

/// `a:tblPr` with the options and the style that were switched written; the
/// rest of it keeps its bytes.
fn props_xml(table: &Table, was: &Table, old: &str, a: &str) -> String {
    let mut out = old.to_owned();
    let (now, then) = (table.flags, was.flags);
    for (name, on, before) in [
        ("firstRow", now.first_row, then.first_row),
        ("firstCol", now.first_col, then.first_col),
        ("lastRow", now.last_row, then.last_row),
        ("lastCol", now.last_col, then.last_col),
        ("bandRow", now.band_row, then.band_row),
        ("bandCol", now.band_col, then.band_col),
    ] {
        if on == before {
            continue;
        }
        out = if on {
            set_attribute(&out, name, "1")
        } else {
            remove_attribute(&out, name)
        };
    }
    if table.style_id != was.style_id
        && let Some(id) = &table.style_id
    {
        let element = format!(
            "<{a}tableStyleId>{}</{a}tableStyleId>",
            escape_attribute(id)
        );
        // `a:tblPr` has its fill and effect first, the style id after them.
        out = edit_children(&out, &["tableStyleId"], &element, &["extLst"]);
    }
    out
}

/// `a:tblGrid` with the table's columns: each column of the file keeps its
/// element with a new width if it has one.
fn grid_xml(table: &Table, old: &str, a: &str) -> String {
    let file_cols: Vec<(usize, usize)> = children(old)
        .into_iter()
        .filter(|s| s.name == "gridCol")
        .map(|s| (s.start, s.end))
        .collect();
    let mut new = String::new();
    for (j, width) in table.columns.iter().enumerate() {
        let from = table
            .column_origin
            .get(j)
            .copied()
            .flatten()
            .and_then(|o| file_cols.get(o as usize));
        match from {
            Some((start, end)) => {
                let col = &old[*start..*end];
                if attribute(col, "w").and_then(|w| w.parse::<i64>().ok()) == Some(*width) {
                    new.push_str(col);
                } else {
                    new.push_str(&set_attribute(col, "w", &width.to_string()));
                }
            }
            None => new.push_str(&format!("<{a}gridCol w=\"{width}\"/>")),
        }
    }
    let (open, close) = inner(old);
    if open == close && old.ends_with("/>") {
        // An empty `a:tblGrid/` has no end tag to put the columns in.
        format!("{}>{new}</{}>", &old[..old.len() - 2], qualified_name(old))
    } else {
        format!("{}{new}{}", &old[..open], &old[close..])
    }
}

impl Rows<'_, '_, '_> {
    /// Row `r` of the model written: its bytes as read when nothing in it
    /// changed.
    fn row(&self, r: usize) -> Result<String> {
        let row = &self.table.rows[r];
        let a = self.a;
        let file = row
            .origin
            .and_then(|o| Some((o as usize, *self.file_rows.get(o as usize)?)));
        let Some((o, (start, end))) = file else {
            let mut cells = String::new();
            for (c, cell) in row.cells.iter().enumerate() {
                cells.push_str(&self.cell((r, c), cell)?);
            }
            return Ok(format!("<{a}tr h=\"{}\">{cells}</{a}tr>", row.height));
        };
        let old = &self.tbl[start..end];
        let was = &self.was.rows[o];
        let same_cells = row.cells.len() == was.cells.len()
            && row
                .cells
                .iter()
                .enumerate()
                .all(|(c, cell)| cell.origin == Some((o as u32, c as u32)));
        if row.height == was.height
            && same_cells
            && row
                .cells
                .iter()
                .zip(&was.cells)
                .all(|(cell, old)| !cell_changed(cell, old))
        {
            return Ok(old.to_owned());
        }
        let (open, close) = inner(old);
        let self_closing = open == close && old.ends_with("/>");
        let file_cells = cells_of(old);
        let start_tag = if self_closing {
            format!("{}>", old[..old.len() - 2].trim_end())
        } else {
            old[..open].to_owned()
        };
        let start_tag =
            if attribute(old, "h").and_then(|h| h.parse::<i64>().ok()) == Some(row.height) {
                start_tag
            } else {
                set_attribute(&start_tag, "h", &row.height.to_string())
            };
        if same_cells && file_cells.len() == row.cells.len() && !self_closing {
            // The cells of the file in their places: only changed ones are
            // written again.
            let mut out = old.to_owned();
            for (c, &(cs, ce)) in file_cells.iter().enumerate().rev() {
                let new = self.cell((r, c), &row.cells[c])?;
                if new != old[cs..ce] {
                    out.replace_range(cs..ce, &new);
                }
            }
            let tag_end = inner(&out).0;
            out.replace_range(..tag_end, &start_tag);
            return Ok(out);
        }
        let mut out = start_tag;
        for (c, cell) in row.cells.iter().enumerate() {
            out.push_str(&self.cell((r, c), cell)?);
        }
        // What follows the cells: an extension list, then the end tag.
        if self_closing {
            out.push_str(&format!("</{}>", qualified_name(old)));
        } else {
            let last = file_cells.last().map_or(open, |(_, end)| *end);
            out.push_str(&old[last..]);
        }
        Ok(out)
    }

    /// One cell: its element as it was, with what changed, or a new one.
    fn cell(&self, (r, c): (usize, usize), cell: &TableCell) -> Result<String> {
        let (table, a, context) = (self.table, self.a, self.context);
        let from = cell.origin.and_then(|(ro, co)| {
            let (start, end) = *self.file_rows.get(ro as usize)?;
            let row = &self.tbl[start..end];
            let (cs, ce) = *cells_of(row).get(co as usize)?;
            let old = self.was.rows.get(ro as usize)?.cells.get(co as usize)?;
            Some((&row[cs..ce], old))
        });
        let Some((old, was_cell)) = from else {
            return new_cell(table, (r, c), cell, a, context);
        };
        let mut out = old.to_owned();
        // Merges.
        let origin = table.merge_origin((r, c));
        let wanted = [
            ("gridSpan", cell.span.0 > 1, cell.span.0.to_string()),
            ("rowSpan", cell.span.1 > 1, cell.span.1.to_string()),
            ("hMerge", cell.merged && c > origin.1, "1".to_owned()),
            ("vMerge", cell.merged && r > origin.0, "1".to_owned()),
        ];
        if cell.span != was_cell.span || cell.merged != was_cell.merged {
            for (name, on, value) in wanted {
                let have = attribute(&out, name);
                if on {
                    let same = match name {
                        "hMerge" | "vMerge" => matches!(have.as_deref(), Some("1" | "true")),
                        _ => have.as_deref() == Some(value.as_str()),
                    };
                    if !same {
                        out = set_attribute(&out, name, &value);
                    }
                } else if have.is_some() {
                    out = remove_attribute(&out, name);
                }
            }
        }
        // Text.
        if text_changed(cell.text.as_ref(), was_cell.text.as_ref())
            && let Some(body) = &cell.text
        {
            let paragraphs = cell_paragraphs(body, a, context)?;
            if children(&out).iter().any(|s| s.name == "txBody") {
                out = with_paragraphs(&out, &paragraphs, a, body);
            } else {
                let p = prefix_of(&out);
                let text_body =
                    format!("<{p}txBody><{a}bodyPr/><{a}lstStyle/>{paragraphs}</{p}txBody>");
                out = edit_children(&out, &[], &text_body, &["tcPr", "extLst"]);
            }
        }
        // The cell's properties.
        let anchor_changed = cell.text.is_some() && anchor_of(cell) != anchor_of(was_cell);
        let lines_changed = table_lines::props_changed(cell, was_cell);
        if cell.own_fill != was_cell.own_fill || anchor_changed || lines_changed {
            let p = prefix_of(&out);
            let kids = children(&out);
            let mut props = match kids.iter().find(|s| s.name == "tcPr") {
                Some(span) => out[span.start..span.end].to_owned(),
                None => format!("<{p}tcPr/>"),
            };
            if anchor_changed && let Some(body) = &cell.text {
                props = match anchor_value(body.anchor) {
                    Some(value) => set_attribute(&props, "anchor", value),
                    None => remove_attribute(&props, "anchor"),
                };
            }
            if lines_changed {
                props = table_lines::patch_props(&props, cell, was_cell, a);
            }
            if cell.own_fill != was_cell.own_fill {
                let fill =
                    own_fill_xml(Some(&props), &was_cell.own_fill, &cell.own_fill, a, context);
                props = edit_children(&props, &FILLS, &fill, &["headers", "extLst"]);
            }
            out = match kids.iter().find(|s| s.name == "tcPr") {
                Some(span) => format!("{}{props}{}", &out[..span.start], &out[span.end..]),
                None => edit_children(&out, &[], &props, &["extLst"]),
            };
        }
        Ok(out)
    }
}

fn anchor_value(anchor: Anchor) -> Option<&'static str> {
    match anchor {
        Anchor::Top => None,
        Anchor::Middle => Some("ctr"),
        Anchor::Bottom => Some("b"),
    }
}

/// A cell's own fill element: nothing for the table style's, `a:noFill`, or
/// the fill (a colour, a gradient, a picture) written over what the cell's
/// `tcPr` (`old`) had for `then`.
fn own_fill_xml(
    old: Option<&str>,
    then: &Option<Option<Fill>>,
    now: &Option<Option<Fill>>,
    a: &str,
    context: &Context<'_>,
) -> String {
    match now {
        None => String::new(),
        Some(None) => format!("<{a}noFill/>"),
        Some(Some(fill)) => {
            let then = then.as_ref().and_then(|fill| fill.as_ref());
            super::fills::fill_for(old, then, Some(fill), a, context)
        }
    }
}

/// The paragraphs of a cell, those read going back to the look they were
/// read with where it follows the style.
fn cell_paragraphs(body: &TextBody, a: &str, context: &Context<'_>) -> Result<String> {
    let mut plain = body.clone();
    let levels = body.level_looks();
    plain.paragraphs = body
        .paragraphs
        .iter()
        .map(|p| unstyled(p, &levels))
        .collect();
    paragraphs_xml(&plain, &levels, a, context)
}

/// A cell written new.
fn new_cell(
    table: &Table,
    (r, c): (usize, usize),
    cell: &TableCell,
    a: &str,
    context: &Context<'_>,
) -> Result<String> {
    let origin = table.merge_origin((r, c));
    let mut attributes = String::new();
    if cell.span.0 > 1 {
        attributes.push_str(&format!(" gridSpan=\"{}\"", cell.span.0));
    }
    if cell.span.1 > 1 {
        attributes.push_str(&format!(" rowSpan=\"{}\"", cell.span.1));
    }
    if cell.merged && c > origin.1 {
        attributes.push_str(" hMerge=\"1\"");
    }
    if cell.merged && r > origin.0 {
        attributes.push_str(" vMerge=\"1\"");
    }
    let empty = TextBody::default();
    let body = cell.text.as_ref().unwrap_or(&empty);
    let paragraphs = cell_paragraphs(body, a, context)?;
    let mut props = table_lines::new_attributes(cell);
    if let Some(anchor) = anchor_value(body.anchor) {
        props.push_str(&format!(" anchor=\"{anchor}\""));
    }
    let lines = table_lines::new_lines(cell, a);
    let fill = own_fill_xml(None, &None, &cell.own_fill, a, context);
    let tc_pr = if props.is_empty() && lines.is_empty() && fill.is_empty() {
        format!("<{a}tcPr/>")
    } else {
        format!("<{a}tcPr{props}>{lines}{fill}</{a}tcPr>")
    };
    Ok(format!(
        "<{a}tc{attributes}><{a}txBody><{a}bodyPr/><{a}lstStyle/>{paragraphs}</{a}txBody>{tc_pr}</{a}tc>"
    ))
}

/// A graphic frame for a table made here.
pub(super) fn new_frame(
    shape: &Shape,
    table: &Table,
    id: u32,
    a: &str,
    context: &Context<'_>,
) -> Result<String> {
    let p = "p:";
    let flag = |name: &str, on: bool| {
        if on {
            format!(" {name}=\"1\"")
        } else {
            String::new()
        }
    };
    let flags = table.flags;
    let attributes = format!(
        "{}{}{}{}{}{}",
        flag("firstRow", flags.first_row),
        flag("firstCol", flags.first_col),
        flag("lastRow", flags.last_row),
        flag("lastCol", flags.last_col),
        flag("bandRow", flags.band_row),
        flag("bandCol", flags.band_col),
    );
    let style = table
        .style_id
        .as_ref()
        .map(|id| {
            format!(
                "<{a}tableStyleId>{}</{a}tableStyleId>",
                escape_attribute(id)
            )
        })
        .unwrap_or_default();
    let grid: String = table
        .columns
        .iter()
        .map(|w| format!("<{a}gridCol w=\"{w}\"/>"))
        .collect();
    let mut rows = String::new();
    for (r, row) in table.rows.iter().enumerate() {
        let mut cells = String::new();
        for (c, cell) in row.cells.iter().enumerate() {
            cells.push_str(&new_cell(table, (r, c), cell, a, context)?);
        }
        rows.push_str(&format!("<{a}tr h=\"{}\">{cells}</{a}tr>", row.height));
    }
    let name_number = id.saturating_sub(1);
    // The frame's transform is `p:xfrm` here, not `a:xfrm`.
    let frame = frame_xml(shape, a)
        .replacen(&format!("<{a}xfrm>"), &format!("<{p}xfrm>"), 1)
        .replacen(&format!("</{a}xfrm>"), &format!("</{p}xfrm>"), 1);
    Ok(format!(
        "<{p}graphicFrame><{p}nvGraphicFramePr><{p}cNvPr id=\"{id}\" name=\"Table {name_number}\"/><{p}cNvGraphicFramePr><{a}graphicFrameLocks noGrp=\"1\"/></{p}cNvGraphicFramePr><{p}nvPr/></{p}nvGraphicFramePr>{frame}<{a}graphic><{a}graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><{a}tbl><{a}tblPr{attributes}>{style}</{a}tblPr><{a}tblGrid>{grid}</{a}tblGrid>{rows}</{a}tbl></{a}graphicData></{a}graphic></{p}graphicFrame>"
    ))
}

/// A presentation that gets a table made here has the part
/// `ppt/tableStyles.xml` (an empty list with the default style's id, as
/// PowerPoint writes it), so that PowerPoint finds the default style.
pub(super) fn ensure_styles(
    presentation: &aster_slides::Presentation,
    parts: &mut super::Parts,
    types: &mut super::Types,
    rels: &mut super::Rels,
    kinds: &super::Kinds,
    main: &str,
) {
    let wanted = presentation
        .slides
        .iter()
        .flat_map(|slide| &slide.shapes)
        .any(|shape| shape.table.as_ref().is_some_and(|t| t.source.is_none()));
    if !wanted || rels.text.contains("/tableStyles\"") {
        return;
    }
    let folder = main.rsplit_once('/').map_or("", |(folder, _)| folder);
    let part = if folder.is_empty() {
        "tableStyles.xml".to_owned()
    } else {
        format!("{folder}/tableStyles.xml")
    };
    let part = if parts.has(&part) {
        parts.free(&format!("{folder}/tableStyles"), "xml")
    } else {
        part
    };
    parts.put(
        &part,
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<a:tblStyleLst xmlns:a=\"{}\" def=\"{}\"/>",
            super::NS_A,
            aster_slides::table::DEFAULT_STYLE_ID
        )
        .into_bytes(),
    );
    types.add_override(&part, &format!("{}.tableStyles+xml", super::CT_PML));
    rels.add(&kinds.of("tableStyles"), &super::relative(main, &part));
}
