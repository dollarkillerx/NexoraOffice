//! Removing a header that holds a shape, a group, a chart of the newer kind
//! and a text box with a VML copy: no part is left that nothing uses, no
//! relationship points at a missing part, the content types agree with the
//! parts, and the file reads again.

mod common;
#[path = "common/docx_doc.rs"]
mod docx_doc;

use std::collections::BTreeSet;
use std::io::{Cursor, Read};

use aster_ooxml::docx_save::save;
use aster_ooxml::{Docx, FormatCodec};
use aster_writer::edit::*;
use aster_writer::{MarginalKind, MarginalSlot};
use common::{package, rels};
use docx_doc::{doc, p};

fn read_all(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..archive.len())
        .map(|i| {
            let mut file = archive.by_index(i).unwrap();
            let mut data = Vec::new();
            file.read_to_end(&mut data).unwrap();
            (file.name().to_owned(), data)
        })
        .collect()
}

fn names(bytes: &[u8]) -> BTreeSet<String> {
    read_all(bytes).into_iter().map(|(n, _)| n).collect()
}

const SHAPE: &str = r#"<w:p><w:r><mc:AlternateContent><mc:Choice Requires="wps"><w:drawing><wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="1" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx="900000" cy="600000"/><wp:wrapNone/><wp:docPr id="11" name="Box"/><a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="900000" cy="600000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr><wps:txbx><w:txbxContent><w:p><w:r><w:t>in a box</w:t></w:r></w:p></w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice><mc:Fallback><w:pict><v:shape id="s1" style="position:absolute;width:70pt;height:47pt"><v:imagedata r:id="r2"/><v:textbox><w:txbxContent><w:p><w:r><w:t>in a box</w:t></w:r></w:p></w:txbxContent></v:textbox></v:shape></w:pict></mc:Fallback></mc:AlternateContent></w:r></w:p>"#;

const GROUP: &str = r#"<w:p><w:r><w:drawing><wp:inline><wp:extent cx="900000" cy="600000"/><wp:docPr id="12" name="Group"/><a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingGroup"><wpg:wgp xmlns:wpg="http://schemas.microsoft.com/office/word/2010/wordprocessingGroup"><wpg:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="900000" cy="600000"/><a:chOff x="0" y="0"/><a:chExt cx="900000" cy="600000"/></a:xfrm></wpg:grpSpPr><wps:wsp><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="400000" cy="300000"/></a:xfrm><a:prstGeom prst="ellipse"><a:avLst/></a:prstGeom></wps:spPr><wps:bodyPr/></wps:wsp></wpg:wgp></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#;

const CHART_EX: &str = r#"<w:p><w:r><mc:AlternateContent><mc:Choice Requires="cx1"><w:drawing><wp:inline><wp:extent cx="900000" cy="600000"/><wp:docPr id="13" name="Chart"/><a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/drawing/2014/chartex"><cx:chart xmlns:cx="http://schemas.microsoft.com/office/drawing/2014/chartex" r:id="r3"/></a:graphicData></a:graphic></wp:inline></w:drawing></mc:Choice><mc:Fallback><w:pict><v:shape id="c1" style="width:70pt;height:47pt"><v:imagedata r:id="r1"/></v:shape></w:pict></mc:Fallback></mc:AlternateContent></w:r></w:p>"#;

fn source() -> Vec<u8> {
    let first = String::from(
        "<w:p><w:pPr><w:sectPr><w:headerReference w:type=\"default\" r:id=\"rIdH1\"/><w:pgSz w:w=\"12240\" w:h=\"15840\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr></w:pPr><w:r><w:t>a</w:t></w:r></w:p>",
    );
    let mut d = doc(&first).marginal(
        "rIdH1",
        "header",
        "header1.xml",
        &format!("{SHAPE}{GROUP}{CHART_EX}"),
    );
    let part = |name: &str, xml: &str| (name.to_owned(), xml.to_owned());
    d.parts.extend([
        part(
            "word/_rels/header1.xml.rels",
            &rels(&[
                ("r1", "image", "media/fallback.png"),
                ("r2", "image", "media/box.png"),
                ("r3", "chartEx", "charts/chartEx1.xml"),
            ]),
        ),
        part(
            "word/charts/_rels/chartEx1.xml.rels",
            &rels(&[
                ("r1", "package", "../embeddings/book1.xlsx"),
                ("r2", "chartStyle", "style1.xml"),
                ("r3", "chartColorStyle", "colors1.xml"),
            ]),
        ),
        part("word/charts/chartEx1.xml", "<cx:chartSpace/>"),
        part("word/charts/style1.xml", "<cs:chartStyle/>"),
        part("word/charts/colors1.xml", "<cs:colorStyle/>"),
    ]);
    d.binary.extend([
        ("word/media/fallback.png".to_owned(), b"fb".to_vec()),
        ("word/media/box.png".to_owned(), b"box".to_vec()),
        ("word/embeddings/book1.xlsx".to_owned(), b"book1".to_vec()),
    ]);
    // Give every part an override or a default, as a real file has.
    let bytes = d.bytes();
    let mut parts = read_all(&bytes);
    for (name, data) in &mut parts {
        if name == "[Content_Types].xml" {
            let mut text = String::from_utf8(data.clone()).unwrap();
            let extra = r#"<Default Extension="png" ContentType="image/png"/><Default Extension="xlsx" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"/><Override PartName="/word/header1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/><Override PartName="/word/charts/chartEx1.xml" ContentType="application/vnd.ms-office.chartex+xml"/><Override PartName="/word/charts/style1.xml" ContentType="application/vnd.ms-office.chartstyle+xml"/><Override PartName="/word/charts/colors1.xml" ContentType="application/vnd.ms-office.chartcolorstyle+xml"/></Types>"#;
            text = text.replace("</Types>", extra);
            *data = text.into_bytes();
        }
    }
    let refs: Vec<(&str, &[u8])> = parts
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();
    package(&refs)
}

fn text_of(parts: &[(String, Vec<u8>)], name: &str) -> String {
    let data = &parts.iter().find(|(n, _)| n == name).unwrap().1;
    String::from_utf8(data.clone()).unwrap()
}

#[test]
fn removing_a_header_with_objects_leaves_no_orphan_and_no_dangling_relationship() {
    let bytes = source();
    let mut document = Docx.read(bytes.clone()).unwrap();
    assert!(remove_marginal(
        &mut document,
        0,
        MarginalKind::Header,
        MarginalSlot::Default
    ));
    let saved = save(bytes.clone(), &document).unwrap();
    let after = read_all(&saved);
    let have = names(&saved);
    // Everything only the header used is gone, the chart of the newer kind
    // with its workbook, style and colours included.
    for gone in [
        "word/header1.xml",
        "word/_rels/header1.xml.rels",
        "word/media/fallback.png",
        "word/media/box.png",
        "word/charts/chartEx1.xml",
        "word/charts/_rels/chartEx1.xml.rels",
        "word/charts/style1.xml",
        "word/charts/colors1.xml",
        "word/embeddings/book1.xlsx",
    ] {
        assert!(!have.contains(gone), "{gone} should be gone: {have:?}");
    }
    // No relationship of any part points at a missing internal part.
    for (name, data) in &after {
        if !name.ends_with(".rels") {
            continue;
        }
        let xml = String::from_utf8_lossy(data);
        let base = name
            .replace("_rels/", "")
            .trim_end_matches(".rels")
            .to_owned();
        let dir = base.rsplit_once('/').map_or("", |(d, _)| d).to_owned();
        for rel in xml.split("<Relationship ").skip(1) {
            if rel.contains("TargetMode=\"External\"") {
                continue;
            }
            let target = rel
                .split("Target=\"")
                .nth(1)
                .unwrap()
                .split('"')
                .next()
                .unwrap();
            let full = if let Some(rooted) = target.strip_prefix('/') {
                rooted.to_owned()
            } else {
                let mut parts: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
                for step in target.split('/') {
                    match step {
                        ".." => {
                            parts.pop();
                        }
                        "." => {}
                        other => parts.push(other),
                    }
                }
                parts.join("/")
            };
            assert!(have.contains(&full), "{name} points at missing {full}");
        }
    }
    // Every override names a part the package has.
    let types = text_of(&after, "[Content_Types].xml");
    for item in types.split("PartName=\"").skip(1) {
        let part = item.split('"').next().unwrap().trim_start_matches('/');
        assert!(have.contains(part), "content types name missing {part}");
    }
    assert!(!types.contains("chartex"), "{types}");
    assert!(!text_of(&after, "word/_rels/document.xml.rels").contains("header1.xml"));
    // It reads again, and saving the result without edits changes nothing.
    let back = Docx.read(saved.clone()).unwrap();
    assert_eq!(p(&back, 0).text(), "a");
    assert_eq!(names(&save(saved.clone(), &back).unwrap()), have);
}
