//! Connectors that stick to shapes, a changed preset and a group frame that
//! follows its members, as the saver writes them.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use aster_ooxml::pptx_save::{blank, save};
use aster_ooxml::{FormatCodec, Pptx};
use aster_slides::{Connection, Frame, Geometry, Object, Presentation, Role, Shape, Slide};

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];
const SLIDE: &str = "ppt/slides/slide1.xml";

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

fn text(bytes: &[u8]) -> String {
    String::from_utf8(parts(bytes)[SLIDE].clone()).unwrap()
}

fn read(bytes: &[u8]) -> Presentation {
    Pptx.read(bytes.to_vec()).unwrap()
}

fn with_part(bytes: &[u8], edit: impl Fn(String) -> String) -> Vec<u8> {
    use zip::write::SimpleFileOptions;
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in parts(bytes) {
        let data = if name == SLIDE {
            edit(String::from_utf8(data).unwrap()).into_bytes()
        } else {
            data
        };
        writer.start_file(name, options).unwrap();
        writer.write_all(&data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn sp(id: u32, x: i64, y: i64, w: i64, h: i64) -> String {
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"S{id}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{w}\" cy=\"{h}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:sp>"
    )
}

fn cxn(id: u32, glue: &str, prst: &str, x: i64, y: i64, w: i64, h: i64) -> String {
    format!(
        "<p:cxnSp><p:nvCxnSpPr><p:cNvPr id=\"{id}\" name=\"C{id}\"/><p:cNvCxnSpPr><a:cxnSpLocks/>{glue}</p:cNvCxnSpPr><p:nvPr/></p:nvCxnSpPr><p:spPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{w}\" cy=\"{h}\"/></a:xfrm><a:prstGeom prst=\"{prst}\"><a:avLst/></a:prstGeom><a:ln w=\"12700\"/></p:spPr></p:cxnSp>"
    )
}

/// Shapes 10 and 11 and a straight connector 12 from the right of 10 to
/// the left of 11, and a shape 13 on the side.
fn deck() -> Vec<u8> {
    let a = sp(10, 1_000_000, 1_000_000, 1_000_000, 500_000);
    let b = sp(11, 4_000_000, 3_000_000, 1_000_000, 500_000);
    let c = cxn(
        12,
        "<a:stCxn id=\"10\" idx=\"3\"/><a:endCxn id=\"11\" idx=\"1\"/>",
        "straightConnector1",
        2_000_000,
        1_250_000,
        2_000_000,
        2_000_000,
    );
    let d = sp(13, 7_000_000, 1_000_000, 500_000, 500_000);
    with_part(&blank::presentation(&NAMES), |xml| {
        xml.replacen("</p:spTree>", &format!("{a}{b}{c}{d}</p:spTree>"), 1)
    })
}

fn find(slide: &Slide, uid: u32) -> usize {
    slide.shape_with_uid(uid).unwrap_or_else(|| panic!("{uid}"))
}

fn element(xml: &str, id: u32) -> String {
    let marker = format!("<p:cNvPr id=\"{id}\"");
    let at = xml.find(&marker).expect("shape in the part");
    let start = xml[..at]
        .rfind("<p:sp>")
        .max(xml[..at].rfind("<p:cxnSp>"))
        .unwrap();
    let end = ["</p:sp>", "</p:cxnSp>"]
        .iter()
        .filter_map(|t| xml[at..].find(t).map(|i| at + i + t.len()))
        .min()
        .unwrap();
    xml[start..end].to_owned()
}

#[test]
fn connections_are_read_and_an_unchanged_file_is_written_as_it_was() {
    let bytes = deck();
    let presentation = read(&bytes);
    let slide = &presentation.slides[0];
    let c = &slide.shapes[find(slide, 12)];
    assert!(c.can_connect());
    assert_eq!(
        c.connections,
        [
            Some(Connection { shape: 10, site: 3 }),
            Some(Connection { shape: 11, site: 1 })
        ]
    );
    let saved = save(bytes.clone(), &presentation).unwrap();
    assert!(changed(&bytes, &saved).is_empty());
}

#[test]
fn a_connection_to_a_shape_that_is_not_there_is_not_read_and_the_bytes_stay() {
    let bytes = with_part(&deck(), |xml| {
        xml.replace("id=\"11\" idx=\"1\"", "id=\"99\" idx=\"1\"")
    });
    let presentation = read(&bytes);
    let slide = &presentation.slides[0];
    let c = &slide.shapes[find(slide, 12)];
    assert_eq!(c.connections[1], None);
    assert!(c.connections[0].is_some());
    let saved = save(bytes.clone(), &presentation).unwrap();
    assert!(changed(&bytes, &saved).is_empty());
}

#[test]
fn a_moved_shape_moves_its_connector_and_nothing_else_is_written() {
    let bytes = deck();
    let mut presentation = read(&bytes);
    let before = presentation.slides[0].clone();
    {
        let slide = &mut presentation.slides[0];
        let a = find(slide, 10);
        slide.shapes[a].frame.x += 360_000;
        slide.shapes[a].frame.y += 720_000;
        slide.settle_after_edit(&before, None);
    }
    let saved = save(bytes.clone(), &presentation).unwrap();
    assert_eq!(changed(&bytes, &saved), vec![SLIDE.to_owned()]);
    let (old, new) = (text(&bytes), text(&saved));
    // The shapes that did not change keep their bytes.
    for id in [11, 13] {
        assert_eq!(element(&old, id), element(&new, id), "{id}");
    }
    assert_ne!(element(&old, 10), element(&new, 10));
    let c = element(&new, 12);
    assert!(c.contains("<a:stCxn id=\"10\" idx=\"3\"/>"), "{c}");
    assert!(c.contains("<a:endCxn id=\"11\" idx=\"1\"/>"), "{c}");
    assert!(c.contains("<a:cxnSpLocks/>"), "other children stay: {c}");
    // The connector's end is on the site.
    let again = read(&saved);
    let slide = &again.slides[0];
    let (a, c) = (find(slide, 10), find(slide, 12));
    let site = slide.shapes[a].connection_sites()[3];
    let start = slide.shapes[c].line_ends()[0];
    assert!((start.0 - site.x).abs() < 2.0 && (start.1 - site.y).abs() < 2.0);
    // A second save changes nothing.
    let twice = save(saved.clone(), &again).unwrap();
    assert!(changed(&saved, &twice).is_empty());
}

#[test]
fn a_connector_cut_loose_loses_only_the_connection() {
    let bytes = deck();
    let mut presentation = read(&bytes);
    {
        let slide = &mut presentation.slides[0];
        let c = find(slide, 12);
        slide.shapes[c].connections[1] = None;
    }
    let saved = save(bytes.clone(), &presentation).unwrap();
    let c = element(&text(&saved), 12);
    assert!(c.contains("<a:stCxn id=\"10\" idx=\"3\"/>"), "{c}");
    assert!(!c.contains("endCxn"), "{c}");
    assert!(c.contains("<a:cxnSpLocks/>"), "{c}");
    assert_eq!(changed(&bytes, &saved), vec![SLIDE.to_owned()]);
}

#[test]
fn deleting_a_shape_takes_the_connection_to_it_out_and_names_no_missing_id() {
    let bytes = deck();
    let mut presentation = read(&bytes);
    let before = presentation.slides[0].clone();
    {
        let slide = &mut presentation.slides[0];
        let b = find(slide, 11);
        slide.shapes.remove(b);
        slide.settle_after_edit(&before, None);
    }
    let saved = save(bytes.clone(), &presentation).unwrap();
    let xml = text(&saved);
    assert!(!xml.contains("id=\"11\""));
    let c = element(&xml, 12);
    assert!(c.contains("<a:stCxn id=\"10\""), "{c}");
    assert!(!c.contains("endCxn"), "{c}");
    // The connector stayed where it was.
    assert_eq!(
        read(&saved).slides[0]
            .shapes
            .iter()
            .filter(|s| s.can_connect())
            .count(),
        1
    );
}

#[test]
fn a_connector_made_here_gets_the_real_ids_of_the_shapes_it_is_glued_to() {
    let bytes = deck();
    let mut presentation = read(&bytes);
    let before = presentation.slides[0].clone();
    {
        let slide = &mut presentation.slides[0];
        // A new shape and a new connector from it to the file's shape 13.
        slide.shapes.push(Shape::new(
            Frame::new(2_000_000, 5_000_000, 800_000, 400_000),
            Geometry::Rect,
            Role::Shape,
        ));
        let mut line = Shape::new(
            Frame::new(0, 0, 10, 10),
            Geometry::Other("bentConnector3".to_owned()),
            Role::Shape,
        );
        line.line = Some(aster_slides::Outline::new([0, 0, 0, 255], 12_700));
        slide.shapes.push(line);
        slide.assign_uids();
        let (new, line, d) = (
            slide.shapes.len() - 2,
            slide.shapes.len() - 1,
            find(slide, 13),
        );
        assert!(slide.connect(line, 0, Some((new, 3))));
        assert!(slide.connect(line, 1, Some((d, 0))));
        slide.settle_after_edit(&before, None);
    }
    let saved = save(bytes.clone(), &presentation).unwrap();
    let xml = text(&saved);
    // Ids are unique and every glued id is on the slide.
    let ids: Vec<u32> = xml
        .match_indices("<p:cNvPr id=\"")
        .map(|(i, _)| xml[i + 13..].split('"').next().unwrap().parse().unwrap())
        .collect();
    let mut unique = ids.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), ids.len(), "{ids:?}");
    let new_connector = xml.rfind("<p:cxnSp>").unwrap();
    let new_connector = &xml[new_connector..];
    assert!(
        new_connector.contains("<a:endCxn id=\"13\" idx=\"0\"/>"),
        "{new_connector}"
    );
    let start = new_connector.split("<a:stCxn id=\"").nth(1).unwrap();
    let start_id: u32 = start.split('"').next().unwrap().parse().unwrap();
    assert!(
        ids.contains(&start_id) && start_id > 13,
        "{start_id} in {ids:?}"
    );
    // Read back, the connections hold, and the ends are on the sites.
    let again = read(&saved);
    let slide = &again.slides[0];
    let line = slide.shapes.iter().rposition(|s| s.can_connect()).unwrap();
    assert_eq!(slide.shapes[line].connections.iter().flatten().count(), 2);
    let twice = save(saved.clone(), &again).unwrap();
    assert!(changed(&saved, &twice).is_empty());
}

#[test]
fn copies_of_a_connector_and_its_shapes_are_glued_to_the_copies() {
    let bytes = deck();
    let mut presentation = read(&bytes);
    let before = presentation.slides[0].clone();
    {
        let slide = &mut presentation.slides[0];
        let objects: Vec<Object> = [10, 11, 12]
            .iter()
            .map(|&u| Object::Shape(find(slide, u)))
            .collect();
        slide.duplicate_objects(&objects, 300_000, 300_000);
        slide.settle_after_edit(&before, None);
    }
    let saved = save(bytes.clone(), &presentation).unwrap();
    let xml = text(&saved);
    let copies: Vec<&str> = xml
        .match_indices("<p:cxnSp>")
        .map(|(i, _)| &xml[i..])
        .collect();
    assert_eq!(copies.len(), 2);
    let copy = element(&xml, {
        let at = xml.rfind("<p:cxnSp>").unwrap();
        xml[at..]
            .split("<p:cNvPr id=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
            .parse()
            .unwrap()
    });
    let glued: Vec<u32> = copy
        .match_indices(" id=\"")
        .skip(1)
        .map(|(i, _)| copy[i + 5..].split('"').next().unwrap().parse().unwrap())
        .collect();
    assert_eq!(glued.len(), 2, "{copy}");
    assert!(
        glued.iter().all(|g| *g != 10 && *g != 11 && *g > 13),
        "{glued:?}"
    );
    // The original connector keeps its own.
    let original = element(&xml, 12);
    assert!(original.contains("<a:stCxn id=\"10\" idx=\"3\"/>"));
}

#[test]
fn changing_a_shape_rewrites_only_its_geometry() {
    let bytes = deck();
    let mut presentation = read(&bytes);
    {
        let slide = &mut presentation.slides[0];
        let d = find(slide, 13);
        assert_eq!(slide.change_shape(&[d], "star5"), 1);
    }
    let saved = save(bytes.clone(), &presentation).unwrap();
    assert_eq!(changed(&bytes, &saved), vec![SLIDE.to_owned()]);
    let (old, new) = (text(&bytes), text(&saved));
    let d = element(&new, 13);
    assert!(
        d.contains("<a:prstGeom prst=\"star5\"><a:avLst/></a:prstGeom>"),
        "{d}"
    );
    assert_eq!(
        element(&old, 13).replace("prst=\"rect\"", "prst=\"star5\""),
        d
    );
    for id in [10, 11, 12] {
        assert_eq!(element(&old, id), element(&new, id));
    }
    let slide = &read(&saved).slides[0];
    assert_eq!(
        slide.shapes[find(slide, 13)].geometry,
        Geometry::Other("star5".to_owned())
    );
    // And back to a rectangle.
    let mut again = read(&saved);
    let slide = &mut again.slides[0];
    let d = find(slide, 13);
    slide.change_shape(&[d], "rect");
    let back = save(saved.clone(), &again).unwrap();
    assert!(element(&text(&back), 13).contains("prst=\"rect\""));
}

/// A group with two members and a shape beside it.
fn grouped() -> Vec<u8> {
    let a = sp(21, 1_000_000, 1_000_000, 1_000_000, 500_000);
    let b = sp(22, 3_000_000, 2_000_000, 1_000_000, 500_000);
    let group = format!(
        "<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"20\" name=\"G\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"1000000\" y=\"1000000\"/><a:ext cx=\"3000000\" cy=\"1500000\"/><a:chOff x=\"1000000\" y=\"1000000\"/><a:chExt cx=\"3000000\" cy=\"1500000\"/></a:xfrm></p:grpSpPr>{a}{b}</p:grpSp>"
    );
    with_part(&blank::presentation(&NAMES), |xml| {
        xml.replacen(
            "</p:spTree>",
            &format!(
                "{group}{}</p:spTree>",
                sp(23, 7_000_000, 1_000_000, 400_000, 400_000)
            ),
            1,
        )
    })
}

#[test]
fn a_group_whose_member_moved_gets_its_frame_and_child_space_and_the_other_member_keeps_its_bytes()
{
    let bytes = grouped();
    let mut presentation = read(&bytes);
    let before = presentation.slides[0].clone();
    {
        let slide = &mut presentation.slides[0];
        let b = find(slide, 22);
        slide.shapes[b].frame.x += 1_500_000;
        slide.shapes[b].frame.y += 500_000;
        slide.settle_after_edit(&before, None);
    }
    let saved = save(bytes.clone(), &presentation).unwrap();
    assert_eq!(changed(&bytes, &saved), vec![SLIDE.to_owned()]);
    let (old, new) = (text(&bytes), text(&saved));
    assert_eq!(element(&old, 21), element(&new, 21), "the untouched member");
    assert_eq!(element(&old, 23), element(&new, 23));
    assert_ne!(element(&old, 22), element(&new, 22));
    // The group: bounds of both members, in both spaces.
    assert!(
        new.contains("<a:off x=\"1000000\" y=\"1000000\"/><a:ext cx=\"4500000\" cy=\"2000000\"/><a:chOff x=\"1000000\" y=\"1000000\"/><a:chExt cx=\"4500000\" cy=\"2000000\"/>"),
        "{new}"
    );
    // Read back: the members are where they were put.
    let again = read(&saved);
    let slide = &again.slides[0];
    assert_eq!(
        slide.shapes[find(slide, 21)].frame,
        Frame::new(1_000_000, 1_000_000, 1_000_000, 500_000)
    );
    assert_eq!(
        slide.shapes[find(slide, 22)].frame,
        Frame::new(4_500_000, 2_500_000, 1_000_000, 500_000)
    );
    let twice = save(saved.clone(), &again).unwrap();
    assert!(changed(&saved, &twice).is_empty());
}

#[test]
fn a_group_left_with_one_member_is_written_without_its_wrapper() {
    let bytes = grouped();
    let mut presentation = read(&bytes);
    let before = presentation.slides[0].clone();
    {
        let slide = &mut presentation.slides[0];
        let b = find(slide, 22);
        slide.shapes.remove(b);
        slide.tidy_groups();
        slide.settle_after_edit(&before, None);
    }
    let saved = save(bytes.clone(), &presentation).unwrap();
    let xml = text(&saved);
    assert!(!xml.contains("<p:grpSp>"), "{xml}");
    assert!(xml.contains("<p:cNvPr id=\"21\""));
    assert!(!xml.contains("<p:cNvPr id=\"22\""));
}
