//! A table with bookmarks between its rows and cells, turned cells, and a
//! tracked merge: the markers stay once, the shadow cells of a merge carry
//! none, and the direction of the cells survives the merge and its reject.

mod common;
#[path = "common/docx_doc.rs"]
mod docx_doc;

use std::io::{Cursor, Read};

use aster_ooxml::docx_save::save;
use aster_ooxml::{Docx, FormatCodec};
use aster_writer::edit::{self, *};
use aster_writer::{Document, Path, Pos, Reviewer, TextDir};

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

fn tc(text: &str, extra: &str) -> String {
    format!(
        "<w:tc><w:tcPr><w:tcW w:w=\"2000\" w:type=\"dxa\"/><w:textDirection w:val=\"tbRl\"/></w:tcPr>{extra}<w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:tc>"
    )
}

/// Three rows of two cells. A bookmark "Between" starts between the first
/// and second rows and ends between the second and third; "Inside" starts
/// and ends between the two cells of the second row.
fn source() -> Vec<u8> {
    let body = format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"4000\" w:type=\"dxa\"/></w:tblPr><w:tblGrid><w:gridCol w:w=\"2000\"/><w:gridCol w:w=\"2000\"/></w:tblGrid>\
         <w:tr>{}{}</w:tr>\
         <w:bookmarkStart w:id=\"7\" w:name=\"Between\"/>\
         <w:tr>{}<w:bookmarkStart w:id=\"8\" w:name=\"Inside\"/><w:bookmarkEnd w:id=\"8\"/>{}</w:tr>\
         <w:bookmarkEnd w:id=\"7\"/>\
         <w:tr>{}{}</w:tr></w:tbl><w:p><w:r><w:t>after</w:t></w:r></w:p>",
        tc("a", ""),
        tc("b", ""),
        tc("c", ""),
        tc("d", ""),
        tc("e", ""),
        tc("f", ""),
    );
    docx_doc::doc(&body).bytes()
}

fn cell(r: usize, c: usize) -> Pos {
    Pos::new(Path::body(0).cell_block(r, c, 0), 0)
}

fn count(xml: &str, what: &str) -> usize {
    xml.matches(what).count()
}

fn markers(xml: &str) -> [usize; 4] {
    [
        count(xml, "<w:bookmarkStart w:id=\"7\""),
        count(xml, "<w:bookmarkEnd w:id=\"7\""),
        count(xml, "<w:bookmarkStart w:id=\"8\""),
        count(xml, "<w:bookmarkEnd w:id=\"8\""),
    ]
}

fn names(d: &Document) -> Vec<String> {
    let mut all: Vec<String> = d.bookmarks().into_iter().map(|b| b.name).collect();
    all.sort();
    all
}

fn directions(d: &Document) -> Vec<TextDir> {
    d.body.blocks[0]
        .as_table()
        .unwrap()
        .rows
        .iter()
        .flat_map(|r| r.cells.iter().map(|c| c.direction))
        .collect()
}

#[test]
fn a_tracked_merge_in_a_table_with_bookmarks_between_rows_and_cells_keeps_them_once() {
    let bytes = source();
    let doc = Docx.read(bytes.clone()).unwrap();
    assert_eq!(names(&doc), ["Between", "Inside"]);
    assert_eq!(markers(&main_xml(&bytes)), [1, 1, 1, 1]);
    // The file as read saves the same.
    assert_eq!(save(bytes.clone(), &doc).unwrap(), bytes);
    let who = Reviewer::new("Ann", Some("2024-05-01T09:30:00Z"));
    for (from, to) in [((0, 0), (0, 1)), ((1, 0), (1, 1)), ((0, 0), (1, 1))] {
        let mut merged = doc.clone();
        record::merge_cells(
            &mut merged,
            Some(&who),
            &cell(from.0, from.1),
            &cell(to.0, to.1),
        );
        assert!(!merged.changes().is_empty(), "{from:?} {to:?}");
        assert_eq!(names(&merged), ["Between", "Inside"], "{from:?} {to:?}");
        let merged_file = save(bytes.clone(), &merged).unwrap();
        let xml = main_xml(&merged_file);
        assert_eq!(markers(&xml), [1, 1, 1, 1], "{from:?} {to:?}: {xml}");
        let back = Docx.read(merged_file.clone()).unwrap();
        assert_eq!(names(&back), ["Between", "Inside"], "{from:?} {to:?}");
        assert!(directions(&back).iter().all(|d| *d == TextDir::DownUpright));
        assert!(same_content(&merged, &back), "{xml}");
        // Rejecting it, saving and reading again.
        let mut rejected = back.clone();
        assert!(edit::reject_all(&mut rejected) > 0);
        let saved = save(merged_file.clone(), &rejected).unwrap();
        let xml = main_xml(&saved);
        assert_eq!(
            markers(&xml),
            [1, 1, 1, 1],
            "rejected {from:?} {to:?}: {xml}"
        );
        assert!(!xml.contains("cellMerge"), "{xml}");
        let again = Docx.read(saved).unwrap();
        assert_eq!(names(&again), ["Between", "Inside"]);
        assert_eq!(directions(&again), directions(&doc));
        let table = again.body.blocks[0].as_table().unwrap();
        assert_eq!(
            table.rows.iter().map(|r| r.cells.len()).collect::<Vec<_>>(),
            [2, 2, 2]
        );
        // Accepting the merge instead.
        let mut accepted = back.clone();
        assert!(edit::accept_all(&mut accepted) > 0);
        let saved = save(merged_file.clone(), &accepted).unwrap();
        let xml = main_xml(&saved);
        assert_eq!(
            markers(&xml),
            [1, 1, 1, 1],
            "accepted {from:?} {to:?}: {xml}"
        );
        assert_eq!(names(&Docx.read(saved).unwrap()), ["Between", "Inside"]);
    }
}
