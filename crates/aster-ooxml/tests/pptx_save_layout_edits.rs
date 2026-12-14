//! Saving text that was edited and then put on another layout: what the
//! user typed or formatted before the layout changed is a change like any
//! other, while text that only inherits a different look is not.

mod common;

use std::io::{Cursor, Read};

use aster_ooxml::pptx_save::{blank, save};
use aster_slides::edit::TextPos;
use aster_slides::layout::{set_layout, set_layout_as};
use aster_slides::{Align, Presentation, Shape};

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn read(bytes: &[u8]) -> Presentation {
    aster_ooxml::pptx::read(bytes.to_vec()).unwrap()
}

fn slide_xml(bytes: &[u8]) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = String::new();
    archive
        .by_name("ppt/slides/slide1.xml")
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    out
}

fn is_title(shape: &Shape) -> bool {
    !shape.inherited
        && shape
            .placeholder
            .as_ref()
            .is_some_and(|p| p.kind == "ctrTitle" || p.kind == "title")
}

fn title_of(p: &Presentation) -> &Shape {
    p.slides[0].shapes.iter().find(|s| is_title(s)).unwrap()
}

fn title_mut(p: &mut Presentation) -> &mut Shape {
    p.slides[0].shapes.iter_mut().find(|s| is_title(s)).unwrap()
}

fn title_text(p: &Presentation) -> Vec<String> {
    title_of(p)
        .text
        .as_ref()
        .unwrap()
        .paragraphs
        .iter()
        .map(|para| para.runs.iter().map(|r| r.text.as_str()).collect())
        .collect()
}

/// A deck whose title already holds two paragraphs of text, as read from a
/// file, and the layouts to move between.
fn deck_with_title() -> Vec<u8> {
    let source = blank::presentation(&NAMES);
    let mut p = read(&source);
    let body = title_mut(&mut p).text.as_mut().unwrap();
    let at = body.end();
    let at = body.insert(at, "First");
    let at = body.split(at);
    body.insert(at, "Second");
    save(source, &p).unwrap()
}

fn to_layout_1(p: &mut Presentation) {
    let (old, new) = (p.layouts[0].clone(), p.layouts[1].clone());
    assert!(set_layout(&mut p.slides[0], Some(&old), &new, 1));
}

/// The saved deck read again, after the slide went to the second layout.
fn saved_after(source: &[u8], edit: impl FnOnce(&mut Presentation)) -> (Vec<u8>, Presentation) {
    let mut p = read(source);
    edit(&mut p);
    to_layout_1(&mut p);
    let saved = save(source.to_vec(), &p).unwrap();
    let back = read(&saved);
    (saved, back)
}

#[test]
fn text_typed_before_the_layout_changed_is_saved() {
    let source = deck_with_title();
    assert_eq!(title_text(&read(&source)), ["First", "Second"]);
    let (_, back) = saved_after(&source, |p| {
        let body = title_mut(p).text.as_mut().unwrap();
        let at = body.end();
        body.insert(at, " more");
    });
    assert_eq!(title_text(&back), ["First", "Second more"]);
}

#[test]
fn formatting_done_before_the_layout_changed_is_saved() {
    let source = deck_with_title();
    let (_, back) = saved_after(&source, |p| {
        let body = title_mut(p).text.as_mut().unwrap();
        let end = body.end();
        let start = TextPos::new(0, 0);
        body.format(start, end, |run| run.bold = !run.bold);
        body.paragraphs[1].align = Align::Right;
    });
    let was = read(&source);
    let (was, now) = (
        &title_of(&was).text.as_ref().unwrap().paragraphs,
        &title_of(&back).text.as_ref().unwrap().paragraphs,
    );
    assert_ne!(now[0].runs[0].bold, was[0].runs[0].bold);
    assert_ne!(now[1].runs[0].bold, was[1].runs[0].bold);
    assert_eq!(now[1].align, Align::Right);
}

#[test]
fn a_paragraph_added_before_the_layout_changed_is_saved() {
    let source = deck_with_title();
    let (_, back) = saved_after(&source, |p| {
        let body = title_mut(p).text.as_mut().unwrap();
        let at = body.end();
        let at = body.split(at);
        body.insert(at, "Third");
    });
    assert_eq!(title_text(&back), ["First", "Second", "Third"]);
}

#[test]
fn a_paragraph_deleted_before_the_layout_changed_is_gone() {
    let source = deck_with_title();
    let (_, back) = saved_after(&source, |p| {
        let body = title_mut(p).text.as_mut().unwrap();
        let end = body.end();
        let from = TextPos::new(
            0,
            body.paragraphs[0].runs.iter().map(|r| r.text.len()).sum(),
        );
        body.delete(from, end);
    });
    assert_eq!(title_text(&back), ["First"]);
}

#[test]
fn text_only_inheriting_another_look_is_written_back_as_it_was() {
    let source = deck_with_title();
    let (saved, back) = saved_after(&source, |_| {});
    assert_eq!(title_text(&back), ["First", "Second"]);
    // The text follows the new layout.
    let new = back.layouts[1]
        .slide
        .shapes
        .iter()
        .find(|s| is_title(s) || s.placeholder.is_some())
        .unwrap();
    let levels = new.text.as_ref().unwrap().level_looks();
    let run = &title_of(&back).text.as_ref().unwrap().paragraphs[0].runs[0];
    assert_eq!(run.size, levels[0].size);
    // The paragraphs keep their bytes: the title's element has the same
    // text body as before.
    let (before, after) = (slide_xml(&source), slide_xml(&saved));
    let body = |xml: &str| {
        let at = xml.find("<a:p>").unwrap();
        let end = xml.find("</p:txBody>").unwrap();
        xml[at..end].to_owned()
    };
    assert_eq!(body(&before), body(&after));
}

#[test]
fn text_emptied_before_the_layout_changed_is_gone() {
    let source = deck_with_title();
    let (_, back) = saved_after(&source, |p| {
        let body = title_mut(p).text.as_mut().unwrap();
        let end = body.end();
        body.delete(TextPos::new(0, 0), end);
    });
    assert_eq!(title_text(&back), [""]);
}

/// A placeholder the new layout adds is a new shape, not the file's shape
/// that has the same number in the layout's part.
#[test]
fn a_placeholder_added_by_the_layout_does_not_bring_back_a_deleted_one() {
    let source = deck_with_title();
    let mut p = read(&source);
    let at = p.slides[0].shapes.iter().position(is_title).unwrap();
    p.slides[0].shapes.remove(at);
    to_layout_1(&mut p);
    assert!(title_text(&p).iter().all(String::is_empty));
    let saved = save(source, &p).unwrap();
    assert!(!slide_xml(&saved).contains("First"));
    assert!(title_text(&read(&saved)).iter().all(String::is_empty));
}

/// A second placeholder of a kind the new layout has once is not matched
/// and keeps its text as it looks: the file gives it that look too.
#[test]
fn a_placeholder_without_a_counterpart_keeps_its_look_through_a_save() {
    let source = deck_with_title();
    let mut p = read(&source);
    let at = p.slides[0].shapes.iter().position(is_title).unwrap();
    p.slides[0].duplicate_objects(&[aster_slides::group::Object::Shape(at)], 0, 0);
    let (old, new) = (p.layouts[0].clone(), p.layouts[1].clone());
    assert!(set_layout_as(&mut p.slides[0], Some(&old), &new, 1, true));
    let look = |p: &Presentation| {
        let shape = p.slides[0].shapes.last().unwrap();
        let body = shape.text.as_ref().unwrap();
        (
            body.anchor,
            body.paragraphs[0].align,
            body.paragraphs[0].runs[0].size,
            body.paragraphs[0].runs[0].font.clone(),
            body.paragraphs[0].runs[0].text.clone(),
        )
    };
    let want = look(&p);
    let saved = save(source, &p).unwrap();
    assert_eq!(look(&read(&saved)), want);
}
