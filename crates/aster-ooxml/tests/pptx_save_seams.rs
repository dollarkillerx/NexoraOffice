//! Seams of Slides batch 3: groups with the show (effects that name a
//! group), with links and with fills (`a:grpFill`), and a changed shadow.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use aster_ooxml::pptx_save::{blank, save};
use aster_ooxml::{FormatCodec, Pptx};
use aster_slides::{LinkKind, Object, Pose, Presentation, Shadow};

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

fn with_part(bytes: &[u8], name: &str, new: &str) -> Vec<u8> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = Cursor::new(Vec::new());
    let mut writer = zip::ZipWriter::new(&mut out);
    let options = zip::write::SimpleFileOptions::default();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).unwrap();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        writer.start_file(entry.name(), options).unwrap();
        if entry.name() == name {
            writer.write_all(new.as_bytes()).unwrap();
        } else {
            writer.write_all(&data).unwrap();
        }
    }
    writer.finish().unwrap();
    out.into_inner()
}

fn sp(id: u32, x: i64, y: i64, extra: &str) -> String {
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"S{id}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"400000\" cy=\"300000\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>{extra}</p:spPr></p:sp>"
    )
}

fn group(id: u32, link: &str, props: &str, inner: &str) -> String {
    format!(
        "<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"{id}\" name=\"G{id}\">{link}</p:cNvPr><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"1000000\" y=\"1000000\"/><a:ext cx=\"1000000\" cy=\"600000\"/><a:chOff x=\"1000000\" y=\"1000000\"/><a:chExt cx=\"1000000\" cy=\"600000\"/></a:xfrm>{props}</p:grpSpPr>{inner}</p:grpSp>"
    )
}

fn effect(id: u32, spid: u32) -> String {
    let target = format!("<p:spTgt spid=\"{spid}\"/>");
    format!(
        "<p:par><p:cTn id=\"{id}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"indefinite\"/></p:stCondLst><p:childTnLst><p:par><p:cTn id=\"{}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst><p:par><p:cTn id=\"{}\" presetID=\"10\" presetClass=\"entr\" presetSubtype=\"0\" fill=\"hold\" nodeType=\"clickEffect\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst><p:set><p:cBhvr><p:cTn id=\"{}\" dur=\"1\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst></p:cTn><p:tgtEl>{target}</p:tgtEl><p:attrNameLst><p:attrName>style.visibility</p:attrName></p:attrNameLst></p:cBhvr><p:to><p:strVal val=\"visible\"/></p:to></p:set><p:animEffect transition=\"in\" filter=\"fade\"><p:cBhvr><p:cTn id=\"{}\" dur=\"500\"/><p:tgtEl>{target}</p:tgtEl></p:cBhvr></p:animEffect></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>",
        id + 1,
        id + 2,
        id + 3,
        id + 4
    )
}

fn slide(tree: &str, steps: &str) -> Vec<u8> {
    let timing = if steps.is_empty() {
        String::new()
    } else {
        format!(
            "<p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" restart=\"never\" nodeType=\"tmRoot\"><p:childTnLst><p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst>{steps}</p:childTnLst></p:cTn><p:prevCondLst><p:cond evt=\"onPrev\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:prevCondLst><p:nextCondLst><p:cond evt=\"onNext\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:nextCondLst></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst></p:timing>"
        )
    };
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<p:sld xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{tree}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>{timing}</p:sld>"
    );
    with_part(&blank::presentation(&NAMES), SLIDE, &xml)
}

/// A group (id 20) of two shapes (21, 22) and a shape (30) outside; the
/// group comes in on the first click, the shape on the second.
fn animated() -> Vec<u8> {
    let inner = format!(
        "{}{}",
        sp(21, 1_000_000, 1_000_000, ""),
        sp(22, 1_600_000, 1_300_000, "")
    );
    let tree = format!(
        "{}{}",
        group(20, "", "", &inner),
        sp(30, 3_000_000, 1_000_000, "")
    );
    slide(&tree, &format!("{}{}", effect(10, 20), effect(20, 30)))
}

fn dangling(xml: &str) -> Vec<String> {
    let ids: Vec<String> = xml
        .match_indices("cNvPr id=\"")
        .map(|(i, m)| {
            let rest = &xml[i + m.len()..];
            rest[..rest.find('"').unwrap()].to_owned()
        })
        .collect();
    xml.match_indices("spid=\"")
        .map(|(i, m)| {
            let rest = &xml[i + m.len()..];
            rest[..rest.find('"').unwrap()].to_owned()
        })
        .filter(|id| !ids.contains(id))
        .collect()
}

#[test]
fn an_effect_on_a_group_is_read_and_applies_to_its_shapes() {
    let source = animated();
    let presentation = read(&source);
    let slide = &presentation.slides[0];
    assert_eq!(slide.animation.len(), 2);
    let group = slide.group_with_file_id(20).expect("the group has its id");
    assert_eq!(slide.shapes_with_id(20), slide.members(group));
    assert_eq!(slide.shapes_with_id(20).len(), 2);
    assert!(slide.group_has_animation(group));
    assert!(slide.effect_applies(&slide.animation[0].effects[0]));
    assert_eq!(slide.playable_steps().len(), 2);
    // Nothing changes without an edit.
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), Vec::<String>::new());
}

#[test]
fn a_moved_group_keeps_its_effects_and_a_dissolved_or_deleted_one_loses_them() {
    let source = animated();

    // Moved: the effect stays, byte for byte.
    let mut presentation = read(&source);
    let id = presentation.slides[0].groups[0].id;
    let mut pose: Pose = presentation.slides[0].groups[0].pose;
    pose.frame.x += 500_000;
    presentation.slides[0].transform_group(id, pose);
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(xml.contains(&effect(10, 20)) && xml.contains(&effect(20, 30)));
    assert_eq!(read(&saved).slides[0].animation.len(), 2);
    assert_eq!(dangling(&xml), Vec::<String>::new());

    // Taken apart: the group's effect goes, the other stays; the shapes of
    // the group keep theirs (they had none).
    let mut presentation = read(&source);
    let id = presentation.slides[0].groups[0].id;
    presentation.slides[0].ungroup(id);
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(!xml.contains("spid=\"20\""), "{xml}");
    assert!(xml.contains(&effect(20, 30)));
    assert_eq!(read(&saved).slides[0].animation.len(), 1);
    assert_eq!(dangling(&xml), Vec::<String>::new());
    for name in changed(&source, &saved) {
        assert!(name == SLIDE || name == "docProps/app.xml", "{name}");
    }

    // Deleted with its shapes.
    let mut presentation = read(&source);
    let id = presentation.slides[0].groups[0].id;
    assert!(presentation.slides[0].delete_objects(&[Object::Group(id)]));
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(!xml.contains("spid=\"20\""));
    assert_eq!(read(&saved).slides[0].animation.len(), 1);
    assert_eq!(dangling(&xml), Vec::<String>::new());

    // The group's effect taken away by the command of the model leaves the
    // group.
    let mut presentation = read(&source);
    let id = presentation.slides[0].groups[0].id;
    assert!(presentation.slides[0].remove_animations_of(Some(&[]), &[id]));
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(!xml.contains("spid=\"20\"") && xml.contains("<p:grpSp>"));
}

#[test]
fn a_link_on_a_group_is_read_and_kept() {
    let link = "<a:hlinkClick r:id=\"\" action=\"ppaction://hlinkshowjump?jump=nextslide\"/>";
    let tree = group(20, link, "", &sp(21, 1_000_000, 1_000_000, ""));
    let source = slide(&tree, "");
    let presentation = read(&source);
    let slide = &presentation.slides[0];
    let link = slide.groups[0].source.as_ref().unwrap().link.as_ref();
    assert_eq!(link.map(|l| &l.kind), Some(&LinkKind::Next));
    assert_eq!(slide.groups[0].source.as_ref().unwrap().id, 20);
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), Vec::<String>::new());
}

#[test]
fn a_shape_in_a_group_takes_the_fill_of_the_group() {
    let red = "<a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill>";
    let blue = "<a:solidFill><a:srgbClr val=\"0000FF\"/></a:solidFill>";
    let grp = "<a:grpFill/>";
    // Group 20 is red; its shape 21 says grpFill, 22 has its own fill and
    // the inner group 23 (no fill of its own) holds 24 with grpFill.
    let inner_group = group(23, "", "", &sp(24, 1_300_000, 1_000_000, grp));
    let inner = format!(
        "{}{}{}",
        sp(21, 1_000_000, 1_000_000, grp),
        sp(22, 1_600_000, 1_000_000, blue),
        inner_group
    );
    // Outside any group a grpFill is no fill.
    let tree = format!(
        "{}{}",
        group(20, "", red, &inner),
        sp(30, 3_000_000, 1_000_000, grp)
    );
    let source = slide(&tree, "");
    let presentation = read(&source);
    let shapes: Vec<_> = presentation.slides[0]
        .shapes
        .iter()
        .filter(|s| !s.inherited)
        .collect();
    assert_eq!(shapes.len(), 4);
    assert_eq!(
        shapes[0].fill,
        Some(aster_slides::Fill::Solid([255, 0, 0, 255]))
    );
    assert_eq!(
        shapes[1].fill,
        Some(aster_slides::Fill::Solid([0, 0, 255, 255]))
    );
    assert_eq!(
        shapes[2].fill,
        Some(aster_slides::Fill::Solid([255, 0, 0, 255]))
    );
    assert_eq!(shapes[3].fill, None);
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), Vec::<String>::new());
}

#[test]
fn a_changed_shadow_rewrites_only_the_effect_list_of_the_shape() {
    let ln = "<a:ln w=\"12700\"><a:solidFill><a:srgbClr val=\"000000\"/></a:solidFill></a:ln>";
    let tree = format!(
        "{}{}",
        sp(2, 500_000, 500_000, ln),
        sp(3, 500_000, 1_500_000, "")
    );
    let source = slide(&tree, "");
    let presentation = read(&source);
    assert!(
        presentation.slides[0]
            .shapes
            .iter()
            .all(|s| s.shadow.is_none())
    );
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), Vec::<String>::new());

    let shadow = Shadow {
        color: [0, 0, 0, 128],
        blur: 50_000,
        distance: 38_100,
        direction: 45.0,
        rotate_with_shape: false,
    };
    let mut presentation = read(&source);
    let first = presentation.slides[0]
        .shapes
        .iter()
        .position(|s| !s.inherited)
        .unwrap();
    presentation.slides[0].shapes[first].shadow = Some(shadow);
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(xml.contains("</a:ln><a:effectLst><a:outerShdw"), "{xml}");
    assert_eq!(xml.matches("<a:effectLst>").count(), 1);
    assert_eq!(read(&saved).slides[0].shapes[first].shadow, Some(shadow));
    for name in changed(&source, &saved) {
        assert!(name == SLIDE || name == "docProps/app.xml", "{name}");
    }
    // Taken away again: the list goes with it, because the shape has no
    // style whose effects an empty list would have to hide.
    let mut presentation = read(&saved);
    presentation.slides[0].shapes[first].shadow = None;
    let again = save(saved.clone(), &presentation).unwrap();
    let xml = text(&again, SLIDE);
    assert!(
        !xml.contains("effectLst") && !xml.contains("outerShdw"),
        "{xml}"
    );
    assert!(read(&again).slides[0].shapes[first].shadow.is_none());
}

fn camera_box(id: u32, rev: i64, lat: i64) -> String {
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"T{id}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"500000\" y=\"{}\"/><a:ext cx=\"900000\" cy=\"400000\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr><a:scene3d><a:camera prst=\"orthographicFront\"><a:rot lat=\"{lat}\" lon=\"0\" rev=\"{rev}\"/></a:camera><a:lightRig rig=\"threePt\" dir=\"t\"/></a:scene3d></a:bodyPr><a:lstStyle/><a:p><a:r><a:rPr lang=\"en-US\"/><a:t>x</a:t></a:r></a:p></p:txBody></p:sp>",
        500_000 + i64::from(id) * 600_000
    )
}

#[test]
fn a_text_turned_by_the_camera_of_its_body_is_read_as_a_quarter_turn() {
    use aster_slides::TextDirection;
    let tree = format!(
        "{}{}{}{}",
        camera_box(2, 5_400_000, 0),
        camera_box(3, 16_200_000, 0),
        camera_box(4, 0, 0),
        camera_box(5, 5_400_000, 600_000)
    );
    let source = slide(&tree, "");
    let presentation = read(&source);
    let directions: Vec<TextDirection> = presentation.slides[0]
        .shapes
        .iter()
        .filter(|s| !s.inherited)
        .map(|s| s.text.as_ref().unwrap().direction)
        .collect();
    assert_eq!(
        directions,
        vec![
            TextDirection::Down,
            TextDirection::Up,
            TextDirection::Horizontal,
            // A tilted camera is a 3-D effect, not a turn of the text.
            TextDirection::Horizontal
        ]
    );
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), Vec::<String>::new());
}
