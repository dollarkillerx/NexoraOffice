//! Tests of the animation commands: adding, taking away, moving and
//! changing effects, the pane's queries, duplicating, and the preview. Each
//! command is one step of the history.

use std::sync::Arc;

use aster_slides::animate::Move;
use aster_slides::{AnimationLock, Fill, Frame, Geometry, Role, Shape, ShapeSource, Start};

use super::animate::AddEffect;
use super::{Selection, SlideView};

const NAMES: [&str; 5] = [
    "Title Slide",
    "Title and Content",
    "Section Header",
    "Title Only",
    "Blank",
];

fn file_box(id: u32, y: i64, text: Option<&str>) -> Shape {
    let mut shape = Shape::new(
        Frame::new(500_000, y, 900_000, 600_000),
        Geometry::Rect,
        Role::Shape,
    );
    shape.fill = Some(Fill::Solid([0, 0, 255, 255]));
    shape.source = Some(ShapeSource {
        id,
        ..Default::default()
    });
    if let Some(text) = text {
        let body = shape.text.get_or_insert_with(Default::default);
        let end = body.end();
        body.insert(end, text);
    }
    shape
}

/// Three shapes (ids 2, 3, 4; the second has three paragraphs) and no
/// effects.
fn view() -> SlideView {
    let mut view = SlideView::new(Arc::new(
        aster_ooxml::pptx::read(aster_ooxml::pptx_save::blank::presentation(&NAMES)).unwrap(),
    ));
    view.resize(1600, 1000, 1.0);
    view.render();
    let slide = &mut Arc::make_mut(&mut view.presentation).slides[0];
    slide.shapes.retain(|s| s.inherited);
    slide.shapes.push(file_box(2, 500_000, Some("alpha")));
    slide
        .shapes
        .push(file_box(3, 1_500_000, Some("one\ntwo\nthree")));
    slide.shapes.push(file_box(4, 2_500_000, None));
    view.render();
    view
}

fn own(view: &SlideView, id: u32) -> usize {
    view.presentation.slides[0].shape_with_id(id).unwrap()
}

fn select(view: &mut SlideView, ids: &[u32]) {
    let shapes: Vec<usize> = ids.iter().map(|&i| own(view, i)).collect();
    view.selection = Selection::of(shapes);
}

fn keys(view: &SlideView) -> Vec<(&'static str, Start)> {
    view.animation_pane()
        .into_iter()
        .map(|e| (e.preset_key.unwrap_or("?"), e.start))
        .collect()
}

/// A slide with a fade for each of the three shapes, each on a click.
fn animated() -> SlideView {
    let mut view = view();
    for id in [2, 3, 4] {
        select(&mut view, &[id]);
        assert_eq!(view.add_effect(&AddEffect::new("fade")), 1);
    }
    view
}

#[test]
fn adding_is_one_undo_step_and_follows_the_selection() {
    let mut view = view();
    assert!(!view.can_add_effect(&AddEffect::new("fade")));
    assert_eq!(view.add_effect(&AddEffect::new("fade")), 0);
    select(&mut view, &[2, 4]);
    assert!(view.can_add_effect(&AddEffect::new("fly-in")));
    assert!(!view.can_add_effect(&AddEffect::new("no-such-effect")));
    let mut spec = AddEffect::new("fly-in");
    spec.subtype = Some(1);
    spec.start = Start::AfterPrevious;
    assert_eq!(view.add_effect(&spec), 2);
    assert_eq!(view.animation_pane().len(), 2);
    assert_eq!(view.animation_pane()[1].subtype, 1);
    assert_eq!(view.selected_effects(), vec![0, 1]);
    assert!(view.undo());
    assert!(view.animation_pane().is_empty());
    assert!(view.redo());
    assert_eq!(view.animation_pane().len(), 2);
}

#[test]
fn by_paragraph_adds_one_effect_for_each_paragraph() {
    let mut view = view();
    select(&mut view, &[3]);
    let mut spec = AddEffect::new("fade");
    spec.by_paragraph = true;
    assert_eq!(view.add_effect(&spec), 3);
    let panes = view.animation_pane();
    assert_eq!(
        panes.iter().map(|e| e.paragraphs).collect::<Vec<_>>(),
        vec![Some((0, 0)), Some((1, 1)), Some((2, 2))]
    );
    assert_eq!(panes.iter().map(|e| e.click).collect::<Vec<_>>(), [1, 2, 3]);
    // A shape without text has nothing to build by.
    select(&mut view, &[4]);
    assert!(!view.can_add_effect(&spec));
}

#[test]
fn removing_moving_and_changing_are_single_steps() {
    let mut view = animated();
    assert!(view.can_move_effect(0, Move::Later));
    assert!(!view.can_move_effect(0, Move::Earlier));
    assert_eq!(view.move_effect(0, Move::Later), Some(1));
    assert_eq!(view.move_effect_to(2, 0), Some(0));
    assert_eq!(
        view.animation_pane()
            .iter()
            .map(|e| e.shape)
            .collect::<Vec<_>>(),
        vec![4, 3, 2]
    );
    assert!(view.undo() && view.undo());
    assert_eq!(
        view.animation_pane()
            .iter()
            .map(|e| e.shape)
            .collect::<Vec<_>>(),
        vec![2, 3, 4]
    );
    assert!(view.set_effect_start(1, Start::WithPrevious));
    assert_eq!(view.animation_pane()[1].click, 1);
    assert!(!view.set_effect_start(1, Start::WithPrevious));
    assert!(view.set_effect_duration(0, 1500));
    assert_eq!(view.animation_pane()[0].duration_ms, 1500);
    assert!(view.set_effect_delay(0, 250));
    assert_eq!(view.animation_pane()[0].delay_ms, 250);
    assert!(view.replace_effect(2, "wipe"));
    assert_eq!(view.animation_pane()[2].preset_key, Some("wipe"));
    assert!(view.can_set_effect_subtype(2, 8));
    assert!(view.set_effect_subtype(2, 8));
    assert_eq!(view.animation_pane()[2].subtype, 8);
    assert!(!view.set_effect_subtype(2, 8));
    assert!(view.remove_effects(&[0, 2]));
    assert_eq!(view.animation_pane().len(), 1);
    assert!(!view.remove_effect(5));
    // Every one of those was one step: undo them all.
    let mut steps = 0;
    while view.undo() {
        steps += 1;
    }
    // The three adds of the set-up and the six edits after the two moves
    // were undone.
    assert_eq!(steps, 9);
    assert!(view.animation_pane().is_empty());
}

#[test]
fn durations_and_delays_are_clamped() {
    let mut view = animated();
    assert!(view.set_effect_duration(0, 1));
    assert_eq!(view.animation_pane()[0].duration_ms, 10);
    assert!(view.set_effect_duration(0, u32::MAX));
    assert_eq!(view.animation_pane()[0].duration_ms, 600_000);
    assert!(view.set_effect_delay(1, u32::MAX));
    assert!(view.animation_pane()[1].delay_ms <= 3_600_000);
}

#[test]
fn a_locked_slide_refuses_everything() {
    let mut view = animated();
    Arc::make_mut(&mut view.presentation).slides[0].animation_lock = Some(AnimationLock::Structure);
    assert_eq!(view.animation_lock(), Some(AnimationLock::Structure));
    select(&mut view, &[2]);
    assert!(!view.can_add_effect(&AddEffect::new("fade")));
    assert!(!view.can_remove_effect(0));
    assert!(!view.can_move_effect(0, Move::Later));
    assert!(!view.can_set_effect_start(0, Start::WithPrevious));
    assert!(!view.can_replace_effect(0, "wipe"));
    assert_eq!(view.add_effect(&AddEffect::new("fade")), 0);
    assert!(!view.remove_effect(0));
    assert_eq!(view.move_effect_to(0, 1), None);
    assert_eq!(view.animation_pane().len(), 3);
}

#[test]
fn badges_and_selected_effects_follow_the_shapes() {
    let mut view = animated();
    select(&mut view, &[3]);
    assert_eq!(view.selected_effects(), vec![1]);
    assert_eq!(view.effect_badges(own(&view, 3)), vec![2]);
    assert!(view.can_remove_effects_of_selection());
    assert!(view.remove_effects_of_selection());
    assert_eq!(keys(&view).len(), 2);
    assert!(view.effect_badges(own(&view, 3)).is_empty());
}

#[test]
fn a_duplicate_plays_with_its_original() {
    let mut view = animated();
    select(&mut view, &[3]);
    assert!(view.duplicate_shape());
    let panes = view.animation_pane();
    assert_eq!(panes.len(), 4);
    // Right after the original's, starting with it.
    assert_eq!(panes[1].shape, 3);
    assert_eq!(panes[2].start, Start::WithPrevious);
    assert_ne!(panes[2].shape, 3);
    assert_eq!(panes[2].click, panes[1].click);
    // The copy is a shape of the slide that effects can name.
    let slide = &view.presentation.slides[0];
    let copy = slide.shapes.len() - 1;
    assert_eq!(slide.effect_id_of(copy), Some(panes[2].shape));
    assert!(view.undo());
    assert_eq!(view.animation_pane().len(), 3);
}

#[test]
fn a_preview_plays_the_chosen_effects_and_changes_nothing() {
    let mut view = animated();
    let before = view.presentation.slides[0].clone();
    assert!(view.can_preview_effects(&[1]));
    assert!(!view.can_preview_effects(&[9]));
    assert!(view.preview_effects(&[1]));
    assert!(view.is_presenting() && view.is_previewing_effects());
    view.show_tick(1_000);
    assert!(view.show_animating());
    view.show_tick(1_300);
    view.show_tick(5_000);
    view.show_tick(6_000);
    assert!(!view.is_presenting());
    assert_eq!(view.presentation.slides[0], before);
    // A key in a preview ends it.
    assert!(view.preview_effects(&[0, 1, 2]));
    view.show_tick(10);
    assert_eq!(view.show_next(), crate::slide_view::ShowMove::Ended);
    assert!(!view.is_presenting());
}
