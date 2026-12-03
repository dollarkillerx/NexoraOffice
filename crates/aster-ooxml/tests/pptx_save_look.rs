//! Saving the look of shapes: fill, outline (width, colour, dash,
//! arrowheads), rotation and flips, and new shapes of more kinds; and
//! reading geometry, dashes and arrowheads. A shape read from the file keeps
//! its element and gets only what changed written again.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use aster_ooxml::pptx_save::{blank, save};
use aster_ooxml::{FormatCodec, Pptx};
use aster_slides::{
    Arrow, ArrowKind, ArrowSize, Dash, Fill, Frame, Geometry, Outline, Presentation, Role, Shape,
};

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

fn changed(before: &[u8], after: &[u8]) -> Vec<String> {
    let (a, b) = (parts(before), parts(after));
    let mut out: Vec<String> = a
        .keys()
        .chain(b.keys())
        .filter(|name| a.get(*name) != b.get(*name))
        .cloned()
        .collect();
    out.sort();
    out.dedup();
    out
}

fn text(bytes: &[u8], part: &str) -> String {
    String::from_utf8(parts(bytes)[part].clone()).unwrap()
}

fn read(bytes: &[u8]) -> Presentation {
    Pptx.read(bytes.to_vec()).unwrap()
}

fn with_part(bytes: &[u8], part: &str, edit: impl Fn(String) -> String) -> Vec<u8> {
    use zip::write::SimpleFileOptions;
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in parts(bytes) {
        let data = if name == part {
            edit(String::from_utf8(data).unwrap()).into_bytes()
        } else {
            data
        };
        writer.start_file(name, options).unwrap();
        writer.write_all(&data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

const SLIDE: &str = "ppt/slides/slide1.xml";

/// A file whose first slide has one rectangle with the default look and one
/// line, as saved by this program.
fn deck() -> Vec<u8> {
    let source = blank::presentation(&NAMES);
    let mut presentation = read(&source);
    let slide = &mut presentation.slides[0];
    let look = slide.look.clone();
    let mut rect = Shape::new(
        Frame::new(1_000_000, 2_000_000, 3_000_000, 1_000_000),
        Geometry::Rect,
        Role::Shape,
    );
    rect.fill = Some(Fill::Solid(look.accent));
    rect.line = Some(Outline::new(look.accent_line, 12_700));
    slide.shapes.push(rect);
    let mut line = Shape::new(
        Frame::new(1_000_000, 4_000_000, 3_000_000, 0),
        Geometry::Line,
        Role::Shape,
    );
    line.line = Some(Outline::new(look.accent, 12_700));
    slide.shapes.push(line);
    save(source, &presentation).unwrap()
}

/// The index of the n-th shape of the slide's own.
fn own(presentation: &Presentation, n: usize) -> usize {
    presentation.slides[0]
        .shapes
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.inherited)
        .nth(n)
        .unwrap()
        .0
}

#[test]
fn nothing_changed_writes_nothing() {
    let source = deck();
    let presentation = read(&source);
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), Vec::<String>::new());
}

#[test]
fn a_turn_and_a_flip_write_only_attributes_of_the_transform() {
    let source = deck();
    let mut presentation = read(&source);
    // Placeholders first, then the rectangle (third own shape).
    let i = own(&presentation, 2);
    let shape = &mut presentation.slides[0].shapes[i];
    shape.rotation = 30.0;
    shape.flip_h = true;
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), [SLIDE]);
    let xml = text(&saved, SLIDE);
    assert!(xml.contains(r#"<a:xfrm rot="1800000" flipH="1">"#), "{xml}");
    // Everything else of that shape is as it was.
    let before = text(&source, SLIDE);
    let strip = |x: &str| x.replace(r#" rot="1800000" flipH="1""#, "");
    assert_eq!(strip(&xml), before);
    let again = read(&saved);
    let shape = &again.slides[0].shapes[i];
    assert_eq!(
        (shape.rotation, shape.flip_h, shape.flip_v),
        (30.0, true, false)
    );
    // Back to what was read: the same bytes.
    let mut back = read(&saved);
    let shape = &mut back.slides[0].shapes[i];
    shape.rotation = 0.0;
    shape.flip_h = false;
    // Saved from the file as it was read first.
    let restored = save(source.clone(), &back).unwrap();
    assert_eq!(changed(&source, &restored), Vec::<String>::new());
    // A turn of a whole circle, or a negative one, is written in range.
    let mut again = read(&source);
    again.slides[0].shapes[i].rotation = -90.0;
    let xml = text(&save(source.clone(), &again).unwrap(), SLIDE);
    assert!(xml.contains(r#"rot="16200000""#), "{xml}");
}

#[test]
fn a_fill_replaces_the_fill_element_and_keeps_the_style() {
    let source = deck();
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    presentation.slides[0].shapes[i].fill = Some(Fill::Solid([0xC0, 0x10, 0x20, 0xFF]));
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), [SLIDE]);
    let xml = text(&saved, SLIDE);
    // After the geometry, before the outline (none was written for the
    // default look: the style gives it).
    assert!(
        xml.contains(r#"</a:prstGeom><a:solidFill><a:srgbClr val="C01020"></a:srgbClr></a:solidFill></p:spPr>"#)
            || xml.contains(r#"</a:prstGeom><a:solidFill><a:srgbClr val="C01020"/></a:solidFill></p:spPr>"#),
        "{xml}"
    );
    assert!(xml.contains(r#"<a:fillRef idx="1">"#) || xml.contains(r#"<a:fillRef idx="1"/>"#));
    let again = read(&saved);
    assert_eq!(
        again.slides[0].shapes[i].fill,
        Some(Fill::Solid([0xC0, 0x10, 0x20, 0xFF]))
    );
    // And none.
    let mut presentation = read(&saved);
    presentation.slides[0].shapes[i].fill = None;
    let saved = save(saved, &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(xml.contains("</a:prstGeom><a:noFill/>"), "{xml}");
    assert_eq!(read(&saved).slides[0].shapes[i].fill, None);
}

#[test]
fn an_outline_keeps_its_other_attributes_and_children() {
    // A file whose outline has a cap, a join and an extension of its own.
    let source = with_part(&deck(), SLIDE, |xml| {
        xml.replacen("<a:ln w=\"12700\">", "<a:ln w=\"12700\" cap=\"rnd\">", 1)
    });
    let source = with_part(&source, SLIDE, |xml| {
        let at = xml.find("cap=\"rnd\"").unwrap();
        let end = at + xml[at..].find("</a:ln>").unwrap();
        format!("{}<a:round/>{}", &xml[..end], &xml[end..])
    });
    let mut presentation = read(&source);
    // The line (fourth own shape) has an outline element of its own.
    let i = own(&presentation, 3);
    {
        let line = presentation.slides[0].shapes[i].line.as_mut().unwrap();
        line.color = [0, 0x80, 0, 0xFF];
        line.width = 38_100;
        line.dash = Dash::Dash;
        line.tail = Some(Arrow {
            kind: ArrowKind::Stealth,
            width: ArrowSize::Large,
            length: ArrowSize::Small,
        });
    }
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), [SLIDE]);
    let xml = text(&saved, SLIDE);
    let at = xml.find("cap=\"rnd\"").unwrap();
    let ln = &xml[at..at + xml[at..].find("</a:ln>").unwrap()];
    assert!(
        ln.starts_with(r#"cap="rnd""#) || ln.contains(r#" w="38100""#),
        "{ln}"
    );
    assert!(ln.contains("00800"), "{ln}");
    // The schema's order: fill, dash, join, ends.
    let order = ["srgbClr", "prstDash", "round", "tailEnd"];
    let positions: Vec<usize> = order.iter().map(|n| ln.find(n).unwrap()).collect();
    assert!(positions.windows(2).all(|w| w[0] < w[1]), "{ln}");
    assert!(
        ln.contains(r#"<a:tailEnd type="stealth" w="lg" len="sm"/>"#),
        "{ln}"
    );
    assert!(xml.contains(r#"w="38100""#), "{xml}");
    let again = read(&saved);
    let line = again.slides[0].shapes[i].line.unwrap();
    assert_eq!(line.color, [0, 0x80, 0, 0xFF]);
    assert_eq!(line.width, 38_100);
    assert_eq!(line.dash, Dash::Dash);
    assert_eq!(line.head, None);
    assert_eq!(line.tail.unwrap().kind, ArrowKind::Stealth);
    // Only the dash changes next: nothing but the dash is written.
    let mut presentation = read(&saved);
    presentation.slides[0].shapes[i].line.as_mut().unwrap().dash = Dash::SysDot;
    let third = save(saved.clone(), &presentation).unwrap();
    assert_eq!(
        text(&third, SLIDE),
        text(&saved, SLIDE).replace(r#"val="dash""#, r#"val="sysDot""#)
    );
}

#[test]
fn no_outline_and_an_outline_given_back() {
    let source = deck();
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    presentation.slides[0].shapes[i].line = None;
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(xml.contains("<a:ln><a:noFill/></a:ln>"), "{xml}");
    assert!(xml.contains("<p:style>"));
    assert_eq!(read(&saved).slides[0].shapes[i].line, None);
    // Back: the existing element gets its fill again.
    let mut presentation = read(&saved);
    presentation.slides[0].shapes[i].line = Some(Outline::new([1, 2, 3, 255], 25_400));
    let saved = save(saved, &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(!xml.contains("<a:ln><a:noFill/></a:ln>"), "{xml}");
    let line = read(&saved).slides[0].shapes[i].line.unwrap();
    assert_eq!((line.color, line.width), ([1, 2, 3, 255], 25_400));
}

#[test]
fn a_placeholder_without_properties_gets_them_made() {
    let source = blank::presentation(&NAMES);
    let mut presentation = read(&source);
    let before = presentation.slides[0].shapes.clone();
    let title = presentation.slides[0]
        .shapes
        .iter()
        .position(|s| !s.inherited && s.role == Role::Title)
        .unwrap();
    // Fill only: the element that was empty is opened, with no transform.
    presentation.slides[0].shapes[title].fill = Some(Fill::Solid([9, 9, 9, 255]));
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), [SLIDE]);
    let xml = text(&saved, SLIDE);
    assert!(xml.contains("<a:solidFill>"), "{xml}");
    assert!(!xml.contains("<a:xfrm rot"), "{xml}");
    assert!(xml.contains("<p:spPr><a:solidFill>"), "{xml}");
    // Turned: its transform is made from the frame the layout gives.
    presentation.slides[0].shapes[title].rotation = 15.0;
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(
        xml.contains(r#"<a:xfrm rot="900000"><a:off x="1524000" y="1122363"/>"#),
        "{xml}"
    );
    let again = read(&saved);
    assert_eq!(again.slides[0].shapes[title].frame, before[title].frame);
    assert_eq!(again.slides[0].shapes[title].rotation, 15.0);
    assert_eq!(
        again.slides[0].shapes[title].fill,
        Some(Fill::Solid([9, 9, 9, 255]))
    );
}

#[test]
fn new_shapes_of_each_kind_read_back_as_made() {
    let source = blank::presentation(&NAMES);
    let mut presentation = read(&source);
    let slide = &mut presentation.slides[0];
    let look = slide.look.clone();
    let mut made = Vec::new();
    for (n, geometry) in [
        Geometry::Rect,
        Geometry::RoundRect,
        Geometry::Ellipse,
        Geometry::Other("triangle".to_owned()),
        Geometry::Other("rightArrow".to_owned()),
    ]
    .into_iter()
    .enumerate()
    {
        let mut shape = Shape::new(
            Frame::new(100_000 * n as i64, 3_000_000, 900_000, 700_000),
            geometry,
            Role::Shape,
        );
        shape.fill = Some(Fill::Solid(look.accent));
        shape.line = Some(Outline::new(look.accent_line, 12_700));
        made.push(shape.geometry.clone());
        slide.shapes.push(shape);
    }
    let mut arrow = Shape::new(
        Frame::new(0, 5_000_000, 2_000_000, 0),
        Geometry::Line,
        Role::Shape,
    );
    let mut outline = Outline::new(look.accent, 12_700);
    outline.tail = Some(Arrow {
        kind: ArrowKind::Triangle,
        width: ArrowSize::Medium,
        length: ArrowSize::Medium,
    });
    arrow.line = Some(outline);
    slide.shapes.push(arrow);
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    // The default look is the theme's: no explicit colours for the shapes;
    // only the arrow's outline, which has an arrowhead, is written whole.
    assert_eq!(xml.matches("<a:solidFill><a:srgbClr").count(), 1, "{xml}");
    assert!(xml.contains(r#"prst="triangle""#) && xml.contains(r#"prst="rightArrow""#));
    assert!(xml.contains(r#"name="Right Arrow"#), "{xml}");
    let again = read(&saved);
    let new: Vec<&Shape> = again.slides[0]
        .shapes
        .iter()
        .filter(|s| !s.inherited)
        .skip(2)
        .collect();
    assert_eq!(new.len(), 6);
    for (shape, geometry) in new.iter().zip(&made) {
        assert_eq!(&shape.geometry, geometry);
        assert_eq!(shape.fill, Some(Fill::Solid(look.accent)));
        assert_eq!(shape.line.unwrap().width, 12_700);
    }
    assert_eq!(new[5].geometry, Geometry::Line);
    assert_eq!(new[5].line.unwrap().tail.unwrap().kind, ArrowKind::Triangle);
    assert_eq!(new[5].line.unwrap().head, None);
}

#[test]
fn a_new_shape_with_a_look_of_its_own_is_written_with_it() {
    let source = blank::presentation(&NAMES);
    let mut presentation = read(&source);
    let slide = &mut presentation.slides[0];
    let mut shape = Shape::new(
        Frame::new(1_000_000, 2_000_000, 3_000_000, 1_000_000),
        Geometry::Other("triangle".to_owned()),
        Role::Shape,
    );
    shape.fill = None;
    let mut line = Outline::new([0xAA, 0xBB, 0xCC, 0xFF], 50_800);
    line.dash = Dash::LongDash;
    shape.line = Some(line);
    shape.rotation = 45.0;
    shape.flip_v = true;
    slide.shapes.push(shape);
    let saved = save(source, &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(xml.contains(r#"<a:xfrm rot="2700000" flipV="1">"#), "{xml}");
    let again = read(&saved);
    let shape = again.slides[0]
        .shapes
        .iter()
        .rfind(|s| !s.inherited)
        .unwrap();
    assert_eq!(shape.geometry, Geometry::Other("triangle".to_owned()));
    assert_eq!(shape.fill, None);
    let line = shape.line.unwrap();
    assert_eq!(
        (line.color, line.width, line.dash),
        ([0xAA, 0xBB, 0xCC, 0xFF], 50_800, Dash::LongDash)
    );
    assert_eq!(
        (shape.rotation, shape.flip_v, shape.flip_h),
        (45.0, true, false)
    );
}

/// A deck whose first slide has a shape with the geometry and outline
/// given as XML.
fn with_shape(properties: &str) -> Presentation {
    let source = deck();
    let at = |xml: &str| {
        let start = xml.find("<p:spPr>").unwrap();
        (
            start,
            start + xml[start..].find("</p:spPr>").unwrap() + "</p:spPr>".len(),
        )
    };
    let edited = with_part(&source, SLIDE, |xml| {
        let (start, end) = at(&xml);
        format!(
            "{}<p:spPr><a:xfrm><a:off x=\"10\" y=\"20\"/><a:ext cx=\"300\" cy=\"400\"/></a:xfrm>{properties}</p:spPr>{}",
            &xml[..start],
            &xml[end..]
        )
    });
    read(&edited)
}

fn first_own_shape(presentation: &Presentation, n: usize) -> &Shape {
    &presentation.slides[0].shapes[own(presentation, n)]
}

#[test]
fn adjust_values_dashes_and_arrowheads_are_read() {
    let presentation = with_shape(
        r#"<a:prstGeom prst="roundRect"><a:avLst><a:gd name="adj" fmla="val 30000"/><a:gd name="x" fmla="*/ w 1 2"/></a:avLst></a:prstGeom>
        <a:ln w="25400"><a:solidFill><a:srgbClr val="112233"/></a:solidFill><a:prstDash val="sysDash"/><a:headEnd type="oval" w="sm" len="lg"/><a:tailEnd type="none"/></a:ln>"#,
    );
    let shape = first_own_shape(&presentation, 2);
    assert_eq!(shape.geometry, Geometry::RoundRect);
    // A number is kept; a formula is left to the default.
    assert_eq!(shape.adjust, vec![("adj".to_owned(), 30_000.0)]);
    let line = shape.line.unwrap();
    assert_eq!((line.width, line.dash), (25_400, Dash::SysDash));
    let head = line.head.unwrap();
    assert_eq!(
        (head.kind, head.width, head.length),
        (ArrowKind::Oval, ArrowSize::Small, ArrowSize::Large)
    );
    assert_eq!(line.tail, None);
}

#[test]
fn a_custom_dash_is_the_nearest_preset() {
    let presentation = with_shape(
        r#"<a:prstGeom prst="rect"/><a:ln w="12700"><a:solidFill><a:srgbClr val="000000"/></a:solidFill><a:custDash><a:ds d="100000" sp="300000"/></a:custDash></a:ln>"#,
    );
    assert_eq!(
        first_own_shape(&presentation, 2).line.unwrap().dash,
        Dash::Dot
    );
    let presentation = with_shape(
        r#"<a:prstGeom prst="rect"/><a:ln w="12700"><a:solidFill><a:srgbClr val="000000"/></a:solidFill><a:custDash><a:ds d="800000" sp="300000"/></a:custDash></a:ln>"#,
    );
    assert_eq!(
        first_own_shape(&presentation, 2).line.unwrap().dash,
        Dash::LongDash
    );
}

#[test]
fn custom_geometry_is_read_with_its_paths() {
    let presentation = with_shape(
        r#"<a:custGeom><a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst/><a:rect l="0" t="0" r="r" b="b"/><a:pathLst>
        <a:path w="100" h="50"><a:moveTo><a:pt x="0" y="0"/></a:moveTo><a:lnTo><a:pt x="100" y="0"/></a:lnTo><a:lnTo><a:pt x="50" y="50"/></a:lnTo><a:close/></a:path>
        <a:path w="100" h="50" fill="none"><a:moveTo><a:pt x="0" y="50"/></a:moveTo><a:cubicBezTo><a:pt x="10" y="0"/><a:pt x="20" y="0"/><a:pt x="30" y="50"/></a:cubicBezTo></a:path>
        </a:pathLst></a:custGeom><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill>"#,
    );
    let shape = first_own_shape(&presentation, 2);
    let Geometry::Custom(paths) = &shape.geometry else {
        panic!("{:?}", shape.geometry);
    };
    assert_eq!(paths.len(), 2);
    assert_eq!((paths[0].w, paths[0].h), (100.0, 50.0));
    assert!(paths[0].fill && !paths[1].fill);
    assert_eq!(paths[0].cmds.len(), 4);
    // A point that names a guide: drawn as the frame.
    let presentation = with_shape(
        r#"<a:custGeom><a:pathLst><a:path><a:moveTo><a:pt x="l" y="t"/></a:moveTo></a:path></a:pathLst></a:custGeom>"#,
    );
    assert_eq!(
        first_own_shape(&presentation, 2).geometry,
        Geometry::Other("custom".to_owned())
    );
}

#[test]
fn a_changed_fill_of_a_shape_with_custom_geometry_keeps_the_geometry() {
    let source = deck();
    let custom = r#"<a:custGeom><a:pathLst><a:path w="10" h="10"><a:moveTo><a:pt x="0" y="0"/></a:moveTo><a:lnTo><a:pt x="10" y="10"/></a:lnTo></a:path></a:pathLst></a:custGeom>"#;
    let edited = with_part(&source, SLIDE, |xml| {
        let first = xml.find("<a:prstGeom").unwrap();
        let end = first + xml[first..].find("</a:prstGeom>").unwrap() + "</a:prstGeom>".len();
        format!("{}{custom}{}", &xml[..first], &xml[end..])
    });
    let mut presentation = read(&edited);
    let i = own(&presentation, 2);
    assert!(matches!(
        presentation.slides[0].shapes[i].geometry,
        Geometry::Custom(_)
    ));
    presentation.slides[0].shapes[i].fill = None;
    let saved = save(edited, &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(xml.contains(custom), "{xml}");
    assert!(matches!(
        read(&saved).slides[0].shapes[i].geometry,
        Geometry::Custom(_)
    ));
}

/// The deck with `extra` (shape elements) put in the slide's tree.
fn with_extra(extra: &str) -> Vec<u8> {
    with_part(&deck(), SLIDE, |xml| {
        xml.replacen("</p:spTree>", &format!("{extra}</p:spTree>"), 1)
    })
}

#[test]
fn dash_and_arrowheads_come_from_the_themes_line_styles() {
    // The first line style of the theme is dashed and ends in an arrowhead;
    // the rectangle's style refers to it and its own properties say nothing.
    let source = with_part(&deck(), "ppt/theme/theme1.xml", |xml| {
        let at = xml.find("<a:lnStyleLst>").unwrap();
        let end = at + xml[at..].find("</a:ln>").unwrap();
        format!(
            "{}<a:prstDash val=\"dash\"/><a:tailEnd type=\"triangle\"/>{}",
            &xml[..end],
            &xml[end..]
        )
    });
    let source = with_part(&source, SLIDE, |xml| {
        xml.replacen("<a:lnRef idx=\"2\">", "<a:lnRef idx=\"1\">", 1)
    });
    let presentation = read(&source);
    let line = first_own_shape(&presentation, 2).line.unwrap();
    assert_eq!(line.dash, Dash::Dash);
    assert_eq!(line.tail.unwrap().kind, ArrowKind::Triangle);
    // Not edited: written back as it was.
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), Vec::<String>::new());
}

#[test]
fn a_dashed_cell_border_is_read_and_kept() {
    let table = r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="50" name="T"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="0" y="0"/><a:ext cx="1000000" cy="500000"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblGrid><a:gridCol w="1000000"/></a:tblGrid><a:tr h="500000"><a:tc><a:txBody><a:bodyPr/><a:p/></a:txBody><a:tcPr><a:lnL w="12700"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill><a:prstDash val="dash"/></a:lnL></a:tcPr></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>"#;
    let source = with_extra(table);
    let presentation = read(&source);
    let shape = presentation.slides[0]
        .shapes
        .iter()
        .find(|s| s.role == Role::Table)
        .unwrap();
    let border = shape.table.as_ref().unwrap().rows[0].cells[0].borders[0].unwrap();
    assert_eq!(
        (border.color, border.dash),
        ([0xFF, 0, 0, 0xFF], Dash::Dash)
    );
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), Vec::<String>::new());
}

#[test]
fn a_shape_in_a_group_can_turn_and_only_its_own_transform_changes() {
    let group = r#"<p:grpSp><p:nvGrpSpPr><p:cNvPr id="60" name="G"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="1000" y="2000"/><a:ext cx="2000" cy="1000"/><a:chOff x="0" y="0"/><a:chExt cx="1000" cy="1000"/></a:xfrm></p:grpSpPr><p:sp><p:nvSpPr><p:cNvPr id="61" name="C"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="500" y="500"/><a:ext cx="100" cy="200"/></a:xfrm><a:prstGeom prst="rect"/></p:spPr></p:sp></p:grpSp>"#;
    let source = with_extra(group);
    let mut presentation = read(&source);
    let i = presentation.slides[0]
        .shapes
        .iter()
        .position(|s| s.source.as_ref().is_some_and(|src| src.group.is_some()))
        .unwrap();
    let frame = presentation.slides[0].shapes[i].frame;
    presentation.slides[0].shapes[i].rotation = 45.0;
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(
        xml.contains(r#"<a:xfrm rot="2700000"><a:off x="500" y="500"/><a:ext cx="100" cy="200"/>"#),
        "{xml}"
    );
    // The group's own transform is as it was.
    assert!(
        xml.contains(r#"<a:xfrm><a:off x="1000" y="2000"/><a:ext cx="2000" cy="1000"/><a:chOff"#)
    );
    let again = read(&saved);
    assert_eq!(again.slides[0].shapes[i].frame, frame);
    assert_eq!(again.slides[0].shapes[i].rotation, 45.0);
}
