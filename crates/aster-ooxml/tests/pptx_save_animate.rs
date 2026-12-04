//! Saving edited animations: the main sequence put together again.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use aster_ooxml::pptx_save::{blank, save};
use aster_ooxml::{FormatCodec, Pptx};
use aster_slides::animate::{CATALOGUE, Move, NewEffect};
use aster_slides::{Presentation, Start};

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

/// The package with one part's text replaced.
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

fn text_box(id: u32, name: &str, paragraphs: &[&str], y: i64) -> String {
    let body: String = paragraphs
        .iter()
        .map(|t| format!("<a:p><a:r><a:rPr lang=\"en-US\"/><a:t>{t}</a:t></a:r></a:p>"))
        .collect();
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{name}\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"500000\" y=\"{y}\"/><a:ext cx=\"3000000\" cy=\"800000\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr/><a:lstStyle/>{body}</p:txBody></p:sp>"
    )
}

fn effect(id: u32, node: &str, spid: u32, range: Option<(u32, u32)>) -> String {
    let target = match range {
        Some((a, b)) => format!(
            "<p:spTgt spid=\"{spid}\"><p:txEl><p:pRg st=\"{a}\" end=\"{b}\"/></p:txEl></p:spTgt>"
        ),
        None => format!("<p:spTgt spid=\"{spid}\"/>"),
    };
    format!(
        "<p:par><p:cTn id=\"{id}\" presetID=\"10\" presetClass=\"entr\" presetSubtype=\"0\" fill=\"hold\" nodeType=\"{node}\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst><p:set><p:cBhvr><p:cTn id=\"{}\" dur=\"1\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst></p:cTn><p:tgtEl>{target}</p:tgtEl><p:attrNameLst><p:attrName>style.visibility</p:attrName></p:attrNameLst></p:cBhvr><p:to><p:strVal val=\"visible\"/></p:to></p:set><p:animEffect transition=\"in\" filter=\"fade\"><p:cBhvr><p:cTn id=\"{}\" dur=\"500\"/><p:tgtEl>{target}</p:tgtEl></p:cBhvr></p:animEffect></p:childTnLst></p:cTn></p:par>",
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

/// A deck whose one slide has shapes A (id 2), B (3, three paragraphs) and C
/// (4), and a main sequence of three steps: A comes in, B comes in by
/// paragraphs, C comes in.
const TRANSITION: &str =
    "<p:transition spd=\"slow\" advClick=\"0\" advTm=\"4000\"><p:wipe dir=\"r\"/></p:transition>";

fn animated(transition: &str) -> Vec<u8> {
    let base = blank::presentation(&NAMES);
    let tree = format!(
        "{}{}{}",
        text_box(2, "A", &["alpha"], 500_000),
        text_box(3, "B", &["one", "two", "three"], 1_500_000),
        text_box(4, "C", &["gamma"], 2_500_000)
    );
    let steps = format!(
        "{}{}{}",
        click(10, &effect(12, "clickEffect", 2, None)),
        click(20, &effect(22, "clickEffect", 3, Some((1, 2)))),
        click(30, &effect(32, "clickEffect", 4, None))
    );
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<p:sld xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{tree}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>{transition}<p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" restart=\"never\" nodeType=\"tmRoot\"><p:childTnLst><p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst>{steps}</p:childTnLst></p:cTn><p:prevCondLst><p:cond evt=\"onPrev\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:prevCondLst><p:nextCondLst><p:cond evt=\"onNext\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:nextCondLst></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst><p:bldLst><p:bldP spid=\"2\" grpId=\"0\"/><p:bldP spid=\"3\" grpId=\"0\" build=\"p\"/><p:bldP spid=\"4\" grpId=\"0\"/></p:bldLst></p:timing></p:sld>"
    );
    with_part(&base, SLIDE, &xml)
}

type Flat = (u32, u32, u32, Start, Option<(u32, u32)>, u32);

fn flat(p: &Presentation) -> Vec<Flat> {
    p.slides[0]
        .effects()
        .map(|e| {
            (
                e.shape,
                e.preset,
                e.subtype,
                e.start,
                e.paragraphs,
                e.duration_ms,
            )
        })
        .collect()
}

fn ctn_ids(xml: &str) -> Vec<u32> {
    xml.match_indices("<p:cTn id=\"")
        .map(|(i, m)| {
            let rest = &xml[i + m.len()..];
            rest[..rest.find('"').unwrap()].parse().unwrap()
        })
        .collect()
}

fn assert_sound(bytes: &[u8]) {
    let xml = text(bytes, SLIDE);
    let ids = ctn_ids(&xml);
    let mut sorted = ids.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), ids.len(), "duplicate cTn ids in {xml}");
    let shapes: Vec<String> = xml
        .match_indices("cNvPr id=\"")
        .map(|(i, m)| {
            let rest = &xml[i + m.len()..];
            rest[..rest.find('"').unwrap()].to_owned()
        })
        .collect();
    for (i, m) in xml.match_indices("spid=\"") {
        let rest = &xml[i + m.len()..];
        let id = &rest[..rest.find('"').unwrap()];
        assert!(shapes.iter().any(|s| s == id), "dangling spid {id}");
    }
}

fn add(p: &mut Presentation, key: &str, shape_id: u32) -> usize {
    let preset = aster_slides::animate::by_key(key).unwrap();
    let index = p.slides[0].shape_with_id(shape_id).unwrap();
    let id = p.slides[0].ensure_effect_id(index).unwrap();
    let new = NewEffect::new(preset, id);
    let effect = aster_ooxml::animate::make_effect(&new).unwrap();
    p.slides[0].push_effect(effect);
    p.slides[0].effect_count() - 1
}

#[test]
fn every_catalogue_entry_is_written_and_read_back_as_the_same_effect() {
    for preset in CATALOGUE {
        let source = animated(TRANSITION);
        let mut presentation = read(&source);
        let before = flat(&presentation);
        let at = add(&mut presentation, preset.key, 4);
        let expected = flat(&presentation);
        assert_eq!(expected.len(), before.len() + 1);
        let saved = save(source.clone(), &presentation).unwrap();
        assert_sound(&saved);
        let after = read(&saved);
        assert_eq!(flat(&after), expected, "{}", preset.key);
        assert_eq!(after.slides[0].effect(at).unwrap().preset, preset.preset);
        // Saving what was read changes nothing.
        let again = save(saved.clone(), &after).unwrap();
        assert_eq!(
            changed(&saved, &again),
            Vec::<String>::new(),
            "{}",
            preset.key
        );
    }
}

#[test]
fn an_effect_nobody_touched_keeps_its_bytes() {
    let source = animated(TRANSITION);
    let mut presentation = read(&source);
    add(&mut presentation, "fade", 4);
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(xml.contains(&effect(12, "clickEffect", 2, None)));
    assert!(xml.contains(&effect(22, "clickEffect", 3, Some((1, 2)))));
    assert!(xml.contains(&effect(32, "clickEffect", 4, None)));
    assert!(xml.contains(TRANSITION));
    assert_eq!(read(&saved).slides[0].animation.len(), 4);
}

/// The reader of a deck gives a theme colour in an effect its RGB; the saver
/// reads the part again without the theme. The difference is not an edit.
#[test]
fn a_theme_colour_in_an_effect_is_not_an_edit() {
    let plain = animated(TRANSITION);
    let colour = "<p:animClr clrSpc=\"rgb\"><p:cBhvr><p:cTn id=\"90\" dur=\"500\" fill=\"hold\"/><p:tgtEl><p:spTgt spid=\"2\"/></p:tgtEl><p:attrNameLst><p:attrName>fillcolor</p:attrName></p:attrNameLst></p:cBhvr><p:to><a:schemeClr val=\"accent2\"/></p:to></p:animClr>";
    let xml = text(&plain, SLIDE).replacen("<p:animEffect", &format!("{colour}<p:animEffect"), 1);
    let source = with_part(&plain, SLIDE, &xml);
    let presentation = read(&source);
    let seen = format!(
        "{:?}",
        presentation.slides[0].animation[0].effects[0].behaviours
    );
    assert!(seen.contains("Rgb") && !seen.contains("Scheme"), "{seen}");
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), Vec::<String>::new());
}

#[test]
fn moving_and_removing_effects_is_saved_and_read_back() {
    let source = animated(TRANSITION);
    let mut presentation = read(&source);
    assert_eq!(presentation.slides[0].move_effect_to(0, 2), Some(2));
    let expected = flat(&presentation);
    let saved = save(source.clone(), &presentation).unwrap();
    assert_sound(&saved);
    assert_eq!(flat(&read(&saved)), expected);
    let mut presentation = read(&saved);
    assert!(presentation.slides[0].remove_effect(1));
    let expected = flat(&presentation);
    let saved = save(saved, &presentation).unwrap();
    assert_sound(&saved);
    assert_eq!(flat(&read(&saved)), expected);
    // All gone: the timing is too.
    let mut presentation = read(&saved);
    while presentation.slides[0].remove_effect(0) {}
    let saved = save(saved, &presentation).unwrap();
    assert!(!text(&saved, SLIDE).contains("timing"));
    let _ = Move::Later;
}

#[test]
fn a_slide_without_timing_gets_one_in_schema_order() {
    let source = animated(TRANSITION);
    let xml = text(&source, SLIDE);
    let cut = xml.find("<p:timing>").unwrap();
    let plain = with_part(&source, SLIDE, &format!("{}</p:sld>", &xml[..cut]));
    let mut presentation = read(&plain);
    assert!(presentation.slides[0].animation.is_empty());
    add(&mut presentation, "fly-in", 3);
    let saved = save(plain, &presentation).unwrap();
    assert_sound(&saved);
    let xml = text(&saved, SLIDE);
    assert!(xml.find("</p:transition><p:timing>").is_some());
    assert!(xml.contains("<p:bldP spid=\"3\" grpId=\"0\""));
    assert_eq!(read(&saved).slides[0].animation.len(), 1);
}

#[test]
fn a_new_shape_with_an_effect_is_named_by_its_written_id() {
    let source = animated(TRANSITION);
    let mut presentation = read(&source);
    let mut shape = presentation.slides[0].shapes[0].clone();
    shape.source = None;
    shape.anim_id = 0;
    presentation.slides[0].shapes.push(shape);
    let index = presentation.slides[0].shapes.len() - 1;
    let id = presentation.slides[0].ensure_effect_id(index).unwrap();
    let preset = aster_slides::animate::by_key("fade").unwrap();
    let effect = aster_ooxml::animate::make_effect(&NewEffect::new(preset, id)).unwrap();
    presentation.slides[0].push_effect(effect);
    let saved = save(source, &presentation).unwrap();
    assert_sound(&saved);
    let after = read(&saved);
    let last = after.slides[0].effects().last().unwrap().shape;
    assert!(after.slides[0].shape_with_id(last).is_some());
    assert!(last >= 5);
}
