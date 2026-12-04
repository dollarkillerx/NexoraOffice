mod common;

use aster_ooxml::{ErrorKind, FormatCodec, Pptx};
use aster_slides::{Align, Anchor, Frame, Geometry, Role};
use common::{CONTENT_TYPES_HEAD, package, rels, root_rels};

const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;

fn content_types() -> String {
    format!(
        r#"{CONTENT_TYPES_HEAD}<Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/></Types>"#
    )
}

fn master() -> String {
    format!(
        r#"<p:sldMaster {NS}><p:cSld><p:spTree>
  <p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>
  <p:sp><p:nvSpPr><p:cNvPr id="2" name="Title"/><p:cNvSpPr/><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr>
    <p:spPr><a:xfrm><a:off x="100" y="100"/><a:ext cx="9000" cy="1000"/></a:xfrm></p:spPr>
    <p:txBody><a:bodyPr anchor="ctr"/><a:lstStyle/><a:p><a:r><a:t>Master title</a:t></a:r></a:p></p:txBody></p:sp>
  <p:sp><p:nvSpPr><p:cNvPr id="3" name="Body"/><p:cNvSpPr/><p:nvPr><p:ph type="body" idx="1"/></p:nvPr></p:nvSpPr>
    <p:spPr><a:xfrm><a:off x="100" y="1200"/><a:ext cx="9000" cy="5000"/></a:xfrm></p:spPr>
    <p:txBody><a:bodyPr lIns="0"/><a:lstStyle/><a:p><a:r><a:t>Body</a:t></a:r></a:p></p:txBody></p:sp>
  <p:sp><p:nvSpPr><p:cNvPr id="4" name="Logo"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>
    <p:spPr><a:xfrm><a:off x="8000" y="6000"/><a:ext cx="500" cy="300"/></a:xfrm><a:prstGeom prst="rect"/></p:spPr>
    <p:style><a:lnRef idx="1"/><a:fillRef idx="1"/></p:style></p:sp>
</p:spTree></p:cSld>
<p:txStyles>
  <p:titleStyle><a:lvl1pPr algn="ctr"><a:defRPr sz="4400" b="1"/></a:lvl1pPr></p:titleStyle>
  <p:bodyStyle>
    <a:lvl1pPr marL="228600" indent="-228600"><a:buChar char="•"/><a:defRPr sz="2800"/></a:lvl1pPr>
    <a:lvl2pPr marL="685800"><a:buChar char="–"/><a:defRPr sz="2400"/></a:lvl2pPr>
  </p:bodyStyle>
  <p:otherStyle><a:lvl1pPr><a:defRPr sz="1800"/></a:lvl1pPr></p:otherStyle>
</p:txStyles></p:sldMaster>"#
    )
}

fn layout() -> String {
    format!(
        r#"<p:sldLayout {NS}><p:cSld><p:spTree>
  <p:sp><p:nvSpPr><p:cNvPr id="2" name="Title"/><p:cNvSpPr/><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr>
    <p:spPr><a:xfrm><a:off x="200" y="300"/><a:ext cx="8000" cy="900"/></a:xfrm></p:spPr></p:sp>
  <p:sp><p:nvSpPr><p:cNvPr id="3" name="Content"/><p:cNvSpPr/><p:nvPr><p:ph idx="1"/></p:nvPr></p:nvSpPr>
    <p:spPr/><p:txBody><a:bodyPr/><a:lstStyle><a:lvl2pPr><a:defRPr sz="2000"/></a:lvl2pPr></a:lstStyle><a:p/></p:txBody></p:sp>
  <p:cxnSp><p:nvCxnSpPr><p:cNvPr id="4" name="Rule"/><p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr>
    <p:spPr><a:xfrm><a:off x="0" y="1250"/><a:ext cx="12000" cy="0"/></a:xfrm><a:prstGeom prst="line"/><a:ln><a:solidFill/></a:ln></p:spPr></p:cxnSp>
</p:spTree></p:cSld></p:sldLayout>"#
    )
}

fn slide_one() -> String {
    format!(
        r#"<p:sld {NS}><p:cSld><p:spTree>
  <p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>
  <p:sp><p:nvSpPr><p:cNvPr id="2" name="Title 1"/><p:cNvSpPr/><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:spPr/>
    <p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="zh-CN"/><a:t>第三季度报告</a:t></a:r></a:p></p:txBody></p:sp>
  <p:sp><p:nvSpPr><p:cNvPr id="3" name="Content 2"/><p:cNvSpPr/><p:nvPr><p:ph idx="1"/></p:nvPr></p:nvSpPr><p:spPr/>
    <p:txBody><a:bodyPr><a:normAutofit fontScale="85000"/></a:bodyPr><a:lstStyle/>
      <a:p><a:r><a:t>売上は前年比 120%</a:t></a:r></a:p>
      <a:p><a:pPr lvl="1"/><a:r><a:t>東日本</a:t></a:r><a:br/><a:r><a:rPr i="1"/><a:t>西日本</a:t></a:r></a:p>
      <a:p><a:pPr><a:buNone/></a:pPr><a:r><a:rPr sz="1200" u="sng"/><a:t>注：概算</a:t></a:r></a:p>
      <a:p><a:endParaRPr sz="900"/></a:p>
      <a:p><a:pPr algn="r"><a:buAutoNum type="arabicPeriod"/></a:pPr><a:r><a:t>一</a:t></a:r></a:p>
      <a:p><a:pPr><a:buAutoNum type="arabicPeriod"/></a:pPr><a:r><a:t>二</a:t></a:r></a:p>
    </p:txBody></p:sp>
  <p:sp><p:nvSpPr><p:cNvPr id="4" name="TextBox"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr>
    <p:spPr><a:xfrm rot="5400000" flipH="1"><a:off x="10" y="20"/><a:ext cx="300" cy="400"/></a:xfrm><a:prstGeom prst="rect"/></p:spPr>
    <p:txBody><a:bodyPr wrap="none" lIns="1" tIns="2" rIns="3" bIns="4" anchor="b"/><a:p><a:r><a:rPr sz="2000" b="1"/><a:t>A &amp; B</a:t></a:r><a:fld type="slidenum"><a:t>1</a:t></a:fld></a:p></p:txBody></p:sp>
  <p:grpSp><p:nvGrpSpPr><p:cNvPr id="5" name="Group"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>
    <p:grpSpPr><a:xfrm><a:off x="1000" y="2000"/><a:ext cx="2000" cy="1000"/><a:chOff x="0" y="0"/><a:chExt cx="1000" cy="1000"/></a:xfrm></p:grpSpPr>
    <p:sp><p:nvSpPr><p:cNvPr id="6" name="Oval"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>
      <p:spPr><a:xfrm><a:off x="500" y="500"/><a:ext cx="100" cy="200"/></a:xfrm><a:prstGeom prst="ellipse"/></p:spPr>
      <p:style><a:lnRef idx="2"/></p:style></p:sp>
    <p:grpSp><p:nvGrpSpPr><p:cNvPr id="7" name="Inner"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>
      <p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="100" cy="100"/><a:chOff x="0" y="0"/><a:chExt cx="200" cy="200"/></a:xfrm></p:grpSpPr>
      <p:sp><p:nvSpPr><p:cNvPr id="8" name="Star"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>
        <p:spPr><a:xfrm><a:off x="100" y="100"/><a:ext cx="100" cy="100"/></a:xfrm><a:prstGeom prst="star5"/><a:ln><a:noFill/></a:ln></p:spPr>
        <p:style><a:lnRef idx="2"/></p:style></p:sp>
    </p:grpSp>
  </p:grpSp>
  <p:pic><p:nvPicPr><p:cNvPr id="9" name="Picture"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill/>
    <p:spPr><a:xfrm><a:off x="5000" y="5000"/><a:ext cx="100" cy="100"/></a:xfrm><a:prstGeom prst="rect"/></p:spPr></p:pic>
  <p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="10" name="Table"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>
    <p:xfrm><a:off x="6000" y="6000"/><a:ext cx="300" cy="300"/></p:xfrm>
    <a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl/></a:graphicData></a:graphic></p:graphicFrame>
  <mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006">
    <mc:Choice Requires="p14"><p:sp><p:nvSpPr><p:cNvPr id="11" name="New"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>
      <p:spPr><a:xfrm><a:off x="7" y="7"/><a:ext cx="7" cy="7"/></a:xfrm><a:prstGeom prst="roundRect"/></p:spPr></p:sp></mc:Choice>
    <mc:Fallback><p:sp><p:nvSpPr><p:cNvPr id="12" name="Old"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>
      <p:spPr><a:xfrm><a:off x="8" y="8"/><a:ext cx="8" cy="8"/></a:xfrm></p:spPr></p:sp></mc:Fallback>
  </mc:AlternateContent>
</p:spTree></p:cSld></p:sld>"#
    )
}

fn slide_two() -> String {
    format!(
        r#"<p:sld {NS} show="0" showMasterSp="0"><p:cSld><p:spTree>
  <p:sp><p:nvSpPr><p:cNvPr id="2" name="Title 1"/><p:cNvSpPr/><p:nvPr><p:ph type="ctrTitle"/></p:nvPr></p:nvSpPr><p:spPr/>
    <p:txBody><a:bodyPr/><a:p><a:endParaRPr/></a:p></p:txBody></p:sp>
  <p:sp><p:nvSpPr><p:cNvPr id="3" name="Free"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/>
    <p:txBody><a:p><a:r><a:t>no frame anywhere</a:t></a:r></a:p></p:txBody></p:sp>
</p:spTree></p:cSld></p:sld>"#
    )
}

fn sample() -> Vec<u8> {
    let presentation = format!(
        r#"<p:presentation {NS}>
  <p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst>
  <p:sldIdLst><p:sldId id="256" r:id="rId3"/><p:sldId id="257" r:id="rId2"/></p:sldIdLst>
  <p:sldSz cx="12192000" cy="6858000"/><p:notesSz cx="6858000" cy="9144000"/>
  <p:defaultTextStyle><a:lvl1pPr><a:defRPr sz="1600"/></a:lvl1pPr></p:defaultTextStyle>
</p:presentation>"#
    );
    // Slide order comes from the list, not from the file names.
    let presentation_rels = rels(&[
        ("rId1", "slideMaster", "slideMasters/slideMaster1.xml"),
        ("rId2", "slide", "slides/slide2.xml"),
        ("rId3", "slide", "slides/slide1.xml"),
    ]);
    let to_layout = rels(&[("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml")]);
    let to_master = rels(&[("rId1", "slideMaster", "../slideMasters/slideMaster1.xml")]);
    package(&[
        ("[Content_Types].xml", content_types().as_bytes()),
        ("_rels/.rels", root_rels("ppt/presentation.xml").as_bytes()),
        ("ppt/presentation.xml", presentation.as_bytes()),
        (
            "ppt/_rels/presentation.xml.rels",
            presentation_rels.as_bytes(),
        ),
        ("ppt/slides/slide1.xml", slide_one().as_bytes()),
        ("ppt/slides/_rels/slide1.xml.rels", to_layout.as_bytes()),
        ("ppt/slides/slide2.xml", slide_two().as_bytes()),
        ("ppt/slides/_rels/slide2.xml.rels", to_layout.as_bytes()),
        ("ppt/slideLayouts/slideLayout1.xml", layout().as_bytes()),
        (
            "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
            to_master.as_bytes(),
        ),
        ("ppt/slideMasters/slideMaster1.xml", master().as_bytes()),
    ])
}

#[test]
fn slides_inherit_from_layout_and_master() {
    let presentation = Pptx.read(sample()).unwrap();
    assert_eq!(presentation.size, (12_192_000, 6_858_000));
    assert_eq!(presentation.slides.len(), 2);
    let slide = &presentation.slides[0];
    assert!(!slide.hidden);
    assert_eq!(slide.title().as_deref(), Some("第三季度报告"));

    // Master and layout shapes that are not placeholders come first.
    let inherited: Vec<_> = slide.shapes.iter().filter(|s| s.inherited).collect();
    assert_eq!(inherited.len(), 2);
    assert_eq!(inherited[0].frame, Frame::new(8000, 6000, 500, 300));
    assert!(
        inherited[0].line.is_some(),
        "a styled master shape has a line"
    );
    assert_eq!(inherited[1].geometry, Geometry::Line);
    assert!(inherited[1].line.is_some());

    let own: Vec<_> = slide.shapes.iter().filter(|s| !s.inherited).collect();
    // Title: frame from the layout, size and alignment from the master's
    // title style, anchor from the master placeholder.
    let title = own[0];
    assert_eq!(title.role, Role::Title);
    assert_eq!(title.frame, Frame::new(200, 300, 8000, 900));
    assert!(!title.line.is_some());
    let text = title.text.as_ref().unwrap();
    assert_eq!(text.anchor, Anchor::Middle);
    let paragraph = &text.paragraphs[0];
    assert_eq!(paragraph.align, Align::Center);
    assert_eq!(
        (paragraph.runs[0].size, paragraph.runs[0].bold),
        (44.0, true)
    );
    assert_eq!(paragraph.bullet, None);

    // Body: matched by index on the layout, frame from the master.
    let body = own[1];
    assert_eq!(body.role, Role::Body);
    assert_eq!(body.frame, Frame::new(100, 1200, 9000, 5000));
    let text = body.text.as_ref().unwrap();
    assert_eq!(text.insets[0], 0, "left inset from the master placeholder");
    assert!((text.font_scale - 0.85).abs() < 1e-6);
    let p = &text.paragraphs;
    assert_eq!(p[0].bullet.as_deref(), Some("•"));
    assert_eq!(p[0].runs[0].size, 28.0);
    assert_eq!((p[0].margin, p[0].indent), (228_600, -228_600));
    // Level 2: size from the layout's list style, bullet from the master.
    assert_eq!(p[1].level, 1);
    assert_eq!(p[1].bullet.as_deref(), Some("–"));
    assert_eq!(p[1].text(), "東日本\n西日本");
    assert!(p[1].runs.iter().all(|r| r.size == 20.0));
    assert!(p[1].runs.last().unwrap().italic);
    assert_eq!(p[2].bullet, None);
    assert!(p[2].runs[0].underline);
    assert_eq!(p[2].runs[0].size, 12.0);
    // An empty paragraph keeps its line height and gets no bullet.
    assert!(p[3].runs.is_empty());
    assert_eq!((p[3].end_size, p[3].bullet.as_deref()), (9.0, None));
    assert_eq!(p[4].bullet.as_deref(), Some("1."));
    assert_eq!(p[4].align, Align::Right);
    assert_eq!(p[5].bullet.as_deref(), Some("2."));

    // A text box: its own frame, transform and insets, no outline.
    let text_box = own[2];
    assert_eq!(text_box.role, Role::Shape);
    assert_eq!(text_box.frame, Frame::new(10, 20, 300, 400));
    assert_eq!((text_box.rotation, text_box.flip_h), (90.0, true));
    assert!(!text_box.line.is_some());
    let body = text_box.text.as_ref().unwrap();
    assert_eq!(body.insets, [1, 2, 3, 4]);
    assert_eq!((body.anchor, body.wrap), (Anchor::Bottom, false));
    assert_eq!(body.paragraphs[0].text(), "A & B1");
    // Not a placeholder: the master's "other" style.
    assert_eq!(body.paragraphs[0].runs[1].size, 18.0);

    // Groups: child coordinates scaled and moved, nested groups composed.
    let oval = own[3];
    assert_eq!(oval.geometry, Geometry::Ellipse);
    assert_eq!(oval.frame, Frame::new(2000, 2500, 200, 200));
    assert!(oval.line.is_some());
    let star = own[4];
    assert_eq!(star.geometry, Geometry::Other("star5".to_owned()));
    assert_eq!(star.frame, Frame::new(1100, 2050, 100, 50));
    assert!(
        !star.line.is_some(),
        "an explicit no-line wins over the style"
    );

    assert_eq!(own[5].role, Role::Picture);
    assert_eq!(own[6].role, Role::Table);
    assert_eq!(own[6].frame, Frame::new(6000, 6000, 300, 300));
    // Alternate content: the choice, not the fallback.
    assert_eq!(own[7].geometry, Geometry::RoundRect);
    assert_eq!(own.len(), 8);
}

#[test]
fn a_hidden_slide_without_master_shapes() {
    let presentation = Pptx.read(sample()).unwrap();
    let slide = &presentation.slides[1];
    assert!(slide.hidden);
    assert!(slide.shapes.iter().all(|s| !s.inherited));
    // The empty title keeps an empty body to type into; the shape with no
    // frame anywhere is left out.
    assert_eq!(slide.shapes.len(), 1);
    assert!(slide.shapes[0].text.as_ref().unwrap().is_empty());
    assert_eq!(slide.title(), None);
}

#[test]
fn a_presentation_without_slides() {
    let presentation =
        format!(r#"<p:presentation {NS}><p:sldSz cx="9144000" cy="6858000"/></p:presentation>"#);
    let bytes = package(&[
        ("[Content_Types].xml", content_types().as_bytes()),
        ("_rels/.rels", root_rels("ppt/presentation.xml").as_bytes()),
        ("ppt/presentation.xml", presentation.as_bytes()),
    ]);
    let presentation = Pptx.read(bytes).unwrap();
    assert_eq!(presentation.size, (9_144_000, 6_858_000));
    assert!(presentation.slides.is_empty());
}

#[test]
fn many_slides_and_missing_parts() {
    let mut list = String::new();
    let mut entries = Vec::new();
    let mut parts: Vec<(String, Vec<u8>)> = Vec::new();
    for n in 1..=300 {
        list.push_str(&format!(r#"<p:sldId id="{}" r:id="rId{n}"/>"#, 255 + n));
        entries.push((format!("rId{n}"), format!("slides/slide{n}.xml")));
        // Every tenth slide's part is missing; the rest have no layout.
        if n % 10 != 0 {
            parts.push((
                format!("ppt/slides/slide{n}.xml"),
                format!(
                    r#"<p:sld {NS}><p:cSld><p:spTree><p:sp><p:nvSpPr><p:cNvPr id="2" name="t"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="10" cy="10"/></a:xfrm></p:spPr><p:txBody><a:p><a:r><a:t>第{n}页</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#
                )
                .into_bytes(),
            ));
        }
    }
    let presentation =
        format!(r#"<p:presentation {NS}><p:sldIdLst>{list}</p:sldIdLst></p:presentation>"#);
    let entry_refs: Vec<(&str, &str, &str)> = entries
        .iter()
        .map(|(id, target)| (id.as_str(), "slide", target.as_str()))
        .collect();
    let presentation_rels = rels(&entry_refs);
    let content_types = content_types();
    let root = root_rels("ppt/presentation.xml");
    let mut all: Vec<(&str, &[u8])> = vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", root.as_bytes()),
        ("ppt/presentation.xml", presentation.as_bytes()),
        (
            "ppt/_rels/presentation.xml.rels",
            presentation_rels.as_bytes(),
        ),
    ];
    all.extend(
        parts
            .iter()
            .map(|(name, data)| (name.as_str(), data.as_slice())),
    );
    let presentation = Pptx.read(package(&all)).unwrap();
    assert_eq!(presentation.size, aster_slides::DEFAULT_SIZE);
    assert_eq!(presentation.slides.len(), 270);
    assert_eq!(presentation.slides[9].title().as_deref(), Some("第11页"));
}

#[test]
fn a_workbook_is_not_a_presentation() {
    let bytes = package(&[
        (
            "[Content_Types].xml",
            format!(
                r#"{CONTENT_TYPES_HEAD}<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/></Types>"#
            )
            .as_bytes(),
        ),
        ("_rels/.rels", root_rels("xl/workbook.xml").as_bytes()),
        ("xl/workbook.xml", b"<workbook/>"),
    ]);
    assert_eq!(Pptx.read(bytes).unwrap_err().kind(), ErrorKind::WrongKind);
}

/// A deck with a theme: backgrounds, fills, outlines, text colours and
/// fonts from the theme, a cropped picture, a table in PowerPoint's default
/// style, and speaker notes.
fn themed() -> Vec<u8> {
    let presentation = format!(
        r#"<p:presentation {NS}>
  <p:sldIdLst><p:sldId id="256" r:id="rId2"/><p:sldId id="257" r:id="rId3"/></p:sldIdLst>
  <p:sldSz cx="12192000" cy="6858000"/>
</p:presentation>"#
    );
    let presentation_rels = rels(&[
        ("rId1", "slideMaster", "slideMasters/slideMaster1.xml"),
        ("rId2", "slide", "slides/slide1.xml"),
        ("rId3", "slide", "slides/slide2.xml"),
        ("rId4", "tableStyles", "tableStyles.xml"),
    ]);
    let theme = r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements>
  <a:clrScheme name="T"><a:dk1><a:srgbClr val="101010"/></a:dk1><a:lt1><a:srgbClr val="FAFAFA"/></a:lt1>
   <a:dk2><a:srgbClr val="1F2937"/></a:dk2><a:lt2><a:srgbClr val="E5E7EB"/></a:lt2>
   <a:accent1><a:srgbClr val="7C5CE0"/></a:accent1><a:accent2><a:srgbClr val="ED7D31"/></a:accent2></a:clrScheme>
  <a:fontScheme name="F"><a:majorFont><a:latin typeface="Georgia"/><a:ea typeface=""/></a:majorFont>
   <a:minorFont><a:latin typeface="Verdana"/><a:ea typeface=""/><a:font script="Jpan" typeface="Hiragino Sans"/></a:minorFont></a:fontScheme>
  <a:fmtScheme name="S">
   <a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"><a:tint val="50000"/></a:schemeClr></a:solidFill><a:noFill/></a:fillStyleLst>
   <a:lnStyleLst><a:ln w="6350"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln w="25400"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln></a:lnStyleLst>
   <a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:gradFill><a:gsLst><a:gs pos="0"><a:schemeClr val="phClr"/></a:gs><a:gs pos="100000"><a:schemeClr val="phClr"><a:shade val="50000"/></a:schemeClr></a:gs></a:gsLst><a:lin ang="5400000"/></a:gradFill></a:bgFillStyleLst>
  </a:fmtScheme></a:themeElements></a:theme>"#;
    // The master swaps the background and text colours: a dark deck.
    let master = format!(
        r#"<p:sldMaster {NS}><p:cSld><p:bg><p:bgRef idx="1002"><a:schemeClr val="bg1"/></p:bgRef></p:bg><p:spTree>
  <p:sp><p:nvSpPr><p:cNvPr id="2" name="Title"/><p:cNvSpPr/><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr>
    <p:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="12192000" cy="1000000"/></a:xfrm></p:spPr></p:sp>
</p:spTree></p:cSld>
<p:clrMap bg1="dk1" tx1="lt1" bg2="dk2" tx2="lt2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/>
<p:txStyles><p:titleStyle><a:lvl1pPr><a:defRPr sz="4000"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill><a:latin typeface="+mj-lt"/></a:defRPr></a:lvl1pPr></p:titleStyle>
<p:otherStyle><a:lvl1pPr><a:defRPr sz="1800"><a:solidFill><a:schemeClr val="tx1"/></a:solidFill></a:defRPr></a:lvl1pPr></p:otherStyle></p:txStyles></p:sldMaster>"#
    );
    let layout = format!(r#"<p:sldLayout {NS}><p:cSld><p:spTree/></p:cSld></p:sldLayout>"#);
    let slide_one = format!(
        r#"<p:sld {NS}><p:cSld><p:spTree>
  <p:sp><p:nvSpPr><p:cNvPr id="2" name="Title"/><p:cNvSpPr/><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr><p:spPr/>
    <p:txBody><a:bodyPr/><a:p><a:r><a:rPr lang="ja-JP"/><a:t>テーマの色</a:t></a:r></a:p></p:txBody></p:sp>
  <p:sp><p:nvSpPr><p:cNvPr id="3" name="Card"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>
    <p:spPr><a:xfrm><a:off x="100" y="100"/><a:ext cx="1000" cy="1000"/></a:xfrm><a:prstGeom prst="roundRect"/>
      <a:solidFill><a:schemeClr val="accent1"><a:lumMod val="50000"/></a:schemeClr></a:solidFill>
      <a:ln w="38100"><a:solidFill><a:srgbClr val="00FF00"/></a:solidFill></a:ln></p:spPr>
    <p:txBody><a:bodyPr/><a:p><a:r><a:rPr lang="ja-JP" strike="sngStrike"><a:solidFill><a:schemeClr val="accent2"/></a:solidFill><a:ea typeface="+mn-ea"/></a:rPr><a:t>本文</a:t></a:r></a:p></p:txBody></p:sp>
  <p:sp><p:nvSpPr><p:cNvPr id="4" name="Styled"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>
    <p:spPr><a:xfrm><a:off x="200" y="200"/><a:ext cx="1000" cy="1000"/></a:xfrm><a:prstGeom prst="ellipse"/></p:spPr>
    <p:style><a:lnRef idx="2"><a:schemeClr val="accent2"/></a:lnRef><a:fillRef idx="2"><a:schemeClr val="accent1"/></a:fillRef>
      <a:effectRef idx="0"><a:schemeClr val="accent1"/></a:effectRef><a:fontRef idx="minor"><a:schemeClr val="lt1"/></a:fontRef></p:style>
    <p:txBody><a:bodyPr/><a:p><a:r><a:t>white</a:t></a:r></a:p></p:txBody></p:sp>
  <p:pic><p:nvPicPr><p:cNvPr id="5" name="Photo"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr>
    <p:blipFill><a:blip r:embed="rId2"/><a:srcRect l="10000" t="0" r="25000" b="5000"/><a:stretch><a:fillRect/></a:stretch></p:blipFill>
    <p:spPr><a:xfrm><a:off x="300" y="300"/><a:ext cx="400" cy="300"/></a:xfrm><a:prstGeom prst="rect"/></p:spPr></p:pic>
  <p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="6" name="Table"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>
    <p:xfrm><a:off x="1000" y="3000000"/><a:ext cx="6000000" cy="1200000"/></p:xfrm>
    <a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl>
      <a:tblPr firstRow="1" bandRow="1"><a:tableStyleId>{{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}}</a:tableStyleId></a:tblPr>
      <a:tblGrid><a:gridCol w="2000000"/><a:gridCol w="2000000"/><a:gridCol w="2000000"/></a:tblGrid>
      <a:tr h="400000"><a:tc gridSpan="2"><a:txBody><a:bodyPr/><a:p><a:r><a:t>見出し</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc>
        <a:tc hMerge="1"><a:txBody><a:bodyPr/><a:p><a:endParaRPr/></a:p></a:txBody><a:tcPr/></a:tc>
        <a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:t>列 3</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc></a:tr>
      <a:tr h="400000"><a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:t>一</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc>
        <a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:rPr><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill></a:rPr><a:t>二</a:t></a:r></a:p></a:txBody>
          <a:tcPr marL="0" anchor="ctr"><a:lnB w="12700"><a:solidFill><a:srgbClr val="000000"/></a:solidFill></a:lnB><a:solidFill><a:srgbClr val="FFFF00"/></a:solidFill></a:tcPr></a:tc>
        <a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:t>三</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc></a:tr>
      <a:tr h="400000"><a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:t>四</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc>
        <a:tc><a:txBody><a:bodyPr/><a:p><a:r><a:t>五</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc></a:tr>
    </a:tbl></a:graphicData></a:graphic></p:graphicFrame>
</p:spTree></p:cSld></p:sld>"#
    );
    let slide_two = format!(
        r#"<p:sld {NS}><p:cSld><p:bg><p:bgPr><a:gradFill><a:gsLst><a:gs pos="0"><a:srgbClr val="FF0000"/></a:gs><a:gs pos="100000"><a:srgbClr val="0000FF"/></a:gs></a:gsLst><a:lin ang="0"/></a:gradFill></p:bgPr></p:bg><p:spTree/></p:cSld>
<p:clrMapOvr><a:overrideClrMapping bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/></p:clrMapOvr></p:sld>"#
    );
    let notes = format!(
        r#"<p:notes {NS}><p:cSld><p:spTree>
  <p:sp><p:nvSpPr><p:cNvPr id="2" name="Image"/><p:cNvSpPr/><p:nvPr><p:ph type="sldImg"/></p:nvPr></p:nvSpPr><p:spPr/></p:sp>
  <p:sp><p:nvSpPr><p:cNvPr id="3" name="Notes"/><p:cNvSpPr/><p:nvPr><p:ph type="body" idx="1"/></p:nvPr></p:nvSpPr><p:spPr/>
    <p:txBody><a:bodyPr/><a:p><a:r><a:t>最初に挨拶する。</a:t></a:r></a:p><a:p><a:r><a:t>Then the numbers.</a:t></a:r></a:p></p:txBody></p:sp>
  <p:sp><p:nvSpPr><p:cNvPr id="4" name="Number"/><p:cNvSpPr/><p:nvPr><p:ph type="sldNum" idx="5"/></p:nvPr></p:nvSpPr><p:spPr/>
    <p:txBody><a:bodyPr/><a:p><a:fld type="slidenum"><a:t>1</a:t></a:fld></a:p></p:txBody></p:sp>
</p:spTree></p:cSld></p:notes>"#
    );
    let table_styles = r#"<a:tblStyleLst xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" def="{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}"/>"#;
    let png: &[u8] = b"\x89PNG\r\n\x1a\npicture";
    let slide_one_rels = rels(&[
        ("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml"),
        ("rId2", "image", "../media/image1.png"),
        ("rId3", "notesSlide", "../notesSlides/notesSlide1.xml"),
    ]);
    let to_layout = rels(&[("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml")]);
    let to_master = rels(&[("rId1", "slideMaster", "../slideMasters/slideMaster1.xml")]);
    let to_theme = rels(&[("rId1", "theme", "../theme/theme1.xml")]);
    package(&[
        ("[Content_Types].xml", content_types().as_bytes()),
        ("_rels/.rels", root_rels("ppt/presentation.xml").as_bytes()),
        ("ppt/presentation.xml", presentation.as_bytes()),
        (
            "ppt/_rels/presentation.xml.rels",
            presentation_rels.as_bytes(),
        ),
        ("ppt/tableStyles.xml", table_styles.as_bytes()),
        ("ppt/slides/slide1.xml", slide_one.as_bytes()),
        (
            "ppt/slides/_rels/slide1.xml.rels",
            slide_one_rels.as_bytes(),
        ),
        ("ppt/slides/slide2.xml", slide_two.as_bytes()),
        ("ppt/slides/_rels/slide2.xml.rels", to_layout.as_bytes()),
        ("ppt/notesSlides/notesSlide1.xml", notes.as_bytes()),
        ("ppt/slideLayouts/slideLayout1.xml", layout.as_bytes()),
        (
            "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
            to_master.as_bytes(),
        ),
        ("ppt/slideMasters/slideMaster1.xml", master.as_bytes()),
        (
            "ppt/slideMasters/_rels/slideMaster1.xml.rels",
            to_theme.as_bytes(),
        ),
        ("ppt/theme/theme1.xml", theme.as_bytes()),
        ("ppt/media/image1.png", png),
    ])
}

#[test]
fn colours_pictures_tables_and_notes() {
    use aster_slides::Fill;

    let presentation = Pptx.read(themed()).unwrap();
    let slide = &presentation.slides[0];
    // bg1 maps to dk1 on this master; background style 1002 is the second
    // background fill, a gradient, drawn from its first stop.
    match &slide.background {
        Some(Fill::Gradient(aster_slides::Gradient { stops, angle, .. })) => {
            assert_eq!(stops[0].1, [0x10, 0x10, 0x10, 0xff]);
            assert_eq!(stops[1].1, [0x08, 0x08, 0x08, 0xff]);
            assert_eq!(*angle, 90.0);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        slide.notes.as_deref(),
        Some("最初に挨拶する。\nThen the numbers.")
    );

    let title = &slide.shapes[0];
    let run = &title.text.as_ref().unwrap().paragraphs[0].runs[0];
    // tx1 maps to lt1: light text on the dark background.
    assert_eq!(run.color, Some([0xFA, 0xFA, 0xFA, 0xff]));
    assert_eq!(run.size, 40.0);
    assert_eq!(run.font.as_deref(), Some("Georgia"));

    let card = &slide.shapes[1];
    assert_eq!(card.fill, Some(Fill::Solid([0x33, 0x19, 0x85, 0xff])));
    let line = card.line.unwrap();
    assert_eq!((line.color, line.width), ([0, 0xFF, 0, 0xff], 38_100));
    let run = &card.text.as_ref().unwrap().paragraphs[0].runs[0];
    assert_eq!(run.color, Some([0xED, 0x7D, 0x31, 0xff]));
    assert!(run.strike);
    assert_eq!(run.font.as_deref(), Some("Verdana"));
    // The theme's Japanese face, picked by the run's language.
    assert_eq!(run.east_asian_font.as_deref(), Some("Hiragino Sans"));

    // Fill, outline and text colour from the shape's theme style.
    let styled = &slide.shapes[2];
    assert_eq!(styled.fill, Some(Fill::Solid([0xBE, 0xAE, 0xF0, 0xff])));
    let line = styled.line.unwrap();
    assert_eq!((line.color, line.width), ([0xED, 0x7D, 0x31, 0xff], 25_400));
    let run = &styled.text.as_ref().unwrap().paragraphs[0].runs[0];
    // lt1 itself, not through the map.
    assert_eq!(run.color, Some([0xFA, 0xFA, 0xFA, 0xff]));

    let photo = &slide.shapes[3];
    assert_eq!(photo.role, Role::Picture);
    let picture = photo.picture.as_ref().unwrap();
    assert_eq!(&picture.image[..4], b"\x89PNG");
    assert_eq!(picture.crop, [0.1, 0.0, 0.25, 0.05]);
    assert_eq!(photo.line, None);

    let table = slide.shapes[4].table.as_ref().unwrap();
    assert_eq!(table.columns, [2_000_000; 3]);
    assert_eq!(table.rows.len(), 3);
    let header = &table.rows[0].cells;
    assert_eq!(header[0].span, (2, 1));
    assert!(header[1].merged);
    // The default style: header in accent 1 with bold light text.
    assert_eq!(header[0].fill, Some(Fill::Solid([0x7C, 0x5C, 0xE0, 0xff])));
    let run = &header[0].text.as_ref().unwrap().paragraphs[0].runs[0];
    assert!(run.bold);
    assert_eq!(run.color, Some([0xFA, 0xFA, 0xFA, 0xff]));
    // A thick light line under the header row, thin ones between cells.
    let bottom = header[0].borders[3].unwrap();
    assert_eq!(
        (bottom.color, bottom.width),
        ([0xFA, 0xFA, 0xFA, 0xff], 38_100)
    );
    assert_eq!(header[2].borders[0].unwrap().width, 12_700);
    // Banded rows: the first body row is tint 40%, the next tint 20%.
    let body = &table.rows[1].cells;
    assert_eq!(body[0].fill, Some(Fill::Solid([0xCB, 0xBE, 0xF3, 0xff])));
    assert_eq!(
        table.rows[2].cells[0].fill,
        Some(Fill::Solid([0xE5, 0xDE, 0xF9, 0xff]))
    );
    // Text in body cells is dk1, which this master does not remap.
    let run = &body[0].text.as_ref().unwrap().paragraphs[0].runs[0];
    assert!(!run.bold);
    assert_eq!(run.color, Some([0x10, 0x10, 0x10, 0xff]));
    // A cell's own fill, border, colour, margin and anchor win.
    assert_eq!(body[1].fill, Some(Fill::Solid([0xFF, 0xFF, 0, 0xff])));
    assert_eq!(body[1].borders[3].unwrap().color, [0, 0, 0, 0xff]);
    let text = body[1].text.as_ref().unwrap();
    assert_eq!(text.paragraphs[0].runs[0].color, Some([0xFF, 0, 0, 0xff]));
    assert_eq!(text.insets[0], 0);
    assert_eq!(text.anchor, Anchor::Middle);
    // A short row is filled up with empty cells.
    assert_eq!(table.rows[2].cells.len(), 3);
    assert!(table.rows[2].cells[2].text.is_none());

    // The second slide's own background, and its override of the map.
    let second = &presentation.slides[1];
    match &second.background {
        Some(Fill::Gradient(aster_slides::Gradient { stops, angle, .. })) => {
            assert_eq!(stops[0].1, [0xFF, 0, 0, 0xff]);
            assert_eq!(*angle, 0.0);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(second.notes, None);
}

/// Charts on a slide: the part of the classic kind and the one of the
/// newer kind are read into the shape; a kind that is not drawn leaves the
/// shape a plain chart frame.
#[test]
fn charts_of_both_kinds_are_read_into_their_shapes() {
    const C: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
    const CX: &str = "http://schemas.microsoft.com/office/drawing/2014/chartex";
    let frame = |id: u32, uri: &str, inner: &str| {
        format!(
            r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="{id}" name="Chart {id}"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>
<p:xfrm><a:off x="100" y="100"/><a:ext cx="4000" cy="3000"/></p:xfrm>
<a:graphic><a:graphicData uri="{uri}">{inner}</a:graphicData></a:graphic></p:graphicFrame>"#
        )
    };
    let slide = format!(
        r#"<p:sld {NS}><p:cSld><p:spTree>{}{}{}{}</p:spTree></p:cSld></p:sld>"#,
        frame(2, C, &format!(r#"<c:chart xmlns:c="{C}" r:id="rId2"/>"#)),
        frame(
            3,
            CX,
            &format!(r#"<cx:chart xmlns:cx="{CX}" r:id="rId3"/>"#)
        ),
        frame(4, C, &format!(r#"<c:chart xmlns:c="{C}" r:id="rId4"/>"#)),
        frame(5, C, &format!(r#"<c:chart xmlns:c="{C}" r:id="rId9"/>"#)),
    );
    let bar = format!(
        r#"<c:chartSpace xmlns:c="{C}"><c:chart><c:plotArea><c:barChart><c:barDir val="col"/><c:ser><c:idx val="0"/><c:val><c:numLit><c:ptCount val="2"/><c:pt idx="0"><c:v>3</c:v></c:pt><c:pt idx="1"><c:v>5</c:v></c:pt></c:numLit></c:val></c:ser></c:barChart></c:plotArea></c:chart></c:chartSpace>"#
    );
    let waterfall = format!(
        r#"<cx:chartSpace xmlns:cx="{CX}"><cx:chartData><cx:data id="0"><cx:numDim type="val"><cx:lvl ptCount="2"><cx:pt idx="0">4</cx:pt><cx:pt idx="1">-1</cx:pt></cx:lvl></cx:numDim></cx:data></cx:chartData><cx:chart><cx:plotArea><cx:plotAreaRegion><cx:series layoutId="waterfall"><cx:dataId val="0"/></cx:series></cx:plotAreaRegion></cx:plotArea></cx:chart></cx:chartSpace>"#
    );
    let radar = format!(
        r#"<c:chartSpace xmlns:c="{C}"><c:chart><c:plotArea><c:radarChart/></c:plotArea></c:chart></c:chartSpace>"#
    );
    let to_charts = rels(&[
        ("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml"),
        ("rId2", "chart", "../charts/chart1.xml"),
        ("rId3", "chartEx", "../charts/chartEx1.xml"),
        ("rId4", "chart", "../charts/chart2.xml"),
    ]);
    let presentation = format!(
        r#"<p:presentation {NS}><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:sldIdLst><p:sldId id="256" r:id="rId2"/></p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/></p:presentation>"#
    );
    let presentation_rels = rels(&[
        ("rId1", "slideMaster", "slideMasters/slideMaster1.xml"),
        ("rId2", "slide", "slides/slide1.xml"),
    ]);
    let to_master = rels(&[("rId1", "slideMaster", "../slideMasters/slideMaster1.xml")]);
    let bytes = package(&[
        ("[Content_Types].xml", content_types().as_bytes()),
        ("_rels/.rels", root_rels("ppt/presentation.xml").as_bytes()),
        ("ppt/presentation.xml", presentation.as_bytes()),
        (
            "ppt/_rels/presentation.xml.rels",
            presentation_rels.as_bytes(),
        ),
        ("ppt/slides/slide1.xml", slide.as_bytes()),
        ("ppt/slides/_rels/slide1.xml.rels", to_charts.as_bytes()),
        ("ppt/charts/chart1.xml", bar.as_bytes()),
        ("ppt/charts/chartEx1.xml", waterfall.as_bytes()),
        ("ppt/charts/chart2.xml", radar.as_bytes()),
        ("ppt/slideLayouts/slideLayout1.xml", layout().as_bytes()),
        (
            "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
            to_master.as_bytes(),
        ),
        ("ppt/slideMasters/slideMaster1.xml", master().as_bytes()),
    ]);
    let presentation = Pptx.read(bytes).unwrap();
    let charts: Vec<_> = presentation.slides[0]
        .shapes
        .iter()
        .filter(|s| s.role == Role::Chart)
        .collect();
    assert_eq!(charts.len(), 4);
    let classic = charts[0].chart.as_ref().expect("the classic chart");
    assert_eq!(classic.plots.len(), 1);
    let newer = charts[1].chart.as_ref().expect("the newer chart");
    assert!(newer.ex.is_some());
    // Nothing to plot, and a part that is not there: the plain frame.
    assert!(charts[2].chart.is_none());
    assert!(charts[3].chart.is_none());
}

/// A chart of the newer kind inside `mc:AlternateContent`, whose fallback is
/// a picture: the chart when it can be drawn, the picture when not.
#[test]
fn a_chart_that_is_not_drawn_shows_the_picture_the_file_gives_for_it() {
    const CX: &str = "http://schemas.microsoft.com/office/drawing/2014/chartex";
    let alternate = |id: u32, rel: &str| {
        format!(
            r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice Requires="cx1"><p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="{id}" name="Chart {id}"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="100" y="100"/><a:ext cx="4000" cy="3000"/></p:xfrm><a:graphic><a:graphicData uri="{CX}"><cx:chart xmlns:cx="{CX}" r:id="{rel}"/></a:graphicData></a:graphic></p:graphicFrame></mc:Choice><mc:Fallback><p:pic><p:nvPicPr><p:cNvPr id="{id}" name="Picture"/><p:cNvPicPr/><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="rId9"/></p:blipFill><p:spPr><a:xfrm><a:off x="100" y="100"/><a:ext cx="4000" cy="3000"/></a:xfrm></p:spPr></p:pic></mc:Fallback></mc:AlternateContent>"#
        )
    };
    let slide = format!(
        r#"<p:sld {NS}><p:cSld><p:spTree>{}{}</p:spTree></p:cSld></p:sld>"#,
        alternate(2, "rId2"),
        alternate(3, "rId3"),
    );
    let part = |kind: &str| {
        format!(
            r#"<cx:chartSpace xmlns:cx="{CX}"><cx:chartData><cx:data id="0"><cx:numDim type="val"><cx:lvl ptCount="2"><cx:pt idx="0">4</cx:pt><cx:pt idx="1">-1</cx:pt></cx:lvl></cx:numDim></cx:data></cx:chartData><cx:chart><cx:plotArea><cx:plotAreaRegion><cx:series layoutId="{kind}"><cx:dataId val="0"/></cx:series></cx:plotAreaRegion></cx:plotArea></cx:chart></cx:chartSpace>"#
        )
    };
    let to_slide = rels(&[
        ("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml"),
        ("rId2", "chartEx", "../charts/chartEx1.xml"),
        ("rId3", "chartEx", "../charts/chartEx2.xml"),
        ("rId9", "image", "../media/image1.png"),
    ]);
    let presentation = format!(
        r#"<p:presentation {NS}><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:sldIdLst><p:sldId id="256" r:id="rId2"/></p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/></p:presentation>"#
    );
    let presentation_rels = rels(&[
        ("rId1", "slideMaster", "slideMasters/slideMaster1.xml"),
        ("rId2", "slide", "slides/slide1.xml"),
    ]);
    let to_master = rels(&[("rId1", "slideMaster", "../slideMasters/slideMaster1.xml")]);
    let png: &[u8] = b"\x89PNG\r\n\x1a\npicture";
    let waterfall = part("waterfall");
    let region = part("regionMap");
    let bytes = package(&[
        ("[Content_Types].xml", content_types().as_bytes()),
        ("_rels/.rels", root_rels("ppt/presentation.xml").as_bytes()),
        ("ppt/presentation.xml", presentation.as_bytes()),
        (
            "ppt/_rels/presentation.xml.rels",
            presentation_rels.as_bytes(),
        ),
        ("ppt/slides/slide1.xml", slide.as_bytes()),
        ("ppt/slides/_rels/slide1.xml.rels", to_slide.as_bytes()),
        ("ppt/charts/chartEx1.xml", waterfall.as_bytes()),
        ("ppt/charts/chartEx2.xml", region.as_bytes()),
        ("ppt/media/image1.png", png),
        ("ppt/slideLayouts/slideLayout1.xml", layout().as_bytes()),
        (
            "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
            to_master.as_bytes(),
        ),
        ("ppt/slideMasters/slideMaster1.xml", master().as_bytes()),
    ]);
    let presentation = Pptx.read(bytes).unwrap();
    let shapes: Vec<_> = presentation.slides[0]
        .shapes
        .iter()
        .filter(|s| !s.inherited)
        .collect();
    assert_eq!(shapes.len(), 2);
    // Drawn: the chart, no picture.
    assert_eq!(shapes[0].role, Role::Chart);
    assert!(shapes[0].chart.is_some() && shapes[0].picture.is_none());
    // Not drawn: the picture of the file in the same frame.
    assert_eq!(shapes[1].role, Role::Picture);
    assert!(shapes[1].chart.is_none());
    assert!(shapes[1].picture.is_some());
    assert_eq!(shapes[1].frame, shapes[0].frame);
}
