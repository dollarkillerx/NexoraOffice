//! Saving an edited workbook back into its package (ADR 0001).
//!
//! The file that was read is the starting point, and as little of it as
//! possible changes:
//!
//! - parts not touched are copied as they were, compressed bytes and all;
//!   relationship parts and `[Content_Types].xml` included;
//! - in a worksheet with changed cells only those `<c>` elements are
//!   rewritten (added, removed); every other byte of the part stays;
//! - a formula whose result changed but whose text did not keeps its `<f>`
//!   element byte for byte, only its `<v>` is new;
//! - new text goes to the end of `sharedStrings.xml` (inline strings when the
//!   workbook has no shared strings part, so no part has to be added);
//! - a date, time, percentage, amount or grouped number typed into a General cell
//!   takes a fitting format, as in Excel; when the workbook had none, a
//!   copy of the cell's `<xf>` with Excel's number format for it goes to
//!   the end of `cellXfs` in `styles.xml` (a currency format, which has no
//!   built-in number, also to `<numFmts>`), nothing else there changes;
//! - `calcChain.xml`, Excel's record of the order it last calculated in,
//!   is removed when formulas were added or removed, with its relationship
//!   and its content type, as Excel itself does when it finds one that no
//!   longer matches. Otherwise it stays.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use aster_sheets::{Cell, CellRef, MAX_COLUMNS, MAX_ROWS, SheetKind, Value, Workbook};
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

use crate::error::{Error, Result};
use crate::package::{Kind, Package};
use crate::xlsx::{shared_strings, workbook_entries};

mod comments;
mod drawing;
mod links;
mod rules;
mod sheets;
pub(crate) mod structure;

/// What changed since the workbook was read.
#[derive(Clone, Debug, Default)]
pub struct Changes {
    /// Cells to write: entered, cleared, pasted, or with a new result.
    pub cells: BTreeSet<(usize, CellRef)>,
    /// Of those, the ones whose content was changed by hand rather than
    /// recalculated; a recalculated formula keeps its `<f>` as it was.
    pub edited: BTreeSet<(usize, CellRef)>,
    /// A formula appeared or went: Excel's calculation chain no longer
    /// matches and is removed.
    pub formulas_changed: bool,
    /// Sheets whose merged areas changed: their `<mergeCells>` is written
    /// again.
    pub merges: BTreeSet<usize>,
    /// Columns and rows resized: sheet and index.
    pub columns: BTreeSet<(usize, u32)>,
    pub rows: BTreeSet<(usize, u32)>,
    /// Rows and columns inserted and deleted, in the order they were: the
    /// sheet and the lines. The cells, sizes and merged areas above are
    /// where they are after all of them.
    pub structure: Vec<(usize, aster_sheets::structure::Lines)>,
    /// For each sheet of the workbook, its index in the file read; `None`
    /// for one added since. Empty when no sheet was added or deleted.
    /// Every other field counts sheets by the workbook's order, except
    /// `structure`, which counts them as the file does.
    pub origins: Vec<Option<usize>>,
    /// Whole rows and columns whose own format changed: sheet, columns (or
    /// rows), index.
    pub line_styles: BTreeSet<(usize, bool, u32)>,
    /// Sheets whose frozen rows and columns changed: their first
    /// `<sheetView>` gets its `<pane>` and selection again.
    pub frozen: BTreeSet<usize>,
    /// Sheets whose autofilter changed: `<autoFilter>` is written again
    /// from the sheet's filter.
    pub filters: BTreeSet<usize>,
    /// Sheets whose notes changed: their comments part and boxes are
    /// written again.
    pub comments: BTreeSet<usize>,
    /// Sheets whose print area changed: their `_xlnm.Print_Area` name is
    /// written again from the sheet's `print_area`.
    pub print_areas: BTreeSet<usize>,
    /// Sheets whose conditional formats were changed by hand: every
    /// `<conditionalFormatting>` is written again from the model (a rule
    /// it does not understand as the file had it), and the looks new rules
    /// need go to the end of `<dxfs>`.
    pub conditionals: BTreeSet<usize>,
    /// Sheets whose data validation rules were changed by hand: their
    /// `<dataValidations>` is written again from the model.
    pub validations: BTreeSet<usize>,
    /// Sheets whose links changed: `<hyperlinks>` is written again from
    /// the sheet's links, with the relationships it needs.
    pub hyperlinks: BTreeSet<usize>,
    /// The zoom to write into a sheet's first view, percent, for the sheets
    /// whose zoom the person changed.
    pub zooms: std::collections::BTreeMap<usize, u16>,
    /// Cells inserted and deleted, in the order of the lines above: the
    /// sheet (as the file counts it), how many of `structure` came before,
    /// and the shift. The cells they moved are in `cells`.
    pub shifts: Vec<(usize, usize, aster_sheets::shift::CellShift)>,
    /// Sheets whose pictures and charts changed (moved, resized, deleted,
    /// added, edited): what each picture of the sheet is, by workbook sheet
    /// number.
    pub drawings: BTreeMap<usize, DrawingSave>,
}

/// What became of one picture or chart of a sheet since the file was read
/// or saved.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DrawingEdit {
    /// Its anchor's place among the file's picture anchors; `None` for one
    /// added since.
    pub origin: Option<usize>,
    /// Its place or size changed.
    pub placement: bool,
    /// Its chart was edited: the chart part is written again.
    pub chart: bool,
}

/// The pictures of a sheet as they are now, one [`DrawingEdit`] each in the
/// sheet's order, and how many pictures the file's drawing has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DrawingSave {
    pub edits: Vec<DrawingEdit>,
    pub baseline: usize,
}

/// What changed between the pictures of a sheet as the file has them
/// (`baseline`, read or last saved) and as they are now; `None` when
/// nothing did.
pub fn drawing_changes(
    baseline: &[aster_sheets::Picture],
    now: &[aster_sheets::Picture],
) -> Option<DrawingSave> {
    let mut changed = baseline.len() != now.len();
    let edits: Vec<DrawingEdit> = now
        .iter()
        .map(|p| match baseline.iter().find(|b| b.id == p.id) {
            Some(b) => {
                let placement = b.placement != p.placement;
                let chart = match (&b.chart, &p.chart) {
                    (Some(a), Some(c)) => !Arc::ptr_eq(a, c) && a != c,
                    (None, None) => false,
                    _ => true,
                };
                changed |= placement || chart;
                DrawingEdit {
                    origin: b.origin,
                    placement,
                    chart,
                }
            }
            None => {
                changed = true;
                DrawingEdit {
                    origin: None,
                    placement: true,
                    chart: p.chart.is_some(),
                }
            }
        })
        .collect();
    // A picture that went.
    changed |= baseline.iter().any(|b| !now.iter().any(|p| p.id == b.id));
    changed.then_some(DrawingSave {
        edits,
        baseline: baseline.len(),
    })
}

/// The widths and heights to write for sheet `index`, from the model's
/// sizes in pixels.
fn sizes_of(sheet: &aster_sheets::Sheet, index: usize, changes: &Changes, digit: f64) -> Sizes {
    // The entry `u32::MAX` of the changed columns stands for the sheet's
    // default width.
    let in_sheet = |set: &BTreeSet<(usize, u32)>| -> Vec<u32> {
        set.range((index, 0)..=(index, u32::MAX))
            .map(|&(_, i)| i)
            .filter(|i| *i != u32::MAX)
            .collect()
    };
    let styled = |columns: bool| -> Vec<u32> {
        changes
            .line_styles
            .range((index, columns, 0)..=(index, columns, u32::MAX))
            .map(|&(_, _, i)| i)
            .collect()
    };
    Sizes {
        default_width: changes
            .columns
            .contains(&(index, u32::MAX))
            .then(|| sheet.columns.default_size() / digit),
        widths: in_sheet(&changes.columns)
            .into_iter()
            .map(|col| (col, sheet.columns.size(col) / digit))
            .collect(),
        heights: in_sheet(&changes.rows)
            .into_iter()
            .map(|row| (row, sheet.row_sizes.size(row) * 0.75))
            .collect(),
        // Hidden lines are written with the size they come back at.
        kept_widths: in_sheet(&changes.columns)
            .into_iter()
            .filter_map(|col| Some((col, sheet.hidden_sizes.get(&(true, col))? / digit)))
            .collect(),
        kept_heights: in_sheet(&changes.rows)
            .into_iter()
            .filter_map(|row| Some((row, sheet.hidden_sizes.get(&(false, row))? * 0.75)))
            .collect(),
        column_styles: styled(true)
            .into_iter()
            .map(|col| {
                (
                    col,
                    sheet.column_style(col),
                    sheet.columns.size(col) / digit,
                )
            })
            .collect(),
        row_styles: styled(false)
            .into_iter()
            .map(|row| (row, sheet.row_style(row)))
            .collect(),
    }
}

/// The package `source` (the file as read) with `workbook`'s changed cells
/// written into it.
pub fn save(source: Vec<u8>, workbook: &Workbook, changes: &Changes) -> Result<Vec<u8>> {
    let mut package = Package::open(source)?;
    let main = package.expect(Kind::Xlsx)?;
    let rels = package.relationships(&main)?;
    let entries = workbook_entries(&package.read(&main)?, &main)?;
    let target = |id: &str| {
        rels.iter()
            .find(|rel| rel.id == id)
            .and_then(|rel| rel.target.clone())
    };
    let strings_part = rels
        .iter()
        .find(|rel| rel.kind == "sharedStrings")
        .and_then(|rel| rel.target.clone())
        .filter(|part| package.has(part));
    let mut strings = match &strings_part {
        Some(part) => {
            let bytes = package.read(part)?;
            Strings::shared(&bytes, part)?
        }
        None => Strings::Inline,
    };
    let plan = sheets::Plan {
        origins: if changes.origins.is_empty() {
            (0..workbook.sheets.len()).map(Some).collect()
        } else {
            changes.origins.clone()
        },
        file_names: entries.sheets.iter().map(|e| e.name.clone()).collect(),
        names: workbook.sheets.iter().map(|s| s.name.clone()).collect(),
    };

    let mut replaced: HashMap<String, Vec<u8>> = HashMap::new();
    let mut removed: HashSet<String> = HashSet::new();
    let mut added: Vec<(String, Vec<u8>)> = Vec::new();
    // New sheets: their index in the workbook and their part.
    let mut new_sheets: Vec<(usize, String)> = Vec::new();
    let folder = main
        .rsplit_once('/')
        .map_or(String::new(), |(dir, _)| format!("{dir}/"));
    let mut next_part = 1;
    // Content types the notes need.
    let mut new_types: Vec<(bool, String, String)> = Vec::new();
    // Column widths count in the Normal font's digit width.
    let normal = workbook
        .styles
        .first()
        .map(|style| (*style.font).clone())
        .unwrap_or_default();
    let digit = crate::xlsx::digit_width(&normal);
    // The looks of conditional formats: new ones go after the file's own.
    let styles_part = rels
        .iter()
        .find(|rel| rel.kind == "styles")
        .and_then(|rel| rel.target.clone())
        .filter(|part| package.has(part));
    let mut dxfs = rules::DxfTable::new(match &styles_part {
        Some(part) if !changes.conditionals.is_empty() => rules::dxf_count(&package.read(part)?),
        _ => 0,
    });
    for (index, sheet) in workbook.sheets.iter().enumerate() {
        if sheet.kind != SheetKind::Worksheet {
            continue;
        }
        let Some(file_index) = plan.origins.get(index).copied().flatten() else {
            // A new sheet: every cell, from an empty worksheet.
            let part = loop {
                let part = format!("{folder}worksheets/sheet{next_part}.xml");
                next_part += 1;
                if !package.has(&part) {
                    break part;
                }
            };
            let cells: BTreeMap<CellRef, Mode> = sheet
                .rows()
                .iter()
                .flat_map(|row| {
                    row.cells
                        .iter()
                        .map(|c| (CellRef::new(row.index, c.col), Mode::Full))
                })
                .collect();
            let sizes = sizes_of(sheet, index, changes, digit);
            let empty = format!("<worksheet xmlns=\"{MAIN}\"><sheetData/></worksheet>");
            let bytes = rewrite_sheet(
                empty.as_bytes(),
                &part,
                sheet,
                &cells,
                Some(sheet.merges.as_slice()),
                &sizes,
                &mut strings,
            )?;
            let mut bytes = if sheet.frozen == (0, 0) {
                bytes
            } else {
                sheets::frozen_xml(&bytes, sheet.frozen)
            };
            if let Some(filter) = &sheet.auto_filter {
                bytes = sheets::filter_xml(&bytes, Some(filter));
            }
            if changes.conditionals.contains(&index) {
                bytes = rules::conditional_xml(&bytes, &sheet.cond_formats, &mut dxfs);
            }
            bytes = sheets::validations_xml(&bytes, &sheet.validations);
            if !sheet.comments.is_empty() {
                bytes = write_notes(
                    &mut package,
                    &mut replaced,
                    &mut added,
                    &mut new_types,
                    &part,
                    bytes,
                    sheet,
                )?;
            }
            if let Some(percent) = changes.zooms.get(&index) {
                bytes = sheets::zoom_xml(&bytes, *percent);
            }
            if !sheet.links().is_empty() {
                bytes = write_links(&mut package, &mut replaced, &mut added, &part, bytes, sheet)?;
            }
            bytes.splice(0..0, XML_DECLARATION.bytes());
            added.push((part.clone(), bytes));
            new_sheets.push((index, part));
            continue;
        };
        let Some(entry) = entries.sheets.get(file_index) else {
            continue;
        };
        let mut cells: BTreeMap<CellRef, Mode> = changes
            .cells
            .range((index, CellRef::new(0, 0))..=(index, CellRef::new(MAX_ROWS, MAX_COLUMNS)))
            .map(|&(_, at)| {
                let mode = if changes.edited.contains(&(index, at)) {
                    Mode::Full
                } else {
                    Mode::Value
                };
                (at, mode)
            })
            .collect();
        let moves: Vec<aster_sheets::structure::Lines> = changes
            .structure
            .iter()
            .filter(|(sheet, _)| *sheet == file_index)
            .map(|(_, lines)| *lines)
            .collect();
        let ops = structure::ops_of(&changes.structure, &changes.shifts, file_index);
        if !ops.is_empty() {
            // Formulas were moved with their cells: each is written out
            // whole, out of any shared group.
            for row in sheet.rows() {
                for cell in row.cells.iter().filter(|c| c.formula.is_some()) {
                    cells.insert(CellRef::new(row.index, cell.col), Mode::Full);
                }
            }
        }
        let merges =
            (changes.merges.contains(&index) || !ops.is_empty()).then_some(sheet.merges.as_slice());
        let sizes = sizes_of(sheet, index, changes, digit);
        // Lines moved on other sheets, which this sheet's conditional
        // formats and validations may name, by the file's sheet names.
        let elsewhere: Vec<(&str, aster_sheets::structure::Lines)> = changes
            .structure
            .iter()
            .filter(|(sheet, _)| *sheet != file_index)
            .filter_map(|(sheet, lines)| Some((plan.file_names.get(*sheet)?.as_str(), *lines)))
            .collect();
        let rules = !elsewhere.is_empty() || plan.changed();
        let frozen = changes.frozen.contains(&index).then_some(sheet.frozen);
        let filter = changes.filters.contains(&index);
        let notes = changes.comments.contains(&index);
        let conditionals = changes.conditionals.contains(&index);
        let validations = changes.validations.contains(&index);
        let links = changes.hyperlinks.contains(&index);
        let zoom = changes.zooms.get(&index).copied();
        let cells_changed = !(cells.is_empty()
            && merges.is_none()
            && sizes.is_empty()
            && frozen.is_none()
            && !filter
            && !notes
            && !conditionals
            && !validations
            && !links
            && zoom.is_none());
        if !cells_changed && !rules {
            continue;
        }
        let Some(part) = target(&entry.rel).filter(|part| package.has(part)) else {
            continue;
        };
        let mut bytes = package.read(&part)?;
        let mut touched = cells_changed;
        if rules
            && let Some(edited) =
                structure::rule_formulas(&bytes, &entry.name, &elsewhere, &|f| plan.formula(f))
        {
            bytes = edited;
            touched = true;
        }
        if !touched {
            continue;
        }
        if !ops.is_empty() {
            bytes = structure::restructure_sheet(&bytes, &part, &entry.name, &ops)?;
        }
        if !moves.is_empty() {
            for rel in package.relationships(&part)? {
                if rel.kind == "drawing"
                    && let Some(drawing) = rel.target.clone().filter(|d| package.has(d))
                {
                    let moved = structure::move_anchors(&package.read(&drawing)?, &moves);
                    replaced.insert(key(&drawing), moved);
                }
                let Some(target) = rel.target.filter(|t| package.has(t)) else {
                    continue;
                };
                match rel.kind.as_str() {
                    "comments" | "threadedComment" => {
                        let moved = comments::move_notes(&package.read(&target)?, &moves);
                        replaced.insert(key(&target), moved);
                    }
                    "vmlDrawing" => {
                        let moved = comments::move_boxes(&package.read(&target)?, &moves);
                        replaced.insert(key(&target), moved);
                    }
                    _ => {}
                }
            }
        }
        let mut rewritten =
            rewrite_sheet(&bytes, &part, sheet, &cells, merges, &sizes, &mut strings)?;
        if let Some(frozen) = frozen {
            rewritten = sheets::frozen_xml(&rewritten, frozen);
        }
        if filter {
            rewritten = sheets::filter_xml(&rewritten, sheet.auto_filter.as_ref());
        }
        if conditionals {
            rewritten = rules::conditional_xml(&rewritten, &sheet.cond_formats, &mut dxfs);
        }
        if validations {
            rewritten = rules::validations_replace_xml(&rewritten, &sheet.validations);
        }
        if notes {
            rewritten = write_notes(
                &mut package,
                &mut replaced,
                &mut added,
                &mut new_types,
                &part,
                rewritten,
                sheet,
            )?;
        }
        if let Some(percent) = zoom {
            rewritten = sheets::zoom_xml(&rewritten, percent);
        }
        if links {
            rewritten = write_links(
                &mut package,
                &mut replaced,
                &mut added,
                &part,
                rewritten,
                sheet,
            )?;
        }
        replaced.insert(key(&part), rewritten);
    }

    // Defined names (print areas, filters, named ranges) follow the lines,
    // then the sheets.
    if !changes.structure.is_empty()
        || !changes.shifts.is_empty()
        || plan.changed()
        || !changes.print_areas.is_empty()
    {
        let mut bytes = package.read(&main)?;
        for k in 0..=changes.structure.len() {
            let shifts = changes.shifts.iter().filter(|(_, at, _)| *at == k);
            let lines = changes.structure.get(k);
            let ops = shifts
                .map(|(index, _, shift)| (*index, structure::Op::Shift(*shift)))
                .chain(lines.map(|(index, lines)| (*index, structure::Op::Lines(*lines))));
            for (index, op) in ops {
                if let Some(target) = plan.file_names.get(index) {
                    bytes = structure::move_names(
                        &bytes,
                        &plan.file_names,
                        target,
                        std::slice::from_ref(&op),
                    );
                }
            }
        }
        // Charts plot cells: their references follow the lines too.
        if !changes.structure.is_empty() {
            let moves: Vec<(&str, aster_sheets::structure::Lines)> = changes
                .structure
                .iter()
                .filter_map(|(index, lines)| Some((plan.file_names.get(*index)?.as_str(), *lines)))
                .collect();
            for name in package.part_names() {
                let lower = name.to_ascii_lowercase();
                if lower.contains("/charts/chart")
                    && lower.ends_with(".xml")
                    && !removed.contains(&key(&name))
                {
                    let bytes = package.read(&name)?;
                    if let Some(edited) = structure::chart_refs(&bytes, &moves) {
                        replaced.insert(key(&name), edited);
                    }
                }
            }
        }
        if plan.changed() {
            let rels_part = crate::package::rels_name(&main);
            let mut rels_bytes = package.read(&rels_part)?;
            let types = "[Content_Types].xml";
            let mut types_bytes = package.read(types)?;
            // New sheets: a relationship, a content type, an entry.
            let first = sheets::free_rel_number(&rels_bytes);
            let kind = sheets::worksheet_type(&rels_bytes);
            let mut ids = Vec::new();
            let mut items = String::new();
            let mut overrides = String::new();
            for (number, (index, part)) in (first..).zip(&new_sheets) {
                let id = format!("rId{number}");
                let relative = part.strip_prefix(&folder).unwrap_or(part);
                items.push_str(&format!(
                    "<Relationship Id=\"{id}\" Type=\"{kind}\" Target=\"{relative}\"/>"
                ));
                overrides.push_str(&format!(
                    "<Override PartName=\"/{part}\" ContentType=\"{WORKSHEET_TYPE}\"/>"
                ));
                ids.push((*index, id));
            }
            if !items.is_empty() {
                rels_bytes = sheets::append_to_root(&rels_bytes, &items);
                types_bytes = sheets::append_to_root(&types_bytes, &overrides);
            }
            // Deleted sheets: their part, its relationships, its entries.
            for f in plan.deleted() {
                let Some(entry) = entries.sheets.get(f) else {
                    continue;
                };
                if let Some(edited) =
                    remove_element(&rels_bytes, &rels_part, "Relationship", |attr| {
                        attr("Id").as_deref() == Some(entry.rel.as_str())
                    })?
                {
                    rels_bytes = edited;
                }
                if let Some(part) = target(&entry.rel) {
                    let name = format!("/{part}");
                    if let Some(edited) = remove_element(&types_bytes, types, "Override", |attr| {
                        attr("PartName").is_some_and(|n| n.eq_ignore_ascii_case(&name))
                    })? {
                        types_bytes = edited;
                    }
                    removed.insert(key(&part));
                    removed.insert(key(&crate::package::rels_name(&part)));
                    replaced.remove(&key(&part));
                }
            }
            bytes = sheets::workbook_xml(&bytes, &plan, &ids);
            // The worksheets' names as the file listed them and as they
            // are now, for the document properties.
            let worksheet_names: (Vec<String>, Vec<String>) = (
                entries
                    .sheets
                    .iter()
                    .filter(|e| rels.iter().any(|r| r.id == e.rel && r.kind == "worksheet"))
                    .map(|e| e.name.clone())
                    .collect(),
                workbook
                    .sheets
                    .iter()
                    .filter(|s| s.kind == SheetKind::Worksheet)
                    .map(|s| s.name.clone())
                    .collect(),
            );
            replaced.insert(key(&rels_part), rels_bytes);
            replaced.insert(key(types), types_bytes);
            // Charts plot cells by sheet name; Excel lists the sheets in
            // the document properties.
            for name in package.part_names() {
                let lower = name.to_ascii_lowercase();
                let chart = lower.contains("/charts/chart") && lower.ends_with(".xml");
                if (chart || lower == "docprops/app.xml") && !removed.contains(&key(&name)) {
                    let bytes = current(&mut package, &replaced, &name)?;
                    let edited = if chart {
                        sheets::chart_xml(&bytes, &plan)
                    } else {
                        sheets::app_xml(&bytes, &plan, &worksheet_names)
                    };
                    if let Some(edited) = edited {
                        replaced.insert(key(&name), edited);
                    }
                }
            }
        }
        // The print areas as the model has them, whatever the lines and
        // sheets did to the file's: written last, with the sheets' names and
        // places as they are now.
        let edits: Vec<(usize, Option<String>)> = changes
            .print_areas
            .iter()
            .filter_map(|&index| {
                let sheet = workbook.sheets.get(index)?;
                let formula = (!sheet.print_area.is_empty())
                    .then(|| aster_sheets::print_area::format(&sheet.name, &sheet.print_area));
                Some((index, formula))
            })
            .collect();
        if !edits.is_empty() {
            bytes = sheets::print_areas_xml(&bytes, &edits);
        }
        replaced.insert(key(&main), bytes);
    }

    // Pictures and charts: moved, resized, deleted, added, edited.
    if !changes.drawings.is_empty() {
        let mut ctx = drawing::Ctx {
            package: &mut package,
            replaced: &mut replaced,
            removed: &mut removed,
            added: &mut added,
            types: &mut new_types,
        };
        for (&index, saved) in &changes.drawings {
            let Some(sheet) = workbook.sheets.get(index) else {
                continue;
            };
            if sheet.kind != SheetKind::Worksheet {
                continue;
            }
            let part = match plan.origins.get(index).copied().flatten() {
                Some(file_index) => {
                    let Some(entry) = entries.sheets.get(file_index) else {
                        continue;
                    };
                    match target(&entry.rel).filter(|part| ctx.package.has(part)) {
                        Some(part) => part,
                        None => continue,
                    }
                }
                None => match new_sheets.iter().find(|(i, _)| *i == index) {
                    Some((_, part)) => part.clone(),
                    None => continue,
                },
            };
            let bytes = ctx.read_part(&part)?;
            let save = drawing::Save {
                workbook,
                sheet,
                edits: &saved.edits,
                baseline: saved.baseline,
            };
            let edited = drawing::write(&mut ctx, &save, &part, bytes.clone())?;
            if edited != bytes {
                ctx.put_part(&part, edited);
            }
        }
    }

    // Styles added for typed dates and percentages go to the end of the
    // cell formats.
    if let Some(part) = rels
        .iter()
        .find(|rel| rel.kind == "styles")
        .and_then(|rel| rel.target.clone())
        .filter(|part| package.has(part))
    {
        let bytes = package.read(&part)?;
        if let Some(edited) = append_formats(&bytes, &part, workbook)? {
            replaced.insert(key(&part), edited);
        }
        // The looks new conditional formats use.
        if !dxfs.is_empty() {
            let bytes = current(&mut package, &replaced, &part)?;
            replaced.insert(key(&part), rules::append_dxfs(&bytes, &dxfs));
        }
    }

    if let (Some(part), Strings::Shared(shared)) = (&strings_part, &strings)
        && !shared.added.is_empty()
    {
        let bytes = package.read(part)?;
        replaced.insert(key(part), shared.append(&bytes, part)?);
    }

    if (changes.formulas_changed
        || !changes.structure.is_empty()
        || !changes.shifts.is_empty()
        || plan.changed())
        && let Some(chain) = rels
            .iter()
            .find(|rel| rel.kind == "calcChain")
            .and_then(|rel| rel.target.clone())
    {
        removed.insert(key(&chain));
        let rels_part = crate::package::rels_name(&main);
        let bytes = current(&mut package, &replaced, &rels_part)?;
        if let Some(edited) = remove_element(&bytes, &rels_part, "Relationship", |attr| {
            attr("Type").is_some_and(|kind| kind.ends_with("/calcChain"))
        })? {
            replaced.insert(key(&rels_part), edited);
        }
        let types = "[Content_Types].xml";
        let bytes = current(&mut package, &replaced, types)?;
        let chain_name = format!("/{chain}");
        if let Some(edited) = remove_element(&bytes, types, "Override", |attr| {
            attr("PartName").is_some_and(|name| name.eq_ignore_ascii_case(&chain_name))
        })? {
            replaced.insert(key(types), edited);
        }
    }
    if !new_types.is_empty() {
        let types = "[Content_Types].xml";
        let bytes = current(&mut package, &replaced, types)?;
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let mut items = String::new();
        for (default, name, kind) in &new_types {
            let item = if *default {
                if text
                    .to_ascii_lowercase()
                    .contains(&format!("extension=\"{name}\""))
                    || items.contains(&format!("Extension=\"{name}\""))
                {
                    continue;
                }
                format!("<Default Extension=\"{name}\" ContentType=\"{kind}\"/>")
            } else {
                format!("<Override PartName=\"{name}\" ContentType=\"{kind}\"/>")
            };
            items.push_str(&item);
        }
        if !items.is_empty() {
            replaced.insert(key(types), sheets::append_to_root(&bytes, &items));
        }
    }
    package.rewrite_adding(&replaced, &removed, &added)
}

/// Write a sheet's links (see [`links`]): the sheet's XML back, with its
/// relationships part brought up to date in `replaced` or `added`.
fn write_links(
    package: &mut Package,
    replaced: &mut HashMap<String, Vec<u8>>,
    added: &mut Vec<(String, Vec<u8>)>,
    part: &str,
    sheet_xml: Vec<u8>,
    sheet: &aster_sheets::Sheet,
) -> Result<Vec<u8>> {
    let rels_part = crate::package::rels_name(part);
    let in_added = added
        .iter()
        .position(|(name, _)| key(name) == key(&rels_part));
    let existing = match in_added {
        Some(i) => Some(added[i].1.clone()),
        None if replaced.contains_key(&key(&rels_part)) || package.has(&rels_part) => {
            Some(current(package, replaced, &rels_part)?)
        }
        None => None,
    };
    let written = links::links_xml(&sheet_xml, existing.as_deref(), sheet.links());
    if let Some(rels) = written.rels {
        match in_added {
            Some(i) => added[i].1 = rels,
            None if existing.is_some() => {
                replaced.insert(key(&rels_part), rels);
            }
            None => added.push((rels_part, rels)),
        }
    }
    Ok(written.xml)
}

/// Write a sheet's notes (see [`comments`]): the sheet's XML back, the
/// other parts into `replaced` and `added`, content types to add into
/// `types`.
fn write_notes(
    package: &mut Package,
    replaced: &mut HashMap<String, Vec<u8>>,
    added: &mut Vec<(String, Vec<u8>)>,
    types: &mut Vec<(bool, String, String)>,
    part: &str,
    sheet_xml: Vec<u8>,
    sheet: &aster_sheets::Sheet,
) -> Result<Vec<u8>> {
    let mut parts = comments::Parts::default();
    let names: Vec<String> = added.iter().map(|(name, _)| key(name)).collect();
    let snapshot = replaced.clone();
    let bytes = comments::write(
        package,
        &|package, name| current(package, &snapshot, name),
        &|package, name| package.has(name) || names.contains(&key(name)),
        part,
        sheet_xml,
        &sheet.comments,
        &mut parts,
    )?;
    for (name, bytes) in parts.replaced {
        replaced.insert(key(&name), bytes);
    }
    added.extend(parts.added);
    types.extend(parts.types);
    Ok(bytes)
}

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const WORKSHEET_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";
const XML_DECLARATION: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

/// A part as this save has it so far.
fn current(
    package: &mut Package,
    replaced: &HashMap<String, Vec<u8>>,
    part: &str,
) -> Result<Vec<u8>> {
    match replaced.get(&key(part)) {
        Some(bytes) => Ok(bytes.clone()),
        None => package.read(part),
    }
}

fn key(part: &str) -> String {
    part.trim_start_matches('/').to_ascii_lowercase()
}

/// How much of a cell is rewritten.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// Everything: its formula, value, type and format.
    Full,
    /// Only the result of a formula whose text is unchanged.
    Value,
}

// --- Shared strings ---

enum Strings {
    Shared(Shared),
    /// No shared strings part: text is written inline.
    Inline,
}

struct Shared {
    index: HashMap<Arc<str>, usize>,
    existing: usize,
    added: Vec<Arc<str>>,
    /// References written to cells, for the part's `count`.
    references: usize,
}

impl Strings {
    fn shared(bytes: &[u8], part: &str) -> Result<Self> {
        let list = shared_strings(bytes, part)?;
        let mut index = HashMap::with_capacity(list.len());
        for (i, text) in list.iter().enumerate() {
            index.entry(text.clone()).or_insert(i);
        }
        Ok(Strings::Shared(Shared {
            index,
            existing: list.len(),
            added: Vec::new(),
            references: 0,
        }))
    }
}

impl Shared {
    fn index_of(&mut self, text: &Arc<str>) -> usize {
        self.references += 1;
        if let Some(&i) = self.index.get(text) {
            return i;
        }
        let i = self.existing + self.added.len();
        self.index.insert(text.clone(), i);
        self.added.push(text.clone());
        i
    }

    /// The part with the new strings added before `</sst>` and its counts
    /// brought up to date.
    fn append(&self, bytes: &[u8], part: &str) -> Result<Vec<u8>> {
        let (bom, xml) = split_bom(bytes);
        let mut reader = Reader::from_reader(xml);
        reader.config_mut().check_end_names = false;
        let mut start_tag: Option<(usize, usize, bool, String)> = None;
        let mut close: Option<usize> = None;
        loop {
            let before = reader.buffer_position() as usize;
            let event = reader.read_event().map_err(|e| Error::broken(part, e))?;
            let after = reader.buffer_position() as usize;
            match event {
                Event::Start(e) if local(&e) == "sst" => {
                    start_tag = Some((before, after, false, prefix(&e)));
                }
                Event::Empty(e) if local(&e) == "sst" => {
                    start_tag = Some((before, after, true, prefix(&e)));
                }
                Event::End(e) if e.local_name().as_ref() == "sst" => close = Some(before),
                Event::Eof => break,
                _ => {}
            }
        }
        let (start, open_end, empty, p) =
            start_tag.ok_or_else(|| Error::broken(part, "no <sst>"))?;
        let tag = &xml[start..open_end];
        let count = attribute(tag, "count").and_then(|c| c.parse::<usize>().ok());
        let unique = self.existing + self.added.len();
        let mut new_tag = String::from_utf8_lossy(tag).into_owned();
        new_tag = set_attribute(&new_tag, "uniqueCount", &unique.to_string());
        if let Some(count) = count {
            new_tag = set_attribute(&new_tag, "count", &(count + self.references).to_string());
        }
        let mut items = String::new();
        for text in &self.added {
            items.push_str(&format!("<{p}si>{}</{p}si>", text_element(&p, text)));
        }
        let mut out = Vec::with_capacity(bytes.len() + items.len() + 32);
        out.extend_from_slice(bom);
        out.extend_from_slice(&xml[..start]);
        if empty {
            let open = new_tag
                .trim_end_matches('>')
                .trim_end_matches('/')
                .trim_end();
            out.extend_from_slice(open.as_bytes());
            out.push(b'>');
            out.extend_from_slice(items.as_bytes());
            out.extend_from_slice(format!("</{p}sst>").as_bytes());
            out.extend_from_slice(&xml[open_end..]);
        } else {
            let close = close.ok_or_else(|| Error::broken(part, "no </sst>"))?;
            out.extend_from_slice(new_tag.as_bytes());
            out.extend_from_slice(&xml[open_end..close]);
            out.extend_from_slice(items.as_bytes());
            out.extend_from_slice(&xml[close..]);
        }
        Ok(out)
    }
}

// --- Scanning a worksheet ---

struct FormulaSpan {
    start: usize,
    end: usize,
    /// `si` of a shared formula, and whether this cell holds its text.
    shared: Option<(u32, bool)>,
}

struct CellSpan {
    col: u32,
    start: usize,
    end: usize,
    /// The start tag's attributes, values as written.
    attributes: Vec<(String, String)>,
    formula: Option<FormulaSpan>,
}

struct RowSpan {
    index: u32,
    start: usize,
    /// Where the start tag ends.
    open_end: usize,
    end: usize,
    /// Where `</row>` starts; `None` for `<row/>`.
    close: Option<usize>,
    cells: Vec<CellSpan>,
}

struct DataSpan {
    start: usize,
    open_end: usize,
    end: usize,
    close: Option<usize>,
}

struct Scan {
    /// The namespace prefix the cells are written with, `x:` or nothing.
    prefix: String,
    data: Option<DataSpan>,
    rows: Vec<RowSpan>,
}

fn local<'a>(e: &'a BytesStart<'_>) -> &'a str {
    let name = e.name().into_inner();
    name.rsplit(':').next().unwrap_or(name)
}

fn prefix(e: &BytesStart<'_>) -> String {
    let name = e.name().into_inner();
    match name.rsplit_once(':') {
        Some((p, _)) => format!("{p}:"),
        None => String::new(),
    }
}

fn attributes(e: &BytesStart<'_>) -> Vec<(String, String)> {
    e.attributes()
        .flatten()
        .map(|a| (a.key.into_inner().to_owned(), a.value.to_string()))
        .collect()
}

fn find<'a>(attributes: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attributes
        .iter()
        .find(|(k, _)| k.rsplit(':').next() == Some(name))
        .map(|(_, v)| v.as_str())
}

fn split_bom(bytes: &[u8]) -> (&[u8], &[u8]) {
    match bytes.strip_prefix(b"\xEF\xBB\xBF") {
        Some(rest) => (&bytes[..3], rest),
        None => (&[], bytes),
    }
}

fn scan(xml: &[u8], part: &str) -> Result<Scan> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().check_end_names = false;
    let mut out = Scan {
        prefix: String::new(),
        data: None,
        rows: Vec::new(),
    };
    let mut in_data = false;
    let mut row: Option<RowSpan> = None;
    let mut cell: Option<CellSpan> = None;
    let mut formula: Option<(usize, Option<(u32, bool)>)> = None;
    let mut next_row = 0u32;
    let mut next_col = 0u32;
    loop {
        let before = reader.buffer_position() as usize;
        let event = reader.read_event().map_err(|e| Error::broken(part, e))?;
        let after = reader.buffer_position() as usize;
        match event {
            Event::Start(e) | Event::Empty(e) if !in_data && local(&e) == "sheetData" => {
                let empty = after >= 2 && xml[after - 2] == b'/';
                out.prefix = prefix(&e);
                out.data = Some(DataSpan {
                    start: before,
                    open_end: after,
                    end: after,
                    close: None,
                });
                in_data = !empty;
            }
            Event::End(e) if in_data && e.local_name().as_ref() == "sheetData" => {
                if let Some(data) = &mut out.data {
                    data.close = Some(before);
                    data.end = after;
                }
                in_data = false;
            }
            Event::Start(e) | Event::Empty(e)
                if in_data && cell.is_none() && local(&e) == "row" =>
            {
                let attrs = attributes(&e);
                let index = find(&attrs, "r")
                    .and_then(|r| r.parse::<u32>().ok())
                    .filter(|r| (1..=MAX_ROWS).contains(r))
                    .map_or(next_row, |r| r - 1);
                next_row = index + 1;
                next_col = 0;
                let empty = xml[after - 2] == b'/';
                let span = RowSpan {
                    index,
                    start: before,
                    open_end: after,
                    end: after,
                    close: None,
                    cells: Vec::new(),
                };
                if empty {
                    out.rows.push(span);
                } else {
                    row = Some(span);
                }
            }
            Event::End(e)
                if row.is_some() && cell.is_none() && e.local_name().as_ref() == "row" =>
            {
                if let Some(mut span) = row.take() {
                    span.close = Some(before);
                    span.end = after;
                    out.rows.push(span);
                }
            }
            Event::Start(e) | Event::Empty(e)
                if row.is_some() && cell.is_none() && local(&e) == "c" =>
            {
                let attrs = attributes(&e);
                let col = find(&attrs, "r")
                    .and_then(CellRef::parse)
                    .map_or(next_col, |at| at.col);
                next_col = col + 1;
                let span = CellSpan {
                    col,
                    start: before,
                    end: after,
                    attributes: attrs,
                    formula: None,
                };
                if xml[after - 2] == b'/' {
                    if let Some(row) = &mut row {
                        row.cells.push(span);
                    }
                } else {
                    cell = Some(span);
                }
            }
            Event::Start(e) | Event::Empty(e) if cell.is_some() && local(&e) == "f" => {
                let attrs = attributes(&e);
                let shared = (find(&attrs, "t") == Some("shared"))
                    .then(|| find(&attrs, "si").and_then(|si| si.parse::<u32>().ok()))
                    .flatten()
                    .map(|si| (si, find(&attrs, "ref").is_some()));
                if xml[after - 2] == b'/' {
                    if let Some(cell) = &mut cell {
                        cell.formula = Some(FormulaSpan {
                            start: before,
                            end: after,
                            shared,
                        });
                    }
                } else {
                    formula = Some((before, shared));
                }
            }
            Event::End(e) if formula.is_some() && e.local_name().as_ref() == "f" => {
                if let (Some((start, shared)), Some(cell)) = (formula.take(), &mut cell) {
                    cell.formula = Some(FormulaSpan {
                        start,
                        end: after,
                        shared,
                    });
                }
            }
            Event::End(e)
                if cell.is_some() && formula.is_none() && e.local_name().as_ref() == "c" =>
            {
                if let (Some(mut span), Some(row)) = (cell.take(), &mut row) {
                    span.end = after;
                    row.cells.push(span);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(out)
}

// --- Writing cells ---

/// Text for XML content: the five characters XML reserves, and characters
/// XML cannot hold as OOXML's `_xHHHH_`.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' => out.push(c),
            '\r' => out.push_str("_x000D_"),
            c if (c as u32) < 0x20 || c == '\u{FFFE}' || c == '\u{FFFF}' => {
                out.push_str(&format!("_x{:04X}_", c as u32));
            }
            // A literal "_x0041_" must not read as an escape.
            '_' if chars.get(i + 1) == Some(&'x')
                && chars.len() > i + 6
                && chars[i + 2..i + 6].iter().all(char::is_ascii_hexdigit)
                && chars[i + 6] == '_' =>
            {
                out.push_str("_x005F_");
            }
            c => out.push(c),
        }
    }
    out
}

fn text_element(p: &str, text: &str) -> String {
    let space = if text.starts_with(char::is_whitespace) || text.ends_with(char::is_whitespace) {
        " xml:space=\"preserve\""
    } else {
        ""
    };
    format!("<{p}t{space}>{}</{p}t>", escape(text))
}

/// A number as XML Schema writes a double, shortest form that reads back
/// the same.
fn number(value: f64) -> String {
    let magnitude = value.abs();
    if magnitude != 0.0 && !(1e-6..1e20).contains(&magnitude) {
        format!("{value:E}")
    } else {
        format!("{value}")
    }
}

/// The value part of a cell: its `t` attribute and what follows the
/// formula.
fn value_xml(
    p: &str,
    value: &Value,
    has_formula: bool,
    strings: &mut Strings,
) -> (Option<&'static str>, String) {
    match value {
        Value::Empty => (None, String::new()),
        Value::Number(n) => (None, format!("<{p}v>{}</{p}v>", number(*n))),
        Value::Bool(b) => (Some("b"), format!("<{p}v>{}</{p}v>", u8::from(*b))),
        Value::Error(e) => (Some("e"), format!("<{p}v>{}</{p}v>", escape(e))),
        Value::Text(text) if has_formula => (Some("str"), format!("<{p}v>{}</{p}v>", escape(text))),
        Value::Text(text) => match strings {
            Strings::Shared(shared) => {
                (Some("s"), format!("<{p}v>{}</{p}v>", shared.index_of(text)))
            }
            Strings::Inline => (
                Some("inlineStr"),
                format!("<{p}is>{}</{p}is>", text_element(p, text)),
            ),
        },
    }
}

/// A whole `<c>` for `cell` at `at`.
fn cell_xml(p: &str, at: CellRef, cell: &Cell, strings: &mut Strings) -> String {
    let style = if cell.style != 0 {
        format!(" s=\"{}\"", cell.style)
    } else {
        String::new()
    };
    let (kind, value) = value_xml(p, &cell.value, cell.formula.is_some(), strings);
    let kind = kind.map(|t| format!(" t=\"{t}\"")).unwrap_or_default();
    let formula = cell
        .formula
        .as_ref()
        .map(|f| format!("<{p}f>{}</{p}f>", escape(f)))
        .unwrap_or_default();
    if formula.is_empty() && value.is_empty() {
        return format!("<{p}c r=\"{at}\"{style}/>");
    }
    format!("<{p}c r=\"{at}\"{style}{kind}>{formula}{value}</{p}c>")
}

/// A formula cell with a new result: its start tag's attributes (but `t`)
/// and its `<f>` as they were, a new `<v>`.
fn value_only_xml(
    p: &str,
    xml: &[u8],
    span: &CellSpan,
    formula: &FormulaSpan,
    cell: &Cell,
    strings: &mut Strings,
) -> String {
    let (kind, value) = value_xml(p, &cell.value, true, strings);
    let mut out = format!("<{p}c");
    for (k, v) in &span.attributes {
        if k.rsplit(':').next() != Some("t") {
            out.push_str(&format!(" {k}=\"{v}\""));
        }
    }
    if let Some(kind) = kind {
        out.push_str(&format!(" t=\"{kind}\""));
    }
    out.push('>');
    out.push_str(&String::from_utf8_lossy(&xml[formula.start..formula.end]));
    out.push_str(&value);
    out.push_str(&format!("</{p}c>"));
    out
}

fn rewrite_sheet(
    bytes: &[u8],
    part: &str,
    sheet: &aster_sheets::Sheet,
    cells: &BTreeMap<CellRef, Mode>,
    merges: Option<&[aster_sheets::CellRange]>,
    sizes: &Sizes,
    strings: &mut Strings,
) -> Result<Vec<u8>> {
    let (bom, xml) = split_bom(bytes);
    let scan = scan(xml, part)?;
    let data = scan
        .data
        .as_ref()
        .ok_or_else(|| Error::broken(part, "no <sheetData>"))?;
    let p = scan.prefix.clone();

    // A changed cell that holds the text of a shared formula takes it away
    // from the others: they are written out with their own formulas.
    let mut cells = cells.clone();
    let mut broken = BTreeSet::new();
    for row in &scan.rows {
        for span in &row.cells {
            let at = CellRef::new(row.index, span.col);
            if let (
                Some(Mode::Full),
                Some(FormulaSpan {
                    shared: Some((si, true)),
                    ..
                }),
            ) = (cells.get(&at), &span.formula)
            {
                broken.insert(*si);
            }
        }
    }
    if !broken.is_empty() {
        for row in &scan.rows {
            for span in &row.cells {
                if let Some(FormulaSpan {
                    shared: Some((si, _)),
                    ..
                }) = &span.formula
                    && broken.contains(si)
                {
                    cells.insert(CellRef::new(row.index, span.col), Mode::Full);
                }
            }
        }
    }

    // Replacements: (start, end, order, text); insertions have start == end.
    let mut ops: Vec<(usize, usize, usize, String)> = Vec::new();
    let mut order = 0usize;
    let mut push = |ops: &mut Vec<(usize, usize, usize, String)>, start, end, text: String| {
        ops.push((start, end, order, text));
        order += 1;
    };
    let rows: BTreeMap<u32, &RowSpan> = scan.rows.iter().map(|r| (r.index, r)).collect();
    let mut by_row: BTreeMap<u32, Vec<(CellRef, Mode)>> = BTreeMap::new();
    for (&at, &mode) in &cells {
        by_row.entry(at.row).or_default().push((at, mode));
    }
    for row in sizes.heights.keys().chain(sizes.row_styles.keys()) {
        by_row.entry(*row).or_default();
    }
    // A row's start tag, with its new height if it has one.
    // A hidden row (no height) keeps the height it had, to come back with.
    // A row's own format is `s` with `customFormat`.
    let row_tag = |tag: String, row: u32| {
        let tag = match sizes.heights.get(&row) {
            Some(points) if *points == 0.0 => {
                let tag = match sizes.kept_heights.get(&row) {
                    Some(kept) => {
                        let tag = set_attribute(&tag, "ht", &number(*kept));
                        set_attribute(&tag, "customHeight", "1")
                    }
                    None => tag,
                };
                set_attribute(&tag, "hidden", "1")
            }
            Some(points) => {
                let tag = structure::drop_attribute(&tag, "hidden");
                let tag = set_attribute(&tag, "ht", &number(*points));
                set_attribute(&tag, "customHeight", "1")
            }
            None => tag,
        };
        match sizes.row_styles.get(&row) {
            Some(Some(style)) => {
                let tag = set_attribute(&tag, "s", &style.to_string());
                set_attribute(&tag, "customFormat", "1")
            }
            Some(None) => {
                let tag = structure::drop_attribute(&tag, "s");
                structure::drop_attribute(&tag, "customFormat")
            }
            None => tag,
        }
    };
    let row_changed =
        |row: u32| sizes.heights.contains_key(&row) || sizes.row_styles.contains_key(&row);
    let mut new_rows: Vec<(u32, String)> = Vec::new();
    for (row_index, targets) in by_row {
        match rows.get(&row_index) {
            Some(row) => {
                let mut appended = String::new();
                for (at, mode) in targets {
                    let model = sheet.cell(at);
                    match row.cells.iter().find(|c| c.col == at.col) {
                        Some(span) => {
                            let text = match (mode, model, &span.formula) {
                                (_, None, _) => String::new(),
                                (Mode::Value, Some(cell), Some(formula))
                                    if cell.formula.is_some() =>
                                {
                                    value_only_xml(&p, xml, span, formula, cell, strings)
                                }
                                (_, Some(cell), _) => cell_xml(&p, at, cell, strings),
                            };
                            push(&mut ops, span.start, span.end, text);
                        }
                        None => {
                            let Some(cell) = model else { continue };
                            let text = cell_xml(&p, at, cell, strings);
                            match row.cells.iter().find(|c| c.col > at.col) {
                                Some(next) => push(&mut ops, next.start, next.start, text),
                                None => appended.push_str(&text),
                            }
                        }
                    }
                }
                let tag = String::from_utf8_lossy(&xml[row.start..row.open_end]).into_owned();
                let resized = row_changed(row_index);
                let tag = row_tag(tag, row_index);
                match (row.close, appended.is_empty()) {
                    (Some(close), _) => {
                        if resized {
                            push(&mut ops, row.start, row.open_end, tag);
                        }
                        if !appended.is_empty() {
                            push(&mut ops, close, close, appended);
                        }
                    }
                    // <row .../> becomes <row ...>cells</row>.
                    (None, false) => {
                        let open = tag.trim_end_matches('>').trim_end_matches('/').trim_end();
                        push(
                            &mut ops,
                            row.start,
                            row.end,
                            format!("{open}>{appended}</{p}row>"),
                        );
                    }
                    (None, true) if resized => push(&mut ops, row.start, row.end, tag),
                    (None, true) => {}
                }
            }
            None => {
                let mut content = String::new();
                for (at, _) in targets {
                    if let Some(cell) = sheet.cell(at) {
                        content.push_str(&cell_xml(&p, at, cell, strings));
                    }
                }
                let open = row_tag(format!("<{p}row r=\"{}\">", row_index + 1), row_index);
                if !content.is_empty() {
                    new_rows.push((row_index, format!("{open}{content}</{p}row>")));
                } else if row_changed(row_index) {
                    let open = open.trim_end_matches('>');
                    new_rows.push((row_index, format!("{open}/>")));
                }
            }
        }
    }
    if !new_rows.is_empty() {
        match data.close {
            Some(close) => {
                for (index, text) in new_rows {
                    let at = scan
                        .rows
                        .iter()
                        .find(|r| r.index > index)
                        .map_or(close, |r| r.start);
                    push(&mut ops, at, at, text);
                }
            }
            None => {
                let tag = String::from_utf8_lossy(&xml[data.start..data.open_end]);
                let open = tag.trim_end_matches('>').trim_end_matches('/').trim_end();
                let rows: String = new_rows.into_iter().map(|(_, text)| text).collect();
                push(
                    &mut ops,
                    data.start,
                    data.end,
                    format!("{open}>{rows}</{p}sheetData>"),
                );
            }
        }
    }
    if let Some(merges) = merges {
        let (start, end, text) = merge_cells(xml, &p, merges);
        push(&mut ops, start, end, text);
    }
    if !sizes.widths.is_empty() || !sizes.column_styles.is_empty() {
        let (start, end, text) = columns_xml(xml, &p, sizes, data.start);
        push(&mut ops, start, end, text);
    }
    if let Some(width) = sizes.default_width {
        let (start, end, text) = default_width_xml(xml, &p, width, data.start);
        push(&mut ops, start, end, text);
    }
    // What is inserted at a place goes before what is replaced from there:
    // `<cols>` before an empty `<sheetData/>` written out with rows.
    ops.sort_by_key(|(start, end, order, _)| (*start, end != start, *order));
    let mut out = Vec::with_capacity(bytes.len() + 256);
    out.extend_from_slice(bom);
    let mut at = 0;
    for (start, end, _, text) in ops {
        if start < at {
            return Err(Error::broken(part, "overlapping changes"));
        }
        out.extend_from_slice(&xml[at..start]);
        out.extend_from_slice(text.as_bytes());
        at = end;
    }
    out.extend_from_slice(&xml[at..]);
    Ok(out)
}

/// Column widths (in digits, as the file counts) and row heights (points)
/// set here, by index.
#[derive(Clone, Debug, Default)]
pub struct Sizes {
    /// The width of the columns that have none of their own, in digits.
    pub default_width: Option<f64>,
    pub widths: Vec<(u32, f64)>,
    pub heights: BTreeMap<u32, f64>,
    /// Columns whose own format changed: index, format (`None` for none),
    /// and width (for a `<col>` that has to be made).
    pub column_styles: Vec<(u32, Option<u32>, f64)>,
    /// Rows whose own format changed: index and format.
    pub row_styles: BTreeMap<u32, Option<u32>>,
    /// The width (digits) and height (points) hidden columns and rows had.
    pub kept_widths: BTreeMap<u32, f64>,
    pub kept_heights: BTreeMap<u32, f64>,
}

impl Sizes {
    pub fn is_empty(&self) -> bool {
        self.default_width.is_none()
            && self.widths.is_empty()
            && self.heights.is_empty()
            && self.column_styles.is_empty()
            && self.row_styles.is_empty()
    }
}

/// The sheet's `<sheetFormatPr>` with a new default column width (digits);
/// a sheet without one gets it before `<cols>` or `<sheetData>`.
fn default_width_xml(xml: &[u8], p: &str, width: f64, data_start: usize) -> (usize, usize, String) {
    let value = format!("{}", (width * 1e6).round() / 1e6);
    let top = top_level(xml);
    if let Some((_, start, end)) = top.iter().find(|(name, _, _)| name == "sheetFormatPr") {
        let element = String::from_utf8_lossy(&xml[*start..*end]).into_owned();
        let (open, _) = start_tag(&element);
        let changed = set_attribute(open, "defaultColWidth", &value);
        return (*start, *end, format!("{changed}{}", &element[open.len()..]));
    }
    let at = top
        .iter()
        .find(|(name, _, _)| name == "cols" || name == "sheetData")
        .map_or(data_start, |(_, start, _)| *start);
    (
        at,
        at,
        format!("<{p}sheetFormatPr defaultColWidth=\"{value}\" defaultRowHeight=\"15\"/>"),
    )
}

/// A `<col>` element: the columns it covers (from 1) and its other
/// attributes as written.
struct Col {
    min: u32,
    max: u32,
    attributes: Vec<(String, String)>,
}

/// The sheet's `<cols>` with new widths: the `<col>` that covers a resized
/// column is split around it, keeping its attributes on every part; a
/// column no `<col>` covers gets one. A sheet without `<cols>` gets it
/// right before `<sheetData>`.
fn columns_xml(xml: &[u8], p: &str, sizes: &Sizes, data_start: usize) -> (usize, usize, String) {
    // Each column changed: a new width, a new format, and its width for a
    // `<col>` that has to be made.
    type Edit = (Option<f64>, Option<Option<u32>>, f64);
    let mut edits: BTreeMap<u32, Edit> = BTreeMap::new();
    for &(index, width) in &sizes.widths {
        let edit = edits.entry(index).or_insert((None, None, width));
        edit.0 = Some(width);
    }
    for &(index, style, width) in &sizes.column_styles {
        let edit = edits.entry(index).or_insert((None, None, width));
        edit.1 = Some(style);
    }
    let children_list = top_level(xml);
    let found = children_list.iter().find(|(name, ..)| name == "cols");
    let mut cols: Vec<Col> = Vec::new();
    if let Some((_, start, end)) = found {
        let element = String::from_utf8_lossy(&xml[*start..*end]).into_owned();
        for (name, raw) in children(&element) {
            if name != "col" {
                continue;
            }
            let mut reader = Reader::from_reader(raw.as_bytes());
            if let Ok(Event::Empty(e) | Event::Start(e)) = reader.read_event() {
                let all = attributes(&e);
                let min = find(&all, "min").and_then(|v| v.parse().ok()).unwrap_or(1);
                let max = find(&all, "max")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(min);
                let attributes = all
                    .into_iter()
                    .filter(|(k, _)| k != "min" && k != "max")
                    .collect();
                cols.push(Col {
                    min,
                    max,
                    attributes,
                });
            }
        }
    }
    for (&index, &(width, style, current)) in &edits {
        let column = index + 1;
        let set = |attributes: &mut Vec<(String, String)>| {
            match width {
                // A hidden column (no width) keeps the width it had, to
                // come back with; Excel wants one, so a column without
                // gets the default.
                Some(0.0) => {
                    attributes.retain(|(k, _)| k != "hidden");
                    if let Some(kept) = sizes.kept_widths.get(&index) {
                        attributes.retain(|(k, _)| k != "width" && k != "customWidth");
                        attributes.push(("width".into(), number(*kept)));
                        attributes.push(("customWidth".into(), "1".into()));
                    } else if !attributes.iter().any(|(k, _)| k == "width") {
                        attributes.push(("width".into(), "8.43".into()));
                    }
                    attributes.push(("hidden".into(), "1".into()));
                }
                Some(width) => {
                    attributes.retain(|(k, _)| k != "width" && k != "customWidth" && k != "hidden");
                    attributes.push(("width".into(), number(width)));
                    attributes.push(("customWidth".into(), "1".into()));
                }
                None => {
                    if !attributes.iter().any(|(k, _)| k == "width") {
                        let width = if current > 0.0 { current } else { 8.43 };
                        attributes.push(("width".into(), number(width)));
                    }
                }
            }
            match style {
                Some(Some(style)) => {
                    attributes.retain(|(k, _)| k != "style");
                    attributes.push(("style".into(), style.to_string()));
                }
                Some(None) => attributes.retain(|(k, _)| k != "style"),
                None => {}
            }
        };
        match cols.iter().position(|c| c.min <= column && column <= c.max) {
            Some(i) => {
                let old = cols.remove(i);
                let mut parts = Vec::new();
                if old.min < column {
                    parts.push(Col {
                        min: old.min,
                        max: column - 1,
                        attributes: old.attributes.clone(),
                    });
                }
                let mut changed = old.attributes.clone();
                set(&mut changed);
                parts.push(Col {
                    min: column,
                    max: column,
                    attributes: changed,
                });
                if old.max > column {
                    parts.push(Col {
                        min: column + 1,
                        max: old.max,
                        attributes: old.attributes,
                    });
                }
                for (offset, part) in parts.into_iter().enumerate() {
                    cols.insert(i + offset, part);
                }
            }
            None => {
                let mut fresh = Vec::new();
                set(&mut fresh);
                let at = cols
                    .iter()
                    .position(|c| c.min > column)
                    .unwrap_or(cols.len());
                cols.insert(
                    at,
                    Col {
                        min: column,
                        max: column,
                        attributes: fresh,
                    },
                );
            }
        }
    }
    let items: String = cols
        .iter()
        .map(|c| {
            let rest: String = c
                .attributes
                .iter()
                .map(|(k, v)| format!(" {k}=\"{v}\""))
                .collect();
            format!("<{p}col min=\"{}\" max=\"{}\"{rest}/>", c.min, c.max)
        })
        .collect();
    let text = format!("<{p}cols>{items}</{p}cols>");
    match found {
        Some((_, start, end)) => (*start, *end, text),
        None => (data_start, data_start, text),
    }
}

/// The worksheet's own children: local name and span.
fn top_level(xml: &[u8]) -> Vec<(String, usize, usize)> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().check_end_names = false;
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    let mut name = String::new();
    loop {
        let before = reader.buffer_position() as usize;
        let Ok(event) = reader.read_event() else {
            break;
        };
        let after = reader.buffer_position() as usize;
        match event {
            Event::Start(e) => {
                if depth == 1 {
                    start = before;
                    name = local(&e).to_owned();
                }
                depth += 1;
            }
            Event::Empty(e) if depth == 1 => out.push((local(&e).to_owned(), before, after)),
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                if depth == 1 {
                    out.push((name.clone(), start, after));
                }
                if depth == 0 {
                    // Where </worksheet> starts.
                    out.push((String::new(), before, before));
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    out
}

/// The replacement for a sheet's `<mergeCells>`: where it goes and what.
/// A sheet without one gets it where the schema puts it: after the
/// elements that come before it, before those that come after.
fn merge_cells(xml: &[u8], p: &str, merges: &[aster_sheets::CellRange]) -> (usize, usize, String) {
    const AFTER: [&str; 23] = [
        "phoneticPr",
        "conditionalFormatting",
        "dataValidations",
        "hyperlinks",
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
    ];
    let text = if merges.is_empty() {
        String::new()
    } else {
        let items: String = merges
            .iter()
            .map(|range| format!("<{p}mergeCell ref=\"{range}\"/>"))
            .collect();
        format!(
            "<{p}mergeCells count=\"{}\">{items}</{p}mergeCells>",
            merges.len()
        )
    };
    let children = top_level(xml);
    if let Some((_, start, end)) = children.iter().find(|(name, ..)| name == "mergeCells") {
        return (*start, *end, text);
    }
    let at = children
        .iter()
        .find(|(name, ..)| AFTER.contains(&name.as_str()) || name == "extLst" || name.is_empty())
        .map_or(xml.len(), |(_, start, _)| *start);
    (at, at, text)
}

// --- Cell formats ---

/// A list element of `styles.xml` (`numFmts`, `fonts`, `cellXfs` ...): where
/// its start tag is, where its end tag starts (`None` for `<x/>`), and the
/// spans of its items.
#[derive(Default)]
struct List {
    open: Option<(usize, usize)>,
    close: Option<usize>,
    items: Vec<(usize, usize)>,
}

/// Find the lists of `styles.xml` and their items.
/// Where `<styleSheet>`'s start tag ends and its prefix, and the lists.
type StyleLists = (Option<(usize, String)>, HashMap<String, List>);

fn style_lists(xml: &[u8], part: &str) -> Result<StyleLists> {
    const LISTS: [(&str, &str); 5] = [
        ("numFmts", "numFmt"),
        ("fonts", "font"),
        ("fills", "fill"),
        ("borders", "border"),
        ("cellXfs", "xf"),
    ];
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().check_end_names = false;
    let mut sheet: Option<(usize, String)> = None;
    let mut lists: HashMap<String, List> = HashMap::new();
    // The list being read, how deep inside it, and where its item started.
    let mut current: Option<(&str, &str)> = None;
    let mut depth = 0usize;
    let mut item_start = 0usize;
    let mut skip_depth = 0usize;
    loop {
        let before = reader.buffer_position() as usize;
        let event = reader.read_event().map_err(|e| Error::broken(part, e))?;
        let after = reader.buffer_position() as usize;
        match event {
            Event::Start(e) if sheet.is_none() && local(&e) == "styleSheet" => {
                sheet = Some((after, prefix(&e)));
            }
            Event::Start(e) if current.is_none() => {
                let name = local(&e).to_owned();
                if let Some(&(list, item)) = LISTS.iter().find(|(l, _)| *l == name)
                    && skip_depth == 0
                    && !lists.contains_key(list)
                {
                    lists.insert(
                        list.to_owned(),
                        List {
                            open: Some((before, after)),
                            ..List::default()
                        },
                    );
                    current = Some((list, item));
                    depth = 0;
                } else if sheet.is_some() {
                    // Lists inside other elements (dxfs, cellStyleXfs) are
                    // not the ones wanted.
                    skip_depth += 1;
                }
            }
            Event::Empty(e) if current.is_none() && skip_depth == 0 => {
                let name = local(&e).to_owned();
                if let Some(&(list, _)) = LISTS.iter().find(|(l, _)| *l == name)
                    && !lists.contains_key(list)
                {
                    lists.insert(
                        list.to_owned(),
                        List {
                            open: Some((before, after)),
                            ..List::default()
                        },
                    );
                }
            }
            Event::End(_) if current.is_none() && skip_depth > 0 => skip_depth -= 1,
            Event::Start(e) if current.is_some() => {
                if depth == 0 && local(&e) == current.map_or("", |c| c.1) {
                    item_start = before;
                }
                depth += 1;
            }
            Event::Empty(e) if current.is_some() => {
                if depth == 0
                    && local(&e) == current.map_or("", |c| c.1)
                    && let Some(list) = lists.get_mut(current.map_or("", |c| c.0))
                {
                    list.items.push((before, after));
                }
            }
            Event::End(e) if current.is_some() => {
                let (list_name, item) = current.unwrap_or(("", ""));
                if depth == 0 && e.local_name().as_ref() == list_name {
                    if let Some(list) = lists.get_mut(list_name) {
                        list.close = Some(before);
                    }
                    current = None;
                    continue;
                }
                depth = depth.saturating_sub(1);
                if depth == 0
                    && e.local_name().as_ref() == item
                    && let Some(list) = lists.get_mut(list_name)
                {
                    list.items.push((item_start, after));
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok((sheet, lists))
}

/// The children of an element as raw text, with their local names.
fn children(element: &str) -> Vec<(String, String)> {
    let mut reader = Reader::from_reader(element.as_bytes());
    reader.config_mut().check_end_names = false;
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    let mut name = String::new();
    loop {
        let before = reader.buffer_position() as usize;
        let Ok(event) = reader.read_event() else {
            break;
        };
        let after = reader.buffer_position() as usize;
        match event {
            Event::Start(e) => {
                if depth == 1 {
                    start = before;
                    name = local(&e).to_owned();
                }
                depth += 1;
            }
            Event::Empty(e) if depth == 1 => {
                out.push((local(&e).to_owned(), element[before..after].to_owned()));
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                if depth == 1 {
                    out.push((name.clone(), element[start..after].to_owned()));
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    out
}

/// The start tag of an element and its name with prefix.
fn start_tag(element: &str) -> (&str, &str) {
    let end = element.find('>').map_or(element.len(), |i| i + 1);
    let tag = &element[..end];
    let name = tag[1..]
        .split(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .next()
        .unwrap_or("");
    (tag, name)
}

/// A font element made from `base` with the style's bold, italic,
/// underline, strikethrough and size; its colour, name and the rest stay.
/// `color` is the new text colour when it changed from the base font's
/// (`Some(None)` for automatic); otherwise the base's `<color>` stays.
fn font_xml(
    base: &str,
    p: &str,
    font: &aster_sheets::Font,
    color: Option<Option<aster_sheets::Rgba>>,
) -> String {
    let kept: String = children(base)
        .into_iter()
        .filter(|(name, _)| !matches!(name.as_str(), "b" | "i" | "u" | "strike" | "sz"))
        .filter(|(name, _)| color.is_none() || name != "color")
        .map(|(_, raw)| raw)
        .collect();
    let mut out = format!("<{p}font>");
    if font.bold {
        out.push_str(&format!("<{p}b/>"));
    }
    if font.italic {
        out.push_str(&format!("<{p}i/>"));
    }
    if font.strike {
        out.push_str(&format!("<{p}strike/>"));
    }
    if font.underline {
        out.push_str(&format!("<{p}u/>"));
    }
    out.push_str(&format!(
        "<{p}sz val=\"{}\"/>",
        number(f64::from(font.size))
    ));
    if let Some(color) = color {
        out.push_str(&color_xml(p, color));
    }
    out.push_str(&kept);
    out.push_str(&format!("</{p}font>"));
    out
}

fn color_xml(p: &str, color: Option<aster_sheets::Rgba>) -> String {
    match color {
        Some([r, g, b, _]) => format!("<{p}color rgb=\"FF{r:02X}{g:02X}{b:02X}\"/>"),
        None => format!("<{p}color auto=\"1\"/>"),
    }
}

fn fill_xml(p: &str, fill: Option<aster_sheets::Rgba>) -> String {
    match fill {
        Some([r, g, b, _]) => format!(
            "<{p}fill><{p}patternFill patternType=\"solid\"><{p}fgColor rgb=\"FF{r:02X}{g:02X}{b:02X}\"/><{p}bgColor indexed=\"64\"/></{p}patternFill></{p}fill>"
        ),
        None => format!("<{p}fill><{p}patternFill patternType=\"none\"/></{p}fill>"),
    }
}

fn border_xml(p: &str, borders: &aster_sheets::Borders) -> String {
    let side = |name: &str, line: &Option<aster_sheets::Line>| match line {
        Some(line) => format!(
            "<{p}{name} style=\"{}\">{}</{p}{name}>",
            line_style(line.style),
            color_xml(p, line.color)
        ),
        None => format!("<{p}{name}/>"),
    };
    format!(
        "<{p}border>{}{}{}{}<{p}diagonal/></{p}border>",
        side("left", &borders.left),
        side("right", &borders.right),
        side("top", &borders.top),
        side("bottom", &borders.bottom)
    )
}

fn line_style(style: aster_sheets::LineStyle) -> &'static str {
    use aster_sheets::LineStyle as L;
    match style {
        L::Hair => "hair",
        L::Thin => "thin",
        L::Medium => "medium",
        L::Thick => "thick",
        L::Double => "double",
        L::Dotted => "dotted",
        L::Dashed => "dashed",
        L::DashDot => "dashDot",
        L::DashDotDot => "dashDotDot",
        L::MediumDashed => "mediumDashed",
        L::MediumDashDot => "mediumDashDot",
        L::MediumDashDotDot => "mediumDashDotDot",
        L::SlantDashDot => "slantDashDot",
    }
}

/// An `<alignment>` for a style, `None` when everything is the default.
fn alignment_xml(p: &str, style: &aster_sheets::CellStyle) -> Option<String> {
    use aster_sheets::{HAlign, Spread, VAlign, VSpread};
    let mut attrs = String::new();
    let horizontal = match (style.spread, style.align) {
        (Spread::Fill, _) => Some("fill"),
        (Spread::Justify, _) => Some("justify"),
        (Spread::CenterContinuous, _) => Some("centerContinuous"),
        (Spread::Distributed, _) => Some("distributed"),
        (Spread::None, Some(HAlign::Left)) => Some("left"),
        (Spread::None, Some(HAlign::Center)) => Some("center"),
        (Spread::None, Some(HAlign::Right)) => Some("right"),
        (Spread::None, None) => None,
    };
    if let Some(name) = horizontal {
        attrs.push_str(&format!(" horizontal=\"{name}\""));
    }
    let vertical = match (style.vspread, style.valign) {
        (VSpread::Justify, _) => Some("justify"),
        (VSpread::Distributed, _) => Some("distributed"),
        (VSpread::None, VAlign::Top) => Some("top"),
        (VSpread::None, VAlign::Center) => Some("center"),
        (VSpread::None, VAlign::Bottom) => None,
    };
    if let Some(name) = vertical {
        attrs.push_str(&format!(" vertical=\"{name}\""));
    }
    let rotation = if style.stacked {
        255
    } else if style.rotation < 0 {
        90 - i32::from(style.rotation.max(-90))
    } else {
        i32::from(style.rotation.min(90))
    };
    if rotation != 0 {
        attrs.push_str(&format!(" textRotation=\"{rotation}\""));
    }
    if style.wrap {
        attrs.push_str(" wrapText=\"1\"");
    }
    if style.indent > 0 {
        attrs.push_str(&format!(" indent=\"{}\"", style.indent));
    }
    if style.shrink {
        attrs.push_str(" shrinkToFit=\"1\"");
    }
    (!attrs.is_empty()).then(|| format!("<{p}alignment{attrs}/>"))
}

/// `styles.xml` with what the styles of `workbook` past the file's own
/// need: number formats in `<numFmts>`, fonts, fills and borders changed
/// here in their lists, and an `<xf>` for each at the end of `cellXfs`,
/// counts updated. Nothing is added twice; nothing else changes. `None`
/// when there is nothing to add.
fn append_formats(bytes: &[u8], part: &str, workbook: &Workbook) -> Result<Option<Vec<u8>>> {
    let (bom, xml) = split_bom(bytes);
    let (sheet, lists) = style_lists(xml, part)?;
    let Some((sheet_end, p)) = sheet else {
        return Ok(None);
    };
    let empty = List::default();
    let list = |name: &str| lists.get(name).unwrap_or(&empty);
    let xfs = list("cellXfs");
    if workbook.styles.len() <= xfs.items.len() || xfs.items.is_empty() || xfs.close.is_none() {
        return Ok(None);
    }
    let text = |(from, to): (usize, usize)| String::from_utf8_lossy(&xml[from..to]).into_owned();

    // Existing number formats, and what is added to each list.
    let mut formats: Vec<(u32, String)> = list("numFmts")
        .items
        .iter()
        .filter_map(|&span| {
            let element = text(span);
            let (tag, _) = start_tag(&element);
            let id = attribute(tag.as_bytes(), "numFmtId")?.parse().ok()?;
            Some((id, unescape(&attribute(tag.as_bytes(), "formatCode")?)))
        })
        .collect();
    let mut next_format = formats
        .iter()
        .map(|(id, _)| id + 1)
        .max()
        .unwrap_or(164)
        .max(164);
    let mut new_formats: Vec<String> = Vec::new();
    let mut added: HashMap<&str, Vec<String>> = HashMap::new();
    let mut add = |list_name: &'static str, existing: usize, element: String| -> u32 {
        let items = added.entry(list_name).or_default();
        let at = items.iter().position(|e| *e == element).unwrap_or_else(|| {
            items.push(element);
            items.len() - 1
        });
        (existing + at) as u32
    };
    let mut new_xfs = String::new();
    for style in &workbook.styles[xfs.items.len()..] {
        let base = style.xf.map_or(0, |i| i as usize).min(xfs.items.len() - 1);
        let base_xf = text(xfs.items[base]);
        let (base_tag, xf_name) = start_tag(&base_xf);
        let base_id = |name: &str| {
            attribute(base_tag.as_bytes(), name)
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0)
        };
        let format_id = if style.format_id == aster_sheets::style::UNNUMBERED_FORMAT {
            let code = style.format.code().to_owned();
            match formats.iter().find(|(_, c)| *c == code) {
                Some((id, _)) => *id,
                None => {
                    let id = next_format;
                    next_format += 1;
                    new_formats.push(format!(
                        "<{p}numFmt numFmtId=\"{id}\" formatCode=\"{}\"/>",
                        escape(&code)
                    ));
                    formats.push((id, code));
                    id
                }
            }
        } else {
            style.format_id
        };
        let fonts = list("fonts");
        let font_id = match style.font_id {
            Some(id) => id,
            None => {
                let base_font = fonts
                    .items
                    .get(base_id("fontId"))
                    .or(fonts.items.first())
                    .map(|&span| text(span))
                    .unwrap_or_else(|| format!("<{p}font/>"));
                let base_color = workbook.styles.get(base).and_then(|s| s.font.color);
                let color = (style.font.color != base_color).then_some(style.font.color);
                add(
                    "fonts",
                    fonts.items.len(),
                    font_xml(&base_font, &p, &style.font, color),
                )
            }
        };
        let fills = list("fills");
        let fill_id = match (style.fill_id, style.fill) {
            (Some(id), _) => id,
            // Every file's first fill is "none".
            (None, None) => 0,
            (None, fill) => add("fills", fills.items.len(), fill_xml(&p, fill)),
        };
        let borders = list("borders");
        let border_id = match style.border_id {
            Some(id) => id,
            None if style.borders.is_empty() => 0,
            None => add(
                "borders",
                borders.items.len(),
                border_xml(&p, &style.borders),
            ),
        };
        let mut tag = base_tag.to_owned();
        for (name, value) in [
            ("numFmtId", format_id),
            ("fontId", font_id),
            ("fillId", fill_id),
            ("borderId", border_id),
        ] {
            tag = set_attribute(&tag, name, &value.to_string());
        }
        for (name, on) in [
            ("applyNumberFormat", format_id != 0),
            ("applyFont", style.font_id.is_none()),
            ("applyFill", style.fill_id.is_none()),
            ("applyBorder", style.border_id.is_none()),
        ] {
            if on {
                tag = set_attribute(&tag, name, "1");
            }
        }
        // A changed alignment is the style's own; otherwise, and for the
        // other children (protection), the base's stay as they were.
        let aligned_alike = workbook.styles.get(base).is_some_and(|b| {
            (b.align, b.valign, b.wrap) == (style.align, style.valign, style.wrap)
                && b.same_layout(style)
        });
        let inner: String = if aligned_alike {
            children(&base_xf).into_iter().map(|(_, raw)| raw).collect()
        } else {
            tag = set_attribute(&tag, "applyAlignment", "1");
            let others: String = children(&base_xf)
                .into_iter()
                .filter(|(name, _)| name != "alignment")
                .map(|(_, raw)| raw)
                .collect();
            format!("{}{others}", alignment_xml(&p, style).unwrap_or_default())
        };
        let open = tag
            .trim_end_matches('>')
            .trim_end_matches('/')
            .trim_end()
            .to_owned();
        if inner.is_empty() {
            new_xfs.push_str(&format!("{open}/>"));
        } else {
            new_xfs.push_str(&format!("{open}>{inner}</{xf_name}>"));
        }
    }

    // Edits, in the order of the file.
    let mut ops: Vec<(usize, usize, String)> = Vec::new();
    let extend = |ops: &mut Vec<(usize, usize, String)>,
                  name: &str,
                  list: &List,
                  items: &[String],
                  fallback: usize| {
        if items.is_empty() {
            return;
        }
        let total = list.items.len() + items.len();
        let joined: String = items.concat();
        match (list.open, list.close) {
            (Some((start, end)), Some(close)) => {
                let tag = text((start, end));
                ops.push((start, end, set_attribute(&tag, "count", &total.to_string())));
                ops.push((close, close, joined));
            }
            (Some((start, end)), None) => {
                let tag = set_attribute(&text((start, end)), "count", &total.to_string());
                let open = tag
                    .trim_end_matches('>')
                    .trim_end_matches('/')
                    .trim_end()
                    .to_owned();
                ops.push((start, end, format!("{open}>{joined}</{p}{name}>")));
            }
            (None, _) => ops.push((
                fallback,
                fallback,
                format!("<{p}{name} count=\"{total}\">{joined}</{p}{name}>"),
            )),
        }
    };
    extend(
        &mut ops,
        "numFmts",
        list("numFmts"),
        &new_formats,
        sheet_end,
    );
    for name in ["fonts", "fills", "borders"] {
        let items = added.get(name).cloned().unwrap_or_default();
        let fallback = list("cellXfs").open.map_or(sheet_end, |(start, _)| start);
        extend(&mut ops, name, list(name), &items, fallback);
    }
    if let (Some((start, end)), Some(close)) = (xfs.open, xfs.close) {
        let tag = text((start, end));
        ops.push((
            start,
            end,
            set_attribute(&tag, "count", &workbook.styles.len().to_string()),
        ));
        ops.push((close, close, new_xfs));
    }
    ops.sort_by_key(|(start, ..)| *start);
    let mut out = Vec::with_capacity(bytes.len() + 512);
    out.extend_from_slice(bom);
    let mut at = 0;
    for (start, end, text) in ops {
        if start < at {
            return Err(Error::broken(part, "overlapping changes"));
        }
        out.extend_from_slice(&xml[at..start]);
        out.extend_from_slice(text.as_bytes());
        at = end;
    }
    out.extend_from_slice(&xml[at..]);
    Ok(Some(out))
}

/// An attribute value as written, with XML's five entities resolved.
fn unescape(value: &str) -> String {
    value
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

// --- Small edits of other parts ---

/// The part without the first element named `name` whose attributes pass
/// `pick`. `None` when there is no such element.
fn remove_element(
    bytes: &[u8],
    part: &str,
    name: &str,
    pick: impl Fn(&dyn Fn(&str) -> Option<String>) -> bool,
) -> Result<Option<Vec<u8>>> {
    let (bom, xml) = split_bom(bytes);
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().check_end_names = false;
    let mut open: Option<usize> = None;
    loop {
        let before = reader.buffer_position() as usize;
        let event = reader.read_event().map_err(|e| Error::broken(part, e))?;
        let after = reader.buffer_position() as usize;
        match event {
            Event::Empty(e) | Event::Start(e) if open.is_none() && local(&e) == name => {
                let attrs = attributes(&e);
                let get = |key: &str| find(&attrs, key).map(str::to_owned);
                if pick(&get) {
                    if xml[after - 2] == b'/' {
                        return Ok(Some(splice(bom, xml, before, after)));
                    }
                    open = Some(before);
                }
            }
            Event::End(e) if e.local_name().as_ref() == name => {
                if let Some(start) = open {
                    return Ok(Some(splice(bom, xml, start, after)));
                }
            }
            Event::Eof => return Ok(None),
            _ => {}
        }
    }
}

fn splice(bom: &[u8], xml: &[u8], start: usize, end: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(xml.len());
    out.extend_from_slice(bom);
    out.extend_from_slice(&xml[..start]);
    out.extend_from_slice(&xml[end..]);
    out
}

/// The value of attribute `name` in a start tag, as written.
fn attribute(tag: &[u8], name: &str) -> Option<String> {
    let text = String::from_utf8_lossy(tag);
    let pattern = format!(" {name}=");
    let at = text.find(&pattern)? + pattern.len();
    let quote = text[at..].chars().next()?;
    let rest = &text[at + 1..];
    Some(rest[..rest.find(quote)?].to_owned())
}

/// A start tag with attribute `name` set to `value`, added if missing.
fn set_attribute(tag: &str, name: &str, value: &str) -> String {
    let pattern = format!(" {name}=");
    if let Some(found) = tag.find(&pattern) {
        let at = found + pattern.len();
        let quote = tag[at..].chars().next().unwrap_or('"');
        if let Some(len) = tag[at + 1..].find(quote) {
            return format!(
                "{}{quote}{value}{quote}{}",
                &tag[..at],
                &tag[at + 1 + len + 1..]
            );
        }
    }
    let end = tag.trim_end_matches('>').trim_end_matches('/');
    let closing = &tag[end.len()..];
    format!("{end} {name}=\"{value}\"{closing}")
}

/// A new workbook with one empty sheet, as a package. `font` is the Normal
/// style's font (`Calibri`, `等线` ...), which sets the column width unit;
/// the formats new entries may take (dates, times, percentages, thousands)
/// are there from the start, so typing a date gives a date format without
/// changing the styles part.
pub fn blank(sheet_name: &str, font: &str) -> Vec<u8> {
    const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    const PKG_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
    const CT: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml";
    let types = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="{CT}.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="{CT}.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="{CT}.styles+xml"/><Override PartName="/xl/sharedStrings.xml" ContentType="{CT}.sharedStrings+xml"/></Types>"#
    );
    let root_rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="{PKG_REL}"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#
    );
    let workbook = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="{MAIN}" xmlns:r="{REL}"><bookViews><workbookView/></bookViews><sheets><sheet name="{}" sheetId="1" r:id="rId1"/></sheets></workbook>"#,
        escape(sheet_name)
    );
    let workbook_rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="{PKG_REL}"><Relationship Id="rId1" Type="{REL}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{REL}/styles" Target="styles.xml"/><Relationship Id="rId3" Type="{REL}/sharedStrings" Target="sharedStrings.xml"/></Relationships>"#
    );
    let sheet = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="{MAIN}" xmlns:r="{REL}"><sheetViews><sheetView tabSelected="1" workbookViewId="0"/></sheetViews><sheetFormatPr defaultRowHeight="15"/><sheetData/><pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/></worksheet>"#
    );
    // General, then the formats an entry may take: date, date and time,
    // time, short time, percent, percent with decimals, thousands.
    let formats = [0, 14, 22, 21, 20, 9, 10, 3, 4];
    let xfs: String = formats
        .iter()
        .map(|id| {
            let apply = if *id == 0 {
                ""
            } else {
                r#" applyNumberFormat="1""#
            };
            format!(r#"<xf numFmtId="{id}" fontId="0" fillId="0" borderId="0" xfId="0"{apply}/>"#)
        })
        .collect();
    let styles = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="{MAIN}"><fonts count="1"><font><sz val="11"/><color theme="1"/><name val="{}"/><family val="2"/><scheme val="minor"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="{}">{xfs}</cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#,
        escape(font),
        formats.len()
    );
    let strings = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<sst xmlns="{MAIN}" count="0" uniqueCount="0"/>"#
    );
    let parts: [(&str, &str); 7] = [
        ("[Content_Types].xml", &types),
        ("_rels/.rels", &root_rels),
        ("xl/workbook.xml", &workbook),
        ("xl/_rels/workbook.xml.rels", &workbook_rels),
        ("xl/worksheets/sheet1.xml", &sheet),
        ("xl/styles.xml", &styles),
        ("xl/sharedStrings.xml", &strings),
    ];
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, text) in parts {
        // Writing to memory does not fail.
        let _ = writer.start_file(name, options);
        let _ = std::io::Write::write_all(&mut writer, text.as_bytes());
    }
    writer
        .finish()
        .map(|cursor| cursor.into_inner())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_escaped_for_xml_and_ooxml() {
        assert_eq!(escape("a<b & \"c\""), "a&lt;b &amp; &quot;c&quot;");
        assert_eq!(escape("行1\r\n行2\u{1}"), "行1_x000D_\n行2_x0001_");
        assert_eq!(escape("_x0041_ and _x"), "_x005F_x0041_ and _x");
        assert_eq!(
            text_element("", " pad "),
            "<t xml:space=\"preserve\"> pad </t>"
        );
        assert_eq!(text_element("x:", "東京"), "<x:t>東京</x:t>");
    }

    #[test]
    fn numbers_read_back_the_same() {
        for value in [0.0, 1.0, -2.5, 0.1, 1e-7, 1.5e21, 46350.75, 123456789012.0] {
            assert_eq!(number(value).parse::<f64>().unwrap(), value, "{value}");
        }
        assert_eq!(number(3.0), "3");
        assert_eq!(number(0.1), "0.1");
    }

    #[test]
    fn attributes_are_set_in_place() {
        let tag = r#"<sst xmlns="x" count="10" uniqueCount="4">"#;
        assert_eq!(attribute(tag.as_bytes(), "count").as_deref(), Some("10"));
        assert_eq!(
            set_attribute(tag, "uniqueCount", "6"),
            r#"<sst xmlns="x" count="10" uniqueCount="6">"#
        );
        assert_eq!(
            set_attribute("<sst a='1'/>", "count", "2"),
            "<sst a='1' count=\"2\"/>"
        );
    }

    #[test]
    fn elements_are_taken_out_byte_exactly() {
        let rels = br#"<?xml version="1.0"?>
<Relationships xmlns="r"><Relationship Id="rId1" Type="t/worksheet" Target="a"/><Relationship Id="rId9" Type="t/calcChain" Target="calcChain.xml"/></Relationships>"#;
        let out = remove_element(rels, "rels", "Relationship", |attr| {
            attr("Type").is_some_and(|t| t.ends_with("/calcChain"))
        })
        .unwrap()
        .unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "<?xml version=\"1.0\"?>\n<Relationships xmlns=\"r\"><Relationship Id=\"rId1\" Type=\"t/worksheet\" Target=\"a\"/></Relationships>"
        );
        assert!(
            remove_element(rels, "rels", "Override", |_| true)
                .unwrap()
                .is_none()
        );
    }
}
