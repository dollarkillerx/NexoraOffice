//! Saving shapes, groups and charts that were moved, resized, wrapped or
//! restyled, new shapes, and text added to a shape: the element keeps its
//! bytes except for the parts that changed.

mod common;
#[path = "common/docx_doc.rs"]
mod docx_doc;

use std::io::Read;

use aster_ooxml::docx_save::save;
use aster_ooxml::{Docx, FormatCodec};
use aster_writer::edit::*;
use aster_writer::graphic::Dash;
use aster_writer::{Document, DrawingContent, Graphic, Path, Pos, Wrap};
use docx_doc::doc;

fn main_xml(bytes: &[u8]) -> String {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut text = String::new();
    archive
        .by_name("word/document.xml")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

fn at() -> Pos {
    Pos::new(Path::body(0), 4)
}

/// "keep " + a shape in the line, then the rest of the paragraph.
fn shape_body(props: &str) -> String {
    format!(
        r#"<w:p><w:r><w:t>keep</w:t></w:r><w:r><w:drawing><wp:inline distT="0"><wp:extent cx="2000000" cy="1000000"/><wp:docPr id="1" name="x"/><a:graphic><a:graphicData uri="x"><wps:wsp><wps:cNvSpPr/><wps:spPr>{props}</wps:spPr><wps:style><a:lnRef idx="1"><a:schemeClr val="accent1"/></a:lnRef></wps:style><wps:bodyPr rot="0" anchor="ctr"/></wps:wsp></a:graphicData></a:graphic></wp:inline></w:drawing></w:r><w:r><w:t>tail</w:t></w:r></w:p>"#
    )
}

const PROPS: &str = r#"<a:xfrm><a:off x="0" y="0"/><a:ext cx="2000000" cy="1000000"/></a:xfrm><a:prstGeom prst="ellipse"><a:avLst/></a:prstGeom><a:solidFill><a:schemeClr val="accent1"/></a:solidFill><a:ln w="12700" cap="rnd"><a:solidFill><a:srgbClr val="112233"/></a:solidFill><a:round/><a:tailEnd type="triangle"/></a:ln>"#;

fn floating_body(wrap: &str) -> String {
    format!(
        r#"<w:p><w:r><w:t>keep</w:t></w:r><w:r><mc:AlternateContent><mc:Choice Requires="wps"><w:drawing><wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="1" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>100</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>200</wp:posOffset></wp:positionV><wp:extent cx="2000000" cy="1000000"/><wp:effectExtent l="0" t="0" r="0" b="0"/>{wrap}<wp:docPr id="1" name="x"/><a:graphic><a:graphicData uri="x"><wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="2000000" cy="1000000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></mc:Choice><mc:Fallback><w:pict><v:rect style="position:absolute;width:157.48pt;height:78.74pt"/></w:pict></mc:Fallback></mc:AlternateContent></w:r></w:p>"#
    )
}

fn open(body: &str) -> (Vec<u8>, Document) {
    let source = doc(body).bytes();
    let d = Docx.read(source.clone()).unwrap();
    (source, d)
}

#[test]
fn an_unchanged_shape_is_written_as_it_was() {
    let (source, d) = open(&shape_body(PROPS));
    assert_eq!(save(source.clone(), &d).unwrap(), source);
    let (source, d) = open(&floating_body("<wp:wrapNone/>"));
    assert_eq!(save(source.clone(), &d).unwrap(), source);
}

#[test]
fn a_resized_shape_differs_only_in_the_extent_and_the_frame() {
    let (source, mut d) = open(&shape_body(PROPS));
    assert!(drawing_editable(drawing_at(&d, &at()).unwrap()));
    resize_drawing(&mut d, &at(), (3_000_000, 1_500_000));
    let out = save(source.clone(), &d).unwrap();
    let was = main_xml(&source);
    let now = main_xml(&out);
    assert_eq!(
        now,
        was.replace(
            r#"cx="2000000" cy="1000000""#,
            r#"cx="3000000" cy="1500000""#
        )
    );
    // Both the extent and the frame were written.
    assert_eq!(now.matches(r#"cx="3000000""#).count(), 2);
    let back = Docx.read(out).unwrap();
    assert_eq!(
        drawing_at(&back, &at()).unwrap().size,
        (3_000_000, 1_500_000)
    );
}

#[test]
fn a_moved_and_wrapped_shape_has_only_those_parts_written_again() {
    let (source, mut d) = open(&floating_body("<wp:wrapNone/>"));
    assert!(move_floating_drawing(&mut d, &at(), (50, 60), (0, 0)));
    assert!(set_picture_layout(&mut d, &at(), PictureLayout::Square));
    let out = save(source.clone(), &d).unwrap();
    let now = main_xml(&out);
    assert!(now.contains("<wp:posOffset>150</wp:posOffset>"), "{now}");
    assert!(now.contains("<wp:posOffset>260</wp:posOffset>"), "{now}");
    assert!(now.contains("<wp:wrapSquare"), "{now}");
    // The old-format copy would show the old place: it is gone.
    assert!(!now.contains("Fallback"), "{now}");
    assert!(!now.contains("v:rect"), "{now}");
    assert!(now.contains(r#"<a:prstGeom prst="rect">"#));
    let back = Docx.read(out).unwrap();
    let drawing = drawing_at(&back, &at()).unwrap();
    assert_eq!(drawing.float.unwrap().wrap, Wrap::Square);
}

#[test]
fn a_resized_shape_loses_the_old_format_copy_too() {
    let (source, mut d) = open(&floating_body("<wp:wrapNone/>"));
    resize_drawing(&mut d, &at(), (1_000_000, 1_000_000));
    let now = main_xml(&save(source, &d).unwrap());
    assert!(!now.contains("Fallback"), "{now}");
    assert!(now.contains(r#"cx="1000000" cy="1000000""#));
}

const GROUP: &str = r#"<w:p><w:r><w:t>keep</w:t></w:r><w:r><w:drawing><wp:inline><wp:extent cx="2000000" cy="1000000"/><wp:docPr id="1" name="g"/><a:graphic><a:graphicData uri="x"><wpg:wgp xmlns:wpg="http://schemas.microsoft.com/office/word/2010/wordprocessingGroup"><wpg:cNvGrpSpPr/><wpg:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="2000000" cy="1000000"/><a:chOff x="0" y="0"/><a:chExt cx="2000000" cy="1000000"/></a:xfrm></wpg:grpSpPr><wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="2000000" cy="1000000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr><wps:bodyPr/></wps:wsp></wpg:wgp></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#;

#[test]
fn a_resized_group_changes_its_own_frame_and_keeps_the_child_space() {
    let (source, mut d) = open(GROUP);
    resize_drawing(&mut d, &at(), (4_000_000, 2_000_000));
    let now = main_xml(&save(source.clone(), &d).unwrap());
    let was = main_xml(&source);
    // Two places changed: the extent and the group's own frame. The child
    // space and the child shape (which has the same size) are as they were.
    assert_eq!(now.matches(r#"cx="4000000" cy="2000000""#).count(), 2);
    assert!(now.contains(r#"<a:chExt cx="2000000" cy="1000000"/>"#));
    assert_eq!(now.matches(r#"cx="2000000" cy="1000000""#).count(), 2);
    assert_eq!(now.len(), was.len());
}

const CHART: &str = r#"<w:p><w:r><w:t>keep</w:t></w:r><w:r><w:drawing><wp:inline><wp:extent cx="2000000" cy="1000000"/><wp:docPr id="1" name="c"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" r:id="rId9"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#;

#[test]
fn a_chart_that_cannot_be_drawn_is_not_edited_and_stays_as_it_was() {
    // No chart part: it is a placeholder, which no command changes.
    let (source, mut d) = open(CHART);
    assert!(!drawing_editable(drawing_at(&d, &at()).unwrap()));
    resize_drawing(&mut d, &at(), (1, 1));
    assert_eq!(save(source.clone(), &d).unwrap(), source);
}

#[test]
fn fill_and_line_are_patched_and_the_rest_of_the_outline_stays() {
    let (source, mut d) = open(&shape_body(PROPS));
    assert!(set_shape_fill(&mut d, &at(), Some([1, 2, 3, 255])));
    let line = LineStyle {
        color: [255, 0, 0, 255],
        width: 3.0,
        dash: Dash::Dash,
    };
    assert!(set_shape_line(&mut d, &at(), Some(line)));
    let now = main_xml(&save(source.clone(), &d).unwrap());
    assert!(
        now.contains(r#"<a:solidFill><a:srgbClr val="010203"></a:srgbClr></a:solidFill>"#),
        "{now}"
    );
    assert!(now.contains(r#"<a:ln w="38100" cap="rnd">"#), "{now}");
    assert!(now.contains(r#"<a:srgbClr val="FF0000">"#), "{now}");
    assert!(now.contains(r#"<a:prstDash val="dash"/>"#), "{now}");
    // Joins and heads of the outline stay; so do geometry and frame.
    assert!(now.contains("<a:round/><a:tailEnd"), "{now}");
    assert!(now.contains(r#"<a:prstGeom prst="ellipse">"#));
    assert!(now.contains(r#"<wps:bodyPr rot="0" anchor="ctr"/>"#));
    assert!(!now.contains("schemeClr val=\"accent1\"/></a:solidFill><a:ln"));
    let back = Docx.read(save(source, &d).unwrap()).unwrap();
    let drawing = drawing_at(&back, &at()).unwrap();
    assert_eq!(shape_fill(drawing), Some(FillState::Solid([1, 2, 3, 255])));
    let got = shape_line(drawing).unwrap().unwrap();
    assert_eq!(
        (got.width, got.dash, got.color),
        (3.0, Dash::Dash, [255, 0, 0, 255])
    );
}

#[test]
fn no_fill_and_no_line_are_written_as_such() {
    let (source, mut d) = open(&shape_body(PROPS));
    assert!(set_shape_fill(&mut d, &at(), None));
    assert!(set_shape_line(&mut d, &at(), None));
    let out = save(source, &d).unwrap();
    let now = main_xml(&out);
    assert!(now.contains("<a:noFill/>"), "{now}");
    let back = Docx.read(out).unwrap();
    let drawing = drawing_at(&back, &at()).unwrap();
    assert_eq!(shape_fill(drawing), Some(FillState::None));
    assert_eq!(shape_line(drawing), Some(None));
}

#[test]
fn a_gradient_fill_reads_as_other_and_is_replaced_by_a_colour() {
    let props = PROPS.replace(
        r#"<a:solidFill><a:schemeClr val="accent1"/></a:solidFill><a:ln"#,
        r#"<a:gradFill><a:gsLst><a:gs pos="0"><a:srgbClr val="FF0000"/></a:gs></a:gsLst></a:gradFill><a:ln"#,
    );
    let (source, mut d) = open(&shape_body(&props));
    assert_eq!(
        shape_fill(drawing_at(&d, &at()).unwrap()),
        Some(FillState::Other)
    );
    assert!(set_shape_fill(&mut d, &at(), Some([255, 0, 0, 255])));
    let now = main_xml(&save(source, &d).unwrap());
    assert!(!now.contains("gradFill"), "{now}");
    assert!(now.contains(r#"<a:srgbClr val="FF0000">"#));
}

#[test]
fn a_shape_given_text_gets_a_txbx_before_its_body_properties() {
    let (source, mut d) = open(&shape_body(PROPS));
    let story = add_shape_text(&mut d, &at()).expect("a text");
    let start = d.story_start(story).unwrap();
    let mut doc2 = d.clone();
    let end = insert_text(&mut doc2, &start, "Hello", None);
    let _ = end;
    let out = save(source.clone(), &doc2).unwrap();
    let now = main_xml(&out);
    let txbx = now.find("<wps:txbx>").expect("a txbx");
    let body = now.find("<wps:bodyPr").unwrap();
    assert!(txbx < body, "{now}");
    assert!(now.contains("Hello"));
    assert!(now.contains(r#"anchor="t""#));
    // The shape's own geometry and outline stay.
    assert!(now.contains(r#"<a:prstGeom prst="ellipse">"#));
    assert!(now.contains("<a:round/><a:tailEnd"));
    let back = Docx.read(out).unwrap();
    let boxes = back.text_box_sites();
    assert_eq!(boxes.len(), 1);
    assert_eq!(back.text_box_texts(Path::body(0).story)[0].text, "Hello");
}

#[test]
fn new_shapes_are_saved_and_read_back() {
    let (source, mut d) = open(&shape_body(PROPS));
    let kinds = [
        ShapeKind::Rectangle,
        ShapeKind::RoundedRectangle,
        ShapeKind::Ellipse,
        ShapeKind::Triangle,
        ShapeKind::RightArrow,
        ShapeKind::Line,
        ShapeKind::Arrow,
    ];
    for kind in kinds {
        insert_shape(&mut d, &Pos::new(Path::body(0), 0), kind).unwrap();
    }
    let out = save(source, &d).unwrap();
    let back = Docx.read(out).unwrap();
    let shapes: Vec<_> = back
        .paragraph(&Path::body(0))
        .unwrap()
        .runs
        .iter()
        .filter_map(|run| match &run.kind {
            aster_writer::Inline::Drawing(d) => match &d.content {
                DrawingContent::Graphic(Graphic::Shape(s)) => Some((**s).clone()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    // The seven new ones and the one that was there.
    assert_eq!(shapes.len(), 8);
    let names: Vec<String> = shapes
        .iter()
        .map(|s| match &s.look.geometry {
            aster_writer::graphic::Geometry::Preset { name, .. } => name.clone(),
            _ => String::new(),
        })
        .collect();
    for kind in kinds {
        assert!(names.iter().any(|n| n == kind.preset()), "{names:?}");
    }
}

#[test]
fn a_new_text_box_also_has_the_old_format_copy_with_the_same_values() {
    let (source, mut d) = open(&shape_body(PROPS));
    let at = Pos::new(Path::body(0), 0);
    let story = insert_text_box(&mut d, &at).unwrap();
    let start = d.story_start(story).unwrap();
    insert_text(&mut d, &start, "Boxed", None);
    assert!(set_shape_fill(&mut d, &at, Some([0x10, 0x20, 0x30, 255])));
    assert!(move_floating_drawing(
        &mut d,
        &at,
        (127_000, 254_000),
        (0, 0)
    ));
    let out = save(source, &d).unwrap();
    let xml = main_xml(&out);
    let fallback = &xml[xml.find("<mc:Fallback>").expect("a fallback")..];
    assert!(fallback.contains("<v:rect "), "{fallback}");
    assert!(
        fallback.contains("width:141.73pt;height:70.87pt"),
        "{fallback}"
    );
    assert!(
        fallback.contains("margin-left:10pt;margin-top:20pt"),
        "{fallback}"
    );
    assert!(fallback.contains(r##"fillcolor="#102030""##), "{fallback}");
    assert!(fallback.contains("Boxed"), "{fallback}");
    assert!(
        fallback.contains(r#"<w10:wrap type="square"/>"#),
        "{fallback}"
    );
    // The root of the test document declares v and w10: nothing is added.
    assert!(
        !xml[xml.find("<mc:AlternateContent").unwrap()..].starts_with("<mc:AlternateContent xmlns")
    );
    // Our reader takes the DrawingML choice and ignores the copy: one box.
    let back = Docx.read(out).unwrap();
    assert_eq!(back.text_box_sites().len(), 1);
    assert_eq!(back.text_box_texts(Path::body(0).story)[0].text, "Boxed");
}

#[test]
fn a_new_text_box_that_is_moved_and_wrapped_afterwards_keeps_its_two_copies_in_step() {
    let (source, mut d) = open(&shape_body(PROPS));
    let at = Pos::new(Path::body(0), 0);
    insert_text_box(&mut d, &at).unwrap();
    let out = save(source, &d).unwrap();
    // Read it back, move it, put the text on its left and send it behind.
    let mut d = Docx.read(out.clone()).unwrap();
    assert!(move_floating_drawing(&mut d, &at, (254_000, 0), (0, 0)));
    assert!(set_wrap_side(&mut d, &at, aster_writer::WrapText::Left));
    assert!(set_picture_layout(&mut d, &at, PictureLayout::BehindText));
    let moved = save(out, &d).unwrap();
    let xml = main_xml(&moved);
    let fallback = &xml[xml.find("<mc:Fallback>").expect("a fallback")..];
    assert!(fallback.contains("margin-left:20pt;"), "{fallback}");
    assert!(fallback.contains("z-index:-251657216"), "{fallback}");
    assert!(xml.contains("behindDoc=\"1\""));
    let back = Docx.read(moved).unwrap();
    assert_eq!(back.text_box_sites().len(), 1);
}
