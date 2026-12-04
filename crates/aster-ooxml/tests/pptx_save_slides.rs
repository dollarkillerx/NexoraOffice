//! Saving what the slide view's commands change: hidden slides, a new
//! layout, copies of shapes, shapes pasted from another presentation, and
//! the document properties.

mod common;

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use aster_ooxml::pptx_save::{blank, save};
use aster_slides::clip::as_new_shape;
use aster_slides::{Presentation, Run};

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

fn text(bytes: &[u8], part: &str) -> String {
    String::from_utf8(parts(bytes)[part].clone()).unwrap()
}

fn changed(before: &[u8], after: &[u8]) -> Vec<String> {
    let (a, b) = (parts(before), parts(after));
    let mut out: Vec<String> = a
        .keys()
        .chain(b.keys())
        .filter(|n| a.get(*n) != b.get(*n))
        .cloned()
        .collect();
    out.sort();
    out.dedup();
    out
}

fn read(bytes: &[u8]) -> Presentation {
    aster_ooxml::pptx::read(bytes.to_vec()).unwrap()
}

const APP: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\" xmlns:vt=\"http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes\"><Words>0</Words><Application>X</Application><Slides>1</Slides><Notes>0</Notes><HiddenSlides>0</HiddenSlides><HeadingPairs><vt:vector size=\"4\" baseType=\"variant\"><vt:variant><vt:lpstr>Theme</vt:lpstr></vt:variant><vt:variant><vt:i4>1</vt:i4></vt:variant><vt:variant><vt:lpstr>Titel</vt:lpstr></vt:variant><vt:variant><vt:i4>1</vt:i4></vt:variant></vt:vector></HeadingPairs><TitlesOfParts><vt:vector size=\"2\" baseType=\"lpstr\"><vt:lpstr>Office Theme</vt:lpstr><vt:lpstr>PowerPoint Presentation</vt:lpstr></vt:vector></TitlesOfParts></Properties>";

/// The blank deck with a `docProps/app.xml`.
fn deck() -> Vec<u8> {
    let bytes = blank::presentation(&NAMES);
    let mut all = parts(&bytes);
    all.insert("docProps/app.xml".to_owned(), APP.as_bytes().to_vec());
    let list: Vec<(&str, &[u8])> = all
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();
    common::package(&list)
}

#[test]
fn nothing_changed_keeps_every_part() {
    let source = deck();
    let saved = save(source.clone(), &read(&source)).unwrap();
    assert_eq!(changed(&source, &saved), Vec::<String>::new());
}

#[test]
fn a_hidden_slide_gets_show_zero_and_the_properties_follow() {
    let source = deck();
    let mut p = read(&source);
    p.slides[0].hidden = true;
    let saved = save(source.clone(), &p).unwrap();
    assert_eq!(
        changed(&source, &saved),
        vec!["docProps/app.xml", "ppt/slides/slide1.xml"]
    );
    let slide = text(&saved, "ppt/slides/slide1.xml");
    assert!(slide.contains(" show=\"0\""));
    assert!(read(&saved).slides[0].hidden);
    let app = text(&saved, "docProps/app.xml");
    assert!(app.contains("<HiddenSlides>1</HiddenSlides>"));
    assert!(app.contains("<Slides>1</Slides>") && app.contains("<Words>0</Words>"));
    // Shown again: the attribute goes, and the file is the first one.
    let mut p = read(&saved);
    p.slides[0].hidden = false;
    let back = save(saved.clone(), &p).unwrap();
    assert_eq!(
        text(&back, "ppt/slides/slide1.xml"),
        text(&source, "ppt/slides/slide1.xml")
    );
    assert!(text(&back, "docProps/app.xml").contains("<HiddenSlides>0</HiddenSlides>"));
}

#[test]
fn added_slides_and_notes_update_counts_and_titles_by_position() {
    let source = deck();
    let mut p = read(&source);
    let mut new = p.layouts[1].slide.clone();
    new.notes = Some("N".into());
    // A title for the new slide.
    let title = new
        .shapes
        .iter_mut()
        .find(|s| s.placeholder.as_ref().is_some_and(|p| p.kind == "title"))
        .unwrap();
    let body = title.text.as_mut().unwrap();
    let end = body.end();
    body.insert(end, "Second");
    p.slides.push(new);
    let saved = save(source.clone(), &p).unwrap();
    let app = text(&saved, "docProps/app.xml");
    assert!(app.contains("<Slides>2</Slides>"));
    assert!(app.contains("<Notes>1</Notes>"));
    // The last pair counts the titles, whatever it is called.
    assert!(app.contains("<vt:lpstr>Titel</vt:lpstr></vt:variant><vt:variant><vt:i4>2</vt:i4>"));
    assert!(app.contains("<vt:i4>1</vt:i4></vt:variant><vt:variant><vt:lpstr>Titel"));
    assert!(app.contains("<vt:vector size=\"3\" baseType=\"lpstr\">"));
    assert!(app.contains("<vt:lpstr>Office Theme</vt:lpstr><vt:lpstr>PowerPoint Presentation</vt:lpstr><vt:lpstr>Second</vt:lpstr>"));
    // Deleting it again restores the counts.
    let mut q = read(&saved);
    q.slides.pop();
    let back = save(saved, &q).unwrap();
    let app = text(&back, "docProps/app.xml");
    assert!(app.contains("<Slides>1</Slides>") && app.contains("<Notes>0</Notes>"));
    assert!(app.contains("<vt:vector size=\"2\" baseType=\"lpstr\">"));
}

#[test]
fn a_part_that_does_not_fit_is_left_alone() {
    let bytes = blank::presentation(&NAMES);
    let mut all = parts(&bytes);
    let odd = APP.replace("<Slides>1</Slides>", "<Slides>7</Slides>");
    all.insert("docProps/app.xml".to_owned(), odd.clone().into_bytes());
    let list: Vec<(&str, &[u8])> = all
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();
    let source = common::package(&list);
    let mut p = read(&source);
    p.slides[0].hidden = true;
    let saved = save(source, &p).unwrap();
    assert_eq!(text(&saved, "docProps/app.xml"), odd);
}

#[test]
fn a_new_layout_changes_the_relationship_and_the_placeholders() {
    let source = deck();
    let mut p = read(&source);
    let (old, new) = (p.layouts[0].clone(), p.layouts[1].clone());
    assert!(aster_slides::layout::set_layout(
        &mut p.slides[0],
        Some(&old),
        &new,
        1
    ));
    let saved = save(source.clone(), &p).unwrap();
    let rels = text(&saved, "ppt/slides/_rels/slide1.xml.rels");
    assert!(rels.contains(&new.part.replace("ppt/", "../")));
    let slide = text(&saved, "ppt/slides/slide1.xml");
    assert!(!slide.contains("ctrTitle"), "{slide}");
    assert!(slide.contains("<p:ph type=\"title\"/>"));
    // Placeholders not moved keep inheriting their frame: none written.
    assert_eq!(slide.matches("<a:xfrm").count(), 1, "{slide}");
    let back = read(&saved);
    assert_eq!(back.slides[0].layout, Some(1));
    assert!(
        back.slides[0]
            .shapes
            .iter()
            .any(|s| s.placeholder.as_ref().is_some_and(|p| p.kind == "title"))
    );
    // Only the slide and its relationships changed.
    let names = changed(&source, &saved);
    assert_eq!(
        names,
        vec!["ppt/slides/_rels/slide1.xml.rels", "ppt/slides/slide1.xml"]
    );
}

#[test]
fn empty_placeholders_the_new_layout_lacks_leave_the_slide_part() {
    let source = deck();
    let mut p = read(&source);
    let (old, new) = (p.layouts[0].clone(), p.layouts[4].clone());
    // The title gets text, the subtitle stays empty.
    let title = p.slides[0]
        .shapes
        .iter()
        .position(|s| s.placeholder.as_ref().is_some_and(|p| p.kind == "ctrTitle"))
        .unwrap();
    let mut with_text = p.clone();
    let body = with_text.slides[0].shapes[title].text.as_mut().unwrap();
    let at = body.end();
    body.insert(at, "KEEP");
    assert!(aster_slides::layout::set_layout(
        &mut with_text.slides[0],
        Some(&old),
        &new,
        4
    ));
    let saved = save(source.clone(), &with_text).unwrap();
    let slide = text(&saved, "ppt/slides/slide1.xml");
    assert!(slide.contains("KEEP"), "{slide}");
    assert_eq!(slide.matches("<p:sp>").count(), 1, "{slide}");
    let back = read(&saved);
    assert_eq!(back.slides[0].plain_text(), "KEEP");
    // Nothing typed: no shape is left.
    assert!(aster_slides::layout::set_layout(
        &mut p.slides[0],
        Some(&old),
        &new,
        4
    ));
    let saved = save(source, &p).unwrap();
    let slide = text(&saved, "ppt/slides/slide1.xml");
    assert_eq!(slide.matches("<p:sp>").count(), 0, "{slide}");
    let back = read(&saved);
    assert!(back.slides[0].shapes.iter().all(|s| s.inherited));
}

#[test]
fn copies_of_shapes_get_new_ids_and_creation_ids() {
    let bytes = blank::presentation(&NAMES);
    let mut all = parts(&bytes);
    let slide = String::from_utf8(all["ppt/slides/slide1.xml"].clone()).unwrap();
    // Give the first shape a creation id.
    let at = slide.find("<p:cNvPr id=\"2\"").unwrap();
    let end = slide[at..].find("/>").unwrap() + at + 2;
    let tag = &slide[at..end];
    let with = format!(
        "{}><a:extLst><a:ext uri=\"{{FF2B5EF4-FFF2-40B4-BE49-F238E27FC236}}\"><a16:creationId xmlns:a16=\"http://schemas.microsoft.com/office/drawing/2014/main\" id=\"{{11111111-2222-3333-4444-555555555555}}\"/></a:ext></a:extLst></p:cNvPr>",
        &tag[..tag.len() - 2]
    );
    let patched = slide.replacen(tag, &with, 1);
    all.insert("ppt/slides/slide1.xml".to_owned(), patched.into_bytes());
    let list: Vec<(&str, &[u8])> = all
        .iter()
        .map(|(n, d)| (n.as_str(), d.as_slice()))
        .collect();
    let source = common::package(&list);
    let mut p = read(&source);
    let mut copy = p.slides[0].shapes[0].clone();
    copy.source.as_mut().unwrap().copy = true;
    copy.frame.x += 1000;
    p.slides[0].shapes.push(copy);
    let saved = save(source, &p).unwrap();
    let slide = text(&saved, "ppt/slides/slide1.xml");
    assert_eq!(
        slide
            .matches("11111111-2222-3333-4444-555555555555")
            .count(),
        1
    );
    assert_eq!(slide.matches("creationId").count(), 2, "{slide}");
    let ids: Vec<&str> = slide
        .match_indices("<p:cNvPr id=\"")
        .map(|(i, _)| &slide[i + 13..i + 16])
        .collect();
    let mut unique = ids.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(ids.len(), unique.len(), "{ids:?}");
    assert_eq!(
        read(&saved).slides[0].shapes.len(),
        p.slides[0].shapes.len()
    );
}

#[test]
fn a_shape_pasted_from_another_presentation_keeps_its_text_look() {
    let source = deck();
    let mut from = read(&blank::presentation(&NAMES));
    // A title typed into, with a look of its own.
    let title = &mut from.slides[0].shapes[0];
    let body = title.text.as_mut().unwrap();
    let end = body.end();
    body.insert(end, "Pasted");
    let run: &mut Run = &mut body.paragraphs[0].runs[0];
    run.size = 33.0;
    run.bold = true;
    run.font = Some("Courier New".into());
    run.color = Some([1, 2, 3, 255]);
    let shape = as_new_shape(&from.slides[0].shapes[0]);
    let mut p = read(&source);
    p.slides[0].shapes.push(shape);
    let saved = save(source, &p).unwrap();
    let slide = text(&saved, "ppt/slides/slide1.xml");
    assert!(slide.contains("Pasted"));
    assert!(slide.contains("sz=\"3300\"") && slide.contains("b=\"1\""));
    assert!(
        slide.contains("<a:latin typeface=\"Courier New\"/>"),
        "{slide}"
    );
    assert!(slide.contains("010203"));
    let back = read(&saved);
    let pasted = back.slides[0].shapes.last().unwrap();
    assert_eq!(pasted.text.as_ref().unwrap().plain_text(), "Pasted");
    let run = &pasted.text.as_ref().unwrap().paragraphs[0].runs[0];
    assert_eq!((run.size, run.bold), (33.0, true));
    assert_eq!(run.font.as_deref(), Some("Courier New"));
    assert!(pasted.placeholder.is_none());
}
