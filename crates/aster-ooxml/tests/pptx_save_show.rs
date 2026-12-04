//! Saving what a slide does in a show: transitions and the animation tree.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

use aster_ooxml::pptx_save::{blank, save};
use aster_ooxml::{FormatCodec, Pptx};
use aster_slides::{Direction, Presentation, Scope, ShapeSource, Transition, TransitionKind};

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

fn dangling(bytes: &[u8], part: &str) -> Vec<String> {
    let xml = text(bytes, part);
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

fn shape_with_id(presentation: &Presentation, id: u32) -> usize {
    presentation.slides[0].shape_with_id(id).unwrap()
}

#[test]
fn the_deck_reads_its_transition_and_steps_and_saves_back_unchanged() {
    let source = animated(TRANSITION);
    let presentation = read(&source);
    let slide = &presentation.slides[0];
    let transition = slide.transition.as_ref().unwrap();
    assert_eq!(transition.kind, TransitionKind::Wipe);
    assert_eq!(transition.direction, Some(Direction::Right));
    assert_eq!(transition.duration_ms, 1000);
    assert!(!transition.on_click);
    assert_eq!(transition.after_ms, Some(4000));
    assert_eq!(slide.animation.len(), 3);
    assert_eq!(slide.animation[1].effects[0].paragraphs, Some((1, 2)));
    assert_eq!(slide.shape_with_id(3), Some(1));
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(changed(&source, &saved), Vec::<String>::new());
}

#[test]
fn deleting_an_animated_shape_takes_its_effects_out_and_nothing_else_changes() {
    let source = animated(TRANSITION);
    let mut presentation = read(&source);
    let a = shape_with_id(&presentation, 2);
    presentation.slides[0].shapes.remove(a);
    let saved = save(source.clone(), &presentation).unwrap();
    let after = read(&saved);
    assert_eq!(after.slides[0].animation.len(), 2);
    assert!(
        after.slides[0]
            .animation
            .iter()
            .flat_map(|s| &s.effects)
            .all(|e| e.shape != 2)
    );
    assert_eq!(dangling(&saved, SLIDE), Vec::<String>::new());
    let xml = text(&saved, SLIDE);
    assert!(!xml.contains("<p:bldP spid=\"2\""));
    assert!(xml.contains("<p:bldP spid=\"3\""));
    // The transition and the other effects are as they were, byte for byte.
    assert!(xml.contains(TRANSITION));
    assert!(xml.contains(&effect(22, "clickEffect", 3, Some((1, 2)))));
    assert!(xml.contains(&click(30, &effect(32, "clickEffect", 4, None))));
    assert!(changed(&source, &saved).contains(&SLIDE.to_owned()));
    for name in changed(&source, &saved) {
        assert!(
            name == SLIDE || name == "docProps/app.xml",
            "unexpected change: {name}"
        );
    }
    // The other two animated shapes go too: no timing left.
    let mut presentation = read(&source);
    for id in [4, 3, 2] {
        let i = shape_with_id(&presentation, id);
        presentation.slides[0].shapes.remove(i);
    }
    let saved = save(source.clone(), &presentation).unwrap();
    assert!(!text(&saved, SLIDE).contains("timing"));
    assert!(text(&saved, SLIDE).contains("</p:transition></p:sld>"));
    assert!(read(&saved).slides[0].animation.is_empty());
}

#[test]
fn a_copy_of_an_animated_shape_has_no_animation_and_a_copied_slide_keeps_its_own() {
    let source = animated(TRANSITION);
    let mut presentation = read(&source);
    // A copy of shape A, as the view makes one.
    let a = shape_with_id(&presentation, 2);
    let mut copy = presentation.slides[0].shapes[a].clone();
    copy.source = Some(ShapeSource {
        copy: true,
        ..copy.source.clone().unwrap()
    });
    presentation.slides[0].shapes.push(copy);
    // And a copy of the slide.
    let slide = presentation.slides[0].clone();
    let mut second = slide;
    second.source = Some(std::sync::Arc::new(aster_slides::SlideSource {
        copy: true,
        ..(**presentation.slides[0].source.as_ref().unwrap()).clone()
    }));
    presentation.slides.push(second);
    let saved = save(source.clone(), &presentation).unwrap();
    let after = read(&saved);
    assert_eq!(after.slides.len(), 2);
    // The first slide's timing is as it was: the copy (a new id) is in none.
    assert_eq!(after.slides[0].animation, read(&source).slides[0].animation);
    assert_eq!(after.slides[0].shapes.len(), 4);
    assert_eq!(dangling(&saved, SLIDE), Vec::<String>::new());
    // The copied slide kept its transition and steps.
    assert_eq!(after.slides[1].animation.len(), 3);
    assert_eq!(after.slides[1].transition, after.slides[0].transition);
    assert_eq!(
        dangling(&saved, "ppt/slides/slide2.xml"),
        Vec::<String>::new()
    );
}

#[test]
fn paragraph_effects_go_when_the_paragraphs_of_their_shape_change_in_number() {
    let source = animated(TRANSITION);
    let mut presentation = read(&source);
    let b = shape_with_id(&presentation, 3);
    let body = presentation.slides[0].shapes[b].text.as_mut().unwrap();
    let end = body.end();
    body.insert(end, "\nfour");
    let saved = save(source.clone(), &presentation).unwrap();
    let after = read(&saved);
    // B's effect (by paragraphs) went with its step; the others stay.
    assert_eq!(after.slides[0].animation.len(), 2);
    let xml = text(&saved, SLIDE);
    assert!(!xml.contains("pRg"));
    assert!(xml.contains("spid=\"2\"") && xml.contains("spid=\"4\""));
    assert!(xml.contains("<p:transition"));
}

#[test]
fn taking_animations_away_removes_them_from_the_file() {
    let source = animated(TRANSITION);
    // Of one shape.
    let mut presentation = read(&source);
    let b = shape_with_id(&presentation, 3);
    assert!(presentation.slides[0].remove_animations(Some(&[b])));
    let saved = save(source.clone(), &presentation).unwrap();
    let after = read(&saved);
    assert_eq!(after.slides[0].animation.len(), 2);
    assert!(text(&saved, SLIDE).contains("A") && !text(&saved, SLIDE).contains("pRg"));
    assert_eq!(dangling(&saved, SLIDE), Vec::<String>::new());
    // Of all.
    let mut presentation = read(&source);
    assert!(presentation.slides[0].remove_animations(None));
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(!xml.contains("timing") && !xml.contains("bldP"));
    assert!(xml.contains(TRANSITION));
    assert!(read(&saved).slides[0].animation.is_empty());
}

#[test]
fn transitions_are_written_and_edited_in_the_right_form() {
    let source = animated("");
    let mut presentation = read(&source);
    assert!(presentation.slides[0].transition.is_none());
    let push = Transition {
        direction: Some(Direction::Up),
        ..Transition::new(TransitionKind::Push)
    };
    presentation.slides[0].transition = Some(push.clone());
    let saved = save(source.clone(), &presentation).unwrap();
    let xml = text(&saved, SLIDE);
    assert!(xml.contains(
        "</p:clrMapOvr><p:transition spd=\"med\"><p:push dir=\"u\"/></p:transition><p:timing>"
    ));
    assert_eq!(read(&saved).slides[0].transition, Some(push));
    // Only the slide part changed.
    for name in changed(&source, &saved) {
        assert!(name == SLIDE || name == "docProps/app.xml", "{name}");
    }

    // A kind of PowerPoint 2010 is written with a fade to fall back on, and
    // a change of duration alone leaves it as it is.
    let mut presentation = read(&saved);
    let ripple = Transition {
        direction: Some(Direction::Center),
        duration_ms: 1500,
        ..Transition::new(TransitionKind::Ripple)
    };
    presentation.slides[0].transition = Some(ripple.clone());
    let saved2 = save(saved.clone(), &presentation).unwrap();
    let xml = text(&saved2, SLIDE);
    assert!(xml.contains("<mc:AlternateContent"));
    assert!(xml.contains("Requires=\"p14\""));
    assert!(xml.contains("<p14:ripple dir=\"center\"/>"));
    assert!(xml.contains(
        "<mc:Fallback><p:transition spd=\"slow\"><p:fade/></p:transition></mc:Fallback>"
    ));
    assert_eq!(read(&saved2).slides[0].transition, Some(ripple.clone()));
    let mut presentation = read(&saved2);
    let mut slower = ripple;
    slower.duration_ms = 2500;
    slower.after_ms = Some(1000);
    presentation.slides[0].transition = Some(slower.clone());
    let saved3 = save(saved2.clone(), &presentation).unwrap();
    let xml = text(&saved3, SLIDE);
    assert!(xml.contains("p14:dur=\"2500\"") && xml.contains("advTm=\"1000\""));
    assert!(xml.contains("<p14:ripple dir=\"center\"/>"));
    assert_eq!(read(&saved3).slides[0].transition, Some(slower));
    // None takes the whole wrapper away.
    let mut presentation = read(&saved3);
    presentation.slides[0].transition = None;
    let saved4 = save(saved3.clone(), &presentation).unwrap();
    let xml = text(&saved4, SLIDE);
    assert!(!xml.contains("<p:transition") && !xml.contains("AlternateContent"));
    assert!(xml.contains("<p:timing>"));
    assert!(read(&saved4).slides[0].transition.is_none());
}

#[test]
fn a_new_slide_gets_its_transition_and_the_scope_helper_names_slides() {
    let source = blank::presentation(&NAMES);
    let mut presentation = read(&source);
    presentation.slides[0].transition = Some(Transition::new(TransitionKind::Fade));
    let saved = save(source.clone(), &presentation).unwrap();
    assert_eq!(
        read(&saved).slides[0].transition,
        Some(Transition::new(TransitionKind::Fade))
    );
    assert_eq!(presentation.scope_slides(Scope::All, 0, &[]), vec![0]);
    assert_eq!(
        presentation.scope_slides(Scope::Current, 7, &[]),
        Vec::<usize>::new()
    );
}
