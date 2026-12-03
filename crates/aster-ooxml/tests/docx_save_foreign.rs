//! Copying objects from one document and pasting them into another: what
//! `for_other_document` keeps is written by the saver and read back, what it
//! leaves out is what the saver could not write, and the saved package has no
//! relationship that leads nowhere.

mod common;
#[path = "common/docx_doc.rs"]
mod docx_doc;
#[path = "common/docx_sample.rs"]
mod docx_sample;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read};

use aster_ooxml::docx_save::save;
use aster_ooxml::{Docx, FormatCodec};
use aster_writer::edit::*;
use aster_writer::{Document, DrawingContent, Graphic, Inline, PageField, Path, Pos};

const WPG: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup";
const CHART_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const PIC_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";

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

fn read(bytes: &[u8]) -> Document {
    Docx.read(bytes.to_vec()).unwrap()
}

fn inline(inner: &str) -> String {
    format!(
        r#"<w:r><w:drawing><wp:inline><wp:extent cx="2000000" cy="1000000"/><wp:docPr id="1" name="x"/><a:graphic><a:graphicData uri="x">{inner}</a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#
    )
}

fn picture() -> String {
    inline(&format!(
        r#"<pic:pic xmlns:pic="{PIC_NS}"><pic:nvPicPr><pic:cNvPr id="0" name="p.png"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rIdImg"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="2000000" cy="1000000"/></a:xfrm><a:prstGeom prst="rect"/></pic:spPr></pic:pic>"#
    ))
}

fn text_box() -> String {
    inline(
        r#"<wps:wsp><wps:cNvSpPr txBox="1"/><wps:spPr><a:prstGeom prst="rect"/><a:ln w="9525"><a:solidFill><a:srgbClr val="000000"/></a:solidFill></a:ln></wps:spPr><wps:txbx><w:txbxContent><w:p><w:r><w:t>boxed</w:t></w:r></w:p></w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp>"#,
    )
}

fn group() -> String {
    inline(&format!(
        r#"<wpg:wgp xmlns:wpg="{WPG}"><wpg:cNvGrpSpPr/><wpg:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="2000000" cy="1000000"/><a:chOff x="0" y="0"/><a:chExt cx="4000" cy="2000"/></a:xfrm></wpg:grpSpPr><wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1000" cy="500"/></a:xfrm><a:prstGeom prst="rect"/></wps:spPr><wps:bodyPr/></wps:wsp></wpg:wgp>"#
    ))
}

fn chart() -> String {
    inline(&format!(
        r#"<c:chart xmlns:c="{CHART_NS}" r:id="rIdChart"/>"#
    ))
}

fn chart_part() -> String {
    format!(
        r#"<c:chartSpace xmlns:c="{CHART_NS}" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:chart><c:plotArea><c:barChart><c:barDir val="col"/><c:grouping val="clustered"/><c:ser><c:idx val="0"/><c:order val="0"/><c:val><c:numRef><c:f>Sheet1!$B$2:$B$3</c:f><c:numCache><c:ptCount val="2"/><c:pt idx="0"><c:v>3</c:v></c:pt><c:pt idx="1"><c:v>5</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser><c:axId val="1"/><c:axId val="2"/></c:barChart><c:catAx><c:axId val="1"/><c:crossAx val="2"/></c:catAx><c:valAx><c:axId val="2"/><c:crossAx val="1"/></c:valAx></c:plotArea></c:chart></c:chartSpace>"#
    )
}

/// "A", a picture, a text box, a group and a chart in one paragraph, then
/// another paragraph.
fn source_file() -> Vec<u8> {
    let body = format!(
        r#"<w:p><w:r><w:t>A</w:t></w:r>{}{}{}{}</w:p><w:p><w:r><w:t>after</w:t></w:r></w:p>"#,
        picture(),
        text_box(),
        group(),
        chart()
    );
    let mut d = docx_doc::doc(&body)
        .rel("rIdImg", "image", "media/p.png")
        .rel("rIdChart", "chart", "charts/chart1.xml");
    d.binary
        .push(("word/media/p.png".to_owned(), docx_sample::png(24, 12)));
    d.parts
        .push(("word/charts/chart1.xml".to_owned(), chart_part()));
    d.bytes()
}

/// A different document, with its own picture under the same relationship
/// id.
fn target_file() -> Vec<u8> {
    let body = format!(
        r#"<w:p><w:r><w:t>one</w:t></w:r></w:p><w:p><w:r><w:t>two</w:t></w:r>{}</w:p>"#,
        picture()
    );
    let mut d = docx_doc::doc(&body).rel("rIdImg", "image", "media/p.png");
    d.binary
        .push(("word/media/p.png".to_owned(), docx_sample::png(40, 40)));
    d.bytes()
}

fn whole_paragraph(d: &Document, block: usize) -> Vec<aster_writer::Block> {
    let len = d.paragraph(&Path::body(block)).unwrap().len();
    fragment(
        d,
        &Pos::new(Path::body(block), 0),
        &Pos::new(Path::body(block), len),
    )
}

fn kinds(d: &Document) -> Vec<Vec<String>> {
    d.paragraphs()
        .iter()
        .map(|(_, p)| {
            p.runs
                .iter()
                .map(|r| match &r.kind {
                    Inline::Drawing(d) => match &d.content {
                        DrawingContent::Picture(_) => "picture".to_owned(),
                        DrawingContent::TextBox(_) => "box".to_owned(),
                        DrawingContent::Graphic(Graphic::Shape(_)) => "shape".to_owned(),
                        DrawingContent::Graphic(Graphic::Group { .. }) => "group".to_owned(),
                        DrawingContent::Graphic(Graphic::Chart(_)) => "chart".to_owned(),
                        _ => "other".to_owned(),
                    },
                    Inline::PageNumber(_) => "page".to_owned(),
                    Inline::Text => r.text.clone(),
                    _ => "?".to_owned(),
                })
                .collect()
        })
        .collect()
}

/// Every relationship id the main part uses is one of its relationships, and
/// every internal target is a part of the package.
fn assert_no_dangling(bytes: &[u8]) {
    let p = parts(bytes);
    let main = String::from_utf8(p["word/document.xml"].clone()).unwrap();
    let rels = String::from_utf8(p["word/_rels/document.xml.rels"].clone()).unwrap();
    let mut ids = BTreeSet::new();
    for chunk in rels.split("<Relationship ").skip(1) {
        let id = chunk
            .split("Id=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        ids.insert(id.to_owned());
        if chunk.contains("TargetMode=\"External\"") {
            continue;
        }
        let target = chunk
            .split("Target=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        let name = format!("word/{target}");
        assert!(p.contains_key(&name), "{name} is not in the package");
    }
    for attribute in ["r:embed=\"", "r:id=\"", "r:link=\""] {
        for used in main.split(attribute).skip(1) {
            let id = used.split('"').next().unwrap();
            assert!(ids.contains(id), "{attribute}{id} has no relationship");
        }
    }
}

fn paste_foreign(target: &[u8], fragment: &[aster_writer::Block]) -> (Document, usize) {
    let mut d = read(target);
    let made = for_other_document(fragment);
    assert!(!made.blocks.is_empty());
    insert_fragment(&mut d, &Pos::new(Path::body(0), 1), &made.blocks);
    (d, made.removed)
}

#[test]
fn what_is_pasted_into_another_document_is_what_is_saved() {
    let source = read(&source_file());
    let fragment = whole_paragraph(&source, 0);
    let target = target_file();
    let (pasted, removed) = paste_foreign(&target, &fragment);
    // The group and the chart cannot be written there.
    assert_eq!(removed, 2);
    let objects: Vec<String> = kinds(&pasted)[0]
        .iter()
        .filter(|k| matches!(k.as_str(), "picture" | "box" | "group" | "chart"))
        .cloned()
        .collect();
    assert_eq!(objects, ["picture", "box"]);
    let bytes = save(target, &pasted).unwrap();
    assert_no_dangling(&bytes);
    let back = read(&bytes);
    assert_eq!(kinds(&back), kinds(&pasted));
    assert_eq!(back.plain_text(), pasted.plain_text());
    // The picture is the one copied, not the target's own.
    let images: Vec<Vec<u8>> = back
        .paragraphs()
        .iter()
        .flat_map(|(_, p)| p.runs.iter())
        .filter_map(|r| match &r.kind {
            Inline::Drawing(d) => match &d.content {
                DrawingContent::Picture(p) => Some(p.image.to_vec()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(images, [docx_sample::png(24, 12), docx_sample::png(40, 40)]);
}

#[test]
fn each_kind_that_is_kept_survives_a_paste_save_and_reading() {
    let source = read(&source_file());
    let mut with_shape = read(&source_file());
    insert_shape(
        &mut with_shape,
        &Pos::new(Path::body(1), 0),
        ShapeKind::Ellipse,
    )
    .unwrap();
    insert_page_number(
        &mut with_shape,
        &Pos::new(Path::body(1), 0),
        PageField::PageCount,
    );
    let shape_paragraph = whole_paragraph(&with_shape, 1);
    let mut cases: Vec<(&str, Vec<aster_writer::Block>, &str)> = Vec::new();
    for (name, wanted) in [("picture", "picture"), ("box", "box")] {
        let full = whole_paragraph(&source, 0);
        let kept: Vec<_> = full
            .iter()
            .map(|b| {
                let mut p = b.as_paragraph().unwrap().clone();
                p.runs.retain(|r| match &r.kind {
                    Inline::Drawing(d) => matches!(
                        (&d.content, name),
                        (DrawingContent::Picture(_), "picture")
                            | (DrawingContent::TextBox(_), "box")
                    ),
                    _ => false,
                });
                aster_writer::Block::paragraph(p)
            })
            .collect();
        cases.push((name, kept, wanted));
    }
    cases.push(("shape and page number", shape_paragraph, "shape"));
    for (name, fragment, wanted) in cases {
        let target = target_file();
        let (pasted, removed) = paste_foreign(&target, &fragment);
        assert_eq!(removed, 0, "{name}");
        let bytes = save(target, &pasted).unwrap();
        assert_no_dangling(&bytes);
        let back = read(&bytes);
        assert_eq!(kinds(&back), kinds(&pasted), "{name}");
        assert!(kinds(&back)[0].iter().any(|k| k == wanted), "{name}");
    }
}

#[test]
fn what_is_left_out_cannot_be_written_in_another_document() {
    // Pasted whole, as the plain path does, the group and the chart are
    // dropped by the saver: the reason for leaving them out beforehand.
    let source = read(&source_file());
    let fragment = whole_paragraph(&source, 0);
    let target = target_file();
    let mut d = read(&target);
    insert_fragment(&mut d, &Pos::new(Path::body(0), 1), &fragment);
    let with = kinds(&d)[0].clone();
    assert!(with.contains(&"group".to_owned()) && with.contains(&"chart".to_owned()));
    let back = read(&save(target, &d).unwrap());
    let after = &kinds(&back)[0];
    assert!(!after.contains(&"group".to_owned()), "{after:?}");
    assert!(!after.contains(&"chart".to_owned()), "{after:?}");
}

#[test]
fn a_chart_pasted_in_the_same_document_is_written_again() {
    let bytes = source_file();
    let mut d = read(&bytes);
    let fragment = whole_paragraph(&d, 0);
    insert_fragment(&mut d, &Pos::new(Path::body(1), 0), &fragment);
    let out = save(bytes, &d).unwrap();
    assert_no_dangling(&out);
    let back = read(&out);
    let count = |d: &Document| {
        kinds(d)
            .iter()
            .flatten()
            .filter(|k| k.as_str() == "chart")
            .count()
    };
    assert_eq!(count(&d), 2);
    assert_eq!(count(&back), 2);
}
