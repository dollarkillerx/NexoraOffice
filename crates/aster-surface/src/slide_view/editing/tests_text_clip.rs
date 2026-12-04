//! Tests of copying and pasting text with its looks and links.

use std::sync::Arc;

use aster_slides::edit::TextPos;
use aster_slides::{LinkKind, Presentation};

use super::*;
use crate::slide_view::SlideView;

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn source() -> Vec<u8> {
    aster_ooxml::pptx_save::blank::presentation(&NAMES)
}

fn deck(n: usize) -> SlideView {
    let presentation: Presentation = aster_ooxml::pptx::read(source()).unwrap();
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(1600, 1000, 1.0);
    view.render();
    for _ in 1..n {
        assert!(view.add_slide(4));
    }
    view.go_to(0);
    view
}

fn select(view: &mut SlideView, shape: usize, from: (usize, usize), to: (usize, usize)) {
    view.selection = Selection::Text {
        shape,
        cell: None,
        anchor: TextPos::new(from.0, from.1),
        caret: TextPos::new(to.0, to.1),
    };
}

/// Slide 0 has a text box "alpha beta gamma": "beta" bold, 40 points and
/// linked to an address, "gamma" linked to slide 2; "beta gamma" is selected.
fn linked_text() -> SlideView {
    let mut view = deck(2);
    assert!(view.insert_shape(NewShape::TextBox));
    assert!(view.type_text("alpha beta gamma"));
    let shape = view.selection().shape().unwrap();
    select(&mut view, shape, (0, 6), (0, 10));
    assert!(view.format(TextFormat::Bold));
    assert!(view.format(TextFormat::Size(40.0)));
    assert!(view.set_link(
        Some(LinkKind::address("https://example.com/b").unwrap()),
        None
    ));
    select(&mut view, shape, (0, 11), (0, 16));
    let second = view.presentation().slides[1].id;
    assert!(view.set_link(Some(LinkKind::Slide(second)), None));
    select(&mut view, shape, (0, 6), (0, 16));
    view
}

fn texts(view: &SlideView, slide: usize, shape: usize) -> String {
    view.presentation().slides[slide].shapes[shape]
        .text
        .as_ref()
        .unwrap()
        .paragraphs[0]
        .runs
        .iter()
        .map(|r| r.text.as_str())
        .collect()
}

#[test]
fn text_is_copied_with_its_looks_and_links_and_pasted_in_one_step() {
    let mut view = linked_text();
    assert!(view.can_copy_text_rich());
    let clip = view.copy_text_rich().expect("a clip");
    assert_eq!(clip.text, "beta gamma");
    // Plain copy still works and gives the same text.
    assert_eq!(view.copy(false).as_deref(), Some("beta gamma"));
    // Paste into a new text box on slide 1 (same presentation).
    view.go_to(1);
    assert!(view.insert_shape(NewShape::TextBox));
    assert!(view.type_text("xy"));
    let shape = view.selection().shape().unwrap();
    select(&mut view, shape, (0, 1), (0, 1));
    assert!(view.can_paste_text_rich(&clip));
    let depth = view.depth();
    assert!(view.paste_text_rich(&clip));
    assert_eq!(view.depth(), depth + 1, "one step");
    assert_eq!(texts(&view, 1, shape), "xbeta gammay");
    let runs = view.presentation().slides[1].shapes[shape]
        .text
        .as_ref()
        .unwrap()
        .paragraphs[0]
        .runs
        .clone();
    let beta = runs.iter().find(|r| r.text == "beta").unwrap();
    assert!(beta.bold && beta.size == 40.0);
    assert!(matches!(
        beta.link.as_ref().map(|l| &l.kind),
        Some(LinkKind::Address(_))
    ));
    // The slide link to a slide of this presentation is kept.
    let gamma = runs.iter().find(|r| r.text.contains("gamma")).unwrap();
    assert!(matches!(
        gamma.link.as_ref().map(|l| &l.kind),
        Some(LinkKind::Slide(_))
    ));
    // The caret is after the pasted text.
    assert!(matches!(view.selection(), Selection::Text { caret, .. } if caret.offset == 11));
    // Undo takes all of it away at once; redo brings it back.
    assert!(view.undo());
    assert_eq!(texts(&view, 1, shape), "xy");
    assert!(view.redo());
    assert_eq!(texts(&view, 1, shape), "xbeta gammay");
}

#[test]
fn text_pasted_into_another_presentation_loses_slide_links_and_saves_right() {
    let mut view = linked_text();
    let clip = view.copy_text_rich().unwrap();
    let mut other = deck(1);
    assert!(other.insert_shape(NewShape::TextBox));
    assert!(other.paste_text_rich(&clip));
    let shape = other.selection().shape().unwrap();
    let body = other.presentation().slides[0].shapes[shape]
        .text
        .clone()
        .unwrap();
    let links: Vec<_> = body.paragraphs[0]
        .runs
        .iter()
        .filter_map(|r| r.link.as_ref().map(|l| l.kind.clone()))
        .collect();
    assert_eq!(links.len(), 1);
    assert!(matches!(links[0], LinkKind::Address(_)));
    assert_eq!(body.plain_text(), "beta gamma");
    // Saved and read back: the text, the bold size and the address.
    let saved = aster_ooxml::pptx_save::save(source(), other.presentation()).unwrap();
    let back = aster_ooxml::pptx::read(saved).unwrap();
    let text = back.slides[0]
        .shapes
        .iter()
        .filter_map(|s| s.text.as_ref())
        .find(|t| t.plain_text() == "beta gamma")
        .expect("the pasted text");
    let beta = text.paragraphs[0]
        .runs
        .iter()
        .find(|r| r.text == "beta")
        .unwrap();
    assert!(beta.bold && beta.size == 40.0);
    assert!(beta.link.is_some());
    // Refused where there is no text to put it in.
    other.selection = Selection::None;
    assert!(!other.can_paste_text_rich(&clip));
    assert!(!other.paste_text_rich(&clip));
}

#[test]
fn several_paragraphs_are_pasted_as_paragraphs() {
    let mut view = deck(1);
    assert!(view.insert_shape(NewShape::TextBox));
    assert!(view.type_text("one\ntwo\nthree"));
    let shape = view.selection().shape().unwrap();
    select(&mut view, shape, (0, 1), (2, 2));
    let clip = view.copy_text_rich().unwrap();
    assert_eq!(clip.paragraphs.len(), 3);
    select(&mut view, shape, (2, 5), (2, 5));
    assert!(view.paste_text_rich(&clip));
    let body = view.presentation().slides[0].shapes[shape]
        .text
        .clone()
        .unwrap();
    let lines: Vec<String> = body.paragraphs.iter().map(|p| p.text()).collect();
    assert_eq!(lines, ["one", "two", "threene", "two", "th"]);
    // Saved, the paragraphs read back the same.
    let saved = aster_ooxml::pptx_save::save(source(), view.presentation()).unwrap();
    let back = aster_ooxml::pptx::read(saved).unwrap();
    assert!(back.slides[0].shapes.iter().any(|s| {
        s.text
            .as_ref()
            .is_some_and(|t| t.paragraphs.iter().map(|p| p.text()).collect::<Vec<_>>() == lines)
    }));
}

#[test]
fn nothing_is_pasted_while_composing_or_into_nothing() {
    let mut view = linked_text();
    let clip = view.copy_text_rich().unwrap();
    view.ime(crate::text_surface::ImeEvent::Preedit {
        text: "あ".to_owned(),
        cursor: None,
    });
    assert!(view.is_composing());
    assert!(!view.can_paste_text_rich(&clip));
    // A selection without a range gives no clip.
    let shape = view.selection().shape().unwrap();
    select(&mut view, shape, (0, 2), (0, 2));
    assert!(view.copy_text_rich().is_none());
}
