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
    d.parts
        .push(("word/charts/chartEx1.xml".to_owned(), chartex_part("waterfall")));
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
        assert_eq!(parts(&saved)["word/document.xml"], parts(&bytes)["word/document.xml"]);
    }
    // No chart part at all: the picture too.
    let d = chartex_doc("");
    let read = d.read();
    assert!(matches!(
        drawings(&read)[0].content,
        DrawingContent::Picture(_)
    ));
}
