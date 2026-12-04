//! Geometry of shapes: guide formulas in custom geometry, the text
//! rectangle, connectors read as presets, and the adjust values of a
//! preset written back (only the `a:avLst` changes).

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use aster_ooxml::pptx_save::{blank, save};
use aster_ooxml::{FormatCodec, Pptx};
use aster_shapes::Cmd;
use aster_slides::{Fill, Frame, Geometry, Outline, Presentation, Role, Shape};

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

/// A file whose first slide has one rectangle, as saved by this program.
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

/// The deck with the geometry of its rectangle replaced, as read.
fn with_geometry(geometry: &str) -> (Vec<u8>, Presentation) {
    let edited = with_part(&deck(), SLIDE, |xml| {
        let first = xml.find("<a:prstGeom").unwrap();
        let end = first + xml[first..].find("</a:prstGeom>").unwrap() + "</a:prstGeom>".len();
        format!("{}{geometry}{}", &xml[..first], &xml[end..])
    });
    let presentation = read(&edited);
    (edited, presentation)
}

#[test]
fn guides_of_a_custom_geometry_are_worked_out() {
    let (_, presentation) = with_geometry(
        r#"<a:custGeom><a:avLst><a:gd name="adj" fmla="val 25000"/></a:avLst>
        <a:gdLst><a:gd name="x1" fmla="*/ w adj 100000"/><a:gd name="y1" fmla="+/ t b 2"/></a:gdLst>
        <a:rect l="x1" t="y1" r="r" b="b"/>
        <a:pathLst><a:path><a:moveTo><a:pt x="x1" y="t"/></a:moveTo><a:lnTo><a:pt x="r" y="y1"/></a:lnTo>
        <a:arcTo wR="wd4" hR="hd4" stAng="cd2" swAng="cd4"/><a:close/></a:path></a:pathLst></a:custGeom>"#,
    );
    let shape = &presentation.slides[0].shapes[own(&presentation, 2)];
    let Geometry::Custom(paths) = &shape.geometry else {
        panic!("{:?}", shape.geometry);
    };
    // The frame is 3000000 by 1000000 EMU: x1 is a quarter of the width.
    assert_eq!(paths[0].cmds[0], Cmd::Move((750_000.0, 0.0)));
    assert_eq!(paths[0].cmds[1], Cmd::Line((3_000_000.0, 500_000.0)));
    // A path without a size of its own gets the frame's.
    assert_eq!((paths[0].w, paths[0].h), (3_000_000.0, 1_000_000.0));
    assert!(paths[0].cmds.len() > 3, "the arc gives curves");
    let [l, t, r, b] = shape.text_rect.unwrap();
    assert!((l - 0.25).abs() < 1e-9 && (t - 0.5).abs() < 1e-9 && r == 1.0 && b == 1.0);
}

#[test]
fn bad_guides_do_not_break_reading() {
    let (_, presentation) = with_geometry(
        r#"<a:custGeom><a:gdLst><a:gd name="a" fmla="*/ w 1 0"/><a:gd name="b" fmla="nonsense"/>
        <a:gd name="c" fmla="sqrt -5"/></a:gdLst><a:pathLst><a:path w="0" h="0"><a:moveTo><a:pt x="a" y="unknown"/></a:moveTo>
        <a:lnTo><a:pt x="1e300" y="c"/></a:lnTo></a:path></a:pathLst></a:custGeom>"#,
    );
    let shape = &presentation.slides[0].shapes[own(&presentation, 2)];
    let Geometry::Custom(paths) = &shape.geometry else {
        panic!("{:?}", shape.geometry);
    };
    for cmd in &paths[0].cmds {
        let (x, y) = cmd.end().unwrap();
        assert!(x.is_finite() && y.is_finite() && x.abs() <= 1e13);
    }
}

#[test]
fn connectors_are_presets_with_adjust_values() {
    let (_, presentation) = with_geometry(
        r#"<a:prstGeom prst="bentConnector3"><a:avLst><a:gd name="adj1" fmla="val 25000"/></a:avLst></a:prstGeom>"#,
    );
    let shape = &presentation.slides[0].shapes[own(&presentation, 2)];
    assert_eq!(shape.geometry, Geometry::Other("bentConnector3".to_owned()));
    assert!(shape.geometry.is_line() && !shape.takes_text());
    assert_eq!(shape.adjust, vec![("adj1".to_owned(), 25_000.0)]);
    let (_, straight) = with_geometry(r#"<a:prstGeom prst="straightConnector1"/>"#);
    assert_eq!(
        straight.slides[0].shapes[own(&straight, 2)].geometry,
        Geometry::Line
    );
}

#[test]
fn a_changed_adjust_value_rewrites_only_the_adjust_list() {
    let (source, mut presentation) = with_geometry(
        r#"<a:prstGeom prst="roundRect"><a:avLst><a:gd name="adj" fmla="val 30000"/><a:gd name="extra" fmla="*/ w 1 2"/></a:avLst></a:prstGeom>"#,
    );
    let i = own(&presentation, 2);
    presentation.slides[0].shapes[i].adjust = vec![
        ("adj".to_owned(), 10_000.0),
        ("extra".to_owned(), 150_000.0),
    ];
    // `extra` is a formula the file gave: its value (as read: 1500000, not
    // 150000) differs, so it is written as a number; `adj` changed.
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), vec![SLIDE.to_owned()]);
    let xml = text(&saved, SLIDE);
    assert!(
        xml.contains(r#"<a:gd name="adj" fmla="val 10000"/>"#),
        "{xml}"
    );
    assert!(xml.contains(r#"fmla="val 150000""#), "{xml}");
    assert_eq!(
        read(&saved).slides[0].shapes[i].adjust[0],
        ("adj".to_owned(), 10_000.0)
    );
    // Back to the defaults: the list is empty again.
    let mut again = read(&source);
    again.slides[0].shapes[i].adjust.clear();
    let saved = save(source.clone(), &again).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(
        xml.contains("<a:avLst/>") && !xml.contains(r#"name="adj""#),
        "{xml}"
    );
}

#[test]
fn unchanged_adjust_values_change_nothing() {
    let (source, presentation) = with_geometry(
        r#"<a:prstGeom prst="star8"><a:avLst><a:gd name="adj" fmla="val 20000"/></a:avLst></a:prstGeom>"#,
    );
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(saved, source);
}

#[test]
fn new_shapes_of_other_presets_and_connectors_are_written_and_read() {
    let source = blank::presentation(&NAMES);
    let mut presentation = read(&source);
    let look = presentation.slides[0].look.clone();
    let mut star = Shape::new(
        Frame::new(1_000_000, 1_000_000, 2_000_000, 2_000_000),
        Geometry::Other("star8".to_owned()),
        Role::Shape,
    );
    star.adjust = vec![("adj".to_owned(), 20_000.0)];
    star.fill = Some(Fill::Solid(look.accent));
    let mut elbow = Shape::new(
        Frame::new(1_000_000, 4_000_000, 2_000_000, 1_000_000),
        Geometry::Other("bentConnector3".to_owned()),
        Role::Shape,
    );
    elbow.adjust = vec![("adj1".to_owned(), 30_000.0)];
    elbow.line = Some(Outline::new(look.accent, 12_700));
    presentation.slides[0].shapes.push(star);
    presentation.slides[0].shapes.push(elbow);
    let saved = save(source, &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(
        xml.contains(r#"prst="star8""#) && xml.contains("<p:cxnSp>"),
        "{xml}"
    );
    assert!(xml.contains("Elbow Connector"), "{xml}");
    let back = read(&saved);
    let shapes: Vec<&Shape> = back.slides[0]
        .shapes
        .iter()
        .filter(|s| !s.inherited && s.placeholder.is_none())
        .collect();
    eprintln!(
        "DBG {:?}",
        shapes
            .iter()
            .map(|s| (s.geometry.clone(), s.role))
            .collect::<Vec<_>>()
    );
    assert_eq!(shapes[0].geometry, Geometry::Other("star8".to_owned()));
    assert_eq!(shapes[0].adjust, vec![("adj".to_owned(), 20_000.0)]);
    assert_eq!(
        shapes[1].geometry,
        Geometry::Other("bentConnector3".to_owned())
    );
    assert_eq!(shapes[1].adjust, vec![("adj1".to_owned(), 30_000.0)]);
}
