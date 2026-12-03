//! A chart copied and pasted into the same document is a chart part of its
//! own when saved, with its own workbook: nothing is shared between the two.

mod common;
#[path = "common/docx_doc.rs"]
mod docx_doc;

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use aster_ooxml::docx_save::save;
use aster_ooxml::{Docx, FormatCodec};
use aster_writer::edit::{fragment, insert_fragment};
use aster_writer::{OBJECT, Path, Pos};
use docx_doc::{Doc, doc};

const CHART_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const CHART_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/chart";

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

fn text(parts: &BTreeMap<String, Vec<u8>>, name: &str) -> String {
    String::from_utf8(parts[name].clone()).unwrap()
}

fn chart_file() -> Vec<u8> {
    let body = format!(
        r#"<w:p><w:r><w:t>before </w:t></w:r><w:r><w:drawing><wp:inline><wp:extent cx="2000000" cy="1000000"/><wp:docPr id="1" name="x"/><a:graphic><a:graphicData uri="x"><c:chart xmlns:c="{CHART_NS}" r:id="rIdChart"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p><w:p><w:r><w:t>second</w:t></w:r></w:p>"#
    );
    let chart = format!(
        r#"<c:chartSpace xmlns:c="{CHART_NS}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><c:chart><c:plotArea><c:barChart><c:barDir val="col"/><c:grouping val="clustered"/><c:ser><c:idx val="0"/><c:order val="0"/><c:val><c:numRef><c:f>Sheet1!$B$2:$B$3</c:f><c:numCache><c:ptCount val="2"/><c:pt idx="0"><c:v>3</c:v></c:pt><c:pt idx="1"><c:v>5</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser><c:axId val="1"/><c:axId val="2"/></c:barChart><c:catAx><c:axId val="1"/><c:crossAx val="2"/></c:catAx><c:valAx><c:axId val="2"/><c:crossAx val="1"/></c:valAx></c:plotArea></c:chart><c:externalData r:id="rId1"/></c:chartSpace>"#
    );
    let chart_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/package" Target="../embeddings/Microsoft_Excel_Sheet1.xlsx"/><Relationship Id="rId2" Type="http://schemas.microsoft.com/office/2011/relationships/chartStyle" Target="style1.xml"/></Relationships>"#;
    let mut d: Doc = doc(&body).rel("rIdChart", "chart", "charts/chart1.xml");
    d.parts.push(("word/charts/chart1.xml".to_owned(), chart));
    d.parts.push((
        "word/charts/_rels/chart1.xml.rels".to_owned(),
        chart_rels.to_owned(),
    ));
    d.parts.push((
        "word/charts/style1.xml".to_owned(),
        "<cs:chartStyle/>".to_owned(),
    ));
    d.binary.push((
        "word/embeddings/Microsoft_Excel_Sheet1.xlsx".to_owned(),
        b"PK-workbook-bytes".to_vec(),
    ));
    d.bytes()
}

#[test]
fn a_pasted_copy_of_a_chart_gets_a_chart_part_and_a_workbook_of_its_own() {
    let source = chart_file();
    let mut document = Docx.read(source.clone()).expect("reads");
    let from = Pos::new(Path::body(0), "before ".len());
    let to = Pos::new(Path::body(0), "before ".len() + OBJECT.len());
    let copy = fragment(&document, &from, &to);
    assert!(!copy.is_empty());
    insert_fragment(&mut document, &Pos::new(Path::body(1), 3), &copy);
    let out = save(source.clone(), &document).expect("saves");
    let all = parts(&out);
    let xml = text(&all, "word/document.xml");
    // Two charts, each with a relationship of its own.
    let ids: Vec<&str> = xml
        .split("<c:chart ")
        .skip(1)
        .map(|s| {
            let at = s.find("r:id=\"").unwrap() + 6;
            &s[at..at + s[at..].find('"').unwrap()]
        })
        .collect();
    assert_eq!(ids.len(), 2, "{xml}");
    assert_ne!(ids[0], ids[1]);
    let rels = text(&all, "word/_rels/document.xml.rels");
    let target_of = |id: &str| {
        let at = rels.find(&format!("Id=\"{id}\"")).expect("a relationship");
        let rel = &rels[rels[..at].rfind("<Relationship").unwrap()..];
        let rel = &rel[..rel.find("/>").unwrap()];
        assert!(rel.contains(CHART_REL), "{rel}");
        let t = rel.find("Target=\"").unwrap() + 8;
        rel[t..t + rel[t..].find('"').unwrap()].to_owned()
    };
    let (first, second) = (target_of(ids[0]), target_of(ids[1]));
    assert_ne!(first, second);
    let (first, second) = (format!("word/{first}"), format!("word/{second}"));
    // The copy has the bytes of the chart and its own relationships part.
    assert_eq!(all[&first], all[&second]);
    let copy_rels = text(
        &all,
        &second
            .replace("charts/", "charts/_rels/")
            .replace(".xml", ".xml.rels"),
    );
    // Its workbook and style are copies too: nothing is shared.
    let original_rels = text(&all, "word/charts/_rels/chart1.xml.rels");
    assert_ne!(copy_rels, original_rels);
    for kind in ["Microsoft_Excel_Sheet", "style"] {
        let name = |rels: &str| {
            let at = rels.find(kind).unwrap();
            let start = rels[..at].rfind('"').unwrap() + 1;
            rels[start..start + rels[start..].find('"').unwrap()].to_owned()
        };
        assert_ne!(name(&copy_rels), name(&original_rels), "{kind}");
    }
    let books: Vec<&String> = all.keys().filter(|k| k.ends_with(".xlsx")).collect();
    assert_eq!(books.len(), 2, "{books:?}");
    assert_eq!(all[books[0]], all[books[1]]);
    // The new document reads again with both charts.
    let back = Docx.read(out).expect("reads again");
    let count: usize = back
        .paragraphs()
        .iter()
        .map(|(_, p)| {
            p.runs
                .iter()
                .filter(|r| matches!(r.kind, aster_writer::Inline::Drawing(_)))
                .count()
        })
        .sum();
    assert_eq!(count, 2);
}

#[test]
fn a_document_with_one_chart_is_saved_as_it_was() {
    let source = chart_file();
    let document = Docx.read(source.clone()).expect("reads");
    assert_eq!(save(source.clone(), &document).expect("saves"), source);
}
