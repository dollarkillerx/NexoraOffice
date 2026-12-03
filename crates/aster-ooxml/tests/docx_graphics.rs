//! Shapes, groups, canvases, charts and diagrams of Word documents: read
//! into the model to be drawn, and kept as they are in the file.

mod common;
#[path = "common/docx_doc.rs"]
mod docx_doc;

use aster_ooxml::docx_save::save;
use aster_ooxml::{Docx, FormatCodec};
use aster_shapes::{ArrowKind, Cmd, Dash};
use aster_writer::edit::insert_text;
use aster_writer::graphic::{Geometry, Node};
use aster_writer::{Document, Drawing, DrawingContent, Graphic, Inline, Path, Pos};
use docx_doc::{Doc, doc, p};

const WPG: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup";
const WPC: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingCanvas";
const CHART_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
const DGM: &str = "http://schemas.openxmlformats.org/drawingml/2006/diagram";

fn body_of(inner: &str) -> String {
    format!(
        r#"<w:p><w:r><w:t>before</w:t></w:r><w:r><w:drawing><wp:inline><wp:extent cx="2000000" cy="1000000"/><wp:docPr id="1" name="x"/><a:graphic><a:graphicData uri="x">{inner}</a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p><w:p><w:r><w:t>after</w:t></w:r></w:p>"#
    )
}

fn read_inner(inner: &str) -> Document {
    doc(&body_of(inner)).read()
}

fn drawing(d: &Document) -> Drawing {
    p(d, 0)
        .runs
        .iter()
        .find_map(|r| match &r.kind {
            Inline::Drawing(d) => Some((**d).clone()),
            _ => None,
        })
        .expect("a drawing")
}

fn shape(d: &Document) -> aster_writer::graphic::BoxShape {
    match drawing(d).content {
        DrawingContent::Graphic(Graphic::Shape(s)) => (*s).clone(),
        other => panic!("a shape, not {other:?}"),
    }
}

fn wsp(props: &str, style: &str) -> String {
    format!(r#"<wps:wsp><wps:cNvSpPr/><wps:spPr>{props}</wps:spPr>{style}<wps:bodyPr/></wps:wsp>"#)
}

#[test]
fn a_preset_shape_has_geometry_fill_outline_and_arrow() {
    let d = read_inner(&wsp(
        r#"<a:xfrm rot="5400000" flipH="1"><a:off x="0" y="0"/><a:ext cx="2000000" cy="1000000"/></a:xfrm><a:prstGeom prst="roundRect"><a:avLst><a:gd name="adj" fmla="val 30000"/></a:avLst></a:prstGeom><a:solidFill><a:srgbClr val="FF8000"><a:alpha val="50000"/></a:srgbClr></a:solidFill><a:ln w="25400"><a:solidFill><a:schemeClr val="accent2"/></a:solidFill><a:prstDash val="dash"/><a:tailEnd type="triangle" w="lg" len="sm"/></a:ln>"#,
        "",
    ));
    let s = shape(&d);
    assert_eq!(
        s.look.geometry,
        Geometry::Preset {
            name: "roundRect".to_owned(),
            adjust: vec![("adj".to_owned(), 30_000.0)]
        }
    );
    assert_eq!(s.look.fill, Some([255, 128, 0, 128]));
    let line = s.look.line.unwrap();
    assert_eq!(line.width, 2.0);
    assert_eq!(line.color, [0xED, 0x7D, 0x31, 255]);
    assert_eq!(line.dash, Dash::Dash);
    assert_eq!(line.tail.unwrap().kind, ArrowKind::Triangle);
    assert!(line.head.is_none());
    assert_eq!(
        (s.xform.rotation, s.xform.flip_h, s.xform.flip_v),
        (90.0, true, false)
    );
    assert_eq!(drawing(&d).size, (2_000_000, 1_000_000));
}

#[test]
fn the_style_gives_what_the_properties_do_not() {
    let style = r#"<wps:style><a:lnRef idx="2"><a:schemeClr val="accent1"/></a:lnRef><a:fillRef idx="1"><a:schemeClr val="accent2"/></a:fillRef></wps:style>"#;
    let s = shape(&read_inner(&wsp(r#"<a:prstGeom prst="ellipse"/>"#, style)));
    assert_eq!(s.look.fill, Some([0xED, 0x7D, 0x31, 255]));
    let line = s.look.line.unwrap();
    assert_eq!(line.width, 1.0);
    assert_eq!(line.color, [0x44, 0x72, 0xC4, 255]);
    // What the properties say wins; `noFill` is no fill.
    let s = shape(&read_inner(&wsp(
        r#"<a:prstGeom prst="rect"/><a:noFill/><a:ln><a:noFill/></a:ln>"#,
        style,
    )));
    assert_eq!((s.look.fill, s.look.line), (None, None));
    // Index 0 is nothing.
    let none = r#"<wps:style><a:lnRef idx="0"><a:schemeClr val="accent1"/></a:lnRef><a:fillRef idx="0"><a:schemeClr val="accent2"/></a:fillRef></wps:style>"#;
    let s = shape(&read_inner(&wsp(r#"<a:prstGeom prst="rect"/>"#, none)));
    assert_eq!((s.look.fill, s.look.line), (None, None));
}

#[test]
fn gradients_and_pictures_are_flat_colours() {
    let s = shape(&read_inner(&wsp(
        r#"<a:prstGeom prst="rect"/><a:gradFill><a:gsLst><a:gs pos="0"><a:srgbClr val="102030"/></a:gs><a:gs pos="100000"><a:srgbClr val="FFFFFF"/></a:gs></a:gsLst></a:gradFill>"#,
        "",
    )));
    assert_eq!(s.look.fill, Some([0x10, 0x20, 0x30, 255]));
    let s = shape(&read_inner(&wsp(
        r#"<a:prstGeom prst="rect"/><a:blipFill><a:blip r:embed="rId9"/></a:blipFill>"#,
        "",
    )));
    assert!(s.look.fill.is_some());
}

#[test]
fn custom_geometry_is_read_with_arcs_as_curves() {
    let geometry = r#"<a:custGeom><a:pathLst><a:path w="100" h="50"><a:moveTo><a:pt x="0" y="0"/></a:moveTo><a:lnTo><a:pt x="100" y="0"/></a:lnTo><a:arcTo wR="50" hR="25" stAng="0" swAng="5400000"/><a:quadBezTo><a:pt x="0" y="50"/><a:pt x="0" y="25"/></a:quadBezTo><a:close/></a:path><a:path w="10" h="10" fill="none" stroke="0"><a:moveTo><a:pt x="1" y="1"/></a:moveTo></a:path></a:pathLst></a:custGeom>"#;
    let s = shape(&read_inner(&wsp(geometry, "")));
    let Geometry::Custom(paths) = &s.look.geometry else {
        panic!("custom")
    };
    assert_eq!(paths.len(), 2);
    assert_eq!((paths[0].w, paths[0].h), (100.0, 50.0));
    assert!(matches!(paths[0].cmds[0], Cmd::Move((0.0, 0.0))));
    assert!(matches!(paths[0].cmds[2], Cmd::Cubic(..)));
    assert!(matches!(paths[0].cmds.last(), Some(Cmd::Close)));
    assert!(!paths[1].fill && !paths[1].stroke);
    // A coordinate that is a guide name is not read: the placeholder, as
    // before.
    let named = r#"<a:custGeom><a:pathLst><a:path><a:moveTo><a:pt x="l" y="t"/></a:moveTo></a:path></a:pathLst></a:custGeom>"#;
    let d = read_inner(&wsp(named, ""));
    assert_eq!(
        drawing(&d).content,
        DrawingContent::Other("shape".to_owned())
    );
}

#[test]
fn an_unknown_preset_keeps_its_name_for_the_frame() {
    let s = shape(&read_inner(&wsp(
        r#"<a:prstGeom prst="cloudCallout"/><a:solidFill><a:srgbClr val="00FF00"/></a:solidFill>"#,
        "",
    )));
    assert!(matches!(&s.look.geometry, Geometry::Preset { name, .. } if name == "cloudCallout"));
    assert_eq!(s.look.fill, Some([0, 255, 0, 255]));
}

fn group_xml(inner: &str) -> String {
    format!(
        r#"<wpg:wgp xmlns:wpg="{WPG}"><wpg:cNvGrpSpPr/><wpg:grpSpPr><a:xfrm rot="2700000"><a:off x="0" y="0"/><a:ext cx="2000000" cy="1000000"/><a:chOff x="100" y="200"/><a:chExt cx="4000" cy="2000"/></a:xfrm></wpg:grpSpPr>{inner}</wpg:wgp>"#
    )
}

fn child_wsp(x: i64, y: i64, text: &str) -> String {
    let txbx = if text.is_empty() {
        String::new()
    } else {
        format!(
            r#"<wps:txbx><w:txbxContent><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:txbxContent></wps:txbx>"#
        )
    };
    format!(
        r#"<wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="1000" cy="500"/></a:xfrm><a:prstGeom prst="rect"/><a:solidFill><a:srgbClr val="112233"/></a:solidFill></wps:spPr>{txbx}<wps:bodyPr anchor="ctr"/></wps:wsp>"#
    )
}

fn group_of(d: &Document) -> (aster_writer::graphic::Group, aster_writer::graphic::Xform) {
    match drawing(d).content {
        DrawingContent::Graphic(Graphic::Group { group, xform }) => ((*group).clone(), xform),
        other => panic!("a group, not {other:?}"),
    }
}

#[test]
fn a_group_has_child_space_children_and_nested_groups() {
    let nested = format!(
        r#"<wpg:grpSp><wpg:cNvGrpSpPr/><wpg:grpSpPr><a:xfrm><a:off x="2000" y="1000"/><a:ext cx="1000" cy="500"/><a:chOff x="0" y="0"/><a:chExt cx="10" cy="10"/></a:xfrm></wpg:grpSpPr>{}</wpg:grpSp>"#,
        child_wsp(1, 1, "")
    );
    // In an alternative content, as Word writes shapes in groups.
    let alternative = format!(
        r#"<mc:AlternateContent><mc:Choice Requires="wps">{}</mc:Choice><mc:Fallback/></mc:AlternateContent>"#,
        child_wsp(300, 300, "")
    );
    let inner = format!("{}{alternative}{nested}", child_wsp(100, 200, "Inside"));
    let (group, xform) = group_of(&read_inner(&group_xml(&inner)));
    assert_eq!(xform.rotation, 45.0);
    assert_eq!(
        (group.child_off, group.child_ext),
        ((100, 200), (4000, 2000))
    );
    assert_eq!(group.children.len(), 3);
    assert_eq!(group.count(), 4);
    let first = &group.children[0];
    assert_eq!(
        (first.frame.x, first.frame.y, first.frame.w),
        (100, 200, 1000)
    );
    let Node::Shape { text, look } = &first.node else {
        panic!("a shape")
    };
    assert_eq!(look.fill, Some([0x11, 0x22, 0x33, 255]));
    let text = text.as_ref().unwrap();
    assert_eq!(text.blocks[0].as_paragraph().unwrap().text(), "Inside");
    assert_eq!(text.anchor, aster_writer::graphic::TextAnchor::Middle);
    assert!(matches!(group.children[2].node, Node::Group(_)));
}

#[test]
fn text_of_a_group_is_not_in_the_text_of_the_document() {
    let d = read_inner(&group_xml(&child_wsp(100, 200, "Hidden")));
    assert_eq!(d.plain_text().replace('\u{FFFC}', "|"), "before|\nafter");
}

#[test]
fn a_canvas_is_a_group_of_its_own_size() {
    let canvas = format!(
        r#"<wpc:wpc xmlns:wpc="{WPC}"><wpc:bg><a:solidFill><a:srgbClr val="EEEEEE"/></a:solidFill></wpc:bg><wpc:whole><a:ln w="9525"><a:solidFill><a:srgbClr val="000000"/></a:solidFill></a:ln></wpc:whole>{}</wpc:wpc>"#,
        child_wsp(10, 20, "")
    );
    let (group, _) = group_of(&read_inner(&canvas));
    assert_eq!(group.child_off, (0, 0));
    assert_eq!(group.child_ext, (2_000_000, 1_000_000));
    // The background, the outline and the shape.
    assert_eq!(group.children.len(), 3);
}

fn chart_part(kind: &str) -> String {
    format!(
        r#"<c:chartSpace xmlns:c="{CHART_NS}" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:chart><c:plotArea><c:{kind}><c:barDir val="col"/><c:grouping val="clustered"/><c:ser><c:idx val="0"/><c:order val="0"/><c:tx><c:strRef><c:f>Sheet1!$B$1</c:f><c:strCache><c:ptCount val="1"/><c:pt idx="0"><c:v>S</c:v></c:pt></c:strCache></c:strRef></c:tx><c:cat><c:strRef><c:f>Sheet1!$A$2:$A$3</c:f><c:strCache><c:ptCount val="2"/><c:pt idx="0"><c:v>a</c:v></c:pt><c:pt idx="1"><c:v>b</c:v></c:pt></c:strCache></c:strRef></c:cat><c:val><c:numRef><c:f>Sheet1!$B$2:$B$3</c:f><c:numCache><c:ptCount val="2"/><c:pt idx="0"><c:v>3</c:v></c:pt><c:pt idx="1"><c:v>5</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser><c:axId val="1"/><c:axId val="2"/></c:{kind}><c:catAx><c:axId val="1"/><c:crossAx val="2"/></c:catAx><c:valAx><c:axId val="2"/><c:crossAx val="1"/></c:valAx></c:plotArea></c:chart></c:chartSpace>"#
    )
}

fn chart_doc(inner: &str, part: &str) -> Doc {
    let mut d = doc(&body_of(inner)).rel("rIdChart", "chart", "charts/chart1.xml");
    d.parts
        .push(("word/charts/chart1.xml".to_owned(), part.to_owned()));
    d
}

fn chart_ref() -> String {
    format!(r#"<c:chart xmlns:c="{CHART_NS}" r:id="rIdChart"/>"#)
}

#[test]
fn a_chart_is_read_with_the_values_its_part_saved() {
    let d = chart_doc(&chart_ref(), &chart_part("barChart")).read();
    let DrawingContent::Graphic(Graphic::Chart(chart)) = drawing(&d).content else {
        panic!("a chart")
    };
    assert_eq!(chart.plots.len(), 1);
    let series = &chart.plots[0].series[0];
    assert_eq!(series.values.as_ref().unwrap().cached.len(), 2);
}

#[test]
fn charts_that_are_not_drawn_stay_placeholders() {
    // A kind the chart code does not draw: no plot is left.
    let radar = format!(
        r#"<c:chartSpace xmlns:c="{CHART_NS}"><c:chart><c:plotArea><c:radarChart/></c:plotArea></c:chart></c:chartSpace>"#
    );
    let d = chart_doc(&chart_ref(), &radar).read();
    assert_eq!(
        drawing(&d).content,
        DrawingContent::Other("chart".to_owned())
    );
    // A part that is not there.
    let d = doc(&body_of(&chart_ref())).read();
    assert_eq!(
        drawing(&d).content,
        DrawingContent::Other("chart".to_owned())
    );
    // The newer chart kinds.
    let ex = r#"<cx:chart xmlns:cx="http://schemas.microsoft.com/office/drawing/2014/chartex" r:id="rIdChart"/>"#;
    let part = r#"<cx:chartSpace xmlns:cx="http://schemas.microsoft.com/office/drawing/2014/chartex"><cx:chart><cx:plotArea/></cx:chart></cx:chartSpace>"#;
    let d = chart_doc(ex, part).read();
    assert_eq!(
        drawing(&d).content,
        DrawingContent::Other("chart".to_owned())
    );
}

fn diagram_ref() -> String {
    format!(
        r#"<dgm:relIds xmlns:dgm="{DGM}" r:dm="rIdDm" r:lo="rIdLo" r:qs="rIdQs" r:cs="rIdCs"/>"#
    )
}

const DSP: &str = "http://schemas.microsoft.com/office/drawing/2008/diagram";

fn diagram_doc(with_drawing: bool) -> Doc {
    let mut d = doc(&body_of(&diagram_ref())).rel("rIdDm", "diagramData", "diagrams/data1.xml");
    let data = format!(
        r#"<dgm:dataModel xmlns:dgm="{DGM}"><dgm:extLst><a:ext uri="x"><dsp:dataModelExt xmlns:dsp="{DSP}" relId="rIdDraw" minVer="x"/></a:ext></dgm:extLst></dgm:dataModel>"#
    );
    d.parts.push(("word/diagrams/data1.xml".to_owned(), data));
    if with_drawing {
        d = d.rel("rIdDraw", "diagramDrawing", "diagrams/drawing1.xml");
        let drawing = format!(
            r#"<dsp:drawing xmlns:dsp="{DSP}"><dsp:spTree><dsp:nvGrpSpPr/><dsp:grpSpPr/><dsp:sp modelId="1"><dsp:nvSpPr/><dsp:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1000000" cy="500000"/></a:xfrm><a:prstGeom prst="roundRect"/><a:solidFill><a:srgbClr val="4472C4"/></a:solidFill></dsp:spPr><dsp:style><a:lnRef idx="0"/><a:fillRef idx="0"/><a:fontRef idx="minor"><a:schemeClr val="lt1"/></a:fontRef></dsp:style><dsp:txBody><a:bodyPr anchor="ctr"/><a:p><a:pPr algn="ctr"/><a:r><a:rPr sz="2000" b="1"/><a:t>Step</a:t></a:r></a:p></dsp:txBody><dsp:txXfrm><a:off x="10000" y="10000"/><a:ext cx="900000" cy="400000"/></dsp:txXfrm></dsp:sp></dsp:spTree></dsp:drawing>"#
        );
        d.parts
            .push(("word/diagrams/drawing1.xml".to_owned(), drawing));
    }
    d
}

#[test]
fn a_diagram_is_drawn_from_its_drawing_part_or_stays_a_placeholder() {
    let d = diagram_doc(true).read();
    let (group, _) = group_of(&d);
    // No `a:xfrm` on the tree: the child space is the frame's.
    assert_eq!(group.child_ext, (2_000_000, 1_000_000));
    let Node::Shape { look, text } = &group.children[0].node else {
        panic!("a shape")
    };
    assert_eq!(look.fill, Some([0x44, 0x72, 0xC4, 255]));
    let text = text.as_ref().unwrap();
    assert!(text.frame.is_some());
    let para = text.blocks[0].as_paragraph().unwrap();
    assert_eq!(para.text(), "Step");
    assert!(para.runs[0].look.bold && para.runs[0].look.size == 20.0);
    // White text from the style's font colour.
    assert_eq!(para.runs[0].look.color, Some([255, 255, 255, 255]));
    let d = diagram_doc(false).read();
    assert_eq!(
        drawing(&d).content,
        DrawingContent::Other("diagram".to_owned())
    );
}

#[test]
fn a_text_box_keeps_its_plain_look_unless_the_file_says_more() {
    let text =
        r#"<wps:txbx><w:txbxContent><w:p><w:r><w:t>t</w:t></w:r></w:p></w:txbxContent></wps:txbx>"#;
    let boxed = |props: &str| {
        let d = read_inner(&format!(
            r#"<wps:wsp><wps:spPr>{props}</wps:spPr>{text}<wps:bodyPr/></wps:wsp>"#
        ));
        match drawing(&d).content {
            DrawingContent::TextBox(b) => b,
            other => panic!("a text box, not {other:?}"),
        }
    };
    let plain = boxed(
        r#"<a:prstGeom prst="rect"/><a:ln w="9525"><a:solidFill><a:srgbClr val="000000"/></a:solidFill></a:ln>"#,
    );
    assert!(plain.shape.is_none());
    let round = boxed(
        r#"<a:prstGeom prst="roundRect"/><a:solidFill><a:srgbClr val="FFFF00"/></a:solidFill>"#,
    );
    let look = round.shape.expect("a shape of its own").look.clone();
    assert!(matches!(&look.geometry, Geometry::Preset { name, .. } if name == "roundRect"));
    assert_eq!(round.fill, Some([255, 255, 0, 255]));
    let dashed = boxed(
        r#"<a:prstGeom prst="rect"/><a:ln w="9525"><a:solidFill><a:srgbClr val="000000"/></a:solidFill><a:prstDash val="sysDot"/></a:ln>"#,
    );
    assert_eq!(
        dashed
            .shape
            .as_ref()
            .unwrap()
            .look
            .line
            .as_ref()
            .unwrap()
            .dash,
        Dash::SysDot
    );
}

/// Every kind of graphic in one document.
fn everything() -> Vec<u8> {
    let mut body = String::new();
    for inner in [
        wsp(
            r#"<a:prstGeom prst="star5"/><a:solidFill><a:srgbClr val="FFCC00"/></a:solidFill>"#,
            "",
        ),
        group_xml(&child_wsp(100, 200, "Grouped")),
        chart_ref(),
        diagram_ref(),
    ] {
        body.push_str(&format!(
            r#"<w:p><w:r><w:drawing><wp:inline><wp:extent cx="2000000" cy="1000000"/><wp:docPr id="1" name="x"/><a:graphic><a:graphicData uri="x">{inner}</a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#
        ));
    }
    body.push_str("<w:p><w:r><w:t>last</w:t></w:r></w:p>");
    let mut d = diagram_doc(true);
    d.body = body;
    d = d.rel("rIdChart", "chart", "charts/chart1.xml");
    d.parts
        .push(("word/charts/chart1.xml".to_owned(), chart_part("barChart")));
    d.bytes()
}

#[test]
fn every_kind_is_drawn_and_saves_as_it_was() {
    let source = everything();
    let document = Docx.read(source.clone()).unwrap();
    let kinds: Vec<&str> = (0..4)
        .map(|i| match drawing_in(&document, i).content {
            DrawingContent::Graphic(Graphic::Shape(_)) => "shape",
            DrawingContent::Graphic(Graphic::Group { .. }) => "group",
            DrawingContent::Graphic(Graphic::Chart(_)) => "chart",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["shape", "group", "chart", "group"]);
    // Nothing edited: the same bytes.
    assert_eq!(save(source.clone(), &document).unwrap(), source);
}

fn drawing_in(d: &Document, para: usize) -> Drawing {
    p(d, para)
        .runs
        .iter()
        .find_map(|r| match &r.kind {
            Inline::Drawing(d) => Some((**d).clone()),
            _ => None,
        })
        .expect("a drawing")
}

#[test]
fn editing_text_elsewhere_leaves_the_graphics_alone() {
    let source = everything();
    let mut document = Docx.read(source.clone()).unwrap();
    insert_text(&mut document, &Pos::new(Path::body(4), 0), "typed ", None);
    let saved = save(source.clone(), &document).unwrap();
    let main = |bytes: &[u8]| {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut archive.by_name("word/document.xml").unwrap(), &mut xml)
            .unwrap();
        xml
    };
    let (before, after) = (main(&source), main(&saved));
    assert!(after.contains("typed last"), "{after}");
    // Every drawing is still there, byte for byte.
    let mut at = 0;
    while let Some(start) = before[at..].find("<w:drawing>") {
        let start = at + start;
        let end = start + before[start..].find("</w:drawing>").unwrap() + "</w:drawing>".len();
        assert!(after.contains(&before[start..end]));
        at = end;
    }
    // And the file reads again as it did.
    let again = Docx.read(saved).unwrap();
    assert!(matches!(
        drawing_in(&again, 2).content,
        DrawingContent::Graphic(Graphic::Chart(_))
    ));
    // Compared by content, the byte ranges of the text in shapes aside.
    assert!(aster_writer::edit::same_content(&document, &again));
}

#[test]
fn a_hostile_group_does_not_hang_or_panic() {
    // Deeply nested groups and a very large number of children.
    let mut inner = child_wsp(1, 1, "");
    for _ in 0..60 {
        inner = format!(
            r#"<wpg:grpSp><wpg:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="10" cy="10"/><a:chOff x="0" y="0"/><a:chExt cx="10" cy="10"/></a:xfrm></wpg:grpSpPr>{inner}</wpg:grpSp>"#
        );
    }
    let (group, _) = group_of(&read_inner(&group_xml(&inner)));
    fn depth(g: &aster_writer::graphic::Group) -> usize {
        g.children
            .iter()
            .map(|c| match &c.node {
                Node::Group(g) => 1 + depth(g),
                _ => 0,
            })
            .max()
            .unwrap_or(0)
    }
    assert!(depth(&group) < aster_writer::graphic::MAX_GROUP_DEPTH);
    let many: String = (0..2_500).map(|i| child_wsp(i, i, "")).collect();
    let (group, _) = group_of(&read_inner(&group_xml(&many)));
    assert_eq!(group.count(), aster_writer::graphic::MAX_CHILDREN);
    // Huge and negative numbers are held in range.
    let odd = wsp(
        r#"<a:xfrm><a:off x="-99999999999" y="0"/><a:ext cx="99999999999999" cy="-5"/></a:xfrm><a:prstGeom prst="rect"/><a:ln w="999999999999"><a:solidFill><a:srgbClr val="000000"/></a:solidFill></a:ln>"#,
        "",
    );
    let s = shape(&read_inner(&odd));
    assert!(s.look.line.unwrap().width <= 1_000.0);
}

// --- shapes in tracked content ----------------------------------------------

const SHAPE_RUN: &str = r#"<w:r><w:drawing><wp:inline><wp:extent cx="2000000" cy="1000000"/><wp:docPr id="1" name="x"/><a:graphic><a:graphicData uri="x"><wps:wsp><wps:cNvSpPr/><wps:spPr><a:prstGeom prst="ellipse"/></wps:spPr><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#;

fn has_shape(d: &Document) -> bool {
    d.paragraphs().iter().any(|(_, p)| {
        p.runs.iter().any(|r| {
            matches!(&r.kind, Inline::Drawing(d) if matches!(d.content, DrawingContent::Graphic(_)))
        })
    })
}

fn saved_xml(source: &[u8], d: &Document) -> String {
    use std::io::Read;
    let out = save(source.to_vec(), d).expect("saves");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(out)).unwrap();
    let mut text = String::new();
    archive
        .by_name("word/document.xml")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

#[test]
fn a_shape_in_a_tracked_insertion_goes_on_reject_and_stays_on_accept() {
    let who = r#"w:id="5" w:author="Ann" w:date="2024-05-01T09:30:00Z""#;
    let body = format!(
        r#"<w:p><w:r><w:t>keep </w:t></w:r><w:ins {who}>{SHAPE_RUN}</w:ins></w:p><w:p><w:r><w:t>end</w:t></w:r></w:p>"#
    );
    let source = doc(&body).bytes();
    let d = doc(&body).read();
    assert!(has_shape(&d) && d.has_changes());
    // Saved without edits: the same bytes.
    assert_eq!(save(source.clone(), &d).unwrap(), source);
    let mut accepted = d.clone();
    aster_writer::edit::accept_all(&mut accepted);
    assert!(has_shape(&accepted) && !accepted.has_changes());
    let xml = saved_xml(&source, &accepted);
    assert_eq!(xml.matches("<wps:wsp>").count(), 1, "{xml}");
    assert!(!xml.contains("<w:ins "), "{xml}");
    let back = read_saved(&source, &accepted);
    assert!(has_shape(&back));
    let mut rejected = d.clone();
    aster_writer::edit::reject_all(&mut rejected);
    assert!(!has_shape(&rejected) && !rejected.has_changes());
    let xml = saved_xml(&source, &rejected);
    assert!(
        !xml.contains("wps:wsp") && !xml.contains("<w:ins "),
        "{xml}"
    );
    assert!(!has_shape(&read_saved(&source, &rejected)));
}

fn read_saved(source: &[u8], d: &Document) -> Document {
    Docx.read(save(source.to_vec(), d).unwrap()).unwrap()
}

#[test]
fn a_shape_in_a_tracked_deletion_is_kept_in_the_file_until_accept() {
    let who = r#"w:id="5" w:author="Ann" w:date="2024-05-01T09:30:00Z""#;
    let body = format!(
        r#"<w:p><w:r><w:t>keep </w:t></w:r><w:del {who}>{SHAPE_RUN}</w:del></w:p><w:p><w:r><w:t>end</w:t></w:r></w:p>"#
    );
    let source = doc(&body).bytes();
    let d = doc(&body).read();
    assert!(d.has_changes());
    assert_eq!(save(source.clone(), &d).unwrap(), source);
    // Accepting the deletion takes the shape out of the file.
    let mut accepted = d.clone();
    aster_writer::edit::accept_all(&mut accepted);
    assert!(!accepted.has_changes());
    let xml = saved_xml(&source, &accepted);
    assert!(
        !xml.contains("wps:wsp") && !xml.contains("<w:del "),
        "{xml}"
    );
    // Rejecting brings it back, as the same bytes.
    let mut rejected = d.clone();
    aster_writer::edit::reject_all(&mut rejected);
    assert!(!rejected.has_changes());
    let xml = saved_xml(&source, &rejected);
    assert_eq!(
        xml.matches("<wps:wsp>").count(),
        1,
        "the shape was lost: {xml}"
    );
    assert!(!xml.contains("<w:del "), "{xml}");
    assert!(has_shape(&read_saved(&source, &rejected)));
}

#[test]
fn deleting_a_shape_while_tracking_is_a_tracked_deletion_that_reject_undoes() {
    let body = format!(
        r#"<w:p><w:r><w:t>keep </w:t></w:r>{SHAPE_RUN}</w:p><w:p><w:r><w:t>end</w:t></w:r></w:p>"#
    );
    let source = doc(&body).bytes();
    let mut d = doc(&body).read();
    let who = aster_writer::Reviewer::new("Ann", Some("2024-05-01T09:30:00Z"));
    let host = Path::body(0);
    let object = aster_writer::OBJECT.len();
    aster_writer::edit::record::delete(
        &mut d,
        Some(&who),
        &Pos::new(host.clone(), 4),
        &Pos::new(host, 4 + object),
    );
    assert!(d.has_changes());
    let xml = saved_xml(&source, &d);
    assert_eq!(xml.matches("<w:del ").count(), 1, "{xml}");
    assert_eq!(xml.matches("<wps:wsp>").count(), 1, "{xml}");
    let out = save(source.clone(), &d).unwrap();
    let back = Docx.read(out.clone()).unwrap();
    assert!(back.has_changes());
    let mut rejected = back.clone();
    aster_writer::edit::reject_all(&mut rejected);
    assert!(has_shape(&rejected));
    assert_eq!(saved_xml(&out, &rejected).matches("<wps:wsp>").count(), 1);
    let mut accepted = back;
    aster_writer::edit::accept_all(&mut accepted);
    assert!(!has_shape(&accepted));
    assert!(!saved_xml(&out, &accepted).contains("wps:wsp"));
}

#[test]
fn a_shape_in_a_deleted_cell_and_in_a_removed_header_goes_cleanly_and_comes_back_on_reject() {
    // A shape in a cell of a column that is deleted while tracking.
    let cell = |inner: &str| format!("<w:tc><w:p>{inner}</w:p></w:tc>");
    let body = format!(
        "<w:tbl><w:tblGrid><w:gridCol w:w=\"1000\"/><w:gridCol w:w=\"1000\"/></w:tblGrid><w:tr>{}{}</w:tr></w:tbl><w:p><w:r><w:t>end</w:t></w:r></w:p>",
        cell("<w:r><w:t>a</w:t></w:r>"),
        cell(SHAPE_RUN)
    );
    let source = doc(&body).bytes();
    let mut d = doc(&body).read();
    assert!(has_shape(&d));
    let who = aster_writer::Reviewer::new("Ann", Some("2024-05-01T09:30:00Z"));
    let at = Pos::new(Path::body(0).cell_block(0, 1, 0), 0);
    aster_writer::edit::record::delete_columns(&mut d, Some(&who), &at, &at);
    // The shape is in the deletion now, not a run of its own.
    assert!(d.has_changes() && !has_shape(&d));
    let out = save(source.clone(), &d).unwrap();
    assert_eq!(saved_xml(&source, &d).matches("<wps:wsp>").count(), 1);
    let back = Docx.read(out.clone()).unwrap();
    assert!(back.has_changes());
    let mut rejected = back.clone();
    aster_writer::edit::reject_all(&mut rejected);
    assert!(has_shape(&rejected));
    assert_eq!(saved_xml(&out, &rejected).matches("<wps:wsp>").count(), 1);
    let mut accepted = back;
    aster_writer::edit::accept_all(&mut accepted);
    assert!(!has_shape(&accepted));
    let xml = saved_xml(&out, &accepted);
    assert!(
        !xml.contains("wps:wsp") && !xml.contains("cellDel"),
        "{xml}"
    );

    // A header with a shape in it goes with `remove_marginal`.
    let first = r#"<w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="rIdH"/><w:pgSz w:w="11906" w:h="16838"/></w:sectPr></w:pPr><w:r><w:t>a</w:t></w:r></w:p>"#;
    let source = doc(&format!("{first}<w:p><w:r><w:t>b</w:t></w:r></w:p>"))
        .marginal(
            "rIdH",
            "header",
            "header1.xml",
            &format!("<w:p>{SHAPE_RUN}</w:p>"),
        )
        .bytes();
    let mut d = Docx.read(source.clone()).unwrap();
    assert!(aster_writer::edit::can_remove_marginal(
        &d,
        0,
        aster_writer::MarginalKind::Header,
        aster_writer::MarginalSlot::Default
    ));
    assert!(aster_writer::edit::remove_marginal(
        &mut d,
        0,
        aster_writer::MarginalKind::Header,
        aster_writer::MarginalSlot::Default
    ));
    let out = save(source, &d).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(out.clone())).unwrap();
    assert!(archive.by_name("word/header1.xml").is_err());
    assert!(Docx.read(out).is_ok());
}

#[test]
fn a_shape_is_resized_and_the_saver_writes_only_the_size() {
    let body = format!(r#"<w:p><w:r><w:t>keep </w:t></w:r>{SHAPE_RUN}</w:p>"#);
    let source = doc(&body).bytes();
    let mut d = doc(&body).read();
    let at = Pos::new(Path::body(0), 4);
    let before = aster_writer::edit::drawing_at(&d, &at).unwrap().clone();
    assert!(aster_writer::edit::drawing_editable(&before));
    aster_writer::edit::resize_drawing(&mut d, &at, (1_000_000, 500_000));
    assert_ne!(aster_writer::edit::drawing_at(&d, &at).unwrap(), &before);
    let saved = saved_xml(&source, &d);
    assert!(
        saved.contains(r#"<wp:extent cx="1000000" cy="500000"/>"#),
        "{saved}"
    );
    assert!(saved.contains(r#"<a:prstGeom prst="ellipse"/>"#));
}

#[test]
fn the_font_colour_of_the_shape_style_is_the_default_colour_of_its_text() {
    let font = |scheme: &str| {
        format!(
            r#"<wps:style><a:fontRef idx="minor"><a:schemeClr val="{scheme}"/></a:fontRef></wps:style>"#
        )
    };
    // A shape without text.
    let s = shape(&read_inner(&wsp(
        r#"<a:prstGeom prst="triangle"/>"#,
        &font("lt1"),
    )));
    assert_eq!(s.text_color, Some([255, 255, 255, 255]));
    // Black is automatic: nothing is kept.
    let s = shape(&read_inner(&wsp(
        r#"<a:prstGeom prst="triangle"/>"#,
        &font("dk1"),
    )));
    assert_eq!(s.text_color, None);
    // A plain rectangle with text keeps its plain look unless the style
    // gives its text a colour.
    let text =
        r#"<wps:txbx><w:txbxContent><w:p><w:r><w:t>t</w:t></w:r></w:p></w:txbxContent></wps:txbx>"#;
    let boxed = |style: &str| {
        let d = read_inner(&format!(
            r#"<wps:wsp><wps:spPr><a:prstGeom prst="rect"/></wps:spPr>{style}{text}<wps:bodyPr/></wps:wsp>"#
        ));
        match drawing(&d).content {
            DrawingContent::TextBox(b) => b,
            other => panic!("a text box, not {other:?}"),
        }
    };
    assert!(boxed(&font("dk1")).shape.is_none());
    let white = boxed(&font("lt1"));
    assert_eq!(
        white.shape.expect("kept for its text colour").text_color,
        Some([255, 255, 255, 255])
    );
}
