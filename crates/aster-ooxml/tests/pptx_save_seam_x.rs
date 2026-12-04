//! Seams between the animation and the shape features of Slides batch 4, as
//! the saver writes them: a shape that has effects and a connector glued to
//! it goes away, a group that has effects is taken apart.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use aster_ooxml::pptx_save::{blank, save};
use aster_ooxml::{FormatCodec, Pptx};
use aster_slides::Presentation;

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

fn text(bytes: &[u8]) -> String {
    String::from_utf8(parts(bytes)[SLIDE].clone()).unwrap()
}

fn read(bytes: &[u8]) -> Presentation {
    Pptx.read(bytes.to_vec()).unwrap()
}

fn with_slide(bytes: &[u8], new: &str) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    let mut writer = zip::ZipWriter::new(&mut out);
    let options = zip::write::SimpleFileOptions::default();
    for (name, data) in parts(bytes) {
        writer.start_file(&name, options).unwrap();
        if name == SLIDE {
            writer.write_all(new.as_bytes()).unwrap();
        } else {
            writer.write_all(&data).unwrap();
        }
    }
    writer.finish().unwrap();
    out.into_inner()
}

fn rect(id: u32, x: i64, y: i64) -> String {
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"s{id}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"1000000\" cy=\"500000\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill></p:spPr></p:sp>"
    )
}

fn group(id: u32, members: &str) -> String {
    format!(
        "<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"{id}\" name=\"g{id}\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"500000\" y=\"500000\"/><a:ext cx=\"3000000\" cy=\"1500000\"/><a:chOff x=\"500000\" y=\"500000\"/><a:chExt cx=\"3000000\" cy=\"1500000\"/></a:xfrm></p:grpSpPr>{members}</p:grpSp>"
    )
}

fn connector(id: u32, start: u32, end: u32) -> String {
    format!(
        "<p:cxnSp><p:nvCxnSpPr><p:cNvPr id=\"{id}\" name=\"c{id}\"/><p:cNvCxnSpPr><a:stCxn id=\"{start}\" idx=\"3\"/><a:endCxn id=\"{end}\" idx=\"1\"/></p:cNvCxnSpPr><p:nvPr/></p:nvCxnSpPr><p:spPr><a:xfrm><a:off x=\"1500000\" y=\"750000\"/><a:ext cx=\"3500000\" cy=\"2250000\"/></a:xfrm><a:prstGeom prst=\"line\"><a:avLst/></a:prstGeom><a:ln w=\"12700\"><a:solidFill><a:srgbClr val=\"000000\"/></a:solidFill></a:ln></p:spPr></p:cxnSp>"
    )
}

fn effect(id: u32, spid: u32) -> String {
    let target = format!("<p:spTgt spid=\"{spid}\"/>");
    format!(
        "<p:par><p:cTn id=\"{id}\" presetID=\"10\" presetClass=\"entr\" presetSubtype=\"0\" fill=\"hold\" nodeType=\"clickEffect\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst><p:set><p:cBhvr><p:cTn id=\"{}\" dur=\"1\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst></p:cTn><p:tgtEl>{target}</p:tgtEl><p:attrNameLst><p:attrName>style.visibility</p:attrName></p:attrNameLst></p:cBhvr><p:to><p:strVal val=\"visible\"/></p:to></p:set><p:animEffect transition=\"in\" filter=\"fade\"><p:cBhvr><p:cTn id=\"{}\" dur=\"500\"/><p:tgtEl>{target}</p:tgtEl></p:cBhvr></p:animEffect></p:childTnLst></p:cTn></p:par>",
        id + 1,
        id + 2
    )
}

fn click(id: u32, inner: &str) -> String {
    format!(
        "<p:par><p:cTn id=\"{id}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"indefinite\"/></p:stCondLst><p:childTnLst><p:par><p:cTn id=\"{}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>{inner}</p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>",
        id + 1
    )
}

/// A group (id 10) of two boxes (11, 12), a box (5) and a connector (6) from
/// the box 12 in the group to the box 5; the group, the box 12 in it and the
/// box 5 each come in on a click.
fn deck() -> Vec<u8> {
    let base = blank::presentation(&NAMES);
    let tree = format!(
        "{}{}{}",
        group(
            10,
            &format!(
                "{}{}",
                rect(11, 500_000, 500_000),
                rect(12, 2_500_000, 1_500_000)
            )
        ),
        rect(5, 5_000_000, 3_000_000),
        connector(6, 12, 5)
    );
    let steps = format!(
        "{}{}{}",
        click(20, &effect(22, 10)),
        click(30, &effect(32, 12)),
        click(40, &effect(42, 5))
    );
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<p:sld xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{tree}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr><p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" restart=\"never\" nodeType=\"tmRoot\"><p:childTnLst><p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst>{steps}</p:childTnLst></p:cTn><p:prevCondLst><p:cond evt=\"onPrev\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:prevCondLst><p:nextCondLst><p:cond evt=\"onNext\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:nextCondLst></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst><p:bldLst><p:bldP spid=\"12\" grpId=\"0\" animBg=\"1\"/><p:bldP spid=\"5\" grpId=\"0\" animBg=\"1\"/></p:bldLst></p:timing></p:sld>"
    );
    with_slide(&base, &xml)
}

fn numbers_after(xml: &str, key: &str) -> Vec<String> {
    xml.match_indices(key)
        .map(|(i, m)| {
            let rest = &xml[i + m.len()..];
            rest[..rest.find('"').unwrap()].to_owned()
        })
        .collect()
}

/// Everything in the slide that names a shape names one that is there.
fn assert_no_dangling(bytes: &[u8]) {
    let xml = text(bytes);
    let shapes = numbers_after(&xml, "cNvPr id=\"");
    for key in ["spid=\"", "<a:stCxn id=\"", "<a:endCxn id=\""] {
        for id in numbers_after(&xml, key) {
            assert!(shapes.contains(&id), "{key}{id} names a shape that is gone");
        }
    }
    let mut ctn = numbers_after(&xml, "<p:cTn id=\"");
    let all = ctn.len();
    ctn.sort();
    ctn.dedup();
    assert_eq!(ctn.len(), all, "cTn ids are unique");
}

#[test]
fn the_deck_reads_as_it_is_built() {
    let p = read(&deck());
    let slide = &p.slides[0];
    assert_eq!(slide.effects().count(), 3);
    assert_eq!(slide.groups.len(), 1);
    let connector = slide.shapes.iter().find(|s| s.can_connect()).unwrap();
    assert!(connector.connections[0].is_some() && connector.connections[1].is_some());
}

#[test]
fn deleting_an_animated_shape_that_a_connector_is_glued_to_leaves_no_dangling_name() {
    let source = deck();
    let mut p = read(&source);
    {
        let slide = &mut p.slides[0];
        let at = slide.shape_with_id(12).unwrap();
        slide.shapes.remove(at);
        slide.tidy_groups();
        slide.tidy_connections();
    }
    let saved = save(source, &p).unwrap();
    assert_no_dangling(&saved);
    let xml = text(&saved);
    assert!(!xml.contains("<a:stCxn"), "the cut start is not written");
    assert!(
        xml.contains("<a:endCxn id=\"5\""),
        "the other end stays glued"
    );
    let after = read(&saved);
    let targets: Vec<u32> = after.slides[0].effects().map(|e| e.shape).collect();
    assert_eq!(targets, vec![10, 5], "the effect of the shape went with it");
}

#[test]
fn taking_a_group_apart_drops_the_effects_of_the_group_and_keeps_those_of_its_members() {
    let source = deck();
    let mut p = read(&source);
    {
        let slide = &mut p.slides[0];
        let id = slide.groups[0].id;
        assert!(!slide.ungroup(id).is_empty());
    }
    let saved = save(source, &p).unwrap();
    assert_no_dangling(&saved);
    let after = read(&saved);
    let targets: Vec<u32> = after.slides[0].effects().map(|e| e.shape).collect();
    assert_eq!(
        targets,
        vec![12, 5],
        "the group's effect is gone, the member's stays"
    );
    assert!(after.slides[0].groups.is_empty());
    // The connector is still glued to the member.
    let connector = after.slides[0]
        .shapes
        .iter()
        .find(|s| s.can_connect())
        .unwrap();
    assert!(connector.connections.iter().all(Option::is_some));
}
