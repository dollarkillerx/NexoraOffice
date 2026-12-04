//! Saving several kinds of change on one shape, and copies of tables and
//! slides with tables: the four parts of Slides batch 2 write into the same
//! element and must not undo each other.

mod common;

use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use std::sync::Arc;

use aster_ooxml::pptx_save::{blank, save};
use aster_ooxml::{FormatCodec, Pptx};
use aster_slides::edit::TextPos;
use aster_slides::table::{TableStyle, new_table_shape};
use aster_slides::{Anchor, Fill, Frame, Geometry, Outline, Presentation, Role, Shape, Table};
use common::package;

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

/// A table with the extension ids PowerPoint writes: a creation id on the
/// frame, a row id on each row and a column id on each column.
const TABLE: &str = r#"<p:graphicFrame>
  <p:nvGraphicFramePr><p:cNvPr id="40" name="Table 39"><a:extLst><a:ext uri="{FF2B5EF4-FFF2-40B4-BE49-F238E27FC236}"><a16:creationId xmlns:a16="http://schemas.microsoft.com/office/drawing/2014/main" id="{11111111-2222-4333-8444-555555555555}"/></a:ext></a:extLst></p:cNvPr><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp="1"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr>
  <p:xfrm><a:off x="1000000" y="2000000"/><a:ext cx="4000000" cy="800000"/></p:xfrm>
  <a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table">
    <a:tbl>
      <a:tblPr firstRow="1" bandRow="1"><a:tableStyleId>{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}</a:tableStyleId></a:tblPr>
      <a:tblGrid>
        <a:gridCol w="2000000"><a:extLst><a:ext uri="{9D8B030D-6E8A-4147-A177-3AD203B41FA5}"><a16:colId xmlns:a16="http://schemas.microsoft.com/office/drawing/2014/main" val="100"/></a:ext></a:extLst></a:gridCol>
        <a:gridCol w="2000000"><a:extLst><a:ext uri="{9D8B030D-6E8A-4147-A177-3AD203B41FA5}"><a16:colId xmlns:a16="http://schemas.microsoft.com/office/drawing/2014/main" val="101"/></a:ext></a:extLst></a:gridCol>
      </a:tblGrid>
      <a:tr h="400000">
        <a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" dirty="0"/><a:t>Name</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc>
        <a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" dirty="0"/><a:t>Year</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc>
        <a:extLst><a:ext uri="{0D108BD9-81ED-4DB2-BD59-A6C34878D82A}"><a16:rowId xmlns:a16="http://schemas.microsoft.com/office/drawing/2014/main" val="200"/></a:ext></a:extLst>
      </a:tr>
      <a:tr h="400000">
        <a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" dirty="0"/><a:t>A</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc>
        <a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr lang="en-US" dirty="0"/><a:t>B</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc>
        <a:extLst><a:ext uri="{0D108BD9-81ED-4DB2-BD59-A6C34878D82A}"><a16:rowId xmlns:a16="http://schemas.microsoft.com/office/drawing/2014/main" val="201"/></a:ext></a:extLst>
      </a:tr>
    </a:tbl>
  </a:graphicData></a:graphic>
</p:graphicFrame>
"#;

fn deck() -> Vec<u8> {
    let blank = blank::presentation(&NAMES);
    let mut all = parts(&blank);
    let slide = String::from_utf8(all["ppt/slides/slide1.xml"].clone()).unwrap();
    let at = slide.rfind("</p:spTree>").unwrap();
    let slide = format!("{}{TABLE}{}", &slide[..at], &slide[at..]);
    all.insert("ppt/slides/slide1.xml".into(), slide.into_bytes());
    let list: Vec<(&str, &[u8])> = all
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();
    package(&list)
}

fn table_index(presentation: &Presentation) -> usize {
    presentation.slides[0]
        .shapes
        .iter()
        .position(|s| s.table.is_some())
        .unwrap()
}

#[test]
fn a_table_moved_resized_typed_into_and_filled_is_one_clean_save() {
    let source = deck();
    let mut presentation = read(&source);
    let at = table_index(&presentation);
    {
        let shape = &mut presentation.slides[0].shapes[at];
        shape.frame.x += 100_000;
        shape.frame.y += 50_000;
        shape.frame.width += 500_000;
        let table = shape.table.as_mut().unwrap();
        // Type in a cell and fill another.
        let body = table.rows[1].cells[1].text.as_mut().unwrap();
        let end = body.end();
        body.insert(end, "!");
        assert!(table.set_fill(
            aster_slides::CellRange::new((0, 0), (0, 0)),
            Some(Some(Fill::Solid([1, 2, 3, 255])))
        ));
        table.columns[1] += 500_000;
    }
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), ["ppt/slides/slide1.xml"]);
    let xml = text(&saved, "ppt/slides/slide1.xml");
    assert!(xml.contains(r#"<a:off x="1100000" y="2050000"/>"#), "{xml}");
    assert!(
        xml.contains(r#"<a:ext cx="4500000" cy="800000"/>"#),
        "{xml}"
    );
    assert!(xml.contains(r#"<a:gridCol w="2500000">"#), "{xml}");
    assert!(xml.contains(">B!<"), "{xml}");
    // A cell's fill is written by the code that writes a shape's: the
    // colour element has a closing tag, as there.
    assert!(
        xml.contains(r#"<a:srgbClr val="010203"></a:srgbClr>"#),
        "{xml}"
    );
    // The cell nobody touched keeps its bytes, and the extension ids stay.
    assert!(xml.contains(r#"<a:t>A</a:t></a:r></a:p></a:txBody><a:tcPr/></a:tc>"#));
    assert!(xml.contains(r#"val="200""#) && xml.contains(r#"val="201""#));
    assert!(xml.contains(r#"val="100""#) && xml.contains(r#"val="101""#));
    let again = read(&saved);
    let shape = &again.slides[0].shapes[table_index(&again)];
    assert_eq!(shape.frame.x, 1_100_000);
    let table = shape.table.as_ref().unwrap();
    assert_eq!(
        table.rows[1].cells[1].text.as_ref().unwrap().plain_text(),
        "B!"
    );
    assert_eq!(
        table.rows[0].cells[0].fill,
        Some(Fill::Solid([1, 2, 3, 255]))
    );
}

#[test]
fn a_copied_table_has_ids_of_its_own_and_keeps_the_ids_inside() {
    let source = deck();
    let mut presentation = read(&source);
    let at = table_index(&presentation);
    let mut copy = presentation.slides[0].shapes[at].clone();
    copy.source.as_mut().unwrap().copy = true;
    copy.frame.y += 1_000_000;
    presentation.slides[0].shapes.push(copy);
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = text(&saved, "ppt/slides/slide1.xml");
    assert_eq!(xml.matches("<p:graphicFrame>").count(), 2);
    // The creation ids differ; the original's stays.
    let ids: Vec<&str> = xml
        .match_indices("creationId")
        .filter_map(|(i, _)| xml[i..].find("id=\"").map(|j| &xml[i + j + 4..]))
        .map(|rest| &rest[..rest.find('"').unwrap()])
        .collect();
    assert_eq!(ids.len(), 2, "{ids:?}");
    assert_eq!(ids[0], "{11111111-2222-4333-8444-555555555555}");
    assert_ne!(ids[0], ids[1]);
    // Shape ids differ.
    let shape_ids: Vec<&str> = xml
        .match_indices("<p:cNvPr id=\"")
        .map(|(i, _)| &xml[i + 13..i + 13 + xml[i + 13..].find('"').unwrap()])
        .collect();
    let mut sorted = shape_ids.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), shape_ids.len(), "{shape_ids:?}");
    // The row and column ids inside are unique within each table: they are
    // the same in both, as PowerPoint writes a copy.
    assert_eq!(xml.matches(r#"val="200""#).count(), 2);
    assert_eq!(xml.matches(r#"val="100""#).count(), 2);
    let again = read(&saved);
    assert_eq!(
        again.slides[0]
            .shapes
            .iter()
            .filter(|s| s.table.is_some())
            .count(),
        2
    );
}

#[test]
fn a_new_table_on_two_slides_and_a_copied_slide_add_the_style_part_once() {
    let source = blank::presentation(&NAMES);
    let mut presentation = read(&source);
    let look = (*presentation.slides[0].look).clone();
    let style = TableStyle::medium_style_2([0x44, 0x72, 0xC4, 0xFF], [0xFF; 4], [0, 0, 0, 0xFF]);
    let table = Table::new_table(2, 2, (3_000_000, 740_000), style, &look).unwrap();
    let shape = new_table_shape(table, presentation.size);
    presentation.slides[0].shapes.push(shape.clone());
    presentation.slides.push(presentation.slides[0].clone());
    if let Some(source) = presentation.slides[1].source.as_mut() {
        Arc::make_mut(source).copy = true;
    }
    let saved = save(source.clone(), &presentation).unwrap();
    let written = parts(&saved);
    let styles: Vec<&String> = written
        .keys()
        .filter(|name| name.contains("tableStyles"))
        .collect();
    assert_eq!(styles.len(), 1, "{styles:?}");
    let rels = text(&saved, "ppt/_rels/presentation.xml.rels");
    assert_eq!(rels.matches("/tableStyles\"").count(), 1);
    let types = text(&saved, "[Content_Types].xml");
    assert_eq!(
        types.matches("PartName=\"/ppt/tableStyles.xml\"").count(),
        1
    );
    let again = read(&saved);
    assert_eq!(again.slides.len(), 2);
    for slide in &again.slides {
        assert!(slide.shapes.iter().any(|s| s.table.is_some()));
    }
}

/// A placeholder whose layout changed, whose fill changed and whose anchor
/// changed: one save writes all three, and nothing else of the shape.
#[test]
fn a_placeholder_with_a_new_layout_fill_and_anchor_is_saved_with_all_three() {
    let source = blank::presentation(&NAMES);
    let mut presentation = read(&source);
    let old = presentation.slides[0].layout;
    assert!(old.is_some());
    let at = presentation.slides[0]
        .shapes
        .iter()
        .position(|s| s.placeholder.is_some() && !s.inherited)
        .unwrap();
    let new = presentation.layouts[3].clone();
    let before = presentation.slides[0].clone();
    assert!(aster_slides::layout::set_layout(
        &mut presentation.slides[0],
        old.and_then(|l| presentation.layouts.get(l)),
        &new,
        3,
    ));
    // Find the title again: the indexes may have moved.
    let at2 = presentation.slides[0]
        .shapes
        .iter()
        .position(|s| {
            s.placeholder
                .as_ref()
                .is_some_and(|p| p.kind.contains("itle"))
                && !s.inherited
        })
        .unwrap();
    let _ = (at, &before);
    {
        let shape = &mut presentation.slides[0].shapes[at2];
        shape.fill = Some(Fill::Solid([9, 8, 7, 255]));
        let body = shape.text.get_or_insert_with(Default::default);
        body.anchor = Anchor::Bottom;
        body.ensure_paragraph();
        body.insert(TextPos::default(), "T");
    }
    let saved = save(source.clone(), &presentation).unwrap();
    let rels = text(&saved, "ppt/slides/_rels/slide1.xml.rels");
    assert!(rels.contains("slideLayout4.xml"), "{rels}");
    let xml = text(&saved, "ppt/slides/slide1.xml");
    assert!(xml.contains(r#"<a:srgbClr val="090807">"#), "{xml}");
    assert!(xml.contains(r#"anchor="b""#), "{xml}");
    assert!(xml.contains(">T<"), "{xml}");
    let again = read(&saved);
    let shape = again.slides[0]
        .shapes
        .iter()
        .find(|s| {
            s.placeholder
                .as_ref()
                .is_some_and(|p| p.kind.contains("itle"))
                && !s.inherited
        })
        .unwrap();
    assert_eq!(shape.fill, Some(Fill::Solid([9, 8, 7, 255])));
    assert_eq!(shape.text.as_ref().unwrap().anchor, Anchor::Bottom);
    assert_eq!(again.slides[0].layout, Some(3));
    // Saving again what was read changes nothing.
    assert_eq!(parts(&save(saved.clone(), &again).unwrap()), parts(&saved));
}

/// A shape written new carries everything the model has: this is what a
/// paste into another presentation relies on.
#[test]
fn a_new_shape_is_written_with_its_look_and_body_and_reads_back_equal() {
    let source = blank::presentation(&NAMES);
    let mut presentation = read(&source);
    let mut shape = Shape::new(
        Frame::new(1_000_000, 1_000_000, 2_000_000, 1_000_000),
        Geometry::Other("rightArrow".into()),
        Role::Shape,
    );
    shape.adjust = vec![("adj1".into(), 40_000.0)];
    shape.fill = Some(Fill::Solid([10, 20, 30, 255]));
    let mut line = Outline::new([1, 1, 1, 255], 25_400);
    line.dash = aster_slides::Dash::Dot;
    shape.line = Some(line);
    shape.rotation = 15.0;
    shape.flip_v = true;
    let mut body = aster_slides::TextBody::default();
    body.ensure_paragraph();
    body.insert(TextPos::default(), "x");
    body.anchor = Anchor::Bottom;
    body.insets = [1, 2, 3, 4];
    body.wrap = false;
    shape.text = Some(body);
    presentation.slides[0].shapes.push(shape);
    let saved = save(source, &presentation).unwrap();
    let again = read(&saved);
    let shape = again.slides[0].shapes.last().unwrap();
    assert_eq!(shape.geometry, Geometry::Other("rightArrow".into()));
    assert_eq!(shape.adjust, vec![("adj1".to_owned(), 40_000.0)]);
    assert_eq!(shape.fill, Some(Fill::Solid([10, 20, 30, 255])));
    assert_eq!(shape.line.unwrap().dash, aster_slides::Dash::Dot);
    assert_eq!((shape.rotation, shape.flip_v), (15.0, true));
    let body = shape.text.as_ref().unwrap();
    assert_eq!(body.anchor, Anchor::Bottom);
    assert_eq!(body.insets, [1, 2, 3, 4]);
    assert!(!body.wrap);
}

/// A copied connector is not glued to the shapes of the original.
#[test]
fn a_copied_connector_loses_its_glue() {
    let source = blank::presentation(&NAMES);
    let mut all = parts(&source);
    let slide = String::from_utf8(all["ppt/slides/slide1.xml"].clone()).unwrap();
    let connector = r#"<p:cxnSp><p:nvCxnSpPr><p:cNvPr id="30" name="Straight Connector 29"/><p:cNvCxnSpPr><a:stCxn id="2" idx="3"/><a:endCxn id="3" idx="1"/></p:cNvCxnSpPr><p:nvPr/></p:nvCxnSpPr><p:spPr><a:xfrm><a:off x="100000" y="100000"/><a:ext cx="1000000" cy="0"/></a:xfrm><a:prstGeom prst="line"><a:avLst/></a:prstGeom><a:ln w="12700"><a:solidFill><a:srgbClr val="000000"/></a:solidFill></a:ln></p:spPr></p:cxnSp>"#;
    let at = slide.rfind("</p:spTree>").unwrap();
    let slide = format!("{}{connector}{}", &slide[..at], &slide[at..]);
    all.insert("ppt/slides/slide1.xml".into(), slide.into_bytes());
    let list: Vec<(&str, &[u8])> = all
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();
    let source = package(&list);
    let mut presentation = read(&source);
    let at = presentation.slides[0]
        .shapes
        .iter()
        .position(|s| s.geometry == Geometry::Line)
        .unwrap();
    let mut copy = presentation.slides[0].shapes[at].clone();
    copy.source.as_mut().unwrap().copy = true;
    presentation.slides[0].shapes.push(copy);
    let saved = save(source, &presentation).unwrap();
    let xml = text(&saved, "ppt/slides/slide1.xml");
    // Two connectors; the glue is on the original only.
    assert_eq!(xml.matches("<p:cxnSp>").count(), 2);
    assert_eq!(xml.matches("<a:stCxn").count(), 1, "{xml}");
    assert_eq!(xml.matches("<a:endCxn").count(), 1);
}
