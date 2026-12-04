//! Seam: a shape has two numbers, `anim_id` (what effects made here call it)
//! and `uid` (what connections name it by). Both are turned into the file's
//! real id at save, by two maps of the saver. These tests pin that they live
//! together: a shape that is both animated and glued to is named by the same
//! file id in the effect and in the connector, also for a duplicate and for
//! a paste.

use std::sync::Arc;

use aster_slides::{Fill, Frame, Geometry, Outline, Role, Shape, Slide, Start};

use super::*;
use crate::slide_view::SlideView;
use crate::slide_view::animate::AddEffect;

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn blank_bytes() -> Vec<u8> {
    aster_ooxml::pptx_save::blank::presentation(&NAMES)
}

fn view() -> SlideView {
    let presentation = aster_ooxml::pptx::read(blank_bytes()).unwrap();
    let mut view = SlideView::new(Arc::new(presentation));
    view.resize(1600, 1000, 1.0);
    view.render();
    assert!(view.add_slide(4));
    view
}

fn slide(view: &SlideView) -> &Slide {
    &view.presentation().slides[view.current()]
}

fn boxed(x: i64, y: i64) -> Shape {
    let mut shape = Shape::new(
        Frame::new(x, y, 1_000_000, 500_000),
        Geometry::Rect,
        Role::Shape,
    );
    shape.fill = Some(Fill::Solid([200, 0, 0, 255]));
    shape
}

fn connector() -> Shape {
    let mut shape = Shape::new(Frame::new(0, 0, 10, 10), Geometry::Line, Role::Shape);
    shape.line = Some(Outline::new([0, 0, 0, 255], 12_700));
    shape
}

/// Shapes a and b and a connector from a to b, glued; a has a fade. Returns
/// the view and the index of a.
pub(super) fn deck() -> (SlideView, usize) {
    let mut view = view();
    let first = slide(&view).shapes.len();
    let index = view.current();
    {
        let slide = &mut Arc::make_mut(&mut view.presentation).slides[index];
        slide.shapes.push(boxed(1_000_000, 1_000_000));
        slide.shapes.push(boxed(4_000_000, 3_000_000));
        slide.shapes.push(connector());
        slide.assign_uids();
        let c = first + 2;
        assert!(slide.connect(c, 0, Some((first, 3))));
        assert!(slide.connect(c, 1, Some((first + 1, 1))));
        assert!(slide.reroute(c));
    }
    view.forget(None);
    view.render();
    view.select_shape(first);
    assert_eq!(view.add_effect(&AddEffect::new("fade")), 1);
    (view, first)
}

pub(super) fn save_and_read(view: &SlideView) -> aster_slides::Presentation {
    let saved = aster_ooxml::pptx_save::save(blank_bytes(), view.presentation()).unwrap();
    aster_ooxml::pptx::read(saved).unwrap()
}

/// What the file says on `slide`: every effect names a shape that is there
/// and every connection names one too; the file ids of own shapes differ.
fn assert_names_resolve(slide: &Slide) {
    let own: Vec<&Shape> = slide.shapes.iter().filter(|s| !s.inherited).collect();
    let mut ids: Vec<u32> = own
        .iter()
        .map(|s| s.source.as_ref().map_or(0, |x| x.id))
        .collect();
    assert!(ids.iter().all(|&i| i != 0), "every shape has a file id");
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), own.len(), "file ids are unique");
    for effect in slide.effects() {
        assert!(
            slide.shape_with_id(effect.shape).is_some(),
            "an effect names a shape that is gone: {}",
            effect.shape
        );
    }
    for shape in &own {
        for connection in shape.connections.iter().flatten() {
            assert!(
                slide.shape_with_uid(connection.shape).is_some(),
                "a connection names a shape that is gone"
            );
        }
    }
}

fn file_id(shape: &Shape) -> u32 {
    shape.source.as_ref().unwrap().id
}

#[test]
fn a_new_shape_that_is_animated_and_glued_to_has_one_file_id_in_both() {
    let (view, _) = deck();
    let read = save_and_read(&view);
    let slide = read.slides.last().unwrap();
    assert_names_resolve(slide);
    let effects: Vec<_> = slide.effects().collect();
    assert_eq!(effects.len(), 1);
    let animated = slide.shape_with_id(effects[0].shape).unwrap();
    let c = slide.shapes.iter().find(|s| s.can_connect()).unwrap();
    let start = c.connections[0].expect("the start is glued");
    assert_eq!(start.shape, file_id(&slide.shapes[animated]));
    assert_eq!(effects[0].shape, start.shape);
    // The other end names the other box, a different id.
    let end = c.connections[1].expect("the end is glued");
    assert_ne!(end.shape, start.shape);
    // Saved again with nothing changed, the same bytes.
    let again = aster_ooxml::pptx_save::save(
        aster_ooxml::pptx_save::save(blank_bytes(), view.presentation()).unwrap(),
        &read,
    )
    .unwrap();
    let first = aster_ooxml::pptx_save::save(blank_bytes(), view.presentation()).unwrap();
    assert_eq!(again, first);
}

#[test]
fn a_duplicate_of_all_three_plays_with_its_original_and_is_glued_to_the_copies() {
    let (mut view, first) = deck();
    view.selection = Selection::of(vec![first, first + 1, first + 2]);
    assert!(view.duplicate_shape());
    {
        let s = slide(&view);
        let n = s.shapes.len();
        // Three copies at the end, glued among themselves.
        let c = &s.shapes[n - 1];
        let start = c.connections[0].expect("the copy's start is glued");
        assert_eq!(s.shape_with_uid(start.shape), Some(n - 3));
        let end = c.connections[1].expect("the copy's end is glued");
        assert_eq!(s.shape_with_uid(end.shape), Some(n - 2));
        // And the original connector still to the originals.
        let o = &s.shapes[first + 2];
        assert_eq!(
            s.shape_with_uid(o.connections[0].unwrap().shape),
            Some(first)
        );
        // Twin effects, "with previous".
        let effects: Vec<_> = s.effects().collect();
        assert_eq!(effects.len(), 2);
        assert_eq!(effects[1].start, Start::WithPrevious);
        assert_ne!(effects[0].shape, effects[1].shape);
    }
    let read = save_and_read(&view);
    let slide = read.slides.last().unwrap();
    assert_names_resolve(slide);
    let effects: Vec<_> = slide.effects().collect();
    assert_eq!(effects.len(), 2);
    let a = slide.shape_with_id(effects[0].shape).unwrap();
    let b = slide.shape_with_id(effects[1].shape).unwrap();
    assert_ne!(a, b);
    // Each connector is glued to the box that has the effect on its side.
    let mut glued_to_animated = 0;
    for c in slide.shapes.iter().filter(|s| s.can_connect()) {
        let start = c.connections[0].expect("glued");
        if effects.iter().any(|e| e.shape == start.shape) {
            glued_to_animated += 1;
        }
        assert!(c.connections[1].is_some());
    }
    assert_eq!(glued_to_animated, 2);
}

#[test]
fn a_paste_on_the_same_slide_plays_with_the_original_and_keeps_the_glue_among_the_copies() {
    let (mut view, first) = deck();
    view.selection = Selection::of(vec![first, first + 1, first + 2]);
    let clip = view.copy_shapes(false).expect("a clip");
    let outcome = view.paste_shapes(&clip);
    assert_eq!(outcome.pasted, 3);
    {
        let s = slide(&view);
        assert_eq!(s.effects().count(), 2, "the pasted copy has an effect");
        let n = s.shapes.len();
        let c = &s.shapes[n - 1];
        assert_eq!(
            s.shape_with_uid(c.connections[0].unwrap().shape),
            Some(n - 3)
        );
        assert_eq!(
            s.shape_with_uid(c.connections[1].unwrap().shape),
            Some(n - 2)
        );
    }
    let read = save_and_read(&view);
    assert_names_resolve(read.slides.last().unwrap());
    assert_eq!(read.slides.last().unwrap().effects().count(), 2);
}

#[test]
fn a_paste_on_another_slide_has_no_animation_and_keeps_the_glue_among_the_copies() {
    let (mut view, first) = deck();
    view.selection = Selection::of(vec![first, first + 1, first + 2]);
    let clip = view.copy_shapes(false).expect("a clip");
    assert!(view.add_slide(4));
    let outcome = view.paste_shapes(&clip);
    assert_eq!(outcome.pasted, 3);
    {
        let s = slide(&view);
        assert_eq!(s.effects().count(), 0, "no animation on the other slide");
        let n = s.shapes.len();
        let c = &s.shapes[n - 1];
        assert_eq!(
            s.shape_with_uid(c.connections[0].unwrap().shape),
            Some(n - 3)
        );
        assert_eq!(
            s.shape_with_uid(c.connections[1].unwrap().shape),
            Some(n - 2)
        );
    }
    let read = save_and_read(&view);
    assert_eq!(read.slides.len(), 3);
    assert_names_resolve(&read.slides[2]);
    assert_names_resolve(&read.slides[1]);
    assert_eq!(read.slides[2].effects().count(), 0);
    assert_eq!(read.slides[1].effects().count(), 1);
}

#[test]
fn deleting_an_animated_and_glued_shape_leaves_no_name_to_nothing() {
    let (mut view, first) = deck();
    view.select_shape(first);
    assert!(view.delete_shape());
    // The model keeps the effect but it applies to nothing; the file has
    // neither it nor a name for the shape.
    let s = slide(&view);
    assert!(s.effects().all(|e| !s.effect_applies(e)));
    let read = save_and_read(&view);
    let slide = read.slides.last().unwrap();
    assert_names_resolve(slide);
    assert_eq!(slide.effects().count(), 0);
    let c = slide.shapes.iter().find(|s| s.can_connect()).unwrap();
    assert!(c.connections[0].is_none(), "the cut end is free");
    assert!(c.connections[1].is_some(), "the other end stays glued");
}
