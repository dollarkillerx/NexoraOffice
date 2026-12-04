//! Saving the fills a person can set (gradients of every kind, picture
//! fills, in shapes, table cells and backgrounds) and outer shadows: only the
//! fill or shadow element of the shape that changed is written, what the file
//! had in it (scheme colours, other effects, attributes) stays, media parts
//! and relationships are right, and the file reads back as the model.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::sync::Arc;

use aster_ooxml::pptx_save::{blank, save};
use aster_ooxml::{FormatCodec, Pptx};
use aster_slides::{
    ArrowSize, Fill, FocusPlace, Frame, Geometry, Gradient, GradientKind, Outline, PictureFill,
    PictureMode, Presentation, Role, Shadow, ShadowPreset, Shape, Tile,
};

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];
const SLIDE: &str = "ppt/slides/slide1.xml";
const SLIDE_RELS: &str = "ppt/slides/_rels/slide1.xml.rels";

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

fn rebuilt(bytes: &[u8], part: &str, edit: impl Fn(String) -> String) -> Vec<u8> {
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

/// A deck whose first slide has a rectangle, as this program saves it.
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
    save(source, &presentation).unwrap()
}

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

/// The deck whose rectangle has this `spPr` content after its geometry (and
/// a style, as PowerPoint writes it, when `style` is given).
fn with_sp_pr(properties: &str, style: Option<&str>) -> Vec<u8> {
    let source = deck();
    rebuilt(&source, SLIDE, |xml| {
        let start = xml.find("<p:spPr>").unwrap();
        let end = start + xml[start..].find("</p:spPr>").unwrap() + "</p:spPr>".len();
        let mut xml = format!(
            "{}<p:spPr><a:xfrm><a:off x=\"10\" y=\"20\"/><a:ext cx=\"3000000\" cy=\"1000000\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>{properties}</p:spPr>{}",
            &xml[..start],
            &xml[end..]
        );
        if let Some(style) = style {
            let at = xml.find("<p:style>").unwrap();
            let close = at + xml[at..].find("</p:style>").unwrap() + "</p:style>".len();
            xml = format!("{}{style}{}", &xml[..at], &xml[close..]);
        }
        xml
    })
}

/// `xml` without the first element that starts with `open` and ends with `close`.
fn without(xml: &str, open: &str, close: &str) -> String {
    let start = xml.find(open).unwrap_or_else(|| panic!("{open} in {xml}"));
    let end = start + xml[start..].find(close).unwrap() + close.len();
    format!("{}{}", &xml[..start], &xml[end..])
}

fn png(tag: u8) -> Arc<[u8]> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend_from_slice(&[tag; 24]);
    Arc::from(bytes)
}

/// A table of one row and two cells, as PowerPoint writes it.
const TABLE: &str = r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="40" name="Table 39"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp="1"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="1000000" y="2000000"/><a:ext cx="4000000" cy="400000"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblPr firstRow="1" bandRow="1"><a:tableStyleId>{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}</a:tableStyleId></a:tblPr><a:tblGrid><a:gridCol w="2000000"/><a:gridCol w="2000000"/></a:tblGrid><a:tr h="400000"><a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" dirty="0"/><a:t>A</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc><a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" dirty="0"/><a:t>B</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc></a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>"#;

const GRADIENT: &str = r#"<a:gradFill flip="none" rotWithShape="0"><a:gsLst><a:gs pos="0"><a:schemeClr val="accent2"><a:lumMod val="75000"/></a:schemeClr></a:gs><a:gs pos="100000"><a:srgbClr val="00FF00"><a:alpha val="50000"/></a:srgbClr></a:gs></a:gsLst><a:lin ang="5400000" scaled="1"/><a:tileRect/></a:gradFill>"#;

fn gradient_deck() -> Vec<u8> {
    with_sp_pr(GRADIENT, None)
}

fn gradient_of(presentation: &Presentation, i: usize) -> Gradient {
    match &presentation.slides[0].shapes[i].fill {
        Some(Fill::Gradient(g)) => g.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn another_kind_keeps_the_file_s_colours_and_attributes() {
    let source = gradient_deck();
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    let mut gradient = gradient_of(&presentation, i);
    gradient = gradient.with_kind(GradientKind::Radial);
    gradient.focus = FocusPlace::TopRight.focus();
    presentation.slides[0].shapes[i].fill = Some(Fill::Gradient(gradient.clone()));
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), [SLIDE]);
    let xml = text(&saved, SLIDE);
    // The scheme colour and its adjustment, the attributes and the
    // `a:tileRect` stay; the direction is a path now.
    assert!(
        xml.contains(r#"<a:gradFill flip="none" rotWithShape="0"><a:gsLst><a:gs pos="0"><a:schemeClr val="accent2"><a:lumMod val="75000"/></a:schemeClr></a:gs><a:gs pos="100000"><a:srgbClr val="00FF00"><a:alpha val="50000"/></a:srgbClr></a:gs></a:gsLst><a:path path="circle"><a:fillToRect l="100000" t="0" r="0" b="100000"/></a:path><a:tileRect/></a:gradFill>"#),
        "{xml}"
    );
    // Nothing else of the shape changed.
    let before = text(&source, SLIDE);
    assert_eq!(
        without(&before, "<a:gradFill", "</a:gradFill>"),
        without(&xml, "<a:gradFill", "</a:gradFill>")
    );
    let back = read(&saved);
    // `scaled` belongs to `a:lin`: a path gradient has none.
    assert_eq!(
        gradient_of(&back, i),
        Gradient {
            scaled: false,
            ..gradient
        }
    );
    // Saving again changes nothing.
    let again = save(saved.clone(), &back).unwrap();
    assert!(changed(&saved, &again).is_empty());
}

#[test]
fn only_the_angle_changes_the_lin_element() {
    let source = gradient_deck();
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    let mut gradient = gradient_of(&presentation, i);
    gradient.angle = 45.0;
    presentation.slides[0].shapes[i].fill = Some(Fill::Gradient(gradient));
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(
        xml.contains(r#"<a:lin ang="2700000" scaled="1"/><a:tileRect/>"#),
        "{xml}"
    );
    // The stops are byte for byte as they were.
    assert!(xml.contains(
        r#"<a:gs pos="0"><a:schemeClr val="accent2"><a:lumMod val="75000"/></a:schemeClr></a:gs>"#
    ));
    assert!(xml.contains(r#"rotWithShape="0""#));
}

#[test]
fn turning_with_the_shape_and_scaling_change_only_their_attributes() {
    let source = gradient_deck();
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    let mut gradient = gradient_of(&presentation, i);
    gradient.rotate_with_shape = true;
    gradient.scaled = false;
    presentation.slides[0].shapes[i].fill = Some(Fill::Gradient(gradient));
    let saved = save(source, &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(
        xml.contains(r#"<a:gradFill flip="none" rotWithShape="1">"#),
        "{xml}"
    );
    assert!(
        xml.contains(r#"<a:lin ang="5400000" scaled="0"/>"#),
        "{xml}"
    );
}

#[test]
fn stops_are_added_in_order_of_position_and_old_colours_are_found_again() {
    let source = gradient_deck();
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    let mut gradient = gradient_of(&presentation, i);
    let accent = gradient.stops[0].1;
    // A new stop in the middle, and the first colour moved to 10 %.
    gradient.stops.insert(1, (0.5, [255, 0, 0, 255]));
    gradient.stops[0].0 = 0.1;
    presentation.slides[0].shapes[i].fill = Some(Fill::Gradient(gradient.clone()));
    let saved = save(source, &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    let first = xml
        .find(r#"<a:gs pos="10000"><a:schemeClr val="accent2">"#)
        .unwrap();
    let middle = xml
        .find(r#"<a:gs pos="50000"><a:srgbClr val="FF0000"></a:srgbClr></a:gs>"#)
        .unwrap();
    let last = xml
        .find(r#"<a:gs pos="100000"><a:srgbClr val="00FF00">"#)
        .unwrap();
    assert!(first < middle && middle < last, "{xml}");
    let back = read(&saved);
    let again = gradient_of(&back, i);
    assert_eq!(again.stops.len(), 3);
    assert_eq!(again.stops[0], (0.1, accent));
    assert_eq!(again.stops[2].1, [0, 255, 0, 128]);
}

#[test]
fn a_stop_s_transparency_sets_only_its_alpha() {
    let source = gradient_deck();
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    let mut gradient = gradient_of(&presentation, i);
    gradient.stops[0].1[3] = 64;
    presentation.slides[0].shapes[i].fill = Some(Fill::Gradient(gradient));
    let saved = save(source, &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(
        xml.contains(r#"<a:schemeClr val="accent2"><a:alpha val="25098"/></a:schemeClr>"#)
            || xml.contains(r#"<a:schemeClr val="accent2"><a:lumMod val="75000"/><a:alpha val="25098"/></a:schemeClr>"#),
        "{xml}"
    );
}

#[test]
fn a_solid_scheme_colour_lends_itself_to_the_stop_of_the_same_colour() {
    let source = with_sp_pr(
        r#"<a:solidFill><a:schemeClr val="accent4"><a:lumMod val="60000"/></a:schemeClr></a:solidFill>"#,
        None,
    );
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    let Some(Fill::Solid(colour)) = presentation.slides[0].shapes[i].fill else {
        panic!()
    };
    let gradient = Gradient::linear(vec![(0.0, colour), (1.0, [1, 2, 3, 255])], 0.0);
    presentation.slides[0].shapes[i].fill = Some(Fill::Gradient(gradient));
    let saved = save(source, &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(
        xml.contains(r#"<a:gs pos="0"><a:schemeClr val="accent4"><a:lumMod val="60000"/></a:schemeClr></a:gs>"#),
        "{xml}"
    );
    assert!(
        xml.contains(r#"<a:srgbClr val="010203"/>"#)
            || xml.contains(r#"<a:srgbClr val="010203"></a:srgbClr>"#)
    );
}

#[test]
fn the_other_gradient_kinds_are_written_and_read_back() {
    for kind in [
        GradientKind::Linear,
        GradientKind::Radial,
        GradientKind::Rectangular,
        GradientKind::Path,
    ] {
        let source = deck();
        let mut presentation = read(&source);
        let i = own(&presentation, 2);
        let mut gradient = Gradient::linear(
            vec![
                (0.0, [10, 20, 30, 255]),
                (0.4, [40, 50, 60, 200]),
                (1.0, [70, 80, 90, 255]),
            ],
            30.0,
        )
        .with_kind(kind);
        gradient.focus = FocusPlace::BottomLeft.focus();
        gradient.rotate_with_shape = false;
        presentation.slides[0].shapes[i].fill = Some(Fill::Gradient(gradient.clone()));
        let saved = save(source, &presentation).unwrap();
        let back = read(&saved);
        let read_back = gradient_of(&back, i);
        assert_eq!(read_back.kind(), kind);
        assert_eq!(read_back.stops, gradient.stops);
        assert!(!read_back.rotate_with_shape);
        if kind != GradientKind::Linear {
            assert_eq!(read_back.focus, gradient.focus);
        } else {
            assert_eq!(read_back.angle, 30.0);
        }
    }
}

#[test]
fn a_gradient_in_a_table_cell_is_written_and_read_back() {
    let table = TABLE;
    let blank = blank::presentation(&NAMES);
    let source = rebuilt(&blank, SLIDE, |xml| {
        let at = xml.rfind("</p:spTree>").unwrap();
        format!("{}{table}{}", &xml[..at], &xml[at..])
    });
    let mut presentation = read(&source);
    let gradient = Gradient::linear(vec![(0.0, [1, 2, 3, 255]), (1.0, [4, 5, 6, 128])], 90.0)
        .with_kind(GradientKind::Radial);
    {
        let shape = presentation.slides[0]
            .shapes
            .iter_mut()
            .find(|s| s.table.is_some())
            .unwrap();
        let table = shape.table.as_mut().unwrap();
        let range = aster_slides::CellRange::new((0, 0), (0, 0));
        assert!(table.set_fill(range, Some(Some(Fill::Gradient(gradient.clone())))));
    }
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), [SLIDE]);
    let xml = text(&saved, SLIDE);
    assert!(xml.contains(r#"<a:path path="circle">"#), "{xml}");
    let back = read(&saved);
    let cell = back.slides[0]
        .shapes
        .iter()
        .find_map(|s| s.table.as_ref())
        .unwrap()
        .cell((0, 0))
        .unwrap()
        .clone();
    assert_eq!(cell.own_fill, Some(Some(Fill::Gradient(gradient))));
}

// --- Pictures ---

fn picture_fill(tag: u8) -> PictureFill {
    PictureFill::new(png(tag))
}

#[test]
fn a_picture_fill_is_a_blip_fill_with_a_media_part_and_a_relationship() {
    let source = deck();
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    let mut fill = picture_fill(7);
    fill.alpha = 0.5;
    presentation.slides[0].shapes[i].fill = Some(Fill::Picture(fill.clone()));
    let saved = save(source.clone(), &presentation).unwrap();
    let all = parts(&saved);
    let media: Vec<&String> = all.keys().filter(|n| n.starts_with("ppt/media/")).collect();
    assert_eq!(media.len(), 1, "{media:?}");
    assert_eq!(all[media[0]], fill.image.to_vec());
    let rels = text(&saved, SLIDE_RELS);
    assert!(rels.contains("../media/image1.png"), "{rels}");
    assert!(rels.contains("/relationships/image"), "{rels}");
    let types = text(&saved, "[Content_Types].xml");
    assert!(types.contains(r#"Extension="png""#), "{types}");
    let xml = text(&saved, SLIDE);
    assert!(
        xml.contains(r#"<a:blipFill dpi="0" rotWithShape="1"><a:blip xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:embed="rId"#),
        "{xml}"
    );
    assert!(xml.contains(r#"<a:alphaModFix amt="50000"/>"#), "{xml}");
    assert!(
        xml.contains("<a:stretch><a:fillRect/></a:stretch>"),
        "{xml}"
    );
    // It reads back, and a second save changes nothing.
    let back = read(&saved);
    assert_eq!(back.slides[0].shapes[i].fill, Some(Fill::Picture(fill)));
    let again = save(saved.clone(), &back).unwrap();
    assert!(changed(&saved, &again).is_empty());
}

#[test]
fn the_same_picture_on_two_shapes_is_stored_once() {
    let source = deck();
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    let mut second = presentation.slides[0].shapes[i].clone();
    second.source = None;
    second.frame.y += 2_000_000;
    presentation.slides[0].shapes.push(second);
    for shape in presentation.slides[0]
        .shapes
        .iter_mut()
        .filter(|s| !s.inherited)
    {
        shape.fill = Some(Fill::Picture(picture_fill(9)));
    }
    let saved = save(source, &presentation).unwrap();
    let all = parts(&saved);
    assert_eq!(
        all.keys().filter(|n| n.starts_with("ppt/media/")).count(),
        1
    );
    let rels = text(&saved, SLIDE_RELS);
    assert_eq!(rels.matches("../media/image1.png").count(), 1, "{rels}");
    let xml = text(&saved, SLIDE);
    assert_eq!(xml.matches("<a:blipFill").count(), 4, "{xml}");
    let back = read(&saved);
    let fills: Vec<_> = back.slides[0]
        .shapes
        .iter()
        .filter(|s| !s.inherited)
        .map(|s| s.fill.clone())
        .collect();
    assert!(
        fills
            .iter()
            .all(|f| matches!(f, Some(Fill::Picture(p)) if *p.image == *png(9)))
    );
}

#[test]
fn tiling_and_transparency_change_only_the_parts_of_the_blip_fill_they_name() {
    let source = deck();
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    presentation.slides[0].shapes[i].fill = Some(Fill::Picture(picture_fill(3)));
    let first = save(source, &presentation).unwrap();

    let mut presentation = read(&first);
    let Some(Fill::Picture(fill)) = presentation.slides[0].shapes[i].fill.as_mut() else {
        panic!()
    };
    fill.mode = PictureMode::Tile(Tile {
        offset: (1_000, 2_000),
        scale: (0.5, 2.0),
        flip: (true, false),
        align: (0.5, 0.5),
    });
    fill.alpha = 0.25;
    let wanted = fill.clone();
    let second = save(first.clone(), &presentation).unwrap();
    assert_eq!(changed(&first, &second), [SLIDE]);
    let xml = text(&second, SLIDE);
    assert!(
        xml.contains(r#"<a:tile tx="1000" ty="2000" sx="50000" sy="200000" flip="x" algn="ctr"/>"#),
        "{xml}"
    );
    assert!(xml.contains(r#"<a:alphaModFix amt="25000"/>"#), "{xml}");
    assert!(!xml.contains("<a:stretch>"), "{xml}");
    // No new media part or relationship: the file's own are used.
    assert_eq!(
        parts(&second)
            .keys()
            .filter(|n| n.starts_with("ppt/media/"))
            .count(),
        1
    );
    let back = read(&second);
    assert_eq!(back.slides[0].shapes[i].fill, Some(Fill::Picture(wanted)));
    // Back to stretched and opaque.
    let mut presentation = read(&second);
    let Some(Fill::Picture(fill)) = presentation.slides[0].shapes[i].fill.as_mut() else {
        panic!()
    };
    fill.mode = PictureMode::default();
    fill.alpha = 1.0;
    let third = save(second, &presentation).unwrap();
    let xml = text(&third, SLIDE);
    assert!(
        xml.contains("<a:stretch><a:fillRect/></a:stretch>"),
        "{xml}"
    );
    assert!(
        !xml.contains("alphaModFix") && !xml.contains("<a:tile "),
        "{xml}"
    );
}

#[test]
fn a_picture_no_shape_uses_any_more_is_not_written() {
    // Set and undone before saving: the model has no picture.
    let source = deck();
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    presentation.slides[0].shapes[i].fill = Some(Fill::Picture(picture_fill(5)));
    presentation.slides[0].shapes[i].fill = Some(Fill::Solid([1, 2, 3, 255]));
    let saved = save(source, &presentation).unwrap();
    assert!(parts(&saved).keys().all(|n| !n.starts_with("ppt/media/")));
    assert!(!text(&saved, SLIDE_RELS).contains("media"));
    // A deleted shape with a picture fill: the same.
    let source = deck();
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    presentation.slides[0].shapes[i].fill = Some(Fill::Picture(picture_fill(5)));
    presentation.slides[0].shapes.remove(i);
    let saved = save(source, &presentation).unwrap();
    assert!(parts(&saved).keys().all(|n| !n.starts_with("ppt/media/")));
}

#[test]
fn a_shape_with_a_picture_fill_pasted_into_another_deck_takes_the_picture_along() {
    let source = deck();
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    presentation.slides[0].shapes[i].fill = Some(Fill::Picture(picture_fill(8)));
    let shape = aster_slides::clip::as_new_shape(&presentation.slides[0].shapes[i]);
    assert!(aster_slides::clip::can_write_as_new(&shape));

    let other = blank::presentation(&NAMES);
    let mut target = read(&other);
    target.slides[0].shapes.push(shape);
    let saved = save(other, &target).unwrap();
    let all = parts(&saved);
    assert_eq!(
        all.keys().filter(|n| n.starts_with("ppt/media/")).count(),
        1
    );
    let back = read(&saved);
    let pasted = back.slides[0]
        .shapes
        .iter()
        .rfind(|s| !s.inherited)
        .unwrap();
    assert!(matches!(&pasted.fill, Some(Fill::Picture(p)) if *p.image == *png(8)));
}

#[test]
fn a_picture_fill_in_a_table_cell_is_written() {
    let table = TABLE;
    let blank = blank::presentation(&NAMES);
    let source = rebuilt(&blank, SLIDE, |xml| {
        let at = xml.rfind("</p:spTree>").unwrap();
        format!("{}{table}{}", &xml[..at], &xml[at..])
    });
    let mut presentation = read(&source);
    let shape = presentation.slides[0]
        .shapes
        .iter_mut()
        .find(|s| s.table.is_some())
        .unwrap();
    let range = aster_slides::CellRange::new((0, 0), (0, 0));
    assert!(
        shape
            .table
            .as_mut()
            .unwrap()
            .set_fill(range, Some(Some(Fill::Picture(picture_fill(4)))))
    );
    let saved = save(source.clone(), &presentation).unwrap();
    let all = parts(&saved);
    assert_eq!(
        all.keys().filter(|n| n.starts_with("ppt/media/")).count(),
        1
    );
    let xml = text(&saved, SLIDE);
    assert!(xml.contains("<a:tcPr"), "{xml}");
    assert!(xml.contains("<a:blipFill"), "{xml}");
    assert!(xml.contains("<a:stretch>"), "{xml}");
    assert!(text(&saved, SLIDE_RELS).contains("../media/image1.png"));
    let back = read(&saved);
    let cell = back.slides[0]
        .shapes
        .iter()
        .find_map(|s| s.table.as_ref())
        .unwrap()
        .cell((0, 0))
        .unwrap()
        .clone();
    match cell.own_fill {
        Some(Some(Fill::Picture(read_back))) => {
            assert_eq!(read_back.image, picture_fill(4).image);
        }
        other => panic!("the cell lost its picture: {other:?}"),
    }
}

#[test]
fn a_picture_background_with_a_tile_is_written() {
    let source = deck();
    let mut presentation = read(&source);
    let mut fill = picture_fill(6);
    fill.mode = PictureMode::Tile(Tile::default());
    presentation.slides[0].background_own = true;
    presentation.slides[0].background = Some(Fill::Picture(fill.clone()));
    let saved = save(source, &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(xml.contains("<p:bg><p:bgPr><a:blipFill"), "{xml}");
    assert!(xml.contains("<a:tile "), "{xml}");
    let back = read(&saved);
    assert_eq!(back.slides[0].background, Some(Fill::Picture(fill)));
}

// --- Shadows ---

const GLOW: &str =
    r#"<a:glow rad="63500"><a:srgbClr val="FF0000"><a:alpha val="40000"/></a:srgbClr></a:glow>"#;
const OUTER: &str = r#"<a:outerShdw blurRad="50800" dist="38100" dir="2700000" algn="tl" rotWithShape="0"><a:schemeClr val="tx1"><a:alpha val="40000"/></a:schemeClr></a:outerShdw>"#;
const SOFT: &str = r#"<a:softEdge rad="12700"/>"#;

fn shadow_deck(effects: &str, style: Option<&str>) -> Vec<u8> {
    with_sp_pr(
        &format!(
            r#"<a:solidFill><a:srgbClr val="112233"/></a:solidFill><a:effectLst>{effects}</a:effectLst>"#
        ),
        style,
    )
}

fn shadow_of(presentation: &Presentation, i: usize) -> Option<Shadow> {
    presentation.slides[0].shapes[i].shadow
}

#[test]
fn changing_the_shadow_keeps_the_other_effects_and_the_files_own_attributes() {
    let source = shadow_deck(&format!("{GLOW}{OUTER}{SOFT}"), None);
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    let was = shadow_of(&presentation, i).unwrap();
    assert_eq!(was.blur, 50_800);
    let mut wanted = was;
    wanted.blur = 101_600;
    wanted.direction = 90.0;
    presentation.slides[0].shapes[i].shadow = Some(wanted);
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), [SLIDE]);
    let xml = text(&saved, SLIDE);
    assert!(xml.contains(GLOW) && xml.contains(SOFT), "{xml}");
    assert!(
        xml.contains(r#"<a:outerShdw blurRad="101600" dist="38100" dir="5400000" algn="tl" rotWithShape="0"><a:schemeClr val="tx1"><a:alpha val="40000"/></a:schemeClr></a:outerShdw>"#),
        "{xml}"
    );
    // Glow, shadow, soft edge: the schema's order.
    assert!(xml.find("<a:glow").unwrap() < xml.find("<a:outerShdw").unwrap());
    assert!(xml.find("<a:outerShdw").unwrap() < xml.find("<a:softEdge").unwrap());
    assert_eq!(shadow_of(&read(&saved), i), Some(wanted));
}

#[test]
fn a_new_colour_replaces_the_colour_element_and_the_same_colour_keeps_it() {
    let source = shadow_deck(OUTER, None);
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    let was = shadow_of(&presentation, i).unwrap();
    // Only the transparency: the scheme colour stays.
    let mut wanted = was;
    wanted.color[3] = 200;
    presentation.slides[0].shapes[i].shadow = Some(wanted);
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(
        xml.contains(r#"<a:schemeClr val="tx1"><a:alpha val="78431"/></a:schemeClr>"#),
        "{xml}"
    );
    // Another colour.
    let mut other = was;
    other.color = [255, 0, 0, 255];
    presentation.slides[0].shapes[i].shadow = Some(other);
    let saved = save(source, &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(
        xml.contains(r#"<a:srgbClr val="FF0000"/>"#)
            || xml.contains(r#"<a:srgbClr val="FF0000"></a:srgbClr>"#),
        "{xml}"
    );
    assert!(!xml.contains("schemeClr val=\"tx1\""));
}

#[test]
fn a_shadow_is_added_to_the_effects_the_file_has() {
    let source = shadow_deck(GLOW, None);
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    assert_eq!(shadow_of(&presentation, i), None);
    let preset = ShadowPreset::BottomRight.shadow();
    presentation.slides[0].shapes[i].shadow = Some(preset);
    let saved = save(source, &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(xml.contains(GLOW), "{xml}");
    assert!(xml.find("<a:glow").unwrap() < xml.find("<a:outerShdw").unwrap());
    assert_eq!(shadow_of(&read(&saved), i), Some(preset));
}

#[test]
fn taking_the_shadow_away_removes_only_the_outer_shadow() {
    let source = shadow_deck(&format!("{GLOW}{OUTER}"), None);
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    presentation.slides[0].shapes[i].shadow = None;
    let saved = save(source, &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(
        xml.contains(&format!("<a:effectLst>{GLOW}</a:effectLst>")),
        "{xml}"
    );
    assert!(!xml.contains("outerShdw"));
    assert_eq!(shadow_of(&read(&saved), i), None);
}

#[test]
fn a_list_left_empty_is_taken_out_unless_the_style_has_an_effect() {
    let source = shadow_deck(OUTER, None);
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    presentation.slides[0].shapes[i].shadow = None;
    let saved = save(source, &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(!xml.contains("effectLst"), "{xml}");

    let styled = r#"<p:style><a:lnRef idx="2"><a:schemeClr val="accent1"/></a:lnRef><a:fillRef idx="1"><a:schemeClr val="accent1"/></a:fillRef><a:effectRef idx="2"><a:schemeClr val="accent1"/></a:effectRef><a:fontRef idx="minor"/></p:style>"#;
    let source = shadow_deck(OUTER, Some(styled));
    let mut presentation = read(&source);
    presentation.slides[0].shapes[i].shadow = None;
    let saved = save(source, &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(xml.contains("<a:effectLst/>"), "{xml}");
    assert!(!xml.contains("outerShdw"));
}

#[test]
fn an_unchanged_shadow_keeps_its_bytes_whatever_else_changes() {
    let source = shadow_deck(&format!("{GLOW}{OUTER}"), None);
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    presentation.slides[0].shapes[i].frame.x += 1_000;
    let saved = save(source, &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(xml.contains(&format!("{GLOW}{OUTER}")), "{xml}");
}

#[test]
fn a_shadow_on_a_new_shape_and_a_picture_is_written_whole() {
    let source = blank::presentation(&NAMES);
    let mut presentation = read(&source);
    let mut shape = Shape::new(
        Frame::new(500_000, 500_000, 2_000_000, 1_000_000),
        Geometry::Rect,
        Role::Shape,
    );
    shape.fill = Some(Fill::Solid([1, 2, 3, 255]));
    shape.shadow = Some(ShadowPreset::Left.shadow());
    presentation.slides[0].shapes.push(shape);
    let saved = save(source, &presentation).unwrap();
    let back = read(&saved);
    let found = back.slides[0]
        .shapes
        .iter()
        .rfind(|s| !s.inherited)
        .unwrap();
    assert_eq!(found.shadow, Some(ShadowPreset::Left.shadow()));
}

// --- Arrowheads ---

#[test]
fn the_width_and_the_length_of_an_arrowhead_are_written_apart() {
    let source = with_sp_pr(
        r#"<a:ln w="12700"><a:solidFill><a:srgbClr val="112233"/></a:solidFill><a:headEnd type="triangle" w="sm" len="sm"/><a:tailEnd type="arrow" w="med" len="med"/></a:ln>"#,
        None,
    );
    let mut presentation = read(&source);
    let i = own(&presentation, 2);
    let line = presentation.slides[0].shapes[i].line.as_mut().unwrap();
    line.head.as_mut().unwrap().width = ArrowSize::Large;
    line.tail.as_mut().unwrap().length = ArrowSize::Small;
    let saved = save(source, &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(
        xml.contains(r#"<a:headEnd type="triangle" w="lg" len="sm"/>"#),
        "{xml}"
    );
    assert!(
        xml.contains(r#"<a:tailEnd type="arrow" w="med" len="sm"/>"#),
        "{xml}"
    );
    let back = read(&saved);
    let line = back.slides[0].shapes[i].line.unwrap();
    assert_eq!(line.head.unwrap().width, ArrowSize::Large);
    assert_eq!(line.head.unwrap().length, ArrowSize::Small);
    assert_eq!(line.tail.unwrap().width, ArrowSize::Medium);
    assert_eq!(line.tail.unwrap().length, ArrowSize::Small);
}
