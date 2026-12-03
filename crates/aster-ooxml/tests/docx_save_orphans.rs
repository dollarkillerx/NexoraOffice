//! Removing a header drops the parts only it used (pictures, charts with
//! their workbooks, the parts of diagrams) and keeps the ones anything else
//! still relates to.

mod common;
#[path = "common/docx_doc.rs"]
mod docx_doc;

use std::collections::BTreeSet;
use std::io::{Cursor, Read};

use aster_ooxml::docx_save::save;
use aster_ooxml::{Docx, FormatCodec};
use aster_writer::edit::*;
use aster_writer::{MarginalKind, MarginalSlot};
use common::rels;
use docx_doc::{doc, p};

const H: MarginalKind = MarginalKind::Header;
const DEF: MarginalSlot = MarginalSlot::Default;

fn names(bytes: &[u8]) -> BTreeSet<String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..archive.len())
        .map(|i| archive.by_index(i).unwrap().name().to_owned())
        .collect()
}

fn text(bytes: &[u8], name: &str) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = String::new();
    archive
        .by_name(name)
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    out
}

fn sect(refs: &str) -> String {
    format!(
        "<w:sectPr>{refs}<w:pgSz w:w=\"12240\" w:h=\"15840\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr>"
    )
}

/// Two sections, each with a header of its own. The first header uses a
/// picture of its own and one it shares with the second, a chart of its own
/// (with a workbook and a drawing) and a chart it shares (with a workbook),
/// and the parts of a diagram. The second header uses the shared ones.
fn source() -> Vec<u8> {
    let first = format!(
        "<w:p><w:pPr>{}</w:pPr><w:r><w:t>a</w:t></w:r></w:p>",
        sect(r#"<w:headerReference w:type="default" r:id="rIdH1"/>"#)
    );
    let second = format!(
        "<w:p><w:r><w:t>b</w:t></w:r></w:p>{}",
        sect(r#"<w:headerReference w:type="default" r:id="rIdH2"/>"#)
    );
    let mut d = doc(&format!("{first}{second}"))
        .marginal(
            "rIdH1",
            "header",
            "header1.xml",
            "<w:p><w:r><w:t>one</w:t></w:r></w:p>",
        )
        .marginal(
            "rIdH2",
            "header",
            "header2.xml",
            "<w:p><w:r><w:t>two</w:t></w:r></w:p>",
        );
    let part = |name: &str, xml: String| (name.to_owned(), xml);
    d.parts.extend([
        part(
            "word/_rels/header1.xml.rels",
            rels(&[
                ("r1", "image", "media/own.png"),
                ("r2", "image", "media/shared.png"),
                ("r3", "chart", "charts/chart1.xml"),
                ("r4", "chart", "charts/chart2.xml"),
                ("r5", "diagramData", "diagrams/data1.xml"),
                ("r6", "diagramLayout", "diagrams/layout1.xml"),
                ("r7", "diagramDrawing", "diagrams/drawing1.xml"),
            ]),
        ),
        part(
            "word/_rels/header2.xml.rels",
            rels(&[
                ("r1", "image", "media/shared.png"),
                ("r2", "chart", "charts/chart2.xml"),
            ]),
        ),
        part(
            "word/charts/_rels/chart1.xml.rels",
            rels(&[
                ("r1", "package", "../embeddings/book1.xlsx"),
                ("r2", "chartUserShapes", "../drawings/shapes1.xml"),
            ]),
        ),
        part(
            "word/charts/_rels/chart2.xml.rels",
            rels(&[("r1", "package", "../embeddings/book2.xlsx")]),
        ),
        part("word/charts/chart1.xml", "<c:chartSpace/>".to_owned()),
        part("word/charts/chart2.xml", "<c:chartSpace/>".to_owned()),
        part("word/drawings/shapes1.xml", "<c:userShapes/>".to_owned()),
        part("word/diagrams/data1.xml", "<dgm:dataModel/>".to_owned()),
        part("word/diagrams/layout1.xml", "<dgm:layoutDef/>".to_owned()),
        part("word/diagrams/drawing1.xml", "<dsp:drawing/>".to_owned()),
    ]);
    d.binary.extend([
        ("word/media/own.png".to_owned(), b"own".to_vec()),
        ("word/media/shared.png".to_owned(), b"shared".to_vec()),
        ("word/embeddings/book1.xlsx".to_owned(), b"book1".to_vec()),
        ("word/embeddings/book2.xlsx".to_owned(), b"book2".to_vec()),
    ]);
    d.bytes()
}

#[test]
fn removing_a_header_drops_what_only_it_used_and_keeps_what_is_shared() {
    let bytes = source();
    let mut document = Docx.read(bytes.clone()).unwrap();
    assert!(remove_marginal(&mut document, 0, H, DEF));
    let saved = save(bytes.clone(), &document).unwrap();
    let before = names(&bytes);
    let after = names(&saved);
    let gone: BTreeSet<String> = before.difference(&after).cloned().collect();
    let expected: BTreeSet<String> = [
        "word/header1.xml",
        "word/_rels/header1.xml.rels",
        "word/media/own.png",
        "word/charts/chart1.xml",
        "word/charts/_rels/chart1.xml.rels",
        "word/embeddings/book1.xlsx",
        "word/drawings/shapes1.xml",
        "word/diagrams/data1.xml",
        "word/diagrams/layout1.xml",
        "word/diagrams/drawing1.xml",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    assert_eq!(gone, expected);
    assert!(after.is_empty() || after.contains("word/header2.xml"));
    for kept in [
        "word/media/shared.png",
        "word/charts/chart2.xml",
        "word/charts/_rels/chart2.xml.rels",
        "word/embeddings/book2.xlsx",
        "word/_rels/header2.xml.rels",
    ] {
        assert!(after.contains(kept), "{kept} stays");
    }
    // The main part no longer refers to the removed header.
    assert!(!text(&saved, "word/_rels/document.xml.rels").contains("header1.xml"));
    let back = Docx.read(saved).unwrap();
    assert_eq!(p(&back, 0).text(), "a");
}

#[test]
fn a_file_without_removals_keeps_every_part() {
    let bytes = source();
    let document = Docx.read(bytes.clone()).unwrap();
    assert_eq!(
        names(&save(bytes.clone(), &document).unwrap()),
        names(&bytes)
    );
}
