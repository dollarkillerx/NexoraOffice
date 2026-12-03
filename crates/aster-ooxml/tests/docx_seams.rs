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
