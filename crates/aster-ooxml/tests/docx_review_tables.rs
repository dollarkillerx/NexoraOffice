//! Tracked changes of table cells, rows, tables and sections: read from a
//! file, listed, accepted, rejected and written back, and recorded.

mod common;
#[path = "common/docx_doc.rs"]
mod docx_doc;
#[path = "common/docx_sample.rs"]
mod docx_sample;

use std::io::{Cursor, Read};

use aster_ooxml::Docx;
use aster_ooxml::FormatCodec;
use aster_ooxml::docx_save::save;
use aster_writer::edit::{self, *};
use aster_writer::track::ChangeKind;
use aster_writer::{Align, CellAlign, Document, Path, Pos, Reviewer, VMerge};

fn read(bytes: &[u8]) -> Document {
    Docx.read(bytes.to_vec()).unwrap()
}

fn main_xml(bytes: &[u8]) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut text = String::new();
    archive
        .by_name("word/document.xml")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn round_trip(bytes: &[u8], doc: &Document) -> (Vec<u8>, Document) {
    let saved = save(bytes.to_vec(), doc).unwrap();
    let back = read(&saved);
    assert!(
        same_content(doc, &back),
        "the saved file reads back differently:\n{}",
        main_xml(&saved)
    );
    (saved, back)
}

fn cell(r: usize, c: usize) -> Pos {
    Pos::new(Path::body(0).cell_block(r, c, 0), 0)
}

fn ann() -> Reviewer {
    Reviewer::new("Ann", Some("2024-05-01T09:30:00Z"))
}

const ELEMENTS: [&str; 9] = [
    "cellIns",
    "cellDel",
    "cellMerge",
    "tcPrChange",
    "trPrChange",
    "tblPrChange",
    "tblPrExChange",
    "tblGridChange",
    "sectPrChange",
];

fn leftovers(xml: &str) -> Vec<&'static str> {
    ELEMENTS
        .iter()
        .copied()
        .filter(|name| xml.contains(&format!("<w:{name}")))
        .collect()
}

fn tc(text: &str, pr: &str) -> String {
    format!(
        "<w:tc><w:tcPr><w:tcW w:w=\"2000\" w:type=\"dxa\"/>{pr}</w:tcPr><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:tc>"
    )
}

/// A table with every kind of change, a section break with a change and a
/// final section with one.
fn changed_file() -> Vec<u8> {
    let who = "w:id=\"{id}\" w:author=\"Zed\" w:date=\"2024-02-01T00:00:00Z\"";
    let id = |n: u32| who.replace("{id}", &n.to_string());
    let body = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"4000\" w:type=\"dxa\"/><w:jc w:val=\"center\"/><w:tblPrChange {}><w:tblPr><w:tblW w:w=\"4000\" w:type=\"dxa\"/><w:tblCaption w:val=\"old\"/></w:tblPr></w:tblPrChange></w:tblPr>\
         <w:tblGrid><w:gridCol w:w=\"2000\"/><w:gridCol w:w=\"2000\"/><w:tblGridChange {}><w:tblGrid><w:gridCol w:w=\"1500\"/><w:gridCol w:w=\"2500\"/></w:tblGrid></w:tblGridChange></w:tblGrid>\
         <w:tr><w:trPr><w:cantSplit/><w:trPrChange {}><w:trPr><w:cnfStyle w:val=\"100000000000\"/></w:trPr></w:trPrChange></w:trPr>{}{}</w:tr>\
         <w:tr>{}{}</w:tr>\
         <w:tr><w:tblPrEx><w:tblW w:w=\"0\" w:type=\"auto\"/><w:tblPrExChange {}><w:tblPrEx><w:tblW w:w=\"0\" w:type=\"dxa\"/></w:tblPrEx></w:tblPrExChange></w:tblPrEx>{}{}</w:tr>\
         <w:tr>{}{}</w:tr></w:tbl>\
         <w:p><w:pPr><w:sectPr><w:pgSz w:w=\"12240\" w:h=\"15840\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/><w:sectPrChange {}><w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/><w:pgBorders><w:top w:val=\"single\" w:sz=\"4\"/></w:pgBorders></w:sectPr></w:sectPrChange></w:sectPr></w:pPr><w:r><w:t>end of one</w:t></w:r></w:p>\
         <w:p><w:r><w:t>two</w:t></w:r></w:p>\
         <w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:sectPrChange {}><w:sectPr><w:pgSz w:w=\"12240\" w:h=\"15840\"/></w:sectPr></w:sectPrChange></w:sectPr>",
        id(21),
        id(22),
        id(23),
        tc("a1", &format!("<w:cellIns {}/>", id(24))),
        tc("b1", ""),
        tc(
            "a2",
            &format!(
                "<w:shd w:val=\"clear\" w:color=\"auto\" w:fill=\"FF0000\"/><w:noWrap/><w:tcPrChange {}><w:tcPr><w:tcW w:w=\"2000\" w:type=\"dxa\"/><w:hideMark/></w:tcPr></w:tcPrChange>",
                id(25)
            )
        ),
        tc("b2", &format!("<w:cellDel {}/>", id(26))),
        id(27),
        tc(
            "a3",
            &format!(
                "<w:vMerge w:val=\"restart\"/><w:cellMerge {} w:vMerge=\"rest\"/>",
                id(28)
            )
        ),
        tc("b3", ""),
        tc("a4", "<w:vMerge/>"),
        tc("b4", ""),
        id(29),
        id(30),
    );
    docx_doc::doc(&body).bytes()
}

#[test]
fn every_change_of_a_file_is_read_and_listed() {
    let bytes = changed_file();
    let doc = read(&bytes);
    let kinds: Vec<ChangeKind> = doc.changes().iter().map(|c| c.kind).collect();
    use ChangeKind::*;
    for (kind, n) in [
        (CellInserted, 1),
        (CellDeleted, 1),
        (CellMerged, 1),
        (CellFormatting, 1),
        (RowFormatting, 2),
        (TableFormatting, 2),
        (SectionFormatting, 2),
    ] {
        assert_eq!(
            kinds.iter().filter(|k| **k == kind).count(),
            n,
            "{kind:?} in {kinds:?}"
        );
    }
    assert!(doc.has_changes());
    assert_eq!(
        doc.authors().iter().map(|a| &**a).collect::<Vec<_>>(),
        ["Zed"]
    );
    // The first place of a cell, the first cell of a table.
    let changes = doc.changes();
    let inserted = changes.iter().find(|c| c.kind == CellInserted).unwrap();
    assert_eq!(inserted.start, cell(0, 0));
    let table = changes.iter().find(|c| c.kind == TableFormatting).unwrap();
    assert_eq!(table.start, cell(0, 0));
    // The section changes are at the last paragraph of their sections.
    let sections: Vec<_> = changes
        .iter()
        .filter(|c| c.kind == SectionFormatting)
        .collect();
    assert_eq!(sections[0].start.path, Path::body(1));
    assert_eq!(sections[1].start.path, Path::body(2));
    // Saved as read, it is the same file.
    assert_eq!(save(bytes.clone(), &doc).unwrap(), bytes);
}

#[test]
fn accepting_everything_leaves_no_record_and_keeps_the_state() {
    let bytes = changed_file();
    let doc = read(&bytes);
    let mut accepted = doc.clone();
    assert_eq!(accept_all(&mut accepted), 10);
    assert!(accepted.changes().is_empty());
    let (saved, back) = round_trip(&bytes, &accepted);
    let xml = main_xml(&saved);
    assert_eq!(leftovers(&xml), Vec::<&str>::new(), "{xml}");
    assert!(back.changes().is_empty());
    let table = back.body.blocks[0].as_table().unwrap();
    // The deleted cell is gone, the inserted one and the new properties stay.
    assert_eq!(table.rows[1].cells.len(), 1);
    assert_eq!(table.rows[1].grid_after, 1);
    assert_eq!(table.rows[0].cells.len(), 2);
    assert_eq!(table.props.align, Align::Center);
    assert_eq!(table.columns, vec![2000, 2000]);
    assert!(table.rows[0].cant_split);
    assert!(table.rows[1].cells[0].shading.is_some());
    assert_eq!(table.rows[2].cells[0].merge, VMerge::Start);
    assert_eq!(back.last_section.page, (11_906, 16_838));
    // The unmodeled parts of the new properties stay: `noWrap`.
    assert!(xml.contains("<w:noWrap/>"), "{xml}");
    assert!(xml.contains("<w:tblPrEx><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPrEx>"));
    // Saving what was saved changes nothing.
    assert_eq!(save(saved.clone(), &back).unwrap(), saved);
}

#[test]
fn rejecting_everything_gives_back_the_old_state() {
    let bytes = changed_file();
    let doc = read(&bytes);
    let mut rejected = doc.clone();
    assert_eq!(reject_all(&mut rejected), 10);
    assert!(rejected.changes().is_empty());
    let (saved, back) = round_trip(&bytes, &rejected);
    let xml = main_xml(&saved);
    assert_eq!(leftovers(&xml), Vec::<&str>::new(), "{xml}");
    let table = back.body.blocks[0].as_table().unwrap();
    // The inserted cell is gone and the deleted one stays.
    assert_eq!(table.rows[0].cells.len(), 1);
    assert_eq!(table.rows[1].cells.len(), 2);
    assert_eq!(table.props.align, Align::Left);
    assert_eq!(table.columns, vec![1500, 2500]);
    assert!(!table.rows[0].cant_split);
    assert!(table.rows[1].cells[0].shading.is_none());
    assert_eq!(table.rows[2].cells[0].merge, VMerge::None);
    assert_eq!(table.rows[3].cells[0].merge, VMerge::None);
    assert_eq!(back.last_section.page, (12_240, 15_840));
    let first = back.paragraph(&Path::body(1)).unwrap();
    assert_eq!(first.section.as_ref().unwrap().page, (11_906, 16_838));
    // What the model has no field for comes back from the old element: the
    // cell's `hideMark` (and its `noWrap` goes), the table's caption, the
    // row's `cnfStyle`, the row's old `tblPrEx`, the old page borders.
    assert!(xml.contains("<w:hideMark/>"), "{xml}");
    assert!(!xml.contains("<w:noWrap/>"), "{xml}");
    assert!(xml.contains("<w:tblCaption w:val=\"old\"/>"), "{xml}");
    assert!(
        xml.contains("<w:cnfStyle w:val=\"100000000000\"/>"),
        "{xml}"
    );
    assert!(
        xml.contains("<w:tblPrEx><w:tblW w:w=\"0\" w:type=\"dxa\"/></w:tblPrEx>"),
        "{xml}"
    );
    assert!(xml.contains("<w:pgBorders>"), "{xml}");
    assert_eq!(save(saved.clone(), &back).unwrap(), saved);
}

#[test]
fn a_change_at_the_caret_is_resolved_alone() {
    let bytes = changed_file();
    let doc = read(&bytes);
    // A caret in the first cell: the cell's insertion and the table's
    // changes are touched, the other cells' are not.
    let mut one = doc.clone();
    let at = cell(1, 0);
    assert_eq!(accept_in(&mut one, &at, &at), 3 + 2 - 2);
    let kinds: Vec<ChangeKind> = one.changes().iter().map(|c| c.kind).collect();
    assert!(!kinds.contains(&ChangeKind::CellFormatting));
    assert!(kinds.contains(&ChangeKind::CellInserted));
    assert!(kinds.contains(&ChangeKind::CellDeleted));
    // Nothing happens in the paragraph after the table.
    let mut two = doc.clone();
    let after = Pos::new(Path::body(2), 1);
    assert_eq!(accept_in(&mut two, &after, &after), 1);
    assert!(!two.changes().iter().any(|c| c.start.path == Path::body(2)));
}

fn plain_table() -> Vec<u8> {
    let row =
        |a: &str, b: &str, c: &str| format!("<w:tr>{}{}{}</w:tr>", tc(a, ""), tc(b, ""), tc(c, ""));
    let body = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"6000\" w:type=\"dxa\"/></w:tblPr><w:tblGrid><w:gridCol w:w=\"2000\"/><w:gridCol w:w=\"2000\"/><w:gridCol w:w=\"2000\"/></w:tblGrid>{}{}</w:tbl><w:p><w:r><w:t>after</w:t></w:r></w:p>",
        row("a1", "b1", "c1"),
        row("a2", "b2", "c2")
    );
    docx_doc::doc(&body).bytes()
}

#[test]
fn recorded_properties_are_written_and_resolved() {
    let bytes = plain_table();
    let original = read(&bytes);
    let who = ann();
    let mut doc = original.clone();
    let w = Some(&who);
    assert!(record::tracked(&mut doc, w, |d| edit::set_cell_shading(
        d,
        &cell(0, 1),
        &cell(0, 1),
        Some([255, 0, 0, 255])
    )));
    assert!(record::tracked(&mut doc, w, |d| edit::set_table_align(
        d,
        &cell(0, 0),
        Align::Center
    )));
    assert!(record::tracked(&mut doc, w, |d| edit::set_cell_align(
        d,
        &cell(1, 0),
        &cell(1, 0),
        CellAlign::Bottom
    )));
    let kinds: Vec<ChangeKind> = doc.changes().iter().map(|c| c.kind).collect();
    assert_eq!(
        kinds
            .iter()
            .filter(|k| **k == ChangeKind::CellFormatting)
            .count(),
        2,
        "{kinds:?}"
    );
    assert_eq!(
        kinds
            .iter()
            .filter(|k| **k == ChangeKind::TableFormatting)
            .count(),
        1
    );
    let (saved, back) = round_trip(&bytes, &doc);
    let xml = main_xml(&saved);
    assert!(xml.contains("<w:tcPrChange w:id="), "{xml}");
    assert!(xml.contains("w:author=\"Ann\""), "{xml}");
    assert!(xml.contains("<w:tblPrChange w:id="), "{xml}");
    assert_eq!(back.changes().len(), 3);
    // Accepting equals doing it untracked.
    let mut plain = original.clone();
    edit::set_cell_shading(&mut plain, &cell(0, 1), &cell(0, 1), Some([255, 0, 0, 255]));
    edit::set_table_align(&mut plain, &cell(0, 0), Align::Center);
    edit::set_cell_align(&mut plain, &cell(1, 0), &cell(1, 0), CellAlign::Bottom);
    let mut accepted = back.clone();
    accept_all(&mut accepted);
    assert!(same_content(&accepted, &plain));
    let (resaved, _) = round_trip(&saved, &accepted);
    assert_eq!(leftovers(&main_xml(&resaved)), Vec::<&str>::new());
    // Rejecting gives the original.
    let mut rejected = back.clone();
    reject_all(&mut rejected);
    assert!(same_content(&rejected, &original));
    let (resaved, _) = round_trip(&saved, &rejected);
    assert_eq!(leftovers(&main_xml(&resaved)), Vec::<&str>::new());
}

#[test]
fn recorded_columns_are_tracked_cells() {
    let bytes = plain_table();
    let original = read(&bytes);
    let who = ann();
    let mut doc = original.clone();
    record::insert_columns(&mut doc, Some(&who), &cell(0, 1), &cell(0, 1), false);
    let table = doc.body.blocks[0].as_table().unwrap();
    assert_eq!(table.columns.len(), 4);
    assert!(
        table
            .rows
            .iter()
            .all(|r| r.cells[2].track.inserted.is_some())
    );
    assert_eq!(
        doc.changes()
            .iter()
            .filter(|c| c.kind == ChangeKind::CellInserted)
            .count(),
        // The cells of one column are listed as one change.
        1
    );
    record::delete_columns(&mut doc, Some(&who), &cell(0, 0), &cell(0, 0));
    let table = doc.body.blocks[0].as_table().unwrap();
    // The column is still there, its cells marked deleted.
    assert_eq!(table.columns.len(), 4);
    assert!(
        table
            .rows
            .iter()
            .all(|r| r.cells[0].track.deleted.is_some())
    );
    let (saved, back) = round_trip(&bytes, &doc);
    let xml = main_xml(&saved);
    assert_eq!(xml.matches("<w:cellIns ").count(), 2, "{xml}");
    assert_eq!(xml.matches("<w:cellDel ").count(), 2, "{xml}");
    // Accepted: the same as untracked.
    let mut plain = original.clone();
    edit::insert_columns(&mut plain, &cell(0, 1), &cell(0, 1), false);
    edit::delete_columns(&mut plain, &cell(0, 0), &cell(0, 0));
    let mut accepted = back.clone();
    accept_all(&mut accepted);
    assert!(
        same_content(&accepted, &plain),
        "{:?}",
        accepted.plain_text()
    );
    let (resaved, _) = round_trip(&saved, &accepted);
    assert_eq!(leftovers(&main_xml(&resaved)), Vec::<&str>::new());
    // Rejected: the original.
    let mut rejected = back.clone();
    reject_all(&mut rejected);
    assert!(same_content(&rejected, &original));
    let (resaved, _) = round_trip(&saved, &rejected);
    assert_eq!(leftovers(&main_xml(&resaved)), Vec::<&str>::new());
}

/// The same edit untracked, tracked and written, read back, accepted and
/// rejected: accepting is the untracked edit, rejecting the original, and
/// no record is left in the files saved after resolving.
fn check_shape_edit(
    bytes: &[u8],
    kind: ChangeKind,
    edit: impl Fn(&mut Document, Option<&Reviewer>),
) -> String {
    let original = read(bytes);
    let who = ann();
    let mut plain = original.clone();
    edit(&mut plain, None);
    assert!(!same_content(&plain, &original), "the edit did nothing");
    let mut doc = original.clone();
    edit(&mut doc, Some(&who));
    assert_eq!(
        doc.changes().iter().map(|c| c.kind).collect::<Vec<_>>(),
        [kind]
    );
    let (saved, back) = round_trip(bytes, &doc);
    let xml = main_xml(&saved);
    assert!(xml.contains("<w:cellDel "), "{xml}");
    assert_eq!(
        back.changes().iter().map(|c| c.kind).collect::<Vec<_>>(),
        [kind]
    );
    // Saved again unchanged.
    let again = save(saved.clone(), &back).unwrap();
    assert_eq!(main_xml(&again), xml);
    let mut accepted = back.clone();
    assert_eq!(accept_all(&mut accepted), 1);
    assert!(same_content(&accepted, &plain));
    let (resaved, _) = round_trip(&saved, &accepted);
    assert_eq!(leftovers(&main_xml(&resaved)), Vec::<&str>::new());
    let mut rejected = back.clone();
    assert_eq!(reject_all(&mut rejected), 1);
    assert!(same_content(&rejected, &original));
    let (resaved, _) = round_trip(&saved, &rejected);
    assert_eq!(leftovers(&main_xml(&resaved)), Vec::<&str>::new());
    xml
}

#[test]
fn recorded_merges_and_splits_are_written_read_back_and_resolved() {
    let bytes = plain_table();
    check_shape_edit(&bytes, ChangeKind::CellsMerged, |d, who| {
        record::merge_cells(d, who, &cell(0, 0), &cell(0, 1));
    });
    check_shape_edit(&bytes, ChangeKind::CellsMerged, |d, who| {
        record::merge_cells(d, who, &cell(0, 1), &cell(1, 2));
    });
    check_shape_edit(&bytes, ChangeKind::CellsSplit, |d, who| {
        record::split_cell(d, who, &cell(1, 1), 2, 1);
    });
    // A merge made untracked first, taken apart tracked.
    let mut merged = read(&bytes);
    edit::merge_cells(&mut merged, &cell(0, 0), &cell(1, 1));
    let merged_bytes = save(bytes.clone(), &merged).unwrap();
    check_shape_edit(&merged_bytes, ChangeKind::CellsSplit, |d, who| {
        record::unmerge_cell(d, who, &cell(0, 0));
    });
}

/// A tracked edit written, read back to the same model, saved again with the
/// same bytes, accepted (the plain edit) and rejected (the original) with no
/// record left in the files saved after resolving.
fn check_page_edit(
    bytes: &[u8],
    kinds: &[ChangeKind],
    edit: impl Fn(&mut Document, Option<&Reviewer>),
) -> String {
    let original = read(bytes);
    let who = ann();
    let mut plain = original.clone();
    edit(&mut plain, None);
    assert!(!same_content(&plain, &original), "the edit did nothing");
    let mut doc = original.clone();
    edit(&mut doc, Some(&who));
    let kinds_of = |d: &Document| d.changes().iter().map(|c| c.kind).collect::<Vec<_>>();
    assert_eq!(kinds_of(&doc), kinds);
    let (saved, back) = round_trip(bytes, &doc);
    let xml = main_xml(&saved);
    assert_eq!(kinds_of(&back), kinds, "{xml}");
    let again = save(saved.clone(), &back).unwrap();
    assert_eq!(main_xml(&again), xml);
    let mut accepted = back.clone();
    assert_eq!(accept_all(&mut accepted), 1);
    assert!(same_content(&accepted, &plain));
    let (resaved, _) = round_trip(&saved, &accepted);
    assert_eq!(leftovers(&main_xml(&resaved)), Vec::<&str>::new());
    assert!(
        !main_xml(&resaved).contains("<w:ins "),
        "{}",
        main_xml(&resaved)
    );
    let mut rejected = back.clone();
    assert_eq!(reject_all(&mut rejected), 1);
    assert!(same_content(&rejected, &original));
    let (resaved, _) = round_trip(&saved, &rejected);
    assert_eq!(leftovers(&main_xml(&resaved)), Vec::<&str>::new());
    assert!(
        !main_xml(&resaved).contains("<w:ins "),
        "{}",
        main_xml(&resaved)
    );
    xml
}

#[test]
fn a_recorded_table_is_written_read_back_and_resolved() {
    let bytes = plain_table();
    check_page_edit(&bytes, &[ChangeKind::TableInserted], |d, who| {
        record::insert_table(d, who, &Pos::new(Path::body(1), 0), 2, 2, 6000);
    });
    check_page_edit(&bytes, &[ChangeKind::TableInserted], |d, who| {
        record::insert_table(d, who, &Pos::new(Path::body(1), 2), 2, 2, 6000);
    });
}

#[test]
fn a_recorded_section_break_is_written_read_back_and_resolved() {
    let bytes = plain_table();
    let at = Pos::new(Path::body(1), 2);
    check_page_edit(&bytes, &[ChangeKind::MarkInserted], |d, who| {
        record::insert_section_break(d, who, &at, aster_writer::SectionStart::Continuous);
    });
    check_page_edit(&bytes, &[ChangeKind::MarkInserted], |d, who| {
        record::insert_section_break(d, who, &at, aster_writer::SectionStart::NextPage);
    });
}
