//! Seam of animation (N, M) and text layout (V): an effect for one paragraph
//! hides that paragraph where the laid-out text has it, in columns (where a
//! paragraph can be several pieces) and in vertical text.

use std::sync::Arc;

use aster_slides::{Effect, EffectClass, Frame, Geometry, Role, Shape, Step, TextDirection};

use super::*;

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn paragraph_effect(paragraph: u32) -> Step {
    Step {
        effects: vec![Effect {
            shape: 7,
            paragraphs: Some((paragraph, paragraph)),
            class: EffectClass::Entrance,
            preset: 10,
            duration_ms: 500,
            ..Default::default()
        }],
        auto: false,
    }
}

/// The picture of the first slide at the start of a show, in which the
/// text box of three paragraphs has the effect of `hidden` (when given)
/// still to play.
fn start_picture(
    direction: TextDirection,
    columns: u32,
    frame: Frame,
    hidden: Option<u32>,
) -> Vec<u8> {
    let bytes = aster_ooxml::pptx_save::blank::presentation(&NAMES);
    let presentation = aster_ooxml::pptx::read(bytes).unwrap();
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(800, 500, 1.0);
    view.go_to(0);
    let slides = &mut Arc::make_mut(&mut view.presentation).slides;
    slides[0].shapes.retain(|s| s.inherited);
    let mut shape = Shape::new(frame, Geometry::Rect, Role::Shape);
    shape.anim_id = 7;
    let body = shape.text.get_or_insert_with(Default::default);
    body.columns = columns;
    body.column_spacing = 200_000;
    body.direction = direction;
    let end = body.end();
    body.insert(end, "AAAA AAAA\nBBBB BBBB\nCCCC CCCC");
    slides[0].shapes.push(shape);
    slides[0].animation = hidden.map(paragraph_effect).into_iter().collect();
    view.forget(None);
    view.start_show();
    view.show_tick(1000);
    view.render().data_as_u8_slice().to_vec()
}

/// The pixels that differ between two pictures.
fn differing(a: &[u8], b: &[u8]) -> Vec<usize> {
    a.chunks(4)
        .zip(b.chunks(4))
        .enumerate()
        .filter(|(_, (x, y))| x != y)
        .map(|(i, _)| i)
        .collect()
}

/// For each paragraph the pixels that vanish when its effect has not played
/// yet; they are there for all three, and no pixel belongs to two.
fn assert_each_paragraph_hides_its_own_ink(direction: TextDirection, columns: u32, frame: Frame) {
    let full = start_picture(direction, columns, frame, None);
    let mut seen: Vec<Vec<usize>> = Vec::new();
    for paragraph in 0..3 {
        let without = start_picture(direction, columns, frame, Some(paragraph));
        let gone = differing(&full, &without);
        assert!(!gone.is_empty(), "paragraph {paragraph} hides something");
        seen.push(gone);
    }
    for a in 0..3 {
        for b in a + 1..3 {
            let overlap = seen[a].iter().filter(|p| seen[b].contains(p)).count();
            assert_eq!(overlap, 0, "paragraphs {a} and {b} do not share ink");
        }
    }
}

#[test]
fn a_paragraph_effect_hides_its_paragraph_in_one_column() {
    assert_each_paragraph_hides_its_own_ink(
        TextDirection::Horizontal,
        1,
        Frame::new(600_000, 600_000, 3_600_000, 3_000_000),
    );
}

#[test]
fn a_paragraph_effect_hides_its_paragraph_in_two_columns() {
    // A low box: two lines to a column, so the third paragraph is in the
    // second column, and the first is in the first column with the second.
    assert_each_paragraph_hides_its_own_ink(
        TextDirection::Horizontal,
        2,
        Frame::new(600_000, 600_000, 5_600_000, 1_000_000),
    );
}

#[test]
fn a_paragraph_effect_hides_its_paragraph_in_east_asian_vertical_text() {
    assert_each_paragraph_hides_its_own_ink(
        TextDirection::EastAsian,
        1,
        Frame::new(600_000, 600_000, 3_000_000, 3_600_000),
    );
}

#[test]
fn a_paragraph_effect_hides_its_paragraph_in_vertical_text_in_columns() {
    assert_each_paragraph_hides_its_own_ink(
        TextDirection::Down,
        2,
        Frame::new(600_000, 600_000, 3_000_000, 5_600_000),
    );
}

/// How many pixels of the picture of the show, once the colour effect has
/// run, are red (the text's own colour is black).
fn red_after_colour_effect(direction: TextDirection) -> usize {
    use aster_slides::behave::{Attr, Behaviour, BehaviourKind, Colour, Timing};
    let bytes = aster_ooxml::pptx_save::blank::presentation(&NAMES);
    let presentation = aster_ooxml::pptx::read(bytes).unwrap();
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(800, 500, 1.0);
    view.go_to(0);
    let slides = &mut Arc::make_mut(&mut view.presentation).slides;
    slides[0].shapes.retain(|s| s.inherited);
    let mut shape = Shape::new(
        Frame::new(600_000, 600_000, 3_000_000, 3_600_000),
        Geometry::Rect,
        Role::Shape,
    );
    shape.anim_id = 7;
    let body = shape.text.get_or_insert_with(Default::default);
    body.direction = direction;
    let end = body.end();
    body.insert(end, "AAAA AAAA\nBBBB BBBB");
    slides[0].shapes.push(shape);
    let colour = Behaviour {
        timing: Timing {
            duration_ms: 100,
            ..Default::default()
        },
        kind: BehaviourKind::Colour {
            attr: Attr::TextColour,
            from: Some(Colour::Rgb([255, 0, 0])),
            to: Some(Colour::Rgb([255, 0, 0])),
            by: None,
        },
    };
    slides[0].animation = vec![Step {
        effects: vec![Effect {
            shape: 7,
            class: EffectClass::Emphasis,
            preset: 1,
            duration_ms: 100,
            behaviours: vec![colour],
            ..Default::default()
        }],
        auto: false,
    }];
    view.forget(None);
    view.start_show();
    view.show_tick(1000);
    view.show_next();
    view.show_tick(3000);
    view.render()
        .data_as_u8_slice()
        .chunks(4)
        .filter(|p| p[0] > 200 && p[1] < 80 && p[2] < 80)
        .count()
}

#[test]
fn a_colour_effect_tints_turned_text_as_well_as_plain_text() {
    for direction in [
        TextDirection::Horizontal,
        TextDirection::EastAsian,
        TextDirection::Down,
        TextDirection::Stacked,
    ] {
        assert!(
            red_after_colour_effect(direction) > 50,
            "{direction:?}: the text is red"
        );
    }
}
