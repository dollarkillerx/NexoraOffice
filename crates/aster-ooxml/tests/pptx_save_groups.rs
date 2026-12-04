//! Groups: read as groups with their turn and flips, saved with only the
//! transforms that changed, made and dissolved, ordered, nested.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::sync::Arc;

use aster_ooxml::pptx_save::{blank, save};
use aster_ooxml::{FormatCodec, Pptx};
use aster_slides::table::new_table_shape;
use aster_slides::{
    Fill, Frame, Geometry, Object, Order, Picture, Pose, Presentation, Role, Shape, Table,
    TableStyle,
};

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

fn sp(id: u32, name: &str, x: i64, y: i64, w: i64, h: i64) -> String {
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{name}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{w}\" cy=\"{h}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:sp>"
    )
}

/// A turned outer group (a quarter turn, child space half its size) with a
/// shape A and an inner group with a shape B; and two shapes C and D on the
/// slide. Indented, as PowerPoint does not but other writers do.
fn extra() -> String {
    let a = sp(61, "A", 100_000, 100_000, 200_000, 100_000);
    let b = sp(63, "B", 50_000, 50_000, 100_000, 100_000);
    let c = sp(70, "C", 100_000, 3_000_000, 500_000, 400_000);
    let d = sp(71, "D", 800_000, 3_000_000, 500_000, 400_000);
    format!(
        "\n  <p:grpSp>\n    <p:nvGrpSpPr><p:cNvPr id=\"60\" name=\"Outer\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\n    <p:grpSpPr><a:xfrm rot=\"5400000\"><a:off x=\"2000000\" y=\"1000000\"/><a:ext cx=\"2000000\" cy=\"1000000\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"1000000\" cy=\"500000\"/></a:xfrm></p:grpSpPr>\n    {a}\n    <p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"62\" name=\"Inner\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"500000\" y=\"100000\"/><a:ext cx=\"400000\" cy=\"300000\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"400000\" cy=\"300000\"/></a:xfrm></p:grpSpPr>{b}</p:grpSp>\n  </p:grpSp>\n  {c}\n  {d}\n"
    )
}

fn deck() -> Vec<u8> {
    let source = blank::presentation(&NAMES);
    with_part(&source, SLIDE, |xml| {
        xml.replacen("</p:spTree>", &format!("{}</p:spTree>", extra()), 1)
    })
}

fn find(presentation: &Presentation, name: &str) -> usize {
    // Shapes have no names in the model: find by frame size.
    let size = match name {
        "A" => (200_000, 100_000),
        "B" => (100_000, 100_000),
        "C" | "D" => (500_000, 400_000),
        _ => unreachable!(),
    };
    presentation.slides[0]
        .shapes
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.inherited)
        .position(|(_, s)| {
            // A and B are scaled by their groups.
            let ok =
                |w: i64, h: i64| (s.frame.width - w).abs() <= 2 && (s.frame.height - h).abs() <= 2;
            match name {
                "A" => ok(400_000, 200_000) && s.group.is_some(),
                "B" => ok(200_000, 200_000) && s.group.is_some(),
                "C" => ok(size.0, size.1) && s.frame.x < 500_000 && s.group.is_none(),
                _ => ok(size.0, size.1) && s.frame.x > 500_000 && s.group.is_none(),
            }
        })
        .map(|n| {
            presentation.slides[0]
                .shapes
                .iter()
                .enumerate()
                .filter(|(_, s)| !s.inherited)
                .nth(n)
                .unwrap()
                .0
        })
        .unwrap_or_else(|| panic!("no shape {name}"))
}

fn close(a: Frame, b: Frame) -> bool {
    [
        (a.x, b.x),
        (a.y, b.y),
        (a.width, b.width),
        (a.height, b.height),
    ]
    .iter()
    .all(|(p, q)| (p - q).abs() <= 2)
}

fn same_shapes(a: &Presentation, b: &Presentation) {
    let (a, b) = (&a.slides[0], &b.slides[0]);
    assert_eq!(a.shapes.len(), b.shapes.len());
    for (x, y) in a.shapes.iter().zip(&b.shapes) {
        assert!(close(x.frame, y.frame), "{:?} {:?}", x.frame, y.frame);
        assert!(
            (x.rotation - y.rotation).abs() < 0.01,
            "{} {}",
            x.rotation,
            y.rotation
        );
        assert_eq!((x.flip_h, x.flip_v), (y.flip_h, y.flip_v));
        assert_eq!(x.group.is_some(), y.group.is_some());
    }
    assert_eq!(a.groups.len(), b.groups.len());
    for (x, y) in a.groups.iter().zip(&b.groups) {
        assert!(
            close(x.pose.frame, y.pose.frame),
            "{:?} {:?}",
            x.pose,
            y.pose
        );
        assert!((x.pose.rotation - y.pose.rotation).abs() < 0.01);
        assert_eq!(x.parent.is_some(), y.parent.is_some());
        assert_eq!(x.name, y.name);
    }
}

fn ids(xml: &str) -> Vec<u32> {
    xml.match_indices("<p:cNvPr id=\"")
        .map(|(at, m)| {
            let rest = &xml[at + m.len()..];
            rest[..rest.find('"').unwrap()].parse().unwrap()
        })
        .collect()
}

#[test]
fn a_turned_group_turns_what_is_in_it() {
    let presentation = read(&deck());
    let slide = &presentation.slides[0];
    assert_eq!(slide.groups.len(), 2);
    let outer = &slide.groups[0];
    let inner = &slide.groups[1];
    assert_eq!(
        (outer.name.as_str(), inner.name.as_str()),
        ("Outer", "Inner")
    );
    assert_eq!(inner.parent, Some(outer.id));
    assert_eq!(outer.pose.rotation, 90.0);
    let a = &slide.shapes[find(&presentation, "A")];
    // Worked out by hand: the group is 2 by 1 million at (2, 1) million,
    // twice its child space, turned a quarter.
    assert_eq!(a.frame, Frame::new(3_000_000, 800_000, 400_000, 200_000));
    assert_eq!(a.rotation, 90.0);
    assert_eq!(a.group, Some(outer.id));
    let b = &slide.shapes[find(&presentation, "B")];
    assert_eq!(b.group, Some(inner.id));
    assert_eq!(b.rotation, 90.0);
    assert_eq!(slide.members(outer.id).len(), 2);
}

#[test]
fn nothing_changed_writes_nothing() {
    let source = deck();
    let saved = save(source.clone(), &read(&source)).unwrap();
    assert_eq!(changed(&source, &saved), Vec::<String>::new());
}

#[test]
fn a_change_elsewhere_keeps_the_groups_bytes() {
    let source = deck();
    let mut presentation = read(&source);
    let c = find(&presentation, "C");
    presentation.slides[0].shapes[c].frame.x += 10_000;
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), [SLIDE]);
    let (before, after) = (text(&source, SLIDE), text(&saved, SLIDE));
    let start = before.find("<p:grpSp>").unwrap();
    let end = before.rfind("</p:grpSp>").unwrap() + "</p:grpSp>".len();
    assert!(after.contains(&before[start..end]), "the group as it was");
}

#[test]
fn a_moved_group_writes_only_its_own_transform() {
    let source = deck();
    let mut presentation = read(&source);
    let outer = presentation.slides[0].groups[0].id;
    let mut pose = presentation.slides[0].groups[0].pose;
    pose.frame.x += 100_000;
    pose.frame.y -= 50_000;
    presentation.slides[0].transform_group(outer, pose);
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), [SLIDE]);
    let (before, after) = (text(&source, SLIDE), text(&saved, SLIDE));
    // The group's transform: off changed, the rest as it was.
    assert!(
        after.contains(r#"<a:xfrm rot="5400000"><a:off x="2100000" y="950000"/><a:ext cx="2000000" cy="1000000"/><a:chOff x="0" y="0"/><a:chExt cx="1000000" cy="500000"/>"#),
        "{after}"
    );
    // The shapes in it are as they were, byte for byte.
    assert!(after.contains(&sp(61, "A", 100_000, 100_000, 200_000, 100_000)));
    assert!(after.contains(&sp(63, "B", 50_000, 50_000, 100_000, 100_000)));
    assert!(after.contains("<a:off x=\"500000\" y=\"100000\"/>"));
    assert!(before.contains(&sp(61, "A", 100_000, 100_000, 200_000, 100_000)));
    same_shapes(&presentation, &read(&saved));
}

#[test]
fn a_shape_moved_inside_a_turned_group_writes_only_its_own_transform() {
    let source = deck();
    let mut presentation = read(&source);
    let a = find(&presentation, "A");
    presentation.slides[0].shapes[a].frame.y += 40_000;
    let saved = save(source.clone(), &presentation).unwrap();
    let after = text(&saved, SLIDE);
    // The group and the inner group are as they were.
    assert!(after.contains(r#"<a:xfrm rot="5400000"><a:off x="2000000" y="1000000"/>"#));
    assert!(after.contains("<a:off x=\"500000\" y=\"100000\"/>"));
    assert!(after.contains(&sp(63, "B", 50_000, 50_000, 100_000, 100_000)));
    assert!(!after.contains(&sp(61, "A", 100_000, 100_000, 200_000, 100_000)));
    same_shapes(&presentation, &read(&saved));
}

#[test]
fn making_a_group_wraps_the_elements_as_they_are() {
    let source = deck();
    let mut presentation = read(&source);
    let (c, d) = (find(&presentation, "C"), find(&presentation, "D"));
    let id = presentation.slides[0]
        .group_objects(&[Object::Shape(c), Object::Shape(d)])
        .unwrap();
    let saved = save(source.clone(), &presentation).unwrap();
    let after = text(&saved, SLIDE);
    assert!(after.contains(&sp(70, "C", 100_000, 3_000_000, 500_000, 400_000)));
    assert!(after.contains(&sp(71, "D", 800_000, 3_000_000, 500_000, 400_000)));
    // One new wrapper with the box of the two as its transform and child
    // space.
    assert!(
        after.contains(r#"<a:off x="100000" y="3000000"/><a:ext cx="1200000" cy="400000"/><a:chOff x="100000" y="3000000"/><a:chExt cx="1200000" cy="400000"/>"#),
        "{after}"
    );
    let all = ids(&after);
    let mut unique = all.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(all.len(), unique.len(), "ids are unique: {all:?}");
    let again = read(&saved);
    same_shapes(&presentation, &again);
    assert_eq!(again.slides[0].groups.len(), 3);
    // Dissolved again: no wrapper, the shapes where they were.
    presentation.slides[0].ungroup(id);
    let saved_again = save(source.clone(), &presentation).unwrap();
    let after = text(&saved_again, SLIDE);
    assert!(!after.contains("Group 3"));
    assert!(after.contains(&sp(70, "C", 100_000, 3_000_000, 500_000, 400_000)));
    same_shapes(&presentation, &read(&saved_again));
}

#[test]
fn dissolving_a_group_converts_its_members_transforms() {
    let source = deck();
    let mut presentation = read(&source);
    let inner = presentation.slides[0].groups[1].id;
    presentation.slides[0].ungroup(inner);
    let saved = save(source.clone(), &presentation).unwrap();
    let after = text(&saved, SLIDE);
    assert!(!after.contains("name=\"Inner\""));
    assert!(after.contains(&sp(61, "A", 100_000, 100_000, 200_000, 100_000)));
    // B is in the outer group now with its transform in that space: the
    // inner group's 500000 and 100000 on, 50000 in.
    assert!(
        after.contains("<a:off x=\"550000\" y=\"150000\"/><a:ext cx=\"100000\" cy=\"100000\"/>"),
        "{after}"
    );
    let again = read(&saved);
    same_shapes(&presentation, &again);
    assert_eq!(again.slides[0].groups.len(), 1);

    // The outer group too: everything on the slide, A and B turned.
    let outer = presentation.slides[0].groups[0].id;
    presentation.slides[0].ungroup(outer);
    let saved = save(source.clone(), &presentation).unwrap();
    let after = text(&saved, SLIDE);
    assert!(!after.contains("name=\"Outer\""));
    assert!(after.contains("rot=\"5400000\""));
    let again = read(&saved);
    same_shapes(&presentation, &again);
    assert!(again.slides[0].groups.is_empty());
}

#[test]
fn order_inside_a_group_and_of_a_group_is_saved() {
    let source = deck();
    let mut presentation = read(&source);
    let outer = presentation.slides[0].groups[0].id;
    // A to the front of its group: after the inner group.
    let a = find(&presentation, "A");
    presentation.slides[0]
        .order_objects(&[Object::Shape(a)], Order::Front)
        .unwrap();
    let saved = save(source.clone(), &presentation).unwrap();
    let after = text(&saved, SLIDE);
    assert!(after.find("name=\"Inner\"").unwrap() < after.find("name=\"A\"").unwrap());
    same_shapes(&presentation, &read(&saved));
    // The outer group to the front: after C and D.
    presentation.slides[0]
        .order_objects(&[Object::Group(outer)], Order::Front)
        .unwrap();
    let saved = save(source.clone(), &presentation).unwrap();
    let after = text(&saved, SLIDE);
    assert!(after.find("name=\"D\"").unwrap() < after.find("name=\"Outer\"").unwrap());
    let again = read(&saved);
    same_shapes(&presentation, &again);
}

fn png() -> Arc<[u8]> {
    Arc::from(&b"\x89PNG\r\n\x1a\nnot really"[..])
}

#[test]
fn a_group_with_a_table_and_a_picture_is_made_turned_and_read_back() {
    let source = blank::presentation(&NAMES);
    let mut presentation = read(&source);
    let slide = &mut presentation.slides[0];
    let look = slide.look.clone();
    let mut rect = Shape::new(
        Frame::new(500_000, 500_000, 1_000_000, 800_000),
        Geometry::Rect,
        Role::Shape,
    );
    rect.fill = Some(Fill::Solid(look.accent));
    slide.shapes.push(rect);
    let mut picture = Shape::new(
        Frame::new(2_000_000, 500_000, 800_000, 800_000),
        Geometry::Rect,
        Role::Picture,
    );
    picture.picture = Some(Picture {
        image: png(),
        crop: [0.0; 4],
        ..Default::default()
    });
    slide.shapes.push(picture);
    let style = TableStyle::medium_style_2([0x44, 0x72, 0xC4, 0xFF], [0xFF; 4], [0, 0, 0, 0xFF]);
    let table = Table::new_table(2, 2, (2_000_000, 740_000), style, &look).unwrap();
    slide
        .shapes
        .push(new_table_shape(table, (12_192_000, 6_858_000)));
    let n = slide.shapes.len();
    let objects: Vec<Object> = (n - 3..n).map(Object::Shape).collect();
    let id = slide.group_objects(&objects).unwrap();
    let saved = save(source.clone(), &presentation).unwrap();
    let again = read(&saved);
    same_shapes(&presentation, &again);
    let g = &again.slides[0];
    assert_eq!(g.groups.len(), 1);
    assert_eq!(g.members(g.groups[0].id).len(), 3);
    assert!(
        g.shapes
            .iter()
            .any(|s| s.role == Role::Table && s.group.is_some())
    );
    assert!(
        g.shapes
            .iter()
            .any(|s| s.role == Role::Picture && s.group.is_some())
    );
    // Turn and flip the group, scale it, and read back again.
    let mut pose: Pose = presentation.slides[0].group_at(id).unwrap().pose;
    pose.rotation = 30.0;
    pose.flip_h = true;
    pose.frame.width = pose.frame.width * 3 / 2;
    presentation.slides[0].transform_group(id, pose);
    let saved = save(source, &presentation).unwrap();
    let after = text(&saved, SLIDE);
    assert!(after.contains("rot=\"1800000\" flipH=\"1\""), "{after}");
    let again = read(&saved);
    same_shapes(&presentation, &again);
}

#[test]
fn deleting_every_shape_of_a_group_takes_the_group_with_it() {
    let source = deck();
    let mut presentation = read(&source);
    let outer = presentation.slides[0].groups[0].id;
    assert!(presentation.slides[0].delete_objects(&[Object::Group(outer)]));
    let saved = save(source.clone(), &presentation).unwrap();
    let after = text(&saved, SLIDE);
    assert!(!after.contains("name=\"Outer\"") && !after.contains("name=\"Inner\""));
    assert!(after.contains("name=\"C\""));
    let again = read(&saved);
    assert!(again.slides[0].groups.is_empty());
    same_shapes(&presentation, &again);
}

#[test]
fn a_duplicated_group_is_saved_as_a_new_group_of_new_shapes() {
    let source = deck();
    let mut presentation = read(&source);
    let outer = presentation.slides[0].groups[0].id;
    let made = presentation.slides[0].duplicate_objects(&[Object::Group(outer)], 228_600, 228_600);
    assert_eq!(made.len(), 1);
    let saved = save(source.clone(), &presentation).unwrap();
    let after = text(&saved, SLIDE);
    // The original is as it was, and every id is still unique.
    assert!(after.contains(&sp(63, "B", 50_000, 50_000, 100_000, 100_000)));
    let all = ids(&after);
    let mut unique = all.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(all.len(), unique.len(), "ids are unique: {all:?}");
    let again = read(&saved);
    same_shapes(&presentation, &again);
    assert_eq!(
        again.slides[0].groups.len(),
        presentation.slides[0].groups.len()
    );
}

#[test]
fn a_copy_of_a_shape_in_a_group_is_a_shape_of_the_slide() {
    let source = deck();
    let mut presentation = read(&source);
    let a = find(&presentation, "A");
    let made = presentation.slides[0].duplicate_objects(&[Object::Shape(a)], 100_000, 0);
    assert_eq!(made.len(), 1);
    let saved = save(source.clone(), &presentation).unwrap();
    let again = read(&saved);
    same_shapes(&presentation, &again);
    assert!(again.slides[0].shapes.last().unwrap().group.is_none());
}
