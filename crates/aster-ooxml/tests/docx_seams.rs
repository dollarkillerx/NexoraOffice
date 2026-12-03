//! Places where the parts of Writer batch 7 meet: read, edit and save
//! together.

mod common;
#[path = "common/docx_doc.rs"]
mod docx_doc;
#[path = "common/docx_sample.rs"]
mod docx_sample;

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use aster_ooxml::docx_save::save;
use aster_ooxml::{Docx, FormatCodec};
use aster_writer::{Document, Drawing, DrawingContent, Inline};
use docx_doc::{Doc, doc};

const CX: &str = "http://schemas.microsoft.com/office/drawing/2014/chartex";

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

fn drawings(d: &Document) -> Vec<Drawing> {
    d.paragraphs()
        .iter()
        .flat_map(|(_, p)| p.runs.iter())
        .filter_map(|r| match &r.kind {
            Inline::Drawing(d) => Some((**d).clone()),
            _ => None,
        })
        .collect()
}

/// A chart of the newer kind in `mc:AlternateContent`, with a picture as its
/// fallback, as Word writes it.
fn chartex_doc(layout: &str) -> Doc {
    let choice = format!(
        r#"<mc:Choice Requires="cx1"><w:drawing><wp:inline><wp:extent cx="2000000" cy="1000000"/><wp:docPr id="1" name="Chart 1"/><a:graphic><a:graphicData uri="{CX}"><cx:chart xmlns:cx="{CX}" r:id="rIdChart"/></a:graphicData></a:graphic></wp:inline></w:drawing></mc:Choice>"#
    );
    let fallback = r#"<mc:Fallback><w:drawing><wp:inline><wp:extent cx="2000000" cy="1000000"/><wp:docPr id="2" name="Picture"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="0" name="chart.png"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rIdImg"/></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="2000000" cy="1000000"/></a:xfrm></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></mc:Fallback>"#;
    let body = format!(
        r#"<w:p><w:r><w:t>before</w:t></w:r><w:r><mc:AlternateContent>{choice}{fallback}</mc:AlternateContent></w:r></w:p>"#
    );
    let mut d = doc(&body)
        .rel("rIdChart", "chartEx", "charts/chartEx1.xml")
        .rel("rIdImg", "image", "media/chart.png");
    d.binary
        .push(("word/media/chart.png".to_owned(), docx_sample::png(24, 12)));
    let _ = layout;
    d
}

fn chartex_part(kind: &str) -> String {
    format!(
        r#"<cx:chartSpace xmlns:cx="{CX}"><cx:chartData><cx:data id="0"><cx:numDim type="val"><cx:lvl ptCount="2"><cx:pt idx="0">4</cx:pt><cx:pt idx="1">-1</cx:pt></cx:lvl></cx:numDim></cx:data></cx:chartData><cx:chart><cx:plotArea><cx:plotAreaRegion><cx:series layoutId="{kind}"><cx:dataId val="0"/></cx:series></cx:plotAreaRegion></cx:plotArea></cx:chart></cx:chartSpace>"#
    )
}

#[test]
fn a_chart_of_the_newer_kind_that_is_not_drawn_shows_the_fallback_picture() {
    // A kind we draw: the chart.
    let mut d = chartex_doc("");
    d.parts.push((
        "word/charts/chartEx1.xml".to_owned(),
        chartex_part("waterfall"),
    ));
    let read = d.read();
    let found = drawings(&read);
    assert_eq!(found.len(), 1);
    assert!(matches!(
        found[0].content,
        DrawingContent::Graphic(aster_writer::Graphic::Chart(_))
    ));
    // A kind we do not draw: the picture of the file.
    for kind in ["regionMap", "somethingNew"] {
        let mut d = chartex_doc("");
        d.parts
            .push(("word/charts/chartEx1.xml".to_owned(), chartex_part(kind)));
        let bytes = d.bytes();
        let read = Docx.read(bytes.clone()).unwrap();
        let found = drawings(&read);
        assert_eq!(found.len(), 1, "{kind}");
        assert!(
            matches!(found[0].content, DrawingContent::Picture(_)),
            "{kind}: {:?}",
            found[0].content
        );
        // Saving without an edit gives the file's own part back.
        let saved = save(bytes.clone(), &read).unwrap();
        assert_eq!(
            parts(&saved)["word/document.xml"],
            parts(&bytes)["word/document.xml"]
        );
    }
    // No chart part at all: the picture too.
    let d = chartex_doc("");
    let read = d.read();
    assert!(matches!(
        drawings(&read)[0].content,
        DrawingContent::Picture(_)
    ));
}

const TABLE: &str = r#"<w:p><w:r><w:t>alpha</w:t></w:r></w:p><w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>one</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>two</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>three</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>four</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p><w:r><w:t>beta</w:t></w:r></w:p>"#;

fn kinds(d: &Document) -> Vec<aster_writer::track::ChangeKind> {
    d.changes().into_iter().map(|c| c.kind).collect()
}

fn revisions(bytes: &[u8]) -> (usize, usize) {
    let xml = String::from_utf8(parts(bytes)["word/document.xml"].clone()).unwrap();
    (
        xml.matches("<w:del ").count(),
        xml.matches("<w:ins ").count(),
    )
}

/// Deleting a table while tracking, saving and reading it back: the rows are
/// deletions of one author and date, so the table is one change again;
/// accepting takes it away and rejecting brings it back, and the saved files
/// have no revision left.
#[test]
fn a_tracked_deleted_table_is_one_change_after_saving_and_reading_it_back() {
    use aster_writer::edit::{accept_all, record, reject_all, same_content};
    use aster_writer::track::{ChangeKind, Reviewer};
    use aster_writer::{Path, Pos};
    let bytes = doc(TABLE).bytes();
    let original = Docx.read(bytes.clone()).unwrap();
    let mut edited = original.clone();
    let who = Reviewer::new("Ann", Some("2024-05-01T09:30:00Z"));
    let at = Pos::new(Path::body(1).cell_block(1, 1, 0), 0);
    record::delete_table(&mut edited, Some(&who), &at);
    assert_eq!(kinds(&edited), [ChangeKind::TableDeleted]);
    let saved = save(bytes.clone(), &edited).unwrap();
    let (deleted, _) = revisions(&saved);
    assert!(deleted >= 2, "rows and text are deletions: {deleted}");
    let again = Docx.read(saved.clone()).unwrap();
    assert_eq!(kinds(&again), [ChangeKind::TableDeleted]);
    // Accepted: no table, no revision in the saved file.
    let mut accepted = again.clone();
    accept_all(&mut accepted);
    let out = save(bytes.clone(), &accepted).unwrap();
    assert_eq!(revisions(&out), (0, 0));
    let reread = Docx.read(out).unwrap();
    assert!(reread.body.blocks.iter().all(|b| b.as_table().is_none()));
    // Rejected: the table of the file again.
    let mut rejected = again;
    reject_all(&mut rejected);
    assert!(same_content(&rejected, &original));
    let out = save(bytes, &rejected).unwrap();
    assert_eq!(revisions(&out), (0, 0));
    assert!(Docx.read(out).unwrap().body.blocks[1].as_table().is_some());
}

// ---------------------------------------------------------------------------
// Boxes in boxes
// ---------------------------------------------------------------------------

fn paragraph(content: &str) -> String {
    format!("<w:p>{content}</w:p>")
}

fn run_of(text: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

/// A run with a text box in both forms; `fallback` is the VML copy's
/// content.
fn boxed(name: &str, inner: &str, fallback: &str) -> String {
    format!(
        r##"<w:r><mc:AlternateContent><mc:Choice Requires="wps"><w:drawing><wp:anchor distT="0" distB="0" distL="114300" distR="114300" simplePos="0" relativeHeight="251659264" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>1200000</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>50000</wp:posOffset></wp:positionV><wp:extent cx="2400000" cy="900000"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:wrapTopAndBottom/><wp:docPr id="3" name="{name}"/><wp:cNvGraphicFramePr/><a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="2400000" cy="900000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr><wps:txbx><w:txbxContent>{inner}</w:txbxContent></wps:txbx><wps:bodyPr rot="0" vert="horz" wrap="square" lIns="91440" tIns="45720" rIns="91440" bIns="45720" anchor="t" anchorCtr="0"><a:noAutofit/></wps:bodyPr></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice><mc:Fallback><w:pict><v:shape id="{name}" type="#_x0000_t202" style="position:absolute;margin-left:94.5pt;margin-top:3.9pt;width:189pt;height:70.9pt"><v:textbox><w:txbxContent>{fallback}</w:txbxContent></v:textbox></v:shape></w:pict></mc:Fallback></mc:AlternateContent></w:r>"##
    )
}

fn nested_body() -> String {
    let b = boxed(
        "B",
        &paragraph(&run_of("deep")),
        &paragraph(&run_of("deep")),
    );
    let a_inner = paragraph(&format!("{}{b}{}", run_of("inner "), run_of("!")));
    let a = boxed("A", &a_inner, &a_inner);
    let c = boxed(
        "C",
        &paragraph(&run_of("third")),
        &paragraph(&run_of("third")),
    );
    format!(
        "{}{}",
        paragraph(&format!("{}{a}{}", run_of("head "), run_of(" tail"))),
        paragraph(&format!("{}{c}", run_of("second ")))
    )
}

fn box_texts(d: &Document) -> Vec<String> {
    d.text_box_sites()
        .iter()
        .map(|site| {
            d.paragraphs_in(site.id)
                .iter()
                .map(|(_, p)| p.text())
                .collect::<Vec<_>>()
                .join("/")
                .replace(aster_writer::OBJECT, "")
        })
        .collect()
}

fn type_in_box(d: &mut Document, nth: usize, word: &str) {
    let story = d.text_box_sites()[nth].id;
    let at = d.story_start(story).unwrap();
    aster_writer::edit::insert_text(d, &at, word, None);
}

/// A box in a box, then another box: type in each, delete the first with
/// tracking on, reject, save and read again.
#[test]
fn boxes_in_boxes_survive_typing_tracked_deletion_saving_and_reading() {
    use aster_writer::edit::{accept_all, record, reject_all, same_content};
    use aster_writer::track::Reviewer;
    use aster_writer::{OBJECT, Pos};
    let bytes = doc(&nested_body()).bytes();
    let original = Docx.read(bytes.clone()).unwrap();
    assert_eq!(box_texts(&original), ["inner !", "deep", "third"]);
    // Untouched: the same bytes.
    assert_eq!(
        parts(&save(bytes.clone(), &original).unwrap())["word/document.xml"],
        parts(&bytes)["word/document.xml"]
    );
    // Type in each box and save: it reads back as it is.
    let mut typed = original.clone();
    for (nth, word) in [(0, "1"), (1, "2"), (2, "3")] {
        type_in_box(&mut typed, nth, word);
    }
    let saved = save(bytes.clone(), &typed).unwrap();
    let back = Docx.read(saved.clone()).unwrap();
    assert_eq!(box_texts(&back), ["1inner !", "2deep", "3third"]);
    assert!(same_content(&typed, &back));
    assert_eq!(save(saved.clone(), &back).unwrap(), saved);
    // Delete the first box while tracking.
    let who = Reviewer::new("Ann", Some("2024-05-01T09:30:00Z"));
    let mut deleted = back.clone();
    let site = deleted.text_box_sites()[0].clone();
    record::delete(
        &mut deleted,
        Some(&who),
        &Pos::new(site.host.clone(), site.offset),
        &Pos::new(site.host.clone(), site.offset + OBJECT.len()),
    );
    assert_eq!(box_texts(&deleted), ["3third"]);
    type_in_box(&mut deleted, 0, "Z");
    let saved = save(saved.clone(), &deleted).unwrap();
    let again = Docx.read(saved.clone()).unwrap();
    assert_eq!(
        box_texts(&again),
        ["Z3third"],
        "the deleted box stays in the file's deletion"
    );
    assert!(again.has_changes());
    // Rejected: all three boxes, the text typed into the last.
    let mut rejected = again.clone();
    reject_all(&mut rejected);
    assert_eq!(box_texts(&rejected), ["1inner !", "2deep", "Z3third"]);
    let out = save(saved.clone(), &rejected).unwrap();
    assert_eq!(revisions(&out), (0, 0));
    assert_eq!(
        box_texts(&Docx.read(out).unwrap()),
        ["1inner !", "2deep", "Z3third"]
    );
    // Accepted: only the last remains.
    let mut accepted = again;
    accept_all(&mut accepted);
    let out = save(saved, &accepted).unwrap();
    assert_eq!(revisions(&out), (0, 0));
    assert_eq!(box_texts(&Docx.read(out).unwrap()), ["Z3third"]);
}
