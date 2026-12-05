//! Links, zoom and shifted cells in the Sheets files: read, drawn from the
//! model, written back, and every part not touched the same byte for byte.

mod common;

use std::collections::BTreeSet;

use aster_ooxml::xlsx_save::{Changes, save};
use aster_ooxml::{FormatCodec, Package, Xlsx};
use aster_sheets::shift::CellShift;
use aster_sheets::{CellRange, CellRef, Hyperlink, Value, Workbook};
use common::{CONTENT_TYPES_HEAD, package, rels, root_rels};

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn at(text: &str) -> CellRef {
    CellRef::parse(text).unwrap()
}

fn area(text: &str) -> CellRange {
    CellRange::parse(text).unwrap()
}

fn part(bytes: &[u8], name: &str) -> String {
    String::from_utf8(Package::open(bytes.to_vec()).unwrap().read(name).unwrap()).unwrap()
}

fn differences(before: &[u8], after: &[u8]) -> BTreeSet<String> {
    let mut a = Package::open(before.to_vec()).unwrap();
    let mut b = Package::open(after.to_vec()).unwrap();
    let names: BTreeSet<String> = a.part_names().into_iter().chain(b.part_names()).collect();
    names
        .into_iter()
        .filter(|name| match (a.has(name), b.has(name)) {
            (true, true) => a.read(name).unwrap() != b.read(name).unwrap(),
            _ => true,
        })
        .collect()
}

/// A workbook with two sheets: the first has a web link, a link to
/// another sheet's cell with a tooltip, a mail link, a list rule and a
/// conditional format; its view is zoomed to 150.
fn linked(with_rels: bool) -> Vec<u8> {
    let workbook = format!(
        r#"<workbook xmlns="{MAIN}" xmlns:r="{R}"><sheets><sheet name="表" sheetId="1" r:id="rId1"/><sheet name="Other" sheetId="2" r:id="rId2"/></sheets></workbook>"#
    );
    let sheet1 = format!(
        r#"<worksheet xmlns="{MAIN}" xmlns:r="{R}"><sheetViews><sheetView workbookViewId="0" zoomScale="150" zoomScaleNormal="150"/></sheetViews><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>site</t></is></c><c r="B1" t="inlineStr"><is><t>jump</t></is></c><c r="C1" t="inlineStr"><is><t>mail</t></is></c></row><row r="2"><c r="A2"><v>1</v></c><c r="B2"><v>2</v></c></row><row r="3"><c r="A3"><v>3</v></c><c r="B3"><v>4</v></c></row></sheetData><conditionalFormatting sqref="B2:B3"><cfRule type="cellIs" dxfId="0" priority="1" operator="greaterThan"><formula>B2</formula></cfRule></conditionalFormatting><dataValidations count="1"><dataValidation type="list" allowBlank="1" showInputMessage="1" showErrorMessage="1" sqref="B2:B3"><formula1>"a,b"</formula1></dataValidation></dataValidations><hyperlinks><hyperlink ref="A1" r:id="rId1" tooltip="Home page" display="site"/><hyperlink ref="B1" location="Other!B2" tooltip="go"/><hyperlink ref="C1" r:id="rId2"/></hyperlinks><pageMargins left="0.7" right="0.7" top="0.75" bottom="0.75" header="0.3" footer="0.3"/></worksheet>"#
    );
    let sheet2 = format!(r#"<worksheet xmlns="{MAIN}"><sheetData/></worksheet>"#);
    let types = format!(
        r#"{CONTENT_TYPES_HEAD}<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/></Types>"#
    );
    let link_rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{R}/hyperlink" Target="https://example.com/a?x=1&amp;y=2" TargetMode="External"/><Relationship Id="rId2" Type="{R}/hyperlink" Target="mailto:a@b.example" TargetMode="External"/></Relationships>"#
    );
    let book_rels = rels(&[
        ("rId1", "worksheet", "worksheets/sheet1.xml"),
        ("rId2", "worksheet", "worksheets/sheet2.xml"),
    ]);
    let root = root_rels("xl/workbook.xml");
    let mut parts: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", types.as_bytes()),
        ("_rels/.rels", root.as_bytes()),
        ("xl/workbook.xml", workbook.as_bytes()),
        ("xl/_rels/workbook.xml.rels", book_rels.as_bytes()),
        ("xl/worksheets/sheet1.xml", sheet1.as_bytes()),
        ("xl/worksheets/sheet2.xml", sheet2.as_bytes()),
    ];
    if with_rels {
        parts.push(("xl/worksheets/_rels/sheet1.xml.rels", link_rels.as_bytes()));
    }
    package(&parts)
}

#[test]
fn links_and_zoom_are_read() {
    let book = Xlsx.read(linked(true)).unwrap();
    let sheet = &book.sheets[0];
    assert_eq!(sheet.zoom, 150);
    assert_eq!(book.sheets[1].zoom, 100);
    let links = sheet.links();
    assert_eq!(links.len(), 3);
    let a1 = sheet.link_at(at("A1")).unwrap();
    assert_eq!(a1.address.as_deref(), Some("https://example.com/a?x=1&y=2"));
    assert_eq!(a1.tooltip.as_deref(), Some("Home page"));
    assert_eq!(a1.display.as_deref(), Some("site"));
    let b1 = sheet.link_at(at("B1")).unwrap();
    assert_eq!(
        (b1.address.as_deref(), b1.location.as_deref()),
        (None, Some("Other!B2"))
    );
    assert_eq!(
        sheet.link_at(at("C1")).unwrap().address.as_deref(),
        Some("mailto:a@b.example")
    );
    // A link whose relationship is missing is left out.
    let book = Xlsx.read(linked(false)).unwrap();
    assert_eq!(book.sheets[0].links().len(), 1);
}

#[test]
fn saving_without_changes_keeps_every_part_and_unchanged_links_every_byte() {
    let source = linked(true);
    let book = Xlsx.read(source.clone()).unwrap();
    let saved = save(source.clone(), &book, &Changes::default()).unwrap();
    assert!(differences(&source, &saved).is_empty());
}

#[test]
fn links_edited_are_written_with_their_relationships() {
    let source = linked(true);
    let mut book = Xlsx.read(source.clone()).unwrap();
    let mut links = book.sheets[0].links().to_vec();
    // Change A1's address, drop the mail link, add one to a known address
    // and one to a new address.
    links[0].address = Some("https://example.org/new".into());
    links.retain(|l| l.range.first != at("C1"));
    links.push(Hyperlink::to_address(at("A2"), "https://example.org/new"));
    links.push(Hyperlink::to_address(at("A3"), "mailto:z@y.example"));
    book.sheets[0].set_links(links);
    let mut changes = Changes::default();
    changes.hyperlinks.insert(0);
    let saved = save(source.clone(), &book, &changes).unwrap();
    assert_eq!(
        differences(&source, &saved),
        BTreeSet::from([
            "xl/worksheets/sheet1.xml".to_owned(),
            "xl/worksheets/_rels/sheet1.xml.rels".to_owned()
        ])
    );
    let again = Xlsx.read(saved.clone()).unwrap();
    let sheet = &again.sheets[0];
    assert_eq!(
        sheet.link_at(at("A1")).unwrap().address.as_deref(),
        Some("https://example.org/new")
    );
    assert_eq!(
        sheet.link_at(at("A2")).unwrap().address.as_deref(),
        Some("https://example.org/new")
    );
    assert_eq!(
        sheet.link_at(at("A3")).unwrap().address.as_deref(),
        Some("mailto:z@y.example")
    );
    assert!(sheet.link_at(at("C1")).is_none());
    // The place and the tooltip stayed.
    let b1 = sheet.link_at(at("B1")).unwrap();
    assert_eq!(b1.location.as_deref(), Some("Other!B2"));
    assert_eq!(b1.tooltip.as_deref(), Some("go"));
    // One relationship for the address two links share.
    let rels = part(&saved, "xl/worksheets/_rels/sheet1.xml.rels");
    assert_eq!(rels.matches("https://example.org/new").count(), 1);
    // The rest of the sheet is as it was.
    let text = part(&saved, "xl/worksheets/sheet1.xml");
    assert!(text.contains("<pageMargins"));
    assert!(text.contains("zoomScale=\"150\""));
    // All links taken away.
    let mut book = Xlsx.read(source.clone()).unwrap();
    book.sheets[0].set_links(Vec::new());
    let saved = save(source, &book, &changes).unwrap();
    assert!(!part(&saved, "xl/worksheets/sheet1.xml").contains("<hyperlinks"));
    assert!(Xlsx.read(saved).unwrap().sheets[0].links().is_empty());
}

#[test]
fn a_first_link_creates_the_relationships_part() {
    let source = linked(false);
    let mut book = Xlsx.read(source.clone()).unwrap();
    let mut links = book.sheets[0].links().to_vec();
    links.push(Hyperlink::to_address(at("A2"), "https://example.org/x"));
    book.sheets[0].set_links(links);
    let mut changes = Changes::default();
    changes.hyperlinks.insert(0);
    let saved = save(source, &book, &changes).unwrap();
    let again = Xlsx.read(saved).unwrap();
    assert_eq!(again.sheets[0].links().len(), 2);
    assert_eq!(
        again.sheets[0]
            .link_at(at("A2"))
            .unwrap()
            .address
            .as_deref(),
        Some("https://example.org/x")
    );
}

#[test]
fn the_zoom_is_written_only_for_sheets_whose_zoom_changed() {
    let source = linked(true);
    let book = Xlsx.read(source.clone()).unwrap();
    let mut changes = Changes::default();
    changes.zooms.insert(0, 75);
    changes.zooms.insert(1, 200);
    let saved = save(source.clone(), &book, &changes).unwrap();
    let again = Xlsx.read(saved.clone()).unwrap();
    assert_eq!(again.sheets[0].zoom, 75);
    assert_eq!(again.sheets[1].zoom, 200);
    assert!(part(&saved, "xl/worksheets/sheet1.xml").contains("zoomScaleNormal=\"75\""));
    // Out of range values are clamped.
    changes.zooms.insert(0, 900);
    let saved = save(source, &book, &changes).unwrap();
    assert_eq!(Xlsx.read(saved).unwrap().sheets[0].zoom, 400);
}

/// Shift cells in the model as the window does, and say so to the saver.
fn shift(book: &mut Workbook, changes: &mut Changes, shift: CellShift) {
    let done = book.shift_cells(0, &shift);
    for at in done.places {
        changes.cells.insert((0, at));
        changes.edited.insert((0, at));
    }
    for cell in done.formulas {
        changes.cells.insert(cell);
        changes.edited.insert(cell);
    }
    changes.formulas_changed = true;
    changes.merges.insert(0);
    changes.hyperlinks.insert(0);
    changes.shifts.push((0, changes.structure.len(), shift));
}

#[test]
fn shifted_cells_move_their_rules_links_and_cells_in_the_file() {
    let source = linked(true);
    let mut book = Xlsx.read(source.clone()).unwrap();
    let mut changes = Changes::default();
    // Insert a cell at B2, shifting B down.
    shift(
        &mut book,
        &mut changes,
        CellShift::new(area("B2:B2"), false, true),
    );
    changes.validations.insert(0);
    let saved = save(source.clone(), &book, &changes).unwrap();
    let text = part(&saved, "xl/worksheets/sheet1.xml");
    // The conditional format covers B3:B4 now, its formula followed.
    assert!(text.contains(r#"sqref="B3:B4""#), "{text}");
    assert!(text.contains("<formula>B3</formula>"), "{text}");
    let again = Xlsx.read(saved).unwrap();
    let sheet = &again.sheets[0];
    assert!(sheet.cell(at("B2")).is_none());
    assert_eq!(sheet.cell(at("B3")).unwrap().value, Value::Number(2.0));
    assert_eq!(sheet.cell(at("B4")).unwrap().value, Value::Number(4.0));
    assert_eq!(sheet.cell(at("A2")).unwrap().value, Value::Number(1.0));
    assert_eq!(sheet.validations[0].ranges, vec![area("B3:B4")]);
    // The links on row 1 stayed.
    assert_eq!(sheet.links().len(), 3);
    // A shift of cells to the right moves a link with its cell.
    let mut book = Xlsx.read(source.clone()).unwrap();
    let mut changes = Changes::default();
    shift(
        &mut book,
        &mut changes,
        CellShift::new(area("B1:B1"), true, true),
    );
    let saved = save(source, &book, &changes).unwrap();
    let again = Xlsx.read(saved).unwrap();
    let sheet = &again.sheets[0];
    assert_eq!(
        sheet.link_at(at("C1")).unwrap().location.as_deref(),
        Some("Other!B2")
    );
    assert_eq!(
        sheet.link_at(at("D1")).unwrap().address.as_deref(),
        Some("mailto:a@b.example")
    );
    assert_eq!(
        sheet.link_at(at("A1")).unwrap().tooltip.as_deref(),
        Some("Home page")
    );
}

#[test]
fn list_rules_are_rewritten_beside_rules_of_other_kinds() {
    let source = linked(true);
    let mut book = Xlsx.read(source.clone()).unwrap();
    book.sheets[0].validations[0].ranges = vec![area("A2:A3")];
    let mut changes = Changes::default();
    changes.validations.insert(0);
    let saved = save(source, &book, &changes).unwrap();
    let text = part(&saved, "xl/worksheets/sheet1.xml");
    assert!(text.contains(r#"sqref="A2:A3""#), "{text}");
    assert_eq!(text.matches("<dataValidation ").count(), 1);
    assert_eq!(
        Xlsx.read(saved.clone()).unwrap().sheets[0]
            .validations
            .len(),
        1
    );
}
