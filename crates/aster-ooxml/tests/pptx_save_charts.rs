//! Saving a presentation whose slide holds charts: a chart that was not
//! touched is written as it was; one that was moved or resized follows its
//! new frame in the file, including the chart that is shown as the picture
//! the file gives for it.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use aster_ooxml::pptx_save::{blank, save};
use aster_ooxml::{FormatCodec, Pptx};
use aster_slides::Role;

const C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const CX: &str = "http://schemas.microsoft.com/office/drawing/2014/chartex";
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

fn text(bytes: &[u8], name: &str) -> String {
    String::from_utf8(parts(bytes)[name].clone()).unwrap()
}

fn frame(id: u32, uri: &str, inner: &str, x: i64) -> String {
    format!(
        r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="{id}" name="Chart {id}"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="{x}" y="100"/><a:ext cx="4000" cy="3000"/></p:xfrm><a:graphic><a:graphicData uri="{uri}">{inner}</a:graphicData></a:graphic></p:graphicFrame>"#
    )
}

fn ex(kind: &str) -> String {
    format!(
        r#"<cx:chartSpace xmlns:cx="{CX}"><cx:chartData><cx:data id="0"><cx:numDim type="val"><cx:lvl ptCount="2"><cx:pt idx="0">4</cx:pt><cx:pt idx="1">-1</cx:pt></cx:lvl></cx:numDim></cx:data></cx:chartData><cx:chart><cx:plotArea><cx:plotAreaRegion><cx:series layoutId="{kind}"><cx:dataId val="0"/></cx:series></cx:plotAreaRegion></cx:plotArea></cx:chart></cx:chartSpace>"#
    )
}

/// The blank deck with the first slide's shapes replaced by a classic
/// chart, a chart of the newer kind that is drawn, and one of the newer kind
/// that is not (shown as the picture of its alternative).
fn chart_deck() -> Vec<u8> {
    let source = blank::presentation(&NAMES);
    let alternate = format!(
        r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice Requires="cx1">{}</mc:Choice><mc:Fallback><p:pic><p:nvPicPr><p:cNvPr id="4" name="Picture"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="rId91"/></p:blipFill><p:spPr><a:xfrm><a:off x="30000" y="100"/><a:ext cx="4000" cy="3000"/></a:xfrm></p:spPr></p:pic></mc:Fallback></mc:AlternateContent>"#,
        frame(
            4,
            CX,
            &format!(r#"<cx:chart xmlns:cx="{CX}" r:id="rId92"/>"#),
            30000
        )
    );
    let shapes = format!(
        "{}{}{alternate}",
        frame(
            2,
            C,
            &format!(r#"<c:chart xmlns:c="{C}" r:id="rId90"/>"#),
            100
        ),
        frame(
            3,
            CX,
            &format!(r#"<cx:chart xmlns:cx="{CX}" r:id="rId93"/>"#),
            10000
        ),
    );
    let bar = format!(
        r#"<c:chartSpace xmlns:c="{C}"><c:chart><c:plotArea><c:barChart><c:barDir val="col"/><c:ser><c:idx val="0"/><c:val><c:numLit><c:ptCount val="2"/><c:pt idx="0"><c:v>3</c:v></c:pt><c:pt idx="1"><c:v>5</c:v></c:pt></c:numLit></c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>"#
    );
    let rel = |id: &str, kind: &str, target: &str| {
        format!(
            r#"<Relationship Id="{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}" Target="{target}"/>"#
        )
    };
    let more = [
        rel("rId90", "chart", "../charts/chart1.xml"),
        rel("rId91", "image", "../media/chartpic.png"),
        rel("rId92", "chartEx", "../charts/chartEx2.xml"),
        rel("rId93", "chartEx", "../charts/chartEx1.xml"),
    ]
    .concat();
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut all = parts(&source);
    let slide = String::from_utf8(all["ppt/slides/slide1.xml"].clone()).unwrap();
    let start = slide.find("</p:spTree>").unwrap();
    all.insert(
        "ppt/slides/slide1.xml".to_owned(),
        format!("{}{shapes}{}", &slide[..start], &slide[start..]).into_bytes(),
    );
    let rels = String::from_utf8(all["ppt/slides/_rels/slide1.xml.rels"].clone()).unwrap();
    all.insert(
        "ppt/slides/_rels/slide1.xml.rels".to_owned(),
        rels.replace("</Relationships>", &format!("{more}</Relationships>"))
            .into_bytes(),
    );
    all.insert("ppt/charts/chart1.xml".to_owned(), bar.into_bytes());
    all.insert(
        "ppt/charts/chartEx1.xml".to_owned(),
        ex("waterfall").into_bytes(),
    );
    all.insert(
        "ppt/charts/chartEx2.xml".to_owned(),
        ex("regionMap").into_bytes(),
    );
    all.insert(
        "ppt/media/chartpic.png".to_owned(),
        b"\x89PNG\r\n\x1a\npicture".to_vec(),
    );
    for (name, data) in all {
        writer.start_file(name, options).unwrap();
        writer.write_all(&data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn own(deck: &aster_slides::Presentation) -> Vec<usize> {
    deck.slides[0]
        .shapes
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.inherited && matches!(s.role, Role::Chart | Role::Picture))
        .map(|(i, _)| i)
        .collect()
}

#[test]
fn a_chart_on_a_slide_is_saved_as_it_was_and_follows_a_move_or_resize() {
    let source = chart_deck();
    let deck = Pptx.read(source.clone()).unwrap();
    let at = own(&deck);
    assert_eq!(at.len(), 3);
    let roles: Vec<Role> = at.iter().map(|i| deck.slides[0].shapes[*i].role).collect();
    assert_eq!(roles, [Role::Chart, Role::Chart, Role::Picture]);
    // Nothing edited: the same bytes in every part.
    let same = save(source.clone(), &deck).unwrap();
    assert_eq!(parts(&same), parts(&source));
    // Each of them moved and made wider.
    for (k, which) in at.iter().enumerate() {
        let mut edited = deck.clone();
        let before = edited.slides[0].shapes[*which].frame;
        edited.slides[0].shapes[*which].frame.x += 777;
        edited.slides[0].shapes[*which].frame.width += 555;
        let saved = save(source.clone(), &edited).unwrap();
        let xml = text(&saved, "ppt/slides/slide1.xml");
        for name in [
            "ppt/slides/_rels/slide1.xml.rels",
            "ppt/charts/chart1.xml",
            "ppt/charts/chartEx1.xml",
            "ppt/charts/chartEx2.xml",
            "ppt/media/chartpic.png",
        ] {
            assert_eq!(
                saved_part(&saved, name),
                saved_part(&source, name),
                "{name}"
            );
        }
        let back = Pptx.read(saved).unwrap();
        let shapes = own(&back);
        assert_eq!(shapes.len(), 3, "shape {k}: {xml}");
        for (j, index) in shapes.iter().enumerate() {
            let frame = back.slides[0].shapes[*index].frame;
            let was = deck.slides[0].shapes[at[j]].frame;
            if j == k {
                assert_eq!(frame.x, before.x + 777, "shape {k}: {xml}");
                assert_eq!(frame.width, before.width + 555, "shape {k}: {xml}");
            } else {
                assert_eq!(frame, was, "shape {j} moved with {k}: {xml}");
            }
        }
        // The picture is how this program shows the chart of an
        // alternative, so it is the chart (the choice) that moves; the
        // fallback picture, which only a program that does not know the
        // chart reads, keeps the frame it had.
        if k == 2 {
            assert_eq!(xml.matches("x=\"30777\"").count(), 1, "{xml}");
            assert_eq!(xml.matches("x=\"30000\"").count(), 1, "{xml}");
        }
    }
}

fn saved_part(bytes: &[u8], name: &str) -> Vec<u8> {
    parts(bytes)[name].clone()
}
