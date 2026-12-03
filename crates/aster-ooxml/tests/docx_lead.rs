//! Bookmarks between blocks, and page borders: read, kept as they are.

mod common;
#[path = "common/docx_doc.rs"]
mod docx_doc;

use std::io::{Cursor, Read};

use aster_ooxml::FormatCodec;
use aster_ooxml::docx_save::save;
use aster_writer::edit::{self, remove_bookmark};
use aster_writer::{Path, Pos};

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

const BODY: &str = concat!(
    "<w:p><w:r><w:t>one</w:t></w:r></w:p>",
    "<w:bookmarkStart w:id=\"3\" w:name=\"Between\"/>",
    "<w:p><w:r><w:t>two</w:t></w:r></w:p>",
    "<w:bookmarkEnd w:id=\"3\"/>",
    "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"2000\"/></w:tblGrid>",
    "<w:bookmarkStart w:id=\"4\" w:name=\"_TocRow\"/>",
    "<w:tr><w:bookmarkEnd w:id=\"4\"/><w:bookmarkStart w:id=\"5\" w:name=\"InRow\"/>",
    "<w:tc><w:tcPr><w:tcW w:w=\"2000\" w:type=\"dxa\"/></w:tcPr><w:p><w:r><w:t>cell</w:t></w:r></w:p></w:tc></w:tr>",
    "</w:tbl>",
    "<w:p><w:r><w:t>last</w:t></w:r></w:p>",
    "<w:bookmarkStart w:id=\"6\" w:name=\"AtTheEnd\"/>",
);

#[test]
fn bookmarks_between_blocks_and_rows_are_in_the_model() {
    let document = docx_doc::read(BODY);
    let names: Vec<_> = document
        .bookmarks()
        .into_iter()
        .map(|b| (b.name, b.between_blocks))
        .collect();
    assert_eq!(
        names,
        [
            ("Between".to_owned(), true),
            ("_TocRow".to_owned(), true),
            ("InRow".to_owned(), true),
        ],
        "the one at the very end has no paragraph after it"
    );
    let between = document.bookmark("Between").unwrap();
    // Before "two", until the start of the paragraph in the table.
    assert_eq!(between.start, Pos::new(Path::body(1), 0));
    assert_eq!(between.end.path, Path::body(2).cell_block(0, 0, 0));
    assert_eq!(edit::bookmark::max_bookmark_id(&document), 5);
}

#[test]
fn saving_without_edits_keeps_the_file_and_an_edit_keeps_the_markers_once() {
    let bytes = docx_doc::doc(BODY).bytes();
    let mut document = aster_ooxml::Docx.read(bytes.clone()).unwrap();
    assert_eq!(save(bytes.clone(), &document).unwrap(), bytes);
    // Text typed into the paragraph after the marker.
    edit::insert_text(&mut document, &Pos::new(Path::body(1), 3), " more", None);
    assert!(!remove_bookmark(&mut document, "Between"));
    let saved = save(bytes.clone(), &document).unwrap();
    let xml = main_xml(&saved);
    for needle in [
        "<w:bookmarkStart w:id=\"3\" w:name=\"Between\"/>",
        "<w:bookmarkEnd w:id=\"3\"/>",
        "<w:bookmarkStart w:id=\"5\" w:name=\"InRow\"/>",
        "<w:bookmarkStart w:id=\"6\" w:name=\"AtTheEnd\"/>",
    ] {
        assert_eq!(xml.matches(needle).count(), 1, "{needle}\n{xml}");
    }
    assert!(xml.contains("two more"));
}

#[test]
fn page_borders_are_read_for_the_lines_and_not_for_art() {
    let sect = |borders: &str| {
        format!(
            "<w:p><w:r><w:t>x</w:t></w:r></w:p><w:sectPr><w:pgSz w:w=\"12240\" w:h=\"15840\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/>{borders}</w:sectPr>"
        )
    };
    let none = docx_doc::read(&sect(""));
    assert!(none.sections().last().unwrap().1.page_borders.is_none());

    let lines = docx_doc::read(&sect(
        "<w:pgBorders w:offsetFrom=\"text\" w:display=\"firstPage\"><w:top w:val=\"double\" w:sz=\"12\" w:space=\"24\" w:color=\"FF0000\"/><w:left w:val=\"single\" w:sz=\"4\" w:space=\"4\"/><w:bottom w:val=\"nil\"/></w:pgBorders>",
    ));
    let borders = lines
        .sections()
        .last()
        .unwrap()
        .1
        .page_borders
        .clone()
        .unwrap();
    assert!(borders.from_text);
    assert_eq!(borders.show, aster_writer::PageBorderShow::FirstPage);
    let top = borders.sides[1].unwrap();
    assert_eq!((top.width, top.space), (1.5, 24.0));
    assert_eq!(top.style, aster_writer::BorderStyle::Double);
    assert!(borders.sides[0].is_some());
    assert!(borders.sides[2].is_none() && borders.sides[3].is_none());

    // An art border is not a line: nothing to draw.
    let art = docx_doc::read(&sect(
        "<w:pgBorders><w:top w:val=\"apples\" w:sz=\"24\" w:space=\"24\"/></w:pgBorders>",
    ));
    assert!(art.sections().last().unwrap().1.page_borders.is_none());
}
