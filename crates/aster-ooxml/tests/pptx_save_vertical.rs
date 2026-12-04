//! Saving the direction of text (`vert` of `a:bodyPr` and of `a:tcPr`) and
//! of columns (`rtlCol`): every value of the standard is read and written
//! back as it was, a change rewrites only that attribute, and what was not
//! edited keeps its bytes.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use aster_ooxml::pptx_save::{blank, save};
use aster_ooxml::{FormatCodec, Pptx};
use aster_slides::{CellDirection, CellRange, Presentation, TextDirection};

const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn parts(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = BTreeMap::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).unwrap();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        out.insert(entry.name().to_owned(), data);
    }
    out
}

fn changed(before: &[u8], after: &[u8]) -> Vec<String> {
    let (a, b) = (parts(before), parts(after));
    let mut out: Vec<String> = a
        .keys()
        .chain(b.keys())
        .filter(|name| a.get(*name) != b.get(*name))
        .cloned()
        .collect();
    out.sort();
    out.dedup();
    out
}

fn xml_of(bytes: &[u8]) -> String {
    String::from_utf8(parts(bytes)["ppt/slides/slide1.xml"].clone()).unwrap()
}

fn read(bytes: &[u8]) -> Presentation {
    Pptx.read(bytes.to_vec()).unwrap()
}

fn with_slide(bytes: &[u8], xml: String) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in parts(bytes) {
        let data = if name == "ppt/slides/slide1.xml" {
            xml.clone().into_bytes()
        } else {
            data
        };
        writer.start_file(name, options).unwrap();
        writer.write_all(&data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

/// A slide with a text box whose `bodyPr` is `body_pr`, and a table whose
/// first cell has `cell_pr`.
fn deck(body_pr: &str, cell_pr: &str) -> Vec<u8> {
    let source = blank::presentation(&NAMES);
    with_slide(
        &source,
        format!(
            r#"<p:sld {NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="2" name="Box"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="100000" y="100000"/><a:ext cx="3000000" cy="3000000"/></a:xfrm><a:prstGeom prst="rect"/></p:spPr><p:txBody>{body_pr}<a:lstStyle/><a:p><a:r><a:rPr lang="ja-JP"/><a:t>テキスト</a:t></a:r></a:p></p:txBody></p:sp><p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="3" name="Table"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="3500000" y="100000"/><a:ext cx="3000000" cy="800000"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblPr/><a:tblGrid><a:gridCol w="1500000"/><a:gridCol w="1500000"/></a:tblGrid><a:tr h="800000"><a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US"/><a:t>A</a:t></a:r></a:p></a:txBody><a:tcPr{cell_pr}/></a:tc><a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US"/><a:t>B</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame></p:spTree></p:cSld></p:sld>"#
        ),
    )
}

const ALL: [(&str, TextDirection); 7] = [
    ("horz", TextDirection::Horizontal),
    ("vert", TextDirection::Down),
    ("vert270", TextDirection::Up),
    ("eaVert", TextDirection::EastAsian),
    ("wordArtVert", TextDirection::Stacked),
    ("wordArtVertRtl", TextDirection::StackedRtl),
    ("mongolianVert", TextDirection::Mongolian),
];

#[test]
fn every_direction_of_the_standard_is_read_and_saved_without_a_change() {
    for (name, direction) in ALL {
        let source = deck(&format!(r#"<a:bodyPr vert="{name}"/>"#), "");
        let presentation = read(&source);
        let body = presentation.slides[0].shapes[0].text.as_ref().unwrap();
        assert_eq!(body.direction, direction, "{name}");
        let saved = save(source.clone(), &presentation).unwrap();
        assert_eq!(changed(&source, &saved), Vec::<String>::new(), "{name}");
    }
}

#[test]
fn a_new_direction_rewrites_only_the_vert_attribute() {
    for (name, direction) in ALL {
        let source = deck(
            r#"<a:bodyPr wrap="square" lIns="1000"><a:normAutofit/></a:bodyPr>"#,
            "",
        );
        let mut presentation = read(&source);
        presentation.slides[0].shapes[0]
            .text
            .as_mut()
            .unwrap()
            .direction = direction;
        let saved = save(source.clone(), &presentation).unwrap();
        let xml = xml_of(&saved);
        if direction == TextDirection::Horizontal {
            // The same as read: nothing changed.
            assert_eq!(changed(&source, &saved), Vec::<String>::new());
            continue;
        }
        assert_eq!(
            changed(&source, &saved),
            ["ppt/slides/slide1.xml"],
            "{name}"
        );
        assert!(xml.contains(&format!(r#"vert="{name}""#)), "{name}: {xml}");
        // The rest of the properties is as it was.
        assert!(
            xml.contains(r#"wrap="square""#)
                && xml.contains(r#"lIns="1000""#)
                && xml.contains("<a:normAutofit/>"),
            "{xml}"
        );
        let again = read(&saved);
        assert_eq!(
            again.slides[0].shapes[0].text.as_ref().unwrap().direction,
            direction
        );
    }
}

#[test]
fn a_direction_taken_back_to_horizontal_is_written_as_horz() {
    let source = deck(r#"<a:bodyPr vert="eaVert"/>"#, "");
    let mut presentation = read(&source);
    presentation.slides[0].shapes[0]
        .text
        .as_mut()
        .unwrap()
        .direction = TextDirection::Horizontal;
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = xml_of(&saved);
    assert!(
        xml.contains(r#"vert="horz""#) && !xml.contains("eaVert"),
        "{xml}"
    );
    assert_eq!(
        read(&saved).slides[0].shapes[0]
            .text
            .as_ref()
            .unwrap()
            .direction,
        TextDirection::Horizontal
    );
}

#[test]
fn the_direction_of_columns_is_read_and_written() {
    let source = deck(r#"<a:bodyPr numCol="3" spcCol="100000" rtlCol="1"/>"#, "");
    let mut presentation = read(&source);
    let body = presentation.slides[0].shapes[0].text.as_mut().unwrap();
    assert!(body.column_rtl);
    assert_eq!((body.columns, body.column_spacing), (3, 100_000));
    let unchanged = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &unchanged), Vec::<String>::new());
    // Back to left to right: the attribute is written, nothing else.
    presentation.slides[0].shapes[0]
        .text
        .as_mut()
        .unwrap()
        .column_rtl = false;
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), ["ppt/slides/slide1.xml"]);
    let xml = xml_of(&saved);
    assert!(
        xml.contains(r#"rtlCol="0""#) && xml.contains(r#"numCol="3""#),
        "{xml}"
    );
    assert!(
        !read(&saved).slides[0].shapes[0]
            .text
            .as_ref()
            .unwrap()
            .column_rtl
    );
    // And a body that had no such attribute gets it.
    let source = deck("<a:bodyPr/>", "");
    let mut presentation = read(&source);
    presentation.slides[0].shapes[0]
        .text
        .as_mut()
        .unwrap()
        .column_rtl = true;
    let saved = save(source.clone(), &presentation).unwrap();
    assert!(xml_of(&saved).contains(r#"rtlCol="1""#));
}

#[test]
fn the_direction_of_a_cell_is_read_and_written_for_every_value() {
    for (name, _) in ALL {
        let source = deck("<a:bodyPr/>", &format!(r#" vert="{name}""#));
        let presentation = read(&source);
        let table = presentation.slides[0].shapes[1].table.as_ref().unwrap();
        let direction = table.cell((0, 0)).unwrap().direction;
        assert_eq!(direction.attribute(), Some(name));
        let saved = save(source.clone(), &presentation).unwrap();
        assert_eq!(changed(&source, &saved), Vec::<String>::new(), "{name}");
    }
}

#[test]
fn a_changed_cell_direction_rewrites_only_that_cell() {
    let source = deck("<a:bodyPr/>", "");
    for (name, direction) in [
        ("eaVert", CellDirection::EastAsian),
        ("mongolianVert", CellDirection::Mongolian),
        ("wordArtVertRtl", CellDirection::StackedRtl),
        ("vert270", CellDirection::Rotate270),
    ] {
        let mut presentation = read(&source);
        let table = presentation.slides[0].shapes[1].table.as_mut().unwrap();
        assert!(table.set_direction(CellRange::new((0, 0), (0, 0)), direction));
        let saved = save(source.clone(), &presentation).unwrap();
        assert_eq!(changed(&source, &saved), ["ppt/slides/slide1.xml"]);
        let xml = xml_of(&saved);
        assert_eq!(xml.matches(r#"vert=""#).count(), 1, "{xml}");
        assert!(xml.contains(&format!(r#"vert="{name}""#)), "{xml}");
        // The shape's own text is untouched.
        assert!(xml.contains("<a:bodyPr/>"), "{xml}");
        let again = read(&saved);
        let cell = again.slides[0].shapes[1]
            .table
            .as_ref()
            .unwrap()
            .cell((0, 0))
            .unwrap();
        assert_eq!(cell.direction, direction);
    }
}
