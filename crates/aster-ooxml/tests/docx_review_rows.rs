//! Writing tracked table rows and pictures: inserted and deleted rows
//! (`w:ins` and `w:del` in `w:trPr`), pictures inserted and deleted while
//! tracking.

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
use aster_writer::{Document, Path, Pos, Reviewer};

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

fn at(block: usize, offset: usize) -> Pos {
    Pos::new(Path::body(block), offset)
}

fn ann() -> Reviewer {
    Reviewer::new("Ann", Some("2024-05-01T09:30:00Z"))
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

fn row(a: &str, b: &str) -> String {
    format!(
        "<w:tr><w:trPr><w:cantSplit/></w:trPr><w:tc><w:tcPr><w:tcW w:w=\"2000\" w:type=\"dxa\"/></w:tcPr><w:p><w:r><w:t>{a}</w:t></w:r></w:p></w:tc><w:tc><w:tcPr><w:tcW w:w=\"2000\" w:type=\"dxa\"/></w:tcPr><w:p><w:r><w:t>{b}</w:t></w:r></w:p></w:tc></w:tr>"
    )
}

fn table_file() -> Vec<u8> {
    let body = format!(
        "<w:p><w:r><w:t>before</w:t></w:r></w:p><w:tbl><w:tblPr><w:tblW w:w=\"4000\" w:type=\"dxa\"/></w:tblPr><w:tblGrid><w:gridCol w:w=\"2000\"/><w:gridCol w:w=\"2000\"/></w:tblGrid>{}{}{}</w:tbl><w:p><w:r><w:t>after</w:t></w:r></w:p>",
        row("a1", "b1"),
        row("a2", "b2"),
        row("a3", "b3")
    );
    docx_doc::doc(&body).bytes()
}

fn cell(r: usize, c: usize) -> Pos {
    Pos::new(Path::body(1).cell_block(r, c, 0), 0)
}

#[test]
fn a_tracked_row_is_written_and_read_back() {
    let bytes = table_file();
    let original = read(&bytes);
    let mut doc = original.clone();
    let who = ann();
    record::insert_rows(&mut doc, Some(&who), &cell(0, 0), &cell(0, 0), false);
    record::delete_rows(&mut doc, Some(&who), &cell(2, 0), &cell(2, 0));
    let (saved, back) = round_trip(&bytes, &doc);
    let xml = main_xml(&saved);
    assert!(
        xml.contains("<w:trPr><w:cantSplit/><w:ins w:id=\"1\" w:author=\"Ann\" w:date=\"2024-05-01T09:30:00Z\"/></w:trPr>"),
        "{xml}"
    );
    assert!(xml.contains("<w:del w:id="), "{xml}");
    assert!(
        xml.contains("<w:delText xml:space=\"preserve\">a2</w:delText>"),
        "{xml}"
    );
    let table = back.body.blocks[1].as_table().unwrap();
    assert_eq!(table.rows.len(), 4);
    assert!(table.rows[1].inserted.is_some() && table.rows[2].deleted.is_some());
    assert!(table.rows[0].inserted.is_none() && table.rows[0].deleted.is_none());

    // Accepting everything equals the same edits untracked, rejecting gives
    // the original, and both survive saving.
    let mut plain = original.clone();
    edit::insert_rows(&mut plain, &cell(0, 0), &cell(0, 0), false);
    edit::delete_rows(&mut plain, &cell(2, 0), &cell(2, 0));
    let mut accepted = back.clone();
    accept_all(&mut accepted);
    assert!(same_content(&accepted, &plain));
    let (resaved, _) = round_trip(&saved, &accepted);
    assert!(!main_xml(&resaved).contains("<w:ins "));
    assert!(!main_xml(&resaved).contains("<w:del "));
    let mut rejected = back.clone();
    reject_all(&mut rejected);
    assert!(same_content(&rejected, &original));
    let (resaved, _) = round_trip(&saved, &rejected);
    assert!(
        !main_xml(&resaved).contains("<w:ins "),
        "{}",
        main_xml(&resaved)
    );
    assert!(!main_xml(&resaved).contains("<w:del "));
    // Saving the file as read changes nothing.
    assert_eq!(main_xml(&save(saved.clone(), &back).unwrap()), xml);
}

#[test]
fn rows_marked_in_a_file_are_kept_and_resolved() {
    let tracked = |name: &str| {
        format!(
            "<w:tr><w:trPr><w:{name} w:id=\"9\" w:author=\"Zed\" w:date=\"2024-01-01T00:00:00Z\"/></w:trPr><w:tc><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>y</w:t></w:r></w:p></w:tc></w:tr>"
        )
    };
    let body = format!(
        "<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"2000\"/><w:gridCol w:w=\"2000\"/></w:tblGrid>{}{}{}</w:tbl><w:p/>",
        row("a1", "b1"),
        tracked("ins"),
        tracked("del")
    );
    let bytes = docx_doc::doc(&body).bytes();
    let doc = read(&bytes);
    let table = doc.body.blocks[0].as_table().unwrap();
    assert_eq!(&*table.rows[1].inserted.as_ref().unwrap().author, "Zed");
    assert!(table.rows[2].deleted.is_some());
    // Unchanged, it is the same file.
    assert_eq!(save(bytes.clone(), &doc).unwrap(), bytes);
    let mut accepted = doc.clone();
    assert_eq!(accept_all(&mut accepted), 2);
    let saved = save(bytes.clone(), &accepted).unwrap();
    let xml = main_xml(&saved);
    assert!(!xml.contains("w:author=\"Zed\""), "{xml}");
    assert_eq!(xml.matches("<w:tr>").count(), 2, "{xml}");
    let back = read(&saved);
    assert_eq!(back.body.blocks[0].as_table().unwrap().rows.len(), 2);
    let mut rejected = doc.clone();
    reject_all(&mut rejected);
    let xml = main_xml(&save(bytes, &rejected).unwrap());
    assert_eq!(xml.matches("<w:tr>").count(), 2, "{xml}");
    assert!(!xml.contains("Zed"), "{xml}");
}

const GRAPHIC: &str = r#"<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="0" name="pic.png"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rIdImg"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="914400" cy="457200"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic>"#;

fn picture_file() -> Vec<u8> {
    let run = format!(
        r#"<w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="914400" cy="457200"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:docPr id="1" name="Picture 1"/><wp:cNvGraphicFramePr/>{GRAPHIC}</wp:inline></w:drawing></w:r>"#
    );
    let body = format!(
        r#"<w:p><w:r><w:t xml:space="preserve">before </w:t></w:r>{run}<w:r><w:t xml:space="preserve"> after</w:t></w:r></w:p>"#
    );
    let mut d = docx_doc::doc(&body).rel("rIdImg", "image", "media/pic.png");
    d.binary
        .push(("word/media/pic.png".to_owned(), docx_sample::png(24, 12)));
    d.bytes()
}

#[test]
fn a_picture_deleted_while_tracking_is_written_inside_the_deletion() {
    let bytes = picture_file();
    let original = read(&bytes);
    let mut doc = original.clone();
    let from = at(0, "before ".len());
    let to = at(0, "before ".len() + aster_writer::OBJECT.len());
    record::delete(&mut doc, Some(&ann()), &from, &to);
    let (saved, back) = round_trip(&bytes, &doc);
    let xml = main_xml(&saved);
    assert!(xml.contains("<w:del w:id=\"1\" w:author=\"Ann\""), "{xml}");
    let del = &xml[xml.find("<w:del ").unwrap()..];
    assert!(
        del[..del.find("</w:del>").unwrap()].contains("<w:drawing>"),
        "{xml}"
    );
    assert!(xml.contains(GRAPHIC), "the graphic is the file's bytes");
    // Rejected, the picture is back (and the file again as it was); accepted,
    // it is gone.
    let mut rejected = back.clone();
    reject_all(&mut rejected);
    assert!(same_content(&rejected, &original));
    let resaved = save(saved.clone(), &rejected).unwrap();
    assert!(main_xml(&resaved).contains("<w:drawing>"));
    assert!(!main_xml(&resaved).contains("<w:del "));
    assert!(same_content(&read(&resaved), &original));
    let mut accepted = back.clone();
    accept_all(&mut accepted);
    let resaved = save(saved.clone(), &accepted).unwrap();
    assert!(!main_xml(&resaved).contains("<w:drawing>"));
    assert_eq!(read(&resaved).paragraphs()[0].1.text(), "before  after");
    assert_eq!(main_xml(&save(saved.clone(), &back).unwrap()), xml);
}

#[test]
fn a_picture_inserted_while_tracking_is_written_inside_an_insertion() {
    let bytes = docx_doc::doc("<w:p><w:r><w:t>one two</w:t></w:r></w:p>").bytes();
    let original = read(&bytes);
    let mut doc = original.clone();
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend([0u8; 20]);
    record::insert_picture(
        &mut doc,
        Some(&ann()),
        &at(0, 3),
        std::sync::Arc::from(png),
        (914_400, 457_200),
        None,
    )
    .unwrap();
    let (saved, back) = round_trip(&bytes, &doc);
    let xml = main_xml(&saved);
    let ins = &xml[xml.find("<w:ins ").unwrap()..];
    assert!(
        ins[..ins.find("</w:ins>").unwrap()].contains("<w:drawing>"),
        "{xml}"
    );
    let mut rejected = back.clone();
    reject_all(&mut rejected);
    assert!(same_content(&rejected, &original));
    let resaved = save(saved.clone(), &rejected).unwrap();
    assert!(!main_xml(&resaved).contains("<w:drawing>"));
    let mut accepted = back;
    accept_all(&mut accepted);
    let resaved = save(saved, &accepted).unwrap();
    assert!(main_xml(&resaved).contains("<w:drawing>"));
    assert!(!main_xml(&resaved).contains("<w:ins "));
}
